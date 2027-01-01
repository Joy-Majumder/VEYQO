//! API tests for the dashboard server, using an in-process router.

use std::path::PathBuf;
use std::time::Duration;

use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode};
use futures::StreamExt;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;
use veyqo_core::Config;
use veyqo_orchestrator::plan::{Plan, PlanTask};
use veyqo_orchestrator::{Harness, RunOutcome};
use veyqo_server::{AppState, router};
use veyqo_storage::Database;

const TOKEN: &str = "test-token-0123456789abcdef";

const CONFIG: &str = r#"
[project]
name = "web-test"
workspace = "./workspace"

[[employees]]
id = "dev"
role = "developer"
agent = "fake"

[[employees]]
id = "rev"
role = "reviewer"
agent = "fake"

[resources]
max_retries_per_task = 0

[verification]
commands = ["echo verified > verification.txt"]
"#;

async fn setup(tag: &str) -> (PathBuf, AppState) {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("veyqo-web-{tag}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let config = Config::from_toml_str(CONFIG).expect("config");
    let db = Database::open(dir.join(".veyqo").join("veyqo.db"))
        .await
        .expect("db");
    let state = AppState::new(dir.clone(), config, db, TOKEN);
    (dir, state)
}

fn harness(state: &AppState) -> Harness {
    Harness::new(
        state.config().clone(),
        state.db().clone(),
        state.project_dir().to_path_buf(),
    )
}

fn gated_plan() -> Plan {
    Plan {
        summary: "deploy plan".to_owned(),
        tasks: vec![
            PlanTask {
                key: "work".to_owned(),
                title: "Work".to_owned(),
                description: "Do the work.".to_owned(),
                acceptance_criteria: Vec::new(),
                required_capabilities: Vec::new(),
                depends_on: Vec::new(),
                priority: 1,
                requires_approval: false,
            },
            PlanTask {
                key: "deploy".to_owned(),
                title: "Deploy".to_owned(),
                description: "Deploy the result.".to_owned(),
                acceptance_criteria: Vec::new(),
                required_capabilities: Vec::new(),
                depends_on: vec!["work".to_owned()],
                priority: 0,
                requires_approval: true,
            },
        ],
    }
}

fn request(
    method: Method,
    uri: &str,
    headers: &[(&str, &str)],
    body: Option<Value>,
) -> Request<Body> {
    let mut builder = Request::builder().method(method).uri(uri);
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    match body {
        Some(value) => builder
            .header("content-type", "application/json")
            .body(Body::from(value.to_string()))
            .expect("request"),
        None => builder.body(Body::empty()).expect("request"),
    }
}

async fn send(state: &AppState, request: Request<Body>) -> (StatusCode, HeaderMap, String) {
    let response = router(state.clone())
        .oneshot(request)
        .await
        .expect("response");
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    (
        status,
        headers,
        String::from_utf8_lossy(&bytes).into_owned(),
    )
}

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|error| panic!("invalid JSON ({error}): {text}"))
}

async fn login(state: &AppState) -> String {
    let (status, headers, _) = send(
        state,
        request(
            Method::POST,
            "/api/v1/auth/session",
            &[],
            Some(json!({ "token": TOKEN })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let set_cookie = headers
        .get("set-cookie")
        .and_then(|value| value.to_str().ok())
        .expect("set-cookie header")
        .to_owned();
    assert!(set_cookie.contains("HttpOnly"));
    assert!(set_cookie.contains("SameSite=Strict"));
    assert!(set_cookie.starts_with("veyqo_session="));
    set_cookie
        .split(';')
        .next()
        .expect("cookie pair")
        .to_owned()
}

async fn wait_for_run(
    state: &AppState,
    cookie: &str,
    run_id: &str,
    done: impl Fn(&Value) -> bool,
) -> Value {
    for _ in 0..160 {
        let (status, _, body) = send(
            state,
            request(
                Method::GET,
                &format!("/api/v1/runs/{run_id}"),
                &[("cookie", cookie)],
                None,
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let value = json_body(&body);
        if done(&value) {
            return value;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("run {run_id} did not reach the expected state in time");
}

#[tokio::test]
async fn health_is_public_and_data_needs_auth() {
    let (dir, state) = setup("auth").await;

    let (status, _, body) = send(&state, request(Method::GET, "/api/v1/health", &[], None)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json_body(&body)["status"], "ok");

    let (status, _, body) = send(&state, request(Method::GET, "/api/v1/runs", &[], None)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(json_body(&body)["error"]["code"], "unauthorized");

    // Wrong token.
    let (status, _, _) = send(
        &state,
        request(
            Method::POST,
            "/api/v1/auth/session",
            &[],
            Some(json!({ "token": "wrong" })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Right token sets an HttpOnly session cookie.
    let cookie = login(&state).await;

    let (status, _, body) = send(
        &state,
        request(
            Method::GET,
            "/api/v1/auth/session",
            &[("cookie", &cookie)],
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json_body(&body)["mode"], "cookie");

    // Bearer token works for scripts.
    let bearer = format!("Bearer {TOKEN}");
    let (status, _, body) = send(
        &state,
        request(
            Method::GET,
            "/api/v1/employees",
            &[("authorization", &bearer)],
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let employees = json_body(&body);
    assert_eq!(employees["project"]["name"], "web-test");
    assert_eq!(employees["employees"].as_array().expect("list").len(), 2);

    // A wrong bearer token is rejected.
    let (status, _, _) = send(
        &state,
        request(
            Method::GET,
            "/api/v1/runs",
            &[("authorization", "Bearer nope")],
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Sign out revokes the session.
    let (status, _, _) = send(
        &state,
        request(
            Method::DELETE,
            "/api/v1/auth/session",
            &[("cookie", &cookie)],
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _, _) = send(
        &state,
        request(Method::GET, "/api/v1/runs", &[("cookie", &cookie)], None),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn creates_run_and_reports_results() {
    let (dir, state) = setup("run").await;
    let cookie = login(&state).await;

    let (status, _, body) = send(
        &state,
        request(
            Method::POST,
            "/api/v1/runs",
            &[("cookie", &cookie)],
            Some(json!({ "objective": "Build a small TODO CLI in Rust" })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "body: {body}");
    let run_id = json_body(&body)["run"]["id"]
        .as_str()
        .expect("run id")
        .to_owned();

    let detail = wait_for_run(&state, &cookie, &run_id, |value| {
        value["run"]["status"] == "completed"
    })
    .await;
    let tasks = detail["tasks"].as_array().expect("tasks");
    assert_eq!(tasks.len(), 2);
    assert!(tasks.iter().all(|task| task["status"] == "completed"));
    assert!(
        detail["report"]
            .as_str()
            .expect("report")
            .contains("Status: completed")
    );
    assert!(
        detail["report"]
            .as_str()
            .expect("report")
            .contains("Completed: 2, Failed: 0")
    );

    // Harness verification ran in the workspace.
    let marker = std::fs::read_to_string(dir.join("workspace").join("verification.txt"))
        .expect("verification file");
    assert_eq!(marker.trim(), "verified");

    // Runs list has counts.
    let (status, _, body) = send(
        &state,
        request(Method::GET, "/api/v1/runs", &[("cookie", &cookie)], None),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let runs = json_body(&body);
    assert_eq!(runs["runs"][0]["run"]["id"], run_id.as_str());
    assert_eq!(runs["runs"][0]["task_counts"]["completed"], 2);
    assert_eq!(runs["runs"][0]["task_counts"]["total"], 2);

    // Events include verification and completion.
    let (status, _, body) = send(
        &state,
        request(
            Method::GET,
            &format!("/api/v1/events?run_id={run_id}"),
            &[("cookie", &cookie)],
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let events = json_body(&body);
    let kinds: Vec<&str> = events["events"]
        .as_array()
        .expect("events")
        .iter()
        .filter_map(|event| event["kind"].as_str())
        .collect();
    for expected in [
        "run_created",
        "plan_accepted",
        "verification_completed",
        "task_completed",
        "run_completed",
    ] {
        assert!(kinds.contains(&expected), "missing event {expected}");
    }

    // Report endpoint.
    let (status, _, body) = send(
        &state,
        request(
            Method::GET,
            &format!("/api/v1/reports/{run_id}"),
            &[("cookie", &cookie)],
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        json_body(&body)["report"]
            .as_str()
            .expect("report")
            .contains("VEYQO EXECUTION REPORT")
    );

    // Tasks endpoint filters by run.
    let (status, _, body) = send(
        &state,
        request(
            Method::GET,
            &format!("/api/v1/tasks?run_id={run_id}"),
            &[("cookie", &cookie)],
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        json_body(&body)["tasks"].as_array().expect("tasks").len(),
        2
    );

    // Invalid input and unknown IDs give clear errors.
    let (status, _, _) = send(
        &state,
        request(
            Method::POST,
            "/api/v1/runs",
            &[("cookie", &cookie)],
            Some(json!({ "objective": "   " })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, _, _) = send(
        &state,
        request(
            Method::GET,
            "/api/v1/runs/not-a-uuid",
            &[("cookie", &cookie)],
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn approvals_need_owner_and_same_origin() {
    let (dir, state) = setup("approval").await;
    let harness = harness(&state);
    let waiting = harness
        .run_plan("Ship it", gated_plan())
        .await
        .expect("run plan");
    assert_eq!(
        waiting.run.status,
        veyqo_core::RunStatus::WaitingForApproval
    );
    let run_id = waiting.run.id.to_string();

    let cookie = login(&state).await;

    let (status, _, body) = send(
        &state,
        request(
            Method::GET,
            "/api/v1/approvals",
            &[("cookie", &cookie)],
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let approvals = json_body(&body);
    let task_id = approvals["approvals"][0]["task"]["id"]
        .as_str()
        .expect("task id")
        .to_owned();
    assert_eq!(approvals["approvals"][0]["task"]["title"], "Deploy");

    // Resume of a run that waits for approval is rejected with a hint.
    let (status, _, body) = send(
        &state,
        request(
            Method::POST,
            &format!("/api/v1/runs/{run_id}/resume"),
            &[("cookie", &cookie)],
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(
        json_body(&body)["error"]["message"]
            .as_str()
            .expect("message")
            .contains("approve or reject")
    );

    // Cross-origin browser writes are refused.
    let (status, _, _) = send(
        &state,
        request(
            Method::POST,
            &format!("/api/v1/approvals/{task_id}/decision"),
            &[
                ("cookie", &cookie),
                ("origin", "http://evil.example"),
                ("host", "127.0.0.1:7331"),
            ],
            Some(json!({ "decision": "approve" })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Same-origin approve works and continues the run in the background.
    let (status, _, body) = send(
        &state,
        request(
            Method::POST,
            &format!("/api/v1/approvals/{task_id}/decision"),
            &[
                ("cookie", &cookie),
                ("origin", "http://127.0.0.1:7331"),
                ("host", "127.0.0.1:7331"),
            ],
            Some(json!({ "decision": "approve" })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "body: {body}");

    let detail = wait_for_run(&state, &cookie, &run_id, |value| {
        value["run"]["status"] == "completed"
    })
    .await;
    let deploy = detail["tasks"]
        .as_array()
        .expect("tasks")
        .iter()
        .find(|task| task["title"] == "Deploy")
        .expect("deploy task");
    assert_eq!(deploy["approved"], true);
    assert_eq!(deploy["status"], "completed");

    // A bad decision value is rejected with a clear error.
    let (status, _, body) = send(
        &state,
        request(
            Method::POST,
            &format!("/api/v1/approvals/{task_id}/decision"),
            &[("cookie", &cookie)],
            Some(json!({ "decision": "maybe" })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "body: {body}");
    assert!(
        json_body(&body)["error"]["message"]
            .as_str()
            .expect("message")
            .contains("approve")
    );

    // A task that is not waiting for approval cannot be decided again.
    let (status, _, _) = send(
        &state,
        request(
            Method::POST,
            &format!("/api/v1/approvals/{task_id}/decision"),
            &[("cookie", &cookie)],
            Some(json!({ "decision": "approve" })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Reject a second gated run with a bearer token.
    let second = harness
        .run_plan("Ship it again", gated_plan())
        .await
        .expect("second run plan");
    assert!(matches!(
        second.outcome,
        RunOutcome::WaitingForApproval { .. }
    ));
    let second_id = second.run.id.to_string();
    let (_, _, body) = send(
        &state,
        request(
            Method::GET,
            "/api/v1/approvals",
            &[("authorization", &format!("Bearer {TOKEN}"))],
            None,
        ),
    )
    .await;
    let task_id = json_body(&body)["approvals"][0]["task"]["id"]
        .as_str()
        .expect("task id")
        .to_owned();
    let (status, _, body) = send(
        &state,
        request(
            Method::POST,
            &format!("/api/v1/approvals/{task_id}/decision"),
            &[("authorization", &format!("Bearer {TOKEN}"))],
            Some(json!({ "decision": "reject" })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(json_body(&body)["run"]["status"], "failed");

    let (_, _, body) = send(
        &state,
        request(
            Method::GET,
            &format!("/api/v1/runs/{second_id}"),
            &[("cookie", &cookie)],
            None,
        ),
    )
    .await;
    let detail = json_body(&body);
    assert_eq!(detail["run"]["status"], "failed");

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn pauses_and_resumes_a_run() {
    let (dir, state) = setup("pause").await;
    let cookie = login(&state).await;
    let run = harness(&state)
        .create_run("Pause this run")
        .await
        .expect("create run");
    let run_id = run.id.to_string();

    // Pause needs a session.
    let (status, _, _) = send(
        &state,
        request(
            Method::POST,
            &format!("/api/v1/runs/{run_id}/pause"),
            &[],
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Cross-origin browser writes are refused.
    let (status, _, _) = send(
        &state,
        request(
            Method::POST,
            &format!("/api/v1/runs/{run_id}/pause"),
            &[
                ("cookie", &cookie),
                ("origin", "http://evil.example"),
                ("host", "127.0.0.1:7331"),
            ],
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Same-origin pause works and is safe to repeat.
    for _ in 0..2 {
        let (status, _, body) = send(
            &state,
            request(
                Method::POST,
                &format!("/api/v1/runs/{run_id}/pause"),
                &[
                    ("cookie", &cookie),
                    ("origin", "http://127.0.0.1:7331"),
                    ("host", "127.0.0.1:7331"),
                ],
                None,
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "body: {body}");
        assert_eq!(json_body(&body)["run"]["status"], "paused");
    }

    // Resume continues the run in the background until it completes.
    let (status, _, body) = send(
        &state,
        request(
            Method::POST,
            &format!("/api/v1/runs/{run_id}/resume"),
            &[
                ("cookie", &cookie),
                ("origin", "http://127.0.0.1:7331"),
                ("host", "127.0.0.1:7331"),
            ],
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "body: {body}");
    let detail = wait_for_run(&state, &cookie, &run_id, |value| {
        value["run"]["status"] == "completed"
    })
    .await;
    assert_eq!(detail["run"]["status"], "completed");

    // A finished run can be neither paused nor resumed.
    let (status, _, _) = send(
        &state,
        request(
            Method::POST,
            &format!("/api/v1/runs/{run_id}/pause"),
            &[("cookie", &cookie)],
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, _, _) = send(
        &state,
        request(
            Method::POST,
            &format!("/api/v1/runs/{run_id}/resume"),
            &[("cookie", &cookie)],
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Events log the pause and the resume.
    let (status, _, body) = send(
        &state,
        request(
            Method::GET,
            &format!("/api/v1/events?run_id={run_id}"),
            &[("cookie", &cookie)],
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let events = json_body(&body);
    let kinds: Vec<&str> = events["events"]
        .as_array()
        .expect("events")
        .iter()
        .filter_map(|event| event["kind"].as_str())
        .collect();
    for expected in ["run_paused", "run_resumed", "run_completed"] {
        assert!(kinds.contains(&expected), "missing event {expected}");
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn event_stream_sends_new_events() {
    let (dir, state) = setup("stream").await;
    let harness = harness(&state);
    let waiting = harness
        .run_plan("Stream it", gated_plan())
        .await
        .expect("run plan");
    let run_id = waiting.run.id.to_string();
    let last_event = state
        .db()
        .list_events(waiting.run.id)
        .await
        .expect("events")
        .last()
        .expect("at least one event")
        .id
        .to_string();

    let cookie = login(&state).await;
    let (_, _, body) = send(
        &state,
        request(
            Method::GET,
            "/api/v1/approvals",
            &[("cookie", &cookie)],
            None,
        ),
    )
    .await;
    let task_id = json_body(&body)["approvals"][0]["task"]["id"]
        .as_str()
        .expect("task id")
        .to_owned();

    let stream_request = request(
        Method::GET,
        &format!("/api/v1/events/stream?run_id={run_id}&after={last_event}"),
        &[("cookie", &cookie)],
        None,
    );
    let response = router(state.clone())
        .oneshot(stream_request)
        .await
        .expect("stream response");
    assert_eq!(response.status(), StatusCode::OK);
    assert!(
        response
            .headers()
            .get("content-type")
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.starts_with("text/event-stream"))
    );
    let mut body = response.into_body().into_data_stream();

    // Reject in the background while reading the stream.
    let reject_state = state.clone();
    let reject_cookie = cookie.clone();
    let trigger = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(150)).await;
        let (status, _, _) = send(
            &reject_state,
            request(
                Method::POST,
                &format!("/api/v1/approvals/{task_id}/decision"),
                &[("cookie", &reject_cookie)],
                Some(json!({ "decision": "reject" })),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
    });

    let mut received = String::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while !received.contains("approval_rejected") {
        let frame = tokio::time::timeout_at(deadline, body.next())
            .await
            .expect("stream event in time")
            .expect("stream is open")
            .expect("stream frame");
        received.push_str(&String::from_utf8_lossy(&frame));
    }
    assert!(received.contains("id:"));
    assert!(received.contains("approval_rejected"));
    trigger.await.expect("reject task");

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn setup_reports_planner_providers_and_tests_the_model() {
    let (dir, state) = setup("setup").await;
    let (status, _, _) = send(&state, request(Method::GET, "/api/v1/setup", &[], None)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let cookie = login(&state).await;
    let (status, _, body) = send(
        &state,
        request(Method::GET, "/api/v1/setup", &[("cookie", &cookie)], None),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let value = json_body(&body);
    assert_eq!(value["planner"]["mode"], "deterministic");
    assert_eq!(value["planner"]["ready"], true);
    let provider_names: Vec<&str> = value["providers"]
        .as_array()
        .expect("providers")
        .iter()
        .filter_map(|item| item["name"].as_str())
        .collect();
    assert!(provider_names.contains(&"anthropic"));
    assert!(provider_names.contains(&"gemini"));
    assert!(
        value["adapters"]
            .as_array()
            .expect("adapters")
            .iter()
            .any(|item| item["name"] == "fake" && item["ready"] == true)
    );

    // Without a model provider, a model test is rejected clearly.
    let (status, _, body) = send(
        &state,
        request(
            Method::POST,
            "/api/v1/setup/test-model",
            &[("cookie", &cookie)],
            Some(json!({})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body.contains("no model provider"));
    let _ = std::fs::remove_dir_all(&dir);

    // A model provider setup reports ready and answers a test prompt.
    let config = Config::from_toml_str(&format!(
        "{CONFIG}\n[boss]\nprovider = \"fake\"\nmodel = \"fake-model\"\n\n[providers.deepseek]\nkind = \"openai-compatible\"\nbase_url = \"https://api.deepseek.com/v1\"\napi_key_env = \"VEYQO_TEST_MISSING_DEEPSEEK_KEY\"\n"
    ))
    .expect("config");
    let dir = std::env::temp_dir().join(format!("veyqo-web-setup-model-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let db = Database::open(dir.join(".veyqo").join("veyqo.db"))
        .await
        .expect("db");
    let state = AppState::new(dir.clone(), config, db, TOKEN);
    let cookie = login(&state).await;

    let (status, _, body) = send(
        &state,
        request(Method::GET, "/api/v1/setup", &[("cookie", &cookie)], None),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let value = json_body(&body);
    assert_eq!(value["planner"]["mode"], "model");
    assert_eq!(value["planner"]["provider"], "fake");
    assert_eq!(value["planner"]["ready"], true);
    let deepseek = value["providers"]
        .as_array()
        .expect("providers")
        .iter()
        .find(|item| item["name"] == "deepseek")
        .expect("custom provider");
    assert_eq!(deepseek["source"], "config");
    assert_eq!(deepseek["key_optional"], false);
    assert_eq!(deepseek["key_set"].as_array().expect("key_set").len(), 0);

    let (status, _, body) = send(
        &state,
        request(
            Method::POST,
            "/api/v1/setup/test-model",
            &[("cookie", &cookie)],
            Some(json!({})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    let value = json_body(&body);
    assert_eq!(value["ok"], true);
    assert_eq!(value["provider"], "fake");
    assert!(
        value["reply"]
            .as_str()
            .is_some_and(|reply| reply.contains("Fake model plan"))
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn api_security_headers_and_cookie_origin_checks() {
    let (dir, state) = setup("security").await;

    // API responses cannot be cached and are not sniffed.
    let (status, headers, _) =
        send(&state, request(Method::GET, "/api/v1/health", &[], None)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        headers
            .get("cache-control")
            .and_then(|value| value.to_str().ok()),
        Some("no-store")
    );
    assert_eq!(
        headers
            .get("x-content-type-options")
            .and_then(|value| value.to_str().ok()),
        Some("nosniff")
    );
    assert_eq!(
        headers
            .get("referrer-policy")
            .and_then(|value| value.to_str().ok()),
        Some("no-referrer")
    );

    // Cross-origin sign-in is refused and sets no cookie.
    let (status, headers, _) = send(
        &state,
        request(
            Method::POST,
            "/api/v1/auth/session",
            &[
                ("origin", "http://evil.example"),
                ("host", "127.0.0.1:7331"),
            ],
            Some(json!({ "token": TOKEN })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(headers.get("set-cookie").is_none());

    // Same-origin sign-in over HTTPS sets a Secure cookie.
    let (status, headers, _) = send(
        &state,
        request(
            Method::POST,
            "/api/v1/auth/session",
            &[
                ("origin", "https://127.0.0.1:7331"),
                ("host", "127.0.0.1:7331"),
            ],
            Some(json!({ "token": TOKEN })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let cookie = headers
        .get("set-cookie")
        .and_then(|value| value.to_str().ok())
        .expect("set-cookie");
    assert!(cookie.contains("HttpOnly"));
    assert!(cookie.contains("SameSite=Strict"));
    assert!(cookie.contains("Secure"));

    // Logout from another origin is refused.
    let (status, _, _) = send(
        &state,
        request(
            Method::DELETE,
            "/api/v1/auth/session",
            &[
                ("origin", "http://evil.example"),
                ("host", "127.0.0.1:7331"),
            ],
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn serves_dashboard_assets() {
    let (dir, state) = setup("assets").await;
    let (status, headers, body) = send(&state, request(Method::GET, "/", &[], None)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        headers
            .get("content-type")
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.starts_with("text/html"))
    );
    assert!(headers.get("content-security-policy").is_some());
    assert!(body.contains("VEYQO"));
    assert!(body.contains("/app.js"));
    assert!(!body.contains("http://cdn"));

    let (status, _, body) = send(&state, request(Method::GET, "/app.js", &[], None)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("EventSource"));

    let (status, _, body) = send(&state, request(Method::GET, "/styles.css", &[], None)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("--paper"));

    let (status, headers, body) = send(&state, request(Method::GET, "/sw.js", &[], None)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("caches"));
    assert!(
        headers
            .get("content-security-policy")
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.contains("worker-src 'self'"))
    );

    let (status, headers, _) = send(&state, request(Method::GET, "/favicon.png", &[], None)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        headers
            .get("content-type")
            .and_then(|value| value.to_str().ok()),
        Some("image/png")
    );

    let (status, _, _) = send(&state, request(Method::GET, "/icon-256.png", &[], None)).await;
    assert_eq!(status, StatusCode::OK);

    let _ = std::fs::remove_dir_all(&dir);
}
