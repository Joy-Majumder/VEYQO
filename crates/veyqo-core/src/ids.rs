//! Stable identifiers for VEYQO records.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::HarnessError;

macro_rules! define_id {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(Uuid);

        impl $name {
            /// Create a new random identifier.
            pub fn new() -> Self {
                Self(Uuid::new_v4())
            }

            /// Return the inner UUID value.
            pub fn as_uuid(&self) -> Uuid {
                self.0
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.fmt(f)
            }
        }

        impl FromStr for $name {
            type Err = HarnessError;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                Uuid::parse_str(s)
                    .map(Self)
                    .map_err(|_| HarnessError::InvalidId {
                        kind: stringify!($name),
                        value: s.to_owned(),
                    })
            }
        }
    };
}

define_id!(
    /// Identifier of a top-level run.
    RunId
);
define_id!(
    /// Identifier of a task in a run.
    TaskId
);
define_id!(
    /// Identifier of a registered AI employee.
    EmployeeId
);
define_id!(
    /// Identifier of an agent execution session.
    SessionId
);
define_id!(
    /// Identifier of a recorded execution event.
    EventId
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn id_round_trip() {
        let id = TaskId::new();
        let text = id.to_string();
        let parsed: TaskId = text.parse().expect("valid task id");
        assert_eq!(id, parsed);
    }

    #[test]
    fn bad_id_is_rejected() {
        let result: Result<RunId, _> = "not-a-uuid".parse();
        assert!(matches!(result, Err(HarnessError::InvalidId { .. })));
    }

    #[test]
    fn id_serializes_as_plain_string() {
        let id = EmployeeId::new();
        let json = serde_json::to_string(&id).expect("serialize id");
        assert_eq!(json, format!("\"{id}\""));
    }
}
