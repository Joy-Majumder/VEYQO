//! Task record and its state transitions.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::error::HarnessError;
use crate::ids::{EmployeeId, RunId, TaskId};
use crate::status::TaskStatus;

/// A unit of work inside a run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Task {
    /// Unique task identifier.
    pub id: TaskId,
    /// Run that owns this task.
    pub run_id: RunId,
    /// Parent task, if this task was delegated.
    pub parent_task_id: Option<TaskId>,
    /// Short task title.
    pub title: String,
    /// Full task description.
    pub description: String,
    /// Conditions that the result must meet.
    pub acceptance_criteria: Vec<String>,
    /// Capabilities an employee needs for this task.
    pub required_capabilities: Vec<String>,
    /// Assigned employee, if any.
    pub assigned_employee_id: Option<EmployeeId>,
    /// Tasks that must finish before this task can start.
    pub dependencies: Vec<TaskId>,
    /// Priority. Higher values run first.
    pub priority: u8,
    /// Workspace or worktree reference.
    pub workspace: Option<String>,
    /// Current lifecycle state.
    pub status: TaskStatus,
    /// Time the task was created.
    pub created_at: DateTime<Utc>,
    /// Time the task started running.
    pub started_at: Option<DateTime<Utc>>,
    /// Time the task reached a terminal state.
    pub finished_at: Option<DateTime<Utc>>,
    /// Timeout for one attempt, in seconds.
    pub timeout_seconds: Option<u64>,
    /// Number of failed attempts so far.
    pub retry_count: u32,
    /// Maximum number of retries allowed.
    pub max_retries: u32,
    /// What the agent says happened. Not verified.
    pub agent_reported_result: Option<String>,
    /// What the harness observed.
    pub harness_observed_result: Option<String>,
    /// Evidence from checks run by the harness.
    pub verification_evidence: Vec<String>,
    /// Error text from the last failure.
    pub error: Option<String>,
}

impl Task {
    /// Create a task in the `created` state.
    pub fn new(run_id: RunId, title: impl Into<String>, description: impl Into<String>) -> Self {
        Self {
            id: TaskId::new(),
            run_id,
            parent_task_id: None,
            title: title.into(),
            description: description.into(),
            acceptance_criteria: Vec::new(),
            required_capabilities: Vec::new(),
            assigned_employee_id: None,
            dependencies: Vec::new(),
            priority: 0,
            workspace: None,
            status: TaskStatus::Created,
            created_at: Utc::now(),
            started_at: None,
            finished_at: None,
            timeout_seconds: None,
            retry_count: 0,
            max_retries: 0,
            agent_reported_result: None,
            harness_observed_result: None,
            verification_evidence: Vec::new(),
            error: None,
        }
    }

    /// Change the task state if the state machine allows it.
    pub fn transition_to(&mut self, next: TaskStatus) -> Result<(), HarnessError> {
        if !self.status.can_transition_to(next) {
            return Err(HarnessError::InvalidTransition {
                from: self.status.as_str(),
                to: next.as_str(),
            });
        }

        let now = Utc::now();
        if next == TaskStatus::Running && self.started_at.is_none() {
            self.started_at = Some(now);
        }
        if next == TaskStatus::Completed || next == TaskStatus::Cancelled {
            self.finished_at = Some(now);
        }

        self.status = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_task_starts_as_created() {
        let task = Task::new(RunId::new(), "Write docs", "Describe the CLI");
        assert_eq!(task.status, TaskStatus::Created);
        assert!(task.started_at.is_none());
        assert_eq!(task.retry_count, 0);
    }

    #[test]
    fn transition_sets_timestamps() {
        let mut task = Task::new(RunId::new(), "Build", "Build the app");
        task.transition_to(TaskStatus::Queued).expect("queued");
        task.transition_to(TaskStatus::Running).expect("running");
        assert!(task.started_at.is_some());
        assert!(task.finished_at.is_none());

        task.transition_to(TaskStatus::Completed)
            .expect("completed");
        assert!(task.finished_at.is_some());
    }

    #[test]
    fn invalid_transition_returns_error() {
        let mut task = Task::new(RunId::new(), "Build", "Build the app");
        let err = task
            .transition_to(TaskStatus::Completed)
            .expect_err("rejected");
        assert!(matches!(err, HarnessError::InvalidTransition { .. }));
        assert_eq!(task.status, TaskStatus::Created);
    }

    #[test]
    fn task_round_trips_through_json() {
        let task = Task::new(RunId::new(), "Build", "Build the app");
        let json = serde_json::to_string(&task).expect("serialize task");
        let parsed: Task = serde_json::from_str(&json).expect("deserialize task");
        assert_eq!(task, parsed);
    }
}
