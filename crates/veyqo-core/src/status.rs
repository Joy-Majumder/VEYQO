//! Task and run lifecycle states.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::error::HarnessError;

/// Lifecycle state of a task.
///
/// The state machine is enforced here, not by agents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    /// The task record exists but is not ready to run.
    #[default]
    Created,
    /// The task is ready and waits for a free employee slot.
    Queued,
    /// An employee is working on the task.
    Running,
    /// The task waits for an owner approval decision.
    WaitingForApproval,
    /// The work is done and accepted.
    Completed,
    /// The task failed or was rejected and may be retried.
    Failed,
    /// A failed task is prepared for a new attempt.
    Retrying,
    /// The task was cancelled and will not run again.
    Cancelled,
}

impl TaskStatus {
    /// Text form used in storage and CLI output.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Queued => "queued",
            Self::Running => "running",
            Self::WaitingForApproval => "waiting_for_approval",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Retrying => "retrying",
            Self::Cancelled => "cancelled",
        }
    }

    /// Return true if the task cannot leave this state.
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Cancelled)
    }

    /// Return true if a change from this state to `next` is allowed.
    pub fn can_transition_to(self, next: Self) -> bool {
        use TaskStatus::{
            Cancelled, Completed, Created, Failed, Queued, Retrying, Running, WaitingForApproval,
        };

        match self {
            Created => matches!(next, Queued | Cancelled),
            Queued => matches!(next, Running | Cancelled),
            Running => matches!(
                next,
                Completed | Failed | WaitingForApproval | Cancelled
            ),
            WaitingForApproval => matches!(next, Running | Failed | Cancelled),
            Failed => matches!(next, Retrying | Cancelled),
            Retrying => matches!(next, Queued | Cancelled),
            Completed | Cancelled => false,
        }
    }
}

impl fmt::Display for TaskStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for TaskStatus {
    type Err = HarnessError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "created" => Ok(Self::Created),
            "queued" => Ok(Self::Queued),
            "running" => Ok(Self::Running),
            "waiting_for_approval" => Ok(Self::WaitingForApproval),
            "completed" => Ok(Self::Completed),
            "failed" => Ok(Self::Failed),
            "retrying" => Ok(Self::Retrying),
            "cancelled" => Ok(Self::Cancelled),
            _ => Err(HarnessError::InvalidInput {
                message: format!("unknown task status: {s}"),
            }),
        }
    }
}

/// Lifecycle state of a top-level run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    /// The run is created and not started.
    #[default]
    Created,
    /// The run is planning or executing tasks.
    Running,
    /// The run is paused by the owner.
    Paused,
    /// The run waits for an owner approval decision.
    WaitingForApproval,
    /// All required work is complete.
    Completed,
    /// The run failed.
    Failed,
    /// The run was cancelled by the owner.
    Cancelled,
}

impl RunStatus {
    /// Text form used in storage and CLI output.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Running => "running",
            Self::Paused => "paused",
            Self::WaitingForApproval => "waiting_for_approval",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    /// Return true if the run cannot leave this state.
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Cancelled)
    }

    /// Return true if a change from this state to `next` is allowed.
    pub fn can_transition_to(self, next: Self) -> bool {
        use RunStatus::{
            Cancelled, Completed, Created, Failed, Paused, Running, WaitingForApproval,
        };

        match self {
            Created => matches!(next, Running | Cancelled),
            Running => matches!(
                next,
                Paused | WaitingForApproval | Completed | Failed | Cancelled
            ),
            Paused => matches!(next, Running | Cancelled),
            WaitingForApproval => matches!(next, Running | Failed | Cancelled),
            Completed | Failed | Cancelled => false,
        }
    }
}

impl fmt::Display for RunStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for RunStatus {
    type Err = HarnessError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "created" => Ok(Self::Created),
            "running" => Ok(Self::Running),
            "paused" => Ok(Self::Paused),
            "waiting_for_approval" => Ok(Self::WaitingForApproval),
            "completed" => Ok(Self::Completed),
            "failed" => Ok(Self::Failed),
            "cancelled" => Ok(Self::Cancelled),
            _ => Err(HarnessError::InvalidInput {
                message: format!("unknown run status: {s}"),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_happy_path_is_allowed() {
        use TaskStatus::*;
        let path = [Created, Queued, Running, Completed];
        for pair in path.windows(2) {
            assert!(pair[0].can_transition_to(pair[1]));
        }
    }

    #[test]
    fn finished_task_cannot_change() {
        assert!(!TaskStatus::Completed.can_transition_to(TaskStatus::Running));
        assert!(!TaskStatus::Cancelled.can_transition_to(TaskStatus::Queued));
        assert!(!TaskStatus::Completed.can_transition_to(TaskStatus::Failed));
    }

    #[test]
    fn approval_and_retry_paths_are_allowed() {
        use TaskStatus::*;
        assert!(Running.can_transition_to(WaitingForApproval));
        assert!(WaitingForApproval.can_transition_to(Running));
        assert!(WaitingForApproval.can_transition_to(Failed));
        assert!(Failed.can_transition_to(Retrying));
        assert!(Retrying.can_transition_to(Queued));
    }

    #[test]
    fn skip_from_created_to_running_is_rejected() {
        assert!(!TaskStatus::Created.can_transition_to(TaskStatus::Running));
    }

    #[test]
    fn status_text_round_trip() {
        for status in [
            TaskStatus::Created,
            TaskStatus::Queued,
            TaskStatus::Running,
            TaskStatus::WaitingForApproval,
            TaskStatus::Completed,
            TaskStatus::Failed,
            TaskStatus::Retrying,
            TaskStatus::Cancelled,
        ] {
            let parsed: TaskStatus = status.to_string().parse().expect("valid status");
            assert_eq!(status, parsed);
        }
    }
}
