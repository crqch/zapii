use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, List, ListItem, ListState, Paragraph, Tabs, Wrap};
use ratatui::Frame;

use crate::config::keymap::format_sequence;
use crate::study::{
    available_courses_for_requirement, RequirementGroup, RequirementStatus, RequirementUnit,
    StudyCourseItem,
};
use crate::tui::app::{AppState, Mode, SemesterOption, StudyPlanFocus, Tab, TimetableSource};

pub fn centered_rect(percent_x: u16, percent_y: u16, r: Rect) -> Rect {
    let popup_layout = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(r);

    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(popup_layout[1])[1]
}

pub fn render_header(state: &AppState, frame: &mut Frame, area: Rect) {
    let titles: Vec<Line> = Tab::all()
        .iter()
        .enumerate()
        .map(|(idx, tab)| {
            Line::from(vec![
                Span::styled(
                    format!(" {} ", idx + 1),
                    Style::default().fg(state.theme.muted),
                ),
                Span::raw(tab.title(&state.i18n)),
            ])
        })
        .collect();

    let chunks = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Min(30), Constraint::Length(44)])
        .split(area);

    let tabs = Tabs::new(titles)
        .select(state.tab.index())
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(state.theme.border))
                .title(Span::styled(
                    format!(" {} ", state.i18n.t("app.title")),
                    Style::default()
                        .fg(state.theme.accent)
                        .add_modifier(Modifier::BOLD),
                )),
        )
        .highlight_style(
            Style::default()
                .fg(state.theme.accent)
                .add_modifier(Modifier::BOLD),
        );
    frame.render_widget(tabs, chunks[0]);

    let auth_span = match &state.session {
        Some(s) => Span::styled(
            state.i18n.tf(
                "status.authenticated",
                &[("user", s.username.as_deref().unwrap_or("?"))],
            ),
            Style::default().fg(state.theme.success),
        ),
        None => Span::styled(
            state.i18n.t("status.unauthenticated"),
            Style::default().fg(state.theme.warning),
        ),
    };

    let arm_span = if state.queue_armed {
        Span::styled(
            format!(" {} ", state.i18n.t("status.armed")),
            Style::default()
                .fg(state.theme.staged_armed)
                .add_modifier(Modifier::BOLD),
        )
    } else {
        Span::styled(
            format!(" {} ", state.i18n.t("status.disarmed")),
            Style::default().fg(state.theme.muted),
        )
    };

    let lang_span = Span::styled(
        format!("[{}]", state.i18n.locale().as_code().to_uppercase()),
        Style::default().fg(state.theme.accent),
    );

    let next_line = if let Some(cd) = state.next_opening_countdown() {
        Line::from(vec![
            arm_span,
            Span::raw(" "),
            Span::styled(
                state.i18n.tf("status.next_open", &[("countdown", &cd)]),
                Style::default().fg(state.theme.enqueued),
            ),
        ])
    } else {
        Line::from(vec![
            arm_span,
            if state.is_syncing {
                Span::styled(
                    format!(" {}", state.i18n.t("common.loading")),
                    Style::default().fg(state.theme.accent),
                )
            } else {
                Span::raw("")
            },
        ])
    };

    let right = Paragraph::new(vec![
        Line::from(vec![auth_span, Span::raw(" "), lang_span]),
        next_line,
    ])
    .block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(state.theme.border)),
    );
    frame.render_widget(right, chunks[1]);
}

pub fn render_footer(state: &AppState, frame: &mut Frame, area: Rect) {
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Length(1)])
        .split(area);

    let mode_color = match state.mode {
        Mode::Normal => state.theme.accent,
        Mode::Visual => state.theme.staged_armed,
        Mode::Search => state.theme.enqueued,
        Mode::Command => state.theme.success,
        _ => state.theme.warning,
    };

    let mut status_spans = vec![Span::styled(
        format!(" {} ", state.mode.label(&state.i18n)),
        Style::default()
            .bg(mode_color)
            .fg(state.theme.bg)
            .add_modifier(Modifier::BOLD),
    )];

    if !state.count_buf.is_empty() || !state.pending_keys.is_empty() {
        let chord = format_sequence(&state.pending_keys);
        status_spans.push(Span::styled(
            format!(" {}{} ", state.count_buf, chord),
            Style::default().fg(state.theme.enqueued),
        ));
    }

    status_spans.push(Span::styled(
        format!(
            " | {} ",
            state.i18n.tf(
                "status.clock_offset",
                &[("offset", &format!("{:+}", state.clock_offset_ms))]
            )
        ),
        Style::default().fg(state.theme.muted),
    ));

    if let Some(toast) = &state.toast {
        if state.now_utc <= toast.expires_at {
            let color = if toast.is_error {
                state.theme.error
            } else {
                state.theme.success
            };
            status_spans.push(Span::styled(
                format!("| {} ", toast.message),
                Style::default().fg(color).add_modifier(Modifier::BOLD),
            ));
        }
    }

    frame.render_widget(Paragraph::new(Line::from(status_spans)), rows[0]);

    let bottom_line = match state.mode {
        Mode::Command => {
            let sug = if state.command_suggestions.is_empty() {
                String::new()
            } else {
                format!(
                    "  [Tab: {}]",
                    state
                        .command_suggestions
                        .iter()
                        .take(6)
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(" | ")
                )
            };
            Line::from(vec![
                Span::styled(":", Style::default().fg(state.theme.accent)),
                Span::raw(&state.command_input),
                Span::styled("_", Style::default().fg(state.theme.accent)),
                Span::styled(sug, Style::default().fg(state.theme.muted)),
            ])
        }
        Mode::Search => Line::from(vec![
            Span::styled(
                if state.search_forward { "/" } else { "?" },
                Style::default().fg(state.theme.enqueued),
            ),
            Span::raw(&state.search_query),
            Span::styled("_", Style::default().fg(state.theme.enqueued)),
        ]),
        _ => Line::from(Span::styled(
            state.i18n.t("common.footer_hints"),
            Style::default().fg(state.theme.muted),
        )),
    };
    frame.render_widget(Paragraph::new(bottom_line), rows[1]);
}

pub fn render_help_modal(state: &AppState, frame: &mut Frame) {
    let area = centered_rect(76, 80, frame.area());
    frame.render_widget(Clear, area);

    let mut lines = Vec::new();
    for (keys, desc) in state.keymap.describe_bindings(false, &state.i18n) {
        lines.push(Line::from(vec![
            Span::styled(
                format!("{keys:<14}"),
                Style::default()
                    .fg(state.theme.accent)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw(desc),
        ]));
    }
    lines.push(Line::raw(""));
    lines.push(Line::styled(
        state.i18n.t("help.commands_hint"),
        Style::default().fg(state.theme.muted),
    ));

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(state.theme.border_focused))
        .title(format!(
            " {} ({}) ",
            state.i18n.t("help.title"),
            state.i18n.t("common.close_hint")
        ))
        .style(Style::default().bg(state.theme.panel_bg).fg(state.theme.fg));

    let para = Paragraph::new(lines)
        .block(block)
        .scroll((state.help_scroll, 0))
        .wrap(Wrap { trim: false });
    frame.render_widget(para, area);
}

pub fn render_filter_modal(state: &AppState, frame: &mut Frame) {
    let area = centered_rect(60, 70, frame.area());
    frame.render_widget(Clear, area);

    let mut items: Vec<(String, bool)> = vec![
        (
            state.i18n.t_owned("courses.filter_first_year"),
            state.filter_state.first_year_only,
        ),
        (
            state.i18n.t_owned("courses.filter_open_only"),
            state.filter_state.open_only,
        ),
        (
            state.i18n.t_owned("courses.filter_enrolled_only"),
            state.filter_state.enrolled_only,
        ),
    ];

    for (id, name) in &state.filters.all_types {
        items.push((
            format!("[{}] {name}", state.i18n.t("common.type_label")),
            state.filter_state.selected_types.contains(id),
        ));
    }
    for (id, name) in &state.filters.all_tags {
        items.push((
            format!("[{}] {name}", state.i18n.t("courses.tags")),
            state.filter_state.selected_tags.contains(id),
        ));
    }
    for (id, name) in &state.filters.all_effects {
        items.push((
            format!("[{}] {name}", state.i18n.t("courses.effects")),
            state.filter_state.selected_effects.contains(id),
        ));
    }

    let list_items: Vec<ListItem> = items
        .into_iter()
        .enumerate()
        .map(|(i, (label, active))| {
            let mark = if active { "[x]" } else { "[ ]" };
            let style = if i == state.filter_state.cursor {
                Style::default()
                    .bg(state.theme.selection_bg)
                    .fg(state.theme.selection_fg)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(state.theme.fg)
            };
            ListItem::new(format!(" {mark} {label}")).style(style)
        })
        .collect();

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(state.theme.border_focused))
        .title(format!(
            " {} ({}) ",
            state.i18n.t("courses.filter_title"),
            state.i18n.t("common.filter_modal_hints")
        ))
        .style(Style::default().bg(state.theme.panel_bg).fg(state.theme.fg));

    frame.render_widget(List::new(list_items).block(block), area);
}

pub fn render_priority_modal(state: &AppState, frame: &mut Frame) {
    let area = centered_rect(48, 20, frame.area());
    frame.render_widget(Clear, area);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(state.theme.border_focused))
        .title(format!(" {} ", state.i18n.t("common.priority")))
        .style(Style::default().bg(state.theme.panel_bg).fg(state.theme.fg));

    let text = vec![
        Line::raw(""),
        Line::from(vec![
            Span::raw(state.i18n.t("queue.prompt_priority")),
            Span::styled(
                format!("{}_", state.priority_buf),
                Style::default()
                    .fg(state.theme.accent)
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::styled(
            state.i18n.t("common.confirm_hint"),
            Style::default().fg(state.theme.muted),
        ),
    ];
    frame.render_widget(Paragraph::new(text).block(block), area);
}

pub fn render_roster_modal(state: &AppState, frame: &mut Frame) {
    let Some(roster) = &state.roster_modal else {
        return;
    };
    let area = centered_rect(76, 80, frame.area());
    frame.render_widget(Clear, area);

    let limit_str = state
        .groups_by_id
        .get(&roster.group_id)
        .map(|g| g.total_limit().to_string())
        .unwrap_or_else(|| "?".to_string());
    let enrolled_hdr = state.i18n.tf(
        "courses.roster_enrolled",
        &[
            ("count", &roster.enrolled.len().to_string()),
            ("limit", &limit_str),
        ],
    );
    let current_user = state
        .profile
        .as_ref()
        .map(|p| p.username.as_str())
        .or_else(|| state.session.as_ref().and_then(|s| s.username.as_deref()))
        .unwrap_or("");
    let pos_str = roster
        .queued
        .iter()
        .position(|s| !current_user.is_empty() && s.album == current_user)
        .map(|idx| format!("#{}", idx + 1))
        .unwrap_or_else(|| {
            if state
                .groups_by_id
                .get(&roster.group_id)
                .map(|g| g.is_enqueued)
                .unwrap_or(false)
            {
                state.i18n.t_owned("status.enqueued")
            } else {
                state.i18n.t_owned("courses.roster_not_in_queue")
            }
        });
    let queued_hdr = state.i18n.tf(
        "courses.roster_queued",
        &[
            ("count", &roster.queued.len().to_string()),
            ("pos", &pos_str),
        ],
    );

    let mut lines = vec![
        Line::styled(
            format!("{} — {}", roster.group_title, roster.terms_text),
            Style::default().fg(state.theme.accent),
        ),
        Line::raw(roster.limit_summary.clone()),
        Line::raw(""),
        Line::styled(
            enrolled_hdr,
            Style::default()
                .fg(state.theme.enrolled)
                .add_modifier(Modifier::BOLD),
        ),
    ];
    for (idx, s) in roster.enrolled.iter().enumerate() {
        lines.push(Line::raw(format!(
            "  {:>2}. {} ({}) · {}",
            idx + 1,
            s.full_name(),
            s.album,
            s.program
        )));
    }
    lines.push(Line::raw(""));
    lines.push(Line::styled(
        queued_hdr,
        Style::default()
            .fg(state.theme.enqueued)
            .add_modifier(Modifier::BOLD),
    ));
    for (idx, s) in roster.queued.iter().enumerate() {
        lines.push(Line::raw(format!(
            "  {:>2}. {} ({}) · {}",
            idx + 1,
            s.full_name(),
            s.album,
            s.program
        )));
    }

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(state.theme.border_focused))
        .title(format!(
            " {} ({}) ",
            roster.course_name,
            state.i18n.t("common.close_hint")
        ))
        .style(Style::default().bg(state.theme.panel_bg).fg(state.theme.fg));

    frame.render_widget(
        Paragraph::new(lines)
            .block(block)
            .scroll((state.roster_scroll, 0))
            .wrap(Wrap { trim: false }),
        area,
    );
}

pub fn render_login_modal(state: &AppState, frame: &mut Frame) {
    let area = centered_rect(58, 44, frame.area());
    frame.render_widget(Clear, area);

    let m = &state.login_modal;
    let masked_pw: String = "*".repeat(m.password.chars().count());
    let f_style = |idx: usize| {
        if m.active_field == idx {
            Style::default()
                .fg(state.theme.accent)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(state.theme.fg)
        }
    };

    let mut lines = vec![
        Line::from(vec![
            Span::styled(
                format!("{:<18}: ", state.i18n.t("auth.method_label")),
                f_style(0),
            ),
            Span::styled(format!("< {} >", m.method), f_style(0)),
        ]),
        Line::from(vec![
            Span::styled(
                format!("{:<18}: ", state.i18n.t("auth.username_label")),
                f_style(1),
            ),
            Span::raw(&m.username),
        ]),
        Line::from(vec![
            Span::styled(
                format!("{:<18}: ", state.i18n.t("auth.password_label")),
                f_style(2),
            ),
            Span::raw(masked_pw),
        ]),
        Line::from(vec![
            Span::styled(
                format!("[{}] ", if m.remember { "x" } else { " " }),
                f_style(3),
            ),
            Span::styled(state.i18n.t("auth.remember_label"), f_style(3)),
        ]),
        Line::raw(""),
        Line::styled(
            state.i18n.t("common.confirm_hint"),
            Style::default().fg(state.theme.muted),
        ),
    ];

    if let Some(err) = &m.error {
        lines.push(Line::raw(""));
        lines.push(Line::styled(err, Style::default().fg(state.theme.error)));
    }

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(state.theme.border_focused))
        .title(format!(" {} ", state.i18n.t("auth.login_title")))
        .style(Style::default().bg(state.theme.panel_bg).fg(state.theme.fg));

    frame.render_widget(Paragraph::new(lines).block(block), area);
}

pub fn render_add_credit_modal(state: &AppState, frame: &mut Frame) {
    let area = centered_rect(64, 42, frame.area());
    frame.render_widget(Clear, area);

    let m = &state.add_credit_modal;
    let f_style = |idx: usize| {
        if m.active_field == idx {
            Style::default()
                .fg(state.theme.accent)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(state.theme.fg)
        }
    };

    let lines = vec![
        Line::from(vec![
            Span::styled(
                format!("{:<14}: ", state.i18n.t("study.modal_preset")),
                f_style(0),
            ),
            Span::styled(format!("< {} >", m.preset_label(&state.i18n)), f_style(0)),
        ]),
        Line::from(vec![
            Span::styled(
                format!("{:<14}: ", state.i18n.t("study.modal_credit_title")),
                f_style(1),
            ),
            Span::raw(&m.title),
        ]),
        Line::from(vec![
            Span::styled(
                format!("{:<14}: ", state.i18n.t("study.modal_ects")),
                f_style(2),
            ),
            Span::raw(&m.ects_buf),
        ]),
        Line::from(vec![
            Span::styled(
                format!("{:<14}: ", state.i18n.t("study.modal_category")),
                f_style(3),
            ),
            Span::styled(format!("< {} >", m.current_category()), f_style(3)),
        ]),
        Line::raw(""),
        Line::styled(
            state.i18n.t("common.confirm_hint"),
            Style::default().fg(state.theme.muted),
        ),
    ];

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(state.theme.border_focused))
        .title(format!(" {} ", state.i18n.t("study.modal_title")))
        .style(Style::default().bg(state.theme.panel_bg).fg(state.theme.fg));

    frame.render_widget(Paragraph::new(lines).block(block), area);
}

pub fn render_semester_select_modal(state: &AppState, frame: &mut Frame) {
    let area = centered_rect(64, 66, frame.area());
    frame.render_widget(Clear, area);

    let outer = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(state.theme.border_focused))
        .title(format!(
            " {} ",
            state.i18n.t("timetable.select_semester_title")
        ))
        .style(Style::default().bg(state.theme.panel_bg).fg(state.theme.fg));

    let inner = outer.inner(area);
    frame.render_widget(outer, area);

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(4),
            Constraint::Length(1),
        ])
        .split(inner);

    let input_line = Line::from(vec![
        Span::styled(
            state.i18n.t("timetable.select_semester_prompt"),
            Style::default()
                .fg(state.theme.accent)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(&state.semester_selector.query),
        Span::styled("_", Style::default().fg(state.theme.accent)),
    ]);
    let input_box = Paragraph::new(input_line).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(state.theme.border)),
    );
    frame.render_widget(input_box, chunks[0]);

    let options = state.filtered_semester_options();
    let list_items: Vec<ListItem> = options
        .iter()
        .map(|opt| {
            let is_active = match (&state.timetable_source, opt) {
                (TimetableSource::Prototype, SemesterOption::Prototype) => true,
                (
                    TimetableSource::Semester { id: None, .. },
                    SemesterOption::CurrentSemester(_),
                ) => true,
                (
                    TimetableSource::Semester { id: Some(a), .. },
                    SemesterOption::PastSemester { id: b, .. },
                ) => a == b,
                _ => false,
            };
            let marker = if is_active { "* " } else { "  " };
            let text = match opt {
                SemesterOption::Prototype => {
                    format!("{marker}{}", state.i18n.t("timetable.prototype_mode"))
                }
                SemesterOption::CurrentSemester(name_opt) => {
                    let suffix = name_opt
                        .as_deref()
                        .map(|s| format!(" ({s})"))
                        .unwrap_or_default();
                    format!(
                        "{marker}{}{suffix}",
                        state.i18n.t("timetable.current_semester_option")
                    )
                }
                SemesterOption::PastSemester {
                    id,
                    name,
                    cached_ects,
                    cached_courses,
                } => {
                    let meta = match (cached_ects, cached_courses) {
                        (Some(e), Some(c)) => format!(" · {e} ECTS ({c})"),
                        (None, Some(c)) if *c > 0 => format!(" · {c}"),
                        _ => String::new(),
                    };
                    format!("{marker}#{id:<4} {name}{meta}")
                }
                SemesterOption::CustomId(id) => {
                    format!(
                        "{marker}{}",
                        state.i18n.tf(
                            "timetable.custom_semester_option",
                            &[("id", &id.to_string())]
                        )
                    )
                }
            };
            let style = if is_active {
                Style::default()
                    .fg(state.theme.accent)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(state.theme.fg)
            };
            ListItem::new(text).style(style)
        })
        .collect();

    let mut list_state = ListState::default();
    if !options.is_empty() {
        list_state.select(Some(state.semester_selector.cursor.min(options.len() - 1)));
    }

    let list = List::new(list_items)
        .highlight_style(
            Style::default()
                .bg(state.theme.selection_bg)
                .fg(state.theme.selection_fg)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol(state.icons.arrow_right);
    frame.render_stateful_widget(list, chunks[1], &mut list_state);

    let hints = Paragraph::new(Line::styled(
        state.i18n.t("timetable.select_semester_hints"),
        Style::default().fg(state.theme.muted),
    ));
    frame.render_widget(hints, chunks[2]);
}

pub fn render_study_detail_modal(state: &AppState, frame: &mut Frame) {
    let area = centered_rect(76, 76, frame.area());
    frame.render_widget(Clear, area);

    let title_key = match state.study_focus {
        StudyPlanFocus::Requirements => "study.detail_req_title",
        StudyPlanFocus::Courses => "study.detail_course_title",
    };

    let outer = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(state.theme.border_focused))
        .title(format!(" {} ", state.i18n.t(title_key)))
        .style(Style::default().bg(state.theme.panel_bg).fg(state.theme.fg));

    let inner = outer.inner(area);
    frame.render_widget(outer, area);

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(4), Constraint::Length(1)])
        .split(inner);

    let eval = &state.study_evaluation;
    let mut lines: Vec<Line<'static>> = Vec::new();

    match state.study_focus {
        StudyPlanFocus::Requirements => {
            if let Some(req) = eval.requirements.get(state.study_req_cursor) {
                let (st_text, st_color) = match req.status {
                    RequirementStatus::Met => {
                        (state.i18n.t("study.status_met"), state.theme.success)
                    }
                    RequirementStatus::MetWithPlanned => {
                        (state.i18n.t("study.status_planned"), state.theme.enqueued)
                    }
                    RequirementStatus::Unmet => {
                        (state.i18n.t("study.status_unmet"), state.theme.error)
                    }
                    RequirementStatus::ExternalPending => {
                        (state.i18n.t("study.status_external"), state.theme.muted)
                    }
                };

                lines.push(Line::from(vec![
                    Span::styled(
                        format!("[{st_text}] "),
                        Style::default().fg(st_color).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        state.i18n.t(&req.label_key).to_string(),
                        Style::default()
                            .fg(state.theme.accent)
                            .add_modifier(Modifier::BOLD),
                    ),
                ]));

                let unit_label = match req.unit {
                    RequirementUnit::Ects => state.i18n.t("common.ects"),
                    RequirementUnit::Courses | RequirementUnit::Bool => "",
                };
                let progress = if req.planned_value != req.current_value {
                    format!(
                        "{} (planned {}) / {} {}",
                        req.current_value, req.planned_value, req.target_value, unit_label
                    )
                } else {
                    format!(
                        "{} / {} {}",
                        req.current_value, req.target_value, unit_label
                    )
                };
                lines.push(Line::styled(
                    format!(
                        "{}: {}",
                        state.i18n.t("study.col_progress"),
                        progress.trim()
                    ),
                    Style::default().fg(state.theme.fg),
                ));

                if let Some(note) = &req.note {
                    lines.push(Line::styled(
                        note.clone(),
                        Style::default().fg(state.theme.muted),
                    ));
                }

                lines.push(Line::raw(""));
                lines.push(Line::styled(
                    state.i18n.tf(
                        "study.detail_matched_courses",
                        &[("count", &req.matched_courses.len().to_string())],
                    ),
                    Style::default()
                        .fg(state.theme.accent)
                        .add_modifier(Modifier::BOLD),
                ));

                if req.matched_courses.is_empty() {
                    let msg_key = if req.status == RequirementStatus::ExternalPending {
                        "study.detail_external_hint"
                    } else {
                        "study.detail_none_matched"
                    };
                    lines.push(Line::styled(
                        format!("  {}", state.i18n.t(msg_key)),
                        Style::default().fg(state.theme.muted),
                    ));
                } else {
                    for name in &req.matched_courses {
                        let matched_item: Option<&StudyCourseItem> = eval
                            .courses
                            .iter()
                            .filter(|c| c.name == *name)
                            .find(|c| !c.excluded && !c.deduplicated_duplicate)
                            .or_else(|| eval.courses.iter().find(|c| c.name == *name));
                        if let Some(item) = matched_item {
                            let ects = if item.ects_known {
                                format!("{} ECTS", item.ects)
                            } else {
                                "? ECTS".to_string()
                            };
                            let mut tags: Vec<&str> =
                                item.thematic_tags.iter().map(|t| t.code()).collect();
                            for st in &item.specialty_tags {
                                tags.push(st.code());
                            }
                            if item.is_team_work {
                                tags.push("PZ");
                            }
                            if item.is_english {
                                tags.push("EN");
                            }
                            let tags_suffix = if tags.is_empty() {
                                String::new()
                            } else {
                                format!(" [{}]", tags.join(", "))
                            };
                            let sem_suffix = item
                                .semester
                                .as_deref()
                                .map(|s| format!(" · {s}"))
                                .unwrap_or_default();
                            lines.push(Line::from(vec![
                                Span::styled("  • ", Style::default().fg(state.theme.accent)),
                                Span::styled(
                                    item.name.clone(),
                                    Style::default()
                                        .fg(state.theme.fg)
                                        .add_modifier(Modifier::BOLD),
                                ),
                                Span::styled(
                                    format!(
                                        " ({}, {}, {}{}{})",
                                        item.category.short_code(),
                                        ects,
                                        item.source.short_label(),
                                        sem_suffix,
                                        tags_suffix
                                    ),
                                    Style::default().fg(state.theme.muted),
                                ),
                            ]));
                        } else {
                            lines.push(Line::from(vec![
                                Span::styled("  • ", Style::default().fg(state.theme.accent)),
                                Span::raw(name.clone()),
                            ]));
                        }
                    }
                }

                let available = available_courses_for_requirement(
                    req,
                    eval,
                    &state.courses,
                    &state.filters,
                    &state.course_details_by_slug,
                );
                if req.group != RequirementGroup::External || !available.is_empty() {
                    lines.push(Line::raw(""));
                    lines.push(Line::styled(
                        state.i18n.tf(
                            "study.detail_available_courses",
                            &[("count", &available.len().to_string())],
                        ),
                        Style::default()
                            .fg(state.theme.accent)
                            .add_modifier(Modifier::BOLD),
                    ));
                    if available.is_empty() {
                        lines.push(Line::styled(
                            format!("  {}", state.i18n.t("study.detail_none_available")),
                            Style::default().fg(state.theme.muted),
                        ));
                    } else {
                        for cand in &available {
                            let mut meta_parts = vec![cand.category.short_code().to_string()];
                            if let Some(e) = cand.ects {
                                meta_parts.push(format!("{e} ECTS"));
                            }
                            let mut tags: Vec<&str> =
                                cand.thematic_tags.iter().map(|t| t.code()).collect();
                            for st in &cand.specialty_tags {
                                tags.push(st.code());
                            }
                            if cand.is_team_work {
                                tags.push("PZ");
                            }
                            if cand.is_english {
                                tags.push("EN");
                            }
                            let tags_suffix = if tags.is_empty() {
                                String::new()
                            } else {
                                format!(" [{}]", tags.join(", "))
                            };
                            let plus_color = if cand.covers_unmet_tag {
                                state.theme.enqueued
                            } else {
                                state.theme.success
                            };
                            let mut row_spans = vec![
                                Span::styled("  + ", Style::default().fg(plus_color)),
                                Span::styled(
                                    cand.name.clone(),
                                    Style::default().fg(state.theme.fg),
                                ),
                                Span::styled(
                                    format!(" ({})", meta_parts.join(", ")),
                                    Style::default().fg(state.theme.muted),
                                ),
                            ];
                            if !tags_suffix.is_empty() {
                                let tag_color = if cand.covers_unmet_tag {
                                    state.theme.enrolled
                                } else {
                                    state.theme.muted
                                };
                                row_spans.push(Span::styled(
                                    tags_suffix,
                                    Style::default().fg(tag_color),
                                ));
                            }
                            lines.push(Line::from(row_spans));
                        }
                    }
                }
            }
        }
        StudyPlanFocus::Courses => {
            if let Some(course) = eval.courses.get(state.study_course_cursor) {
                lines.push(Line::styled(
                    course.name.clone(),
                    Style::default()
                        .fg(state.theme.accent)
                        .add_modifier(Modifier::BOLD),
                ));
                lines.push(Line::styled(
                    format!("slug: {}", course.slug),
                    Style::default().fg(state.theme.muted),
                ));

                let status_label = if course.excluded {
                    state.i18n.t("study.detail_status_excluded")
                } else if course.deduplicated_duplicate {
                    state.i18n.t("study.detail_status_duplicate")
                } else {
                    state.i18n.t("study.detail_status_active")
                };
                let ects = if course.ects_known {
                    format!("{} ECTS", course.ects)
                } else {
                    "? ECTS".to_string()
                };
                let sem = course.semester.as_deref().unwrap_or("-");
                lines.push(Line::styled(
                    format!(
                        "{status_label} · {} · {} · {} · {sem}",
                        course.source.short_label(),
                        course.category.short_code(),
                        ects,
                    ),
                    Style::default().fg(state.theme.fg),
                ));

                if course.needs_dean_consent {
                    lines.push(Line::styled(
                        format!(
                            "{} {}",
                            state.icons.warning,
                            state.i18n.t("study.detail_dean_consent")
                        ),
                        Style::default().fg(state.theme.warning),
                    ));
                }

                let mut tag_lines: Vec<String> = course
                    .thematic_tags
                    .iter()
                    .map(|t| format!("{} — {}", t.code(), t.label_pl()))
                    .collect();
                for st in &course.specialty_tags {
                    tag_lines.push(format!("{} — {}", st.code(), st.label_pl()));
                }
                if course.is_team_work {
                    tag_lines.push("PZ — Praca zespołowa".to_string());
                }
                if course.is_english {
                    tag_lines.push("EN".to_string());
                }
                if !tag_lines.is_empty() {
                    lines.push(Line::raw(""));
                    lines.push(Line::styled(
                        format!(
                            "{}: {}",
                            state.i18n.t("study.col_tags"),
                            tag_lines.join(" | ")
                        ),
                        Style::default().fg(state.theme.enrolled),
                    ));
                }

                let matched_reqs: Vec<_> = eval
                    .requirements
                    .iter()
                    .filter(|r| r.matched_courses.iter().any(|n| n == &course.name))
                    .collect();
                lines.push(Line::raw(""));
                lines.push(Line::styled(
                    state.i18n.tf(
                        "study.detail_satisfies",
                        &[("count", &matched_reqs.len().to_string())],
                    ),
                    Style::default()
                        .fg(state.theme.accent)
                        .add_modifier(Modifier::BOLD),
                ));
                if matched_reqs.is_empty() {
                    lines.push(Line::styled(
                        format!("  {}", state.i18n.t("study.detail_none_matched")),
                        Style::default().fg(state.theme.muted),
                    ));
                } else {
                    for r in matched_reqs {
                        let st_text = match r.status {
                            RequirementStatus::Met => state.i18n.t("study.status_met"),
                            RequirementStatus::MetWithPlanned => {
                                state.i18n.t("study.status_planned")
                            }
                            RequirementStatus::Unmet => state.i18n.t("study.status_unmet"),
                            RequirementStatus::ExternalPending => {
                                state.i18n.t("study.status_external")
                            }
                        };
                        lines.push(Line::styled(
                            format!("  • [{st_text}] {}", state.i18n.t(&r.label_key)),
                            Style::default().fg(state.theme.fg),
                        ));
                    }
                }

                if let Some(det) = state.course_details_by_slug.get(&course.slug) {
                    let mut meta_lines: Vec<String> = Vec::new();
                    if let Some(ct) = &det.course_type {
                        meta_lines.push(format!("{}: {ct}", state.i18n.t("study.col_category")));
                    }
                    if let Some(lang) = &det.language {
                        meta_lines.push(format!("{}: {lang}", state.i18n.t("courses.language")));
                    }
                    if let Some(owner) = &det.owner {
                        meta_lines.push(format!("{}: {owner}", state.i18n.t("courses.owner")));
                    }
                    if let Some(hours) = &det.hours {
                        meta_lines.push(format!("Hours: {hours}"));
                    }
                    if !det.tags.is_empty() {
                        meta_lines.push(format!(
                            "{}: {}",
                            state.i18n.t("courses.tags"),
                            det.tags.join(", ")
                        ));
                    }
                    if !det.effects.is_empty() {
                        meta_lines.push(format!(
                            "{}: {}",
                            state.i18n.t("courses.effects"),
                            det.effects.join(", ")
                        ));
                    }
                    if !meta_lines.is_empty() {
                        lines.push(Line::raw(""));
                        lines.push(Line::styled(
                            state.i18n.t("study.detail_zapisy_meta").to_string(),
                            Style::default()
                                .fg(state.theme.accent)
                                .add_modifier(Modifier::BOLD),
                        ));
                        for ml in meta_lines {
                            lines.push(Line::styled(
                                format!("  {ml}"),
                                Style::default().fg(state.theme.muted),
                            ));
                        }
                    }
                }
            }
        }
    }

    let body = Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .scroll((state.study_detail_scroll, 0));
    frame.render_widget(body, chunks[0]);

    let hints = Paragraph::new(Line::styled(
        state.i18n.t("study.detail_hints"),
        Style::default().fg(state.theme.muted),
    ));
    frame.render_widget(hints, chunks[1]);
}
