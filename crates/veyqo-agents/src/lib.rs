//! Agent adapters: start an AI agent for one task and capture its events.
//!
//! An adapter is a runtime. It owns tools, context, and the execution loop.
//! VEYQO starts it, records its events, and enforces timeouts. Any agent that
//! accepts a prompt on its command line or on stdin can run through the
//! generic [`CommandAgent`].

mod command;
mod fake;
mod model;
pub mod presets;

use std::path::PathBuf;
use std::time::Duration;

use async_trait::async_trait;
use tokio::sync::{mpsc, oneshot};
use veyqo_core::{AgentSession, EmployeeId, HarnessError, RunId, TaskId};

pub use command::CommandAgent;
pub use fake::FakeAgent;
pub use model::ModelAgent;
pub use presets::{
    AdapterKind, AdapterSpec, build_adapter, preset, program_on_path, resolve_adapter,
};

/// What the harness asks an agent to do.
#[derive(Debug, Clone)]
pub struct AgentRequest {
    /// Run that owns the task.
    pub run_id: RunId,
    /// Task to work on.
    pub task_id: TaskId,
    /// Employee assigned to the task.
    pub employee_id: EmployeeId,
    /// Full task prompt, including objective and acceptance criteria.
    pub prompt: String,
    /// Working directory for the agent process.
    pub workspace: PathBuf,
    /// Maximum time for one attempt.
    pub timeout: Duration,
}

/// Which output pipe a line came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputStream {
    /// Standard output.
    Stdout,
    /// Standard error.
    Stderr,
}

impl OutputStream {
    /// Text form used in events.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stdout => "stdout",
            Self::Stderr => "stderr",
        }
    }
}

/// One event from a running agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentEvent {
    /// The agent process or task started.
    Started {
        /// Operating system process ID, if the agent is a process.
        pid: Option<u32>,
    },
    /// One line of output.
    Output {
        /// Output pipe.
        stream: OutputStream,
        /// Line text without the line ending.
        line: String,
    },
    /// The agent finished, failed, timed out, or was stopped.
    Finished {
        /// Exit code, if the process exited normally.
        exit_code: Option<i32>,
        /// True only when the agent completed successfully.
        success: bool,
    },
}

/// A running agent and the events it emits.
pub struct AgentSessionHandle {
    /// Session record with process metadata.
    pub session: AgentSession,
    /// Event stream. It ends after [`AgentEvent::Finished`].
    pub events: mpsc::UnboundedReceiver<AgentEvent>,
    /// Control channel for cancellation.
    pub control: AgentControl,
}

/// Control handle for a running agent.
pub struct AgentControl {
    stop_tx: Option<oneshot::Sender<()>>,
}

impl AgentControl {
    pub(crate) fn new(stop_tx: oneshot::Sender<()>) -> Self {
        Self {
            stop_tx: Some(stop_tx),
        }
    }

    /// Ask the agent to stop.
    pub fn stop(&mut self) {
        if let Some(tx) = self.stop_tx.take() {
            let _ = tx.send(());
        }
    }
}

/// An agent runtime that can run one task.
#[async_trait]
pub trait AgentAdapter: Send + Sync {
    /// Adapter name, such as `fake` or `opencode`.
    fn name(&self) -> &str;

    /// Start the agent for one request.
    async fn start(&self, request: AgentRequest) -> Result<AgentSessionHandle, HarnessError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(prompt: &str, workspace: PathBuf, timeout: Duration) -> AgentRequest {
        AgentRequest {
            run_id: RunId::new(),
            task_id: TaskId::new(),
            employee_id: EmployeeId::new(),
            prompt: prompt.to_owned(),
            workspace,
            timeout,
        }
    }

    async fn collect(handle: AgentSessionHandle) -> Vec<AgentEvent> {
        let mut events = Vec::new();
        let mut rx = handle.events;
        while let Some(event) = rx.recv().await {
            events.push(event);
        }
        events
    }

    #[tokio::test]
    async fn fake_agent_emits_started_output_and_finished() {
        let agent = FakeAgent::new();
        let handle = agent
            .start(request(
                "do the task",
                std::env::temp_dir(),
                Duration::from_secs(5),
            ))
            .await
            .expect("start fake agent");
        let events = collect(handle).await;
        assert!(matches!(events.first(), Some(AgentEvent::Started { .. })));
        assert!(events.iter().any(|event| matches!(
            event,
            AgentEvent::Output {
                stream: OutputStream::Stdout,
                ..
            }
        )));
        assert_eq!(
            events.last(),
            Some(&AgentEvent::Finished {
                exit_code: Some(0),
                success: true
            })
        );
    }

    #[tokio::test]
    async fn fake_agent_can_fail_on_marker() {
        let agent = FakeAgent::new();
        let handle = agent
            .start(request(
                "please FAKE_FAIL now",
                std::env::temp_dir(),
                Duration::from_secs(5),
            ))
            .await
            .expect("start fake agent");
        let events = collect(handle).await;
        assert_eq!(
            events.last(),
            Some(&AgentEvent::Finished {
                exit_code: Some(1),
                success: false
            })
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn command_agent_passes_prompt_as_argument() {
        let agent = CommandAgent::new("sh", "sh", vec!["-c".into(), "echo hello {prompt}".into()]);
        let handle = agent
            .start(request(
                "world",
                std::env::temp_dir(),
                Duration::from_secs(5),
            ))
            .await
            .expect("start command");
        assert_eq!(handle.session.adapter, "sh");
        let events = collect(handle).await;
        assert!(events.iter().any(|event| matches!(
            event,
            AgentEvent::Output { stream: OutputStream::Stdout, line } if line == "hello world"
        )));
        assert_eq!(
            events.last(),
            Some(&AgentEvent::Finished {
                exit_code: Some(0),
                success: true
            })
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn command_agent_sends_prompt_on_stdin_when_no_placeholder() {
        let agent = CommandAgent::new("cat", "sh", vec!["-c".into(), "cat".into()]);
        let handle = agent
            .start(request(
                "from stdin",
                std::env::temp_dir(),
                Duration::from_secs(5),
            ))
            .await
            .expect("start command");
        let events = collect(handle).await;
        assert!(events.iter().any(|event| matches!(
            event,
            AgentEvent::Output { line, .. } if line == "from stdin"
        )));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn command_agent_captures_failure_and_stderr() {
        let agent = CommandAgent::new(
            "sh",
            "sh",
            vec!["-c".into(), "echo boom >&2; exit 3".into()],
        );
        let handle = agent
            .start(request("", std::env::temp_dir(), Duration::from_secs(5)))
            .await
            .expect("start command");
        let events = collect(handle).await;
        assert!(events.iter().any(|event| matches!(
            event,
            AgentEvent::Output { stream: OutputStream::Stderr, line } if line == "boom"
        )));
        assert_eq!(
            events.last(),
            Some(&AgentEvent::Finished {
                exit_code: Some(3),
                success: false
            })
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn command_agent_stops_on_timeout() {
        let agent = CommandAgent::new("sh", "sh", vec!["-c".into(), "sleep 5".into()]);
        let handle = agent
            .start(request(
                "",
                std::env::temp_dir(),
                Duration::from_millis(150),
            ))
            .await
            .expect("start command");
        let events = collect(handle).await;
        assert_eq!(
            events.last(),
            Some(&AgentEvent::Finished {
                exit_code: None,
                success: false
            })
        );
    }

    #[test]
    fn presets_and_custom_adapters_resolve() {
        let mut config = veyqo_core::Config::default();
        let fake = build_adapter("fake", &config).expect("fake adapter");
        assert_eq!(fake.name(), "fake");
        let freebuff = build_adapter("freebuff", &config).expect("freebuff adapter");
        assert_eq!(freebuff.name(), "freebuff");

        config.adapters.insert(
            "my-agent".to_owned(),
            veyqo_core::AdapterConfig {
                command: "my-agent".to_owned(),
                args: vec!["run".to_owned(), "{prompt}".to_owned()],
                provider: None,
                model: None,
                base_url: None,
                api_key_env: None,
            },
        );
        let custom = build_adapter("my-agent", &config).expect("custom adapter");
        assert_eq!(custom.name(), "my-agent");
        assert!(build_adapter("missing", &config).is_err());
        let spec = resolve_adapter("my-agent", &config).expect("spec");
        assert!(matches!(spec.kind, AdapterKind::Command { .. }));
    }

    #[test]
    fn model_preset_and_model_adapter_resolve() {
        let config = veyqo_core::Config::default();
        assert!(build_adapter("model", &config).is_err());

        let text = r#"
[boss]
provider = "fake"
model = "fake-model"

[adapters.writer]
provider = "fake"
model = "fake-writer"
"#;
        let config = veyqo_core::Config::from_toml_str(text).expect("config");
        let spec = resolve_adapter("model", &config).expect("model preset");
        assert_eq!(
            spec.kind,
            AdapterKind::Model {
                provider: "fake".to_owned(),
                model: "fake-model".to_owned(),
                base_url: None,
                api_key_env: None,
            }
        );
        let writer = resolve_adapter("writer", &config).expect("writer adapter");
        assert_eq!(
            writer.kind,
            AdapterKind::Model {
                provider: "fake".to_owned(),
                model: "fake-writer".to_owned(),
                base_url: None,
                api_key_env: None,
            }
        );
        let agent = build_adapter("writer", &config).expect("model adapter");
        assert_eq!(agent.name(), "writer");
    }
}
