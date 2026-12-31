//! Pure rendering for the dashboard. Rendering reads [`App`] and never
//! changes state or does I/O.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, BorderType, Clear, List, ListItem, ListState, Padding, Paragraph, Wrap,
};

use veyqo_core::{RunStatus, Task, TaskStatus};

use crate::output::{event_tone, run_symbol, run_tone, task_symbol, task_tone};
use crate::theme::{Theme, Tone, pad, text_width, truncate, wrap};

use super::app::{App, Confirm, Focus, MIN_HEIGHT, MIN_WIDTH, View};

fn style(tone: Tone, theme: &Theme) -> Style {
    let color = theme.color_enabled();
    match tone {
        Tone::Base => Style::default(),
        Tone::Muted => Style::default().add_modifier(Modifier::DIM),
        Tone::Bold => Style::default().add_modifier(Modifier::BOLD),
        Tone::Accent => {
            let base = Style::default().add_modifier(Modifier::BOLD);
            if color { base.fg(Color::Cyan) } else { base }
        }
        Tone::Success => {
            if color {
                Style::default().fg(Color::Green)
            } else {
                Style::default().add_modifier(Modifier::BOLD)
            }
        }
        Tone::Warning => {
            if color {
                Style::default().fg(Color::Yellow)
            } else {
                Style::default().add_modifier(Modifier::BOLD)
            }
        }
        Tone::Error => {
            if color {
                Style::default().fg(Color::Red)
            } else {
                Style::default().add_modifier(Modifier::BOLD)
            }
        }
    }
}

fn span(text: impl Into<String>, tone: Tone, theme: &Theme) -> Span<'static> {
    Span::styled(text.into(), style(tone, theme))
}

fn tone_color(tone: Tone) -> Color {
    match tone {
        Tone::Accent => Color::Cyan,
        Tone::Success => Color::Green,
        Tone::Warning => Color::Yellow,
        Tone::Error => Color::Red,
        Tone::Base | Tone::Bold | Tone::Muted => Color::Reset,
    }
}

/// Style for a highlighted badge: reversed video so it works on dark and
/// light terminals, with the tone color as the badge background.
fn badge_style(tone: Tone, theme: &Theme) -> Style {
    let mut style = Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD);
    if theme.color_enabled() {
        style = style.fg(tone_color(tone));
    }
    style
}

/// A filled badge with one space of padding on each side.
fn pill(text: impl Into<String>, tone: Tone, theme: &Theme) -> Span<'static> {
    Span::styled(format!(" {} ", text.into()), badge_style(tone, theme))
}

fn border_type(theme: &Theme) -> BorderType {
    if theme.unicode_enabled() {
        BorderType::Rounded
    } else {
        BorderType::Plain
    }
}

fn rule<'a>(width: usize, theme: &Theme) -> Line<'a> {
    let ch = if theme.unicode_enabled() { "─" } else { "-" };
    Line::from(span(ch.repeat(width.max(1)), Tone::Muted, theme))
}

fn body_areas(body: Rect) -> (Rect, Rect) {
    let sidebar_width = (body.width / 3).clamp(24, 34);
    let [sidebar, content] =
        Layout::horizontal([Constraint::Length(sidebar_width), Constraint::Min(0)]).areas(body);
    (sidebar, content)
}

fn content_block<'a>(app: &App, theme: &Theme) -> Block<'a> {
    let border_tone = if app.focus == Focus::Content {
        Tone::Accent
    } else {
        Tone::Muted
    };
    let mut spans = Vec::new();
    for (index, view) in View::ALL.iter().enumerate() {
        if index > 0 {
            spans.push(span(" ", Tone::Base, theme));
        }
        let label = format!(" {} {} ", index + 1, view.title());
        if *view == app.view {
            spans.push(Span::styled(label, badge_style(Tone::Accent, theme)));
        } else {
            spans.push(span(label, Tone::Muted, theme));
        }
    }
    Block::bordered()
        .border_type(border_type(theme))
        .border_style(style(border_tone, theme))
        .title(Line::from(spans))
        .padding(Padding::horizontal(1))
}

fn content_inner(area: Rect, app: &App, theme: &Theme) -> Option<Rect> {
    if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
        return None;
    }
    let body = Rect {
        x: area.x,
        y: area.y + 1,
        width: area.width,
        height: area.height.saturating_sub(2),
    };
    let (_, content) = body_areas(body);
    Some(content_block(app, theme).inner(content))
}

/// Maximum scroll offset for the active view at this terminal size.
pub fn max_scroll(area: Rect, app: &App, theme: &Theme) -> usize {
    let Some(inner) = content_inner(area, app, theme) else {
        return 0;
    };
    let width = inner.width as usize;
    let height = inner.height as usize;
    match app.view {
        View::Overview => overview_lines(app, width, theme)
            .len()
            .saturating_sub(height),
        View::Events => events_lines(app, width, theme).len().saturating_sub(height),
        View::Tasks => 0,
    }
}

/// Draw the whole dashboard into the frame.
pub fn draw(frame: &mut Frame, app: &App, theme: &Theme) {
    let area = frame.area();
    if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
        draw_too_small(frame, area, theme);
        return;
    }

    let [header, body, footer] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(0),
        Constraint::Length(1),
    ])
    .areas(area);

    draw_header(frame, header, app, theme);
    let (sidebar, content) = body_areas(body);
    draw_sidebar(frame, sidebar, app, theme);
    draw_content(frame, content, app, theme);
    draw_footer(frame, footer, app, theme);

    if let Some(confirm) = &app.confirm {
        draw_confirm(frame, area, confirm, theme);
    }
}

fn draw_too_small(frame: &mut Frame, area: Rect, theme: &Theme) {
    let border = if area.width >= 2 && area.height >= 3 {
        let width = 40u16.min(area.width.saturating_sub(0)).max(1);
        let height = 7u16.min(area.height);
        let x = area.x + area.width.saturating_sub(width) / 2;
        let y = area.y + area.height.saturating_sub(height) / 2;
        Some(Rect::new(x, y, width, height))
    } else {
        None
    };
    let Some(modal) = border else {
        frame.render_widget(
            Paragraph::new(span("Terminal too small", Tone::Bold, theme))
                .alignment(ratatui::layout::Alignment::Center),
            area,
        );
        return;
    };
    let lines = vec![
        Line::from(span("Terminal too small", Tone::Bold, theme)),
        Line::default(),
        Line::from(span(
            format!("Minimum size: {MIN_WIDTH} × {MIN_HEIGHT}"),
            Tone::Muted,
            theme,
        )),
        Line::from(span(
            format!("Current size: {} × {}", area.width, area.height),
            Tone::Muted,
            theme,
        )),
    ];
    let block = Block::bordered()
        .border_type(border_type(theme))
        .border_style(style(Tone::Muted, theme))
        .padding(Padding::horizontal(1));
    let paragraph = Paragraph::new(lines)
        .alignment(ratatui::layout::Alignment::Center)
        .wrap(Wrap { trim: true })
        .block(block);
    frame.render_widget(paragraph, modal);
}

fn draw_header(frame: &mut Frame, area: Rect, app: &App, theme: &Theme) {
    let width = area.width as usize;
    let brand = " VEYQO ";
    let brand_width = text_width(brand);

    let (right_text, right_tone) = if let Some(busy) = &app.busy {
        let symbol = if theme.unicode_enabled() { "◐" } else { ">" };
        (format!("{symbol} {busy}"), Tone::Warning)
    } else if let Some(status) = &app.status {
        (status.clone(), Tone::Base)
    } else {
        (format!("v{}", app.version), Tone::Muted)
    };
    let right_plain = truncate(
        &format!(" {right_text} "),
        width.saturating_sub(brand_width + 3).max(1),
    );
    let right_width = text_width(&right_plain);

    let available = width.saturating_sub(brand_width + 3 + right_width);
    let project = truncate(&app.project_name, available);
    let project_width = text_width(&project);
    let gap = width
        .saturating_sub(brand_width + 2 + project_width + right_width)
        .max(1);

    let mut spans = vec![Span::styled(brand, badge_style(Tone::Accent, theme))];
    spans.push(span(format!("  {project}"), Tone::Bold, theme));
    spans.push(span(" ".repeat(gap), Tone::Base, theme));
    spans.push(span(right_plain, right_tone, theme));
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

fn draw_sidebar(frame: &mut Frame, area: Rect, app: &App, theme: &Theme) {
    let border_tone = if app.focus == Focus::Runs {
        Tone::Accent
    } else {
        Tone::Muted
    };
    let title = if app.runs.is_empty() {
        " Runs ".to_owned()
    } else {
        format!(" Runs · {} ", app.runs.len())
    };
    let block = Block::bordered()
        .border_type(border_type(theme))
        .border_style(style(border_tone, theme))
        .title(span(title, Tone::Bold, theme))
        .padding(Padding::horizontal(1));

    if app.runs.is_empty() {
        let inner = block.inner(area);
        frame.render_widget(block, area);
        let lines = vec![
            Line::default(),
            Line::from(vec![
                span(
                    if theme.unicode_enabled() {
                        "○ "
                    } else {
                        "o "
                    },
                    Tone::Muted,
                    theme,
                ),
                span("No runs yet", Tone::Bold, theme),
            ]),
            Line::default(),
            Line::from(span("Start one with:", Tone::Muted, theme)),
            Line::from(span("veyqo run \"…\"", Tone::Accent, theme)),
        ];
        frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), inner);
        return;
    }

    let width = area.width.saturating_sub(4) as usize;
    let unicode = theme.unicode_enabled();
    let selected_style = if app.focus == Focus::Runs && theme.color_enabled() {
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::REVERSED | Modifier::BOLD)
    } else {
        Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD)
    };

    let items: Vec<ListItem> = app
        .runs
        .iter()
        .enumerate()
        .map(|(index, run)| {
            let selected = index == app.selected_run;
            let clean_objective = run
                .objective
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            let short_id: String = run.id.to_string().chars().take(8).collect();
            let mut lines = Vec::new();

            if selected {
                let marker = if unicode { "▸ " } else { "> " };
                let symbol = run_symbol(run.status, unicode);
                let prefix_plain = format!("{marker}{symbol} ");
                let objective_width = width.saturating_sub(text_width(&prefix_plain));
                let line1 = format!(
                    "{prefix_plain}{}",
                    pad(
                        &truncate(&clean_objective, objective_width),
                        objective_width
                    )
                );
                let line2 = pad(
                    &truncate(&format!("  {} · {short_id}", run.status.as_str()), width),
                    width,
                );
                lines.push(Line::from(vec![Span::styled(line1, selected_style)]));
                lines.push(Line::from(vec![Span::styled(line2, selected_style)]));
            } else {
                let prefix_plain = format!("  {} ", run_symbol(run.status, unicode));
                let objective_width = width.saturating_sub(text_width(&prefix_plain));
                lines.push(Line::from(vec![
                    span("  ", Tone::Base, theme),
                    span(
                        format!("{} ", run_symbol(run.status, unicode)),
                        run_tone(run.status),
                        theme,
                    ),
                    span(
                        truncate(&clean_objective, objective_width),
                        Tone::Base,
                        theme,
                    ),
                ]));
                lines.push(Line::from(vec![
                    span("  ", Tone::Base, theme),
                    span(run.status.as_str(), run_tone(run.status), theme),
                    span(
                        format!(
                            " · {}",
                            truncate(
                                &short_id,
                                width.saturating_sub(5 + run.status.as_str().len())
                            )
                        ),
                        Tone::Muted,
                        theme,
                    ),
                ]));
            }
            if index + 1 < app.runs.len() {
                lines.push(Line::default());
            }
            ListItem::new(lines)
        })
        .collect();

    let mut state = ListState::default().with_selected(Some(app.selected_run));
    let list = List::new(items).block(block);
    frame.render_stateful_widget(list, area, &mut state);
}

fn draw_content(frame: &mut Frame, area: Rect, app: &App, theme: &Theme) {
    let block = content_block(app, theme);
    let width = area.width.saturating_sub(4) as usize;
    let unicode = theme.unicode_enabled();

    match app.view {
        View::Overview => {
            let lines = if app.selected_run().is_some() {
                overview_lines(app, width, theme)
            } else {
                vec![
                    Line::default(),
                    Line::from(span("No runs yet", Tone::Bold, theme)),
                    Line::default(),
                    Line::from(span("Start a run from a terminal:", Tone::Muted, theme)),
                    Line::from(span("  veyqo run \"your objective\"", Tone::Accent, theme)),
                    Line::default(),
                    Line::from(span("Then press r to refresh.", Tone::Muted, theme)),
                ]
            };
            let paragraph = Paragraph::new(lines)
                .block(block)
                .scroll((app.scroll as u16, 0));
            frame.render_widget(paragraph, area);
        }
        View::Events => {
            let lines = events_lines(app, width, theme);
            let paragraph = if lines.is_empty() {
                Paragraph::new(vec![
                    Line::default(),
                    Line::from(span(
                        "No events recorded for this run yet.",
                        Tone::Muted,
                        theme,
                    )),
                ])
            } else {
                Paragraph::new(lines).scroll((app.scroll as u16, 0))
            };
            frame.render_widget(paragraph.block(block), area);
        }
        View::Tasks => {
            if app.tasks.is_empty() {
                let lines = vec![
                    Line::default(),
                    Line::from(vec![
                        span(if unicode { "○ " } else { "o " }, Tone::Muted, theme),
                        span("No tasks in this run yet.", Tone::Muted, theme),
                    ]),
                ];
                frame.render_widget(Paragraph::new(lines).block(block), area);
                return;
            }
            let items = task_items(app, width, theme, unicode);
            let mut state = ListState::default().with_selected(Some(app.selected_task));
            let list = List::new(items).block(block);
            frame.render_stateful_widget(list, area, &mut state);
        }
    }
}

/// Segmented progress bar: completed, failed, waiting, running, and rest.
fn progress_spans(app: &App, width: usize, theme: &Theme) -> Vec<Span<'static>> {
    let total = app.tasks.len();
    let count = |status: TaskStatus| {
        app.tasks
            .iter()
            .filter(|task| task.status == status)
            .count()
    };
    let done = count(TaskStatus::Completed);
    let pct = if total == 0 { 0 } else { done * 100 / total };
    let (fill, empty) = if theme.unicode_enabled() {
        ("█", "░")
    } else {
        ("#", "-")
    };

    let label = pad("Progress", 10);
    let suffix_plain = format!(" {done}/{total} done · {pct}%");
    let bar_width = width
        .saturating_sub(text_width(&label) + text_width(&suffix_plain))
        .max(4);

    let mut spans = vec![span(label, Tone::Muted, theme)];
    let segments = [
        (count(TaskStatus::Completed), Tone::Success),
        (count(TaskStatus::Failed), Tone::Error),
        (count(TaskStatus::WaitingForApproval), Tone::Warning),
        (count(TaskStatus::Running), Tone::Accent),
        (count(TaskStatus::Retrying), Tone::Warning),
        (
            count(TaskStatus::Created) + count(TaskStatus::Queued) + count(TaskStatus::Cancelled),
            Tone::Base,
        ),
    ];
    let mut used = 0usize;
    let mut filled = 0usize;
    for (n, tone) in segments {
        used += n;
        let end = if total == 0 {
            0
        } else {
            used * bar_width / total
        };
        let cells = end.saturating_sub(filled);
        if cells > 0 {
            spans.push(span(fill.repeat(cells), tone, theme));
            filled = end;
        }
    }
    if filled < bar_width {
        spans.push(span(empty.repeat(bar_width - filled), Tone::Muted, theme));
    }
    spans.push(span(format!(" {done}/{total} done "), Tone::Base, theme));
    spans.push(span("· ", Tone::Muted, theme));
    spans.push(span(format!("{pct}%"), Tone::Bold, theme));
    spans
}

/// Task status counts as colored chips, wrapped to fit the width.
fn chip_lines<'a>(app: &App, width: usize, theme: &Theme) -> Vec<Line<'a>> {
    let unicode = theme.unicode_enabled();
    let mut chips: Vec<(String, Tone)> = Vec::new();
    for status in [
        TaskStatus::Completed,
        TaskStatus::Failed,
        TaskStatus::WaitingForApproval,
        TaskStatus::Running,
        TaskStatus::Retrying,
        TaskStatus::Queued,
        TaskStatus::Created,
        TaskStatus::Cancelled,
    ] {
        let count = app
            .tasks
            .iter()
            .filter(|task| task.status == status)
            .count();
        if count > 0 {
            chips.push((
                format!(
                    "{} {} {}",
                    task_symbol(status, unicode),
                    count,
                    status.as_str()
                ),
                task_tone(status),
            ));
        }
    }

    let mut lines = Vec::new();
    let mut spans: Vec<Span<'a>> = Vec::new();
    let mut used = 0usize;
    for (text, tone) in chips {
        let chip_width = text_width(&text);
        if !spans.is_empty() && used + 2 + chip_width > width {
            lines.push(Line::from(std::mem::take(&mut spans)));
            used = 0;
        }
        if !spans.is_empty() {
            spans.push(span("  ", Tone::Base, theme));
            used += 2;
        }
        spans.push(span(text, tone, theme));
        used += chip_width;
    }
    if !spans.is_empty() {
        lines.push(Line::from(spans));
    }
    lines
}

fn overview_lines<'a>(app: &App, width: usize, theme: &Theme) -> Vec<Line<'a>> {
    let Some(run) = app.selected_run() else {
        return Vec::new();
    };
    let unicode = theme.unicode_enabled();
    let label_width = 10usize;
    let value_width = width.saturating_sub(label_width).max(8);
    let mut lines: Vec<Line<'a>> = Vec::new();

    let kv = |label: &str, value: Vec<Span<'a>>| -> Line<'a> {
        let mut spans = vec![span(pad(label, label_width), Tone::Muted, theme)];
        spans.extend(value);
        Line::from(spans)
    };

    lines.push(Line::default());

    // Status badge and short run ID.
    let status_text = format!(
        "{} {}",
        run_symbol(run.status, unicode),
        run.status.as_str()
    );
    let short_id: String = run.id.to_string().chars().take(8).collect();
    lines.push(Line::from(vec![
        pill(status_text, run_tone(run.status), theme),
        span("  ", Tone::Base, theme),
        span("Run ", Tone::Muted, theme),
        span(short_id, Tone::Bold, theme),
    ]));

    lines.push(Line::default());
    for part in wrap(&run.objective, width.max(8)) {
        lines.push(Line::from(span(part, Tone::Bold, theme)));
    }
    lines.push(Line::default());

    if app.tasks.is_empty() {
        lines.push(Line::from(vec![
            span(if unicode { "○ " } else { "o " }, Tone::Muted, theme),
            span("No tasks in this run yet.", Tone::Muted, theme),
        ]));
    } else {
        lines.push(Line::from(progress_spans(app, width, theme)));
        lines.extend(chip_lines(app, width, theme));
    }

    lines.push(Line::default());
    lines.push(rule(width, theme));
    lines.push(Line::default());
    lines.push(kv(
        "Config",
        vec![span(
            truncate(&app.config_path, value_width),
            Tone::Muted,
            theme,
        )],
    ));
    lines.push(kv(
        "Database",
        vec![span(
            truncate(&app.db_path, value_width),
            Tone::Muted,
            theme,
        )],
    ));
    lines.push(kv(
        "Created",
        vec![span(
            run.created_at.format("%Y-%m-%d %H:%M:%S UTC").to_string(),
            Tone::Base,
            theme,
        )],
    ));
    if let Some(started) = run.started_at {
        lines.push(kv(
            "Started",
            vec![span(
                started.format("%Y-%m-%d %H:%M:%S UTC").to_string(),
                Tone::Base,
                theme,
            )],
        ));
    }
    if let Some(finished) = run.finished_at {
        lines.push(kv(
            "Finished",
            vec![span(
                finished.format("%Y-%m-%d %H:%M:%S UTC").to_string(),
                Tone::Base,
                theme,
            )],
        ));
    }
    if let Some(error) = &run.error {
        for (index, part) in wrap(error, value_width).iter().enumerate() {
            if index == 0 {
                lines.push(kv("Error", vec![span(part.clone(), Tone::Error, theme)]));
            } else {
                lines.push(Line::from(vec![
                    span(" ".repeat(label_width), Tone::Base, theme),
                    span(part.clone(), Tone::Error, theme),
                ]));
            }
        }
    }

    let waiting: Vec<&Task> = app
        .tasks
        .iter()
        .filter(|task| task.status == TaskStatus::WaitingForApproval)
        .collect();
    if !waiting.is_empty() {
        lines.push(Line::default());
        lines.push(Line::from(vec![
            span("! ", Tone::Warning, theme),
            span("WAITING FOR APPROVAL", Tone::Bold, theme),
        ]));
        for task in waiting {
            for part in wrap(&task.title, width.saturating_sub(2).max(8)) {
                lines.push(Line::from(vec![
                    span("  ", Tone::Base, theme),
                    span(part, Tone::Bold, theme),
                ]));
            }
            lines.push(Line::from(vec![
                span("  Press ", Tone::Muted, theme),
                span("a", Tone::Accent, theme),
                span(" to approve, ", Tone::Muted, theme),
                span("x", Tone::Accent, theme),
                span(" to reject.", Tone::Muted, theme),
            ]));
        }
    }

    let unresolved: Vec<&Task> = app
        .tasks
        .iter()
        .filter(|task| task.status == TaskStatus::Failed || task.status == TaskStatus::Cancelled)
        .collect();
    if !unresolved.is_empty() {
        lines.push(Line::default());
        lines.push(Line::from(vec![
            span(if unicode { "✗ " } else { "x " }, Tone::Error, theme),
            span("UNRESOLVED", Tone::Bold, theme),
        ]));
        for task in unresolved {
            let detail = task.error.as_deref().unwrap_or("no error recorded");
            let tone = if task.status == TaskStatus::Failed {
                Tone::Error
            } else {
                Tone::Muted
            };
            let symbol = task_symbol(task.status, unicode);
            let text = format!("{symbol} {}: {detail}", task.title);
            for (index, part) in wrap(&text, width.saturating_sub(2).max(8))
                .iter()
                .enumerate()
            {
                let indent = if index == 0 { "  " } else { "    " };
                lines.push(Line::from(vec![
                    span(indent, Tone::Base, theme),
                    span(part.clone(), tone, theme),
                ]));
            }
        }
    }

    if run.status == RunStatus::Running {
        lines.push(Line::default());
        lines.push(Line::from(span(
            "Run is running. Press r to refresh, or check Events.",
            Tone::Muted,
            theme,
        )));
    }
    lines
}

fn events_lines<'a>(app: &App, width: usize, theme: &Theme) -> Vec<Line<'a>> {
    if app.selected_run().is_none() || app.events.is_empty() {
        return Vec::new();
    }
    let unicode = theme.unicode_enabled();
    let bullet = if unicode { "●" } else { "*" };
    let mut lines = Vec::with_capacity(app.events.len() + 2);
    lines.push(Line::from(span(
        format!(
            "{} {}",
            app.events.len(),
            if app.events.len() == 1 {
                "event"
            } else {
                "events"
            }
        ),
        Tone::Muted,
        theme,
    )));
    lines.push(Line::default());
    let kind_width = if width >= 60 { 24 } else { 18 };
    for event in &app.events {
        let time = event.created_at.format("%H:%M:%S").to_string();
        let kind = pad(&truncate(&event.kind, kind_width), kind_width);
        let task = event
            .task_id
            .map(|id| id.to_string().chars().take(8).collect::<String>())
            .unwrap_or_default();
        let prefix_plain = if event.task_id.is_some() {
            format!("{time} {bullet} {kind} {task} ")
        } else {
            format!("{time} {bullet} {kind} ")
        };
        let used = text_width(&prefix_plain);
        let data = event
            .data
            .as_deref()
            .map(|data| {
                let cleaned = data.split_whitespace().collect::<Vec<_>>().join(" ");
                truncate(&cleaned, width.saturating_sub(used).max(4))
            })
            .unwrap_or_default();

        let mut spans = vec![
            span(time, Tone::Muted, theme),
            span(" ", Tone::Base, theme),
            span(bullet, event_tone(&event.kind), theme),
            span(" ", Tone::Base, theme),
            span(kind, event_tone(&event.kind), theme),
            span(" ", Tone::Base, theme),
        ];
        if event.task_id.is_some() {
            spans.push(span(task, Tone::Muted, theme));
            spans.push(span(" ", Tone::Base, theme));
        }
        if !data.is_empty() {
            spans.push(span(data, Tone::Base, theme));
        }
        lines.push(Line::from(spans));
    }
    lines
}

fn clean(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn task_items<'a>(app: &App, width: usize, theme: &Theme, unicode: bool) -> Vec<ListItem<'a>> {
    let spine = if unicode { "│" } else { "|" };
    let indent = format!("{spine}   ");
    let detail_width = width.saturating_sub(4).max(8);
    app.tasks
        .iter()
        .enumerate()
        .map(|(index, task)| {
            let selected = index == app.selected_task;
            let marker = if selected {
                if unicode { "▸ " } else { "> " }
            } else {
                "  "
            };
            let marker_tone = if selected && app.focus == Focus::Content {
                Tone::Accent
            } else if selected {
                Tone::Bold
            } else {
                Tone::Base
            };
            let title_tone = if selected { Tone::Bold } else { Tone::Base };
            let tone = task_tone(task.status);

            let mut lines = vec![
                Line::from(vec![
                    span(marker, marker_tone, theme),
                    span(
                        format!("{} ", task_symbol(task.status, unicode)),
                        tone,
                        theme,
                    ),
                    span(
                        truncate(&clean(&task.title), width.saturating_sub(4).max(4)),
                        title_tone,
                        theme,
                    ),
                ]),
                Line::from(vec![
                    span(indent.clone(), Tone::Muted, theme),
                    span(task.status.as_str(), tone, theme),
                    span(
                        truncate(
                            &format!(
                                " · priority {} · failed attempts {}",
                                task.priority, task.retry_count
                            ),
                            detail_width.saturating_sub(task.status.as_str().len()),
                        ),
                        Tone::Muted,
                        theme,
                    ),
                ]),
            ];

            let mut detail = |label: &str, value: &str, value_tone: Tone| {
                let label_width = text_width(label);
                let value_width = detail_width.saturating_sub(label_width).max(4);
                lines.push(Line::from(vec![
                    span(indent.clone(), Tone::Muted, theme),
                    span(label, Tone::Muted, theme),
                    span(truncate(&clean(value), value_width), value_tone, theme),
                ]));
            };

            if let Some(claim) = &task.agent_reported_result {
                detail("Agent claim: ", claim, Tone::Base);
            }
            if let Some(observed) = &task.harness_observed_result {
                detail("Observed: ", observed, Tone::Base);
            }
            if !task.verification_evidence.is_empty() {
                let evidence = task.verification_evidence.join(" ; ");
                detail("Evidence: ", &evidence, Tone::Muted);
            }
            if let Some(error) = &task.error {
                detail("Error: ", error, Tone::Error);
            }
            if task.status == TaskStatus::WaitingForApproval {
                lines.push(Line::from(vec![
                    span(indent.clone(), Tone::Muted, theme),
                    span("Press ", Tone::Muted, theme),
                    span("a", Tone::Accent, theme),
                    span(" to approve or ", Tone::Muted, theme),
                    span("x", Tone::Accent, theme),
                    span(" to reject.", Tone::Muted, theme),
                ]));
            }
            if index + 1 < app.tasks.len() {
                lines.push(Line::default());
                lines.push(rule(width, theme));
                lines.push(Line::default());
            }
            ListItem::new(lines)
        })
        .collect()
}

fn draw_footer(frame: &mut Frame, area: Rect, app: &App, theme: &Theme) {
    let mut hints: Vec<(&str, &str)> = if app.confirm.is_some() {
        vec![("y", "reject"), ("n", "cancel"), ("q", "quit")]
    } else {
        match app.focus {
            Focus::Runs => vec![
                ("↑↓", "select run"),
                ("Tab", "content"),
                ("1-3", "view"),
                ("a", "approve"),
                ("x", "reject"),
                ("r", "refresh"),
                ("q", "quit"),
            ],
            Focus::Content => match app.view {
                View::Tasks => vec![
                    ("↑↓", "select task"),
                    ("Tab", "runs"),
                    ("1-3", "view"),
                    ("a", "approve"),
                    ("x", "reject"),
                    ("r", "refresh"),
                    ("q", "quit"),
                ],
                View::Overview | View::Events => vec![
                    ("↑↓", "scroll"),
                    ("Tab", "runs"),
                    ("1-3", "view"),
                    ("a", "approve"),
                    ("x", "reject"),
                    ("r", "refresh"),
                    ("q", "quit"),
                ],
            },
        }
    };
    // Drop the least important hints when the terminal is narrow.
    let width = area.width as usize;
    let total_width = |hints: &[(&str, &str)]| -> usize {
        1 + hints
            .iter()
            .map(|(key, label)| text_width(key) + 1 + text_width(label) + 2)
            .sum::<usize>()
    };
    let drop_order = |key: &str| -> u8 {
        match key {
            "1-3" => 5,
            "r" => 4,
            "Tab" => 3,
            "↑↓" => 2,
            "a" | "x" => 1,
            _ => 0,
        }
    };
    while total_width(&hints) > width && hints.len() > 1 {
        let removable = hints
            .iter()
            .enumerate()
            .filter(|(_, (key, _))| drop_order(key) > 0)
            .max_by_key(|(_, (key, _))| drop_order(key))
            .map(|(index, _)| index);
        match removable {
            Some(index) => {
                hints.remove(index);
            }
            None => break,
        }
    }

    let mut spans = vec![span(" ", Tone::Base, theme)];
    for (index, (key, label)) in hints.iter().enumerate() {
        if index > 0 {
            spans.push(span("  ", Tone::Base, theme));
        }
        spans.push(span(*key, Tone::Accent, theme));
        spans.push(span(format!(" {label}"), Tone::Muted, theme));
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

fn draw_confirm(frame: &mut Frame, area: Rect, confirm: &Confirm, theme: &Theme) {
    let modal_width = 56.min(area.width.saturating_sub(4)).max(24);
    let inner_width = modal_width.saturating_sub(6) as usize;
    let mut lines: Vec<Line> = Vec::new();
    for part in wrap(&format!("Reject task {:?}?", confirm.title), inner_width) {
        lines.push(Line::from(span(part, Tone::Bold, theme)));
    }
    lines.push(Line::default());
    lines.push(Line::from(vec![
        span("! ", Tone::Warning, theme),
        span("This fails the task and its run.", Tone::Warning, theme),
    ]));
    lines.push(Line::default());
    lines.push(Line::from(vec![
        span("[y]", Tone::Accent, theme),
        span(" Reject    ", Tone::Base, theme),
        span("[n]", Tone::Accent, theme),
        span(" Cancel", Tone::Base, theme),
    ]));
    let modal_height = (lines.len() as u16 + 2).min(area.height);
    let x = area.x + area.width.saturating_sub(modal_width) / 2;
    let y = area.y + area.height.saturating_sub(modal_height) / 2;
    let modal = Rect::new(x, y, modal_width, modal_height);
    frame.render_widget(Clear, modal);
    let block = Block::bordered()
        .border_type(border_type(theme))
        .border_style(style(Tone::Warning, theme))
        .title(span(" Reject task ", Tone::Bold, theme))
        .padding(Padding::horizontal(1));
    frame.render_widget(Paragraph::new(lines).block(block), modal);
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use veyqo_core::{Event, Run};

    use crate::tui::app::{Action, App, View};

    fn buffer_text(app: &App, width: u16, height: u16) -> String {
        let theme = Theme::plain();
        let backend = TestBackend::new(width, height);
        let mut terminal = Terminal::new(backend).expect("terminal");
        terminal
            .draw(|frame| draw(frame, app, &theme))
            .expect("draw");
        let buffer = terminal.backend().buffer();
        let area = buffer.area;
        let mut out = String::new();
        for y in area.y..area.y + area.height {
            let mut line = String::new();
            for x in area.x..area.x + area.width {
                line.push_str(buffer[(x, y)].symbol());
            }
            out.push_str(line.trim_end());
            out.push('\n');
        }
        out
    }

    fn sample_app() -> App {
        let mut app = App::new("demo-project", "veyqo.toml", ".veyqo/veyqo.db");
        let mut run = Run::new("Build an auth system");
        run.transition_to(RunStatus::Running).expect("running");
        run.transition_to(RunStatus::WaitingForApproval)
            .expect("waiting");
        let mut work = Task::new(run.id, "Work: auth", "Build it");
        work.transition_to(TaskStatus::Queued).expect("queued");
        work.transition_to(TaskStatus::Running).expect("running");
        work.agent_reported_result = Some("Implemented login and tests".to_owned());
        work.harness_observed_result =
            Some("agent process exited with code 0; verification: 1/1 passed".to_owned());
        work.verification_evidence
            .push("$ cargo test -> exit 0: ok".to_owned());
        work.transition_to(TaskStatus::Completed)
            .expect("completed");

        let mut deploy = Task::new(run.id, "Deploy v1", "Ship the release");
        deploy.requires_approval = true;
        deploy.priority = 1;
        deploy.transition_to(TaskStatus::Queued).expect("queued");
        deploy.transition_to(TaskStatus::Running).expect("running");
        deploy
            .transition_to(TaskStatus::WaitingForApproval)
            .expect("waiting");

        let run_id = run.id;
        app.set_runs(vec![run]);
        app.set_details(vec![work, deploy], vec![Event::new(run_id, "run_created")]);
        app
    }

    #[test]
    fn empty_dashboard_shows_an_empty_state_and_hints() {
        let app = App::new("demo-project", "veyqo.toml", ".veyqo/veyqo.db");
        let text = buffer_text(&app, 100, 30);
        assert!(text.contains("No runs yet"), "screen:\n{text}");
        assert!(text.contains("veyqo run"), "screen:\n{text}");
        assert!(text.contains("q quit"), "screen:\n{text}");
        assert!(text.contains("VEYQO"), "screen:\n{text}");
    }

    #[test]
    fn overview_shows_run_state_and_waiting_hint() {
        let app = sample_app();
        let text = buffer_text(&app, 100, 30);
        assert!(text.contains("demo-project"), "screen:\n{text}");
        assert!(text.contains("Build an auth system"), "screen:\n{text}");
        assert!(text.contains("waiting_for_approval"), "screen:\n{text}");
        assert!(text.contains("Deploy v1"), "screen:\n{text}");
        assert!(text.contains("to approve"), "screen:\n{text}");
        assert!(text.contains("Overview"), "screen:\n{text}");
        assert!(text.contains("Tasks"), "screen:\n{text}");
        assert!(text.contains("Events"), "screen:\n{text}");
        assert!(text.contains("Progress"), "screen:\n{text}");
        assert!(text.contains("1/2 done"), "screen:\n{text}");
        assert!(text.contains("50%"), "screen:\n{text}");
    }

    #[test]
    fn tasks_view_shows_claim_observed_and_evidence() {
        let mut app = sample_app();
        app.handle(Action::FocusView(View::Tasks));
        app.selected_task = 0;
        let text = buffer_text(&app, 100, 30);
        assert!(text.contains("Work: auth"), "screen:\n{text}");
        assert!(
            text.contains("Agent claim: Implemented login and tests"),
            "screen:\n{text}"
        );
        assert!(text.contains("Observed:"), "screen:\n{text}");
        assert!(text.contains("Evidence:"), "screen:\n{text}");
        assert!(text.contains("Deploy v1"), "screen:\n{text}");
        assert!(text.contains("Press a to approve"), "screen:\n{text}");
        assert!(text.contains("select task"), "screen:\n{text}");
        assert!(text.contains("▸"), "screen:\n{text}");
    }

    #[test]
    fn events_view_lists_events() {
        let mut app = sample_app();
        app.handle(Action::FocusView(View::Events));
        let text = buffer_text(&app, 100, 30);
        assert!(text.contains("run_created"), "screen:\n{text}");
        assert!(text.contains("scroll"), "screen:\n{text}");
    }

    #[test]
    fn small_terminal_shows_minimum_size_message() {
        let app = sample_app();
        let text = buffer_text(&app, 60, 12);
        assert!(text.contains("Terminal too small"), "screen:\n{text}");
        assert!(text.contains("72 × 20"), "screen:\n{text}");
        assert!(text.contains("60 × 12"), "screen:\n{text}");
    }

    #[test]
    fn reject_requires_confirmation_dialog() {
        let mut app = sample_app();
        app.handle(Action::FocusView(View::Tasks));
        app.selected_task = 1;
        app.handle(Action::Reject);
        let text = buffer_text(&app, 100, 30);
        assert!(text.contains("Reject task"), "screen:\n{text}");
        assert!(text.contains("[y]"), "screen:\n{text}");
        assert!(text.contains("[n]"), "screen:\n{text}");
        assert!(text.contains("y reject"), "screen:\n{text}");
    }

    #[test]
    fn long_text_stays_inside_the_frame() {
        let mut app = sample_app();
        let long = "这是一个很长的目标，用来检查宽字符是否会导致界面溢出。".repeat(4);
        app.runs[0].objective = long;
        for (width, height) in [(72, 20), (100, 30), (140, 40)] {
            for view in View::ALL {
                let mut app_clone = App::new("demo", "c", "d");
                app_clone.set_runs(app.runs.clone());
                app_clone.set_details(app.tasks.clone(), app.events.clone());
                app_clone.handle(Action::FocusView(view));
                if view == View::Tasks {
                    app_clone.selected_task = 1;
                }
                let text = buffer_text(&app_clone, width, height);
                for line in text.lines() {
                    // The buffer has one cell per column, so each row must be
                    // exactly the frame width before trimming.
                    assert!(
                        line.chars().count() <= width as usize,
                        "line too wide at {width}x{height}: {line:?}"
                    );
                }
                assert!(
                    text.contains('…'),
                    "long text should be truncated at {width}x{height}"
                );
            }
        }
        let _ = (app.focus, app.selected_task);
    }
}
