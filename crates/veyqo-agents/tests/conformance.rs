//! Conformance tests shared by every agent adapter.
//!
//! Each adapter must:
//! - resolve from a preset or `[adapters.<name>]` config;
//! - emit `Started`, then zero or more `Output` lines, then one `Finished`;
//! - report a failed run with `Finished.success == false`;
//! - keep the adapter name on the session.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use tokio::sync::mpsc;
use veyqo_agents::{
    AdapterKind, AgentAdapter, AgentEvent, AgentRequest, CommandAgent, FakeAgent, ModelAgent,
    OutputStream, build_adapter, preset, resolve_adapter,
};
use veyqo_core::{Config, EmployeeId, HarnessError, RunId, TaskId};
use veyqo_models::{FakeModelProvider, ModelProvider, ModelRequest, ModelResponse};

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

async fn collect(mut rx: mpsc::UnboundedReceiver<AgentEvent>) -> Vec<AgentEvent> {
    let mut events = Vec::new();
    while let Some(event) = rx.recv().await {
        events.push(event);
    }
    events
}

fn assert_valid_event_order(events: &[AgentEvent], label: &str) {
    assert!(
        matches!(events.first(), Some(AgentEvent::Started { .. })),
        "{label}: first event must be Started, got {:?}",
        events.first()
    );
    let finished: Vec<&AgentEvent> = events
        .iter()
        .filter(|event| matches!(event, AgentEvent::Finished { .. }))
        .collect();
    assert_eq!(finished.len(), 1, "{label}: exactly one Finished event");
    assert!(
        matches!(events.last(), Some(AgentEvent::Finished { .. })),
        "{label}: last event must be Finished"
    );
    assert!(
        events
            .iter()
            .filter(|event| matches!(event, AgentEvent::Output { .. }))
            .count()
            <= 501,
        "{label}: output line limit"
    );
}

#[test]
fn every_preset_resolves_and_custom_adapters_overwrite_presets() {
    let config = Config::default();
    for name in ["fake", "opencode", "codex", "claude", "gemini", "freebuff"] {
        let spec = preset(name).unwrap_or_else(|| panic!("preset {name} is missing"));
        assert_eq!(spec.name, name);
        let resolved = resolve_adapter(name, &config).expect("resolve from default config");
        assert_eq!(resolved.name, name);
    }
    assert!(preset("model").is_none());
    assert!(resolve_adapter("model", &config).is_err());
    assert!(resolve_adapter("missing", &config).is_err());

    let text = r#"
[boss]
provider = "fake"
model = "boss-model"

[adapters.fake]
command = "my-fake"
args = ["run", "{prompt}"]

[adapters.custom-model]
provider = "fake"
model = "custom-model"
"#;
    let config = Config::from_toml_str(text).expect("config");
    let fake = resolve_adapter("fake", &config).expect("override fake");
    assert!(matches!(fake.kind, AdapterKind::Command { .. }));
    let model = resolve_adapter("custom-model", &config).expect("custom model");
    assert!(matches!(model.kind, AdapterKind::Model { .. }));
    let boss_model = resolve_adapter("model", &config).expect("model preset");
    assert_eq!(
        boss_model.kind,
        AdapterKind::Model {
            provider: "fake".to_owned(),
            model: "boss-model".to_owned(),
            base_url: None,
            api_key_env: None,
        }
    );
    assert!(build_adapter("custom-model", &config).is_ok());
}

#[tokio::test]
async fn fake_agent_contract() {
    let agent = FakeAgent::new();
    let handle = agent.start(request("do the task")).await.expect("start");
    assert_eq!(handle.session.adapter, "fake");
    let events = collect(handle.events).await;
    assert_valid_event_order(&events, "fake");
    assert!(matches!(
        events.last(),
        Some(AgentEvent::Finished {
            exit_code: Some(0),
            success: true
        })
    ));
}

#[cfg(unix)]
#[tokio::test]
async fn command_agent_contract_for_success_and_failure() {
    let agent = CommandAgent::new(
        "echoer",
        "sh",
        vec!["-c".into(), "printf 'line one\\nline two\\n'".into()],
    );
    let handle = agent.start(request("ignored")).await.expect("start");
    assert_eq!(handle.session.adapter, "echoer");
    let events = collect(handle.events).await;
    assert_valid_event_order(&events, "command success");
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
    assert!(matches!(
        events.last(),
        Some(AgentEvent::Finished {
            exit_code: Some(0),
            success: true
        })
    ));

    let failing = CommandAgent::new(
        "failer",
        "sh",
        vec!["-c".into(), "echo boom >&2; exit 2".into()],
    );
    let handle = failing.start(request("ignored")).await.expect("start");
    let events = collect(handle.events).await;
    assert_valid_event_order(&events, "command failure");
    assert!(events.iter().any(|event| matches!(
        event,
        AgentEvent::Output {
            stream: OutputStream::Stderr,
            line
        } if line == "boom"
    )));
    assert!(matches!(
        events.last(),
        Some(AgentEvent::Finished {
            exit_code: Some(2),
            success: false
        })
    ));
}

struct FailingProvider;

#[async_trait]
impl ModelProvider for FailingProvider {
    fn name(&self) -> &str {
        "failing"
    }

    async fn generate(&self, _request: ModelRequest) -> Result<ModelResponse, HarnessError> {
        Err(HarnessError::Model("provider failed".to_owned()))
    }
}

#[tokio::test]
async fn model_agent_contract_for_success_and_failure() {
    let success = ModelAgent::new(
        "model",
        Arc::new(FakeModelProvider::new("answer line")),
        "fake-model",
    );
    let handle = success.start(request("do it")).await.expect("start");
    assert_eq!(handle.session.adapter, "model");
    let events = collect(handle.events).await;
    assert_valid_event_order(&events, "model success");
    assert!(events.iter().any(|event| matches!(
        event,
        AgentEvent::Output {
            stream: OutputStream::Stdout,
            line
        } if line == "answer line"
    )));
    assert!(matches!(
        events.last(),
        Some(AgentEvent::Finished {
            exit_code: Some(0),
            success: true
        })
    ));

    let failure = ModelAgent::new("model", Arc::new(FailingProvider), "failing-model");
    let handle = failure.start(request("do it")).await.expect("start");
    let events = collect(handle.events).await;
    assert_valid_event_order(&events, "model failure");
    assert!(events.iter().any(|event| matches!(
        event,
        AgentEvent::Output {
            stream: OutputStream::Stderr,
            line
        } if line.contains("provider failed")
    )));
    assert!(matches!(
        events.last(),
        Some(AgentEvent::Finished {
            exit_code: Some(1),
            success: false
        })
    ));
}
