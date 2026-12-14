use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Row, Table, TableState, Wrap};
use ratatui::Frame;

use crate::study::{CourseSource, RequirementStatus, RequirementUnit};
use crate::tui::app::{AppState, StudyPlanFocus};

pub fn render_study_plan(state: &AppState, frame: &mut Frame, area: Rect) {
    let outer = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(6), Constraint::Min(8)])
        .split(area);

    render_summary_banner(state, frame, outer[0]);

    let panes = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(56), Constraint::Percentage(44)])
        .split(outer[1]);

    render_requirements_pane(state, frame, panes[0]);
    render_courses_pane(state, frame, panes[1]);
}

fn render_summary_banner(state: &AppState, frame: &mut Frame, area: Rect) {
    let eval = &state.study_evaluation;
    let plan_name = state.i18n.t(eval.plan_id.i18n_name_key());
    let mode_badge = if eval.auto_detected {
        state.i18n.t("study.auto_badge")
    } else {
        state.i18n.t("study.manual_badge")
    };
    let scope_name = state.i18n.t(eval.scope.i18n_key());

    let total_color = if eval.total_ects_counted >= eval.total_ects_target
        || eval.total_ects_completed_only >= eval.total_ects_target
    {
        state.theme.success
    } else {
        state.theme.accent
    };

    let line1 = Line::from(vec![
        Span::styled(
            format!("{}: {} ", state.i18n.t("study.plan_label"), plan_name),
            Style::default()
                .fg(state.theme.accent)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("[{mode_badge}] "),
            Style::default().fg(state.theme.muted),
        ),
        Span::raw("· "),
        Span::styled(
            format!("[{scope_name}]"),
            Style::default().fg(state.theme.enqueued),
        ),
    ]);

    let total_str = state.i18n.tf(
        "study.total_ects_summary",
        &[
            ("counted", &eval.total_ects_counted.to_string()),
            ("target", &eval.total_ects_target.to_string()),
            ("raw", &eval.total_ects_raw.to_string()),
        ],
    );
    let breakdown_str = state.i18n.tf(
        "study.breakdown_line",
        &[
            ("past", &eval.past_zapisy_ects.to_string()),
            ("enrolled", &eval.current_enrolled_ects.to_string()),
            ("planned", &eval.current_planned_delta_ects.to_string()),
            ("manual", &eval.manual_credits_ects.to_string()),
        ],
    );
    let line2 = Line::from(vec![
        Span::styled(
            total_str,
            Style::default()
                .fg(total_color)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw("  |  "),
        Span::raw(breakdown_str),
    ]);

    let mut line3_spans = vec![Span::styled(
        state.i18n.tf(
            "study.current_sem_ects",
            &[
                ("enrolled", &eval.current_semester.enrolled_ects.to_string()),
                (
                    "planned",
                    &(eval.current_semester.enqueued_ects
                        + eval.current_semester.pinned_ects
                        + eval.current_semester.staged_ects)
                        .to_string(),
                ),
                ("limit", &eval.current_semester.limit.to_string()),
            ],
        ),
        Style::default().fg(
            if eval.current_semester.total_planned_ects > eval.current_semester.limit {
                state.theme.warning
            } else {
                state.theme.fg
            },
        ),
    )];

    if let Some(sp) = &eval.semester_progress {
        let sp_color = if sp.meets_target {
            state.theme.success
        } else if sp.meets_with_deficit {
            state.theme.warning
        } else {
            state.theme.error
        };
        line3_spans.push(Span::raw("  |  "));
        line3_spans.push(Span::styled(
            state.i18n.tf(
                "study.semester_progress_line",
                &[
                    ("sem", &sp.study_semester.to_string()),
                    ("current", &sp.counted_ects_excl_thesis.to_string()),
                    ("target", &sp.target_ects.to_string()),
                    ("min", &sp.min_with_deficit.to_string()),
                ],
            ),
            Style::default().fg(sp_color),
        ));
    } else if let Some(prev) = eval.usos_prev_ects {
        line3_spans.push(Span::raw("  |  "));
        line3_spans.push(Span::styled(
            state
                .i18n
                .tf("study.usos_prev_label", &[("ects", &prev.to_string())]),
            Style::default().fg(state.theme.muted),
        ));
    }
    let line3 = Line::from(line3_spans);

    let exceeded_caps: Vec<String> = eval
        .caps
        .iter()
        .filter(|c| c.exceeded)
        .map(|c| format!("{} {}/{}", c.category.short_code(), c.raw_ects, c.cap))
        .collect();

    let line4 = if let Some(sp) = eval
        .semester_progress
        .as_ref()
        .filter(|s| !s.overdue_mandatory.is_empty())
    {
        Line::styled(
            format!(
                "{} {}",
                state.icons.warning,
                state.i18n.tf(
                    "study.overdue_mandatory",
                    &[("courses", &sp.overdue_mandatory.join(", "))]
                )
            ),
            Style::default().fg(state.theme.error),
        )
    } else if !exceeded_caps.is_empty() {
        Line::styled(
            format!(
                "{} {}",
                state.icons.warning,
                state.i18n.tf(
                    "study.caps_exceeded",
                    &[("details", &exceeded_caps.join(", "))]
                )
            ),
            Style::default().fg(state.theme.warning),
        )
    } else {
        Line::styled(
            state.i18n.t("study.hints"),
            Style::default().fg(state.theme.muted),
        )
    };

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(state.theme.border))
        .title(format!(" {} ", state.i18n.t("study.title")));

    frame.render_widget(
        Paragraph::new(vec![line1, line2, line3, line4]).block(block),
        area,
    );
}

fn render_requirements_pane(state: &AppState, frame: &mut Frame, area: Rect) {
    let eval = &state.study_evaluation;
    let border_color = if state.study_focus == StudyPlanFocus::Requirements {
        state.theme.border_focused
    } else {
        state.theme.border
    };

    let header = Row::new([
        state.i18n.t("study.col_status"),
        state.i18n.t("study.col_requirement"),
        state.i18n.t("study.col_progress"),
        state.i18n.t("study.col_details"),
    ])
    .style(
        Style::default()
            .fg(state.theme.accent)
            .add_modifier(Modifier::BOLD),
    );

    let rows: Vec<Row> = eval
        .requirements
        .iter()
        .map(|r| {
            let (st_text, st_color) = match r.status {
                RequirementStatus::Met => (state.i18n.t("study.status_met"), state.theme.success),
                RequirementStatus::MetWithPlanned => {
                    (state.i18n.t("study.status_planned"), state.theme.enqueued)
                }
                RequirementStatus::Unmet => (state.i18n.t("study.status_unmet"), state.theme.error),
                RequirementStatus::ExternalPending => {
                    (state.i18n.t("study.status_external"), state.theme.muted)
                }
            };
            let label = state.i18n.t(&r.label_key);
            let progress = match r.unit {
                RequirementUnit::Bool => format!("{}/{}", r.planned_value, r.target_value),
                RequirementUnit::Courses => format!("{}/{}", r.planned_value, r.target_value),
                RequirementUnit::Ects => {
                    if r.planned_value != r.current_value {
                        format!(
                            "{}(+{})/{}",
                            r.current_value,
                            r.planned_value - r.current_value,
                            r.target_value
                        )
                    } else {
                        format!("{}/{}", r.current_value, r.target_value)
                    }
                }
            };
            let details = if !r.matched_courses.is_empty() {
                r.matched_courses.join(", ")
            } else {
                r.note.clone().unwrap_or_default()
            };
            Row::new([st_text.to_string(), label.to_string(), progress, details])
                .style(Style::default().fg(st_color))
        })
        .collect();

    let title = state.i18n.tf(
        "study.requirements_title",
        &[
            ("met", &eval.met_count.to_string()),
            ("planned", &eval.planned_met_count.to_string()),
            ("total", &eval.total_requirements_count.to_string()),
        ],
    );

    let table = Table::new(
        rows,
        [
            Constraint::Length(5),
            Constraint::Percentage(42),
            Constraint::Length(13),
            Constraint::Percentage(40),
        ],
    )
    .header(header)
    .block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(border_color))
            .title(format!(" {title} ")),
    )
    .row_highlight_style(
        Style::default()
            .bg(state.theme.selection_bg)
            .fg(state.theme.selection_fg)
            .add_modifier(Modifier::BOLD),
    );

    let mut tstate = TableState::default();
    if !eval.requirements.is_empty() && state.study_focus == StudyPlanFocus::Requirements {
        tstate.select(Some(
            state.study_req_cursor.min(eval.requirements.len() - 1),
        ));
    }
    frame.render_stateful_widget(table, area, &mut tstate);
}

fn render_courses_pane(state: &AppState, frame: &mut Frame, area: Rect) {
    let eval = &state.study_evaluation;
    let border_color = if state.study_focus == StudyPlanFocus::Courses {
        state.theme.border_focused
    } else {
        state.theme.border
    };
    let title = state.i18n.tf(
        "study.courses_title",
        &[("count", &eval.courses.len().to_string())],
    );
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(border_color))
        .title(format!(" {title} "));

    if eval.courses.is_empty() {
        let empty = Paragraph::new(state.i18n.t("study.empty_courses"))
            .block(block)
            .wrap(Wrap { trim: true });
        frame.render_widget(empty, area);
        return;
    }

    let header = Row::new([
        state.i18n.t("study.col_source"),
        state.i18n.t("common.course"),
        state.i18n.t("study.col_category"),
        state.i18n.t("common.ects"),
        state.i18n.t("study.col_tags"),
    ])
    .style(
        Style::default()
            .fg(state.theme.accent)
            .add_modifier(Modifier::BOLD),
    );

    let rows: Vec<Row> = eval
        .courses
        .iter()
        .map(|c| {
            let mut tags: Vec<&str> = c.thematic_tags.iter().map(|t| t.code()).collect();
            for st in &c.specialty_tags {
                tags.push(st.code());
            }
            if c.is_team_work {
                tags.push("PZ");
            }
            if c.is_english {
                tags.push("EN");
            }
            let tags_str = tags.join(",");

            let ects_str = if c.ects_known {
                c.ects.to_string()
            } else {
                "?".to_string()
            };

            let src_label = if c.excluded {
                "EXCL"
            } else if c.deduplicated_duplicate {
                "DUP"
            } else {
                c.source.short_label()
            };

            let style = if c.excluded || c.deduplicated_duplicate {
                Style::default()
                    .fg(state.theme.muted)
                    .add_modifier(Modifier::DIM)
            } else {
                let color = match c.source {
                    CourseSource::PastSemester | CourseSource::CurrentEnrolled => {
                        state.theme.enrolled
                    }
                    CourseSource::CurrentEnqueued | CourseSource::LocalStaged => {
                        state.theme.enqueued
                    }
                    CourseSource::CurrentPinned => state.theme.pinned,
                    CourseSource::ManualCredit(_) => state.theme.accent,
                };
                Style::default().fg(color)
            };

            Row::new([
                src_label.to_string(),
                c.name.clone(),
                c.category.short_code().to_string(),
                ects_str,
                tags_str,
            ])
            .style(style)
        })
        .collect();

    let table = Table::new(
        rows,
        [
            Constraint::Length(5),
            Constraint::Percentage(52),
            Constraint::Length(6),
            Constraint::Length(5),
            Constraint::Percentage(24),
        ],
    )
    .header(header)
    .block(block)
    .row_highlight_style(
        Style::default()
            .bg(state.theme.selection_bg)
            .fg(state.theme.selection_fg)
            .add_modifier(Modifier::BOLD),
    );

    let mut tstate = TableState::default();
    if state.study_focus == StudyPlanFocus::Courses {
        tstate.select(Some(state.study_course_cursor.min(eval.courses.len() - 1)));
    }
    frame.render_stateful_widget(table, area, &mut tstate);
}
