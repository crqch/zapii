use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::Line;
use ratatui::widgets::{
    Block, Borders, List, ListItem, ListState, Paragraph, Row, Table, TableState, Wrap,
};
use ratatui::Frame;

use crate::tui::app::{format_countdown, AppState, CoursesFocus, Mode};

pub fn render_courses(state: &mut AppState, frame: &mut Frame, area: Rect) {
    let panes = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(38), Constraint::Percentage(62)])
        .split(area);

    state.last_viewport_height = area.height.saturating_sub(6) as usize;

    render_course_list(state, frame, panes[0]);
    render_course_right_pane(state, frame, panes[1]);
}

fn render_course_list(state: &AppState, frame: &mut Frame, area: Rect) {
    let border_color = if state.courses_focus == CoursesFocus::CourseList {
        state.theme.border_focused
    } else {
        state.theme.border
    };

    let mut title = state.i18n.tf(
        "courses.list_title",
        &[("count", &state.filtered_course_indices.len().to_string())],
    );
    if !state.search_query.is_empty() {
        title.push_str(&format!(" /{}/", state.search_query));
    }
    if state.filter_state.is_active() {
        title.push_str(" [F]");
    }

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(border_color))
        .title(format!(" {title} "));

    if state.filtered_course_indices.is_empty() {
        let empty = Paragraph::new(state.i18n.t("courses.empty"))
            .block(block)
            .wrap(Wrap { trim: true });
        frame.render_widget(empty, area);
        return;
    }

    let items: Vec<ListItem> = state
        .filtered_course_indices
        .iter()
        .map(|&idx| {
            let c = &state.courses[idx];
            let gids = state.groups_by_course.get(&c.id);
            let mut prefix = "  ";
            let mut color = state.theme.fg;
            if let Some(ids) = gids {
                if ids.iter().any(|id| {
                    state
                        .groups_by_id
                        .get(id)
                        .map(|g| g.is_enrolled)
                        .unwrap_or(false)
                }) {
                    prefix = state.icons.enrolled;
                    color = state.theme.enrolled;
                } else if ids.iter().any(|id| {
                    state
                        .groups_by_id
                        .get(id)
                        .map(|g| g.is_enqueued)
                        .unwrap_or(false)
                }) {
                    prefix = state.icons.enqueued;
                    color = state.theme.enqueued;
                }
            }
            let ects = c.points.map(|p| format!(" [{p}]")).unwrap_or_default();
            ListItem::new(format!("{prefix} {}{ects}", c.name)).style(Style::default().fg(color))
        })
        .collect();

    let mut list_state = ListState::default();
    list_state.select(Some(state.course_cursor));

    let list = List::new(items)
        .block(block)
        .highlight_style(
            Style::default()
                .bg(state.theme.selection_bg)
                .fg(state.theme.selection_fg)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol(state.icons.arrow_right);

    frame.render_stateful_widget(list, area, &mut list_state);
}

fn render_course_right_pane(state: &AppState, frame: &mut Frame, area: Rect) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(6), Constraint::Min(6)])
        .split(area);

    let Some(course) = state.selected_course() else {
        let empty = Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(state.theme.border))
            .title(format!(" {} ", state.i18n.t("courses.detail_title")));
        frame.render_widget(empty, area);
        return;
    };

    let owner = course
        .owner
        .and_then(|id| state.filters.owner_name(id))
        .unwrap_or_else(|| "-".to_string());
    let ctype = course
        .course_type
        .and_then(|id| state.filters.all_types.get(&id).cloned())
        .unwrap_or_else(|| "-".to_string());
    let ects_str = course
        .points
        .map(|p| p.to_string())
        .unwrap_or_else(|| "?".to_string());

    let header_lines = vec![
        Line::styled(
            course.name.clone(),
            Style::default()
                .fg(state.theme.accent)
                .add_modifier(Modifier::BOLD),
        ),
        Line::raw(format!(
            "{}: {} · {}: {} · {}: {}",
            state.i18n.t("courses.owner"),
            owner,
            state.i18n.t("common.type_label"),
            ctype,
            state.i18n.t("courses.points_ects"),
            ects_str
        )),
        Line::styled(
            "Enter/l focus groups · h back · S syllabus · f filters · v visual chain · e enqueue/stage",
            Style::default().fg(state.theme.muted),
        ),
    ];
    let head_block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(state.theme.border))
        .title(format!(" {} ", state.i18n.t("courses.detail_title")));
    frame.render_widget(
        Paragraph::new(header_lines)
            .block(head_block)
            .wrap(Wrap { trim: true }),
        chunks[0],
    );

    if state.show_syllabus {
        let slug = course.slug.as_deref().unwrap_or("");
        let desc = state
            .course_details_by_slug
            .get(slug)
            .map(|d| d.description.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(state.i18n.t("common.loading"));
        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(state.theme.border_focused))
            .title(format!(" {} (S) ", state.i18n.t("courses.syllabus_title")));
        frame.render_widget(
            Paragraph::new(desc).block(block).wrap(Wrap { trim: true }),
            chunks[1],
        );
        return;
    }

    let groups_border = if state.courses_focus == CoursesFocus::GroupsTable {
        state.theme.border_focused
    } else {
        state.theme.border
    };
    let mut title = format!(" {} ", state.i18n.t("courses.groups_title"));
    if state.mode == Mode::Visual {
        title.push_str(&format!(
            "[{}] ",
            state.i18n.tf(
                "courses.visual_selected",
                &[("count", &state.visual_selected_groups.len().to_string())]
            )
        ));
    }

    let groups = state.selected_course_groups();
    let header = Row::new([
        "ID",
        state.i18n.t("common.type_label"),
        state.i18n.t("common.teacher"),
        state.i18n.t("common.time"),
        state.i18n.t("common.enrolled_count"),
        state.i18n.t("common.state"),
    ])
    .style(
        Style::default()
            .fg(state.theme.accent)
            .add_modifier(Modifier::BOLD),
    );

    let now = state.server_now_utc();
    let rows: Vec<Row> = groups
        .iter()
        .map(|g| {
            let terms = g.display_terms(|d| state.i18n.weekday_short(d).to_string());
            let spots = format!("{}/{}", g.num_enrolled, g.total_limit());
            let status_txt = if g.is_enrolled {
                format!(
                    "{} {}",
                    state.icons.enrolled,
                    state.i18n.t("status.enrolled")
                )
            } else if g.is_enqueued {
                format!(
                    "{} {}",
                    state.icons.enqueued,
                    state.i18n.t("status.enqueued")
                )
            } else if g.auto_enrollment {
                format!(
                    "{} {}",
                    state.icons.auto_enroll,
                    state.i18n.t("status.auto_enrollment")
                )
            } else if g.can_enqueue {
                state.i18n.t_owned("status.open")
            } else if let Some(open_dt) = state
                .profile
                .as_ref()
                .and_then(|p| p.opening_time_for_group(g.id))
                .filter(|&dt| dt > now)
            {
                format_countdown(open_dt - now)
            } else {
                state.i18n.t_owned("status.closed")
            };

            let mut row_style = if g.is_enrolled {
                Style::default().fg(state.theme.enrolled)
            } else if g.is_enqueued {
                Style::default().fg(state.theme.enqueued)
            } else if g.is_pinned {
                Style::default().fg(state.theme.pinned)
            } else {
                Style::default().fg(state.theme.fg)
            };

            if state.visual_selected_groups.contains(&g.id) {
                row_style = row_style
                    .fg(state.theme.staged_armed)
                    .add_modifier(Modifier::BOLD);
            }

            Row::new([
                format!("#{}", g.id),
                g.group_type.clone(),
                g.teacher.name.clone(),
                terms,
                spots,
                status_txt,
            ])
            .style(row_style)
        })
        .collect();

    let table = Table::new(
        rows,
        [
            Constraint::Length(7),
            Constraint::Length(12),
            Constraint::Percentage(22),
            Constraint::Percentage(30),
            Constraint::Length(7),
            Constraint::Percentage(18),
        ],
    )
    .header(header)
    .block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(groups_border))
            .title(title),
    )
    .row_highlight_style(
        Style::default()
            .bg(state.theme.selection_bg)
            .fg(state.theme.selection_fg)
            .add_modifier(Modifier::BOLD),
    );

    let mut tstate = TableState::default();
    if !groups.is_empty() && state.courses_focus == CoursesFocus::GroupsTable {
        tstate.select(Some(state.group_cursor.min(groups.len() - 1)));
    }
    frame.render_stateful_widget(table, chunks[1], &mut tstate);
}
