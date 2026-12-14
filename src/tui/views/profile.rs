use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::Line;
use ratatui::widgets::{Block, Borders, Paragraph, Row, Table, TableState, Wrap};
use ratatui::Frame;

use crate::api::models::StudentProfile;
use crate::tui::app::{format_countdown, AppState};

pub fn render_profile(state: &AppState, frame: &mut Frame, area: Rect) {
    let Some(p) = &state.profile else {
        let empty = Paragraph::new(state.i18n.t("profile.empty"))
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(state.theme.border_focused))
                    .title(format!(" {} ", state.i18n.t("profile.title"))),
            )
            .wrap(Wrap { trim: true });
        frame.render_widget(empty, area);
        return;
    };

    let outer = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(9), Constraint::Min(8)])
        .split(area);

    let top = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(48), Constraint::Percentage(52)])
        .split(outer[0]);

    let account_lines = vec![
        Line::raw(format!(
            "{}: {}",
            state.i18n.t("profile.login_label"),
            p.username
        )),
        Line::raw(format!(
            "{}: {}",
            state.i18n.t("profile.email_label"),
            p.email
        )),
        Line::raw(format!(
            "{}: {}",
            state.i18n.t("profile.program_label"),
            p.program.as_deref().unwrap_or("-")
        )),
        Line::raw(format!(
            "{}: {}",
            state.i18n.t("profile.current_semester"),
            p.current_semester.as_deref().unwrap_or("-")
        )),
        Line::raw(format!(
            "{}: {}",
            state.i18n.t("profile.prev_ects"),
            p.prev_ects
                .map(|v| v.to_string())
                .unwrap_or_else(|| "-".into())
        )),
        Line::raw(format!(
            "{} · {}",
            state.i18n.tf(
                "study.current_sem_ects",
                &[
                    (
                        "enrolled",
                        &state
                            .study_evaluation
                            .current_semester
                            .enrolled_ects
                            .to_string(),
                    ),
                    (
                        "planned",
                        &(state.study_evaluation.current_semester.enqueued_ects
                            + state.study_evaluation.current_semester.pinned_ects
                            + state.study_evaluation.current_semester.staged_ects)
                            .to_string(),
                    ),
                    (
                        "limit",
                        &state.study_evaluation.current_semester.limit.to_string(),
                    ),
                ],
            ),
            state.i18n.tf(
                "study.total_ects_summary",
                &[
                    (
                        "counted",
                        &state.study_evaluation.total_ects_counted.to_string()
                    ),
                    (
                        "target",
                        &state.study_evaluation.total_ects_target.to_string()
                    ),
                    ("raw", &state.study_evaluation.total_ects_raw.to_string()),
                ],
            ),
        )),
    ];
    let acc_block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(state.theme.border))
        .title(format!(" {} ", state.i18n.t("profile.user_info")));
    frame.render_widget(Paragraph::new(account_lines).block(acc_block), top[0]);

    let now = state.server_now_utc();
    let t0_str = match p.t0_time {
        Some(dt) if dt > now => format!(
            "{} ({})",
            StudentProfile::format_warsaw(dt),
            format_countdown(dt - now)
        ),
        Some(dt) => StudentProfile::format_warsaw(dt),
        None => "-".to_string(),
    };

    let deadlines_lines = vec![
        Line::styled(
            format!("{}: {t0_str}", state.i18n.t("profile.t0_label")),
            Style::default()
                .fg(state.theme.accent)
                .add_modifier(Modifier::BOLD),
        ),
        Line::raw(format!(
            "{}: {}",
            state.i18n.t("profile.abolition_label"),
            p.ects_limit_abolition
                .map(StudentProfile::format_warsaw)
                .unwrap_or_else(|| "-".into())
        )),
        Line::raw(format!(
            "{}: {}",
            state.i18n.t("profile.unenroll_end_label"),
            p.records_ending
                .map(StudentProfile::format_warsaw)
                .unwrap_or_else(|| "-".into())
        )),
        Line::raw(format!(
            "{}: {}",
            state.i18n.t("profile.records_close_label"),
            p.records_closing
                .map(StudentProfile::format_warsaw)
                .unwrap_or_else(|| "-".into())
        )),
    ];
    let dead_block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(state.theme.border))
        .title(format!(" {} ", state.i18n.t("profile.deadlines")));
    frame.render_widget(Paragraph::new(deadlines_lines).block(dead_block), top[1]);

    let header = Row::new([
        state.i18n.t("common.time"),
        state.i18n.t("queue.col_countdown"),
        state.i18n.t("queue.col_group"),
        state.i18n.t("common.course"),
        state.i18n.t("common.group"),
    ])
    .style(
        Style::default()
            .fg(state.theme.accent)
            .add_modifier(Modifier::BOLD),
    );

    let rows: Vec<Row> = p
        .group_opening_times
        .iter()
        .map(|g| {
            let cd = if g.opening_time > now {
                format_countdown(g.opening_time - now)
            } else {
                state.i18n.t_owned("status.open")
            };
            Row::new([
                StudentProfile::format_warsaw(g.opening_time),
                cd,
                format!("#{}", g.group_id),
                g.course_name.clone(),
                g.group_label.clone(),
            ])
        })
        .collect();

    let table = Table::new(
        rows,
        [
            Constraint::Length(24),
            Constraint::Length(14),
            Constraint::Length(8),
            Constraint::Percentage(30),
            Constraint::Percentage(26),
        ],
    )
    .header(header)
    .block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(state.theme.border_focused))
            .title(format!(" {} ", state.i18n.t("profile.opening_times_title"))),
    )
    .row_highlight_style(
        Style::default()
            .bg(state.theme.selection_bg)
            .fg(state.theme.selection_fg)
            .add_modifier(Modifier::BOLD),
    );

    let mut tstate = TableState::default();
    if !p.group_opening_times.is_empty() {
        tstate.select(Some(
            state.profile_cursor.min(p.group_opening_times.len() - 1),
        ));
    }
    frame.render_stateful_widget(table, outer[1], &mut tstate);
}
