//! Agent session record.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::ids::{EmployeeId, SessionId, TaskId};

/// Metadata for one execution of an agent for a task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentSession {
    /// Unique session identifier.
    pub id: SessionId,
    /// Task this session works on.
    pub task_id: TaskId,
    /// Employee that runs the session.
    pub employee_id: EmployeeId,
    /// Agent adapter type that owns the session.
    pub adapter: String,
    /// Adapter-side identifier, such as a thread ID or process group.
    pub external_id: Option<String>,
    /// Operating system process ID, if the agent is a process.
    pub process_id: Option<u32>,
    /// Time the session started.
    pub started_at: DateTime<Utc>,
    /// Time the session ended.
    pub finished_at: Option<DateTime<Utc>>,
    /// Process exit code, if the session exited normally.
    pub exit_code: Option<i32>,
}

impl AgentSession {
    /// Create an open session record.
    pub fn new(task_id: TaskId, employee_id: EmployeeId, adapter: impl Into<String>) -> Self {
        Self {
            id: SessionId::new(),
            task_id,
            employee_id,
            adapter: adapter.into(),
            external_id: None,
            process_id: None,
            started_at: Utc::now(),
            finished_at: None,
            exit_code: None,
        }
    }

    /// Mark the session as finished.
    pub fn finish(&mut self, exit_code: Option<i32>) {
        self.finished_at = Some(Utc::now());
        self.exit_code = exit_code;
    }

    /// Return true if the session is still open.
    pub fn is_open(&self) -> bool {
        self.finished_at.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_starts_open_and_finishes() {
        let mut session = AgentSession::new(TaskId::new(), EmployeeId::new(), "fake");
        assert!(session.is_open());
        session.finish(Some(0));
        assert!(!session.is_open());
        assert_eq!(session.exit_code, Some(0));
        assert!(session.finished_at.is_some());
    }
}
