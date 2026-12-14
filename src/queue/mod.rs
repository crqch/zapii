//! Enrollment automation queue: staging, preference chains, pre-flight checks, and scheduling.

pub mod model;
pub mod scheduler;
pub mod validator;

use std::collections::HashMap;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use tokio::sync::{broadcast, watch};

use crate::api::client::ZapisyClient;
use crate::api::models::{CourseListItem, GroupJson, StudentProfile};
use crate::auth::store::PersistedSession;
use crate::config::AutomationConfig;
use crate::queue::model::{QueueEvent, ValidationReport};
use crate::queue::scheduler::{QueueScheduler, SchedulerClock};
use crate::queue::validator::validate_queue;
use crate::storage::db::{
    ActionLogEntry, ActionStatus, ActionType, Database, NewQueuedAction, QueuedActionRecord,
    TriggerKind,
};

#[derive(Debug, Clone)]
pub struct StageActionParams<'a> {
    pub action_type: ActionType,
    pub group: Option<&'a GroupJson>,
    pub group_id: i64,
    pub course_id: Option<i64>,
    pub priority: u8,
    pub trigger: TriggerKind,
    pub chain_id: Option<String>,
}

#[derive(Clone)]
pub struct QueueManager {
    client: Arc<ZapisyClient>,
    db: Arc<Database>,
    cfg: AutomationConfig,
    events: broadcast::Sender<QueueEvent>,
    arm_tx: watch::Sender<bool>,
    _arm_rx: watch::Receiver<bool>,
}

impl QueueManager {
    pub fn new(client: Arc<ZapisyClient>, db: Arc<Database>, cfg: AutomationConfig) -> Self {
        let (events, _) = broadcast::channel(128);
        let initially_armed = db.is_queue_armed().unwrap_or(false);
        let (arm_tx, arm_rx) = watch::channel(initially_armed);
        Self {
            client,
            db,
            cfg,
            events,
            arm_tx,
            _arm_rx: arm_rx,
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<QueueEvent> {
        self.events.subscribe()
    }

    pub fn is_armed(&self) -> bool {
        *self.arm_tx.borrow()
    }

    pub fn arm(&self) -> anyhow::Result<usize> {
        let count = self.db.arm_all_drafts()?;
        self.db.set_queue_armed(true)?;
        self.arm_tx.send_replace(true);
        let _ = self.events.send(QueueEvent::ArmChanged(true));
        let _ = self.db.append_action_log(None, "INFO", "Queue armed");
        Ok(count)
    }

    pub fn disarm(&self) -> anyhow::Result<usize> {
        let count = self.db.disarm_all_armed()?;
        self.db.set_queue_armed(false)?;
        self.arm_tx.send_replace(false);
        let _ = self.events.send(QueueEvent::ArmChanged(false));
        let _ = self.db.append_action_log(None, "INFO", "Queue disarmed");
        Ok(count)
    }

    pub fn toggle_arm(&self) -> anyhow::Result<bool> {
        if self.is_armed() {
            self.disarm()?;
            Ok(false)
        } else {
            self.arm()?;
            Ok(true)
        }
    }

    pub fn resolve_opening_time(&self, group_id: i64) -> Option<DateTime<Utc>> {
        if let Ok(map) = self.db.load_opening_times_cache() {
            if let Some(got) = map.get(&group_id) {
                return Some(got.opening_time);
            }
        }
        if let Ok(Some(profile)) = self.db.load_profile_cache() {
            return profile.opening_time_for_group(group_id);
        }
        None
    }

    pub fn stage_action(&self, params: StageActionParams<'_>) -> anyhow::Result<i64> {
        let StageActionParams {
            action_type,
            group,
            group_id,
            course_id,
            priority,
            trigger,
            chain_id,
        } = params;

        let resolved_target_time = match &trigger {
            TriggerKind::AutoOpeningTime => self.resolve_opening_time(group_id),
            TriggerKind::AtTime(dt) => Some(*dt),
            TriggerKind::WhenOpen => None,
        };

        let (course_name, group_label) = match group {
            Some(g) => (
                g.course.name.clone(),
                format!("{} — {}", g.group_type, g.teacher.name),
            ),
            None => (format!("Group #{group_id}"), format!("#{group_id}")),
        };

        let status = if self.is_armed() {
            ActionStatus::Armed
        } else {
            ActionStatus::Draft
        };

        let id = self.db.insert_queued_action(&NewQueuedAction {
            action_type,
            group_id,
            course_id,
            course_name: course_name.clone(),
            group_label,
            priority: priority.clamp(1, 10),
            chain_id,
            trigger,
            resolved_target_time,
            status,
        })?;

        let _ = self.db.append_action_log(
            Some(id),
            "INFO",
            &format!(
                "Staged {} for group #{} ({}) with priority {}",
                action_type.as_str(),
                group_id,
                course_name,
                priority.clamp(1, 10)
            ),
        );
        let _ = self.events.send(QueueEvent::StatusChanged {
            action_id: id,
            group_id,
            status,
        });
        Ok(id)
    }

    pub fn stage_preference_chain(
        &self,
        group_ids: &[i64],
        groups_map: &HashMap<i64, GroupJson>,
        trigger: TriggerKind,
    ) -> anyhow::Result<Vec<i64>> {
        let chain_id = format!("chain-{}", Utc::now().timestamp_millis());
        let mut ids = Vec::new();
        for (idx, &gid) in group_ids.iter().enumerate() {
            let priority = 10i32.saturating_sub(idx as i32).max(1) as u8;
            let group = groups_map.get(&gid);
            let id = self.stage_action(StageActionParams {
                action_type: ActionType::Enqueue,
                group,
                group_id: gid,
                course_id: None,
                priority,
                trigger: trigger.clone(),
                chain_id: Some(chain_id.clone()),
            })?;
            ids.push(id);
        }
        Ok(ids)
    }

    pub fn list_actions(&self) -> anyhow::Result<Vec<QueuedActionRecord>> {
        self.db.list_queued_actions()
    }

    pub fn list_logs(&self, limit: usize) -> anyhow::Result<Vec<ActionLogEntry>> {
        self.db.list_action_logs(limit)
    }

    pub fn remove_action(&self, action_id: i64) -> anyhow::Result<bool> {
        self.db.delete_queued_action(action_id)
    }

    pub fn clear_actions(&self) -> anyhow::Result<usize> {
        self.db.clear_queued_actions()
    }

    pub fn set_action_priority(&self, action_id: i64, priority: u8) -> anyhow::Result<()> {
        self.db.update_action_priority(action_id, priority)
    }

    pub fn validate(&self, session: Option<&PersistedSession>) -> ValidationReport {
        let actions = self.db.list_queued_actions().unwrap_or_default();
        let groups_cache = self.db.load_groups_cache().unwrap_or_default();
        let courses_vec = self.db.load_courses_cache().unwrap_or_default();
        let courses_cache: HashMap<i64, CourseListItem> =
            courses_vec.into_iter().map(|c| (c.id, c)).collect();
        let profile: Option<StudentProfile> = self.db.load_profile_cache().ok().flatten();
        validate_queue(
            &actions,
            &groups_cache,
            &courses_cache,
            profile.as_ref(),
            session,
            self.client.server_now_utc(),
        )
    }

    pub async fn run_scheduler(&self, shutdown: watch::Receiver<bool>, exit_when_idle: bool) {
        let sched = QueueScheduler::new(
            self.client.clone(),
            self.db.clone(),
            self.cfg.clone(),
            self.events.clone(),
            self.arm_tx.clone(),
        );
        sched.run(shutdown, exit_when_idle).await;
    }

    pub async fn run_scheduler_with_clock(
        &self,
        shutdown: watch::Receiver<bool>,
        exit_when_idle: bool,
        clock: SchedulerClock,
    ) {
        let sched = QueueScheduler::with_clock(
            self.client.clone(),
            self.db.clone(),
            self.cfg.clone(),
            self.events.clone(),
            self.arm_tx.clone(),
            clock,
        );
        sched.run(shutdown, exit_when_idle).await;
    }
}
