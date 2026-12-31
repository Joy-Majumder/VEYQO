//! Model-backed agent: completes one task through a hosted or local model API.
//!
//! This adapter is for employees that work through a model provider instead of
//! an external coding-agent CLI. It has no tools. It sends the task prompt to
//! the model, streams the reply as output lines, and reports success or
//! failure. The harness still verifies the result with `[verification]`
//! commands.

use std::sync::Arc;

use async_trait::async_trait;
use tokio::sync::{mpsc, oneshot};
use veyqo_core::{AgentSession, HarnessError};
use veyqo_models::{ModelProvider, ModelRequest};

use crate::{
    AgentAdapter, AgentControl, AgentEvent, AgentRequest, AgentSessionHandle, OutputStream,
};

/// Maximum number of output lines sent for one model reply.
const MAX_OUTPUT_LINES: usize = 500;

/// System instruction sent with each task.
const SYSTEM_PROMPT: &str = "You are an AI employee in VEYQO, an AI workforce harness. \
Complete the assigned task and reply with the result. Be concise. \
Put a short summary of what you did on the last line.";

/// An agent that asks a model provider to complete one task.
pub struct ModelAgent {
    name: String,
    provider: Arc<dyn ModelProvider>,
    model: String,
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
        }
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
        let session = AgentSession::new(request.task_id, request.employee_id, &self.name);

        let (tx, rx) = mpsc::unbounded_channel();
        let (stop_tx, mut stop_rx) = oneshot::channel();

        tokio::spawn(async move {
            let _ = tx.send(AgentEvent::Started { pid: None });

            let model_request = ModelRequest {
                model,
                system: Some(SYSTEM_PROMPT.to_owned()),
                prompt: request.prompt,
                temperature: Some(0.2),
                max_tokens: Some(2048),
                json_response: false,
            };
            let mut generate = Box::pin(provider.generate(model_request));
            let result = tokio::select! {
                result = &mut generate => Some(result),
                _ = &mut stop_rx => None,
                _ = tokio::time::sleep(timeout) => None,
            };

            match result {
                Some(Ok(response)) => {
                    let text = response.text.trim();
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
                }
                Some(Err(error)) => {
                    let _ = tx.send(AgentEvent::Output {
                        stream: OutputStream::Stderr,
                        line: format!("model request failed: {error}"),
                    });
                    let _ = tx.send(AgentEvent::Finished {
                        exit_code: Some(1),
                        success: false,
                    });
                }
                None => {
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
                }
            }
        });

        Ok(AgentSessionHandle {
            session,
            events: rx,
            control: AgentControl::new(stop_tx),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use veyqo_core::{EmployeeId, RunId, TaskId};
    use veyqo_models::FakeModelProvider;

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
}
