//! Styled text output for the non-TUI CLI commands.
//!
//! Every renderer returns a plain string with ANSI codes only when the theme
//! allows it. Layout math uses display width so wide characters stay aligned.

use veyqo_core::{AgentSession, EmployeeConfig, Event, Run, RunStatus, Task, TaskStatus};

use crate::project::{Project, one_line};
use crate::theme::{Theme, Tone, badge, output_width, pad, text_width, truncate, wrap};

/// Symbol for a task status. ASCII fallback when Unicode is not available.
pub fn task_symbol(status: TaskStatus, unicode: bool) -> &'static str {
    match (status, unicode) {
        (TaskStatus::Completed, true) => "✓",
        (TaskStatus::Completed, false) => "+",
        (TaskStatus::Failed, true) => "✗",
        (TaskStatus::Failed, false) => "x",
        (TaskStatus::WaitingForApproval, true | false) => "!",
        (TaskStatus::Running, true) => "◐",
        (TaskStatus::Running, false) => ">",
        (TaskStatus::Retrying, true) => "↻",
        (TaskStatus::Retrying, false) => "~",
        (TaskStatus::Created | TaskStatus::Queued, true) => "○",
        (TaskStatus::Created | TaskStatus::Queued, false) => "o",
        (TaskStatus::Cancelled, true) => "■",
        (TaskStatus::Cancelled, false) => "-",
    }
}

/// Symbol for a run status.
pub fn run_symbol(status: RunStatus, unicode: bool) -> &'static str {
    match (status, unicode) {
        (RunStatus::Completed, true) => "✓",
        (RunStatus::Completed, false) => "+",
        (RunStatus::Failed, true) => "✗",
        (RunStatus::Failed, false) => "x",
        (RunStatus::WaitingForApproval, true | false) => "!",
        (RunStatus::Running, true) => "◐",
        (RunStatus::Running, false) => ">",
        (RunStatus::Paused, true) => "‖",
        (RunStatus::Paused, false) => "=",
        (RunStatus::Created, true) => "○",
        (RunStatus::Created, false) => "o",
        (RunStatus::Cancelled, true) => "■",
        (RunStatus::Cancelled, false) => "-",
    }
}

/// Tone for a task status.
pub fn task_tone(status: TaskStatus) -> Tone {
    match status {
        TaskStatus::Completed => Tone::Success,
        TaskStatus::Failed => Tone::Error,
        TaskStatus::WaitingForApproval | TaskStatus::Retrying => Tone::Warning,
        TaskStatus::Running => Tone::Accent,
        TaskStatus::Created | TaskStatus::Queued | TaskStatus::Cancelled => Tone::Muted,
    }
}

/// Tone for a run status.
pub fn run_tone(status: RunStatus) -> Tone {
    match status {
        RunStatus::Completed => Tone::Success,
        RunStatus::Failed => Tone::Error,
        RunStatus::WaitingForApproval | RunStatus::Paused => Tone::Warning,
        RunStatus::Running => Tone::Accent,
        RunStatus::Created | RunStatus::Cancelled => Tone::Muted,
    }
}

/// Status badge for a task: colored symbol plus the status word.
pub fn task_badge(theme: &Theme, status: TaskStatus) -> String {
    badge(
        theme,
        task_tone(status),
        task_symbol(status, theme.unicode_enabled()),
        status.as_str(),
    )
}

/// Status badge for a run.
pub fn run_badge(theme: &Theme, status: RunStatus) -> String {
    badge(
        theme,
        run_tone(status),
        run_symbol(status, theme.unicode_enabled()),
        status.as_str(),
    )
}

/// One cell in a text table.
#[derive(Debug, Clone)]
pub struct Cell {
    /// Plain text of the cell.
    pub text: String,
    /// Tone applied when the theme allows styles.
    pub tone: Tone,
}

impl Cell {
    /// Create a cell with a tone.
    pub fn new(text: impl Into<String>, tone: Tone) -> Self {
        Self {
            text: text.into(),
            tone,
        }
    }
}

/// Small text table with display-width alignment.
struct Table {
    headers: Vec<&'static str>,
    rows: Vec<Vec<Cell>>,
    max_width: usize,
}

impl Table {
    fn render(&self, theme: &Theme) -> String {
        let columns = self.headers.len();
        let mut widths: Vec<usize> = self
            .headers
            .iter()
            .map(|header| text_width(header))
            .collect();
        for row in &self.rows {
            for (index, cell) in row.iter().enumerate() {
                if index < columns {
                    widths[index] = widths[index].max(text_width(&cell.text));
                }
            }
        }
        let separators = 2 * columns.saturating_sub(1);
        let total: usize = widths.iter().sum::<usize>() + separators;
        if columns > 0 && total > self.max_width {
            let others: usize = widths[..columns - 1].iter().sum::<usize>() + separators;
            let available = self.max_width.saturating_sub(others).max(8);
            let last = widths.len() - 1;
            widths[last] = widths[last].min(available);
        }

        let mut out = String::new();
        let header: Vec<String> = self
            .headers
            .iter()
            .enumerate()
            .map(|(index, text)| {
                let padded = if index + 1 == columns {
                    truncate(text, widths[index])
                } else {
                    pad(text, widths[index])
                };
                theme.tone(Tone::Muted, &padded)
            })
            .collect();
        out.push_str(header.join("  ").trim_end());
        out.push('\n');

        for row in &self.rows {
            let mut cells = Vec::with_capacity(row.len());
            for index in 0..row.len() {
                let cell = &row[index];
                let plain = if index + 1 == columns {
                    truncate(&cell.text, widths[index])
                } else {
                    pad(&truncate(&cell.text, widths[index]), widths[index])
                };
                cells.push(theme.tone(cell.tone, &plain));
            }
            out.push_str(cells.join("  ").trim_end());
            out.push('\n');
        }
        out
    }
}

fn section(title: &str, meta: Option<&str>, theme: &Theme) -> String {
    match meta {
        Some(meta) => format!(
            "{} {}\n",
            theme.tone(Tone::Bold, title),
            theme.tone(Tone::Muted, &format!("· {meta}"))
        ),
        None => format!("{}\n", theme.tone(Tone::Bold, title)),
    }
}

fn kv(theme: &Theme, label: &str, value: &str) -> String {
    format!("{} {value}\n", theme.tone(Tone::Muted, label))
}

/// Label with a wrapped value. Continuation lines align under the value.
fn field(
    theme: &Theme,
    indent: &str,
    label: &str,
    value: &str,
    width: usize,
    value_tone: Tone,
) -> String {
    let prefix_width = text_width(indent) + text_width(label) + 1;
    let available = width.saturating_sub(prefix_width).max(20);
    let lines = wrap(value, available);
    let mut out = String::new();
    let continuation = format!("{indent}{} ", " ".repeat(text_width(label)));
    for (index, line) in lines.iter().enumerate() {
        if index == 0 {
            out.push_str(&format!(
                "{indent}{} {}\n",
                theme.tone(Tone::Muted, label),
                theme.tone(value_tone, line)
            ));
        } else {
            out.push_str(&format!("{continuation}{}\n", theme.tone(value_tone, line)));
        }
    }
    out
}

/// Welcome banner shown when `veyqo` runs with no subcommand.
pub fn render_banner(theme: &Theme) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "  {}\n",
        theme.tone(Tone::Bold, &theme.paint("1;36", "VEYQO"))
    ));
    out.push_str(&format!(
        "  {}\n\n",
        theme.tone(
            Tone::Muted,
            "One owner. One AI boss. An entire workforce of agents."
        )
    ));
    let commands = [
        (
            "veyqo run \"Build a checkout flow\"",
            "plan and run an objective",
        ),
        ("veyqo tui", "open the live dashboard"),
        ("veyqo doctor", "check config, database, and adapters"),
        ("veyqo report", "claims, evidence, and unresolved items"),
    ];
    for (command, description) in commands {
        out.push_str(&format!(
            "  {}  {}\n",
            theme.tone(Tone::Accent, &pad(command, 38)),
            theme.tone(Tone::Muted, description)
        ));
    }
    out.push_str(&format!(
        "\n  {}\n",
        theme.tone(Tone::Muted, "veyqo --help for all commands")
    ));
    out
}

/// Execution report for a run.
///
/// Keeps four things separate: what the agent claims, what the harness
/// observed, verification evidence, and unresolved items.
pub fn render_report(theme: &Theme, run: &Run, tasks: &[Task]) -> String {
    let width = output_width(theme);
    let unicode = theme.unicode_enabled();
    let indent = "  ";
    let mut out = String::new();

    out.push_str(&format!("{}\n\n", theme.tone(Tone::Bold, "VEYQO REPORT")));
    out.push_str(&kv(theme, "Run:", &run.id.to_string()));
    let objective_lines = wrap(&run.objective, width.saturating_sub(11).max(20));
    for (index, line) in objective_lines.iter().enumerate() {
        if index == 0 {
            out.push_str(&format!(
                "{} {}\n",
                theme.tone(Tone::Muted, "Objective:"),
                line
            ));
        } else {
            out.push_str(&format!("           {line}\n"));
        }
    }
    out.push_str(&kv(
        theme,
        "Status:",
        &theme.tone(run_tone(run.status), run.status.as_str()),
    ));
    out.push_str(&kv(
        theme,
        "Created:",
        &run.created_at.format("%Y-%m-%d %H:%M:%S UTC").to_string(),
    ));
    if let Some(started) = run.started_at {
        out.push_str(&kv(
            theme,
            "Started:",
            &started.format("%Y-%m-%d %H:%M:%S UTC").to_string(),
        ));
    }
    if let Some(finished) = run.finished_at {
        out.push_str(&kv(
            theme,
            "Finished:",
            &finished.format("%Y-%m-%d %H:%M:%S UTC").to_string(),
        ));
    }
    if let Some(error) = &run.error {
        out.push_str(&field(theme, "", "Error:", error, width, Tone::Error));
    }
    out.push('\n');

    out.push_str(&section(
        "TASKS",
        Some(&format!("{} total", tasks.len())),
        theme,
    ));
    if tasks.is_empty() {
        out.push_str(&format!(
            "{indent}{}\n",
            theme.tone(Tone::Muted, "(no tasks)")
        ));
    }
    for task in tasks {
        let tone = task_tone(task.status);
        out.push_str(&format!(
            "{indent}{} {}\n",
            theme.tone(tone, task_symbol(task.status, unicode)),
            theme.tone(Tone::Bold, &task.title),
        ));
        out.push_str(&format!(
            "{indent}  {} {} · priority {} · failed attempts {}\n",
            theme.tone(Tone::Muted, "Status:"),
            theme.tone(tone, task.status.as_str()),
            task.priority,
            task.retry_count,
        ));
        let claim = task.agent_reported_result.as_deref().unwrap_or("(none)");
        out.push_str(&field(
            theme,
            &format!("{indent}  "),
            "Agent claim:",
            claim,
            width,
            if task.agent_reported_result.is_some() {
                Tone::Base
            } else {
                Tone::Muted
            },
        ));
        let observed = task.harness_observed_result.as_deref().unwrap_or("(none)");
        out.push_str(&field(
            theme,
            &format!("{indent}  "),
            "Harness observed:",
            observed,
            width,
            if task.harness_observed_result.is_some() {
                Tone::Base
            } else {
                Tone::Muted
            },
        ));
        if task.verification_evidence.is_empty() {
            out.push_str(&format!(
                "{indent}  {} {}\n",
                theme.tone(Tone::Muted, "Verification:"),
                theme.tone(Tone::Muted, "(none recorded)")
            ));
        } else {
            out.push_str(&format!(
                "{indent}  {}\n",
                theme.tone(Tone::Muted, "Verification:")
            ));
            for line in &task.verification_evidence {
                let evidence_tone = if line.starts_with("$ ") && !line.contains("-> exit 0") {
                    Tone::Error
                } else if line.starts_with("$ ") {
                    Tone::Success
                } else {
                    Tone::Muted
                };
                let wrapped = wrap(line, width.saturating_sub(8).max(20));
                for (index, part) in wrapped.iter().enumerate() {
                    if index == 0 {
                        out.push_str(&format!(
                            "{indent}    {}\n",
                            theme.tone(evidence_tone, part)
                        ));
                    } else {
                        out.push_str(&format!(
                            "{indent}      {}\n",
                            theme.tone(evidence_tone, part)
                        ));
                    }
                }
            }
        }
        if let Some(error) = &task.error {
            out.push_str(&field(
                theme,
                &format!("{indent}  "),
                "Error:",
                error,
                width,
                Tone::Error,
            ));
        }
        out.push('\n');
    }

    out.push_str(&section("VERIFICATION", None, theme));
    let total_commands = tasks
        .iter()
        .flat_map(|task| task.verification_evidence.iter())
        .filter(|line| line.starts_with("$ "))
        .count();
    let checked_tasks = tasks
        .iter()
        .filter(|task| !task.verification_evidence.is_empty())
        .count();
    out.push_str(&format!(
        "{indent}Harness-ran verification commands recorded: {total_commands}\n"
    ));
    out.push_str(&format!(
        "{indent}Tasks with verification evidence: {checked_tasks} of {}\n\n",
        tasks.len()
    ));

    out.push_str(&section("UNRESOLVED", None, theme));
    let mut unresolved: Vec<(Tone, String)> = Vec::new();
    if let Some(error) = &run.error {
        unresolved.push((Tone::Error, format!("Run error: {error}")));
    }
    for task in tasks {
        match task.status {
            TaskStatus::Failed => unresolved.push((
                Tone::Error,
                format!(
                    "Task {:?} ({}) failed: {}",
                    task.title,
                    task.id,
                    task.error.as_deref().unwrap_or("no error recorded")
                ),
            )),
            TaskStatus::Cancelled => unresolved.push((
                Tone::Muted,
                format!(
                    "Task {:?} ({}) was cancelled: {}",
                    task.title,
                    task.id,
                    task.error.as_deref().unwrap_or("no reason recorded")
                ),
            )),
            TaskStatus::WaitingForApproval => unresolved.push((
                Tone::Warning,
                format!(
                    "Task {:?} ({}) waits for owner approval. Run: veyqo approve {}",
                    task.title, task.id, task.id
                ),
            )),
            TaskStatus::Created
            | TaskStatus::Queued
            | TaskStatus::Running
            | TaskStatus::Retrying => {
                if run.status.is_terminal() {
                    unresolved.push((
                        Tone::Warning,
                        format!(
                            "Task {:?} ({}) did not finish (status: {})",
                            task.title,
                            task.id,
                            task.status.as_str()
                        ),
                    ));
                }
            }
            TaskStatus::Completed => {}
        }
    }
    if unresolved.is_empty() {
        out.push_str(&format!("{indent}{}\n", theme.tone(Tone::Muted, "None.")));
    } else {
        for (tone, item) in unresolved {
            for (index, line) in wrap(&item, width.saturating_sub(4).max(20))
                .iter()
                .enumerate()
            {
                if index == 0 {
                    out.push_str(&format!("{indent}- {}\n", theme.tone(tone, line)));
                } else {
                    out.push_str(&format!("{indent}  {}\n", theme.tone(tone, line)));
                }
            }
        }
    }
    out.push('\n');

    out.push_str(&section("SUMMARY", None, theme));
    let count = |status: TaskStatus| tasks.iter().filter(|task| task.status == status).count();
    let other = tasks.len()
        - count(TaskStatus::Completed)
        - count(TaskStatus::Failed)
        - count(TaskStatus::Cancelled)
        - count(TaskStatus::WaitingForApproval);
    out.push_str(&format!(
        "{indent}Completed: {}, Failed: {}, Cancelled: {}, Waiting for approval: {}, Other: {other}\n",
        count(TaskStatus::Completed),
        count(TaskStatus::Failed),
        count(TaskStatus::Cancelled),
        count(TaskStatus::WaitingForApproval),
    ));
    let closing = match run.status {
        RunStatus::Completed => {
            "All planned tasks completed. Review the claims and evidence above."
        }
        RunStatus::Failed => "The run failed. Read the unresolved items before you retry.",
        RunStatus::Cancelled => "The run was cancelled.",
        RunStatus::WaitingForApproval => "The run waits for an owner approval decision.",
        RunStatus::Paused => "The run is paused.",
        RunStatus::Created | RunStatus::Running => "The run is not finished yet.",
    };
    out.push_str(&format!("{indent}{}\n", theme.tone(Tone::Muted, closing)));
    out
}

/// Table of stored runs, newest first.
pub fn render_runs_table(theme: &Theme, runs: &[Run]) -> String {
    let rows = runs
        .iter()
        .map(|run| {
            vec![
                Cell::new(run.id.to_string(), Tone::Base),
                Cell::new(run_badge(theme, run.status), Tone::Base),
                Cell::new(
                    run.created_at.format("%Y-%m-%d %H:%M").to_string(),
                    Tone::Muted,
                ),
                Cell::new(one_line(&run.objective, 80), Tone::Base),
            ]
        })
        .collect();
    Table {
        headers: vec!["RUN", "STATUS", "CREATED (UTC)", "OBJECTIVE"],
        rows,
        max_width: output_width(theme),
    }
    .render(theme)
}

/// Table of tasks for `task list`.
pub fn render_tasks_table(theme: &Theme, tasks: &[Task]) -> String {
    let rows = tasks
        .iter()
        .map(|task| {
            vec![
                Cell::new(task.id.to_string(), Tone::Muted),
                Cell::new(task.priority.to_string(), Tone::Muted),
                Cell::new(task_badge(theme, task.status), Tone::Base),
                Cell::new(task.title.clone(), Tone::Bold),
            ]
        })
        .collect();
    Table {
        headers: vec!["TASK", "PRIORITY", "STATUS", "TITLE"],
        rows,
        max_width: output_width(theme),
    }
    .render(theme)
}

/// Table of employees for `team list`.
pub fn render_team_table(theme: &Theme, employees: &[EmployeeConfig]) -> String {
    let unicode = theme.unicode_enabled();
    let rows = employees
        .iter()
        .map(|employee| {
            let mut capabilities = if employee.capabilities.is_empty() {
                vec![employee.role.clone()]
            } else {
                employee.capabilities.clone()
            };
            if !capabilities.contains(&employee.role) {
                capabilities.push(employee.role.clone());
            }
            let enabled = if employee.enabled {
                badge(theme, Tone::Success, if unicode { "✓" } else { "+" }, "yes")
            } else {
                badge(theme, Tone::Muted, if unicode { "○" } else { "o" }, "no")
            };
            vec![
                Cell::new(employee.id.clone(), Tone::Bold),
                Cell::new(employee.role.clone(), Tone::Base),
                Cell::new(employee.agent.clone(), Tone::Accent),
                Cell::new(enabled, Tone::Base),
                Cell::new(capabilities.join(", "), Tone::Muted),
            ]
        })
        .collect();
    Table {
        headers: vec!["ID", "ROLE", "AGENT", "ENABLED", "CAPABILITIES"],
        rows,
        max_width: output_width(theme),
    }
    .render(theme)
}

/// Event log for `logs`.
pub fn render_logs(theme: &Theme, events: &[Event]) -> String {
    let width = output_width(theme);
    let mut out = String::new();
    for event in events {
        let time = event.created_at.format("%H:%M:%S").to_string();
        let tone = event_tone(&event.kind);
        let task = event
            .task_id
            .map(|task_id| {
                format!(
                    " {}",
                    &task_id.to_string()[..8.min(task_id.to_string().len())]
                )
            })
            .unwrap_or_default();
        let prefix_plain = format!("{time} {:<22}{task} ", event.kind);
        let used = text_width(&prefix_plain);
        let data = event
            .data
            .as_deref()
            .map(|data| truncate(&one_line(data, 400), width.saturating_sub(used).max(10)))
            .unwrap_or_default();
        out.push_str(&format!(
            "{} {} {}{}",
            theme.tone(Tone::Muted, &time),
            theme.tone(tone, &pad(&event.kind, 22)),
            theme.tone(Tone::Muted, task.trim_start()),
            if data.is_empty() {
                String::new()
            } else {
                format!(" {}", theme.tone(Tone::Muted, &data))
            }
        ));
        out.push('\n');
    }
    out
}

/// Tone for an event kind, shared with the TUI log view.
pub(crate) fn event_tone(kind: &str) -> Tone {
    if kind.contains("failed") || kind.contains("rejected") {
        Tone::Error
    } else if kind.contains("completed") || kind.contains("approved") || kind == "run_completed" {
        Tone::Success
    } else if kind.contains("approval") || kind.contains("retried") || kind.contains("cancelled") {
        Tone::Warning
    } else if kind.contains("started")
        || kind.contains("created")
        || kind.contains("queued")
        || kind.contains("accepted")
    {
        Tone::Accent
    } else {
        Tone::Muted
    }
}

/// Full task detail for `task inspect`.
pub fn render_task_inspect(theme: &Theme, task: &Task, sessions: &[AgentSession]) -> String {
    let width = output_width(theme);
    let mut out = String::new();
    out.push_str(&format!("{}\n\n", theme.tone(Tone::Bold, "TASK")));
    out.push_str(&kv(theme, "Task:", &task.id.to_string()));
    out.push_str(&kv(theme, "Run:", &task.run_id.to_string()));
    out.push_str(&field(theme, "", "Title:", &task.title, width, Tone::Bold));
    if !task.description.is_empty() {
        out.push_str(&field(
            theme,
            "",
            "Description:",
            &task.description,
            width,
            Tone::Base,
        ));
    }
    out.push_str(&kv(
        theme,
        "Status:",
        &theme.tone(task_tone(task.status), task.status.as_str()),
    ));
    out.push_str(&kv(theme, "Priority:", &task.priority.to_string()));
    out.push_str(&kv(
        theme,
        "Requires approval:",
        &format!("{} (approved: {})", task.requires_approval, task.approved),
    ));
    out.push_str(&kv(
        theme,
        "Assigned employee:",
        &task
            .assigned_employee_id
            .map(|id| id.to_string())
            .unwrap_or_else(|| "(none)".to_owned()),
    ));
    if !task.required_capabilities.is_empty() {
        out.push_str(&kv(
            theme,
            "Required capabilities:",
            &task.required_capabilities.join(", "),
        ));
    }
    if !task.dependencies.is_empty() {
        let deps: Vec<String> = task
            .dependencies
            .iter()
            .map(|dependency| dependency.to_string())
            .collect();
        out.push_str(&kv(theme, "Depends on:", &deps.join(", ")));
    }
    if !task.acceptance_criteria.is_empty() {
        out.push_str(&format!(
            "{}\n",
            theme.tone(Tone::Muted, "Acceptance criteria:")
        ));
        for criterion in &task.acceptance_criteria {
            for (index, line) in wrap(criterion, width.saturating_sub(4).max(20))
                .iter()
                .enumerate()
            {
                if index == 0 {
                    out.push_str(&format!("  - {line}\n"));
                } else {
                    out.push_str(&format!("    {line}\n"));
                }
            }
        }
    }
    out.push_str(&kv(
        theme,
        "Failed attempts:",
        &format!("{} (max retries: {})", task.retry_count, task.max_retries),
    ));
    out.push_str(&field(
        theme,
        "",
        "Agent claim:",
        task.agent_reported_result.as_deref().unwrap_or("(none)"),
        width,
        if task.agent_reported_result.is_some() {
            Tone::Base
        } else {
            Tone::Muted
        },
    ));
    out.push_str(&field(
        theme,
        "",
        "Harness observed:",
        task.harness_observed_result.as_deref().unwrap_or("(none)"),
        width,
        if task.harness_observed_result.is_some() {
            Tone::Base
        } else {
            Tone::Muted
        },
    ));
    if task.verification_evidence.is_empty() {
        out.push_str(&kv(theme, "Verification:", "(none recorded)"));
    } else {
        out.push_str(&format!("{}\n", theme.tone(Tone::Muted, "Verification:")));
        for line in &task.verification_evidence {
            for (index, part) in wrap(line, width.saturating_sub(4).max(20))
                .iter()
                .enumerate()
            {
                if index == 0 {
                    out.push_str(&format!("  - {part}\n"));
                } else {
                    out.push_str(&format!("    {part}\n"));
                }
            }
        }
    }
    if let Some(error) = &task.error {
        out.push_str(&field(theme, "", "Error:", error, width, Tone::Error));
    }
    out.push_str(&kv(
        theme,
        "Created:",
        &task.created_at.format("%Y-%m-%d %H:%M:%S UTC").to_string(),
    ));
    if let Some(started) = task.started_at {
        out.push_str(&kv(
            theme,
            "Started:",
            &started.format("%Y-%m-%d %H:%M:%S UTC").to_string(),
        ));
    }
    if let Some(finished) = task.finished_at {
        out.push_str(&kv(
            theme,
            "Finished:",
            &finished.format("%Y-%m-%d %H:%M:%S UTC").to_string(),
        ));
    }
    out.push('\n');
    if sessions.is_empty() {
        out.push_str(&kv(theme, "Sessions:", "(none)"));
    } else {
        out.push_str(&format!("{}\n", theme.tone(Tone::Muted, "Sessions:")));
        for session in sessions {
            out.push_str(&format!(
                "  - {} adapter={} pid={} exit={} finished={}\n",
                session.id,
                theme.tone(Tone::Accent, &session.adapter),
                session
                    .process_id
                    .map(|pid| pid.to_string())
                    .unwrap_or_else(|| "-".to_owned()),
                session
                    .exit_code
                    .map(|code| code.to_string())
                    .unwrap_or_else(|| "-".to_owned()),
                session
                    .finished_at
                    .map(|time| time.format("%H:%M:%S UTC").to_string())
                    .unwrap_or_else(|| "-".to_owned()),
            ));
        }
    }
    out
}

/// One doctor check line.
#[derive(Debug, Clone)]
pub struct Check {
    /// Check level: ok, warn, or fail.
    pub level: CheckLevel,
    /// Short check name.
    pub label: String,
    /// Detail text.
    pub message: String,
}

/// Severity of a doctor check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckLevel {
    /// Passed.
    Ok,
    /// Passed with a warning.
    Warn,
    /// Failed.
    Fail,
}

/// Doctor report: grouped checks and the final result line.
pub fn render_doctor(theme: &Theme, checks: &[Check], failures: usize, warnings: usize) -> String {
    let unicode = theme.unicode_enabled();
    let label_width = checks
        .iter()
        .map(|check| text_width(&check.label))
        .max()
        .unwrap_or(0)
        .max(8);
    let mut out = String::new();
    out.push_str(&format!("{}\n\n", theme.tone(Tone::Bold, "VEYQO DOCTOR")));
    for check in checks {
        let (mark, tone) = match check.level {
            CheckLevel::Ok => (if unicode { "✓" } else { "+" }, Tone::Success),
            CheckLevel::Warn => ("!", Tone::Warning),
            CheckLevel::Fail => (if unicode { "✗" } else { "x" }, Tone::Error),
        };
        out.push_str(&format!(
            "  {} {}  {}\n",
            theme.tone(tone, mark),
            theme.tone(Tone::Bold, &pad(&check.label, label_width)),
            check.message,
        ));
    }
    out.push_str(&format!(
        "\nResult: {failures} failure(s), {warnings} warning(s)\n"
    ));
    out
}

/// Overview for `status`.
pub fn render_status(
    theme: &Theme,
    project: &Project,
    runs: &[Run],
    latest: Option<&Run>,
    latest_tasks: &[Task],
) -> String {
    let width = output_width(theme);
    let mut out = String::new();
    out.push_str(&format!("{}\n\n", theme.tone(Tone::Bold, "VEYQO STATUS")));
    out.push_str(&kv(
        theme,
        "Config:",
        &format!(
            "{} (project {:?})",
            project.config_path.display(),
            project.config.project.name
        ),
    ));
    out.push_str(&kv(
        theme,
        "Database:",
        &project.db_path.display().to_string(),
    ));
    let enabled = project
        .config
        .employees
        .iter()
        .filter(|employee| employee.enabled)
        .count();
    out.push_str(&kv(
        theme,
        "Employees:",
        &format!(
            "{} configured, {enabled} enabled",
            project.config.employees.len()
        ),
    ));
    out.push('\n');

    if runs.is_empty() {
        out.push_str(&kv(theme, "Runs:", "0"));
        out.push_str(&format!(
            "\n{}\n",
            theme.tone(
                Tone::Muted,
                "No runs yet. Start one with: veyqo run \"your objective\""
            )
        ));
        return out;
    }

    let mut counts: std::collections::BTreeMap<&'static str, usize> =
        std::collections::BTreeMap::new();
    for run in runs {
        *counts.entry(run.status.as_str()).or_insert(0) += 1;
    }
    let summary: Vec<String> = counts
        .iter()
        .map(|(status, count)| format!("{status}: {count}"))
        .collect();
    out.push_str(&kv(
        theme,
        "Runs:",
        &format!("{} ({})", runs.len(), summary.join(", ")),
    ));

    if let Some(latest) = latest {
        out.push_str(&format!(
            "Latest run: {} {}\n",
            theme.tone(Tone::Muted, &latest.id.to_string()),
            run_badge(theme, latest.status)
        ));
        for line in wrap(&latest.objective, width.saturating_sub(4).max(20)) {
            out.push_str(&format!("  {line}\n"));
        }
        if let Some(error) = &latest.error {
            out.push_str(&field(theme, "  ", "Error:", error, width, Tone::Error));
        }
        if latest_tasks.is_empty() {
            out.push_str(&kv(theme, "Tasks:", "0"));
        } else {
            let mut task_counts: std::collections::BTreeMap<&'static str, usize> =
                std::collections::BTreeMap::new();
            for task in latest_tasks {
                *task_counts.entry(task.status.as_str()).or_insert(0) += 1;
            }
            let task_summary: Vec<String> = task_counts
                .iter()
                .map(|(status, count)| format!("{status}: {count}"))
                .collect();
            out.push_str(&kv(
                theme,
                "Tasks:",
                &format!("{} ({})", latest_tasks.len(), task_summary.join(", ")),
            ));
        }
        for task in latest_tasks
            .iter()
            .filter(|task| task.status == TaskStatus::WaitingForApproval)
        {
            out.push_str(&format!(
                "\n{} {} waits for approval ({})\n",
                theme.tone(Tone::Warning, "!"),
                theme.tone(Tone::Bold, &task.title),
                task.id
            ));
            out.push_str(&format!(
                "  {} {}\n",
                theme.tone(Tone::Muted, "Next step:"),
                theme.tone(Tone::Accent, &format!("veyqo approve {}", task.id))
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use veyqo_core::{Config, RunId, Task};

    #[test]
    fn report_keeps_claims_evidence_and_unresolved_separate() {
        let theme = Theme::plain();
        let run = Run::new("Build an auth system");
        let mut task = Task::new(run.id, "Work: auth", "Do it");
        task.transition_to(TaskStatus::Queued).expect("queued");
        task.transition_to(TaskStatus::Running).expect("running");
        task.agent_reported_result = Some("All tests pass".to_owned());
        task.harness_observed_result = Some(
            "agent process exited with code 0; 2 output line(s); verification: 1/1 command(s) passed"
                .to_owned(),
        );
        task.verification_evidence
            .push("$ cargo test -> exit 0: ok".to_owned());
        task.transition_to(TaskStatus::Completed).expect("done");

        let rendered = render_report(&theme, &run, &[task]);
        assert!(rendered.contains("VEYQO REPORT"));
        assert!(rendered.contains("Agent claim: All tests pass"));
        assert!(rendered.contains("Harness observed:"));
        assert!(rendered.contains("verification: 1/1 command(s) passed"));
        assert!(rendered.contains("$ cargo test -> exit 0: ok"));
        assert!(rendered.contains("Unresolved:") || rendered.contains("UNRESOLVED"));
        assert!(rendered.contains("None."));

        let mut failed = Task::new(run.id, "Deploy", "Ship it");
        failed.status = TaskStatus::Failed;
        failed.error = Some("rejected by owner".to_owned());
        let rendered = render_report(&theme, &run, &[failed]);
        assert!(rendered.contains("Unresolved:") || rendered.contains("UNRESOLVED"));
        assert!(rendered.contains("rejected by owner"));
        assert!(!rendered.contains("None."));
    }

    #[test]
    fn tables_align_plain_cells() {
        let theme = Theme::plain();
        let mut run = Run::new("Short objective");
        run.status = RunStatus::Completed;
        let rendered = render_runs_table(&theme, &[run]);
        let lines: Vec<&str> = rendered.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].starts_with("RUN"));
        assert!(lines[1].contains("completed"));
        assert!(lines[1].contains("Short objective"));
        for line in lines {
            assert!(text_width(line) <= 120);
        }
    }

    #[test]
    fn doctor_report_marks_every_level() {
        let theme = Theme::plain();
        let checks = vec![
            Check {
                level: CheckLevel::Ok,
                label: "Config".to_owned(),
                message: "ok".to_owned(),
            },
            Check {
                level: CheckLevel::Warn,
                label: "Verification".to_owned(),
                message: "none".to_owned(),
            },
            Check {
                level: CheckLevel::Fail,
                label: "Adapter".to_owned(),
                message: "missing".to_owned(),
            },
        ];
        let rendered = render_doctor(&theme, &checks, 1, 1);
        assert!(rendered.contains("✓ Config"));
        assert!(rendered.contains("! Verification"));
        assert!(rendered.contains("✗ Adapter"));
        assert!(rendered.contains("Result: 1 failure(s), 1 warning(s)"));
    }

    #[test]
    fn banner_has_no_ansi_in_plain_theme() {
        let rendered = render_banner(&Theme::plain());
        assert!(!rendered.contains('\x1b'));
        assert!(rendered.contains("veyqo tui"));
        assert!(rendered.to_lowercase().contains("run"));
    }

    #[test]
    fn project_one_line_collapses_whitespace() {
        assert_eq!(one_line("  a\n  b\tc  ", 20), "a b c");
        let run = Run::new("x");
        assert_eq!(run.id, run.id);
        let _ = (Config::default(), RunId::new(), Utc::now());
    }
}
