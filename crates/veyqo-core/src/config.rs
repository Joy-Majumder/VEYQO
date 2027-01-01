//! Project configuration: TOML loading, safe defaults, and validation.
//!
//! Secrets are never stored in configuration files. Use environment variables
//! or an OS credential store for API keys and tokens.

use std::collections::{BTreeMap, HashSet};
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
/// Largest allowed number of model/tool steps for one model-backed task.
pub const MAX_TOOL_STEPS: u32 = 32;
/// Largest allowed number of context files for one model-backed task.
pub const MAX_CONTEXT_FILES: u32 = 20;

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
    /// Extra agent adapters, keyed by adapter name.
    pub adapters: BTreeMap<String, AdapterConfig>,
    /// Extra model providers, keyed by provider name.
    pub providers: BTreeMap<String, ProviderConfig>,
    /// Commands the harness runs to verify task results.
    pub verification: VerificationConfig,
    /// Controlled tools and context for model-backed employees.
    pub tools: ToolsConfig,
}

/// Built-in model provider kinds and aliases.
const BUILTIN_PROVIDER_KINDS: &[&str] = &[
    "fake",
    "openai",
    "openrouter",
    "ollama",
    "anthropic",
    "gemini",
    "openai-compatible",
    "custom",
];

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
        self.verification.validate()?;
        self.tools.validate()?;

        for (name, provider) in &self.providers {
            require_text("provider name", name).map_err(HarnessError::Config)?;
            provider.validate(name)?;
        }
        if let Some(provider) = &self.boss.provider
            && !self.provider_is_known(provider)
        {
            return Err(HarnessError::Config(format!(
                "boss.provider {provider:?} is not a known provider; use a built-in kind or add [providers.{provider}]"
            )));
        }

        for (name, adapter) in &self.adapters {
            require_text("adapter name", name).map_err(HarnessError::Config)?;
            adapter.validate(name)?;
            if let Some(provider) = &adapter.provider
                && !self.provider_is_known(provider)
            {
                return Err(HarnessError::Config(format!(
                    "adapters.{name}.provider {provider:?} is not a known provider; use a built-in kind or add [providers.{provider}]"
                )));
            }
        }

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

    /// Return true for a built-in provider kind or a configured provider name.
    pub fn provider_is_known(&self, name: &str) -> bool {
        let name = name.trim();
        let normalized = name.to_ascii_lowercase();
        BUILTIN_PROVIDER_KINDS.contains(&normalized.as_str())
            || self
                .providers
                .keys()
                .any(|key| key.eq_ignore_ascii_case(name))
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
    /// Base URL for the model API, overriding the provider default.
    pub base_url: Option<String>,
    /// Environment variable that holds the provider API key.
    pub api_key_env: Option<String>,
}

impl Default for BossConfig {
    fn default() -> Self {
        Self {
            name: "boss".into(),
            agent: "fake".into(),
            provider: None,
            model: None,
            base_url: None,
            api_key_env: None,
        }
    }
}

impl BossConfig {
    fn validate(&self) -> Result<(), HarnessError> {
        require_text("boss.name", &self.name).map_err(HarnessError::Config)?;
        require_text("boss.agent", &self.agent).map_err(HarnessError::Config)?;
        if let Some(provider) = &self.provider {
            require_text("boss.provider", provider).map_err(HarnessError::Config)?;
            match &self.model {
                Some(model) => require_text("boss.model", model).map_err(HarnessError::Config)?,
                None => {
                    return Err(HarnessError::Config(
                        "boss.model is required when boss.provider is set".into(),
                    ));
                }
            }
        }
        if let Some(base_url) = &self.base_url {
            require_text("boss.base_url", base_url).map_err(HarnessError::Config)?;
        }
        if let Some(api_key_env) = &self.api_key_env {
            require_text("boss.api_key_env", api_key_env).map_err(HarnessError::Config)?;
        }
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
    /// Capabilities this employee can use. Default: the role name.
    #[serde(default)]
    pub capabilities: Vec<String>,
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
        for capability in &self.capabilities {
            require_text("capability", capability)?;
        }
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

    /// Return true when task text matches the configured approval policy.
    ///
    /// This is a conservative keyword guard on the task title, description,
    /// and acceptance criteria. It is not a command sandbox. A plan or manual
    /// task can always require approval directly, and policies can be turned
    /// off in `[security]`.
    pub fn requires_approval_for(&self, text: &str) -> bool {
        let lower = text.to_ascii_lowercase();
        let any = |words: &[&str]| words.iter().any(|word| lower.contains(word));
        (self.require_approval_for_destructive_commands
            && any(&[
                "rm -rf",
                "delete",
                "drop table",
                "wipe",
                "destroy",
                "git reset --hard",
                "force push",
            ]))
            || (self.require_approval_for_deployment
                && any(&["deploy", "production", "publish package", "release to"]))
            || (self.require_approval_for_external_network_access
                && any(&[
                    "curl ",
                    "wget ",
                    "http://",
                    "https://",
                    "external network",
                    "send email",
                ]))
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

/// One model provider definition for an API that is not built in.
///
/// ```toml
/// [providers.my-api]
/// kind = "openai-compatible"
/// base_url = "https://api.example.com/v1"
/// api_key_env = "MY_API_KEY"
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderConfig {
    /// Provider kind: `openai`, `openrouter`, `ollama`, `anthropic`,
    /// `gemini`, or `openai-compatible`.
    pub kind: String,
    /// API base URL. Required for `openai-compatible` providers.
    #[serde(default)]
    pub base_url: Option<String>,
    /// Environment variable that holds the API key.
    #[serde(default)]
    pub api_key_env: Option<String>,
}

impl ProviderConfig {
    fn validate(&self, name: &str) -> Result<(), HarnessError> {
        let kind = self.kind.trim().to_ascii_lowercase();
        if !BUILTIN_PROVIDER_KINDS.contains(&kind.as_str()) || kind == "fake" {
            return Err(HarnessError::Config(format!(
                "providers.{name}.kind {kind:?} is not supported; use openai, openrouter, ollama, anthropic, gemini, or openai-compatible"
            )));
        }
        if let Some(base_url) = &self.base_url {
            require_text(&format!("providers.{name}.base_url"), base_url)
                .map_err(HarnessError::Config)?;
        }
        if matches!(kind.as_str(), "openai-compatible" | "custom") && self.base_url.is_none() {
            return Err(HarnessError::Config(format!(
                "providers.{name}.base_url is required for kind {kind:?}"
            )));
        }
        if let Some(api_key_env) = &self.api_key_env {
            require_text(&format!("providers.{name}.api_key_env"), api_key_env)
                .map_err(HarnessError::Config)?;
        }
        Ok(())
    }
}

/// One agent adapter: an external command or a model-backed employee.
///
/// For a command adapter, use `{prompt}` in `args` to pass the task prompt as
/// an argument. If no argument contains `{prompt}`, the harness sends the
/// prompt on stdin. For a model adapter, set `provider` and `model` instead of
/// `command`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdapterConfig {
    /// Program to run. It is looked up on `PATH`. Empty for model adapters.
    #[serde(default)]
    pub command: String,
    /// Arguments for one run. `{prompt}` and `{workspace}` are replaced.
    #[serde(default)]
    pub args: Vec<String>,
    /// Model provider name for a model adapter.
    #[serde(default)]
    pub provider: Option<String>,
    /// Model name for a model adapter.
    #[serde(default)]
    pub model: Option<String>,
    /// Base URL override for a model adapter.
    #[serde(default)]
    pub base_url: Option<String>,
    /// API key environment variable for a model adapter.
    #[serde(default)]
    pub api_key_env: Option<String>,
}

impl AdapterConfig {
    fn validate(&self, name: &str) -> Result<(), HarnessError> {
        let provider = self
            .provider
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty());
        let command = self.command.trim();
        if provider.is_some() && !command.is_empty() {
            return Err(HarnessError::Config(format!(
                "adapters.{name}: use either command or provider/model, not both"
            )));
        }
        match provider {
            Some(provider) => {
                require_text(&format!("adapters.{name}.provider"), provider)
                    .map_err(HarnessError::Config)?;
                match self.model.as_deref().map(str::trim) {
                    Some(model) if !model.is_empty() => {}
                    _ => {
                        return Err(HarnessError::Config(format!(
                            "adapters.{name}.model is required when provider is set"
                        )));
                    }
                }
            }
            None => {
                require_text(&format!("adapters.{name}.command"), &self.command)
                    .map_err(HarnessError::Config)?;
            }
        }
        if let Some(base_url) = &self.base_url {
            require_text(&format!("adapters.{name}.base_url"), base_url)
                .map_err(HarnessError::Config)?;
        }
        if let Some(api_key_env) = &self.api_key_env {
            require_text(&format!("adapters.{name}.api_key_env"), api_key_env)
                .map_err(HarnessError::Config)?;
        }
        Ok(())
    }
}

/// Controlled tools and context for model-backed employees.
///
/// Tools are off by default. `allowed` is a list of exact tool names or
/// prefix patterns such as `mcp__docs__*` or `*`. An empty list means every
/// registered tool.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ToolsConfig {
    /// Enable workspace tools for model-backed employees.
    pub enabled: bool,
    /// Allowed tool names or prefix patterns. Empty means all registered tools.
    pub allowed: Vec<String>,
    /// Maximum model/tool steps for one task.
    pub max_steps: u32,
    /// Number of relevant workspace files to add to the task context. Zero turns context off.
    pub context_files: u32,
    /// MCP servers, keyed by server name.
    pub mcp: BTreeMap<String, McpServerConfig>,
}

impl Default for ToolsConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            allowed: Vec::new(),
            max_steps: 8,
            context_files: 5,
            mcp: BTreeMap::new(),
        }
    }
}

impl ToolsConfig {
    fn validate(&self) -> Result<(), HarnessError> {
        for (index, name) in self.allowed.iter().enumerate() {
            require_text(&format!("tools.allowed[{index}]"), name).map_err(HarnessError::Config)?;
        }
        if !(1..=MAX_TOOL_STEPS).contains(&self.max_steps) {
            return Err(HarnessError::Config(format!(
                "tools.max_steps must be between 1 and {MAX_TOOL_STEPS}"
            )));
        }
        if self.context_files > MAX_CONTEXT_FILES {
            return Err(HarnessError::Config(format!(
                "tools.context_files must be at most {MAX_CONTEXT_FILES}"
            )));
        }
        for (name, server) in &self.mcp {
            require_text("MCP server name", name).map_err(HarnessError::Config)?;
            server.validate(name)?;
        }
        Ok(())
    }
}

/// One MCP server that model-backed employees can use as a tool source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct McpServerConfig {
    /// Program to start, such as `npx` or `node`.
    pub command: String,
    /// Arguments passed to the program.
    pub args: Vec<String>,
    /// Whether this server is active.
    pub enabled: bool,
}

impl Default for McpServerConfig {
    fn default() -> Self {
        Self {
            command: String::new(),
            args: Vec::new(),
            enabled: true,
        }
    }
}

impl McpServerConfig {
    fn validate(&self, name: &str) -> Result<(), HarnessError> {
        require_text(&format!("tools.mcp.{name}.command"), &self.command)
            .map_err(HarnessError::Config)?;
        Ok(())
    }
}

/// Harness-run verification commands.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VerificationConfig {
    /// Shell commands the harness runs in the workspace after each task.
    pub commands: Vec<String>,
}

impl VerificationConfig {
    fn validate(&self) -> Result<(), HarnessError> {
        for (index, command) in self.commands.iter().enumerate() {
            require_text(&format!("verification.commands[{index}]"), command)
                .map_err(HarnessError::Config)?;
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
        let err =
            Config::from_toml_str("[workforce]\nmax_employees = 2\nmax_concurrent_agents = 4\n")
                .expect_err("rejected");
        assert!(matches!(err, HarnessError::Config(_)));
    }

    #[test]
    fn zero_and_excessive_timeouts_are_rejected() {
        assert!(Config::from_toml_str("[resources]\ntask_timeout_seconds = 0\n").is_err());
        assert!(Config::from_toml_str("[resources]\nagent_idle_timeout_seconds = 0\n").is_err());
        assert!(Config::from_toml_str("[resources]\ntask_timeout_seconds = 100000\n").is_err());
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
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config/default.toml");
        let config = Config::load(&path).expect("config/default.toml is valid");
        assert_eq!(config.workforce.max_concurrent_agents, 1);
        assert_eq!(config.employees.len(), 3);
    }

    #[test]
    fn example_configs_are_valid() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
        for example in ["basic-agent/veyqo.toml", "multi-agent/veyqo.toml"] {
            Config::load(root.join(example))
                .unwrap_or_else(|error| panic!("examples/{example} is invalid: {error}"));
        }
    }

    #[test]
    fn adapters_and_verification_parse() {
        let text = r#"
[boss]
provider = "openai"
model = "gpt-4o-mini"
base_url = "http://localhost:11434/v1"

[[employees]]
id = "dev"
role = "developer"
agent = "my-agent"
capabilities = ["rust", "testing"]

[adapters.my-agent]
command = "my-agent"
args = ["run", "{prompt}"]

[verification]
commands = ["cargo test"]
"#;
        let config = Config::from_toml_str(text).expect("valid config");
        assert_eq!(config.employees[0].capabilities, vec!["rust", "testing"]);
        let adapter = &config.adapters["my-agent"];
        assert_eq!(adapter.command, "my-agent");
        assert_eq!(adapter.args, vec!["run", "{prompt}"]);
        assert_eq!(config.verification.commands, vec!["cargo test"]);
    }

    #[test]
    fn tools_config_defaults_parse_and_validate() {
        let defaults = Config::default().tools;
        assert!(!defaults.enabled);
        assert!(defaults.allowed.is_empty());
        assert_eq!(defaults.max_steps, 8);
        assert_eq!(defaults.context_files, 5);
        assert!(defaults.mcp.is_empty());

        let config = Config::from_toml_str(
            r#"
[tools]
enabled = true
allowed = ["read_file", "mcp__docs__*"]
max_steps = 4
context_files = 3

[tools.mcp.docs]
command = "node"
args = ["server.js"]
"#,
        )
        .expect("tools config");
        assert!(config.tools.enabled);
        assert_eq!(config.tools.allowed, vec!["read_file", "mcp__docs__*"]);
        assert_eq!(config.tools.mcp["docs"].command, "node");
        assert_eq!(config.tools.mcp["docs"].args, vec!["server.js"]);
        assert!(config.tools.mcp["docs"].enabled);

        let bad_steps = Config::from_toml_str("[tools]\nmax_steps = 0\n");
        assert!(bad_steps.is_err());
        let bad_files = Config::from_toml_str("[tools]\ncontext_files = 21\n");
        assert!(bad_files.is_err());
        let bad_server = Config::from_toml_str("[tools.mcp.docs]\ncommand = \"\"\n");
        assert!(bad_server.is_err());
    }

    #[test]
    fn security_policy_flags_gate_sensitive_task_text() {
        let config = Config::default();
        assert!(!config.security.requires_approval_for("Write unit tests"));
        assert!(
            config
                .security
                .requires_approval_for("Deploy the service to production")
        );
        assert!(
            config
                .security
                .requires_approval_for("Delete old log files")
        );
        assert!(
            config
                .security
                .requires_approval_for("Fetch https://example.test/data")
        );

        let relaxed = Config::from_toml_str(
            "[security]\nrequire_approval_for_destructive_commands = false\nrequire_approval_for_deployment = false\nrequire_approval_for_external_network_access = false\n",
        )
        .expect("config");
        assert!(
            !relaxed
                .security
                .requires_approval_for("Deploy and delete everything")
        );
    }

    #[test]
    fn named_providers_and_model_adapters_parse() {
        let text = r#"
[boss]
provider = "deepseek"
model = "deepseek-chat"
api_key_env = "DEEPSEEK_API_KEY"

[providers.deepseek]
kind = "openai-compatible"
base_url = "https://api.deepseek.com/v1"
api_key_env = "DEEPSEEK_API_KEY"

[[employees]]
id = "dev"
role = "developer"
agent = "writer"

[adapters.writer]
provider = "anthropic"
model = "claude-sonnet-4"
"#;
        let config = Config::from_toml_str(text).expect("valid config");
        assert!(config.provider_is_known("deepseek"));
        assert!(config.provider_is_known("anthropic"));
        assert_eq!(config.providers["deepseek"].kind, "openai-compatible");
        assert_eq!(
            config.adapters["writer"].model.as_deref(),
            Some("claude-sonnet-4")
        );

        // A provider table needs a supported kind and a base URL when needed.
        assert!(Config::from_toml_str("[providers.x]\nkind = \"nope\"\n").is_err());
        assert!(Config::from_toml_str("[providers.x]\nkind = \"openai-compatible\"\n").is_err());
        // A model adapter needs a model, and the provider must be known.
        assert!(Config::from_toml_str("[adapters.x]\nprovider = \"openai\"\n").is_err());
        assert!(
            Config::from_toml_str("[adapters.x]\nprovider = \"missing\"\nmodel = \"m\"\n").is_err()
        );
        // Unknown boss providers are rejected during validation.
        assert!(Config::from_toml_str("[boss]\nprovider = \"missing\"\nmodel = \"m\"\n").is_err());
        // An adapter cannot use both command and provider.
        assert!(
            Config::from_toml_str(
                "[adapters.x]\ncommand = \"agent\"\nprovider = \"openai\"\nmodel = \"m\"\n"
            )
            .is_err()
        );
    }

    #[test]
    fn provider_requires_a_model() {
        let err = Config::from_toml_str("[boss]\nprovider = \"openai\"\n").expect_err("rejected");
        assert!(matches!(err, HarnessError::Config(_)));
    }

    #[test]
    fn bad_adapters_and_verification_are_rejected() {
        assert!(Config::from_toml_str("[adapters.x]\ncommand = \"\"\n").is_err());
        assert!(Config::from_toml_str("[verification]\ncommands = [\"  \"]\n").is_err());
        assert!(
            Config::from_toml_str("[[employees]]\nid = \"a\"\nrole = \"dev\"\nagent = \"fake\"\ncapabilities = [\"\"]\n")
                .is_err()
        );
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
