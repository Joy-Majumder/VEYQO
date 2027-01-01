//! Minimal MCP client over stdio (newline-delimited JSON-RPC 2.0).
//!
//! Each tool call and tool discovery starts the configured server process,
//! performs `initialize`, and closes the process when done. This keeps the
//! bridge simple and avoids leaked processes after a run.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use veyqo_core::{HarnessError, McpServerConfig};

use crate::{MAX_TOOL_OUTPUT_CHARS, Tool, ToolContext, truncate_chars};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const PROTOCOL_VERSION: &str = "2024-11-05";

/// One tool exposed by an MCP server, named `mcp__<server>__<tool>`.
pub struct McpTool {
    server: String,
    tool: String,
    name: String,
    description: String,
    schema: Value,
    config: McpServerConfig,
}

impl McpTool {
    fn new(server: &str, config: &McpServerConfig, info: &Value) -> Option<Self> {
        let tool = info.get("name")?.as_str()?.trim();
        if tool.is_empty() {
            return None;
        }
        let description = info
            .get("description")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .unwrap_or("MCP tool")
            .to_owned();
        let schema = info
            .get("inputSchema")
            .cloned()
            .unwrap_or_else(|| json!({"type": "object"}));
        Some(Self {
            server: server.to_owned(),
            tool: tool.to_owned(),
            name: format!("mcp__{server}__{tool}"),
            description,
            schema,
            config: config.clone(),
        })
    }
}

#[async_trait]
impl Tool for McpTool {
    fn name(&self) -> &str {
        &self.name
    }

    fn description(&self) -> &str {
        &self.description
    }

    fn parameters(&self) -> Value {
        self.schema.clone()
    }

    async fn call(&self, context: &ToolContext, input: Value) -> Result<String, HarnessError> {
        let mut session = Session::start(&self.server, &self.config, &context.workspace).await?;
        let result = session
            .request(
                "tools/call",
                json!({ "name": self.tool, "arguments": input }),
            )
            .await;
        session.close().await;
        let result = result?;
        let text = result_text(&result);
        if result.get("isError").and_then(Value::as_bool) == Some(true) {
            return Err(HarnessError::Adapter(format!(
                "MCP tool {} failed: {}",
                self.name,
                truncate_chars(&text, 2_000)
            )));
        }
        Ok(truncate_chars(&text, MAX_TOOL_OUTPUT_CHARS))
    }
}

/// Start an MCP server, list its tools, and stop the process.
pub(crate) async fn discover(
    server: &str,
    config: &McpServerConfig,
    workspace: &Path,
) -> Result<Vec<McpTool>, HarnessError> {
    let mut session = Session::start(server, config, workspace).await?;
    let result = session.request("tools/list", json!({})).await;
    session.close().await;
    let result = result?;
    let items = result
        .get("tools")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    Ok(items
        .iter()
        .filter_map(|item| McpTool::new(server, config, item))
        .collect())
}

struct Session {
    label: String,
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: u64,
}

impl Session {
    async fn start(
        label: &str,
        config: &McpServerConfig,
        workspace: &Path,
    ) -> Result<Self, HarnessError> {
        let mut child = Command::new(&config.command)
            .args(&config.args)
            .current_dir(workspace)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|error| {
                HarnessError::Adapter(format!(
                    "MCP server {label:?} failed to start ({}): {error}",
                    config.command
                ))
            })?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| HarnessError::Adapter(format!("MCP server {label:?} has no stdin")))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| HarnessError::Adapter(format!("MCP server {label:?} has no stdout")))?;
        let mut session = Self {
            label: label.to_owned(),
            child,
            stdin,
            stdout: BufReader::new(stdout),
            next_id: 1,
        };
        session
            .request(
                "initialize",
                json!({
                    "protocolVersion": PROTOCOL_VERSION,
                    "capabilities": {},
                    "clientInfo": { "name": "veyqo", "version": veyqo_core::VERSION }
                }),
            )
            .await?;
        session.notify("notifications/initialized", None).await?;
        Ok(session)
    }

    async fn notify(&mut self, method: &str, params: Option<Value>) -> Result<(), HarnessError> {
        let mut message = json!({"jsonrpc": "2.0", "method": method});
        if let Some(params) = params {
            message["params"] = params;
        }
        let line = format!("{message}\n");
        let label = self.label.clone();
        let write = async {
            self.stdin.write_all(line.as_bytes()).await?;
            self.stdin.flush().await
        };
        tokio::time::timeout(REQUEST_TIMEOUT, write)
            .await
            .map_err(|_| HarnessError::Adapter(format!("MCP server {label:?} timed out")))?
            .map_err(|error| {
                HarnessError::Adapter(format!("cannot write to MCP server {label:?}: {error}"))
            })
    }

    async fn request(&mut self, method: &str, params: Value) -> Result<Value, HarnessError> {
        let id = self.next_id;
        self.next_id += 1;
        let label = self.label.clone();
        let line = format!(
            "{}\n",
            json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
        );
        let write = async {
            self.stdin.write_all(line.as_bytes()).await?;
            self.stdin.flush().await
        };
        tokio::time::timeout(REQUEST_TIMEOUT, write)
            .await
            .map_err(|_| HarnessError::Adapter(format!("MCP server {label:?} timed out")))?
            .map_err(|error| {
                HarnessError::Adapter(format!("cannot write to MCP server {label:?}: {error}"))
            })?;

        loop {
            let mut raw = String::new();
            let count = tokio::time::timeout(REQUEST_TIMEOUT, self.stdout.read_line(&mut raw))
                .await
                .map_err(|_| {
                    HarnessError::Adapter(format!(
                        "MCP server {label:?} timed out while waiting for {method}"
                    ))
                })?
                .map_err(|error| {
                    HarnessError::Adapter(format!("cannot read from MCP server {label:?}: {error}"))
                })?;
            if count == 0 {
                return Err(HarnessError::Adapter(format!(
                    "MCP server {label:?} closed its output during {method}"
                )));
            }
            let raw = raw.trim();
            if raw.is_empty() {
                continue;
            }
            let message: Value = serde_json::from_str(raw).map_err(|error| {
                HarnessError::Adapter(format!("MCP server {label:?} sent invalid JSON: {error}"))
            })?;
            if message.get("id").and_then(Value::as_u64) == Some(id) {
                if let Some(error) = message.get("error") {
                    return Err(HarnessError::Adapter(format!(
                        "MCP server {label:?} {method} failed: {error}"
                    )));
                }
                return Ok(message.get("result").cloned().unwrap_or(Value::Null));
            }
            // Ignore notifications and responses to other request IDs.
        }
    }

    async fn close(mut self) {
        let _ = self.child.kill().await;
        let _ = self.child.wait().await;
    }
}

fn result_text(result: &Value) -> String {
    let mut parts = Vec::new();
    if let Some(items) = result.get("content").and_then(Value::as_array) {
        for item in items {
            let kind = item
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or("unknown");
            if kind == "text" {
                if let Some(text) = item.get("text").and_then(Value::as_str) {
                    parts.push(text.to_owned());
                }
            } else {
                parts.push(format!("[{kind}]"));
            }
        }
    }
    if parts.is_empty() {
        let text = result.to_string();
        if text == "null" || text == "{}" {
            "(no output)".to_owned()
        } else {
            text
        }
    } else {
        parts.join("\n")
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::Toolbox;
    use std::collections::BTreeMap;
    use veyqo_core::ToolsConfig;

    /// Mock MCP server: responds to initialize, tools/list, and tools/call.
    const MOCK_SERVER: &str = r#"
while IFS= read -r line; do
  case "$line" in
    *'"method":"initialize"'*)
      id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
      printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2024-11-05","capabilities":{},"serverInfo":{"name":"mock","version":"1"}}}\n' "$id"
      ;;
    *'"method":"tools/list"'*)
      id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
      printf '{"jsonrpc":"2.0","id":%s,"result":{"tools":[{"name":"echo","description":"Echo text","inputSchema":{"type":"object","properties":{"text":{"type":"string"}}}}]}}\n' "$id"
      ;;
    *'"method":"tools/call"'*)
      id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
      case "$line" in
        *'"fail":true'*)
          printf '{"jsonrpc":"2.0","id":%s,"result":{"isError":true,"content":[{"type":"text","text":"tool failed"}]}}\n' "$id"
          ;;
        *)
          printf '{"jsonrpc":"2.0","id":%s,"result":{"content":[{"type":"text","text":"echo ok"}]}}\n' "$id"
          ;;
      esac
      ;;
  esac
done
"#;

    fn server_config() -> McpServerConfig {
        McpServerConfig {
            command: "sh".to_owned(),
            args: vec!["-c".to_owned(), MOCK_SERVER.to_owned()],
            enabled: true,
        }
    }

    fn temp_workspace(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "veyqo-mcp-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("time")
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("dir");
        dir
    }

    #[tokio::test]
    async fn mcp_server_tools_are_discovered_filtered_and_called() {
        let dir = temp_workspace("basic");
        let mut mcp = BTreeMap::new();
        mcp.insert("mock".to_owned(), server_config());
        let config = ToolsConfig {
            enabled: true,
            allowed: vec!["mcp__mock__*".to_owned()],
            mcp,
            ..ToolsConfig::default()
        };
        let toolbox = Toolbox::build(&config, &dir).await.expect("toolbox");
        assert_eq!(toolbox.names(), vec!["mcp__mock__echo"]);
        assert!(toolbox.prompt().contains("Echo text"));

        let output = toolbox
            .call("mcp__mock__echo", &dir, json!({"text": "hi"}))
            .await
            .expect("call");
        assert_eq!(output, "echo ok");

        let error = toolbox
            .call("mcp__mock__echo", &dir, json!({"fail": true}))
            .await
            .expect_err("tool error");
        assert!(error.to_string().contains("tool failed"), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn mcp_tool_filtering_works_and_bad_servers_fail_clearly() {
        let dir = temp_workspace("filter");
        let mut mcp = BTreeMap::new();
        mcp.insert("mock".to_owned(), server_config());
        let config = ToolsConfig {
            enabled: true,
            allowed: vec!["read_file".to_owned()],
            mcp,
            ..ToolsConfig::default()
        };
        let toolbox = Toolbox::build(&config, &dir).await.expect("toolbox");
        assert!(!toolbox.contains("mcp__mock__echo"));
        assert!(toolbox.contains("read_file"));

        let mut bad = BTreeMap::new();
        bad.insert(
            "bad".to_owned(),
            McpServerConfig {
                command: "definitely-not-a-real-program".to_owned(),
                ..McpServerConfig::default()
            },
        );
        let bad_config = ToolsConfig {
            enabled: true,
            mcp: bad,
            ..ToolsConfig::default()
        };
        let error = Toolbox::build(&bad_config, &dir)
            .await
            .err()
            .expect("bad server must fail");
        assert!(error.to_string().contains("MCP server"), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
