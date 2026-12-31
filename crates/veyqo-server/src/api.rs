//! JSON API handlers and the live event stream.

use std::collections::VecDeque;
use std::convert::Infallible;
use std::time::Duration;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use futures::Stream;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use veyqo_core::{Event, Run, RunId, Task, TaskId, TaskStatus, VERSION};
use veyqo_orchestrator::{Harness, employees_from_config, render_report};

use crate::auth::{authorize, check_origin};
use crate::{ApiError, AppState};

/// Maximum objective length accepted by the API.
const MAX_OBJECTIVE_CHARS: usize = 10_000;
/// Default and maximum number of events returned by the REST endpoint.
const DEFAULT_EVENT_LIMIT: usize = 500;
const MAX_EVENT_LIMIT: usize = 2_000;
/// How often a live stream checks the database for new events.
const STREAM_POLL: Duration = Duration::from_millis(500);

fn harness(state: &AppState) -> Harness {
    Harness::new(
        state.config().clone(),
        state.db().clone(),
        state.project_dir().to_path_buf(),
    )
}

fn parse_run_id(text: &str) -> Result<RunId, ApiError> {
    text.parse()
        .map_err(|_| ApiError::bad_request(format!("invalid run ID {text:?}")))
}

fn parse_task_id(text: &str) -> Result<TaskId, ApiError> {
    text.parse()
        .map_err(|_| ApiError::bad_request(format!("invalid task ID {text:?}")))
}

fn sorted_runs(runs: &mut [Run]) {
    runs.sort_by(|a, b| b.created_at.cmp(&a.created_at));
}

/// `GET /api/v1/health` (no sign-in needed).
pub(crate) async fn health() -> Json<Value> {
    Json(json!({
        "status": "ok",
        "service": "veyqo",
        "version": VERSION,
    }))
}

/// One run with task counts for the sidebar.
#[derive(Serialize)]
struct RunSummary {
    run: Run,
    task_counts: TaskCounts,
}

#[derive(Serialize, Default)]
struct TaskCounts {
    total: usize,
    completed: usize,
    failed: usize,
    waiting: usize,
}

/// `GET /api/v1/runs`
pub(crate) async fn list_runs(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    authorize(&state, &headers)?;
    let db = state.db();
    let mut runs = db.list_runs().await?;
    sorted_runs(&mut runs);
    let mut summaries = Vec::with_capacity(runs.len());
    for run in runs {
        let tasks = db.list_tasks(run.id).await?;
        let mut counts = TaskCounts {
            total: tasks.len(),
            ..TaskCounts::default()
        };
        for task in tasks {
            match task.status {
                TaskStatus::Completed => counts.completed += 1,
                TaskStatus::Failed => counts.failed += 1,
                TaskStatus::WaitingForApproval => counts.waiting += 1,
                _ => {}
            }
        }
        summaries.push(RunSummary {
            run,
            task_counts: counts,
        });
    }
    Ok(Json(json!({ "runs": summaries })))
}

/// Request body for `POST /api/v1/runs`.
#[derive(Deserialize)]
pub(crate) struct CreateRunRequest {
    objective: String,
}

/// `POST /api/v1/runs` — create a run and plan/execute it in the background.
pub(crate) async fn create_run(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<CreateRunRequest>,
) -> Result<Response, ApiError> {
    authorize(&state, &headers)?;
    check_origin(&headers)?;
    let objective = body.objective.trim();
    if objective.is_empty() {
        return Err(ApiError::bad_request("objective must not be empty"));
    }
    if objective.chars().count() > MAX_OBJECTIVE_CHARS {
        return Err(ApiError::bad_request(format!(
            "objective is too long (maximum {MAX_OBJECTIVE_CHARS} characters)"
        )));
    }

    let run = harness(&state).create_run(objective).await?;
    state.begin_run(run.id);
    let worker_state = state.clone();
    let worker_harness = harness(&state);
    let run_id = run.id;
    tokio::spawn(async move {
        let _ = worker_harness.plan_and_execute(run_id).await;
        worker_state.end_run(run_id);
    });

    Ok((StatusCode::ACCEPTED, Json(json!({ "run": run }))).into_response())
}

/// `GET /api/v1/runs/{id}` — run, tasks, and the rendered report.
pub(crate) async fn get_run(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    authorize(&state, &headers)?;
    let run_id = parse_run_id(&id)?;
    let db = state.db();
    let Some(run) = db.get_run(run_id).await? else {
        return Err(ApiError::not_found(format!("run not found: {run_id}")));
    };
    let tasks = db.list_tasks(run_id).await?;
    let report = render_report(&run, &tasks);
    Ok(Json(json!({
        "run": run,
        "tasks": tasks,
        "report": report,
    })))
}

/// `POST /api/v1/runs/{id}/cancel`
pub(crate) async fn cancel_run(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    authorize(&state, &headers)?;
    check_origin(&headers)?;
    let run_id = parse_run_id(&id)?;
    let run = harness(&state).cancel_run(run_id).await?;
    Ok(Json(json!({ "run": run })))
}

/// `POST /api/v1/runs/{id}/pause`
pub(crate) async fn pause_run(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    authorize(&state, &headers)?;
    check_origin(&headers)?;
    let run_id = parse_run_id(&id)?;
    let run = harness(&state).pause_run(run_id).await?;
    Ok(Json(json!({ "run": run })))
}

/// `POST /api/v1/runs/{id}/resume` — continue an unfinished run in the background.
pub(crate) async fn resume_run(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    authorize(&state, &headers)?;
    check_origin(&headers)?;
    let run_id = parse_run_id(&id)?;
    let Some(run) = state.db().get_run(run_id).await? else {
        return Err(ApiError::not_found(format!("run not found: {run_id}")));
    };
    if run.status.is_terminal() {
        return Err(ApiError::conflict(format!(
            "run {run_id} is already finished (status: {})",
            run.status.as_str()
        )));
    }
    if run.status == veyqo_core::RunStatus::WaitingForApproval {
        return Err(ApiError::conflict(
            "approve or reject the waiting task first",
        ));
    }
    let run = harness(&state).resume_run(run_id).await?;
    if !state.begin_run(run_id) {
        return Err(ApiError::conflict("run is already executing"));
    }
    let worker_state = state.clone();
    let worker_harness = harness(&state);
    tokio::spawn(async move {
        let _ = worker_harness.execute_run(run_id).await;
        worker_state.end_run(run_id);
    });
    Ok((StatusCode::ACCEPTED, Json(json!({ "run": run }))).into_response())
}

/// Query for `GET /api/v1/tasks`.
#[derive(Deserialize)]
pub(crate) struct TaskQuery {
    run_id: Option<String>,
}

/// `GET /api/v1/tasks` — tasks for one run, or for all runs.
pub(crate) async fn list_tasks(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<TaskQuery>,
) -> Result<Json<Value>, ApiError> {
    authorize(&state, &headers)?;
    let db = state.db();
    let tasks: Vec<Task> = match query.run_id {
        Some(run_id) => db.list_tasks(parse_run_id(&run_id)?).await?,
        None => {
            let mut runs = db.list_runs().await?;
            sorted_runs(&mut runs);
            let mut tasks = Vec::new();
            for run in runs {
                tasks.extend(db.list_tasks(run.id).await?);
            }
            tasks
        }
    };
    Ok(Json(json!({ "tasks": tasks })))
}

/// `GET /api/v1/tasks/{id}` — task fields and agent sessions.
pub(crate) async fn get_task(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    authorize(&state, &headers)?;
    let task_id = parse_task_id(&id)?;
    let db = state.db();
    let Some(task) = db.get_task(task_id).await? else {
        return Err(ApiError::not_found(format!("task not found: {task_id}")));
    };
    let sessions = db.list_sessions(task_id).await?;
    Ok(Json(json!({ "task": task, "sessions": sessions })))
}

/// `GET /api/v1/employees` — configured team and project info.
pub(crate) async fn list_employees(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    authorize(&state, &headers)?;
    let config = state.config();
    let employees = employees_from_config(config);
    Ok(Json(json!({
        "employees": employees,
        "project": {
            "name": config.project.name,
            "workspace": config.project.workspace,
            "boss": config.boss.name,
            "verification_commands": config.verification.commands,
        },
    })))
}

/// `GET /api/v1/approvals` — tasks that wait for an owner decision.
pub(crate) async fn list_approvals(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    authorize(&state, &headers)?;
    let db = state.db();
    let mut runs = db.list_runs().await?;
    sorted_runs(&mut runs);
    let mut approvals = Vec::new();
    for run in runs {
        if run.status.is_terminal() {
            continue;
        }
        for task in db.list_tasks(run.id).await? {
            if task.status == TaskStatus::WaitingForApproval && !task.approved {
                approvals.push(json!({ "task": task, "run": run }));
            }
        }
    }
    Ok(Json(json!({ "approvals": approvals })))
}

/// Request body for `POST /api/v1/approvals/{task_id}/decision`.
#[derive(Deserialize)]
pub(crate) struct DecisionRequest {
    decision: String,
}

/// `POST /api/v1/approvals/{task_id}/decision` — approve or reject a task.
pub(crate) async fn decide_approval(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(task_id): Path<String>,
    Json(body): Json<DecisionRequest>,
) -> Result<Response, ApiError> {
    authorize(&state, &headers)?;
    check_origin(&headers)?;
    let task_id = parse_task_id(&task_id)?;
    let Some(task) = state.db().get_task(task_id).await? else {
        return Err(ApiError::not_found(format!("task not found: {task_id}")));
    };

    match body.decision.as_str() {
        "approve" => {
            if task.status != TaskStatus::WaitingForApproval {
                return Err(ApiError::conflict(format!(
                    "task {task_id} is not waiting for approval (status: {})",
                    task.status.as_str()
                )));
            }
            if !state.begin_run(task.run_id) {
                return Err(ApiError::conflict("run is already executing"));
            }
            let worker_state = state.clone();
            let worker_harness = harness(&state);
            tokio::spawn(async move {
                let _ = worker_harness.approve_task(task_id).await;
                worker_state.end_run(task.run_id);
            });
            Ok((
                StatusCode::ACCEPTED,
                Json(json!({ "ok": true, "decision": "approve" })),
            )
                .into_response())
        }
        "reject" => {
            let result = harness(&state).reject_task(task_id).await?;
            Ok(
                Json(json!({ "ok": true, "decision": "reject", "run": result.run }))
                    .into_response(),
            )
        }
        other => Err(ApiError::bad_request(format!(
            "decision must be \"approve\" or \"reject\", got {other:?}"
        ))),
    }
}

/// `GET /api/v1/reports/{run_id}` — the execution report for a run.
pub(crate) async fn get_report(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    authorize(&state, &headers)?;
    let run_id = parse_run_id(&id)?;
    let db = state.db();
    let Some(run) = db.get_run(run_id).await? else {
        return Err(ApiError::not_found(format!("run not found: {run_id}")));
    };
    let tasks = db.list_tasks(run_id).await?;
    let report = render_report(&run, &tasks);
    Ok(Json(
        json!({ "run": run, "tasks": tasks, "report": report }),
    ))
}

/// An event with `data` parsed into JSON when possible.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct ApiEvent {
    id: String,
    run_id: RunId,
    task_id: Option<TaskId>,
    kind: String,
    data: Option<Value>,
    created_at: DateTime<Utc>,
}

impl From<&Event> for ApiEvent {
    fn from(event: &Event) -> Self {
        let data = event.data.as_deref().map(|text| {
            serde_json::from_str::<Value>(text).unwrap_or_else(|_| Value::String(text.to_owned()))
        });
        Self {
            id: event.id.to_string(),
            run_id: event.run_id,
            task_id: event.task_id,
            kind: event.kind.clone(),
            data,
            created_at: event.created_at,
        }
    }
}

/// Query for `GET /api/v1/events`.
#[derive(Deserialize)]
pub(crate) struct EventsQuery {
    run_id: String,
    after: Option<String>,
    limit: Option<usize>,
}

/// `GET /api/v1/events?run_id=...`
pub(crate) async fn list_events(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<EventsQuery>,
) -> Result<Json<Value>, ApiError> {
    authorize(&state, &headers)?;
    let run_id = parse_run_id(&query.run_id)?;
    let events = state.db().list_events(run_id).await?;
    let events = match query.after.as_deref() {
        Some(cursor) => after_cursor(&events, Some(cursor)),
        None => after_cursor(&events, None),
    };
    let limit = query
        .limit
        .unwrap_or(DEFAULT_EVENT_LIMIT)
        .clamp(1, MAX_EVENT_LIMIT);
    let start = events.len().saturating_sub(limit);
    Ok(Json(json!({ "events": events[start..] })))
}

fn after_cursor(events: &[Event], cursor: Option<&str>) -> Vec<ApiEvent> {
    match cursor {
        None => events.iter().map(ApiEvent::from).collect(),
        Some(cursor) => match events
            .iter()
            .position(|event| event.id.to_string() == cursor)
        {
            Some(index) => events[index + 1..].iter().map(ApiEvent::from).collect(),
            // The cursor is unknown (for example, the database was reset).
            // Send everything; the client removes duplicate IDs.
            None => events.iter().map(ApiEvent::from).collect(),
        },
    }
}

/// Query for `GET /api/v1/events/stream`.
#[derive(Deserialize)]
pub(crate) struct StreamQuery {
    run_id: String,
    after: Option<String>,
}

struct StreamState {
    state: AppState,
    run_id: RunId,
    cursor: Option<String>,
    initialized: bool,
    pending: VecDeque<ApiEvent>,
}

/// `GET /api/v1/events/stream?run_id=...&after=<event_id>` — live updates.
pub(crate) async fn event_stream(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<StreamQuery>,
) -> Result<Sse<impl Stream<Item = Result<SseEvent, Infallible>>>, ApiError> {
    authorize(&state, &headers)?;
    let run_id = parse_run_id(&query.run_id)?;
    let cursor = query.after.or_else(|| {
        headers
            .get("last-event-id")
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned)
    });
    let initial = StreamState {
        state,
        run_id,
        cursor,
        initialized: false,
        pending: VecDeque::new(),
    };

    let stream = futures::stream::unfold(initial, |mut current| async move {
        loop {
            if let Some(event) = current.pending.pop_front() {
                current.cursor = Some(event.id.clone());
                let data = serde_json::to_string(&event).unwrap_or_else(|_| "{}".to_owned());
                let sse = SseEvent::default().id(event.id).data(data);
                return Some((Ok::<_, Infallible>(sse), current));
            }

            tokio::time::sleep(STREAM_POLL).await;
            let events = match current.state.db().list_events(current.run_id).await {
                Ok(events) => events,
                Err(_) => continue,
            };

            if !current.initialized {
                current.initialized = true;
                if current.cursor.is_none() {
                    // Start with only new events, not the existing history.
                    current.cursor = events.last().map(|event| event.id.to_string());
                    continue;
                }
            }

            current.pending = after_cursor(&events, current.cursor.as_deref()).into();
        }
    });

    Ok(Sse::new(stream).keep_alive(
        KeepAlive::new()
            .interval(Duration::from_secs(15))
            .text("keep-alive"),
    ))
}
