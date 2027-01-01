//! Model-backed agent: completes one task through a hosted or local model API.
//!
//! By default this adapter sends the task prompt to the model, streams the
//! reply as output lines, and reports success or failure. With
//! `[tools] enabled = true`, it adds targeted workspace context and lets the
//! model inspect the workspace through controlled tools. The harness still
//! verifies the result with `[verification]` commands.

use std::sync::Arc;
use std::time::Instant;

use async_trait::async_trait;
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};
use veyqo_core::{AgentSession, HarnessError, ToolsConfig};
use veyqo_models::{ModelProvider, ModelRequest};
use veyqo_tools::{MAX_CONTEXT_CHARS, Toolbox, assemble_context};

use crate::{
    AgentAdapter, AgentControl, AgentEvent, AgentRequest, AgentSessionHandle, OutputStream,
};

/// Maximum number of output lines sent for one model reply.
const MAX_OUTPUT_LINES: usize = 500;

/// System instruction sent with each task when tools are off.
const SYSTEM_PROMPT: &str = "You are an AI employee in VEYQO, an AI workforce harness. \
Complete the assigned task and reply with the result. Be concise. \
Put a short summary of what you did on the last line.";

/// Extra system instruction when workspace tools are on.
const TOOL_PROTOCOL: &str = "You can use tools to inspect the workspace and Git repository. \
To call a tool, reply with one JSON object and nothing else:\n\
{\"tool\": \"<tool name>\", \"arguments\": { ... }}\n\
Call one tool at a time. After each tool result, continue. \
When the task is done, reply with your final answer as plain text, not JSON.";

/// An agent that asks a model provider to complete one task.
pub struct ModelAgent {
    name: String,
    provider: Arc<dyn ModelProvider>,
    model: String,
    tools: Option<ToolsConfig>,
}

impl ModelAgent {
    /// Create a model-backed agent for one model name.
    pub fn new(
        name: impl Into<String>,
        provider: Arc<dyn ModelProvider>,
        model: impl Into<String>,
    ) -> Self {
        Self {
            name: name.into(),
            provider,
            model: model.into(),
            tools: None,
        }
    }

    /// Enable the controlled workspace tools and context from `[tools]`.
    pub fn with_tools(mut self, tools: ToolsConfig) -> Self {
        self.tools = Some(tools);
        self
    }
}

#[async_trait]
impl AgentAdapter for ModelAgent {
    fn name(&self) -> &str {
        &self.name
    }

    async fn start(&self, request: AgentRequest) -> Result<AgentSessionHandle, HarnessError> {
        if self.model.trim().is_empty() {
            return Err(HarnessError::Adapter(format!(
                "model agent {:?} has no model name",
                self.name
            )));
        }
        let provider = Arc::clone(&self.provider);
        let model = self.model.clone();
        let adapter_name = self.name.clone();
        let timeout = request.timeout;
        let tools_config = self.tools.clone().unwrap_or_default();
        let session = AgentSession::new(request.task_id, request.employee_id, &self.name);

        let (tx, rx) = mpsc::unbounded_channel();
        let (stop_tx, mut stop_rx) = oneshot::channel();

        tokio::spawn(async move {
            let _ = tx.send(AgentEvent::Started { pid: None });
            let deadline = Instant::now() + timeout;
            let mut system = SYSTEM_PROMPT.to_owned();
            let mut transcript = request.prompt;
            let workspace = request.workspace;

            let mut toolbox: Option<Toolbox> = None;
            if tools_config.enabled {
                match Toolbox::build(&tools_config, &workspace).await {
                    Ok(built) if !built.is_empty() => {
                        if tools_config.context_files > 0 {
                            let context = assemble_context(
                                &workspace,
                                &transcript,
                                tools_config.context_files as usize,
                                MAX_CONTEXT_CHARS,
                            );
                            if !context.is_empty() {
                                transcript.push_str("\n\n");
                                transcript.push_str(&context);
                            }
                        }
                        system.push_str("\n\n");
                        system.push_str(TOOL_PROTOCOL);
                        system.push_str("\n\nAvailable tools:\n");
                        system.push_str(&built.prompt());
                        toolbox = Some(built);
                    }
                    Ok(_) => {}
                    Err(error) => {
                        let _ = tx.send(AgentEvent::Output {
                            stream: OutputStream::Stderr,
                            line: format!("tool setup failed: {error}"),
                        });
                        let _ = tx.send(AgentEvent::Finished {
                            exit_code: Some(1),
                            success: false,
                        });
                        return;
                    }
                }
            }

            let max_steps = if toolbox.is_some() {
                tools_config.max_steps.clamp(1, 32)
            } else {
                1
            };
            let mut final_text: Option<String> = None;
            let mut error_line: Option<(String, Option<i32>)> = None;
            let mut stopped = false;

            for _ in 0..max_steps {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    stopped = true;
                    break;
                }
                let model_request = ModelRequest {
                    model: model.clone(),
                    system: Some(system.clone()),
                    prompt: transcript.clone(),
                    temperature: Some(0.2),
                    max_tokens: Some(2048),
                    json_response: false,
                };
                let mut generate = Box::pin(provider.generate(model_request));
                let result = tokio::select! {
                    result = &mut generate => Some(result),
                    _ = &mut stop_rx => None,
                    _ = tokio::time::sleep(remaining) => None,
                };
                match result {
                    Some(Ok(response)) => {
                        let text = response.text.trim().to_owned();
                        let tool_call = toolbox.as_ref().and_then(|_| parse_tool_call(&text));
                        if let Some((tool_name, arguments)) = tool_call {
                            let toolbox_ref = toolbox.as_ref().expect("toolbox checked above");
                            let _ = tx.send(AgentEvent::Output {
                                stream: OutputStream::Stdout,
                                line: format!("[tool] {tool_name} {arguments}"),
                            });
                            let tool_output =
                                match toolbox_ref.call(&tool_name, &workspace, arguments).await {
                                    Ok(output) => output,
                                    Err(error) => format!("Tool error: {error}"),
                                };
                            let _ = tx.send(AgentEvent::Output {
                                stream: OutputStream::Stdout,
                                line: format!("[tool result] {}", first_line_summary(&tool_output)),
                            });
                            transcript.push_str(&format!(
                                "\n\nAssistant: {text}\n\nTool result for {tool_name}:\n{tool_output}\n"
                            ));
                            continue;
                        }
                        final_text = Some(text);
                        break;
                    }
                    Some(Err(error)) => {
                        error_line = Some((format!("model request failed: {error}"), Some(1)));
                        break;
                    }
                    None => {
                        stopped = true;
                        break;
                    }
                }
            }

            if stopped {
                let seconds = timeout.as_secs();
                let line = format!(
                    "agent {adapter_name:?} did not finish within {seconds}s (timeout or cancellation)"
                );
                let _ = tx.send(AgentEvent::Output {
                    stream: OutputStream::Stderr,
                    line,
                });
                let _ = tx.send(AgentEvent::Finished {
                    exit_code: None,
                    success: false,
                });
                return;
            }
            if let Some((line, code)) = error_line {
                let _ = tx.send(AgentEvent::Output {
                    stream: OutputStream::Stderr,
                    line,
                });
                let _ = tx.send(AgentEvent::Finished {
                    exit_code: code,
                    success: false,
                });
                return;
            }
            let Some(text) = final_text else {
                let _ = tx.send(AgentEvent::Output {
                    stream: OutputStream::Stderr,
                    line: format!(
                        "model agent reached the tool step limit ({max_steps} steps) without a final answer"
                    ),
                });
                let _ = tx.send(AgentEvent::Finished {
                    exit_code: Some(1),
                    success: false,
                });
                return;
            };

            if text.is_empty() {
                let _ = tx.send(AgentEvent::Output {
                    stream: OutputStream::Stdout,
                    line: "(no output)".to_owned(),
                });
            } else {
                let mut lines = text.lines().map(str::trim_end);
                for line in lines.by_ref().take(MAX_OUTPUT_LINES) {
                    if !line.is_empty() {
                        let _ = tx.send(AgentEvent::Output {
                            stream: OutputStream::Stdout,
                            line: line.to_owned(),
                        });
                    }
                }
                if lines.next().is_some() {
                    let _ = tx.send(AgentEvent::Output {
                        stream: OutputStream::Stdout,
                        line: format!("... (output truncated to {MAX_OUTPUT_LINES} lines)"),
                    });
                }
            }
            let _ = tx.send(AgentEvent::Finished {
                exit_code: Some(0),
                success: true,
            });
        });

        Ok(AgentSessionHandle {
            session,
            events: rx,
            control: AgentControl::new(stop_tx),
        })
    }
}

fn strip_code_fence(text: &str) -> &str {
    let trimmed = text.trim();
    if let Some(rest) = trimmed.strip_prefix("```") {
        let rest = rest.strip_prefix("json").unwrap_or(rest).trim_start();
        return rest
            .strip_suffix("```")
            .map(str::trim)
            .unwrap_or(rest.trim());
    }
    trimmed
}

fn parse_tool_call(text: &str) -> Option<(String, Value)> {
    let candidate = strip_code_fence(text);
    if !candidate.starts_with('{') {
        return None;
    }
    let value: Value = serde_json::from_str(candidate).ok()?;
    let object = value.as_object()?;
    let tool = object.get("tool").and_then(Value::as_str)?.trim();
    if tool.is_empty() {
        return None;
    }
    let arguments = object
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let arguments = if arguments.is_object() {
        arguments
    } else {
        json!({})
    };
    Some((tool.to_owned(), arguments))
}

fn first_line_summary(text: &str) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("(no output)");
    let count = line.chars().count();
    let mut summary: String = line.chars().take(160).collect();
    if count > 160 {
        summary.push_str("...");
    }
    summary
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::Mutex;
    use std::time::Duration;
    use veyqo_core::{EmployeeId, RunId, TaskId};
    use veyqo_models::{FakeModelProvider, ModelResponse};

    fn request(prompt: &str) -> AgentRequest {
        AgentRequest {
            run_id: RunId::new(),
            task_id: TaskId::new(),
            employee_id: EmployeeId::new(),
            prompt: prompt.to_owned(),
            workspace: std::env::temp_dir(),
            timeout: Duration::from_secs(5),
        }
    }

    #[tokio::test]
    async fn model_agent_streams_reply_and_finishes_successfully() {
        let provider = Arc::new(FakeModelProvider::new("line one\nline two\n"));
        let agent = ModelAgent::new("model", provider, "fake-model");
        let handle = agent.start(request("do it")).await.expect("start");
        assert_eq!(handle.session.adapter, "model");

        let mut rx = handle.events;
        let mut events = Vec::new();
        while let Some(event) = rx.recv().await {
            events.push(event);
        }
        assert!(matches!(
            events.first(),
            Some(AgentEvent::Started { pid: None })
        ));
        let lines: Vec<&str> = events
            .iter()
            .filter_map(|event| match event {
                AgentEvent::Output {
                    stream: OutputStream::Stdout,
                    line,
                } => Some(line.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(lines, vec!["line one", "line two"]);
        assert_eq!(
            events.last(),
            Some(&AgentEvent::Finished {
                exit_code: Some(0),
                success: true
            })
        );
    }

    struct ScriptedProvider {
        replies: Mutex<VecDeque<String>>,
        requests: Mutex<Vec<ModelRequest>>,
    }

    impl ScriptedProvider {
        fn new(replies: &[&str]) -> Self {
            Self {
                replies: Mutex::new(replies.iter().map(|reply| (*reply).to_owned()).collect()),
                requests: Mutex::new(Vec::new()),
            }
        }
    }

    #[async_trait]
    impl ModelProvider for ScriptedProvider {
        fn name(&self) -> &str {
            "scripted"
        }

        async fn generate(&self, request: ModelRequest) -> Result<ModelResponse, HarnessError> {
            self.requests.lock().expect("lock").push(request.clone());
            let text = self
                .replies
                .lock()
                .expect("lock")
                .pop_front()
                .unwrap_or_else(|| "fallback".to_owned());
            Ok(ModelResponse {
                text,
                model: request.model,
                usage: None,
            })
        }
    }

    #[tokio::test]
    async fn model_agent_runs_tool_loop_with_workspace_context() {
        let dir = std::env::temp_dir().join(format!(
            "veyqo-model-tools-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("time")
                .as_nanos()
        ));
        std::fs::create_dir_all(dir.join("src")).expect("dirs");
        std::fs::write(
            dir.join("src/auth.rs"),
            "pub fn login(user: &str) -> bool { !user.is_empty() }\n",
        )
        .expect("write");

        let provider = Arc::new(ScriptedProvider::new(&[
            r#"{"tool":"read_file","arguments":{"path":"src/auth.rs"}}"#,
            "Done: the login function accepts non-empty users.",
        ]));
        let tools = ToolsConfig {
            enabled: true,
            allowed: vec!["read_file".to_owned()],
            context_files: 1,
            ..ToolsConfig::default()
        };
        let agent = ModelAgent::new("model", provider.clone(), "fake-model").with_tools(tools);
        let mut req = request("Update the login check in auth");
        req.workspace = dir.clone();
        let handle = agent.start(req).await.expect("start");
        let mut rx = handle.events;
        let mut events = Vec::new();
        while let Some(event) = rx.recv().await {
            events.push(event);
        }
        let lines: Vec<&str> = events
            .iter()
            .filter_map(|event| match event {
                AgentEvent::Output {
                    stream: OutputStream::Stdout,
                    line,
                } => Some(line.as_str()),
                _ => None,
            })
            .collect();
        assert!(
            lines
                .iter()
                .any(|line| line.starts_with("[tool] read_file")),
            "{lines:?}"
        );
        assert!(
            lines.iter().any(|line| line.starts_with("[tool result]")),
            "{lines:?}"
        );
        assert!(
            lines
                .iter()
                .any(|line| line.contains("Done: the login function")),
            "{lines:?}"
        );
        assert!(matches!(
            events.last(),
            Some(AgentEvent::Finished {
                exit_code: Some(0),
                success: true
            })
        ));
        let requests = provider.requests.lock().expect("lock");
        assert_eq!(requests.len(), 2);
        assert!(
            requests[0].prompt.contains("Project context"),
            "{}",
            requests[0].prompt
        );
        assert!(
            requests[0].prompt.contains("src/auth.rs"),
            "{}",
            requests[0].prompt
        );
        assert!(
            requests[0]
                .system
                .as_deref()
                .unwrap_or("")
                .contains("Available tools")
        );
        assert!(
            requests[1].prompt.contains("pub fn login"),
            "{}",
            requests[1].prompt
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn model_agent_reports_unknown_tool_to_the_model_and_step_limit() {
        let dir = std::env::temp_dir().join(format!(
            "veyqo-model-tools-limit-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("time")
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("dir");
        let provider = Arc::new(ScriptedProvider::new(&[
            r#"{"tool":"missing","arguments":{}}"#,
            "Still done",
        ]));
        let tools = ToolsConfig {
            enabled: true,
            allowed: vec!["read_file".to_owned()],
            max_steps: 2,
            context_files: 0,
            ..ToolsConfig::default()
        };
        let agent = ModelAgent::new("model", provider.clone(), "fake-model").with_tools(tools);
        let mut req = request("Try a tool");
        req.workspace = dir.clone();
        let handle = agent.start(req).await.expect("start");
        let mut rx = handle.events;
        let mut events = Vec::new();
        while let Some(event) = rx.recv().await {
            events.push(event);
        }
        assert!(
            events.iter().any(|event| matches!(
                event,
                AgentEvent::Output { line, .. } if line.contains("[tool result] Tool error:")
                    && line.contains("unknown tool")
            )),
            "events: {events:?}"
        );
        assert!(matches!(
            events.last(),
            Some(AgentEvent::Finished {
                exit_code: Some(0),
                success: true
            })
        ));
        let requests = provider.requests.lock().expect("lock");
        assert!(
            requests[1]
                .prompt
                .contains("Tool error: invalid input: unknown tool")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn model_agent_fails_at_the_tool_step_limit_without_a_final_answer() {
        let dir = std::env::temp_dir().join(format!(
            "veyqo-model-tools-step-limit-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("time")
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("dir");
        let provider = Arc::new(ScriptedProvider::new(&[
            r#"{"tool":"missing","arguments":{}}"#,
        ]));
        let tools = ToolsConfig {
            enabled: true,
            allowed: vec!["read_file".to_owned()],
            max_steps: 1,
            context_files: 0,
            ..ToolsConfig::default()
        };
        let agent = ModelAgent::new("model", provider, "fake-model").with_tools(tools);
        let mut req = request("Try a tool");
        req.workspace = dir.clone();
        let handle = agent.start(req).await.expect("start");
        let mut rx = handle.events;
        let mut events = Vec::new();
        while let Some(event) = rx.recv().await {
            events.push(event);
        }
        assert!(events.iter().any(|event| matches!(
            event,
            AgentEvent::Output { line, .. } if line.contains("tool step limit")
        )));
        assert!(matches!(
            events.last(),
            Some(AgentEvent::Finished {
                exit_code: Some(1),
                success: false
            })
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
