//! TUI application state and pure update logic.
//!
//! Input mapping turns key presses into [`Action`] values. [`App::handle`]
//! updates state and returns an [`Effect`] for the event loop to run. Drawing
//! reads this state only.

use veyqo_core::{Event, Run, Task, TaskId, TaskStatus};

/// Minimum terminal width for the dashboard.
pub const MIN_WIDTH: u16 = 72;
/// Minimum terminal height for the dashboard.
pub const MIN_HEIGHT: u16 = 20;

/// Content views inside the main pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    /// Run summary, unresolved items, and approval state.
    Overview,
    /// Task cards with claim, observed result, and evidence.
    Tasks,
    /// Event log for the selected run.
    Events,
}

impl View {
    /// Views in tab order.
    pub const ALL: [View; 3] = [View::Overview, View::Tasks, View::Events];

    /// Tab label.
    pub fn title(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Tasks => "Tasks",
            Self::Events => "Events",
        }
    }

    /// Tab index.
    pub fn index(self) -> usize {
        Self::ALL.iter().position(|view| *view == self).unwrap_or(0)
    }

    /// Next view, wrapping.
    pub fn next(self) -> Self {
        Self::ALL[(self.index() + 1) % Self::ALL.len()]
    }

    /// Previous view, wrapping.
    pub fn prev(self) -> Self {
        Self::ALL[(self.index() + Self::ALL.len() - 1) % Self::ALL.len()]
    }
}

/// Which pane receives item navigation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    /// Run list in the sidebar.
    Runs,
    /// Content pane: task selection or scrolling.
    Content,
}

/// One user intent from a key press.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Exit the dashboard.
    Quit,
    /// Reload all data from the database.
    Refresh,
    /// Next content tab.
    NextTab,
    /// Previous content tab.
    PrevTab,
    /// Move selection or scroll down.
    NextItem,
    /// Move selection or scroll up.
    PrevItem,
    /// Scroll a page down.
    PageDown,
    /// Scroll a page up.
    PageUp,
    /// Switch focus between the run list and the content pane.
    ToggleFocus,
    /// Jump to a view and focus the content pane.
    FocusView(View),
    /// Approve the target waiting task.
    Approve,
    /// Ask to reject the target waiting task.
    Reject,
    /// Confirm the open dialog.
    Confirm,
    /// Cancel the open dialog.
    Cancel,
    /// Close the dialog or return focus to the run list.
    Back,
}

/// Side effect for the event loop after a state update.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// Nothing to do.
    None,
    /// Reload runs, tasks, and events.
    ReloadAll,
    /// Reload tasks and events for the selected run.
    ReloadDetails,
    /// Exit the event loop.
    Quit,
    /// Approve a task in a background worker.
    Approve {
        /// Task that waits for approval.
        task_id: TaskId,
        /// Title shown in messages.
        title: String,
    },
    /// Reject a task in a background worker.
    Reject {
        /// Task that waits for approval.
        task_id: TaskId,
        /// Title shown in messages.
        title: String,
    },
}

/// Open confirmation dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Confirm {
    /// Task to reject.
    pub task_id: TaskId,
    /// Task title.
    pub title: String,
}

/// All dashboard state for one frame.
#[derive(Debug)]
pub struct App {
    /// Project name from config.
    pub project_name: String,
    /// Config path shown in the header.
    pub config_path: String,
    /// Database path shown in the header.
    pub db_path: String,
    /// Crate version.
    pub version: &'static str,
    /// Runs, newest first.
    pub runs: Vec<Run>,
    /// Index into `runs`.
    pub selected_run: usize,
    /// Tasks of the selected run, in stored order.
    pub tasks: Vec<Task>,
    /// Index into `tasks`.
    pub selected_task: usize,
    /// Events of the selected run, in insert order.
    pub events: Vec<Event>,
    /// Active content view.
    pub view: View,
    /// Focused pane.
    pub focus: Focus,
    /// Scroll offset for the content pane.
    pub scroll: usize,
    /// Maximum scroll offset for the current content and size.
    pub max_scroll: usize,
    /// Reject confirmation dialog, when open.
    pub confirm: Option<Confirm>,
    /// Last status message, shown in the header.
    pub status: Option<String>,
    /// Description of the running background action, when busy.
    pub busy: Option<String>,
    /// Set when the event loop must stop.
    pub should_quit: bool,
}

impl App {
    /// Create an empty dashboard for a project.
    pub fn new(
        project_name: impl Into<String>,
        config_path: impl Into<String>,
        db_path: impl Into<String>,
    ) -> Self {
        Self {
            project_name: project_name.into(),
            config_path: config_path.into(),
            db_path: db_path.into(),
            version: veyqo_core::VERSION,
            runs: Vec::new(),
            selected_run: 0,
            tasks: Vec::new(),
            selected_task: 0,
            events: Vec::new(),
            view: View::Overview,
            focus: Focus::Runs,
            scroll: 0,
            max_scroll: 0,
            confirm: None,
            status: None,
            busy: None,
            should_quit: false,
        }
    }

    /// Selected run, if any.
    pub fn selected_run(&self) -> Option<&Run> {
        self.runs.get(self.selected_run)
    }

    /// Selected task, if any.
    pub fn selected_task(&self) -> Option<&Task> {
        self.tasks.get(self.selected_task)
    }

    /// Replace the run list, keeping the selected run when it still exists.
    /// Returns true when the selected run changed.
    pub fn set_runs(&mut self, runs: Vec<Run>) -> bool {
        let previous = self.selected_run().map(|run| run.id);
        self.runs = runs;
        let next = previous
            .and_then(|id| self.runs.iter().position(|run| run.id == id))
            .unwrap_or(0);
        let changed = previous != self.runs.get(next).map(|run| run.id);
        self.selected_run = next;
        if changed {
            self.selected_task = 0;
            self.scroll = 0;
            self.confirm = None;
        }
        changed
    }

    /// Replace the selected run's tasks and events, keeping the selected task
    /// and the open dialog when they are still valid.
    pub fn set_details(&mut self, tasks: Vec<Task>, events: Vec<Event>) {
        let selected_id = self.selected_task().map(|task| task.id);
        self.tasks = tasks;
        self.events = events;
        self.selected_task = selected_id
            .and_then(|id| self.tasks.iter().position(|task| task.id == id))
            .unwrap_or_else(|| self.selected_task.min(self.tasks.len().saturating_sub(1)));
        if self.tasks.is_empty() {
            self.selected_task = 0;
        }
        if let Some(confirm) = &self.confirm {
            let still_waiting = self.tasks.iter().any(|task| {
                task.id == confirm.task_id && task.status == TaskStatus::WaitingForApproval
            });
            if !still_waiting {
                self.confirm = None;
            }
        }
    }

    /// Apply one action and return the side effect for the event loop.
    pub fn handle(&mut self, action: Action) -> Effect {
        if self.confirm.is_some() {
            return match action {
                Action::Quit => {
                    self.should_quit = true;
                    Effect::Quit
                }
                Action::Confirm => {
                    let Some(confirm) = self.confirm.take() else {
                        return Effect::None;
                    };
                    if self.busy.is_some() {
                        self.status = Some("An action is already running…".to_owned());
                        return Effect::None;
                    }
                    Effect::Reject {
                        task_id: confirm.task_id,
                        title: confirm.title,
                    }
                }
                Action::Cancel | Action::Back => {
                    self.confirm = None;
                    Effect::None
                }
                _ => Effect::None,
            };
        }

        match action {
            Action::Quit => {
                self.should_quit = true;
                Effect::Quit
            }
            Action::Refresh => {
                self.status = None;
                Effect::ReloadAll
            }
            Action::NextTab => self.switch_view(self.view.next()),
            Action::PrevTab => self.switch_view(self.view.prev()),
            Action::FocusView(view) => {
                self.switch_view(view);
                self.focus = Focus::Content;
                Effect::None
            }
            Action::ToggleFocus => {
                self.focus = match self.focus {
                    Focus::Runs => Focus::Content,
                    Focus::Content => Focus::Runs,
                };
                Effect::None
            }
            Action::Back => {
                self.focus = Focus::Runs;
                Effect::None
            }
            Action::NextItem => self.move_item(1),
            Action::PrevItem => self.move_item(-1),
            Action::PageDown => {
                self.scroll_by(10);
                Effect::None
            }
            Action::PageUp => {
                self.scroll_by(-10);
                Effect::None
            }
            Action::Approve => self.start_approval(),
            Action::Reject => self.start_reject(),
            Action::Confirm | Action::Cancel => Effect::None,
        }
    }

    fn switch_view(&mut self, view: View) -> Effect {
        self.view = view;
        self.scroll = 0;
        Effect::None
    }

    fn move_item(&mut self, delta: isize) -> Effect {
        match self.focus {
            Focus::Runs => {
                if self.runs.is_empty() {
                    return Effect::None;
                }
                let before = self.selected_run;
                let next =
                    (before as isize + delta).clamp(0, self.runs.len() as isize - 1) as usize;
                if next == before {
                    return Effect::None;
                }
                self.selected_run = next;
                self.selected_task = 0;
                self.scroll = 0;
                self.confirm = None;
                self.status = None;
                Effect::ReloadDetails
            }
            Focus::Content => match self.view {
                View::Tasks => {
                    if self.tasks.is_empty() {
                        return Effect::None;
                    }
                    self.selected_task = (self.selected_task as isize + delta)
                        .clamp(0, self.tasks.len() as isize - 1)
                        as usize;
                    Effect::None
                }
                View::Overview | View::Events => {
                    self.scroll_by(delta);
                    Effect::None
                }
            },
        }
    }

    fn scroll_by(&mut self, delta: isize) {
        self.scroll = (self.scroll as isize + delta).clamp(0, self.max_scroll as isize) as usize;
    }

    fn approval_target(&self) -> Result<(TaskId, String), &'static str> {
        if self.view == View::Tasks
            && let Some(task) = self.selected_task()
        {
            return if task.status == TaskStatus::WaitingForApproval {
                Ok((task.id, task.title.clone()))
            } else {
                Err("Selected task does not wait for approval")
            };
        }
        self.tasks
            .iter()
            .find(|task| task.status == TaskStatus::WaitingForApproval)
            .map(|task| (task.id, task.title.clone()))
            .ok_or("No task waits for approval in this run")
    }

    fn start_approval(&mut self) -> Effect {
        if let Some(busy) = &self.busy {
            self.status = Some(format!("Busy: {busy}"));
            return Effect::None;
        }
        match self.approval_target() {
            Ok((task_id, title)) => {
                self.status = Some(format!("Approving {title:?}…"));
                Effect::Approve { task_id, title }
            }
            Err(message) => {
                self.status = Some(message.to_owned());
                Effect::None
            }
        }
    }

    fn start_reject(&mut self) -> Effect {
        if let Some(busy) = &self.busy {
            self.status = Some(format!("Busy: {busy}"));
            return Effect::None;
        }
        match self.approval_target() {
            Ok((task_id, title)) => {
                self.confirm = Some(Confirm { task_id, title });
                Effect::None
            }
            Err(message) => {
                self.status = Some(message.to_owned());
                Effect::None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use veyqo_core::RunId;

    fn app_with_runs(count: usize) -> App {
        let mut app = App::new("project", "veyqo.toml", ".veyqo/veyqo.db");
        let runs: Vec<Run> = (0..count).map(|i| Run::new(format!("Run {i}"))).collect();
        app.set_runs(runs);
        app
    }

    fn waiting_task(run_id: RunId) -> Task {
        let mut task = Task::new(run_id, "Deploy", "Ship it");
        task.transition_to(TaskStatus::Queued).expect("queued");
        task.transition_to(TaskStatus::Running).expect("running");
        task.transition_to(TaskStatus::WaitingForApproval)
            .expect("waiting");
        task
    }

    #[test]
    fn views_cycle_with_wrap() {
        assert_eq!(View::Overview.next(), View::Tasks);
        assert_eq!(View::Events.next(), View::Overview);
        assert_eq!(View::Overview.prev(), View::Events);
        assert_eq!(View::ALL.len(), 3);
    }

    #[test]
    fn selection_is_bounded_and_requests_details() {
        let mut app = app_with_runs(3);
        assert_eq!(app.selected_run, 0);
        assert_eq!(app.handle(Action::PrevItem), Effect::None);
        assert_eq!(app.handle(Action::NextItem), Effect::ReloadDetails);
        assert_eq!(app.selected_run, 1);
        assert_eq!(app.handle(Action::NextItem), Effect::ReloadDetails);
        assert_eq!(app.handle(Action::NextItem), Effect::None);
        assert_eq!(app.selected_run, 2);
        assert_eq!(app.handle(Action::PrevItem), Effect::ReloadDetails);
        assert_eq!(app.selected_run, 1);
    }

    #[test]
    fn empty_run_list_has_no_movement() {
        let mut app = App::new("project", "veyqo.toml", ".veyqo/veyqo.db");
        assert_eq!(app.handle(Action::NextItem), Effect::None);
        assert!(app.selected_run().is_none());
        assert!(app.selected_task().is_none());
    }

    #[test]
    fn set_runs_keeps_selected_run_when_it_still_exists() {
        let mut app = app_with_runs(3);
        app.selected_run = 2;
        let selected_id = app.selected_run().expect("selected run").id;
        let mut runs = app.runs.clone();
        runs.insert(0, Run::new("New run"));
        let changed = app.set_runs(runs);
        assert!(!changed);
        assert_eq!(app.selected_run().map(|run| run.id), Some(selected_id));
    }

    #[test]
    fn tasks_view_moves_task_selection_only() {
        let mut app = app_with_runs(1);
        let run_id = app.selected_run().expect("run").id;
        let task = waiting_task(run_id);
        let other = Task::new(run_id, "Other", "");
        app.set_details(vec![task, other], Vec::new());
        app.handle(Action::FocusView(View::Tasks));
        assert_eq!(app.focus, Focus::Content);
        assert_eq!(app.selected_task, 0);
        assert_eq!(app.handle(Action::NextItem), Effect::None);
        assert_eq!(app.selected_task, 1);
        assert_eq!(app.handle(Action::NextItem), Effect::None);
        assert_eq!(app.selected_task, 1);
    }

    #[test]
    fn approve_and_reject_target_only_waiting_tasks() {
        let mut app = app_with_runs(1);
        let run_id = app.selected_run().expect("run").id;
        let waiting = waiting_task(run_id);
        let waiting_id = waiting.id;
        app.set_details(vec![waiting], Vec::new());

        assert_eq!(
            app.handle(Action::Approve),
            Effect::Approve {
                task_id: waiting_id,
                title: "Deploy".to_owned()
            }
        );

        app.handle(Action::Reject);
        assert!(app.confirm.is_some());
        // Navigation is ignored while the dialog is open.
        assert_eq!(app.handle(Action::NextTab), Effect::None);
        assert_eq!(app.view, View::Overview);
        assert_eq!(app.handle(Action::Cancel), Effect::None);
        assert!(app.confirm.is_none());

        app.handle(Action::Reject);
        assert_eq!(
            app.handle(Action::Confirm),
            Effect::Reject {
                task_id: waiting_id,
                title: "Deploy".to_owned()
            }
        );
        assert!(app.confirm.is_none());
    }

    #[test]
    fn non_waiting_selected_task_is_not_approvable() {
        let mut app = app_with_runs(1);
        let run_id = app.selected_run().expect("run").id;
        let task = Task::new(run_id, "Work", "");
        app.set_details(vec![task], Vec::new());
        app.handle(Action::FocusView(View::Tasks));
        assert_eq!(app.handle(Action::Approve), Effect::None);
        assert!(app.status.is_some());
    }

    #[test]
    fn set_details_clears_dialog_when_task_stops_waiting() {
        let mut app = app_with_runs(1);
        let run_id = app.selected_run().expect("run").id;
        let waiting = waiting_task(run_id);
        app.set_details(vec![waiting.clone()], Vec::new());
        app.handle(Action::Reject);
        assert!(app.confirm.is_some());

        let mut completed = waiting;
        completed.status = TaskStatus::Completed;
        app.set_details(vec![completed], Vec::new());
        assert!(app.confirm.is_none());
    }

    #[test]
    fn scroll_is_clamped_to_max() {
        let mut app = app_with_runs(1);
        app.handle(Action::FocusView(View::Events));
        app.max_scroll = 5;
        app.handle(Action::PageDown);
        assert_eq!(app.scroll, 5);
        app.handle(Action::NextItem);
        assert_eq!(app.scroll, 5);
        app.handle(Action::PageUp);
        assert_eq!(app.scroll, 0);
    }

    #[test]
    fn quit_sets_flag() {
        let mut app = app_with_runs(1);
        assert_eq!(app.handle(Action::Quit), Effect::Quit);
        assert!(app.should_quit);
    }
}
