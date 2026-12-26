//! Run record: the top-level objective and its execution state.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::error::HarnessError;
use crate::ids::RunId;
use crate::status::RunStatus;

/// A top-level objective tracked by the harness.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    /// Unique run identifier.
    pub id: RunId,
    /// Objective text given by the owner.
    pub objective: String,
    /// Current lifecycle state.
    pub status: RunStatus,
    /// Time the run was created.
    pub created_at: DateTime<Utc>,
    /// Time the run started.
    pub started_at: Option<DateTime<Utc>>,
    /// Time the run reached a terminal state.
    pub finished_at: Option<DateTime<Utc>>,
    /// Error text from the last failure.
    pub error: Option<String>,
}

impl Run {
    /// Create a run in the `created` state.
    pub fn new(objective: impl Into<String>) -> Self {
        Self {
            id: RunId::new(),
            objective: objective.into(),
            status: RunStatus::Created,
            created_at: Utc::now(),
            started_at: None,
            finished_at: None,
            error: None,
        }
    }

    /// Change the run state if the state machine allows it.
    pub fn transition_to(&mut self, next: RunStatus) -> Result<(), HarnessError> {
        if !self.status.can_transition_to(next) {
            return Err(HarnessError::InvalidTransition {
                from: self.status.as_str(),
                to: next.as_str(),
            });
        }

        let now = Utc::now();
        if next == RunStatus::Running && self.started_at.is_none() {
            self.started_at = Some(now);
        }
        if next.is_terminal() {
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
    fn new_run_starts_as_created() {
        let run = Run::new("Build an auth system");
        assert_eq!(run.status, RunStatus::Created);
        assert!(run.started_at.is_none());
        assert!(run.finished_at.is_none());
    }

    #[test]
    fn transition_sets_timestamps() {
        let mut run = Run::new("Build an auth system");
        run.transition_to(RunStatus::Running).expect("running");
        assert!(run.started_at.is_some());
        assert!(run.finished_at.is_none());

        run.transition_to(RunStatus::Completed).expect("completed");
        assert!(run.finished_at.is_some());
    }

    #[test]
    fn invalid_transition_returns_error() {
        let mut run = Run::new("Build an auth system");
        let err = run
            .transition_to(RunStatus::Completed)
            .expect_err("rejected");
        assert!(matches!(err, HarnessError::InvalidTransition { .. }));
        assert_eq!(run.status, RunStatus::Created);
    }
}
