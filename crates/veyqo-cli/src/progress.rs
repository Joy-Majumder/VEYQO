//! Live progress for `veyqo run` on interactive terminals.
//!
//! A background task follows the new run in SQLite and prints task events as
//! they happen. Pipes and non-TTY output skip this and print only the report.

use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::Value;
use veyqo_core::{Event, EventId, RunId, TaskId};
use veyqo_orchestrator::{Harness, RunResult};
use veyqo_storage::Database;

use crate::project::{Project, one_line};
use crate::theme::{Theme, Tone};

const SPINNER_UNICODE: &[&str] = &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
const SPINNER_ASCII: &[&str] = &["|", "/", "-", "\\"];

/// Run an objective and show live task events on an interactive terminal.
pub async fn run_objective_with_progress(
    project: &Project,
    harness: &Harness,
    objective: &str,
    theme: &Theme,
) -> anyhow::Result<RunResult> {
    if !theme.ansi_enabled() {
        return Ok(harness.run_objective(objective).await?);
    }

    let existing: HashSet<RunId> = harness
        .db()
        .list_runs()
        .await?
        .into_iter()
        .map(|run| run.id)
        .collect();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_flag = stop.clone();
    let db_path = project.db_path.clone();
    let theme = *theme;
    let monitor = std::thread::spawn(move || {
        let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        else {
            return;
        };
        runtime.block_on(monitor_loop(db_path, existing, stop_flag, theme));
    });
    let result = harness.run_objective(objective).await;
    stop.store(true, Ordering::SeqCst);
    let _ = monitor.join();
    Ok(result?)
}

async fn monitor_loop(
    db_path: PathBuf,
    existing: HashSet<RunId>,
    stop: Arc<AtomicBool>,
    theme: Theme,
) {
    let Ok(db) = Database::open(&db_path).await else {
        return;
    };
    let mut run_id: Option<RunId> = None;
    let mut seen: HashSet<EventId> = HashSet::new();
    let mut titles: HashMap<TaskId, String> = HashMap::new();
    let mut spinner_drawn = false;
    let mut frame = 0usize;

    loop {
        let stopping = stop.load(Ordering::SeqCst);

        if run_id.is_none()
            && let Ok(runs) = db.list_runs().await
        {
            run_id = runs
                .iter()
                .filter(|run| !existing.contains(&run.id))
                .max_by_key(|run| run.created_at)
                .map(|run| run.id);
        }

        if let Some(id) = run_id {
            if let Ok(events) = db.list_events(id).await {
                for event in events {
                    if !seen.insert(event.id) {
                        continue;
                    }
                    if spinner_drawn {
                        print!("\r\x1b[2K");
                        spinner_drawn = false;
                    }
                    print_event(&event, &mut titles, &theme);
                }
            }
        } else if !stopping {
            let frames = if theme.unicode_enabled() {
                SPINNER_UNICODE
            } else {
                SPINNER_ASCII
            };
            print!(
                "\r\x1b[2K{} {}",
                theme.tone(Tone::Accent, frames[frame % frames.len()]),
                theme.tone(Tone::Muted, "Planning objective…")
            );
            let _ = std::io::stdout().flush();
            spinner_drawn = true;
            frame += 1;
        }

        if stopping {
            if spinner_drawn {
                print!("\r\x1b[2K");
                let _ = std::io::stdout().flush();
            }
            break;
        }
        tokio::time::sleep(Duration::from_millis(120)).await;
    }
}

fn print_event(event: &Event, titles: &mut HashMap<TaskId, String>, theme: &Theme) {
    let data: Value = event
        .data
        .as_deref()
        .and_then(|data| serde_json::from_str(data).ok())
        .unwrap_or(Value::Null);
    let string = |key: &str| data.get(key).and_then(Value::as_str).unwrap_or("");

    if event.kind == "task_created" {
        if let (Some(task_id), Some(title)) =
            (event.task_id, data.get("title").and_then(Value::as_str))
        {
            titles.insert(task_id, title.to_owned());
        }
        return;
    }

    let title = event
        .task_id
        .map(|task_id| {
            titles
                .get(&task_id)
                .cloned()
                .unwrap_or_else(|| task_id.to_string())
        })
        .unwrap_or_default();
    let bold_title = theme.tone(Tone::Bold, &title);
    let muted = |text: &str| theme.tone(Tone::Muted, text);

    let line = match event.kind.as_str() {
        "plan_accepted" => {
            let count = data.get("tasks").and_then(Value::as_u64).unwrap_or(0);
            let summary = string("summary");
            let tail = if summary.is_empty() {
                muted(&format!("· {count} task(s)"))
            } else {
                muted(&format!("· {count} task(s) · {}", one_line(summary, 80)))
            };
            format!("{} {tail}", theme.tone(Tone::Bold, "Plan accepted"))
        }
        "task_started" => format!("{} {bold_title}", theme.tone(Tone::Accent, "◐")),
        "task_completed" => {
            let commands = data
                .get("verification_commands")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let passed = data
                .get("verification_passed")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let note = if commands == 0 {
                "no verification configured".to_owned()
            } else {
                format!("verification {passed}/{commands}")
            };
            format!(
                "{} {bold_title} {}",
                theme.tone(Tone::Success, "✓"),
                muted(&format!("· {note}"))
            )
        }
        "task_failed" => {
            let error = string("error");
            format!(
                "{} {bold_title} {}",
                theme.tone(Tone::Error, "✗"),
                theme.tone(Tone::Error, &format!("· {}", one_line(error, 100)))
            )
        }
        "task_retried" => {
            let attempts = data
                .get("failed_attempts")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let max = data.get("max_retries").and_then(Value::as_u64).unwrap_or(0);
            let error = string("error");
            format!(
                "{} {bold_title} {}",
                theme.tone(Tone::Warning, "↻"),
                muted(&format!(
                    "· retry {attempts}/{max}: {}",
                    one_line(error, 80)
                ))
            )
        }
        "approval_requested" => format!(
            "{} {bold_title} {}",
            theme.tone(Tone::Warning, "!"),
            theme.tone(Tone::Warning, "needs your approval")
        ),
        "task_cancelled" => format!(
            "{} {}",
            theme.tone(Tone::Muted, "■"),
            muted(&one_line(&title, 100))
        ),
        "run_completed" => theme.tone(Tone::Success, "✓ Run completed"),
        "run_failed" => {
            let error = string("error");
            format!(
                "{} {}",
                theme.tone(Tone::Error, "✗ Run failed"),
                theme.tone(Tone::Error, &format!("· {}", one_line(error, 100)))
            )
        }
        _ => return,
    };
    println!("{line}");
}
