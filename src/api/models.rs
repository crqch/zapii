use chrono::{DateTime, NaiveTime, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeMap;

fn deserialize_null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    T: Default + Deserialize<'de>,
    D: Deserializer<'de>,
{
    let opt = Option::deserialize(deserializer)?;
    Ok(opt.unwrap_or_default())
}

fn deserialize_day_of_week<'de, D>(deserializer: D) -> Result<u8, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum StrOrInt {
        Str(String),
        Int(u8),
    }

    match Option::<StrOrInt>::deserialize(deserializer)? {
        None => Ok(0),
        Some(StrOrInt::Int(v)) => Ok(v),
        Some(StrOrInt::Str(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                Ok(0)
            } else {
                trimmed
                    .parse::<u8>()
                    .map_err(|e| serde::de::Error::custom(format!("invalid dayOfWeek '{s}': {e}")))
            }
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CourseRef {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub url: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub name: String,
    #[serde(
        default,
        rename = "shortName",
        deserialize_with = "deserialize_null_default"
    )]
    pub short_name: String,
}

impl CourseRef {
    pub fn slug(&self) -> Option<&str> {
        self.url
            .trim()
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TeacherRef {
    #[serde(default)]
    pub id: Option<i64>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub url: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub name: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TermJson {
    #[serde(
        default,
        rename = "dayOfWeek",
        deserialize_with = "deserialize_day_of_week"
    )]
    pub day_of_week: u8,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub start_time: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub end_time: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub classrooms: String,
}

impl TermJson {
    pub fn start_naive(&self) -> Option<NaiveTime> {
        parse_hms_or_hm(&self.start_time)
    }

    pub fn end_naive(&self) -> Option<NaiveTime> {
        parse_hms_or_hm(&self.end_time)
    }

    pub fn short_time_range(&self) -> String {
        let s = self
            .start_naive()
            .map(|t| t.format("%H:%M").to_string())
            .unwrap_or_else(|| self.start_time.clone());
        let e = self
            .end_naive()
            .map(|t| t.format("%H:%M").to_string())
            .unwrap_or_else(|| self.end_time.clone());
        format!("{s}-{e}")
    }

    pub fn conflicts_with(&self, other: &Self) -> bool {
        if self.day_of_week != other.day_of_week {
            return false;
        }
        match (
            self.start_naive(),
            self.end_naive(),
            other.start_naive(),
            other.end_naive(),
        ) {
            (Some(s1), Some(e1), Some(s2), Some(e2)) => s1 < e2 && s2 < e1,
            _ => false,
        }
    }
}

fn parse_hms_or_hm(raw: &str) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(raw.trim(), "%H:%M:%S")
        .or_else(|_| NaiveTime::parse_from_str(raw.trim(), "%H:%M"))
        .ok()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GuaranteedSpot {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub role: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub limit: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroupJson {
    pub id: i64,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub limit: i32,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub extra: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub auto_enrollment: bool,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub course: CourseRef,
    #[serde(
        default,
        rename = "type",
        deserialize_with = "deserialize_null_default"
    )]
    pub group_type: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub url: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub teacher: TeacherRef,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub num_enrolled: i32,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub term: Vec<TermJson>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub guaranteed_spots: Vec<GuaranteedSpot>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub is_enrolled: bool,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub is_enqueued: bool,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub is_pinned: bool,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub can_enqueue: bool,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub can_dequeue: bool,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub action_url: String,
    // Client-enriched metadata (not sent by backend JSON, populated from /courses/<slug>)
    #[serde(default)]
    pub num_enqueued: Option<i32>,
    #[serde(default)]
    pub priority: Option<u8>,
}

impl GroupJson {
    pub fn total_limit(&self) -> i32 {
        let guaranteed: i32 = self.guaranteed_spots.iter().map(|g| g.limit).sum();
        self.limit + guaranteed
    }

    pub fn display_terms(&self, weekday_fn: impl Fn(u8) -> String) -> String {
        if self.term.is_empty() {
            return "-".to_string();
        }
        self.term
            .iter()
            .map(|t| {
                let wd = weekday_fn(t.day_of_week);
                if t.classrooms.is_empty() {
                    format!("{wd} {}", t.short_time_range())
                } else {
                    format!("{wd} {} ({})", t.short_time_range(), t.classrooms)
                }
            })
            .collect::<Vec<_>>()
            .join("; ")
    }

    pub fn conflicts_with(&self, other: &Self) -> bool {
        if self.id == other.id {
            return false;
        }
        self.term
            .iter()
            .any(|t1| other.term.iter().any(|t2| t1.conflicts_with(t2)))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CourseListItem {
    pub id: i64,
    pub name: String,
    #[serde(default, rename = "courseType")]
    pub course_type: Option<i64>,
    #[serde(
        default,
        rename = "recommendedForFirstYear",
        deserialize_with = "deserialize_null_default"
    )]
    pub recommended_for_first_year: bool,
    #[serde(default)]
    pub owner: Option<i64>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub effects: Vec<i64>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub tags: Vec<i64>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub url: String,
    // Client-enriched metadata
    #[serde(default)]
    pub slug: Option<String>,
    #[serde(default)]
    pub points: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct FilterData {
    #[serde(default, rename = "allEffects")]
    pub all_effects: BTreeMap<i64, String>,
    #[serde(default, rename = "allTags")]
    pub all_tags: BTreeMap<i64, String>,
    #[serde(default, rename = "allOwners")]
    pub all_owners: BTreeMap<i64, Vec<serde_json::Value>>,
    #[serde(default, rename = "allTypes")]
    pub all_types: BTreeMap<i64, String>,
}

impl FilterData {
    pub fn owner_name(&self, id: i64) -> Option<String> {
        let arr = self.all_owners.get(&id)?;
        let first = arr.first().and_then(|v| v.as_str()).unwrap_or("");
        let last = arr.get(1).and_then(|v| v.as_str()).unwrap_or("");
        let combined = format!("{first} {last}").trim().to_string();
        if combined.is_empty() {
            None
        } else {
            Some(combined)
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrototypeBootstrap {
    pub groups: Vec<GroupJson>,
    pub courses: Vec<CourseListItem>,
    pub filters: FilterData,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PrototypeAction {
    Enqueue,
    Dequeue,
    Pin,
    Unpin,
}

impl PrototypeAction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Enqueue => "enqueue",
            Self::Dequeue => "dequeue",
            Self::Pin => "pin",
            Self::Unpin => "unpin",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroupOpeningTime {
    pub group_id: i64,
    pub course_name: String,
    pub course_slug: Option<String>,
    pub group_label: String,
    pub opening_time: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct StudentProfile {
    pub username: String,
    pub email: String,
    pub prev_ects: Option<i32>,
    pub program: Option<String>,
    pub study_semester: Option<String>,
    pub current_semester: Option<String>,
    pub current_semester_ects: Option<i32>,
    pub ects_limit_abolition: Option<DateTime<Utc>>,
    pub records_ending: Option<DateTime<Utc>>,
    pub records_closing: Option<DateTime<Utc>>,
    pub t0_time: Option<DateTime<Utc>>,
    pub group_opening_times: Vec<GroupOpeningTime>,
    pub fetched_at: Option<DateTime<Utc>>,
}

impl StudentProfile {
    pub fn current_ects_limit(&self, now_utc: DateTime<Utc>) -> i32 {
        match self.ects_limit_abolition {
            Some(abolition) if now_utc >= abolition => 45,
            _ => 35,
        }
    }

    pub fn opening_time_for_group(&self, group_id: i64) -> Option<DateTime<Utc>> {
        self.group_opening_times
            .iter()
            .find(|g| g.group_id == group_id)
            .map(|g| g.opening_time)
            .or(self.t0_time)
    }

    pub fn format_warsaw(dt: DateTime<Utc>) -> String {
        let w: DateTime<Tz> = dt.with_timezone(&chrono_tz::Europe::Warsaw);
        w.format("%Y-%m-%d %H:%M:%S %Z").to_string()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CourseGroupExtra {
    pub group_id: i64,
    pub num_enrolled: i32,
    pub num_enqueued: i32,
    pub priority: Option<u8>,
    pub can_enqueue: bool,
    pub can_dequeue: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CourseDetail {
    pub slug: String,
    pub name: String,
    pub semester_short: Option<String>,
    pub language: Option<String>,
    pub owner: Option<String>,
    pub hours: Option<String>,
    pub course_type: Option<String>,
    pub points: Option<i32>,
    pub recommended_for_first_year: Option<bool>,
    pub has_exam: Option<bool>,
    pub tags: Vec<String>,
    pub effects: Vec<String>,
    pub description: String,
    pub groups_extra: Vec<CourseGroupExtra>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StudentRosterEntry {
    pub first_name: String,
    pub last_name: String,
    pub user_id: Option<i64>,
    pub album: String,
    pub program: String,
    pub study_semester: String,
    pub badges: Vec<String>,
}

impl StudentRosterEntry {
    pub fn full_name(&self) -> String {
        let name = format!("{} {}", self.first_name, self.last_name)
            .trim()
            .to_string();
        if name.is_empty() {
            format!("#{}", self.album)
        } else {
            name
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct GroupRoster {
    pub group_id: i64,
    pub course_name: String,
    pub group_title: String,
    pub terms_text: String,
    pub limit_summary: String,
    pub enrolled: Vec<StudentRosterEntry>,
    pub queued: Vec<StudentRosterEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SemesterRef {
    pub id: i64,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TimetableCourseEntry {
    pub name: String,
    pub slug: String,
    pub points: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TimetablePage {
    pub current_semester: Option<String>,
    pub semesters: Vec<SemesterRef>,
    pub groups: Vec<GroupJson>,
    pub total_ects: Option<i32>,
    #[serde(default)]
    pub courses: Vec<TimetableCourseEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Notification {
    pub id: String,
    pub description: String,
    pub issued_on: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub target: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewsItem {
    pub id: i64,
    pub title: String,
    pub date: String,
    pub author: String,
    pub body: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct NewsPage {
    pub items: Vec<NewsItem>,
    pub current_page: u32,
    pub has_prev: bool,
    pub has_next: bool,
}
