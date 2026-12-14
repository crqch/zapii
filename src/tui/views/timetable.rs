use std::collections::HashSet;

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem, Paragraph, Wrap};
use ratatui::Frame;

use crate::api::models::GroupJson;
use crate::tui::app::{AppState, TimetableSource};

pub fn render_timetable(state: &AppState, frame: &mut Frame, area: Rect) {
    let outer = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(10),
            Constraint::Length(5),
        ])
        .split(area);

    let groups = state.visible_timetable_groups();
    let armed_ids: HashSet<i64> = state
        .queued_actions
        .iter()
        .filter(|a| a.status.is_pending())
        .map(|a| a.group_id)
        .collect();

    let mode_label = match &state.timetable_source {
        TimetableSource::Prototype => state.i18n.t_owned("timetable.prototype_mode"),
        TimetableSource::Semester { name, .. } => {
            state.i18n.tf("timetable.semester_mode", &[("name", name)])
        }
    };

    let ects_span = match &state.timetable_source {
        TimetableSource::Prototype => Span::styled(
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
            Style::default().fg(
                if state.study_evaluation.current_semester.total_planned_ects
                    > state.study_evaluation.current_semester.limit
                {
                    state.theme.error
                } else {
                    state.theme.accent
                },
            ),
        ),
        TimetableSource::Semester { .. } => {
            let ects_txt = state
                .viewed_semester_total_ects
                .map(|v| v.to_string())
                .unwrap_or_else(|| "-".to_string());
            Span::styled(
                state
                    .i18n
                    .tf("timetable.semester_ects_only", &[("ects", &ects_txt)]),
                Style::default().fg(state.theme.accent),
            )
        }
    };

    let legend = Line::from(vec![
        Span::styled(
            format!(" [▾ {mode_label}] "),
            Style::default()
                .fg(state.theme.accent)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!(
                " {} {} ",
                state.icons.enrolled,
                state.i18n.t("timetable.legend_enrolled")
            ),
            Style::default().fg(state.theme.enrolled),
        ),
        Span::styled(
            format!(
                " {} {} ",
                state.icons.enqueued,
                state.i18n.t("timetable.legend_enqueued")
            ),
            Style::default().fg(state.theme.enqueued),
        ),
        Span::styled(
            format!(
                " {} {} ",
                state.icons.pinned,
                state.i18n.t("timetable.legend_pinned")
            ),
            Style::default().fg(state.theme.pinned),
        ),
        Span::styled(
            format!(
                " {} {} ",
                state.icons.armed,
                state.i18n.t("timetable.legend_armed")
            ),
            Style::default().fg(state.theme.staged_armed),
        ),
        Span::styled(
            format!(
                " {} {} ",
                state.icons.conflict,
                state.i18n.t("timetable.legend_conflict")
            ),
            Style::default().fg(state.theme.conflict),
        ),
        Span::raw(" | "),
        ects_span,
    ]);
    let top_block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(state.theme.border))
        .title(format!(
            " {} ({}) ",
            state.i18n.t("timetable.header"),
            state.i18n.t("timetable.selector_hint")
        ));
    frame.render_widget(Paragraph::new(legend).block(top_block), outer[0]);

    if groups.is_empty() {
        let empty = Paragraph::new(state.i18n.t("timetable.empty"))
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(state.theme.border)),
            )
            .wrap(Wrap { trim: true });
        frame.render_widget(empty, outer[1]);
        let details = Paragraph::new("").block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(state.theme.border))
                .title(format!(" {} ", state.i18n.t("timetable.details_title"))),
        );
        frame.render_widget(details, outer[2]);
        return;
    }

    let has_weekend = groups
        .iter()
        .any(|g| g.term.iter().any(|t| t.day_of_week >= 6));
    let days: &[u8] = if has_weekend {
        &[1, 2, 3, 4, 5, 6, 7]
    } else {
        &[1, 2, 3, 4, 5]
    };

    let day_constraints: Vec<Constraint> = days
        .iter()
        .map(|_| Constraint::Ratio(1, days.len() as u32))
        .collect();
    let day_cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints(day_constraints)
        .split(outer[1]);

    let selected_id = groups.get(state.timetable_cursor).map(|g| g.id);

    for (col_idx, &day_num) in days.iter().enumerate() {
        let mut day_entries: Vec<(String, &GroupJson)> = Vec::new();
        for g in &groups {
            for t in &g.term {
                if t.day_of_week == day_num {
                    day_entries.push((t.short_time_range(), g));
                }
            }
        }
        day_entries.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.id.cmp(&b.1.id)));

        let items: Vec<ListItem> = day_entries
            .into_iter()
            .map(|(time_range, g)| {
                let has_conflict = groups.iter().any(|other| g.conflicts_with(other));
                let is_selected = Some(g.id) == selected_id;
                let (icon, color) = group_badge_and_color(state, g, &armed_ids, has_conflict);
                let name = if g.course.short_name.is_empty() {
                    &g.course.name
                } else {
                    &g.course.short_name
                };
                let rooms = g
                    .term
                    .iter()
                    .find(|t| t.day_of_week == day_num)
                    .map(|t| t.classrooms.as_str())
                    .unwrap_or("");
                let mut style = Style::default().fg(color);
                if is_selected {
                    style = style
                        .bg(state.theme.selection_bg)
                        .add_modifier(Modifier::BOLD);
                }
                ListItem::new(vec![
                    Line::styled(format!("{icon} {time_range} {rooms}"), style),
                    Line::styled(format!("  {name} ({})", g.group_type), style),
                ])
            })
            .collect();

        let day_block = Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(state.theme.border))
            .title(format!(" {} ", state.i18n.weekday_short(day_num)));
        frame.render_widget(List::new(items).block(day_block), day_cols[col_idx]);
    }

    let detail_lines = if let Some(g) = groups.get(state.timetable_cursor) {
        let terms = g.display_terms(|d| state.i18n.weekday_short(d).to_string());
        let open_text = if g.can_enqueue {
            state.i18n.t("timetable.can_enqueue")
        } else {
            state.i18n.t("timetable.cannot_enqueue")
        };
        vec![
            Line::from(vec![
                Span::styled(
                    format!("#{} {} ({}) ", g.id, g.course.name, g.group_type),
                    Style::default()
                        .fg(state.theme.accent)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::raw(format!("— {}", g.teacher.name)),
            ]),
            Line::raw(format!(
                "{terms} | {}/{} | {open_text}",
                g.num_enrolled,
                g.total_limit()
            )),
            Line::styled(
                state.i18n.t("timetable.detail_hints"),
                Style::default().fg(state.theme.muted),
            ),
        ]
    } else {
        Vec::new()
    };

    let detail_block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(state.theme.border))
        .title(format!(" {} ", state.i18n.t("timetable.details_title")));
    frame.render_widget(Paragraph::new(detail_lines).block(detail_block), outer[2]);
}

fn group_badge_and_color(
    state: &AppState,
    g: &GroupJson,
    armed_ids: &HashSet<i64>,
    has_conflict: bool,
) -> (&'static str, ratatui::style::Color) {
    if has_conflict {
        return (state.icons.conflict, state.theme.conflict);
    }
    if g.is_enrolled {
        (state.icons.enrolled, state.theme.enrolled)
    } else if g.is_enqueued {
        (state.icons.enqueued, state.theme.enqueued)
    } else if armed_ids.contains(&g.id) {
        (state.icons.armed, state.theme.staged_armed)
    } else {
        (state.icons.pinned, state.theme.pinned)
    }
}
