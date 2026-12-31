//! Interactive terminal dashboard (`veyqo tui`).
//!
//! Structure: [`app`] holds state and pure update logic, [`render`] draws
//! state into a frame, and this module owns terminal I/O and the event loop.

pub mod app;
pub mod render;

use std::io::IsTerminal;
use std::path::Path;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use anyhow::bail;
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::DefaultTerminal;
use ratatui::layout::Rect;
use veyqo_core::TaskId;
use veyqo_orchestrator::RunOutcome;
use veyqo_storage::Database;

use crate::project::Project;
use crate::theme::Theme;

use app::{Action, App, Effect, View};

/// Open the dashboard. Requires an interactive, non-dumb terminal.
pub async fn run(project: Project, theme: Theme) -> anyhow::Result<()> {
    if !std::io::stdout().is_terminal() {
        bail!(
            "`veyqo tui` needs an interactive terminal (stdout is not a terminal).\n\
             Use `veyqo status`, `veyqo runs list`, or `veyqo report` for plain output."
        );
    }
    if std::env::var("TERM")
        .map(|term| term.eq_ignore_ascii_case("dumb"))
        .unwrap_or(false)
    {
        bail!(
            "TERM=dumb cannot show the TUI.\n\
             Use `veyqo status`, `veyqo runs list`, or `veyqo report` for plain output."
        );
    }

    let db = project.database().await?;
    let mut app = App::new(
        project.config.project.name.clone(),
        project.config_path.display().to_string(),
        project.db_path.display().to_string(),
    );
    refresh_all(&db, &mut app).await?;

    let (worker_tx, worker_rx) = mpsc::channel::<String>();
    let mut terminal = ratatui::init();
    let guard = RestoreGuard;
    let loop_result = event_loop(
        &mut terminal,
        &mut app,
        &db,
        &theme,
        &project,
        &worker_tx,
        &worker_rx,
    )
    .await;
    drop(guard);
    loop_result
}

/// Restores the terminal on every exit path, including errors and panics
/// (ratatui's panic hook restores too; restore is idempotent).
struct RestoreGuard;

impl Drop for RestoreGuard {
    fn drop(&mut self) {
        ratatui::restore();
    }
}

async fn event_loop(
    terminal: &mut DefaultTerminal,
    app: &mut App,
    db: &Database,
    theme: &Theme,
    project: &Project,
    worker_tx: &Sender<String>,
    worker_rx: &Receiver<String>,
) -> anyhow::Result<()> {
    let mut last_refresh = Instant::now();
    loop {
        let size = terminal.size()?;
        let area = Rect::new(0, 0, size.width, size.height);
        app.max_scroll = render::max_scroll(area, app, theme);
        terminal.draw(|frame| render::draw(frame, app, theme))?;

        if event::poll(Duration::from_millis(100))?
            && let Event::Key(key) = event::read()?
            && key.kind == KeyEventKind::Press
            && let Some(action) = map_key(key)
        {
            match app.handle(action) {
                Effect::None => {}
                Effect::Quit => {
                    app.should_quit = true;
                    break;
                }
                Effect::ReloadAll => {
                    refresh_all(db, app).await?;
                    last_refresh = Instant::now();
                }
                Effect::ReloadDetails => {
                    load_details(db, app).await?;
                    last_refresh = Instant::now();
                }
                Effect::Approve { task_id, title } => {
                    start_worker(project, worker_tx, task_id, title, true, app);
                }
                Effect::Reject { task_id, title } => {
                    start_worker(project, worker_tx, task_id, title, false, app);
                }
            }
        }

        while let Ok(message) = worker_rx.try_recv() {
            app.busy = None;
            app.status = Some(message);
            refresh_all(db, app).await?;
            last_refresh = Instant::now();
        }

        if app.should_quit {
            break;
        }

        let interval = if app.busy.is_some() {
            Duration::from_millis(800)
        } else {
            Duration::from_millis(2000)
        };
        if last_refresh.elapsed() >= interval {
            refresh_all(db, app).await?;
            last_refresh = Instant::now();
        }
    }
    Ok(())
}

fn map_key(key: KeyEvent) -> Option<Action> {
    if key.modifiers.contains(KeyModifiers::CONTROL) {
        return match key.code {
            KeyCode::Char('c') => Some(Action::Quit),
            _ => None,
        };
    }
    if key.modifiers.contains(KeyModifiers::ALT) {
        return None;
    }
    match key.code {
        KeyCode::Char('q') => Some(Action::Quit),
        KeyCode::Char('j') | KeyCode::Down => Some(Action::NextItem),
        KeyCode::Char('k') | KeyCode::Up => Some(Action::PrevItem),
        KeyCode::Char('r') => Some(Action::Refresh),
        KeyCode::Tab | KeyCode::BackTab => Some(Action::ToggleFocus),
        KeyCode::Right | KeyCode::Char('l') => Some(Action::NextTab),
        KeyCode::Left | KeyCode::Char('h') => Some(Action::PrevTab),
        KeyCode::Char('1') => Some(Action::FocusView(View::Overview)),
        KeyCode::Char('2') => Some(Action::FocusView(View::Tasks)),
        KeyCode::Char('3') => Some(Action::FocusView(View::Events)),
        KeyCode::PageDown => Some(Action::PageDown),
        KeyCode::PageUp => Some(Action::PageUp),
        KeyCode::Char('a') => Some(Action::Approve),
        KeyCode::Char('x') => Some(Action::Reject),
        KeyCode::Char('y') => Some(Action::Confirm),
        KeyCode::Char('n') => Some(Action::Cancel),
        KeyCode::Esc => Some(Action::Back),
        _ => None,
    }
}

async fn refresh_all(db: &Database, app: &mut App) -> anyhow::Result<()> {
    let mut runs = db.list_runs().await?;
    runs.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    app.set_runs(runs);
    load_details(db, app).await
}

async fn load_details(db: &Database, app: &mut App) -> anyhow::Result<()> {
    let Some(run_id) = app.selected_run().map(|run| run.id) else {
        app.set_details(Vec::new(), Vec::new());
        return Ok(());
    };
    let tasks = db.list_tasks(run_id).await?;
    let events = db.list_events(run_id).await?;
    app.set_details(tasks, events);
    Ok(())
}

fn start_worker(
    project: &Project,
    tx: &Sender<String>,
    task_id: TaskId,
    title: String,
    approve: bool,
    app: &mut App,
) {
    app.busy = Some(format!(
        "{} {title:?}…",
        if approve { "Approving" } else { "Rejecting" }
    ));
    app.status = None;
    let config_path = project.config_path.clone();
    let tx = tx.clone();
    std::thread::spawn(move || {
        let message = run_worker(&config_path, task_id, &title, approve);
        let _ = tx.send(message);
    });
}

fn run_worker(config_path: &Path, task_id: TaskId, title: &str, approve: bool) -> String {
    let verb = if approve { "Approved" } else { "Rejected" };
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => return format!("{verb}? Worker failed to start: {error}"),
    };
    runtime.block_on(async {
        let project = match Project::load(config_path) {
            Ok(project) => project,
            Err(error) => return format!("Worker failed: {error:#}"),
        };
        let harness = match project.harness().await {
            Ok(harness) => harness,
            Err(error) => return format!("Worker failed: {error:#}"),
        };
        let result = if approve {
            harness.approve_task(task_id).await
        } else {
            harness.reject_task(task_id).await
        };
        match result {
            Ok(result) => match result.outcome {
                RunOutcome::Completed => format!("{verb} {title:?}: run completed"),
                RunOutcome::Failed => format!("{verb} {title:?}: run failed"),
                RunOutcome::Cancelled => format!("{verb} {title:?}: run cancelled"),
                RunOutcome::Paused => format!("{verb} {title:?}: run paused"),
                RunOutcome::WaitingForApproval { .. } => {
                    format!("{verb} {title:?}: run waits for another approval")
                }
            },
            Err(error) => format!(
                "Could not {} {title:?}: {error}",
                if approve { "approve" } else { "reject" }
            ),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, modifiers)
    }

    #[test]
    fn navigation_keys_map_to_actions() {
        assert_eq!(
            map_key(key(KeyCode::Char('j'), KeyModifiers::NONE)),
            Some(Action::NextItem)
        );
        assert_eq!(
            map_key(key(KeyCode::Down, KeyModifiers::NONE)),
            Some(Action::NextItem)
        );
        assert_eq!(
            map_key(key(KeyCode::Char('k'), KeyModifiers::NONE)),
            Some(Action::PrevItem)
        );
        assert_eq!(
            map_key(key(KeyCode::Up, KeyModifiers::NONE)),
            Some(Action::PrevItem)
        );
        assert_eq!(
            map_key(key(KeyCode::Tab, KeyModifiers::NONE)),
            Some(Action::ToggleFocus)
        );
        assert_eq!(
            map_key(key(KeyCode::BackTab, KeyModifiers::SHIFT)),
            Some(Action::ToggleFocus)
        );
        assert_eq!(
            map_key(key(KeyCode::Char('1'), KeyModifiers::NONE)),
            Some(Action::FocusView(View::Overview))
        );
        assert_eq!(
            map_key(key(KeyCode::Char('2'), KeyModifiers::NONE)),
            Some(Action::FocusView(View::Tasks))
        );
        assert_eq!(
            map_key(key(KeyCode::Char('3'), KeyModifiers::NONE)),
            Some(Action::FocusView(View::Events))
        );
        assert_eq!(
            map_key(key(KeyCode::Right, KeyModifiers::NONE)),
            Some(Action::NextTab)
        );
        assert_eq!(
            map_key(key(KeyCode::Left, KeyModifiers::NONE)),
            Some(Action::PrevTab)
        );
    }

    #[test]
    fn action_and_quit_keys_map() {
        assert_eq!(
            map_key(key(KeyCode::Char('a'), KeyModifiers::NONE)),
            Some(Action::Approve)
        );
        assert_eq!(
            map_key(key(KeyCode::Char('x'), KeyModifiers::NONE)),
            Some(Action::Reject)
        );
        assert_eq!(
            map_key(key(KeyCode::Char('y'), KeyModifiers::NONE)),
            Some(Action::Confirm)
        );
        assert_eq!(
            map_key(key(KeyCode::Char('n'), KeyModifiers::NONE)),
            Some(Action::Cancel)
        );
        assert_eq!(
            map_key(key(KeyCode::Esc, KeyModifiers::NONE)),
            Some(Action::Back)
        );
        assert_eq!(
            map_key(key(KeyCode::Char('r'), KeyModifiers::NONE)),
            Some(Action::Refresh)
        );
        assert_eq!(
            map_key(key(KeyCode::Char('q'), KeyModifiers::NONE)),
            Some(Action::Quit)
        );
        assert_eq!(
            map_key(key(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            Some(Action::Quit)
        );
        assert_eq!(map_key(key(KeyCode::Char('z'), KeyModifiers::NONE)), None);
        assert_eq!(map_key(key(KeyCode::Char('c'), KeyModifiers::ALT)), None);
    }
}
