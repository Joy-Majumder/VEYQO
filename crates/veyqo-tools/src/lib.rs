//! Controlled tools for model-backed employees.
//!
//! Model-backed employees can inspect the workspace through a small set of
//! read-only filesystem and Git tools, plus tools exposed by configured MCP
//! servers. Tools are off by default and restricted to the task workspace.
//! They are not a sandbox: MCP servers are external programs and run with
//! your user permissions.

mod context;
mod filesystem;
mod git;
mod mcp;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use serde_json::Value;
use veyqo_core::{HarnessError, ToolsConfig};

pub use context::{MAX_CONTEXT_CHARS, assemble_context};
pub use filesystem::{ListFilesTool, ReadFileTool, SearchFilesTool};
pub use git::{GitDiffTool, GitLogTool, GitStatusTool};
pub use mcp::McpTool;

/// Largest text result returned to a model for one tool call.
pub const MAX_TOOL_OUTPUT_CHARS: usize = 12_000;

/// Workspace for one tool call.
#[derive(Debug, Clone)]
pub struct ToolContext {
    /// Task workspace. Tools must not read or write outside this folder.
    pub workspace: PathBuf,
}

/// One tool that a model-backed employee can call.
#[async_trait]
pub trait Tool: Send + Sync {
    /// Tool name shown to the model.
    fn name(&self) -> &str;
    /// Short description shown to the model.
    fn description(&self) -> &str;
    /// JSON schema for the tool arguments.
    fn parameters(&self) -> Value;
    /// Run the tool with parsed JSON arguments.
    async fn call(&self, context: &ToolContext, input: Value) -> Result<String, HarnessError>;
}

/// Set of tools available to one task, keyed by name.
pub struct Toolbox {
    tools: BTreeMap<String, Arc<dyn Tool>>,
}

impl Toolbox {
    /// Build the tools enabled by the `[tools]` config table.
    pub async fn build(config: &ToolsConfig, workspace: &Path) -> Result<Self, HarnessError> {
        if !config.enabled {
            return Ok(Self::empty());
        }
        let mut tools: Vec<Arc<dyn Tool>> = vec![
            Arc::new(ReadFileTool),
            Arc::new(ListFilesTool),
            Arc::new(SearchFilesTool),
            Arc::new(GitStatusTool),
            Arc::new(GitDiffTool),
            Arc::new(GitLogTool),
        ];
        for (server_name, server) in &config.mcp {
            if !server.enabled {
                continue;
            }
            let discovered = mcp::discover(server_name, server, workspace).await?;
            tools.extend(
                discovered
                    .into_iter()
                    .map(|tool| Arc::new(tool) as Arc<dyn Tool>),
            );
        }
        let mut selected = BTreeMap::new();
        for tool in tools {
            if is_allowed(&config.allowed, tool.name()) {
                selected.insert(tool.name().to_owned(), tool);
            }
        }
        Ok(Self { tools: selected })
    }

    /// An empty tool set.
    pub fn empty() -> Self {
        Self {
            tools: BTreeMap::new(),
        }
    }

    /// Return true when the tool set has no tools.
    pub fn is_empty(&self) -> bool {
        self.tools.is_empty()
    }

    /// Names of the available tools, sorted.
    pub fn names(&self) -> Vec<&str> {
        self.tools.keys().map(String::as_str).collect()
    }

    /// Return true when a tool with this name is available.
    pub fn contains(&self, name: &str) -> bool {
        self.tools.contains_key(name)
    }

    /// Run one tool call. Unknown names return an error for the model to read.
    pub async fn call(
        &self,
        name: &str,
        workspace: &Path,
        input: Value,
    ) -> Result<String, HarnessError> {
        let tool = self
            .tools
            .get(name)
            .ok_or_else(|| HarnessError::InvalidInput {
                message: format!(
                    "unknown tool {name:?}; available tools: {}",
                    if self.tools.is_empty() {
                        "(none)".to_owned()
                    } else {
                        self.names().join(", ")
                    }
                ),
            })?;
        if !input.is_object() {
            return Err(HarnessError::InvalidInput {
                message: format!("arguments for tool {name:?} must be a JSON object"),
            });
        }
        let context = ToolContext {
            workspace: workspace.to_path_buf(),
        };
        tool.call(&context, input).await
    }

    /// Text list of tools and parameter schemas for the model system prompt.
    pub fn prompt(&self) -> String {
        let mut out = String::new();
        for tool in self.tools.values() {
            let schema = truncate_chars(&tool.parameters().to_string(), 800);
            out.push_str(&format!(
                "- {}: {}\n  parameters: {}\n",
                tool.name(),
                tool.description(),
                schema
            ));
        }
        out
    }
}

fn is_allowed(patterns: &[String], name: &str) -> bool {
    if patterns.is_empty() {
        return true;
    }
    patterns.iter().any(|pattern| {
        pattern == "*"
            || pattern == name
            || pattern
                .strip_suffix('*')
                .is_some_and(|prefix| name.starts_with(prefix))
    })
}

pub(crate) fn truncate_chars(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_owned();
    }
    let mut cut: String = text.chars().take(limit).collect();
    cut.push_str("\n... (truncated)");
    cut
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn temp_workspace(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "veyqo-tools-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("time")
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    #[tokio::test]
    async fn disabled_tools_give_an_empty_toolbox() {
        let toolbox = Toolbox::build(&ToolsConfig::default(), Path::new("."))
            .await
            .expect("toolbox");
        assert!(toolbox.is_empty());
        assert!(toolbox.names().is_empty());
    }

    #[tokio::test]
    async fn allowed_patterns_filter_the_builtin_tools() {
        let dir = temp_workspace("filter");
        let config = ToolsConfig {
            enabled: true,
            allowed: vec!["read_file".to_owned(), "git_*".to_owned()],
            ..ToolsConfig::default()
        };
        let toolbox = Toolbox::build(&config, &dir).await.expect("toolbox");
        assert_eq!(
            toolbox.names(),
            vec!["git_diff", "git_log", "git_status", "read_file"]
        );
        assert!(toolbox.prompt().contains("read_file"));
        assert!(!toolbox.contains("search_files"));

        let mut all = config.clone();
        all.allowed = vec!["*".to_owned()];
        let toolbox = Toolbox::build(&all, &dir).await.expect("toolbox");
        assert_eq!(toolbox.names().len(), 6);
        assert!(toolbox.call("missing", &dir, json!({})).await.is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn allowed_matching_handles_empty_and_prefix_patterns() {
        assert!(is_allowed(&[], "read_file"));
        assert!(is_allowed(&["read_file".to_owned()], "read_file"));
        assert!(!is_allowed(&["git_*".to_owned()], "read_file"));
        assert!(is_allowed(&["git_*".to_owned()], "git_status"));
        assert!(is_allowed(&["*".to_owned()], "mcp__docs__search"));
    }
}
