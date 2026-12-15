//! Interactive Ratatui terminal UI with a Vim modal input engine and live async updates.

pub mod app;
pub mod components;
pub mod input;
pub mod views;

use std::io;
use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use crossterm::event::{Event, EventStream};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use futures::StreamExt;
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Constraint, Direction, Layout};
use ratatui::style::Style;
use ratatui::widgets::Block;
use ratatui::Terminal;
use tokio::sync::{mpsc, watch};

use crate::api::export::{groups_to_csv, groups_to_ics};
use crate::api::models::{
    CourseDetail, GroupJson, GroupRoster, NewsItem, Notification, PrototypeAction,
    PrototypeBootstrap, StudentProfile, TimetablePage,
};
use crate::auth::store::PersistedSession;
use crate::cli::commands::AppRuntime;
use crate::config::Config;
use crate::queue::model::QueueEvent;
use crate::queue::StageActionParams;
use crate::storage::db::{ActionLogEntry, QueuedActionRecord, SemesterHistoryRecord, TriggerKind};
use crate::study::{
    load_known_semesters, merge_known_semesters, sync_study_history, EvaluationScope, StudyPlanId,
    SyncHistoryResult,
};
use crate::tui::app::{AppState, Mode, SideEffect, Tab, TimetableSource};
use crate::tui::components::{
    render_add_credit_modal, render_filter_modal, render_footer, render_header, render_help_modal,
    render_login_modal, render_priority_modal, render_roster_modal, render_semester_select_modal,
    render_study_detail_modal,
};
use crate::tui::input::handle_key_event;
use crate::tui::views::{
    courses::render_courses, feed::render_inbox, profile::render_profile, queue::render_queue,
    study_plan::render_study_plan, timetable::render_timetable,
};

pub fn draw(state: &mut AppState, frame: &mut ratatui::Frame) {
    let area = frame.area();
    frame.render_widget(
        Block::default().style(Style::default().bg(state.theme.bg).fg(state.theme.fg)),
        area,
    );

    let main_chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(4),
            Constraint::Min(8),
            Constraint::Length(2),
        ])
        .split(area);

    render_header(state, frame, main_chunks[0]);

    match state.tab {
        Tab::Timetable => render_timetable(state, frame, main_chunks[1]),
        Tab::Courses => render_courses(state, frame, main_chunks[1]),
        Tab::Queue => render_queue(state, frame, main_chunks[1]),
        Tab::Profile => render_profile(state, frame, main_chunks[1]),
        Tab::Inbox => render_inbox(state, frame, main_chunks[1]),
        Tab::StudyPlan => render_study_plan(state, frame, main_chunks[1]),
    }

    render_footer(state, frame, main_chunks[2]);

    match state.mode {
        Mode::Help => render_help_modal(state, frame),
        Mode::Filter => render_filter_modal(state, frame),
        Mode::Priority => render_priority_modal(state, frame),
        Mode::Roster => render_roster_modal(state, frame),
        Mode::Login => render_login_modal(state, frame),
        Mode::AddCredit => render_add_credit_modal(state, frame),
        Mode::SemesterSelect => render_semester_select_modal(state, frame),
        Mode::StudyDetail => render_study_detail_modal(state, frame),
        _ => {}
    }
}

enum AsyncMsg {
    SyncFinished {
        proto: Result<PrototypeBootstrap, String>,
        profile: Option<StudentProfile>,
        timetable: Option<Box<TimetablePage>>,
        notifications: Option<Vec<Notification>>,
        news: Option<Vec<NewsItem>>,
        clock_offset_ms: i64,
    },
    StudyHistorySynced {
        result: Result<SyncHistoryResult, String>,
        history: Vec<SemesterHistoryRecord>,
        details: std::collections::HashMap<String, CourseDetail>,
    },
    DetailsBatchLoaded(Vec<CourseDetail>),
    CourseGroups {
        course_id: i64,
        result: Result<Vec<GroupJson>, String>,
    },
    CourseDetail {
        course_id: i64,
        result: Result<CourseDetail, String>,
    },
    GroupRoster(Result<GroupRoster, String>),
    TimetablePageLoaded {
        requested_id: Option<i64>,
        result: Result<Box<TimetablePage>, String>,
    },
    PollUpdated(Vec<GroupJson>),
    ActionDone {
        message: String,
        is_error: bool,
        refresh_groups: Vec<i64>,
    },
    NotificationsUpdated(Result<Vec<Notification>, String>),
    NewsPage(Result<(Vec<NewsItem>, u32, bool), String>),
    LoginResult(Result<PersistedSession, String>),
    QueueDataRefreshed {
        armed: bool,
        actions: Vec<QueuedActionRecord>,
        logs: Vec<ActionLogEntry>,
    },
}

pub async fn run_tui(rt: AppRuntime) -> anyhow::Result<()> {
    install_panic_hook();

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;
    terminal.clear()?;

    let res = run_tui_loop(&mut terminal, rt).await;

    let _ = disable_raw_mode();
    let _ = execute!(terminal.backend_mut(), LeaveAlternateScreen);
    let _ = terminal.show_cursor();
    res
}

fn install_panic_hook() {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), LeaveAlternateScreen);
        prev(info);
    }));
}

async fn run_tui_loop(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    rt: AppRuntime,
) -> anyhow::Result<()> {
    let rt = Arc::new(rt);
    let saved_sess = rt.auth.store().load_session().ok().flatten();
    let mut state = AppState::new(rt.config.clone(), rt.i18n.clone(), saved_sess);

    // Hydrate from SQLite caches immediately for instant startup.
    if let Ok(courses) = rt.db.load_courses_cache() {
        state.courses = courses;
    }
    if let Ok(Some(filters)) = rt.db.load_filters_cache() {
        state.filters = filters;
    }
    if let Ok(groups) = rt.db.load_groups_cache() {
        state.groups_by_id = groups;
        for (&gid, g) in &state.groups_by_id {
            if let Some(slug) = g.course.slug() {
                if let Some(c) = state
                    .courses
                    .iter()
                    .find(|c| c.slug.as_deref() == Some(slug) || c.name == g.course.name)
                {
                    state.groups_by_course.entry(c.id).or_default().push(gid);
                }
            }
        }
    }
    if let Ok(Some(prof)) = rt.db.load_profile_cache() {
        state.profile = Some(prof);
    }
    if let Ok(details) = rt.db.load_all_course_details() {
        state.course_details_by_slug = details;
    }
    if let Ok(hist) = rt.db.load_semester_history() {
        state.semester_history = hist;
    }
    state.available_semesters = load_known_semesters(&rt.db);
    if let Ok(credits) = rt.db.list_manual_credits() {
        state.manual_credits = credits;
    }
    if let Ok(ov) = rt.db.list_course_overrides() {
        state.course_overrides = ov;
    }
    if let Ok(Some(p)) = rt.db.get_kv("study_plan_id") {
        state.study_plan_override = StudyPlanId::parse(&p);
    }
    if let Ok(Some(s)) = rt.db.get_kv("study_scope") {
        if let Some(sc) = EvaluationScope::parse(&s) {
            state.study_scope = sc;
        }
    }
    if !rt.paths.config_file.exists() {
        if let Ok(Some(theme_name)) = rt.db.get_kv("ui_theme") {
            if let Some(canonical) = crate::config::theme::Theme::find_preset(&theme_name) {
                state.config.ui.theme = canonical.to_string();
                state.theme = state.config.build_theme();
            }
        }
        if let Ok(Some(lang)) = rt.db.get_kv("ui_language") {
            if let Some(l) = crate::i18n::Locale::parse(&lang) {
                state.config.general.language = l.as_code().to_string();
                state.i18n.set_locale(l);
            }
        }
    }
    state.queue_armed = rt.queue.is_armed();
    state.queued_actions = rt.queue.list_actions().unwrap_or_default();
    state.action_logs = rt.queue.list_logs(30).unwrap_or_default();
    state.recompute_course_filter();
    state.recompute_validation();

    let (tx, mut rx) = mpsc::unbounded_channel::<AsyncMsg>();
    let (shutdown_tx, shutdown_rx) = watch::channel(false);

    // Start background automation queue scheduler.
    let queue_clone = rt.queue.clone();
    tokio::spawn(async move {
        queue_clone.run_scheduler(shutdown_rx, false).await;
    });

    // Subscribe to queue events to refresh local table/logs live.
    let mut queue_events = rt.queue.subscribe();
    let tx_q = tx.clone();
    let rt_q = rt.clone();
    tokio::spawn(async move {
        while let Ok(ev) = queue_events.recv().await {
            let armed = rt_q.queue.is_armed();
            let actions = rt_q.queue.list_actions().unwrap_or_default();
            let logs = rt_q.queue.list_logs(30).unwrap_or_default();
            let _ = tx_q.send(AsyncMsg::QueueDataRefreshed {
                armed,
                actions,
                logs,
            });
            if let QueueEvent::ActionSucceeded { group_id, .. } = ev {
                if let Ok(updated) = rt_q.client.update_groups(&[group_id]).await {
                    let _ = rt_q.db.upsert_groups_cache(None, &updated);
                    let _ = tx_q.send(AsyncMsg::PollUpdated(updated));
                }
            }
        }
    });

    // Initial sync or login prompt.
    if state.session.is_some() {
        spawn_side_effect(SideEffect::SyncAll, rt.clone(), &mut state, tx.clone());
    } else {
        state.mode = Mode::Login;
        state.set_toast(state.i18n.t_owned("auth.auth_required"), false);
    }

    let mut term_events = EventStream::new();
    let mut ui_tick = tokio::time::interval(Duration::from_millis(250));
    let mut bg_poll = tokio::time::interval(Duration::from_secs(
        rt.config.general.poll_interval_secs.max(15),
    ));

    loop {
        state.now_utc = Utc::now();
        terminal.draw(|frame| draw(&mut state, frame))?;
        if state.should_quit {
            break;
        }

        tokio::select! {
            _ = ui_tick.tick() => {}
            _ = bg_poll.tick() => {
                if state.session.is_some() && !state.groups_by_id.is_empty() {
                    let ids: Vec<i64> = state.groups_by_id.keys().copied().take(80).collect();
                    let rt_c = rt.clone();
                    let tx_c = tx.clone();
                    tokio::spawn(async move {
                        if let Ok(updated) = rt_c.client.update_groups(&ids).await {
                            let _ = rt_c.db.upsert_groups_cache(None, &updated);
                            let _ = tx_c.send(AsyncMsg::PollUpdated(updated));
                        }
                    });
                }
            }
            Some(Ok(ev)) = term_events.next() => {
                if let Event::Key(key) = ev {
                    let effects = handle_key_event(&mut state, key);
                    for eff in effects {
                        spawn_side_effect(eff, rt.clone(), &mut state, tx.clone());
                    }
                }
            }
            Some(msg) = rx.recv() => {
                let followups = handle_async_msg(&mut state, &rt, msg);
                for eff in followups {
                    spawn_side_effect(eff, rt.clone(), &mut state, tx.clone());
                }
            }
        }
    }

    let _ = shutdown_tx.send(true);
    Ok(())
}

fn handle_async_msg(state: &mut AppState, rt: &AppRuntime, msg: AsyncMsg) -> Vec<SideEffect> {
    let mut followups = Vec::new();
    match msg {
        AsyncMsg::SyncFinished {
            proto,
            profile,
            timetable,
            notifications,
            news,
            clock_offset_ms,
        } => {
            state.is_syncing = false;
            state.clock_offset_ms = clock_offset_ms;
            match proto {
                Ok(p) => {
                    let _ = rt.db.save_courses_cache(&p.courses);
                    let _ = rt.db.save_filters_cache(&p.filters);
                    let _ = rt.db.upsert_groups_cache(None, &p.groups);
                    state.courses = p.courses;
                    state.filters = p.filters;
                    state.ingest_groups(None, p.groups);
                    state.recompute_course_filter();
                }
                Err(err) => {
                    state.set_toast(err, true);
                }
            }
            if let Some(mut prof) = profile {
                if let Some(ref tt) = timetable {
                    if prof.current_semester_ects.is_none() {
                        prof.current_semester_ects = tt.total_ects;
                    }
                }
                let _ = rt.db.save_profile_cache(&prof);
                state.profile = Some(prof);
            }
            if let Some(tt) = timetable {
                let sem_name = tt
                    .current_semester
                    .clone()
                    .or_else(|| {
                        state
                            .profile
                            .as_ref()
                            .and_then(|p| p.current_semester.clone())
                    })
                    .unwrap_or_else(|| "Current".to_string());
                let matched_id = tt
                    .semesters
                    .iter()
                    .find(|s| {
                        crate::study::classifier::normalize_polish(&s.name)
                            == crate::study::classifier::normalize_polish(&sem_name)
                    })
                    .map(|s| s.id)
                    .unwrap_or(0);
                let has_entries = !tt.courses.is_empty() || !tt.groups.is_empty();
                let rec = SemesterHistoryRecord {
                    semester_id: matched_id,
                    semester_name: sem_name.clone(),
                    total_ects: tt.total_ects,
                    courses: tt.courses,
                };
                let _ = rt.db.save_semester_history(&rec);
                if let Ok(hist) = rt.db.load_semester_history() {
                    state.semester_history = hist;
                }
                if matched_id > 0 && has_entries {
                    state.available_semesters = merge_known_semesters(
                        &rt.db,
                        &[crate::api::models::SemesterRef {
                            id: matched_id,
                            name: sem_name,
                        }],
                    );
                } else {
                    state.available_semesters = load_known_semesters(&rt.db);
                }
                let has_unchecked_visible = tt.semesters.iter().any(|s| {
                    s.id > 0 && !state.semester_history.iter().any(|h| h.semester_id == s.id)
                });
                if has_unchecked_visible {
                    followups.push(SideEffect::SyncStudyHistory {
                        all_semesters: false,
                        force: false,
                    });
                }
            }
            if let Some(notifs) = notifications {
                state.notifications = notifs;
            }
            if let Some(n) = news {
                state.news = n;
            }
            // Fetch missing CourseDetail for active enrolled/enqueued/pinned courses so prototype ECTS & tags populate.
            let mut missing_slugs: Vec<String> = Vec::new();
            for g in state.groups_by_id.values() {
                if g.is_enrolled || g.is_enqueued || g.is_pinned {
                    if let Some(slug) = g.course.slug() {
                        if !state.course_details_by_slug.contains_key(slug)
                            && !missing_slugs.iter().any(|s| s == slug)
                        {
                            missing_slugs.push(slug.to_string());
                        }
                    }
                }
            }
            if !missing_slugs.is_empty() {
                followups.push(SideEffect::FetchMissingActiveDetails(missing_slugs));
            }
            state.recompute_validation();
        }
        AsyncMsg::StudyHistorySynced {
            result,
            history,
            details,
        } => {
            state.is_syncing = false;
            match result {
                Ok(res) => {
                    state.semester_history = history;
                    state.course_details_by_slug.extend(details);
                    state.available_semesters = res.known_semesters.clone();
                    state.recompute_study_evaluation();
                    let toast_msg = if res.semesters_failed > 0 {
                        state.i18n.tf(
                            "study.sync_done_with_failures",
                            &[
                                ("semesters", &res.semesters_checked.to_string()),
                                ("enriched", &res.courses_enriched.to_string()),
                                ("total", &res.total_courses.to_string()),
                                ("failed", &res.semesters_failed.to_string()),
                            ],
                        )
                    } else {
                        state.i18n.tf(
                            "study.sync_done",
                            &[
                                ("semesters", &res.semesters_checked.to_string()),
                                ("enriched", &res.courses_enriched.to_string()),
                                ("total", &res.total_courses.to_string()),
                            ],
                        )
                    };
                    state.set_toast(toast_msg, res.semesters_failed > 0);
                }
                Err(err) => state.set_toast(err, true),
            }
        }
        AsyncMsg::DetailsBatchLoaded(details) => {
            for detail in details {
                if let Some(pts) = detail.points {
                    for c in &mut state.courses {
                        if c.slug.as_deref() == Some(detail.slug.as_str()) || c.name == detail.name
                        {
                            c.points = Some(pts);
                            c.slug = Some(detail.slug.clone());
                            let _ =
                                rt.db
                                    .update_course_metadata(c.id, Some(pts), Some(&detail.slug));
                        }
                    }
                }
                let _ = rt.db.save_course_detail(&detail);
                state
                    .course_details_by_slug
                    .insert(detail.slug.clone(), detail);
            }
            state.recompute_validation();
        }
        AsyncMsg::CourseGroups { course_id, result } => match result {
            Ok(groups) => {
                let _ = rt.db.upsert_groups_cache(Some(course_id), &groups);
                if let Some(slug) = groups
                    .first()
                    .and_then(|g| g.course.slug())
                    .map(ToString::to_string)
                {
                    if let Some(c) = state.courses.iter_mut().find(|c| c.id == course_id) {
                        c.slug = Some(slug.clone());
                    }
                    let _ = rt.db.update_course_metadata(course_id, None, Some(&slug));
                }
                state.ingest_groups(Some(course_id), groups);
            }
            Err(err) => state.set_toast(err, true),
        },
        AsyncMsg::CourseDetail { course_id, result } => match result {
            Ok(detail) => {
                if let Some(pts) = detail.points {
                    if let Some(c) = state.courses.iter_mut().find(|c| c.id == course_id) {
                        c.points = Some(pts);
                    }
                    let _ = rt
                        .db
                        .update_course_metadata(course_id, Some(pts), Some(&detail.slug));
                }
                for ge in &detail.groups_extra {
                    if let Some(g) = state.groups_by_id.get_mut(&ge.group_id) {
                        g.num_enqueued = Some(ge.num_enqueued);
                        g.priority = ge.priority;
                    }
                }
                let _ = rt.db.save_course_detail(&detail);
                state
                    .course_details_by_slug
                    .insert(detail.slug.clone(), detail);
                state.recompute_validation();
            }
            Err(err) => state.set_toast(err, true),
        },
        AsyncMsg::GroupRoster(res) => match res {
            Ok(roster) => {
                state.roster_modal = Some(roster);
                state.roster_scroll = 0;
                state.mode = Mode::Roster;
            }
            Err(err) => state.set_toast(err, true),
        },
        AsyncMsg::TimetablePageLoaded {
            requested_id,
            result,
        } => match result {
            Ok(page) => {
                let page = *page;
                let sem_name = page
                    .current_semester
                    .clone()
                    .or_else(|| {
                        requested_id.and_then(|id| {
                            page.semesters
                                .iter()
                                .find(|s| s.id == id)
                                .map(|s| s.name.clone())
                        })
                    })
                    .unwrap_or_else(|| {
                        requested_id
                            .map(|id| format!("Semester #{id}"))
                            .unwrap_or_else(|| "-".to_string())
                    });
                let resolved_id = requested_id.or_else(|| {
                    page.semesters
                        .iter()
                        .find(|s| {
                            crate::study::classifier::normalize_polish(&s.name)
                                == crate::study::classifier::normalize_polish(&sem_name)
                        })
                        .map(|s| s.id)
                });

                let mut incoming_sems = Vec::new();
                if let Some(id) = resolved_id {
                    let has_entries = !page.courses.is_empty() || !page.groups.is_empty();
                    let rec = SemesterHistoryRecord {
                        semester_id: id,
                        semester_name: sem_name.clone(),
                        total_ects: page.total_ects,
                        courses: page.courses,
                    };
                    let _ = rt.db.save_semester_history(&rec);
                    if let Ok(hist) = rt.db.load_semester_history() {
                        state.semester_history = hist;
                    }
                    if has_entries {
                        incoming_sems.push(crate::api::models::SemesterRef {
                            id,
                            name: sem_name.clone(),
                        });
                    }
                }
                state.available_semesters = merge_known_semesters(&rt.db, &incoming_sems);
                state.viewed_semester_groups = page.groups;
                state.viewed_semester_total_ects = page.total_ects;
                state.timetable_source = TimetableSource::Semester {
                    id: resolved_id,
                    name: sem_name,
                };
                state.timetable_cursor = 0;
                state.recompute_study_evaluation();
            }
            Err(err) => state.set_toast(err, true),
        },
        AsyncMsg::PollUpdated(groups) => {
            state.ingest_groups(None, groups);
        }
        AsyncMsg::ActionDone {
            message,
            is_error,
            refresh_groups,
        } => {
            state.set_toast(message, is_error);
            if !refresh_groups.is_empty() {
                // Optimistically trigger validation refresh; background sync handles server state.
                state.recompute_validation();
            }
        }
        AsyncMsg::NotificationsUpdated(res) => match res {
            Ok(list) => state.notifications = list,
            Err(err) => state.set_toast(err, true),
        },
        AsyncMsg::NewsPage(res) => match res {
            Ok((items, page, has_next)) => {
                state.news = items;
                state.news_page = page;
                state.news_has_next = has_next;
            }
            Err(err) => state.set_toast(err, true),
        },
        AsyncMsg::LoginResult(res) => match res {
            Ok(sess) => {
                let user = sess.username.clone().unwrap_or_else(|| "?".into());
                state.session = Some(sess);
                state.mode = Mode::Normal;
                state.login_modal.error = None;
                state.set_toast(
                    state.i18n.tf("auth.login_success", &[("user", &user)]),
                    false,
                );
            }
            Err(err) => {
                state.login_modal.error = Some(err.clone());
                state.set_toast(err, true);
            }
        },
        AsyncMsg::QueueDataRefreshed {
            armed,
            actions,
            logs,
        } => {
            state.queue_armed = armed;
            state.queued_actions = actions;
            state.action_logs = logs;
            state.recompute_validation();
        }
    }
    followups
}

fn spawn_side_effect(
    eff: SideEffect,
    rt: Arc<AppRuntime>,
    state: &mut AppState,
    tx: mpsc::UnboundedSender<AsyncMsg>,
) {
    match eff {
        SideEffect::Quit => {}
        SideEffect::SyncAll => {
            state.is_syncing = true;
            tokio::spawn(async move {
                let proto = rt.client.fetch_prototype().await.map_err(|e| e.to_string());
                let profile = rt.client.fetch_profile().await.ok();
                let timetable = rt.client.fetch_timetable(None).await.ok().map(Box::new);
                let notifications = rt.client.fetch_notifications().await.ok();
                let news = rt.client.fetch_news(1, None).await.ok().map(|p| p.items);
                let _ = tx.send(AsyncMsg::SyncFinished {
                    proto,
                    profile,
                    timetable,
                    notifications,
                    news,
                    clock_offset_ms: rt.client.clock_offset_ms(),
                });
            });
        }
        SideEffect::FetchCourseGroups(course_id) => {
            tokio::spawn(async move {
                let result = rt
                    .client
                    .fetch_course_groups(course_id)
                    .await
                    .map_err(|e| e.to_string());
                let _ = tx.send(AsyncMsg::CourseGroups { course_id, result });
            });
        }
        SideEffect::FetchCourseDetail { course_id, slug } => {
            tokio::spawn(async move {
                let result = rt
                    .client
                    .fetch_course_detail(&slug)
                    .await
                    .map_err(|e| e.to_string());
                let _ = tx.send(AsyncMsg::CourseDetail { course_id, result });
            });
        }
        SideEffect::FetchGroupRoster(group_id) => {
            tokio::spawn(async move {
                let result = rt
                    .client
                    .fetch_group_roster(group_id)
                    .await
                    .map_err(|e| e.to_string());
                let _ = tx.send(AsyncMsg::GroupRoster(result));
            });
        }
        SideEffect::FetchTimetable(sem_id) => {
            tokio::spawn(async move {
                let result = rt
                    .client
                    .fetch_timetable(sem_id)
                    .await
                    .map(Box::new)
                    .map_err(|e| e.to_string());
                let _ = tx.send(AsyncMsg::TimetablePageLoaded {
                    requested_id: sem_id,
                    result,
                });
            });
        }
        SideEffect::PrototypeAction { group_id, action } => {
            let ok_msg = match action {
                PrototypeAction::Enqueue => state
                    .i18n
                    .tf("cli.enqueued_ok", &[("id", &group_id.to_string())]),
                PrototypeAction::Dequeue => state
                    .i18n
                    .tf("cli.dequeued_ok", &[("id", &group_id.to_string())]),
                PrototypeAction::Pin => state
                    .i18n
                    .tf("cli.pinned_ok", &[("id", &group_id.to_string())]),
                PrototypeAction::Unpin => state
                    .i18n
                    .tf("cli.unpinned_ok", &[("id", &group_id.to_string())]),
            };
            tokio::spawn(async move {
                match rt.client.prototype_action(group_id, action).await {
                    Ok(()) => {
                        if let Ok(updated) = rt.client.update_groups(&[group_id]).await {
                            let _ = rt.db.upsert_groups_cache(None, &updated);
                            let _ = tx.send(AsyncMsg::PollUpdated(updated));
                        }
                        let _ = tx.send(AsyncMsg::ActionDone {
                            message: ok_msg,
                            is_error: false,
                            refresh_groups: vec![group_id],
                        });
                    }
                    Err(err) => {
                        let _ = tx.send(AsyncMsg::ActionDone {
                            message: err.to_string(),
                            is_error: true,
                            refresh_groups: Vec::new(),
                        });
                    }
                }
            });
        }
        SideEffect::SetPriority { group_id, priority } => {
            let msg = state.i18n.tf(
                "cli.priority_ok",
                &[
                    ("id", &group_id.to_string()),
                    ("prio", &priority.to_string()),
                ],
            );
            tokio::spawn(async move {
                match rt.client.set_queue_priority(group_id, priority).await {
                    Ok(()) => {
                        let _ = tx.send(AsyncMsg::ActionDone {
                            message: msg,
                            is_error: false,
                            refresh_groups: vec![group_id],
                        });
                    }
                    Err(err) => {
                        let _ = tx.send(AsyncMsg::ActionDone {
                            message: err.to_string(),
                            is_error: true,
                            refresh_groups: Vec::new(),
                        });
                    }
                }
            });
        }
        SideEffect::StageQueue {
            action_type,
            group_id,
            course_id,
            priority,
        } => {
            let group = state.groups_by_id.get(&group_id);
            match rt.queue.stage_action(StageActionParams {
                action_type,
                group,
                group_id,
                course_id,
                priority,
                trigger: TriggerKind::AutoOpeningTime,
                chain_id: None,
            }) {
                Ok(_) => {
                    state.queued_actions = rt.queue.list_actions().unwrap_or_default();
                    state.action_logs = rt.queue.list_logs(30).unwrap_or_default();
                    state.recompute_validation();
                    state.set_toast(
                        state.i18n.tf(
                            "queue.staged_toast",
                            &[
                                ("action", action_type.as_str()),
                                ("id", &group_id.to_string()),
                                ("prio", &priority.to_string()),
                            ],
                        ),
                        false,
                    );
                }
                Err(err) => state.set_toast(err.to_string(), true),
            }
        }
        SideEffect::StageChain { group_ids } => {
            match rt.queue.stage_preference_chain(
                &group_ids,
                &state.groups_by_id,
                TriggerKind::AutoOpeningTime,
            ) {
                Ok(ids) => {
                    state.queued_actions = rt.queue.list_actions().unwrap_or_default();
                    state.action_logs = rt.queue.list_logs(30).unwrap_or_default();
                    state.recompute_validation();
                    state.set_toast(
                        state
                            .i18n
                            .tf("queue.chain_toast", &[("count", &ids.len().to_string())]),
                        false,
                    );
                }
                Err(err) => state.set_toast(err.to_string(), true),
            }
        }
        SideEffect::RemoveQueueAction(action_id) => {
            if rt.queue.remove_action(action_id).unwrap_or(false) {
                state.queued_actions = rt.queue.list_actions().unwrap_or_default();
                state.recompute_validation();
                state.set_toast(
                    state
                        .i18n
                        .tf("queue.removed_toast", &[("id", &action_id.to_string())]),
                    false,
                );
            }
        }
        SideEffect::SetLocalQueuePriority {
            action_id,
            priority,
        } => {
            if let Err(err) = rt.queue.set_action_priority(action_id, priority) {
                state.set_toast(err.to_string(), true);
            } else {
                state.queued_actions = rt.queue.list_actions().unwrap_or_default();
            }
        }
        SideEffect::ToggleArm => match rt.queue.toggle_arm() {
            Ok(armed) => {
                state.queue_armed = armed;
                state.queued_actions = rt.queue.list_actions().unwrap_or_default();
                let key = if armed {
                    "queue.armed_toast"
                } else {
                    "queue.disarmed_toast"
                };
                state.set_toast(state.i18n.t_owned(key), false);
            }
            Err(err) => state.set_toast(err.to_string(), true),
        },
        SideEffect::ArmQueue => {
            let _ = rt.queue.arm();
            state.queue_armed = true;
            state.queued_actions = rt.queue.list_actions().unwrap_or_default();
            state.set_toast(state.i18n.t_owned("queue.armed_toast"), false);
        }
        SideEffect::DisarmQueue => {
            let _ = rt.queue.disarm();
            state.queue_armed = false;
            state.queued_actions = rt.queue.list_actions().unwrap_or_default();
            state.set_toast(state.i18n.t_owned("queue.disarmed_toast"), false);
        }
        SideEffect::RunValidation => {
            state.recompute_validation();
            let count = state.validation.warnings.len();
            if count == 0 {
                state.set_toast(state.i18n.t_owned("queue.no_warnings"), false);
            } else {
                state.set_toast(
                    state
                        .i18n
                        .tf("queue.warnings_title", &[("count", &count.to_string())]),
                    true,
                );
            }
        }
        SideEffect::DeleteNotification(uuid) => {
            tokio::spawn(async move {
                let res = rt
                    .client
                    .delete_notification(&uuid)
                    .await
                    .map_err(|e| e.to_string());
                let _ = tx.send(AsyncMsg::NotificationsUpdated(res));
            });
        }
        SideEffect::ClearNotifications => {
            tokio::spawn(async move {
                let res = rt
                    .client
                    .delete_all_notifications()
                    .await
                    .map_err(|e| e.to_string());
                let _ = tx.send(AsyncMsg::NotificationsUpdated(res));
            });
        }
        SideEffect::FetchNews(page) => {
            tokio::spawn(async move {
                let res = rt
                    .client
                    .fetch_news(page, None)
                    .await
                    .map(|p| (p.items, p.current_page, p.has_next))
                    .map_err(|e| e.to_string());
                let _ = tx.send(AsyncMsg::NewsPage(res));
            });
        }
        SideEffect::Login {
            method,
            username,
            password,
            remember,
        } => {
            let tx_sync = tx.clone();
            let rt_sync = rt.clone();
            tokio::spawn(async move {
                let res = rt
                    .auth
                    .login_with_credentials(method, &username, &password, remember)
                    .await
                    .map_err(|e| e.to_string());
                let ok = res.is_ok();
                let _ = tx.send(AsyncMsg::LoginResult(res));
                if ok {
                    let proto = rt_sync
                        .client
                        .fetch_prototype()
                        .await
                        .map_err(|e| e.to_string());
                    let profile = rt_sync.client.fetch_profile().await.ok();
                    let timetable = rt_sync
                        .client
                        .fetch_timetable(None)
                        .await
                        .ok()
                        .map(Box::new);
                    let notifications = rt_sync.client.fetch_notifications().await.ok();
                    let news = rt_sync
                        .client
                        .fetch_news(1, None)
                        .await
                        .ok()
                        .map(|p| p.items);
                    let _ = tx_sync.send(AsyncMsg::SyncFinished {
                        proto,
                        profile,
                        timetable,
                        notifications,
                        news,
                        clock_offset_ms: rt_sync.client.clock_offset_ms(),
                    });
                }
            });
        }
        SideEffect::ExportIcs(path) => {
            let groups: Vec<GroupJson> = state
                .visible_timetable_groups()
                .into_iter()
                .cloned()
                .collect();
            let content = groups_to_ics(&groups, None);
            match std::fs::write(&path, content) {
                Ok(()) => state.set_toast(
                    state.i18n.tf(
                        "timetable.exported_ics",
                        &[("path", &path.display().to_string())],
                    ),
                    false,
                ),
                Err(err) => state.set_toast(err.to_string(), true),
            }
        }
        SideEffect::ExportCsv(path) => {
            let groups: Vec<GroupJson> = state
                .visible_timetable_groups()
                .into_iter()
                .cloned()
                .collect();
            let content = groups_to_csv(&groups);
            match std::fs::write(&path, content) {
                Ok(()) => state.set_toast(
                    state.i18n.tf(
                        "timetable.exported_csv",
                        &[("path", &path.display().to_string())],
                    ),
                    false,
                ),
                Err(err) => state.set_toast(err.to_string(), true),
            }
        }
        SideEffect::ReloadConfig => {
            if let Ok(new_cfg) = Config::load_or_default(&rt.paths) {
                state.theme = new_cfg.build_theme();
                state.keymap = new_cfg.build_keymap();
                state.icons = crate::config::theme::IconSet::from_mode(new_cfg.ui.icons);
                let locale = crate::i18n::Locale::from_str_or_env(&new_cfg.general.language, None);
                state.i18n.set_locale(locale);
                state.config = new_cfg;
                state.i18n.reload_overrides();
                state.recompute_study_evaluation();
                state.set_toast("Reloaded config.toml", false);
            }
        }
        SideEffect::SyncStudyHistory {
            all_semesters,
            force,
        } => {
            state.is_syncing = true;
            tokio::spawn(async move {
                let res = sync_study_history(&rt.client, &rt.db, all_semesters, force)
                    .await
                    .map_err(|e| e.to_string());
                let history = rt.db.load_semester_history().unwrap_or_default();
                let details = rt.db.load_all_course_details().unwrap_or_default();
                let _ = tx.send(AsyncMsg::StudyHistorySynced {
                    result: res,
                    history,
                    details,
                });
            });
        }
        SideEffect::SaveStudyPlanOverride(plan_opt) => match plan_opt {
            Some(pid) => {
                let _ = rt.db.set_kv("study_plan_id", pid.as_str());
            }
            None => {
                let _ = rt.db.delete_kv("study_plan_id");
            }
        },
        SideEffect::SaveStudyScope(scope) => {
            let _ = rt.db.set_kv("study_scope", scope.as_str());
        }
        SideEffect::AddManualCredit(item) => {
            let title = item.title.clone();
            let ects = item.ects;
            match rt.db.insert_manual_credit(&item) {
                Ok(_) => {
                    state.manual_credits = rt.db.list_manual_credits().unwrap_or_default();
                    state.recompute_study_evaluation();
                    state.set_toast(
                        state.i18n.tf(
                            "study.credit_added_toast",
                            &[("title", &title), ("ects", &ects.to_string())],
                        ),
                        false,
                    );
                }
                Err(err) => state.set_toast(err.to_string(), true),
            }
        }
        SideEffect::DeleteManualCredit(id) => {
            if rt.db.delete_manual_credit(id).unwrap_or(false) {
                state.manual_credits = rt.db.list_manual_credits().unwrap_or_default();
                state.recompute_study_evaluation();
                state.set_toast(
                    state
                        .i18n
                        .tf("study.credit_removed_toast", &[("id", &id.to_string())]),
                    false,
                );
            }
        }
        SideEffect::ToggleCourseExcluded { slug, excluded } => {
            match rt.db.set_course_excluded(&slug, excluded, None) {
                Ok(()) => {
                    state.course_overrides = rt.db.list_course_overrides().unwrap_or_default();
                    state.recompute_study_evaluation();
                    let key = if excluded {
                        "study.course_excluded_toast"
                    } else {
                        "study.course_included_toast"
                    };
                    state.set_toast(state.i18n.tf(key, &[("name", &slug)]), false);
                }
                Err(err) => state.set_toast(err.to_string(), true),
            }
        }
        SideEffect::FetchMissingActiveDetails(slugs) => {
            tokio::spawn(async move {
                let mut loaded = Vec::new();
                for slug in slugs {
                    if let Ok(detail) = rt.client.fetch_course_detail(&slug).await {
                        loaded.push(detail);
                    }
                }
                if !loaded.is_empty() {
                    let _ = tx.send(AsyncMsg::DetailsBatchLoaded(loaded));
                }
            });
        }
        SideEffect::SaveTheme(theme_name) => {
            let mut cfg =
                Config::load_or_default(&rt.paths).unwrap_or_else(|_| state.config.clone());
            cfg.ui.theme = theme_name.clone();
            if let Err(err) = cfg.save(&rt.paths) {
                state.set_toast(err.to_string(), true);
            }
            let _ = rt.db.set_kv("ui_theme", &theme_name);
        }
        SideEffect::SaveLanguage(locale) => {
            let mut cfg =
                Config::load_or_default(&rt.paths).unwrap_or_else(|_| state.config.clone());
            cfg.general.language = locale.as_code().to_string();
            if let Err(err) = cfg.save(&rt.paths) {
                state.set_toast(err.to_string(), true);
            }
            let _ = rt.db.set_kv("ui_language", locale.as_code());
        }
    }
}
