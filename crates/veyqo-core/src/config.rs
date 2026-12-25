//! Project configuration: TOML loading, safe defaults, and validation.
//!
//! Secrets are never stored in configuration files. Use environment variables
//! or an OS credential store for API keys and tokens.

use std::collections::HashSet;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::HarnessError;

/// Smallest allowed value for concurrency limits.
pub const MIN_CONCURRENCY: u32 = 1;
/// Largest allowed number of employees.
pub const MAX_EMPLOYEES: u32 = 64;
/// Largest allowed concurrent agents.
pub const MAX_CONCURRENT_AGENTS: u32 = 32;
/// Largest allowed delegation depth.
pub const MAX_DELEGATION_DEPTH: u32 = 10;
/// Largest allowed timeout, in seconds (24 hours).
pub const MAX_TIMEOUT_SECONDS: u64 = 86_400;

/// Top-level project configuration loaded from `veyqo.toml`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Project identity and workspace path.
    pub project: ProjectConfig,
    /// Boss agent settings.
    pub boss: BossConfig,
    /// Workforce limits.
    pub workforce: WorkforceConfig,
    /// Employee entries.
    pub employees: Vec<EmployeeConfig>,
    /// Security and approval settings.
    pub security: SecurityConfig,
    /// Resource limits.
    pub resources: ResourceConfig,
    /// Optional web server settings.
    pub server: ServerConfig,
}

impl Config {
    /// Load and validate a configuration file.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, HarnessError> {
        let path = path.as_ref();
        let text = std::fs::read_to_string(path)?;
        Self::from_toml_str(&text)
    }

    /// Parse and validate configuration text.
    pub fn from_toml_str(text: &str) -> Result<Self, HarnessError> {
        let config: Config = toml::from_str(text)
            .map_err(|err| HarnessError::Config(format!("invalid TOML: {err}")))?;
        config.validate()?;
        Ok(config)
    }

    /// Check all values that must be valid before the config is used.
    pub fn validate(&self) -> Result<(), HarnessError> {
        self.project.validate()?;
        self.boss.validate()?;
        self.workforce.validate()?;
        self.security.validate()?;
        self.resources.validate()?;
        self.server.validate()?;

        if self.workforce.max_concurrent_agents > self.workforce.max_employees {
            return Err(HarnessError::Config(
                "workforce.max_concurrent_agents must not exceed workforce.max_employees".into(),
            ));
        }

        let mut seen_ids = HashSet::new();
        for (index, employee) in self.employees.iter().enumerate() {
            employee
                .validate(index)
                .map_err(|msg| HarnessError::Config(format!("employees[{index}]: {msg}")))?;
            if !seen_ids.insert(employee.id.as_str()) {
                return Err(HarnessError::Config(format!(
                    "employees[{index}]: duplicate employee id {:?}",
                    employee.id
                )));
            }
        }

        let active_employees = self.employees.iter().filter(|e| e.enabled).count();
        if active_employees as u32 > self.workforce.max_employees {
            return Err(HarnessError::Config(format!(
                "{} enabled employees exceed workforce.max_employees ({})",
                active_employees, self.workforce.max_employees
            )));
        }

        Ok(())
    }
}

fn require_text(field: &str, value: &str) -> Result<(), String> {
    if value.trim().is_empty() {
        return Err(format!("{field} must not be empty"));
    }
    Ok(())
}

/// Project identity and workspace path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProjectConfig {
    /// Project name.
    pub name: String,
    /// Path to the project workspace.
    pub workspace: String,
}

impl Default for ProjectConfig {
    fn default() -> Self {
        Self {
            name: "veyqo-project".into(),
            workspace: "./workspace".into(),
        }
    }
}

impl ProjectConfig {
    fn validate(&self) -> Result<(), HarnessError> {
        require_text("project.name", &self.name).map_err(HarnessError::Config)?;
        require_text("project.workspace", &self.workspace).map_err(HarnessError::Config)?;
        Ok(())
    }
}

/// Boss agent settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BossConfig {
    /// Display name of the Boss.
    pub name: String,
    /// Agent adapter type, such as `fake`, `codex`, or `opencode`.
    pub agent: String,
    /// Model provider name, if the Boss uses a hosted model.
    pub provider: Option<String>,
    /// Model name, if the Boss uses a hosted model.
    pub model: Option<String>,
}

impl Default for BossConfig {
    fn default() -> Self {
        Self {
            name: "boss".into(),
            agent: "fake".into(),
            provider: None,
            model: None,
        }
    }
}

impl BossConfig {
    fn validate(&self) -> Result<(), HarnessError> {
        require_text("boss.name", &self.name).map_err(HarnessError::Config)?;
        require_text("boss.agent", &self.agent).map_err(HarnessError::Config)?;
        Ok(())
    }
}

/// Workforce limits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WorkforceConfig {
    /// Allow the Boss to delegate tasks without asking first.
    pub autonomous_delegation: bool,
    /// Maximum number of registered employees.
    pub max_employees: u32,
    /// Maximum number of agents that run at the same time.
    pub max_concurrent_agents: u32,
    /// Maximum depth of the delegation tree.
    pub max_delegation_depth: u32,
}

impl Default for WorkforceConfig {
    fn default() -> Self {
        Self {
            autonomous_delegation: true,
            max_employees: 4,
            max_concurrent_agents: 1,
            max_delegation_depth: 3,
        }
    }
}

impl WorkforceConfig {
    fn validate(&self) -> Result<(), HarnessError> {
        if !(MIN_CONCURRENCY..=MAX_EMPLOYEES).contains(&self.max_employees) {
            return Err(HarnessError::Config(format!(
                "workforce.max_employees must be between {MIN_CONCURRENCY} and {MAX_EMPLOYEES}"
            )));
        }
        if !(MIN_CONCURRENCY..=MAX_CONCURRENT_AGENTS).contains(&self.max_concurrent_agents) {
            return Err(HarnessError::Config(format!(
                "workforce.max_concurrent_agents must be between {MIN_CONCURRENCY} and {MAX_CONCURRENT_AGENTS}"
            )));
        }
        if self.max_delegation_depth > MAX_DELEGATION_DEPTH {
            return Err(HarnessError::Config(format!(
                "workforce.max_delegation_depth must be at most {MAX_DELEGATION_DEPTH}"
            )));
        }
        Ok(())
    }
}

/// One employee entry in configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EmployeeConfig {
    /// Employee identifier, unique in the file.
    pub id: String,
    /// Role label, such as `developer` or `reviewer`.
    pub role: String,
    /// Agent adapter type.
    pub agent: String,
    /// Whether this employee is active. Default: true.
    #[serde(default = "default_enabled")]
    pub enabled: bool,
}

fn default_enabled() -> bool {
    true
}

impl EmployeeConfig {
    fn validate(&self, _index: usize) -> Result<(), String> {
        require_text("id", &self.id)?;
        require_text("role", &self.role)?;
        require_text("agent", &self.agent)?;
        Ok(())
    }
}

/// Security and approval settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SecurityConfig {
    /// Limit agent file access to the workspace.
    pub restrict_workspace_access: bool,
    /// Remove secrets from logs and events.
    pub redact_secrets: bool,
    /// Require owner approval before destructive commands.
    pub require_approval_for_destructive_commands: bool,
    /// Require owner approval before deployment actions.
    pub require_approval_for_deployment: bool,
    /// Require owner approval before external network access.
    pub require_approval_for_external_network_access: bool,
}

impl Default for SecurityConfig {
    fn default() -> Self {
        Self {
            restrict_workspace_access: true,
            redact_secrets: true,
            require_approval_for_destructive_commands: true,
            require_approval_for_deployment: true,
            require_approval_for_external_network_access: true,
        }
    }
}

impl SecurityConfig {
    fn validate(&self) -> Result<(), HarnessError> {
        Ok(())
    }
}

/// Resource limits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ResourceConfig {
    /// Maximum retries for one failed task.
    pub max_retries_per_task: u32,
    /// Timeout for one task attempt, in seconds.
    pub task_timeout_seconds: u64,
    /// Timeout for an idle agent session, in seconds.
    pub agent_idle_timeout_seconds: u64,
    /// Allow tasks to run in parallel.
    pub enable_parallel_execution: bool,
}

impl Default for ResourceConfig {
    fn default() -> Self {
        Self {
            max_retries_per_task: 2,
            task_timeout_seconds: 1800,
            agent_idle_timeout_seconds: 300,
            enable_parallel_execution: false,
        }
    }
}

impl ResourceConfig {
    fn validate(&self) -> Result<(), HarnessError> {
        if !(1..=MAX_TIMEOUT_SECONDS).contains(&self.task_timeout_seconds) {
            return Err(HarnessError::Config(format!(
                "resources.task_timeout_seconds must be between 1 and {MAX_TIMEOUT_SECONDS}"
            )));
        }
        if !(1..=MAX_TIMEOUT_SECONDS).contains(&self.agent_idle_timeout_seconds) {
            return Err(HarnessError::Config(format!(
                "resources.agent_idle_timeout_seconds must be between 1 and {MAX_TIMEOUT_SECONDS}"
            )));
        }
        if self.agent_idle_timeout_seconds > self.task_timeout_seconds {
            return Err(HarnessError::Config(
                "resources.agent_idle_timeout_seconds must not exceed resources.task_timeout_seconds"
                    .into(),
            ));
        }
        Ok(())
    }
}

/// How the optional web dashboard can be reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoteAccess {
    /// Server accepts only local connections. No remote access.
    #[default]
    Disabled,
    /// Trusted local network only.
    Local,
    /// Private network, such as a VPN or mesh network.
    Private,
    /// Hosted deployment with HTTPS.
    Hosted,
}

impl RemoteAccess {
    /// Text form used in configuration.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::Local => "local",
            Self::Private => "private",
            Self::Hosted => "hosted",
        }
    }
}

/// Optional web server settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ServerConfig {
    /// Start the web server.
    pub enabled: bool,
    /// Address the server listens on.
    pub bind_address: String,
    /// Port the server listens on.
    pub port: u16,
    /// Remote access mode.
    pub remote_access: RemoteAccess,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            bind_address: "127.0.0.1".into(),
            port: 7331,
            remote_access: RemoteAccess::Disabled,
        }
    }
}

impl ServerConfig {
    fn validate(&self) -> Result<(), HarnessError> {
        require_text("server.bind_address", &self.bind_address).map_err(HarnessError::Config)?;
        if self.port == 0 {
            return Err(HarnessError::Config(
                "server.port must be between 1 and 65535".into(),
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_config_uses_safe_defaults_and_is_valid() {
        let config = Config::from_toml_str("").expect("default config");
        assert_eq!(config, Config::default());
        assert!(!config.server.enabled);
        assert_eq!(config.server.bind_address, "127.0.0.1");
        assert_eq!(config.workforce.max_concurrent_agents, 1);
        assert!(config.security.restrict_workspace_access);
    }

    #[test]
    fn full_config_parses() {
        let text = r#"
[project]
name = "my-project"
workspace = "./workspace"

[boss]
name = "boss"
agent = "codex"
provider = "openai"
model = "configured-model"

[workforce]
autonomous_delegation = true
max_employees = 4
max_concurrent_agents = 2
max_delegation_depth = 3

[[employees]]
id = "researcher"
role = "researcher"
agent = "opencode"
enabled = true

[[employees]]
id = "developer"
role = "developer"
agent = "codex"

[security]
restrict_workspace_access = true
redact_secrets = true
require_approval_for_destructive_commands = true
require_approval_for_deployment = true
require_approval_for_external_network_access = true

[resources]
max_retries_per_task = 2
task_timeout_seconds = 1800
agent_idle_timeout_seconds = 300
enable_parallel_execution = false

[server]
enabled = false
bind_address = "127.0.0.1"
port = 7331
remote_access = "disabled"
"#;

        let config = Config::from_toml_str(text).expect("valid config");
        assert_eq!(config.project.name, "my-project");
        assert_eq!(config.employees.len(), 2);
        assert!(config.employees[1].enabled);
        assert_eq!(config.server.remote_access, RemoteAccess::Disabled);
    }

    #[test]
    fn zero_concurrency_is_rejected() {
        let err = Config::from_toml_str("[workforce]\nmax_concurrent_agents = 0\n")
            .expect_err("rejected");
        assert!(matches!(err, HarnessError::Config(_)));
    }

    #[test]
    fn concurrency_above_employee_count_is_rejected() {
        let err = Config::from_toml_str(
            "[workforce]\nmax_employees = 2\nmax_concurrent_agents = 4\n",
        )
        .expect_err("rejected");
        assert!(matches!(err, HarnessError::Config(_)));
    }

    #[test]
    fn zero_and_excessive_timeouts_are_rejected() {
        assert!(Config::from_toml_str("[resources]\ntask_timeout_seconds = 0\n").is_err());
        assert!(
            Config::from_toml_str("[resources]\nagent_idle_timeout_seconds = 0\n").is_err()
        );
        assert!(
            Config::from_toml_str("[resources]\ntask_timeout_seconds = 100000\n").is_err()
        );
    }

    #[test]
    fn idle_timeout_above_task_timeout_is_rejected() {
        let err = Config::from_toml_str(
            "[resources]\ntask_timeout_seconds = 60\nagent_idle_timeout_seconds = 120\n",
        )
        .expect_err("rejected");
        assert!(matches!(err, HarnessError::Config(_)));
    }

    #[test]
    fn empty_required_values_are_rejected() {
        assert!(Config::from_toml_str("[project]\nname = \"  \"\n").is_err());
        assert!(Config::from_toml_str("[boss]\nagent = \"\"\n").is_err());
        assert!(Config::from_toml_str("[server]\nbind_address = \"\"\n").is_err());
    }

    #[test]
    fn zero_port_and_bad_remote_access_are_rejected() {
        assert!(Config::from_toml_str("[server]\nport = 0\n").is_err());
        assert!(Config::from_toml_str("[server]\nremote_access = \"public\"\n").is_err());
    }

    #[test]
    fn unknown_fields_are_rejected() {
        assert!(Config::from_toml_str("[project]\nnaem = \"typo\"\n").is_err());
        assert!(Config::from_toml_str("[workforce]\nmax_agents = 2\n").is_err());
    }

    #[test]
    fn employee_rules_are_enforced() {
        let duplicate = r#"
[[employees]]
id = "dev"
role = "developer"
agent = "fake"

[[employees]]
id = "dev"
role = "reviewer"
agent = "fake"
"#;
        assert!(Config::from_toml_str(duplicate).is_err());

        let empty_id = "[[employees]]\nid = \"\"\nrole = \"dev\"\nagent = \"fake\"\n";
        assert!(Config::from_toml_str(empty_id).is_err());

        let missing_agent = "[[employees]]\nid = \"dev\"\nrole = \"dev\"\n";
        assert!(Config::from_toml_str(missing_agent).is_err());
    }

    #[test]
    fn enabled_employees_above_limit_are_rejected() {
        let text = r#"
[workforce]
max_employees = 1

[[employees]]
id = "a"
role = "developer"
agent = "fake"

[[employees]]
id = "b"
role = "reviewer"
agent = "fake"
"#;
        assert!(Config::from_toml_str(text).is_err());

        let disabled = text.replace("agent = \"fake\"\n", "agent = \"fake\"\nenabled = false\n");
        assert!(Config::from_toml_str(&disabled).is_ok());
    }

    #[test]
    fn shipped_default_config_is_valid() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../config/default.toml");
        let config = Config::load(&path).expect("config/default.toml is valid");
        assert_eq!(config.workforce.max_concurrent_agents, 1);
        assert_eq!(config.employees.len(), 3);
    }

    #[test]
    fn load_reads_a_file() {
        let path = std::env::temp_dir().join(format!("veyqo-cfg-{}.toml", std::process::id()));
        std::fs::write(&path, "[project]\nname = \"demo\"\n").expect("write temp config");
        let config = Config::load(&path).expect("load config");
        let _ = std::fs::remove_file(&path);
        assert_eq!(config.project.name, "demo");
    }
}
