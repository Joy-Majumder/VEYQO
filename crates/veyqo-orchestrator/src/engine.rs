//! Run engine: planning, scheduling, execution, approvals, retries, verification.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use futures::future::join_all;
use serde_json::json;
use tokio::process::Command;
use veyqo_agents::{AgentAdapter, AgentEvent, AgentRequest, OutputStream, build_adapter};
use veyqo_core::{
    Availability, Config, Employee, EmployeeId, Event, HarnessError, Run, RunId, RunStatus, Task,
    TaskId, TaskStatus,
};
use veyqo_storage::Database;

use crate::boss::BossPlanner;
use crate::plan::{Plan, topological_order, validate_plan};
use crate::workforce::employees_from_config;

/// Maximum agent output lines stored per task attempt.
const MAX_STORED_OUTPUT_LINES: usize = 200;
/// Maximum characters of an agent claim kept in the task record.
const MAX_CLAIM_CHARS: usize = 1000;

/// Outcome of a run at the moment the engine returned control.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunOutcome {
    /// Every task completed.
    Completed,
    /// A task or the plan failed.
    Failed,
    /// The owner cancelled the run.
    Cancelled,
    /// The owner paused the run.
    Paused,
    /// A task waits for an owner approval decision.
    WaitingForApproval {
        /// Task that needs the decision.
        task_id: TaskId,
    },
}

/// The run record and the outcome of one engine call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunResult {
    /// Latest stored state of the run.
    pub run: Run,
    /// Outcome at the moment the engine returned.
    pub outcome: RunOutcome,
}

/// Context for one task attempt.
struct AttemptContext {
    run_id: RunId,
    task: Task,
    adapter: Arc<dyn AgentAdapter>,
    request: AgentRequest,
    verification_commands: Vec<String>,
}

/// The orchestrator entry point.
///
/// It plans work, starts agents, enforces approvals and retries, runs
/// verification commands, and stores all state in SQLite.
pub struct Harness {
    config: Config,
    db: Database,
    project_dir: PathBuf,
}

impl Harness {
    /// Create a harness from config, a database, and the project directory.
    ///
    /// Relative workspace paths are resolved against `project_dir`.
    pub fn new(config: Config, db: Database, project_dir: impl Into<PathBuf>) -> Self {
        Self {
            config,
            db,
            project_dir: project_dir.into(),
        }
    }

    /// Storage in use.
    pub fn db(&self) -> &Database {
        &self.db
    }

    /// Build the workforce and require at least one enabled employee.
    pub fn employees(&self) -> Result<Vec<Employee>, HarnessError> {
        let employees = employees_from_config(&self.config);
        if !employees
            .iter()
            .any(|employee| employee.availability == Availability::Available)
        {
            return Err(HarnessError::InvalidInput {
                message: "no enabled employees in configuration".to_owned(),
            });
        }
        Ok(employees)
    }

    /// Plan and run an objective from start to finish.
    ///
    /// Returns when the run completes, fails, is cancelled, or waits for an
    /// owner approval. Planning errors are recorded on the run and returned.
    pub async fn run_objective(&self, objective: &str) -> Result<RunResult, HarnessError> {
        let run = self.create_run(objective).await?;
        self.plan_and_execute(run.id).await
    }

    /// Create a run for an objective and mark it as started.
    ///
    /// The run has no plan yet. Call [`Harness::plan_and_execute`] to plan and
    /// run it. This split lets a caller (such as the web server) return the
    /// run ID before the long-running work starts.
    pub async fn create_run(&self, objective: &str) -> Result<Run, HarnessError> {
        let objective = objective.trim();
        if objective.is_empty() {
            return Err(HarnessError::InvalidInput {
                message: "objective must not be empty".to_owned(),
            });
        }

        let mut run = Run::new(objective);
        self.db.save_run(&run).await?;
        self.event(
            run.id,
            "run_created",
            None,
            Some(json!({ "objective": run.objective })),
        )
        .await?;
        run.transition_to(RunStatus::Running)?;
        self.db.save_run(&run).await?;
        self.event(run.id, "run_started", None, None).await?;
        Ok(run)
    }

    /// Plan and execute a run created by [`Harness::create_run`].
    ///
    /// A planning error fails the run and is returned.
    pub async fn plan_and_execute(&self, run_id: RunId) -> Result<RunResult, HarnessError> {
        let Some(mut run) = self.db.get_run(run_id).await? else {
            return Err(HarnessError::NotFound {
                entity: "run",
                id: run_id.to_string(),
            });
        };
        let objective = run.objective.clone();

        let planning = async {
            let employees = self.employees()?;
            let planner = BossPlanner::from_config(&self.config)?;
            let plan = planner.plan(&objective, &employees).await?;
            validate_plan(&plan, &self.config, &employees)?;
            self.persist_plan(run.id, &plan).await
        }
        .await;

        if let Err(error) = planning {
            self.fail_run(&mut run, &error.to_string()).await?;
            return Err(error);
        }

        self.execute_run(run.id).await
    }

    /// Persist a given plan as a new run and execute it.
    ///
    /// Useful for tests, scripting, and for owners who edit a plan by hand.
    pub async fn run_plan(
        &self,
        objective: impl Into<String>,
        plan: Plan,
    ) -> Result<RunResult, HarnessError> {
        let objective = objective.into();
        if objective.trim().is_empty() {
            return Err(HarnessError::InvalidInput {
                message: "objective must not be empty".to_owned(),
            });
        }
        let employees = employees_from_config(&self.config);
        validate_plan(&plan, &self.config, &employees)?;

        let mut run = Run::new(objective.trim());
        self.db.save_run(&run).await?;
        self.event(
            run.id,
            "run_created",
            None,
            Some(json!({ "objective": run.objective })),
        )
        .await?;
        run.transition_to(RunStatus::Running)?;
        self.db.save_run(&run).await?;
        self.event(run.id, "run_started", None, None).await?;
        self.persist_plan(run.id, &plan).await?;
        self.execute_run(run.id).await
    }

    /// Continue an existing run until it completes, fails, is cancelled, or
    /// waits for approval.
    pub async fn execute_run(&self, run_id: RunId) -> Result<RunResult, HarnessError> {
        let Some(mut run) = self.db.get_run(run_id).await? else {
            return Err(HarnessError::NotFound {
                entity: "run",
                id: run_id.to_string(),
            });
        };
        if run.status.is_terminal() {
            let outcome = outcome_for(&run);
            return Ok(RunResult { run, outcome });
        }
        // A paused run stays paused until the owner resumes it explicitly.
        if run.status == RunStatus::Paused {
            return Ok(RunResult {
                run,
                outcome: RunOutcome::Paused,
            });
        }
        if matches!(
            run.status,
            RunStatus::Created | RunStatus::WaitingForApproval
        ) {
            run.transition_to(RunStatus::Running)?;
            self.db.save_run(&run).await?;
            self.event(run_id, "run_resumed", None, None).await?;
        }

        let employees = self.employees()?;
        let adapters = self.build_adapters(&employees)?;
        let verification_commands = self.config.verification.commands.clone();
        let max_concurrency = if self.config.resources.enable_parallel_execution {
            self.config.workforce.max_concurrent_agents as usize
        } else {
            1
        }
        .max(1);

        loop {
            let Some(fresh) = self.db.get_run(run_id).await? else {
                return Err(HarnessError::NotFound {
                    entity: "run",
                    id: run_id.to_string(),
                });
            };
            run = fresh;
            if run.status == RunStatus::Cancelled {
                self.cancel_remaining_tasks(run_id, "run cancelled").await?;
                return Ok(RunResult {
                    run,
                    outcome: RunOutcome::Cancelled,
                });
            }
            if run.status == RunStatus::Paused {
                return Ok(RunResult {
                    run,
                    outcome: RunOutcome::Paused,
                });
            }

            let mut tasks = self.db.list_tasks(run_id).await?;

            // Tasks left in Running belong to a dead process. Count them as
            // failed attempts so retries and failure handling can proceed.
            let mut interrupted = false;
            for task in tasks
                .iter_mut()
                .filter(|task| task.status == TaskStatus::Running)
            {
                self.record_failure(
                    run_id,
                    task,
                    "task was interrupted before it finished".to_owned(),
                )
                .await?;
                interrupted = true;
            }
            if interrupted {
                tasks = self.db.list_tasks(run_id).await?;
            }

            // Promote Created tasks whose dependencies are complete.
            let completed_ids: HashSet<TaskId> = tasks
                .iter()
                .filter(|task| task.status == TaskStatus::Completed)
                .map(|task| task.id)
                .collect();
            let mut promoted = false;
            for task in tasks.iter_mut() {
                if task.status == TaskStatus::Created
                    && task
                        .dependencies
                        .iter()
                        .all(|dependency| completed_ids.contains(dependency))
                {
                    task.transition_to(TaskStatus::Queued)?;
                    self.db.save_task(task).await?;
                    self.event(run_id, "task_queued", Some(task.id), None)
                        .await?;
                    promoted = true;
                }
            }
            if promoted {
                tasks = self.db.list_tasks(run_id).await?;
            }

            // Wait for an owner decision on any unapproved gated task.
            if let Some(waiting) = tasks
                .iter()
                .find(|task| task.status == TaskStatus::WaitingForApproval && !task.approved)
            {
                let task_id = waiting.id;
                if run.status != RunStatus::WaitingForApproval {
                    run.transition_to(RunStatus::WaitingForApproval)?;
                    self.db.save_run(&run).await?;
                    self.event(run_id, "run_waiting_for_approval", Some(task_id), None)
                        .await?;
                }
                return Ok(RunResult {
                    run,
                    outcome: RunOutcome::WaitingForApproval { task_id },
                });
            }

            // Gate ready tasks that need approval before they run.
            let gated = tasks
                .iter()
                .find(|task| {
                    task.status == TaskStatus::Queued
                        && task.requires_approval
                        && !task.approved
                        && task
                            .dependencies
                            .iter()
                            .all(|dependency| completed_ids.contains(dependency))
                })
                .cloned();
            if let Some(mut task) = gated {
                task.transition_to(TaskStatus::Running)?;
                task.transition_to(TaskStatus::WaitingForApproval)?;
                self.db.save_task(&task).await?;
                self.event(
                    run_id,
                    "approval_requested",
                    Some(task.id),
                    Some(json!({ "title": task.title, "reason": "task requires owner approval" })),
                )
                .await?;
                if run.status != RunStatus::WaitingForApproval {
                    run.transition_to(RunStatus::WaitingForApproval)?;
                    self.db.save_run(&run).await?;
                    self.event(run_id, "run_waiting_for_approval", Some(task.id), None)
                        .await?;
                }
                return Ok(RunResult {
                    run,
                    outcome: RunOutcome::WaitingForApproval { task_id: task.id },
                });
            }

            // Pick runnable tasks: queued, or approved waiting tasks.
            let mut runnable: Vec<Task> = tasks
                .iter()
                .filter(|task| {
                    let deps_ok = task
                        .dependencies
                        .iter()
                        .all(|dependency| completed_ids.contains(dependency));
                    (task.status == TaskStatus::Queued
                        || (task.status == TaskStatus::WaitingForApproval && task.approved))
                        && deps_ok
                })
                .cloned()
                .collect();
            runnable.sort_by(|a, b| {
                b.priority
                    .cmp(&a.priority)
                    .then_with(|| a.created_at.cmp(&b.created_at))
                    .then_with(|| a.id.cmp(&b.id))
            });

            // Assign an enabled employee to each task in this batch.
            let mut batch: Vec<(Task, Employee)> = Vec::new();
            let mut used: HashSet<EmployeeId> = HashSet::new();
            for task in runnable {
                if batch.len() >= max_concurrency {
                    break;
                }
                let candidate = employees.iter().find(|employee| {
                    employee.availability == Availability::Available
                        && !used.contains(&employee.id)
                        && employee.can_take(&task.required_capabilities)
                });
                match candidate {
                    Some(employee) => {
                        used.insert(employee.id);
                        batch.push((task, employee.clone()));
                    }
                    None => {
                        let any_capable = employees.iter().any(|employee| {
                            employee.availability == Availability::Available
                                && employee.can_take(&task.required_capabilities)
                        });
                        if !any_capable {
                            let message = format!(
                                "no enabled employee can take task {:?} (requires capabilities: {})",
                                task.title,
                                if task.required_capabilities.is_empty() {
                                    "any".to_owned()
                                } else {
                                    task.required_capabilities.join(", ")
                                }
                            );
                            self.fail_run(&mut run, &message).await?;
                            return Ok(RunResult {
                                run,
                                outcome: RunOutcome::Failed,
                            });
                        }
                    }
                }
            }

            if batch.is_empty() {
                if let Some(waiting) = tasks
                    .iter()
                    .find(|task| task.status == TaskStatus::WaitingForApproval && !task.approved)
                {
                    let task_id = waiting.id;
                    if run.status != RunStatus::WaitingForApproval {
                        run.transition_to(RunStatus::WaitingForApproval)?;
                        self.db.save_run(&run).await?;
                        self.event(run_id, "run_waiting_for_approval", Some(task_id), None)
                            .await?;
                    }
                    return Ok(RunResult {
                        run,
                        outcome: RunOutcome::WaitingForApproval { task_id },
                    });
                }

                if tasks.iter().any(|task| task.status == TaskStatus::Failed) {
                    self.fail_run(&mut run, "one or more tasks failed").await?;
                    return Ok(RunResult {
                        run,
                        outcome: RunOutcome::Failed,
                    });
                }
                if tasks
                    .iter()
                    .any(|task| task.status == TaskStatus::Cancelled)
                {
                    run.transition_to(RunStatus::Cancelled)?;
                    run.error = Some("a task was cancelled".to_owned());
                    self.db.save_run(&run).await?;
                    self.event(run_id, "run_cancelled", None, None).await?;
                    self.cancel_remaining_tasks(run_id, "run cancelled").await?;
                    return Ok(RunResult {
                        run,
                        outcome: RunOutcome::Cancelled,
                    });
                }
                if tasks
                    .iter()
                    .all(|task| task.status == TaskStatus::Completed)
                {
                    run.transition_to(RunStatus::Completed)?;
                    self.db.save_run(&run).await?;
                    self.event(
                        run_id,
                        "run_completed",
                        None,
                        Some(json!({ "tasks": tasks.len() })),
                    )
                    .await?;
                    return Ok(RunResult {
                        run,
                        outcome: RunOutcome::Completed,
                    });
                }

                self.fail_run(
                    &mut run,
                    "run cannot make progress: remaining tasks have unmet dependencies",
                )
                .await?;
                return Ok(RunResult {
                    run,
                    outcome: RunOutcome::Failed,
                });
            }

            let mut futures = Vec::with_capacity(batch.len());
            for (mut task, employee) in batch {
                task.transition_to(TaskStatus::Running)?;
                task.assigned_employee_id = Some(employee.id);
                self.db.save_task(&task).await?;
                self.event(
                    run_id,
                    "employee_assigned",
                    Some(task.id),
                    Some(json!({
                        "employee": employee.name,
                        "role": employee.roles.first(),
                        "adapter": employee.adapter,
                    })),
                )
                .await?;
                self.event(run_id, "task_started", Some(task.id), None)
                    .await?;

                let Some(adapter) = adapters.get(&employee.adapter).cloned() else {
                    return Err(HarnessError::Config(format!(
                        "no adapter for employee agent {:?}",
                        employee.adapter
                    )));
                };
                let workspace = self.workspace_for(&task);
                std::fs::create_dir_all(&workspace)?;
                let timeout_seconds = task
                    .timeout_seconds
                    .unwrap_or(self.config.resources.task_timeout_seconds);
                let prompt = self.task_prompt(&run.objective, &task, &employee, &workspace);
                let request = AgentRequest {
                    run_id,
                    task_id: task.id,
                    employee_id: employee.id,
                    prompt,
                    workspace,
                    timeout: Duration::from_secs(timeout_seconds),
                };
                let context = AttemptContext {
                    run_id,
                    task,
                    adapter,
                    request,
                    verification_commands: verification_commands.clone(),
                };
                futures.push(self.execute_attempt(context));
            }

            let results = join_all(futures).await;
            for result in results {
                let _task = result?;
            }
        }
    }

    /// Approve a task that waits for approval, then continue its run.
    pub async fn approve_task(&self, task_id: TaskId) -> Result<RunResult, HarnessError> {
        let Some(mut task) = self.db.get_task(task_id).await? else {
            return Err(HarnessError::NotFound {
                entity: "task",
                id: task_id.to_string(),
            });
        };
        if task.status != TaskStatus::WaitingForApproval {
            return Err(HarnessError::InvalidInput {
                message: format!(
                    "task {task_id} is not waiting for approval (status: {})",
                    task.status.as_str()
                ),
            });
        }
        task.approved = true;
        self.db.save_task(&task).await?;
        self.event(
            task.run_id,
            "approval_approved",
            Some(task.id),
            Some(json!({ "title": task.title })),
        )
        .await?;

        let Some(mut run) = self.db.get_run(task.run_id).await? else {
            return Err(HarnessError::NotFound {
                entity: "run",
                id: task.run_id.to_string(),
            });
        };
        if run.status == RunStatus::WaitingForApproval {
            run.transition_to(RunStatus::Running)?;
            self.db.save_run(&run).await?;
            self.event(run.id, "run_resumed", Some(task.id), None)
                .await?;
        }
        self.execute_run(task.run_id).await
    }

    /// Reject a task that waits for approval and fail its run.
    pub async fn reject_task(&self, task_id: TaskId) -> Result<RunResult, HarnessError> {
        let Some(mut task) = self.db.get_task(task_id).await? else {
            return Err(HarnessError::NotFound {
                entity: "task",
                id: task_id.to_string(),
            });
        };
        if task.status != TaskStatus::WaitingForApproval {
            return Err(HarnessError::InvalidInput {
                message: format!(
                    "task {task_id} is not waiting for approval (status: {})",
                    task.status.as_str()
                ),
            });
        }
        task.error = Some("rejected by owner".to_owned());
        task.transition_to(TaskStatus::Failed)?;
        task.finished_at = Some(Utc::now());
        self.db.save_task(&task).await?;
        self.event(
            task.run_id,
            "approval_rejected",
            Some(task.id),
            Some(json!({ "title": task.title })),
        )
        .await?;

        let Some(mut run) = self.db.get_run(task.run_id).await? else {
            return Err(HarnessError::NotFound {
                entity: "run",
                id: task.run_id.to_string(),
            });
        };
        if !run.status.is_terminal() {
            if matches!(run.status, RunStatus::Paused | RunStatus::Created) {
                run.transition_to(RunStatus::Running)?;
            }
            run.transition_to(RunStatus::Failed)?;
            let message = format!("approval rejected for task {:?}", task.title);
            run.error = Some(message.clone());
            self.db.save_run(&run).await?;
            self.event(
                run.id,
                "run_failed",
                Some(task.id),
                Some(json!({ "error": message })),
            )
            .await?;
            self.cancel_remaining_tasks(run.id, "approval rejected")
                .await?;
        }
        Ok(RunResult {
            run,
            outcome: RunOutcome::Failed,
        })
    }

    /// Cancel a run and its unfinished tasks. This does not kill an agent in
    /// another process; the engine stops at the next loop check.
    pub async fn cancel_run(&self, run_id: RunId) -> Result<Run, HarnessError> {
        let Some(mut run) = self.db.get_run(run_id).await? else {
            return Err(HarnessError::NotFound {
                entity: "run",
                id: run_id.to_string(),
            });
        };
        if run.status.is_terminal() {
            return Err(HarnessError::InvalidInput {
                message: format!(
                    "run {run_id} is already finished (status: {})",
                    run.status.as_str()
                ),
            });
        }
        if run.status == RunStatus::Paused {
            run.transition_to(RunStatus::Running)?;
        }
        run.transition_to(RunStatus::Cancelled)?;
        run.error = Some("cancelled by owner".to_owned());
        self.db.save_run(&run).await?;
        self.event(
            run_id,
            "run_cancelled",
            None,
            Some(json!({ "reason": "cancelled by owner" })),
        )
        .await?;
        self.cancel_remaining_tasks(run_id, "run cancelled").await?;
        Ok(run)
    }

    /// Pause a running run.
    ///
    /// The engine stops at its next loop check, so an agent that is already
    /// running finishes its current attempt first. Continue the run with
    /// [`Harness::resume_run`] and then [`Harness::execute_run`].
    pub async fn pause_run(&self, run_id: RunId) -> Result<Run, HarnessError> {
        let Some(mut run) = self.db.get_run(run_id).await? else {
            return Err(HarnessError::NotFound {
                entity: "run",
                id: run_id.to_string(),
            });
        };
        if run.status.is_terminal() {
            return Err(HarnessError::InvalidInput {
                message: format!(
                    "run {run_id} is already finished (status: {})",
                    run.status.as_str()
                ),
            });
        }
        if run.status == RunStatus::Paused {
            return Ok(run);
        }
        if run.status != RunStatus::Running {
            let hint = if run.status == RunStatus::WaitingForApproval {
                "; approve or reject the waiting task first"
            } else {
                ""
            };
            return Err(HarnessError::InvalidInput {
                message: format!(
                    "run {run_id} cannot be paused (status: {}){hint}",
                    run.status.as_str()
                ),
            });
        }
        run.transition_to(RunStatus::Paused)?;
        self.db.save_run(&run).await?;
        self.event(
            run_id,
            "run_paused",
            None,
            Some(json!({ "reason": "paused by owner" })),
        )
        .await?;
        Ok(run)
    }

    /// Mark a paused run as running again, before [`Harness::execute_run`].
    ///
    /// A run that is already running is returned unchanged.
    pub async fn resume_run(&self, run_id: RunId) -> Result<Run, HarnessError> {
        let Some(mut run) = self.db.get_run(run_id).await? else {
            return Err(HarnessError::NotFound {
                entity: "run",
                id: run_id.to_string(),
            });
        };
        if run.status.is_terminal() {
            return Err(HarnessError::InvalidInput {
                message: format!(
                    "run {run_id} is already finished (status: {})",
                    run.status.as_str()
                ),
            });
        }
        if run.status == RunStatus::WaitingForApproval {
            return Err(HarnessError::InvalidInput {
                message: "approve or reject the waiting task first".to_owned(),
            });
        }
        if matches!(run.status, RunStatus::Paused | RunStatus::Created) {
            run.transition_to(RunStatus::Running)?;
            self.db.save_run(&run).await?;
            self.event(run_id, "run_resumed", None, None).await?;
        }
        Ok(run)
    }

    async fn persist_plan(&self, run_id: RunId, plan: &Plan) -> Result<(), HarnessError> {
        let order = topological_order(plan)?;
        self.event(
            run_id,
            "plan_accepted",
            None,
            Some(json!({ "summary": plan.summary, "tasks": plan.tasks.len() })),
        )
        .await?;

        // Create all tasks first so dependency keys can map to task IDs.
        let mut ids: HashMap<&str, TaskId> = HashMap::new();
        let mut tasks: Vec<Task> = Vec::with_capacity(order.len());
        for &index in &order {
            let spec = &plan.tasks[index];
            let mut task = Task::new(run_id, spec.title.clone(), spec.description.clone());
            task.acceptance_criteria = spec.acceptance_criteria.clone();
            task.required_capabilities = spec.required_capabilities.clone();
            task.priority = spec.priority;
            let task_text = format!(
                "{}\n{}\n{}",
                spec.title,
                spec.description,
                spec.acceptance_criteria.join("\n")
            );
            task.requires_approval =
                spec.requires_approval || self.config.security.requires_approval_for(&task_text);
            task.timeout_seconds = Some(self.config.resources.task_timeout_seconds);
            task.max_retries = self.config.resources.max_retries_per_task;
            ids.insert(spec.key.as_str(), task.id);
            tasks.push(task);
        }
        for (mut task, &index) in tasks.into_iter().zip(order.iter()) {
            let spec = &plan.tasks[index];
            task.dependencies = spec
                .depends_on
                .iter()
                .filter_map(|key| ids.get(key.as_str()).copied())
                .collect();
            self.db.save_task(&task).await?;
            self.event(
                run_id,
                "task_created",
                Some(task.id),
                Some(json!({
                    "key": spec.key,
                    "title": spec.title,
                    "depends_on": spec.depends_on,
                    "requires_approval": spec.requires_approval,
                })),
            )
            .await?;
        }
        Ok(())
    }

    fn build_adapters(
        &self,
        employees: &[Employee],
    ) -> Result<HashMap<String, Arc<dyn AgentAdapter>>, HarnessError> {
        let mut adapters = HashMap::new();
        for name in employees.iter().map(|employee| employee.adapter.clone()) {
            if adapters.contains_key(&name) {
                continue;
            }
            let adapter = build_adapter(&name, &self.config)?;
            adapters.insert(name, adapter);
        }
        Ok(adapters)
    }

    async fn execute_attempt(&self, mut ctx: AttemptContext) -> Result<Task, HarnessError> {
        let run_id = ctx.run_id;
        let task_id = ctx.task.id;
        let adapter_name = ctx.adapter.name().to_owned();

        let mut handle = match ctx.adapter.start(ctx.request.clone()).await {
            Ok(handle) => handle,
            Err(error) => {
                self.record_failure(
                    run_id,
                    &mut ctx.task,
                    format!("agent failed to start: {error}"),
                )
                .await?;
                return Ok(ctx.task);
            }
        };

        let mut session = handle.session.clone();
        self.db.save_session(&session).await?;

        let mut stdout_last_line: Option<String> = None;
        let mut output_lines = 0usize;
        let mut stored_lines = 0usize;
        let mut exit_code: Option<i32> = None;
        let mut success = false;

        while let Some(event) = handle.events.recv().await {
            match event {
                AgentEvent::Started { pid } => {
                    session.process_id = pid;
                    self.db.save_session(&session).await?;
                    self.event(
                        run_id,
                        "agent_started",
                        Some(task_id),
                        Some(json!({ "adapter": adapter_name, "pid": pid })),
                    )
                    .await?;
                }
                AgentEvent::Output { stream, line } => {
                    output_lines += 1;
                    if stream == OutputStream::Stdout {
                        stdout_last_line = Some(line.clone());
                    }
                    if stored_lines < MAX_STORED_OUTPUT_LINES {
                        stored_lines += 1;
                        self.event(
                            run_id,
                            "agent_output",
                            Some(task_id),
                            Some(json!({ "stream": stream.as_str(), "line": line })),
                        )
                        .await?;
                    } else if stored_lines == MAX_STORED_OUTPUT_LINES {
                        stored_lines += 1;
                        self.event(
                            run_id,
                            "agent_output_truncated",
                            Some(task_id),
                            Some(json!({ "stored_lines": MAX_STORED_OUTPUT_LINES })),
                        )
                        .await?;
                    }
                }
                AgentEvent::Finished {
                    exit_code: code,
                    success: ok,
                } => {
                    exit_code = code;
                    success = ok;
                }
            }
        }

        session.finish(exit_code);
        self.db.save_session(&session).await?;
        self.event(
            run_id,
            "agent_exited",
            Some(task_id),
            Some(json!({
                "adapter": adapter_name,
                "exit_code": exit_code,
                "success": success,
                "output_lines": output_lines,
            })),
        )
        .await?;

        let claim = stdout_last_line
            .as_deref()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(|line| truncate_chars(line, MAX_CLAIM_CHARS))
            .unwrap_or_else(|| "(no output)".to_owned());
        ctx.task.agent_reported_result = Some(claim);
        let exit_text = exit_code
            .map(|code| code.to_string())
            .unwrap_or_else(|| "none".to_owned());

        if !success {
            ctx.task.harness_observed_result = Some(format!(
                "agent process exited with code {exit_text}; {output_lines} output line(s)"
            ));
            let error = if exit_code.is_none() {
                format!(
                    "agent {adapter_name:?} did not exit normally (timeout or cancellation after {}s)",
                    ctx.request.timeout.as_secs()
                )
            } else {
                format!("agent {adapter_name:?} exited with code {exit_text}")
            };
            self.record_failure(run_id, &mut ctx.task, error).await?;
            return Ok(ctx.task);
        }

        let total_checks = ctx.verification_commands.len();
        let (passed_checks, first_failure) = self
            .run_verification(
                run_id,
                &mut ctx.task,
                &ctx.verification_commands,
                &ctx.request.workspace,
                self.config.resources.task_timeout_seconds,
            )
            .await?;
        let verification_note = if total_checks == 0 {
            "verification: none configured".to_owned()
        } else {
            format!("verification: {passed_checks}/{total_checks} command(s) passed")
        };
        ctx.task.harness_observed_result = Some(format!(
            "agent process exited with code {exit_text}; {output_lines} output line(s); {verification_note}"
        ));

        if let Some(failure) = first_failure {
            self.record_failure(
                run_id,
                &mut ctx.task,
                format!("verification failed: {}", truncate_chars(&failure, 300)),
            )
            .await?;
            return Ok(ctx.task);
        }

        ctx.task.error = None;
        ctx.task.transition_to(TaskStatus::Completed)?;
        self.db.save_task(&ctx.task).await?;
        self.event(
            run_id,
            "task_completed",
            Some(task_id),
            Some(json!({
                "verification_commands": total_checks,
                "verification_passed": passed_checks,
            })),
        )
        .await?;
        Ok(ctx.task)
    }

    async fn run_verification(
        &self,
        run_id: RunId,
        task: &mut Task,
        commands: &[String],
        workspace: &Path,
        timeout_seconds: u64,
    ) -> Result<(usize, Option<String>), HarnessError> {
        if commands.is_empty() {
            task.verification_evidence
                .push("no verification command configured".to_owned());
            return Ok((0, None));
        }
        let mut passed = 0usize;
        let mut first_failure = None;
        for command in commands {
            let (ok, line) = run_shell(
                command,
                workspace,
                Duration::from_secs(timeout_seconds.max(1)),
            )
            .await;
            task.verification_evidence.push(line.clone());
            if ok {
                passed += 1;
            } else if first_failure.is_none() {
                first_failure = Some(line);
            }
        }
        self.event(
            run_id,
            "verification_completed",
            Some(task.id),
            Some(json!({ "commands": commands.len(), "passed": passed })),
        )
        .await?;
        Ok((passed, first_failure))
    }

    async fn record_failure(
        &self,
        run_id: RunId,
        task: &mut Task,
        error: String,
    ) -> Result<(), HarnessError> {
        task.error = Some(error.clone());
        task.retry_count = task.retry_count.saturating_add(1);
        if task.status == TaskStatus::Running {
            task.transition_to(TaskStatus::Failed)?;
        }
        if task.retry_count <= task.max_retries {
            if task.status == TaskStatus::Failed {
                task.transition_to(TaskStatus::Retrying)?;
                task.transition_to(TaskStatus::Queued)?;
            }
            task.finished_at = None;
            self.db.save_task(task).await?;
            self.event(
                run_id,
                "task_retried",
                Some(task.id),
                Some(json!({
                    "failed_attempts": task.retry_count,
                    "max_retries": task.max_retries,
                    "error": error,
                })),
            )
            .await?;
        } else {
            task.finished_at = Some(Utc::now());
            self.db.save_task(task).await?;
            self.event(
                run_id,
                "task_failed",
                Some(task.id),
                Some(json!({
                    "error": error,
                    "failed_attempts": task.retry_count,
                })),
            )
            .await?;
        }
        Ok(())
    }

    async fn fail_run(&self, run: &mut Run, error: &str) -> Result<(), HarnessError> {
        match run.status {
            RunStatus::Completed | RunStatus::Failed | RunStatus::Cancelled => {}
            RunStatus::Created | RunStatus::Paused => {
                run.transition_to(RunStatus::Running)?;
                run.transition_to(RunStatus::Failed)?;
            }
            RunStatus::Running | RunStatus::WaitingForApproval => {
                run.transition_to(RunStatus::Failed)?;
            }
        }
        run.error = Some(error.to_owned());
        self.db.save_run(run).await?;
        self.event(run.id, "run_failed", None, Some(json!({ "error": error })))
            .await?;
        self.cancel_remaining_tasks(run.id, "run failed").await?;
        Ok(())
    }

    async fn cancel_remaining_tasks(
        &self,
        run_id: RunId,
        reason: &str,
    ) -> Result<(), HarnessError> {
        for mut task in self.db.list_tasks(run_id).await? {
            if matches!(
                task.status,
                TaskStatus::Completed | TaskStatus::Failed | TaskStatus::Cancelled
            ) {
                continue;
            }
            if !task.status.can_transition_to(TaskStatus::Cancelled) {
                continue;
            }
            task.transition_to(TaskStatus::Cancelled)?;
            if task.error.is_none() {
                task.error = Some(reason.to_owned());
            }
            self.db.save_task(&task).await?;
            self.event(
                run_id,
                "task_cancelled",
                Some(task.id),
                Some(json!({ "reason": reason })),
            )
            .await?;
        }
        Ok(())
    }

    fn workspace_for(&self, task: &Task) -> PathBuf {
        let workspace = task
            .workspace
            .as_deref()
            .unwrap_or(self.config.project.workspace.as_str());
        let base = Path::new(workspace);
        if base.is_absolute() {
            return base.to_path_buf();
        }
        let mut path = self.project_dir.clone();
        for component in base.components() {
            if component != std::path::Component::CurDir {
                path.push(component.as_os_str());
            }
        }
        path
    }

    fn task_prompt(
        &self,
        objective: &str,
        task: &Task,
        employee: &Employee,
        workspace: &Path,
    ) -> String {
        let mut prompt = format!(
            "You are {}, an AI employee ({}) in the VEYQO harness for project {:?}.\n\n\
             Objective:\n{objective}\n\n\
             Your task: {}\n{}\n",
            employee.name,
            employee.roles.join(", "),
            self.config.project.name,
            task.title,
            task.description,
        );
        if !task.acceptance_criteria.is_empty() {
            prompt.push_str("\nAcceptance criteria:\n");
            for criterion in &task.acceptance_criteria {
                prompt.push_str(&format!("- {criterion}\n"));
            }
        }
        if !task.required_capabilities.is_empty() {
            prompt.push_str(&format!(
                "\nRequired capabilities: {}\n",
                task.required_capabilities.join(", ")
            ));
        }
        prompt.push_str(&format!(
            "\nWorkspace: {}\n\
             Rules:\n\
             - Work only inside the workspace.\n\
             - Do not ask interactive questions. Complete the task and finish.\n\
             - Your last line of output is recorded as your reported result.\n\
             - The harness runs its own verification checks.\n",
            workspace.display()
        ));
        prompt
    }

    async fn event(
        &self,
        run_id: RunId,
        kind: &str,
        task_id: Option<TaskId>,
        data: Option<serde_json::Value>,
    ) -> Result<(), HarnessError> {
        let mut event = Event::new(run_id, kind);
        if let Some(task_id) = task_id {
            event = event.with_task(task_id);
        }
        if let Some(data) = data {
            event = event.with_data(data.to_string());
        }
        self.db.append_event(&event).await
    }
}

fn outcome_for(run: &Run) -> RunOutcome {
    match run.status {
        RunStatus::Completed => RunOutcome::Completed,
        RunStatus::Cancelled => RunOutcome::Cancelled,
        RunStatus::Paused => RunOutcome::Paused,
        _ => RunOutcome::Failed,
    }
}

fn truncate_chars(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(limit).collect();
    out.push_str("...");
    out
}

async fn run_shell(command: &str, workspace: &Path, timeout: Duration) -> (bool, String) {
    #[cfg(windows)]
    let mut shell = {
        let mut command_builder = Command::new("cmd");
        command_builder.args(["/C", command]);
        command_builder
    };
    #[cfg(not(windows))]
    let mut shell = {
        let mut command_builder = Command::new("sh");
        command_builder.args(["-c", command]);
        command_builder
    };
    shell
        .current_dir(workspace)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    match tokio::time::timeout(timeout, shell.output()).await {
        Ok(Ok(output)) => {
            let code = output
                .status
                .code()
                .map(|code| code.to_string())
                .unwrap_or_else(|| "none".to_owned());
            let mut combined = String::from_utf8_lossy(&output.stdout).into_owned();
            let stderr = String::from_utf8_lossy(&output.stderr);
            if !stderr.trim().is_empty() {
                if !combined.trim().is_empty() {
                    combined.push(' ');
                }
                combined.push_str(&stderr);
            }
            let tail = truncate_chars(
                &combined.split_whitespace().collect::<Vec<_>>().join(" "),
                300,
            );
            let line = if tail.is_empty() {
                format!("$ {command} -> exit {code}")
            } else {
                format!("$ {command} -> exit {code}: {tail}")
            };
            (output.status.success(), line)
        }
        Ok(Err(error)) => (false, format!("$ {command} -> failed to run: {error}")),
        Err(_) => (
            false,
            format!("$ {command} -> timed out after {}s", timeout.as_secs()),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::PlanTask;
    use std::path::PathBuf;

    fn temp_project(tag: &str) -> PathBuf {
        let unique = Utc::now().timestamp_nanos_opt().unwrap_or(0);
        let dir =
            std::env::temp_dir().join(format!("veyqo-orch-{tag}-{}-{unique}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        dir
    }

    fn config_text(extra: &str) -> String {
        format!(
            "[project]\nname = \"test-project\"\nworkspace = \"./workspace\"\n\n{extra}\n\n\
             [[employees]]\nid = \"dev\"\nrole = \"developer\"\nagent = \"fake\"\n\n\
             [[employees]]\nid = \"rev\"\nrole = \"reviewer\"\nagent = \"fake\"\n"
        )
    }

    async fn harness(text: &str, dir: &Path) -> Harness {
        let config = Config::from_toml_str(text).expect("config");
        let db = Database::open_in_memory().await.expect("db");
        Harness::new(config, db, dir.to_path_buf())
    }

    fn gated_plan() -> Plan {
        Plan {
            summary: "deploy plan".to_owned(),
            tasks: vec![
                PlanTask {
                    key: "work".to_owned(),
                    title: "Work".to_owned(),
                    description: "Do the work.".to_owned(),
                    acceptance_criteria: Vec::new(),
                    required_capabilities: Vec::new(),
                    depends_on: Vec::new(),
                    priority: 1,
                    requires_approval: false,
                },
                PlanTask {
                    key: "deploy".to_owned(),
                    title: "Deploy".to_owned(),
                    description: "Deploy the result.".to_owned(),
                    acceptance_criteria: Vec::new(),
                    required_capabilities: Vec::new(),
                    depends_on: vec!["work".to_owned()],
                    priority: 0,
                    requires_approval: true,
                },
            ],
        }
    }

    #[tokio::test]
    async fn full_workflow_completes_and_records_evidence() {
        let dir = temp_project("full");
        let text = config_text("[verification]\ncommands = [\"echo verified\"]");
        let harness = harness(&text, &dir).await;

        let result = harness
            .run_objective("Build an auth system")
            .await
            .expect("run");
        assert_eq!(result.outcome, RunOutcome::Completed);
        assert_eq!(result.run.status, RunStatus::Completed);

        let tasks = harness.db().list_tasks(result.run.id).await.expect("tasks");
        assert_eq!(tasks.len(), 2);
        assert!(
            tasks
                .iter()
                .all(|task| task.status == TaskStatus::Completed)
        );
        for task in &tasks {
            assert!(task.agent_reported_result.is_some());
            assert!(
                task.harness_observed_result
                    .as_deref()
                    .is_some_and(|text| text.contains("verification: 1/1"))
            );
            assert!(
                task.verification_evidence
                    .iter()
                    .any(|line| line.contains("echo verified") && line.contains("verified"))
            );
            let sessions = harness.db().list_sessions(task.id).await.expect("sessions");
            assert_eq!(sessions.len(), 1);
            assert_eq!(sessions[0].exit_code, Some(0));
        }

        let events = harness
            .db()
            .list_events(result.run.id)
            .await
            .expect("events");
        let kinds: Vec<&str> = events.iter().map(|event| event.kind.as_str()).collect();
        for expected in [
            "run_created",
            "run_started",
            "plan_accepted",
            "task_created",
            "task_queued",
            "employee_assigned",
            "task_started",
            "agent_started",
            "agent_output",
            "agent_exited",
            "verification_completed",
            "task_completed",
            "run_completed",
        ] {
            assert!(kinds.contains(&expected), "missing event {expected}");
        }

        let report = crate::report::render_report(&result.run, &tasks);
        assert!(report.contains("VEYQO EXECUTION REPORT"));
        assert!(report.contains("Agent claim:"));
        assert!(report.contains("Harness observed:"));
        assert!(report.contains("Verification:"));
        assert!(report.contains("- None."));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn fake_failure_retries_then_fails_run() {
        let dir = temp_project("retry");
        let text = config_text("[resources]\nmax_retries_per_task = 1");
        let harness = harness(&text, &dir).await;

        let result = harness
            .run_objective("Fix the bug FAKE_FAIL now")
            .await
            .expect("run");
        assert_eq!(result.outcome, RunOutcome::Failed);
        assert_eq!(result.run.status, RunStatus::Failed);

        let tasks = harness.db().list_tasks(result.run.id).await.expect("tasks");
        let work = tasks
            .iter()
            .find(|task| task.title.starts_with("Work"))
            .expect("work task");
        assert_eq!(work.status, TaskStatus::Failed);
        assert_eq!(work.retry_count, 2);
        assert!(
            work.error
                .as_deref()
                .is_some_and(|error| error.contains("exited with code 1"))
        );
        let review = tasks
            .iter()
            .find(|task| task.title.starts_with("Review"))
            .expect("review task");
        assert_eq!(review.status, TaskStatus::Cancelled);

        let events = harness
            .db()
            .list_events(result.run.id)
            .await
            .expect("events");
        let retried = events
            .iter()
            .filter(|event| event.kind == "task_retried")
            .count();
        assert_eq!(retried, 1);
        assert!(events.iter().any(|event| event.kind == "task_failed"));
        assert!(events.iter().any(|event| event.kind == "run_failed"));

        let report = crate::report::render_report(&result.run, &tasks);
        assert!(report.contains("Unresolved:"));
        assert!(report.contains("failed"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn verification_failure_fails_task() {
        let dir = temp_project("verify");
        let text = config_text(
            "[resources]\nmax_retries_per_task = 0\n\n[verification]\ncommands = [\"exit 7\"]",
        );
        let harness = harness(&text, &dir).await;

        let result = harness.run_objective("Do something").await.expect("run");
        assert_eq!(result.outcome, RunOutcome::Failed);

        let tasks = harness.db().list_tasks(result.run.id).await.expect("tasks");
        let work = tasks
            .iter()
            .find(|task| task.title.starts_with("Work"))
            .expect("work task");
        assert_eq!(work.status, TaskStatus::Failed);
        assert!(
            work.error
                .as_deref()
                .is_some_and(|error| error.contains("verification failed"))
        );
        assert!(
            work.verification_evidence
                .iter()
                .any(|line| line.starts_with("$ exit 7 -> exit 7"))
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn approval_gate_waits_then_approve_completes() {
        let dir = temp_project("approve");
        let text = config_text("");
        let harness = harness(&text, &dir).await;

        let result = harness
            .run_plan("Ship it", gated_plan())
            .await
            .expect("run");
        assert_eq!(result.run.status, RunStatus::WaitingForApproval);
        let task_id = match result.outcome {
            RunOutcome::WaitingForApproval { task_id } => task_id,
            other => panic!("unexpected outcome: {other:?}"),
        };

        let tasks = harness.db().list_tasks(result.run.id).await.expect("tasks");
        let deploy = tasks
            .iter()
            .find(|task| task.id == task_id)
            .expect("deploy");
        assert_eq!(deploy.title, "Deploy");
        assert_eq!(deploy.status, TaskStatus::WaitingForApproval);
        assert!(!deploy.approved);
        let work = tasks
            .iter()
            .find(|task| task.title == "Work")
            .expect("work");
        assert_eq!(work.status, TaskStatus::Completed);

        let resumed = harness.approve_task(task_id).await.expect("approve");
        assert_eq!(resumed.outcome, RunOutcome::Completed);
        assert_eq!(resumed.run.status, RunStatus::Completed);

        let tasks = harness.db().list_tasks(result.run.id).await.expect("tasks");
        let deploy = tasks
            .iter()
            .find(|task| task.id == task_id)
            .expect("deploy");
        assert!(deploy.approved);
        assert_eq!(deploy.status, TaskStatus::Completed);

        let events = harness
            .db()
            .list_events(result.run.id)
            .await
            .expect("events");
        let kinds: Vec<&str> = events.iter().map(|event| event.kind.as_str()).collect();
        assert!(kinds.contains(&"approval_requested"));
        assert!(kinds.contains(&"approval_approved"));
        assert!(kinds.contains(&"run_waiting_for_approval"));
        assert!(kinds.contains(&"run_resumed"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn rejecting_approval_fails_run() {
        let dir = temp_project("reject");
        let text = config_text("");
        let harness = harness(&text, &dir).await;

        let result = harness
            .run_plan("Ship it", gated_plan())
            .await
            .expect("run");
        let task_id = match result.outcome {
            RunOutcome::WaitingForApproval { task_id } => task_id,
            other => panic!("unexpected outcome: {other:?}"),
        };

        let rejected = harness.reject_task(task_id).await.expect("reject");
        assert_eq!(rejected.outcome, RunOutcome::Failed);
        assert_eq!(rejected.run.status, RunStatus::Failed);

        let tasks = harness
            .db()
            .list_tasks(rejected.run.id)
            .await
            .expect("tasks");
        let deploy = tasks
            .iter()
            .find(|task| task.id == task_id)
            .expect("deploy");
        assert_eq!(deploy.status, TaskStatus::Failed);
        assert_eq!(deploy.error.as_deref(), Some("rejected by owner"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn cancel_run_marks_unfinished_tasks_cancelled() {
        let dir = temp_project("cancel");
        let text = config_text("");
        let harness = harness(&text, &dir).await;

        let result = harness
            .run_plan("Ship it", gated_plan())
            .await
            .expect("run");
        assert_eq!(result.run.status, RunStatus::WaitingForApproval);

        let cancelled = harness.cancel_run(result.run.id).await.expect("cancel");
        assert_eq!(cancelled.status, RunStatus::Cancelled);
        assert_eq!(cancelled.error.as_deref(), Some("cancelled by owner"));

        let tasks = harness.db().list_tasks(result.run.id).await.expect("tasks");
        let deploy = tasks
            .iter()
            .find(|task| task.title == "Deploy")
            .expect("deploy");
        assert_eq!(deploy.status, TaskStatus::Cancelled);
        let work = tasks
            .iter()
            .find(|task| task.title == "Work")
            .expect("work");
        assert_eq!(work.status, TaskStatus::Completed);

        assert!(harness.cancel_run(result.run.id).await.is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn boss_uses_model_provider_when_configured() {
        let dir = temp_project("boss");
        let text = config_text("[boss]\nprovider = \"fake\"\nmodel = \"fake-model\"");
        let harness = harness(&text, &dir).await;

        let result = harness
            .run_objective("Build an auth system")
            .await
            .expect("run");
        assert_eq!(result.outcome, RunOutcome::Completed);

        let tasks = harness.db().list_tasks(result.run.id).await.expect("tasks");
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].title, "Do the work");

        let events = harness
            .db()
            .list_events(result.run.id)
            .await
            .expect("events");
        let accepted = events
            .iter()
            .find(|event| event.kind == "plan_accepted")
            .expect("plan_accepted");
        assert!(
            accepted
                .data
                .as_deref()
                .is_some_and(|data| data.contains("Fake model plan"))
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn security_policy_gates_sensitive_task_text() {
        let dir = temp_project("policy");
        let plan = Plan {
            summary: "policy plan".to_owned(),
            tasks: vec![PlanTask {
                key: "deploy".to_owned(),
                title: "Deploy the service".to_owned(),
                description: "Push to production.".to_owned(),
                acceptance_criteria: Vec::new(),
                required_capabilities: Vec::new(),
                depends_on: Vec::new(),
                priority: 1,
                requires_approval: false,
            }],
        };
        let first = harness(&config_text(""), &dir).await;
        let result = first.run_plan("Launch", plan.clone()).await.expect("plan");
        assert!(matches!(
            result.outcome,
            RunOutcome::WaitingForApproval { .. }
        ));
        let tasks = first.db().list_tasks(result.run.id).await.expect("tasks");
        assert!(tasks[0].requires_approval);

        // Turning the policy off lets the same task run without approval.
        let relaxed = config_text(
            "[security]\nrequire_approval_for_destructive_commands = false\nrequire_approval_for_deployment = false\nrequire_approval_for_external_network_access = false",
        );
        let dir2 = temp_project("policy-off");
        let harness = harness(&relaxed, &dir2).await;
        let result = harness.run_plan("Launch", plan).await.expect("plan");
        assert_eq!(result.outcome, RunOutcome::Completed);

        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&dir2);
    }

    #[tokio::test]
    async fn model_backed_employees_complete_a_run() {
        let dir = temp_project("model-agent");
        let text = r#"
[project]
name = "test-project"
workspace = "./workspace"

[boss]
provider = "fake"
model = "fake-model"

[[employees]]
id = "dev"
role = "developer"
agent = "model"
"#;
        let harness = harness(text, &dir).await;
        let result = harness
            .run_objective("Build an auth system")
            .await
            .expect("run");
        assert_eq!(result.outcome, RunOutcome::Completed);
        let tasks = harness.db().list_tasks(result.run.id).await.expect("tasks");
        assert!(!tasks.is_empty());
        for task in &tasks {
            assert_eq!(task.status, TaskStatus::Completed);
            assert!(task.agent_reported_result.is_some());
            let sessions = harness.db().list_sessions(task.id).await.expect("sessions");
            assert_eq!(sessions.len(), 1);
            assert_eq!(sessions[0].adapter, "model");
            assert_eq!(sessions[0].exit_code, Some(0));
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn pause_and_resume_a_run() {
        let dir = temp_project("pause");
        let text = config_text("");
        let harness = harness(&text, &dir).await;

        let run = harness.create_run("Build a small app").await.expect("run");
        assert_eq!(run.status, RunStatus::Running);

        let paused = harness.pause_run(run.id).await.expect("pause");
        assert_eq!(paused.status, RunStatus::Paused);

        // Pausing again is safe, and a paused run does not execute itself.
        let again = harness.pause_run(run.id).await.expect("pause twice");
        assert_eq!(again.status, RunStatus::Paused);
        let result = harness.execute_run(run.id).await.expect("paused execute");
        assert_eq!(result.outcome, RunOutcome::Paused);
        assert_eq!(result.run.status, RunStatus::Paused);

        // Resume marks the run as running, and executing it completes it.
        let resumed = harness.resume_run(run.id).await.expect("resume");
        assert_eq!(resumed.status, RunStatus::Running);
        let result = harness.execute_run(run.id).await.expect("execute resumed");
        assert_eq!(result.outcome, RunOutcome::Completed);
        assert_eq!(result.run.status, RunStatus::Completed);

        let events = harness.db().list_events(run.id).await.expect("events");
        let kinds: Vec<&str> = events.iter().map(|event| event.kind.as_str()).collect();
        assert!(kinds.contains(&"run_paused"), "events: {kinds:?}");
        assert!(kinds.contains(&"run_resumed"), "events: {kinds:?}");

        // A finished run cannot be paused or resumed.
        assert!(harness.pause_run(run.id).await.is_err());
        assert!(harness.resume_run(run.id).await.is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn waiting_run_cannot_be_paused() {
        let dir = temp_project("pause-wait");
        let text = config_text("");
        let harness = harness(&text, &dir).await;
        let result = harness
            .run_plan("Ship it", gated_plan())
            .await
            .expect("plan");
        assert!(matches!(
            result.outcome,
            RunOutcome::WaitingForApproval { .. }
        ));
        let error = harness
            .pause_run(result.run.id)
            .await
            .expect_err("cannot pause");
        assert!(matches!(error, HarnessError::InvalidInput { .. }));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn run_without_enabled_employees_fails_cleanly() {
        let dir = temp_project("empty");
        let text = "[project]\nname = \"test-project\"\nworkspace = \"./workspace\"\n";
        let harness = harness(text, &dir).await;
        let error = harness
            .run_objective("Do something")
            .await
            .expect_err("no employees");
        assert!(matches!(error, HarnessError::InvalidInput { .. }));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
