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
    PrototypeBootstrap, StudentProfile,
};
use crate::auth::store::PersistedSession;
use crate::cli::commands::AppRuntime;
use crate::config::Config;
use crate::queue::model::QueueEvent;
use crate::queue::StageActionParams;
use crate::storage::db::{ActionLogEntry, QueuedActionRecord, TriggerKind};
use crate::tui::app::{AppState, Mode, SideEffect, Tab};
use crate::tui::components::{
    render_filter_modal, render_footer, render_header, render_help_modal, render_login_modal,
    render_priority_modal, render_roster_modal,
};
use crate::tui::input::handle_key_event;
use crate::tui::views::{
    courses::render_courses, feed::render_inbox, profile::render_profile, queue::render_queue,
    timetable::render_timetable,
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
    }

    render_footer(state, frame, main_chunks[2]);

    match state.mode {
        Mode::Help => render_help_modal(state, frame),
        Mode::Filter => render_filter_modal(state, frame),
        Mode::Priority => render_priority_modal(state, frame),
        Mode::Roster => render_roster_modal(state, frame),
        Mode::Login => render_login_modal(state, frame),
        _ => {}
    }
}

enum AsyncMsg {
    SyncFinished {
        proto: Result<PrototypeBootstrap, String>,
        profile: Option<StudentProfile>,
        notifications: Option<Vec<Notification>>,
        news: Option<Vec<NewsItem>>,
        clock_offset_ms: i64,
    },
    CourseGroups {
        course_id: i64,
        result: Result<Vec<GroupJson>, String>,
    },
    CourseDetail {
        course_id: i64,
        result: Result<CourseDetail, String>,
    },
    GroupRoster(Result<GroupRoster, String>),
    TimetableGroups(Result<Vec<GroupJson>, String>),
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
                handle_async_msg(&mut state, &rt, msg);
            }
        }
    }

    let _ = shutdown_tx.send(true);
    Ok(())
}

fn handle_async_msg(state: &mut AppState, rt: &AppRuntime, msg: AsyncMsg) {
    match msg {
        AsyncMsg::SyncFinished {
            proto,
            profile,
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
            if let Some(prof) = profile {
                let _ = rt.db.save_profile_cache(&prof);
                state.profile = Some(prof);
            }
            if let Some(notifs) = notifications {
                state.notifications = notifs;
            }
            if let Some(n) = news {
                state.news = n;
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
        AsyncMsg::TimetableGroups(res) => match res {
            Ok(groups) => state.ingest_groups(None, groups),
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
                let notifications = rt.client.fetch_notifications().await.ok();
                let news = rt.client.fetch_news(1, None).await.ok().map(|p| p.items);
                let _ = tx.send(AsyncMsg::SyncFinished {
                    proto,
                    profile,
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
                    .map(|t| t.groups)
                    .map_err(|e| e.to_string());
                let _ = tx.send(AsyncMsg::TimetableGroups(result));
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
                state.config = new_cfg;
                state.i18n.reload_overrides();
                state.set_toast("Reloaded config.toml", false);
            }
        }
    }
}
