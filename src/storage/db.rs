use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

use anyhow::Context;
use chrono::{DateTime, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::api::models::{
    CourseDetail, CourseListItem, FilterData, GroupJson, GroupOpeningTime, StudentProfile,
    TimetableCourseEntry,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionType {
    Enqueue,
    Dequeue,
}

impl ActionType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Enqueue => "enqueue",
            Self::Dequeue => "dequeue",
        }
    }

    pub fn from_db_str(s: &str) -> Self {
        match s {
            "dequeue" => Self::Dequeue,
            _ => Self::Enqueue,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TriggerKind {
    AutoOpeningTime,
    AtTime(DateTime<Utc>),
    WhenOpen,
}

impl TriggerKind {
    pub fn as_db_pair(&self) -> (&'static str, Option<String>) {
        match self {
            Self::AutoOpeningTime => ("auto", None),
            Self::AtTime(dt) => ("at", Some(dt.to_rfc3339())),
            Self::WhenOpen => ("when_open", None),
        }
    }

    pub fn from_db(kind: &str, target_time: Option<&str>) -> Self {
        match kind {
            "at" => target_time
                .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                .map(|dt| Self::AtTime(dt.with_timezone(&Utc)))
                .unwrap_or(Self::AutoOpeningTime),
            "when_open" => Self::WhenOpen,
            _ => Self::AutoOpeningTime,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionStatus {
    Draft,
    Armed,
    Warming,
    Firing,
    Enqueued,
    Enrolled,
    Dequeued,
    Failed,
    Skipped,
}

impl ActionStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Armed => "armed",
            Self::Warming => "warming",
            Self::Firing => "firing",
            Self::Enqueued => "enqueued",
            Self::Enrolled => "enrolled",
            Self::Dequeued => "dequeued",
            Self::Failed => "failed",
            Self::Skipped => "skipped",
        }
    }

    pub fn from_db_str(s: &str) -> Self {
        match s {
            "armed" => Self::Armed,
            "warming" => Self::Warming,
            "firing" => Self::Firing,
            "enqueued" => Self::Enqueued,
            "enrolled" => Self::Enrolled,
            "dequeued" => Self::Dequeued,
            "failed" => Self::Failed,
            "skipped" => Self::Skipped,
            _ => Self::Draft,
        }
    }

    pub fn is_pending(self) -> bool {
        matches!(
            self,
            Self::Draft | Self::Armed | Self::Warming | Self::Firing
        )
    }
}

#[derive(Debug, Clone)]
pub struct QueuedActionRecord {
    pub id: i64,
    pub action_type: ActionType,
    pub group_id: i64,
    pub course_id: Option<i64>,
    pub course_name: String,
    pub group_label: String,
    pub priority: u8,
    pub chain_id: Option<String>,
    pub trigger: TriggerKind,
    pub resolved_target_time: Option<DateTime<Utc>>,
    pub status: ActionStatus,
    pub attempts: u32,
    pub last_error: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct NewQueuedAction {
    pub action_type: ActionType,
    pub group_id: i64,
    pub course_id: Option<i64>,
    pub course_name: String,
    pub group_label: String,
    pub priority: u8,
    pub chain_id: Option<String>,
    pub trigger: TriggerKind,
    pub resolved_target_time: Option<DateTime<Utc>>,
    pub status: ActionStatus,
}

#[derive(Debug, Clone)]
pub struct ActionLogEntry {
    pub id: i64,
    pub action_id: Option<i64>,
    pub timestamp: DateTime<Utc>,
    pub level: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SemesterHistoryRecord {
    pub semester_id: i64,
    pub semester_name: String,
    pub total_ects: Option<i32>,
    pub courses: Vec<TimetableCourseEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ManualCreditRecord {
    pub id: i64,
    pub title: String,
    pub ects: i32,
    pub category: String,
    pub tags: Vec<String>,
    pub semester: Option<String>,
    pub note: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewManualCredit {
    pub title: String,
    pub ects: i32,
    pub category: String,
    pub tags: Vec<String>,
    pub semester: Option<String>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CourseOverrideRecord {
    pub slug: String,
    pub excluded: bool,
    pub note: Option<String>,
}

pub struct Database {
    conn: Mutex<Connection>,
}

impl std::fmt::Debug for Database {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Database").finish()
    }
}

impl Database {
    pub fn open(path: &Path) -> anyhow::Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)
            .with_context(|| format!("Opening SQLite DB at {}", path.display()))?;
        let db = Self {
            conn: Mutex::new(conn),
        };
        db.migrate()?;
        Ok(db)
    }

    pub fn open_in_memory() -> anyhow::Result<Self> {
        let conn = Connection::open_in_memory()?;
        let db = Self {
            conn: Mutex::new(conn),
        };
        db.migrate()?;
        Ok(db)
    }

    fn migrate(&self) -> anyhow::Result<()> {
        let conn = self.conn.lock().expect("db lock");
        conn.execute_batch(
            r#"
            PRAGMA journal_mode = WAL;
            PRAGMA foreign_keys = ON;

            CREATE TABLE IF NOT EXISTS courses_cache (
                id INTEGER PRIMARY KEY,
                json TEXT NOT NULL,
                points INTEGER,
                slug TEXT,
                updated_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS groups_cache (
                id INTEGER PRIMARY KEY,
                course_id INTEGER,
                json TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS filters_cache (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                json TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS opening_times_cache (
                group_id INTEGER PRIMARY KEY,
                opening_time TEXT NOT NULL,
                course_name TEXT NOT NULL,
                group_label TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS profile_cache (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                json TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS queued_actions (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                action_type TEXT NOT NULL,
                group_id INTEGER NOT NULL,
                course_id INTEGER,
                course_name TEXT NOT NULL,
                group_label TEXT NOT NULL,
                priority INTEGER NOT NULL DEFAULT 5,
                chain_id TEXT,
                trigger_kind TEXT NOT NULL,
                target_time TEXT,
                status TEXT NOT NULL,
                attempts INTEGER NOT NULL DEFAULT 0,
                last_error TEXT,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS action_logs (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                action_id INTEGER,
                timestamp TEXT NOT NULL,
                level TEXT NOT NULL,
                message TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS kv_state (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS course_details_cache (
                slug TEXT PRIMARY KEY,
                json TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS semester_history_cache (
                semester_id INTEGER PRIMARY KEY,
                semester_name TEXT NOT NULL,
                json TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS study_manual_credits (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                title TEXT NOT NULL,
                ects INTEGER NOT NULL,
                category TEXT NOT NULL,
                tags_json TEXT NOT NULL,
                semester TEXT,
                note TEXT,
                created_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS study_course_overrides (
                slug TEXT PRIMARY KEY,
                excluded INTEGER NOT NULL DEFAULT 0,
                note TEXT,
                updated_at TEXT NOT NULL
            );
            "#,
        )?;
        Ok(())
    }

    pub fn save_courses_cache(&self, courses: &[CourseListItem]) -> anyhow::Result<()> {
        let mut conn = self.conn.lock().expect("db lock");
        let tx = conn.transaction()?;
        let now = Utc::now().to_rfc3339();
        tx.execute("DELETE FROM courses_cache", [])?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO courses_cache (id, json, points, slug, updated_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;
            for c in courses {
                let json = serde_json::to_string(c)?;
                stmt.execute(params![c.id, json, c.points, c.slug, now])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn update_course_metadata(
        &self,
        course_id: i64,
        points: Option<i32>,
        slug: Option<&str>,
    ) -> anyhow::Result<()> {
        let conn = self.conn.lock().expect("db lock");
        let existing: Option<String> = conn
            .query_row(
                "SELECT json FROM courses_cache WHERE id = ?1",
                params![course_id],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(raw) = existing {
            if let Ok(mut item) = serde_json::from_str::<CourseListItem>(&raw) {
                if let Some(p) = points {
                    item.points = Some(p);
                }
                if let Some(s) = slug {
                    item.slug = Some(s.to_string());
                }
                let json = serde_json::to_string(&item)?;
                conn.execute(
                    "UPDATE courses_cache SET json = ?1, points = COALESCE(?2, points), slug = COALESCE(?3, slug), updated_at = ?4 WHERE id = ?5",
                    params![json, points, slug, Utc::now().to_rfc3339(), course_id],
                )?;
            }
        }
        Ok(())
    }

    pub fn load_courses_cache(&self) -> anyhow::Result<Vec<CourseListItem>> {
        let conn = self.conn.lock().expect("db lock");
        let mut stmt = conn.prepare("SELECT json, points, slug FROM courses_cache ORDER BY id")?;
        let rows = stmt.query_map([], |r| {
            let raw: String = r.get(0)?;
            let pts: Option<i32> = r.get(1)?;
            let slug: Option<String> = r.get(2)?;
            Ok((raw, pts, slug))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (raw, pts, slug) = row?;
            if let Ok(mut item) = serde_json::from_str::<CourseListItem>(&raw) {
                if item.points.is_none() {
                    item.points = pts;
                }
                if item.slug.is_none() {
                    item.slug = slug;
                }
                out.push(item);
            }
        }
        Ok(out)
    }

    pub fn save_filters_cache(&self, filters: &FilterData) -> anyhow::Result<()> {
        let conn = self.conn.lock().expect("db lock");
        let json = serde_json::to_string(filters)?;
        conn.execute(
            "INSERT OR REPLACE INTO filters_cache (id, json, updated_at) VALUES (1, ?1, ?2)",
            params![json, Utc::now().to_rfc3339()],
        )?;
        Ok(())
    }

    pub fn load_filters_cache(&self) -> anyhow::Result<Option<FilterData>> {
        let conn = self.conn.lock().expect("db lock");
        let raw: Option<String> = conn
            .query_row("SELECT json FROM filters_cache WHERE id = 1", [], |r| {
                r.get(0)
            })
            .optional()?;
        match raw {
            Some(s) => Ok(Some(serde_json::from_str(&s)?)),
            None => Ok(None),
        }
    }

    pub fn upsert_groups_cache(
        &self,
        course_id: Option<i64>,
        groups: &[GroupJson],
    ) -> anyhow::Result<()> {
        let mut conn = self.conn.lock().expect("db lock");
        let tx = conn.transaction()?;
        let now = Utc::now().to_rfc3339();
        {
            let mut stmt = tx.prepare(
                "INSERT OR REPLACE INTO groups_cache (id, course_id, json, updated_at) VALUES (?1, COALESCE(?2, (SELECT course_id FROM groups_cache WHERE id = ?1)), ?3, ?4)",
            )?;
            for g in groups {
                let json = serde_json::to_string(g)?;
                stmt.execute(params![g.id, course_id, json, now])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn load_groups_cache(&self) -> anyhow::Result<HashMap<i64, GroupJson>> {
        let conn = self.conn.lock().expect("db lock");
        let mut stmt = conn.prepare("SELECT json FROM groups_cache")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        let mut map = HashMap::new();
        for row in rows {
            let raw = row?;
            if let Ok(g) = serde_json::from_str::<GroupJson>(&raw) {
                map.insert(g.id, g);
            }
        }
        Ok(map)
    }

    pub fn load_group_cached(&self, group_id: i64) -> anyhow::Result<Option<GroupJson>> {
        let conn = self.conn.lock().expect("db lock");
        let raw: Option<String> = conn
            .query_row(
                "SELECT json FROM groups_cache WHERE id = ?1",
                params![group_id],
                |r| r.get(0),
            )
            .optional()?;
        match raw {
            Some(s) => Ok(Some(serde_json::from_str(&s)?)),
            None => Ok(None),
        }
    }

    pub fn save_profile_cache(&self, profile: &StudentProfile) -> anyhow::Result<()> {
        let mut conn = self.conn.lock().expect("db lock");
        let tx = conn.transaction()?;
        let now = Utc::now().to_rfc3339();
        let json = serde_json::to_string(profile)?;
        tx.execute(
            "INSERT OR REPLACE INTO profile_cache (id, json, updated_at) VALUES (1, ?1, ?2)",
            params![json, now],
        )?;
        tx.execute("DELETE FROM opening_times_cache", [])?;
        {
            let mut stmt = tx.prepare(
                "INSERT OR REPLACE INTO opening_times_cache (group_id, opening_time, course_name, group_label, updated_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;
            for got in &profile.group_opening_times {
                stmt.execute(params![
                    got.group_id,
                    got.opening_time.to_rfc3339(),
                    got.course_name,
                    got.group_label,
                    now
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn load_profile_cache(&self) -> anyhow::Result<Option<StudentProfile>> {
        let conn = self.conn.lock().expect("db lock");
        let raw: Option<String> = conn
            .query_row("SELECT json FROM profile_cache WHERE id = 1", [], |r| {
                r.get(0)
            })
            .optional()?;
        match raw {
            Some(s) => Ok(Some(serde_json::from_str(&s)?)),
            None => Ok(None),
        }
    }

    pub fn load_opening_times_cache(&self) -> anyhow::Result<HashMap<i64, GroupOpeningTime>> {
        let conn = self.conn.lock().expect("db lock");
        let mut stmt = conn.prepare(
            "SELECT group_id, opening_time, course_name, group_label FROM opening_times_cache",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        })?;
        let mut out = HashMap::new();
        for row in rows {
            let (gid, ts, cname, glabel) = row?;
            if let Ok(dt) = DateTime::parse_from_rfc3339(&ts) {
                out.insert(
                    gid,
                    GroupOpeningTime {
                        group_id: gid,
                        course_name: cname,
                        course_slug: None,
                        group_label: glabel,
                        opening_time: dt.with_timezone(&Utc),
                    },
                );
            }
        }
        Ok(out)
    }

    pub fn is_queue_armed(&self) -> anyhow::Result<bool> {
        let conn = self.conn.lock().expect("db lock");
        let val: Option<String> = conn
            .query_row(
                "SELECT value FROM kv_state WHERE key = 'queue_armed'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        Ok(val.as_deref() == Some("true"))
    }

    pub fn set_queue_armed(&self, armed: bool) -> anyhow::Result<()> {
        let conn = self.conn.lock().expect("db lock");
        conn.execute(
            "INSERT OR REPLACE INTO kv_state (key, value) VALUES ('queue_armed', ?1)",
            params![if armed { "true" } else { "false" }],
        )?;
        Ok(())
    }

    pub fn insert_queued_action(&self, item: &NewQueuedAction) -> anyhow::Result<i64> {
        let conn = self.conn.lock().expect("db lock");
        let now = Utc::now().to_rfc3339();
        let (trig_kind, explicit_ts) = item.trigger.as_db_pair();
        let target_time = explicit_ts.or_else(|| item.resolved_target_time.map(|d| d.to_rfc3339()));
        conn.execute(
            r#"
            INSERT INTO queued_actions (
                action_type, group_id, course_id, course_name, group_label,
                priority, chain_id, trigger_kind, target_time, status,
                attempts, last_error, created_at, updated_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 0, NULL, ?11, ?11)
            "#,
            params![
                item.action_type.as_str(),
                item.group_id,
                item.course_id,
                item.course_name,
                item.group_label,
                i64::from(item.priority.clamp(1, 10)),
                item.chain_id,
                trig_kind,
                target_time,
                item.status.as_str(),
                now
            ],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn list_queued_actions(&self) -> anyhow::Result<Vec<QueuedActionRecord>> {
        let conn = self.conn.lock().expect("db lock");
        let mut stmt = conn.prepare(
            r#"
            SELECT id, action_type, group_id, course_id, course_name, group_label,
                   priority, chain_id, trigger_kind, target_time, status,
                   attempts, last_error, created_at, updated_at
            FROM queued_actions
            ORDER BY COALESCE(target_time, '9999-12-31'), priority DESC, id ASC
            "#,
        )?;
        let rows = stmt.query_map([], map_action_row)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn update_action_status(
        &self,
        action_id: i64,
        status: ActionStatus,
        attempts: Option<u32>,
        last_error: Option<&str>,
    ) -> anyhow::Result<()> {
        let conn = self.conn.lock().expect("db lock");
        let now = Utc::now().to_rfc3339();
        conn.execute(
            r#"
            UPDATE queued_actions
            SET status = ?1,
                attempts = COALESCE(?2, attempts),
                last_error = ?3,
                updated_at = ?4
            WHERE id = ?5
            "#,
            params![
                status.as_str(),
                attempts.map(i64::from),
                last_error,
                now,
                action_id
            ],
        )?;
        Ok(())
    }

    pub fn update_action_priority(&self, action_id: i64, priority: u8) -> anyhow::Result<()> {
        let conn = self.conn.lock().expect("db lock");
        conn.execute(
            "UPDATE queued_actions SET priority = ?1, updated_at = ?2 WHERE id = ?3",
            params![
                i64::from(priority.clamp(1, 10)),
                Utc::now().to_rfc3339(),
                action_id
            ],
        )?;
        Ok(())
    }

    pub fn update_action_target_time(
        &self,
        action_id: i64,
        target_time: Option<DateTime<Utc>>,
    ) -> anyhow::Result<()> {
        let conn = self.conn.lock().expect("db lock");
        conn.execute(
            "UPDATE queued_actions SET target_time = ?1, updated_at = ?2 WHERE id = ?3",
            params![
                target_time.map(|d| d.to_rfc3339()),
                Utc::now().to_rfc3339(),
                action_id
            ],
        )?;
        Ok(())
    }

    pub fn arm_all_drafts(&self) -> anyhow::Result<usize> {
        let conn = self.conn.lock().expect("db lock");
        let changed = conn.execute(
            "UPDATE queued_actions SET status = 'armed', updated_at = ?1 WHERE status = 'draft'",
            params![Utc::now().to_rfc3339()],
        )?;
        Ok(changed)
    }

    pub fn disarm_all_armed(&self) -> anyhow::Result<usize> {
        let conn = self.conn.lock().expect("db lock");
        let changed = conn.execute(
            "UPDATE queued_actions SET status = 'draft', updated_at = ?1 WHERE status IN ('armed', 'warming')",
            params![Utc::now().to_rfc3339()],
        )?;
        Ok(changed)
    }

    pub fn delete_queued_action(&self, action_id: i64) -> anyhow::Result<bool> {
        let conn = self.conn.lock().expect("db lock");
        let changed = conn.execute(
            "DELETE FROM queued_actions WHERE id = ?1",
            params![action_id],
        )?;
        Ok(changed > 0)
    }

    pub fn clear_queued_actions(&self) -> anyhow::Result<usize> {
        let conn = self.conn.lock().expect("db lock");
        let changed = conn.execute("DELETE FROM queued_actions", [])?;
        Ok(changed)
    }

    pub fn append_action_log(
        &self,
        action_id: Option<i64>,
        level: &str,
        message: &str,
    ) -> anyhow::Result<()> {
        let conn = self.conn.lock().expect("db lock");
        conn.execute(
            "INSERT INTO action_logs (action_id, timestamp, level, message) VALUES (?1, ?2, ?3, ?4)",
            params![action_id, Utc::now().to_rfc3339(), level, message],
        )?;
        Ok(())
    }

    pub fn list_action_logs(&self, limit: usize) -> anyhow::Result<Vec<ActionLogEntry>> {
        let conn = self.conn.lock().expect("db lock");
        let mut stmt = conn.prepare(
            "SELECT id, action_id, timestamp, level, message FROM action_logs ORDER BY id DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], |r| {
            let ts_str: String = r.get(2)?;
            let ts = DateTime::parse_from_rfc3339(&ts_str)
                .map(|d| d.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now());
            Ok(ActionLogEntry {
                id: r.get(0)?,
                action_id: r.get(1)?,
                timestamp: ts,
                level: r.get(3)?,
                message: r.get(4)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn get_kv(&self, key: &str) -> anyhow::Result<Option<String>> {
        let conn = self.conn.lock().expect("db lock");
        let val = conn
            .query_row(
                "SELECT value FROM kv_state WHERE key = ?1",
                params![key],
                |r| r.get(0),
            )
            .optional()?;
        Ok(val)
    }

    pub fn set_kv(&self, key: &str, value: &str) -> anyhow::Result<()> {
        let conn = self.conn.lock().expect("db lock");
        conn.execute(
            "INSERT OR REPLACE INTO kv_state (key, value) VALUES (?1, ?2)",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn delete_kv(&self, key: &str) -> anyhow::Result<()> {
        let conn = self.conn.lock().expect("db lock");
        conn.execute("DELETE FROM kv_state WHERE key = ?1", params![key])?;
        Ok(())
    }

    pub fn save_course_detail(&self, detail: &CourseDetail) -> anyhow::Result<()> {
        let conn = self.conn.lock().expect("db lock");
        let json = serde_json::to_string(detail)?;
        conn.execute(
            "INSERT OR REPLACE INTO course_details_cache (slug, json, updated_at) VALUES (?1, ?2, ?3)",
            params![detail.slug, json, Utc::now().to_rfc3339()],
        )?;
        Ok(())
    }

    pub fn load_course_detail(&self, slug: &str) -> anyhow::Result<Option<CourseDetail>> {
        let conn = self.conn.lock().expect("db lock");
        let raw: Option<String> = conn
            .query_row(
                "SELECT json FROM course_details_cache WHERE slug = ?1",
                params![slug],
                |r| r.get(0),
            )
            .optional()?;
        match raw {
            Some(s) => Ok(Some(serde_json::from_str(&s)?)),
            None => Ok(None),
        }
    }

    pub fn load_all_course_details(&self) -> anyhow::Result<HashMap<String, CourseDetail>> {
        let conn = self.conn.lock().expect("db lock");
        let mut stmt = conn.prepare("SELECT slug, json FROM course_details_cache")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let mut out = HashMap::new();
        for row in rows {
            let (slug, raw) = row?;
            if let Ok(det) = serde_json::from_str::<CourseDetail>(&raw) {
                out.insert(slug, det);
            }
        }
        Ok(out)
    }

    pub fn save_semester_history(&self, rec: &SemesterHistoryRecord) -> anyhow::Result<()> {
        let conn = self.conn.lock().expect("db lock");
        let json = serde_json::to_string(rec)?;
        conn.execute(
            "INSERT OR REPLACE INTO semester_history_cache (semester_id, semester_name, json, updated_at) VALUES (?1, ?2, ?3, ?4)",
            params![rec.semester_id, rec.semester_name, json, Utc::now().to_rfc3339()],
        )?;
        Ok(())
    }

    pub fn load_semester_history(&self) -> anyhow::Result<Vec<SemesterHistoryRecord>> {
        let conn = self.conn.lock().expect("db lock");
        let mut stmt =
            conn.prepare("SELECT json FROM semester_history_cache ORDER BY semester_id DESC")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        let mut out = Vec::new();
        for row in rows {
            let raw = row?;
            if let Ok(rec) = serde_json::from_str::<SemesterHistoryRecord>(&raw) {
                out.push(rec);
            }
        }
        Ok(out)
    }

    pub fn insert_manual_credit(&self, item: &NewManualCredit) -> anyhow::Result<i64> {
        let conn = self.conn.lock().expect("db lock");
        let tags_json = serde_json::to_string(&item.tags)?;
        conn.execute(
            "INSERT INTO study_manual_credits (title, ects, category, tags_json, semester, note, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                item.title,
                item.ects,
                item.category,
                tags_json,
                item.semester,
                item.note,
                Utc::now().to_rfc3339()
            ],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn list_manual_credits(&self) -> anyhow::Result<Vec<ManualCreditRecord>> {
        let conn = self.conn.lock().expect("db lock");
        let mut stmt = conn.prepare(
            "SELECT id, title, ects, category, tags_json, semester, note, created_at FROM study_manual_credits ORDER BY id ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            let tags_json: String = r.get(4)?;
            let created_str: String = r.get(7)?;
            let tags: Vec<String> = serde_json::from_str(&tags_json).unwrap_or_default();
            let created_at = DateTime::parse_from_rfc3339(&created_str)
                .map(|d| d.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now());
            Ok(ManualCreditRecord {
                id: r.get(0)?,
                title: r.get(1)?,
                ects: r.get(2)?,
                category: r.get(3)?,
                tags,
                semester: r.get(5)?,
                note: r.get(6)?,
                created_at,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn delete_manual_credit(&self, id: i64) -> anyhow::Result<bool> {
        let conn = self.conn.lock().expect("db lock");
        let changed = conn.execute(
            "DELETE FROM study_manual_credits WHERE id = ?1",
            params![id],
        )?;
        Ok(changed > 0)
    }

    pub fn set_course_excluded(
        &self,
        slug: &str,
        excluded: bool,
        note: Option<&str>,
    ) -> anyhow::Result<()> {
        let conn = self.conn.lock().expect("db lock");
        conn.execute(
            "INSERT OR REPLACE INTO study_course_overrides (slug, excluded, note, updated_at) VALUES (?1, ?2, ?3, ?4)",
            params![slug, if excluded { 1 } else { 0 }, note, Utc::now().to_rfc3339()],
        )?;
        Ok(())
    }

    pub fn list_course_overrides(&self) -> anyhow::Result<HashMap<String, CourseOverrideRecord>> {
        let conn = self.conn.lock().expect("db lock");
        let mut stmt = conn.prepare("SELECT slug, excluded, note FROM study_course_overrides")?;
        let rows = stmt.query_map([], |r| {
            Ok(CourseOverrideRecord {
                slug: r.get(0)?,
                excluded: r.get::<_, i64>(1)? != 0,
                note: r.get(2)?,
            })
        })?;
        let mut out = HashMap::new();
        for row in rows {
            let rec = row?;
            out.insert(rec.slug.clone(), rec);
        }
        Ok(out)
    }
}

fn map_action_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<QueuedActionRecord> {
    let action_str: String = r.get(1)?;
    let trig_kind_str: String = r.get(8)?;
    let target_str: Option<String> = r.get(9)?;
    let status_str: String = r.get(10)?;
    let created_str: String = r.get(13)?;
    let updated_str: String = r.get(14)?;

    let resolved_target_time = target_str
        .as_deref()
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map(|d| d.with_timezone(&Utc));

    let trigger = TriggerKind::from_db(&trig_kind_str, target_str.as_deref());

    Ok(QueuedActionRecord {
        id: r.get(0)?,
        action_type: ActionType::from_db_str(&action_str),
        group_id: r.get(2)?,
        course_id: r.get(3)?,
        course_name: r.get(4)?,
        group_label: r.get(5)?,
        priority: r.get::<_, i64>(6)?.clamp(1, 10) as u8,
        chain_id: r.get(7)?,
        trigger,
        resolved_target_time,
        status: ActionStatus::from_db_str(&status_str),
        attempts: r.get::<_, i64>(11)?.max(0) as u32,
        last_error: r.get(12)?,
        created_at: DateTime::parse_from_rfc3339(&created_str)
            .map(|d| d.with_timezone(&Utc))
            .unwrap_or_else(|_| Utc::now()),
        updated_at: DateTime::parse_from_rfc3339(&updated_str)
            .map(|d| d.with_timezone(&Utc))
            .unwrap_or_else(|_| Utc::now()),
    })
}
