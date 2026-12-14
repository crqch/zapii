use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use tokio::sync::{broadcast, watch};
use tokio::time::Instant;
use tracing::{debug, info, warn};

use crate::api::client::{ApiError, ZapisyClient};
use crate::api::models::{PrototypeAction, StudentProfile};
use crate::config::AutomationConfig;
use crate::queue::model::QueueEvent;
use crate::storage::db::{ActionStatus, ActionType, Database, QueuedActionRecord, TriggerKind};

/// Anchors wall-clock UTC to `tokio::time::Instant` so virtual-time tests (`tokio::time::pause()`)
/// advance both `tokio::time::sleep` and `clock.now_utc()` deterministically in lockstep.
#[derive(Debug, Clone)]
pub struct SchedulerClock {
    wall_base: DateTime<Utc>,
    mono_base: Instant,
}

impl SchedulerClock {
    pub fn new(wall_base: DateTime<Utc>) -> Self {
        Self {
            wall_base,
            mono_base: Instant::now(),
        }
    }

    pub fn now_utc(&self, client: &ZapisyClient) -> DateTime<Utc> {
        let elapsed = Instant::now().saturating_duration_since(self.mono_base);
        let base = self.wall_base
            + chrono::Duration::from_std(elapsed).unwrap_or_else(|_| chrono::Duration::zero());
        base + chrono::Duration::milliseconds(client.clock_offset_ms())
    }
}

pub struct QueueScheduler {
    pub client: Arc<ZapisyClient>,
    pub db: Arc<Database>,
    pub cfg: AutomationConfig,
    pub events: broadcast::Sender<QueueEvent>,
    pub arm_tx: watch::Sender<bool>,
    pub clock: SchedulerClock,
}

impl QueueScheduler {
    pub fn new(
        client: Arc<ZapisyClient>,
        db: Arc<Database>,
        cfg: AutomationConfig,
        events: broadcast::Sender<QueueEvent>,
        arm_tx: watch::Sender<bool>,
    ) -> Self {
        Self::with_clock(
            client,
            db,
            cfg,
            events,
            arm_tx,
            SchedulerClock::new(Utc::now()),
        )
    }

    pub fn with_clock(
        client: Arc<ZapisyClient>,
        db: Arc<Database>,
        cfg: AutomationConfig,
        events: broadcast::Sender<QueueEvent>,
        arm_tx: watch::Sender<bool>,
        clock: SchedulerClock,
    ) -> Self {
        Self {
            client,
            db,
            cfg,
            events,
            arm_tx,
            clock,
        }
    }

    pub async fn run(&self, mut shutdown: watch::Receiver<bool>, exit_when_idle: bool) {
        let mut arm_rx = self.arm_tx.subscribe();
        let mut last_when_open_poll: Option<Instant> = None;

        loop {
            if *shutdown.borrow() {
                break;
            }

            let armed = *arm_rx.borrow();
            if !armed {
                if exit_when_idle {
                    break;
                }
                tokio::select! {
                    res = arm_rx.changed() => {
                        if res.is_err() { break; }
                        continue;
                    }
                    _ = shutdown.changed() => {
                        break;
                    }
                }
            }

            // Refresh any AutoOpeningTime items lacking a resolved target time.
            self.resolve_missing_opening_times();

            let actions = match self.db.list_queued_actions() {
                Ok(list) => list,
                Err(err) => {
                    warn!("Failed to list queued actions: {err}");
                    tokio::time::sleep(Duration::from_secs(2)).await;
                    continue;
                }
            };

            let active: Vec<QueuedActionRecord> = actions
                .into_iter()
                .filter(|a| matches!(a.status, ActionStatus::Armed | ActionStatus::Warming))
                .collect();

            if active.is_empty() {
                if exit_when_idle {
                    info!("No armed actions remaining; exiting queue runner");
                    break;
                }
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_secs(2)) => {}
                    res = arm_rx.changed() => {
                        if res.is_err() { break; }
                    }
                    _ = shutdown.changed() => break,
                }
                continue;
            }

            let now_utc = self.clock.now_utc(&self.client);
            let warmup_dur = chrono::Duration::seconds(self.cfg.warmup_secs as i64);
            let fire_offset = chrono::Duration::milliseconds(self.cfg.fire_offset_ms);

            let mut due_actions = Vec::new();
            let mut when_open_ids = Vec::new();
            let mut when_open_actions = Vec::new();
            let mut next_wake: Option<Duration> = None;

            for act in active {
                let target_opt = match &act.trigger {
                    TriggerKind::WhenOpen => None,
                    TriggerKind::AtTime(dt) => act.resolved_target_time.or(Some(*dt)),
                    TriggerKind::AutoOpeningTime => act.resolved_target_time,
                };
                match target_opt {
                    None => {
                        when_open_ids.push(act.group_id);
                        when_open_actions.push(act);
                    }
                    Some(target) => {
                        let fire_at = target + fire_offset;
                        let warm_at = target - warmup_dur;

                        if now_utc >= fire_at {
                            due_actions.push(act);
                        } else {
                            if now_utc >= warm_at && act.status == ActionStatus::Armed {
                                self.perform_warmup(&act).await;
                            }
                            let next_milestone =
                                if act.status == ActionStatus::Armed && warm_at > now_utc {
                                    warm_at
                                } else {
                                    fire_at
                                };
                            if let Ok(wait) = (next_milestone - now_utc).to_std() {
                                next_wake = Some(match next_wake {
                                    Some(prev) => prev.min(wait),
                                    None => wait,
                                });
                            }
                        }
                    }
                }
            }

            for act in due_actions {
                if !*arm_rx.borrow() || *shutdown.borrow() {
                    break;
                }
                self.execute_action(&act).await;
            }

            if !when_open_actions.is_empty() && *arm_rx.borrow() && !*shutdown.borrow() {
                let poll_interval = Duration::from_secs(self.cfg.poll_when_open_secs.max(2));
                let should_poll = last_when_open_poll
                    .map(|t| Instant::now().saturating_duration_since(t) >= poll_interval)
                    .unwrap_or(true);
                if should_poll {
                    last_when_open_poll = Some(Instant::now());
                    self.poll_when_open(&when_open_ids, &when_open_actions)
                        .await;
                }
                let until_next_poll = last_when_open_poll
                    .map(|t| {
                        poll_interval.saturating_sub(Instant::now().saturating_duration_since(t))
                    })
                    .unwrap_or(poll_interval);
                next_wake = Some(match next_wake {
                    Some(prev) => prev.min(until_next_poll),
                    None => until_next_poll,
                });
            }

            let sleep_for = next_wake
                .unwrap_or_else(|| Duration::from_secs(2))
                .min(Duration::from_secs(5));

            tokio::select! {
                _ = tokio::time::sleep(sleep_for) => {}
                res = arm_rx.changed() => {
                    if res.is_err() { break; }
                }
                _ = shutdown.changed() => break,
            }
        }
    }

    fn resolve_missing_opening_times(&self) {
        let Ok(actions) = self.db.list_queued_actions() else {
            return;
        };
        let profile: Option<StudentProfile> = self.db.load_profile_cache().ok().flatten();
        let opening_map = self.db.load_opening_times_cache().unwrap_or_default();

        for act in actions {
            if matches!(act.trigger, TriggerKind::AutoOpeningTime)
                && act.resolved_target_time.is_none()
            {
                let resolved = opening_map
                    .get(&act.group_id)
                    .map(|o| o.opening_time)
                    .or_else(|| {
                        profile
                            .as_ref()
                            .and_then(|p| p.opening_time_for_group(act.group_id))
                    });
                if let Some(dt) = resolved {
                    let _ = self.db.update_action_target_time(act.id, Some(dt));
                }
            }
        }
    }

    async fn perform_warmup(&self, act: &QueuedActionRecord) {
        let _ = self
            .db
            .update_action_status(act.id, ActionStatus::Warming, None, None);
        let _ = self.events.send(QueueEvent::StatusChanged {
            action_id: act.id,
            group_id: act.group_id,
            status: ActionStatus::Warming,
        });

        if self.cfg.clock_sync {
            if let Ok(offset) = self.client.sync_clock().await {
                let _ = self.events.send(QueueEvent::ClockSynced(offset));
                self.log_msg(
                    Some(act.id),
                    "INFO",
                    &format!(
                        "Warmup for group #{}: clock offset {offset}ms",
                        act.group_id
                    ),
                );
            }
        }
        if let Err(err) = self.client.ensure_csrf_token().await {
            self.log_msg(
                Some(act.id),
                "WARN",
                &format!("Warmup CSRF check warning for #{}: {err}", act.group_id),
            );
        }
    }

    async fn poll_when_open(&self, ids: &[i64], actions: &[QueuedActionRecord]) {
        match self.client.update_groups(ids).await {
            Ok(groups) => {
                let _ = self.db.upsert_groups_cache(None, &groups);
                for act in actions {
                    if let Some(g) = groups.iter().find(|g| g.id == act.group_id) {
                        let ready = match act.action_type {
                            ActionType::Enqueue => {
                                g.can_enqueue && !g.is_enrolled && !g.is_enqueued
                            }
                            ActionType::Dequeue => {
                                g.can_dequeue && (g.is_enrolled || g.is_enqueued)
                            }
                        };
                        if ready {
                            self.execute_action(act).await;
                        }
                    }
                }
            }
            Err(err) => {
                debug!("WhenOpen poll error: {err}");
            }
        }
    }

    async fn execute_action(&self, act: &QueuedActionRecord) {
        let _ = self
            .db
            .update_action_status(act.id, ActionStatus::Firing, None, None);
        let _ = self.events.send(QueueEvent::StatusChanged {
            action_id: act.id,
            group_id: act.group_id,
            status: ActionStatus::Firing,
        });

        let proto_action = match act.action_type {
            ActionType::Enqueue => PrototypeAction::Enqueue,
            ActionType::Dequeue => PrototypeAction::Dequeue,
        };

        let backoffs_ms: &[u64] = &[250, 600, 1200, 2500, 4000];
        let max_attempts = self.cfg.max_retries.max(1);
        let mut attempts = act.attempts;
        let mut last_err = String::new();

        for retry_idx in 0..max_attempts {
            attempts += 1;
            match self
                .client
                .prototype_action(act.group_id, proto_action)
                .await
            {
                Ok(()) => {
                    let final_status = match act.action_type {
                        ActionType::Enqueue => ActionStatus::Enqueued,
                        ActionType::Dequeue => ActionStatus::Dequeued,
                    };

                    if act.action_type == ActionType::Enqueue && act.priority != 5 {
                        if let Err(err) = self
                            .client
                            .set_queue_priority(act.group_id, act.priority)
                            .await
                        {
                            self.log_msg(
                                Some(act.id),
                                "WARN",
                                &format!(
                                    "Enqueued group #{} but priority={} failed: {err}",
                                    act.group_id, act.priority
                                ),
                            );
                        } else {
                            self.log_msg(
                                Some(act.id),
                                "INFO",
                                &format!(
                                    "Set priority={} for group #{}",
                                    act.priority, act.group_id
                                ),
                            );
                        }
                    }

                    let _ =
                        self.db
                            .update_action_status(act.id, final_status, Some(attempts), None);
                    self.log_msg(
                        Some(act.id),
                        "INFO",
                        &format!(
                            "{} succeeded for group #{} ({})",
                            act.action_type.as_str(),
                            act.group_id,
                            act.course_name
                        ),
                    );
                    let _ = self.events.send(QueueEvent::ActionSucceeded {
                        action_id: act.id,
                        group_id: act.group_id,
                        action_type: act.action_type,
                    });
                    self.trigger_user_notification(&format!(
                        "zapii: {} succeeded for {} (#{})",
                        act.action_type.as_str(),
                        act.course_name,
                        act.group_id
                    ));
                    return;
                }
                Err(ApiError::Forbidden(msg)) => {
                    last_err = format!("403 Forbidden: {msg}");
                    self.log_msg(
                        Some(act.id),
                        "WARN",
                        &format!(
                            "Attempt {attempts}/{max_attempts} returned 403 for group #{}",
                            act.group_id
                        ),
                    );
                    if retry_idx + 1 < max_attempts {
                        let wait = backoffs_ms.get(retry_idx as usize).copied().unwrap_or(2500);
                        tokio::time::sleep(Duration::from_millis(wait)).await;
                        continue;
                    }
                }
                Err(err) => {
                    last_err = err.to_string();
                    self.log_msg(
                        Some(act.id),
                        "ERROR",
                        &format!(
                            "Attempt {attempts} failed for group #{}: {last_err}",
                            act.group_id
                        ),
                    );
                    break;
                }
            }
        }

        let _ = self.db.update_action_status(
            act.id,
            ActionStatus::Failed,
            Some(attempts),
            Some(&last_err),
        );
        let _ = self.events.send(QueueEvent::ActionFailed {
            action_id: act.id,
            group_id: act.group_id,
            error: last_err,
        });
    }

    fn log_msg(&self, action_id: Option<i64>, level: &str, msg: &str) {
        let _ = self.db.append_action_log(action_id, level, msg);
        let _ = self
            .events
            .send(QueueEvent::LogAppended(format!("[{level}] {msg}")));
    }

    fn trigger_user_notification(&self, text: &str) {
        if self.cfg.bell_on_event {
            eprint!("\x07");
        }
        let cmd = self.cfg.notify_command.trim();
        if !cmd.is_empty() {
            let cmd = cmd.to_string();
            let text = text.to_string();
            tokio::spawn(async move {
                let _ = tokio::process::Command::new("sh")
                    .arg("-c")
                    .arg(format!("{cmd} \"$1\""))
                    .arg("zapii")
                    .arg(text)
                    .status()
                    .await;
            });
        }
    }
}
