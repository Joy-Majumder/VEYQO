//! Employee record for the workforce registry.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::ids::EmployeeId;

/// Current availability of an employee.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Availability {
    /// Ready to accept tasks.
    #[default]
    Available,
    /// All concurrent session slots are in use.
    Busy,
    /// Turned off in configuration.
    Disabled,
    /// Health check failed.
    Unhealthy,
}

/// A registered AI employee.
///
/// Secrets are never stored here. `adapter_config` only holds a reference to
/// configuration, such as an environment variable name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Employee {
    /// Stable employee identifier.
    pub id: EmployeeId,
    /// Display name.
    pub name: String,
    /// Agent adapter type, such as `codex`, `opencode`, or `fake`.
    pub adapter: String,
    /// Reference to adapter configuration. Not a secret value.
    pub adapter_config: Option<String>,
    /// Roles assigned to this employee.
    pub roles: Vec<String>,
    /// Capabilities this employee can use.
    pub capabilities: Vec<String>,
    /// Tools this employee may use.
    pub allowed_tools: Vec<String>,
    /// Workspace areas this employee may access.
    pub workspace_permissions: Vec<String>,
    /// Current availability state.
    pub availability: Availability,
    /// Maximum number of sessions at the same time.
    pub max_concurrent_sessions: u32,
    /// Default timeout for one session, in seconds.
    pub timeout_seconds: Option<u64>,
    /// Cost limit for one run, where measurable.
    pub budget_usd: Option<f64>,
    /// Time the employee was last seen healthy.
    pub last_seen_at: Option<DateTime<Utc>>,
}

impl Employee {
    /// Create an employee with safe defaults.
    pub fn new(
        name: impl Into<String>,
        adapter: impl Into<String>,
        roles: Vec<String>,
        capabilities: Vec<String>,
    ) -> Self {
        Self {
            id: EmployeeId::new(),
            name: name.into(),
            adapter: adapter.into(),
            adapter_config: None,
            roles,
            capabilities,
            allowed_tools: Vec::new(),
            workspace_permissions: Vec::new(),
            availability: Availability::Available,
            max_concurrent_sessions: 1,
            timeout_seconds: None,
            budget_usd: None,
            last_seen_at: None,
        }
    }

    /// Return true if the employee is enabled and can take a task with all
    /// required capabilities.
    pub fn can_take(&self, required_capabilities: &[String]) -> bool {
        self.availability == Availability::Available
            && required_capabilities
                .iter()
                .all(|need| self.capabilities.contains(need))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_employee_defaults() {
        let employee = Employee::new(
            "developer",
            "fake",
            vec!["developer".to_owned()],
            vec!["rust".to_owned()],
        );
        assert_eq!(employee.availability, Availability::Available);
        assert_eq!(employee.max_concurrent_sessions, 1);
        assert!(employee.can_take(&["rust".to_owned()]));
    }

    #[test]
    fn employee_needs_required_capabilities() {
        let employee = Employee::new("qa", "fake", vec!["qa".to_owned()], vec![]);
        assert!(!employee.can_take(&["rust".to_owned()]));
        assert!(employee.can_take(&[]));
    }

    #[test]
    fn disabled_employee_cannot_take_work() {
        let mut employee = Employee::new("dev", "fake", vec![], vec![]);
        employee.availability = Availability::Disabled;
        assert!(!employee.can_take(&[]));
    }
}
