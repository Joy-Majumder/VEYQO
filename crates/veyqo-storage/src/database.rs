//! SQLite database handle and record persistence.

use std::collections::HashMap;
use std::path::Path;
use std::str::FromStr;
use std::time::Duration;

use chrono::{DateTime, SecondsFormat, Utc};
use sqlx::SqlitePool;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use veyqo_core::{
    EmployeeId, Event, EventId, HarnessError, Run, RunId, RunStatus, Task, TaskId, TaskStatus,
};

use crate::migrations;

/// Convert a database error into a harness storage error.
pub(crate) fn storage_error(error: sqlx::Error) -> HarnessError {
    HarnessError::Storage(error.to_string())
}

/// Format a UTC timestamp for storage in a fixed-width sortable form.
pub(crate) fn format_time(time: DateTime<Utc>) -> String {
    time.to_rfc3339_opts(SecondsFormat::Nanos, true)
}

fn parse_time(text: &str) -> Result<DateTime<Utc>, HarnessError> {
    DateTime::parse_from_rfc3339(text)
        .map(|time| time.with_timezone(&Utc))
        .map_err(|error| HarnessError::Storage(format!("invalid timestamp in database: {error}")))
}

fn parse_id<T>(text: &str, field: &str) -> Result<T, HarnessError>
where
    T: FromStr<Err = HarnessError>,
{
    text.parse()
        .map_err(|error: HarnessError| HarnessError::Storage(format!("invalid {field}: {error}")))
}

fn encode_list(values: &[String]) -> Result<String, HarnessError> {
    serde_json::to_string(values)
        .map_err(|error| HarnessError::Storage(format!("cannot encode list: {error}")))
}

fn decode_list(text: &str) -> Result<Vec<String>, HarnessError> {
    serde_json::from_str(text)
        .map_err(|error| HarnessError::Storage(format!("invalid list in database: {error}")))
}

/// SQLite storage for runs, tasks, and events.
#[derive(Debug, Clone)]
pub struct Database {
    pool: SqlitePool,
}

impl Database {
    /// Open a SQLite file, create it if missing, and apply migrations.
    pub async fn open(path: impl AsRef<Path>) -> Result<Self, HarnessError> {
        let path = path.as_ref();
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }

        let options = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .foreign_keys(true)
            .busy_timeout(Duration::from_secs(5));
        let pool = SqlitePoolOptions::new()
            .max_connections(4)
            .connect_with(options)
            .await
            .map_err(storage_error)?;

        Self::from_pool(pool).await
    }

    /// Open a temporary in-memory database and apply migrations.
    pub async fn open_in_memory() -> Result<Self, HarnessError> {
        let options = SqliteConnectOptions::new()
            .in_memory(true)
            .foreign_keys(true);
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
            .map_err(storage_error)?;

        Self::from_pool(pool).await
    }

    async fn from_pool(pool: SqlitePool) -> Result<Self, HarnessError> {
        migrations::migrate(&pool).await?;
        Ok(Self { pool })
    }

    /// Close all database connections.
    pub async fn close(&self) {
        self.pool.close().await;
    }

    /// Insert a run or update the existing row with the same ID.
    pub async fn save_run(&self, run: &Run) -> Result<(), HarnessError> {
        sqlx::query(
            "INSERT INTO runs (id, objective, status, created_at, started_at, finished_at, error)
             VALUES (?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(id) DO UPDATE SET
                objective = excluded.objective,
                status = excluded.status,
                started_at = excluded.started_at,
                finished_at = excluded.finished_at,
                error = excluded.error",
        )
        .bind(run.id.to_string())
        .bind(&run.objective)
        .bind(run.status.as_str())
        .bind(format_time(run.created_at))
        .bind(run.started_at.map(format_time))
        .bind(run.finished_at.map(format_time))
        .bind(&run.error)
        .execute(&self.pool)
        .await
        .map_err(storage_error)?;
        Ok(())
    }

    /// Find a run by ID.
    pub async fn get_run(&self, id: RunId) -> Result<Option<Run>, HarnessError> {
        let row: Option<RunRow> = sqlx::query_as(
            "SELECT id, objective, status, created_at, started_at, finished_at, error
             FROM runs WHERE id = ?",
        )
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(storage_error)?;

        row.map(RunRow::into_run).transpose()
    }

    /// List all runs, newest first.
    pub async fn list_runs(&self) -> Result<Vec<Run>, HarnessError> {
        let rows: Vec<RunRow> = sqlx::query_as(
            "SELECT id, objective, status, created_at, started_at, finished_at, error
             FROM runs ORDER BY created_at DESC, rowid DESC",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(storage_error)?;

        rows.into_iter().map(RunRow::into_run).collect()
    }

    /// Insert a task or update the existing row with the same ID.
    ///
    /// Dependencies are replaced with the task's current dependency list.
    pub async fn save_task(&self, task: &Task) -> Result<(), HarnessError> {
        let mut tx = self.pool.begin().await.map_err(storage_error)?;

        sqlx::query(
            "INSERT INTO tasks (
                id, run_id, parent_task_id, title, description, acceptance_criteria,
                required_capabilities, assigned_employee_id, priority, workspace, status,
                created_at, started_at, finished_at, timeout_seconds, retry_count,
                max_retries, agent_reported_result, harness_observed_result,
                verification_evidence, error
             )
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(id) DO UPDATE SET
                run_id = excluded.run_id,
                parent_task_id = excluded.parent_task_id,
                title = excluded.title,
                description = excluded.description,
                acceptance_criteria = excluded.acceptance_criteria,
                required_capabilities = excluded.required_capabilities,
                assigned_employee_id = excluded.assigned_employee_id,
                priority = excluded.priority,
                workspace = excluded.workspace,
                status = excluded.status,
                started_at = excluded.started_at,
                finished_at = excluded.finished_at,
                timeout_seconds = excluded.timeout_seconds,
                retry_count = excluded.retry_count,
                max_retries = excluded.max_retries,
                agent_reported_result = excluded.agent_reported_result,
                harness_observed_result = excluded.harness_observed_result,
                verification_evidence = excluded.verification_evidence,
                error = excluded.error",
        )
        .bind(task.id.to_string())
        .bind(task.run_id.to_string())
        .bind(task.parent_task_id.map(|id| id.to_string()))
        .bind(&task.title)
        .bind(&task.description)
        .bind(encode_list(&task.acceptance_criteria)?)
        .bind(encode_list(&task.required_capabilities)?)
        .bind(task.assigned_employee_id.map(|id| id.to_string()))
        .bind(task.priority)
        .bind(&task.workspace)
        .bind(task.status.as_str())
        .bind(format_time(task.created_at))
        .bind(task.started_at.map(format_time))
        .bind(task.finished_at.map(format_time))
        .bind(task.timeout_seconds.map(|value| value as i64))
        .bind(task.retry_count)
        .bind(task.max_retries)
        .bind(&task.agent_reported_result)
        .bind(&task.harness_observed_result)
        .bind(encode_list(&task.verification_evidence)?)
        .bind(&task.error)
        .execute(&mut *tx)
        .await
        .map_err(storage_error)?;

        sqlx::query("DELETE FROM task_dependencies WHERE task_id = ?")
            .bind(task.id.to_string())
            .execute(&mut *tx)
            .await
            .map_err(storage_error)?;
        for (position, dependency) in task.dependencies.iter().enumerate() {
            sqlx::query(
                "INSERT OR IGNORE INTO task_dependencies
                    (task_id, depends_on_task_id, position)
                 VALUES (?, ?, ?)",
            )
            .bind(task.id.to_string())
            .bind(dependency.to_string())
            .bind(position as i64)
            .execute(&mut *tx)
            .await
            .map_err(storage_error)?;
        }

        tx.commit().await.map_err(storage_error)?;
        Ok(())
    }

    /// Find a task by ID, including its dependencies.
    pub async fn get_task(&self, id: TaskId) -> Result<Option<Task>, HarnessError> {
        let row: Option<TaskRow> = sqlx::query_as(TASK_SELECT_BY_ID)
            .bind(id.to_string())
            .fetch_optional(&self.pool)
            .await
            .map_err(storage_error)?;
        let Some(row) = row else {
            return Ok(None);
        };

        let dependency_rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT task_id, depends_on_task_id FROM task_dependencies
             WHERE task_id = ? ORDER BY position",
        )
        .bind(id.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(storage_error)?;
        let dependencies = parse_dependencies(dependency_rows)?;

        let dependencies = dependencies.get(&id).cloned().unwrap_or_default();
        row.into_task(dependencies).map(Some)
    }

    /// List all tasks in a run, oldest first, including their dependencies.
    pub async fn list_tasks(&self, run_id: RunId) -> Result<Vec<Task>, HarnessError> {
        let rows: Vec<TaskRow> = sqlx::query_as(
            "SELECT id, run_id, parent_task_id, title, description, acceptance_criteria,
                required_capabilities, assigned_employee_id, priority, workspace, status,
                created_at, started_at, finished_at, timeout_seconds, retry_count,
                max_retries, agent_reported_result, harness_observed_result,
                verification_evidence, error
             FROM tasks WHERE run_id = ? ORDER BY created_at ASC, rowid ASC",
        )
        .bind(run_id.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(storage_error)?;

        if rows.is_empty() {
            return Ok(Vec::new());
        }

        let dependency_rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT d.task_id, d.depends_on_task_id
             FROM task_dependencies d
             JOIN tasks t ON t.id = d.task_id
             WHERE t.run_id = ?
             ORDER BY d.task_id, d.position",
        )
        .bind(run_id.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(storage_error)?;
        let mut dependencies = parse_dependencies(dependency_rows)?;

        rows.into_iter()
            .map(|row| {
                let id: TaskId = parse_id(&row.id, "task id")?;
                let task_dependencies = dependencies.remove(&id).unwrap_or_default();
                row.into_task(task_dependencies)
            })
            .collect()
    }

    /// Append one event to the event log.
    pub async fn append_event(&self, event: &Event) -> Result<(), HarnessError> {
        sqlx::query(
            "INSERT INTO events (id, run_id, task_id, kind, data, created_at)
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(event.id.to_string())
        .bind(event.run_id.to_string())
        .bind(event.task_id.map(|id| id.to_string()))
        .bind(&event.kind)
        .bind(&event.data)
        .bind(format_time(event.created_at))
        .execute(&self.pool)
        .await
        .map_err(storage_error)?;
        Ok(())
    }

    /// List the events of a run in the order they were recorded.
    pub async fn list_events(&self, run_id: RunId) -> Result<Vec<Event>, HarnessError> {
        let rows: Vec<EventRow> = sqlx::query_as(
            "SELECT id, run_id, task_id, kind, data, created_at
             FROM events WHERE run_id = ? ORDER BY created_at ASC, rowid ASC",
        )
        .bind(run_id.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(storage_error)?;

        rows.into_iter().map(EventRow::into_event).collect()
    }
}

const TASK_SELECT_BY_ID: &str = "SELECT id, run_id, parent_task_id, title, description,
        acceptance_criteria, required_capabilities, assigned_employee_id, priority, workspace,
        status, created_at, started_at, finished_at, timeout_seconds, retry_count, max_retries,
        agent_reported_result, harness_observed_result, verification_evidence, error
     FROM tasks WHERE id = ?";

fn parse_dependencies(
    rows: Vec<(String, String)>,
) -> Result<HashMap<TaskId, Vec<TaskId>>, HarnessError> {
    let mut map: HashMap<TaskId, Vec<TaskId>> = HashMap::new();
    for (task_id, depends_on) in rows {
        let task_id: TaskId = parse_id(&task_id, "task id")?;
        let depends_on: TaskId = parse_id(&depends_on, "dependency task id")?;
        map.entry(task_id).or_default().push(depends_on);
    }
    Ok(map)
}

#[derive(sqlx::FromRow)]
struct RunRow {
    id: String,
    objective: String,
    status: String,
    created_at: String,
    started_at: Option<String>,
    finished_at: Option<String>,
    error: Option<String>,
}

impl RunRow {
    fn into_run(self) -> Result<Run, HarnessError> {
        Ok(Run {
            id: parse_id(&self.id, "run id")?,
            objective: self.objective,
            status: parse_id::<RunStatus>(&self.status, "run status")?,
            created_at: parse_time(&self.created_at)?,
            started_at: self.started_at.as_deref().map(parse_time).transpose()?,
            finished_at: self.finished_at.as_deref().map(parse_time).transpose()?,
            error: self.error,
        })
    }
}

#[derive(sqlx::FromRow)]
struct TaskRow {
    id: String,
    run_id: String,
    parent_task_id: Option<String>,
    title: String,
    description: String,
    acceptance_criteria: String,
    required_capabilities: String,
    assigned_employee_id: Option<String>,
    priority: u8,
    workspace: Option<String>,
    status: String,
    created_at: String,
    started_at: Option<String>,
    finished_at: Option<String>,
    timeout_seconds: Option<i64>,
    retry_count: u32,
    max_retries: u32,
    agent_reported_result: Option<String>,
    harness_observed_result: Option<String>,
    verification_evidence: String,
    error: Option<String>,
}

impl TaskRow {
    fn into_task(self, dependencies: Vec<TaskId>) -> Result<Task, HarnessError> {
        Ok(Task {
            id: parse_id(&self.id, "task id")?,
            run_id: parse_id(&self.run_id, "run id")?,
            parent_task_id: self
                .parent_task_id
                .as_deref()
                .map(|text| parse_id(text, "parent task id"))
                .transpose()?,
            title: self.title,
            description: self.description,
            acceptance_criteria: decode_list(&self.acceptance_criteria)?,
            required_capabilities: decode_list(&self.required_capabilities)?,
            assigned_employee_id: self
                .assigned_employee_id
                .as_deref()
                .map(|text| parse_id::<EmployeeId>(text, "employee id"))
                .transpose()?,
            dependencies,
            priority: self.priority,
            workspace: self.workspace,
            status: parse_id::<TaskStatus>(&self.status, "task status")?,
            created_at: parse_time(&self.created_at)?,
            started_at: self.started_at.as_deref().map(parse_time).transpose()?,
            finished_at: self.finished_at.as_deref().map(parse_time).transpose()?,
            timeout_seconds: self
                .timeout_seconds
                .map(|value| {
                    u64::try_from(value).map_err(|_| {
                        HarnessError::Storage(format!(
                            "invalid timeout_seconds in database: {value}"
                        ))
                    })
                })
                .transpose()?,
            retry_count: self.retry_count,
            max_retries: self.max_retries,
            agent_reported_result: self.agent_reported_result,
            harness_observed_result: self.harness_observed_result,
            verification_evidence: decode_list(&self.verification_evidence)?,
            error: self.error,
        })
    }
}

#[derive(sqlx::FromRow)]
struct EventRow {
    id: String,
    run_id: String,
    task_id: Option<String>,
    kind: String,
    data: Option<String>,
    created_at: String,
}

impl EventRow {
    fn into_event(self) -> Result<Event, HarnessError> {
        Ok(Event {
            id: parse_id::<EventId>(&self.id, "event id")?,
            run_id: parse_id(&self.run_id, "run id")?,
            task_id: self
                .task_id
                .as_deref()
                .map(|text| parse_id(text, "task id"))
                .transpose()?,
            kind: self.kind,
            data: self.data,
            created_at: parse_time(&self.created_at)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use veyqo_core::TaskStatus;

    fn sample_task(run_id: RunId) -> Task {
        let mut task = Task::new(run_id, "Build API", "Create the auth API");
        task.parent_task_id = Some(TaskId::new());
        task.acceptance_criteria = vec!["tests pass".to_owned()];
        task.required_capabilities = vec!["rust".to_owned()];
        task.assigned_employee_id = Some(EmployeeId::new());
        task.priority = 5;
        task.workspace = Some("worktrees/auth".to_owned());
        task.timeout_seconds = Some(1800);
        task.max_retries = 2;
        task.dependencies = vec![TaskId::new(), TaskId::new()];
        task.verification_evidence = vec!["cargo test: exit 0".to_owned()];
        task
    }

    #[tokio::test]
    async fn run_round_trip_and_update() {
        let db = Database::open_in_memory().await.expect("open database");
        let mut run = Run::new("Build a secure authentication system");
        db.save_run(&run).await.expect("save run");

        let loaded = db
            .get_run(run.id)
            .await
            .expect("get run")
            .expect("run exists");
        assert_eq!(loaded, run);

        run.transition_to(RunStatus::Running).expect("running");
        run.transition_to(RunStatus::Failed).expect("failed");
        run.error = Some("model unavailable".to_owned());
        db.save_run(&run).await.expect("update run");

        let loaded = db
            .get_run(run.id)
            .await
            .expect("get run")
            .expect("run exists");
        assert_eq!(loaded, run);
        assert_eq!(loaded.status, RunStatus::Failed);

        let missing = db.get_run(RunId::new()).await.expect("query missing");
        assert!(missing.is_none());
    }

    #[tokio::test]
    async fn list_runs_returns_newest_first() {
        let db = Database::open_in_memory().await.expect("open database");
        let first = Run::new("First");
        let second = Run::new("Second");
        db.save_run(&first).await.expect("save first");
        db.save_run(&second).await.expect("save second");

        let runs = db.list_runs().await.expect("list runs");
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[0].id, second.id);
        assert_eq!(runs[1].id, first.id);
    }

    #[tokio::test]
    async fn task_round_trip_keeps_all_fields() {
        let db = Database::open_in_memory().await.expect("open database");
        let run = Run::new("Objective");
        db.save_run(&run).await.expect("save run");

        let mut task = sample_task(run.id);
        task.transition_to(TaskStatus::Queued).expect("queued");
        task.transition_to(TaskStatus::Running).expect("running");
        task.status = TaskStatus::Running;
        task.agent_reported_result = Some("done".to_owned());
        task.harness_observed_result = Some("exit 0".to_owned());
        task.error = Some("none".to_owned());
        db.save_task(&task).await.expect("save task");

        let loaded = db
            .get_task(task.id)
            .await
            .expect("get task")
            .expect("task exists");
        assert_eq!(loaded, task);

        let missing = db.get_task(TaskId::new()).await.expect("query missing");
        assert!(missing.is_none());
    }

    #[tokio::test]
    async fn task_update_replaces_dependencies() {
        let db = Database::open_in_memory().await.expect("open database");
        let run = Run::new("Objective");
        db.save_run(&run).await.expect("save run");

        let mut task = Task::new(run.id, "Task", "Description");
        task.dependencies = vec![TaskId::new()];
        db.save_task(&task).await.expect("save task");

        task.dependencies = vec![TaskId::new(), TaskId::new()];
        task.title = "Renamed".to_owned();
        db.save_task(&task).await.expect("update task");

        let loaded = db
            .get_task(task.id)
            .await
            .expect("get task")
            .expect("task exists");
        assert_eq!(loaded.title, "Renamed");
        assert_eq!(loaded.dependencies.len(), 2);
    }

    #[tokio::test]
    async fn list_tasks_filters_by_run() {
        let db = Database::open_in_memory().await.expect("open database");
        let run_a = Run::new("Run A");
        let run_b = Run::new("Run B");
        db.save_run(&run_a).await.expect("save run a");
        db.save_run(&run_b).await.expect("save run b");

        let task_a = Task::new(run_a.id, "A task", "In run A");
        let task_b = Task::new(run_b.id, "B task", "In run B");
        db.save_task(&task_a).await.expect("save task a");
        db.save_task(&task_b).await.expect("save task b");

        let tasks = db.list_tasks(run_a.id).await.expect("list tasks");
        assert_eq!(tasks, vec![task_a]);
    }

    #[tokio::test]
    async fn events_are_listed_in_insert_order() {
        let db = Database::open_in_memory().await.expect("open database");
        let run = Run::new("Objective");
        db.save_run(&run).await.expect("save run");
        let task_id = TaskId::new();

        let first = Event::new(run.id, "run_created");
        let second = Event::new(run.id, "task_created").with_task(task_id);
        let third = Event::new(run.id, "task_completed")
            .with_task(task_id)
            .with_data("{\"ok\":true}");
        for event in [&first, &second, &third] {
            db.append_event(event).await.expect("append event");
        }

        let events = db.list_events(run.id).await.expect("list events");
        assert_eq!(events, vec![first, second, third]);
    }

    #[tokio::test]
    async fn records_survive_reopen() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "veyqo-storage-test-{}-{unique}.sqlite",
            std::process::id()
        ));

        let run = Run::new("Persistent objective");
        let task = sample_task(run.id);
        let event = Event::new(run.id, "task_created").with_task(task.id);

        {
            let db = Database::open(&path).await.expect("open file database");
            db.save_run(&run).await.expect("save run");
            db.save_task(&task).await.expect("save task");
            db.append_event(&event).await.expect("append event");
            db.close().await;
        }

        let db = Database::open(&path).await.expect("reopen file database");
        assert_eq!(db.get_run(run.id).await.expect("get run"), Some(run));
        assert_eq!(db.get_task(task.id).await.expect("get task"), Some(task));
        assert_eq!(
            db.list_events(event.run_id).await.expect("list events"),
            vec![event]
        );
        db.close().await;

        let _ = std::fs::remove_file(&path);
    }
}
