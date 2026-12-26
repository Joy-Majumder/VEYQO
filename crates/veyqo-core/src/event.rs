//! Append-only execution event record.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::ids::{EventId, RunId, TaskId};

/// One recorded event in the execution history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    /// Unique event identifier.
    pub id: EventId,
    /// Run this event belongs to.
    pub run_id: RunId,
    /// Related task, if the event is about one task.
    pub task_id: Option<TaskId>,
    /// Event type, such as `run_created` or `task_completed`.
    pub kind: String,
    /// Extra event data as JSON text, if any.
    pub data: Option<String>,
    /// Time the event was recorded.
    pub created_at: DateTime<Utc>,
}

impl Event {
    /// Create an event for a run.
    pub fn new(run_id: RunId, kind: impl Into<String>) -> Self {
        Self {
            id: EventId::new(),
            run_id,
            task_id: None,
            kind: kind.into(),
            data: None,
            created_at: Utc::now(),
        }
    }

    /// Attach the event to a task.
    pub fn with_task(mut self, task_id: TaskId) -> Self {
        self.task_id = Some(task_id);
        self
    }

    /// Attach JSON data to the event.
    pub fn with_data(mut self, data: impl Into<String>) -> Self {
        self.data = Some(data.into());
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_builders_set_optional_fields() {
        let run_id = RunId::new();
        let task_id = TaskId::new();
        let event = Event::new(run_id, "task_created")
            .with_task(task_id)
            .with_data("{\"source\":\"cli\"}");

        assert_eq!(event.run_id, run_id);
        assert_eq!(event.task_id, Some(task_id));
        assert_eq!(event.kind, "task_created");
        assert_eq!(event.data.as_deref(), Some("{\"source\":\"cli\"}"));
    }
}
