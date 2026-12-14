use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem, Paragraph, Row, Table, TableState, Wrap};
use ratatui::Frame;

use crate::storage::db::{ActionStatus, TriggerKind};
use crate::tui::app::{format_countdown, AppState};

pub fn render_queue(state: &AppState, frame: &mut Frame, area: Rect) {
    let outer = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(8),
            Constraint::Length(8),
        ])
        .split(area);

    let banner_text = if state.queue_armed {
        state.i18n.t("queue.banner_armed")
    } else {
        state.i18n.t("queue.banner_disarmed")
    };
    let banner_color = if state.queue_armed {
        state.theme.staged_armed
    } else {
        state.theme.warning
    };

    let ects_line = state.i18n.tf(
        "queue.ects_budget",
        &[
            ("current", &state.validation.current_ects.to_string()),
            ("staged", &state.validation.staged_added_ects.to_string()),
            ("total", &state.validation.projected_total_ects.to_string()),
            ("limit", &state.validation.ects_limit.to_string()),
        ],
    );
    let ects_color = if state.validation.projected_total_ects > state.validation.ects_limit {
        state.theme.error
    } else {
        state.theme.success
    };

    let banner = Paragraph::new(Line::from(vec![
        Span::styled(
            format!(" {banner_text} "),
            Style::default()
                .fg(banner_color)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(" | "),
        Span::styled(ects_line, Style::default().fg(ects_color)),
    ]))
    .block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(state.theme.border))
            .title(format!(" {} ", state.i18n.t("queue.title"))),
    );
    frame.render_widget(banner, outer[0]);

    if state.queued_actions.is_empty() {
        let empty = Paragraph::new(state.i18n.t("queue.empty"))
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(state.theme.border_focused)),
            )
            .wrap(Wrap { trim: true });
        frame.render_widget(empty, outer[1]);
    } else {
        let header = Row::new([
            state.i18n.t("queue.col_id"),
            state.i18n.t("queue.col_action"),
            state.i18n.t("common.course"),
            state.i18n.t("queue.col_group"),
            state.i18n.t("queue.col_priority"),
            state.i18n.t("queue.col_trigger"),
            state.i18n.t("queue.col_countdown"),
            state.i18n.t("queue.col_status"),
        ])
        .style(
            Style::default()
                .fg(state.theme.accent)
                .add_modifier(Modifier::BOLD),
        );

        let now = state.server_now_utc();
        let rows: Vec<Row> = state
            .queued_actions
            .iter()
            .map(|a| {
                let trig = match &a.trigger {
                    TriggerKind::AutoOpeningTime => state.i18n.t_owned("queue.trigger_auto"),
                    TriggerKind::WhenOpen => state.i18n.t_owned("queue.trigger_when_open"),
                    TriggerKind::AtTime(dt) => state.i18n.tf(
                        "queue.trigger_at",
                        &[("time", &dt.format("%m-%d %H:%M").to_string())],
                    ),
                };
                let countdown = match a.resolved_target_time {
                    Some(dt) if dt > now && a.status.is_pending() => format_countdown(dt - now),
                    Some(_) if a.status.is_pending() => state.i18n.t_owned("queue.status_due"),
                    _ => "-".to_string(),
                };
                let status_label = match a.status {
                    ActionStatus::Draft => state.i18n.t("status.staged_draft"),
                    ActionStatus::Armed => state.i18n.t("status.staged_armed"),
                    ActionStatus::Warming => state.i18n.t("status.warming"),
                    ActionStatus::Firing => state.i18n.t("status.firing"),
                    ActionStatus::Enqueued => state.i18n.t("status.enqueued"),
                    ActionStatus::Enrolled => state.i18n.t("status.enrolled"),
                    ActionStatus::Dequeued => state.i18n.t("status.dequeued"),
                    ActionStatus::Failed => state.i18n.t("status.failed"),
                    ActionStatus::Skipped => state.i18n.t("status.skipped"),
                };
                let color = match a.status {
                    ActionStatus::Armed | ActionStatus::Warming | ActionStatus::Firing => {
                        state.theme.staged_armed
                    }
                    ActionStatus::Enrolled => state.theme.enrolled,
                    ActionStatus::Enqueued | ActionStatus::Dequeued => state.theme.enqueued,
                    ActionStatus::Failed => state.theme.error,
                    _ => state.theme.staged_draft,
                };
                Row::new([
                    format!("#{}", a.id),
                    a.action_type.as_str().to_string(),
                    a.course_name.clone(),
                    format!("#{}", a.group_id),
                    a.priority.to_string(),
                    trig,
                    countdown,
                    status_label.to_string(),
                ])
                .style(Style::default().fg(color))
            })
            .collect();

        let table = Table::new(
            rows,
            [
                Constraint::Length(5),
                Constraint::Length(8),
                Constraint::Percentage(28),
                Constraint::Length(8),
                Constraint::Length(5),
                Constraint::Percentage(20),
                Constraint::Length(12),
                Constraint::Percentage(14),
            ],
        )
        .header(header)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(state.theme.border_focused)),
        )
        .row_highlight_style(
            Style::default()
                .bg(state.theme.selection_bg)
                .fg(state.theme.selection_fg)
                .add_modifier(Modifier::BOLD),
        );

        let mut tstate = TableState::default();
        tstate.select(Some(state.queue_cursor.min(state.queued_actions.len() - 1)));
        frame.render_stateful_widget(table, outer[1], &mut tstate);
    }

    let bottom = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
        .split(outer[2]);

    let warnings = state.validation.format_warnings(&state.i18n);
    let warn_items: Vec<ListItem> = if warnings.is_empty() {
        vec![ListItem::new(state.i18n.t("queue.no_warnings"))
            .style(Style::default().fg(state.theme.success))]
    } else {
        warnings
            .iter()
            .map(|w| {
                ListItem::new(format!("{} {w}", state.icons.warning))
                    .style(Style::default().fg(state.theme.warning))
            })
            .collect()
    };
    let warn_block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(state.theme.border))
        .title(format!(
            " {} ",
            state.i18n.tf(
                "queue.warnings_title",
                &[("count", &warnings.len().to_string())]
            )
        ));
    frame.render_widget(List::new(warn_items).block(warn_block), bottom[0]);

    let log_items: Vec<ListItem> = state
        .action_logs
        .iter()
        .take(20)
        .map(|l| {
            let color = match l.level.as_str() {
                "ERROR" => state.theme.error,
                "WARN" => state.theme.warning,
                _ => state.theme.muted,
            };
            ListItem::new(format!(
                "{} [{}] {}",
                l.timestamp.format("%H:%M:%S"),
                l.level,
                l.message
            ))
            .style(Style::default().fg(color))
        })
        .collect();
    let logs_block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(state.theme.border))
        .title(format!(" {} ", state.i18n.t("queue.logs_title")));
    frame.render_widget(List::new(log_items).block(logs_block), bottom[1]);
}
