use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::api::models::{
    CourseDetail, CourseListItem, FilterData, GroupJson, StudentProfile, TimetableCourseEntry,
};
use crate::storage::db::{
    ActionType, CourseOverrideRecord, ManualCreditRecord, QueuedActionRecord, SemesterHistoryRecord,
};
use crate::study::classifier::{
    classify_course, normalize_polish, parse_manual_category, parse_specialty_tag,
    parse_thematic_tag,
};
use crate::study::plans::{CourseCategory, SpecialtyTag, StudyPlanId, StudyPlanSpec, ThematicTag};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum EvaluationScope {
    CompletedOnly,
    WithEnrolled,
    #[default]
    WithPlanned,
}

impl EvaluationScope {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CompletedOnly => "completed",
            Self::WithEnrolled => "enrolled",
            Self::WithPlanned => "planned",
        }
    }

    pub const fn next(self) -> Self {
        match self {
            Self::CompletedOnly => Self::WithEnrolled,
            Self::WithEnrolled => Self::WithPlanned,
            Self::WithPlanned => Self::CompletedOnly,
        }
    }

    pub const fn i18n_key(self) -> &'static str {
        match self {
            Self::CompletedOnly => "study.scope_completed",
            Self::WithEnrolled => "study.scope_enrolled",
            Self::WithPlanned => "study.scope_planned",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "completed" | "past" | "done" => Some(Self::CompletedOnly),
            "enrolled" | "current" => Some(Self::WithEnrolled),
            "planned" | "all" | "prototype" => Some(Self::WithPlanned),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CourseSource {
    PastSemester,
    CurrentEnrolled,
    CurrentEnqueued,
    CurrentPinned,
    LocalStaged,
    ManualCredit(i64),
}

impl CourseSource {
    pub const fn priority_rank(self) -> u8 {
        match self {
            Self::ManualCredit(_) => 6,
            Self::CurrentEnrolled => 5,
            Self::PastSemester => 4,
            Self::CurrentEnqueued => 3,
            Self::LocalStaged => 2,
            Self::CurrentPinned => 1,
        }
    }

    pub const fn is_planned_only(self) -> bool {
        matches!(
            self,
            Self::CurrentEnqueued | Self::CurrentPinned | Self::LocalStaged
        )
    }

    pub const fn short_label(self) -> &'static str {
        match self {
            Self::PastSemester => "PAST",
            Self::CurrentEnrolled => "ENR",
            Self::CurrentEnqueued => "QUE",
            Self::CurrentPinned => "PIN",
            Self::LocalStaged => "STG",
            Self::ManualCredit(_) => "MAN",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StudyCourseItem {
    pub slug: String,
    pub name: String,
    pub semester: Option<String>,
    pub ects: i32,
    pub ects_known: bool,
    pub category: CourseCategory,
    pub thematic_tags: Vec<ThematicTag>,
    pub specialty_tags: Vec<SpecialtyTag>,
    pub is_team_work: bool,
    pub is_english: bool,
    pub mandatory_id: Option<String>,
    pub source: CourseSource,
    pub excluded: bool,
    pub deduplicated_duplicate: bool,
    pub needs_dean_consent: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RequirementStatus {
    Met,
    MetWithPlanned,
    Unmet,
    ExternalPending,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RequirementGroup {
    Total,
    Mandatory,
    Category,
    ThematicTag,
    SpecialtyTag,
    External,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RequirementUnit {
    Ects,
    Courses,
    Bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RequirementResult {
    pub id: String,
    pub group: RequirementGroup,
    pub label_key: String,
    pub label_fallback: String,
    pub current_value: i32,
    pub planned_value: i32,
    pub target_value: i32,
    pub unit: RequirementUnit,
    pub status: RequirementStatus,
    pub matched_courses: Vec<String>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CurrentSemesterEcts {
    pub enrolled_ects: i32,
    pub enqueued_ects: i32,
    pub pinned_ects: i32,
    pub staged_ects: i32,
    pub total_planned_ects: i32,
    pub limit: i32,
    pub unknown_points_courses: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EctsCapSummary {
    pub category: CourseCategory,
    pub raw_ects: i32,
    pub counted_ects: i32,
    pub cap: i32,
    pub exceeded: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SemesterProgressSummary {
    pub study_semester: u8,
    pub target_ects: i32,
    pub min_with_deficit: i32,
    pub counted_ects_excl_thesis: i32,
    pub meets_target: bool,
    pub meets_with_deficit: bool,
    pub overdue_mandatory: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StudyEvaluation {
    pub plan_id: StudyPlanId,
    pub auto_detected: bool,
    pub scope: EvaluationScope,
    pub total_ects_raw: i32,
    pub total_ects_counted: i32,
    pub total_ects_completed_only: i32,
    pub total_ects_target: i32,
    pub past_zapisy_ects: i32,
    pub current_enrolled_ects: i32,
    pub current_planned_delta_ects: i32,
    pub manual_credits_ects: i32,
    pub usos_prev_ects: Option<i32>,
    pub current_semester: CurrentSemesterEcts,
    pub semester_progress: Option<SemesterProgressSummary>,
    pub caps: Vec<EctsCapSummary>,
    pub requirements: Vec<RequirementResult>,
    pub courses: Vec<StudyCourseItem>,
    pub met_count: usize,
    pub planned_met_count: usize,
    pub total_requirements_count: usize,
}

impl Default for StudyEvaluation {
    fn default() -> Self {
        let spec = StudyPlanId::InfInz2024.spec();
        Self {
            plan_id: spec.id,
            auto_detected: true,
            scope: EvaluationScope::WithPlanned,
            total_ects_raw: 0,
            total_ects_counted: 0,
            total_ects_completed_only: 0,
            total_ects_target: spec.total_ects_required,
            past_zapisy_ects: 0,
            current_enrolled_ects: 0,
            current_planned_delta_ects: 0,
            manual_credits_ects: 0,
            usos_prev_ects: None,
            current_semester: CurrentSemesterEcts {
                limit: 35,
                ..Default::default()
            },
            semester_progress: None,
            caps: Vec::new(),
            requirements: Vec::new(),
            courses: Vec::new(),
            met_count: 0,
            planned_met_count: 0,
            total_requirements_count: 0,
        }
    }
}

pub struct StudyInputs<'a> {
    pub plan_override: Option<StudyPlanId>,
    pub scope: EvaluationScope,
    pub az_exemptions: u8,
    pub now_utc: DateTime<Utc>,
    pub profile: Option<&'a StudentProfile>,
    pub courses_catalog: &'a [CourseListItem],
    pub filters: &'a FilterData,
    pub groups_by_id: &'a HashMap<i64, GroupJson>,
    pub queued_actions: &'a [QueuedActionRecord],
    pub course_details: &'a HashMap<String, CourseDetail>,
    pub semester_history: &'a [SemesterHistoryRecord],
    pub manual_credits: &'a [ManualCreditRecord],
    pub overrides: &'a HashMap<String, CourseOverrideRecord>,
}

pub fn evaluate_study_plan(inputs: &StudyInputs<'_>) -> StudyEvaluation {
    let (plan_id, auto_detected) = match inputs.plan_override {
        Some(explicit) => (explicit, false),
        None => {
            let (detected, _) =
                StudyPlanId::detect_from_program(inputs.profile.and_then(|p| p.program.as_deref()));
            (detected, true)
        }
    };
    let spec = plan_id.spec();

    // Index catalog by slug and normalized name for fallback metadata.
    let mut catalog_by_slug: HashMap<&str, &CourseListItem> = HashMap::new();
    let mut catalog_by_name: HashMap<String, &CourseListItem> = HashMap::new();
    for c in inputs.courses_catalog {
        if let Some(slug) = c.slug.as_deref() {
            catalog_by_slug.insert(slug, c);
        }
        catalog_by_name.insert(normalize_polish(&c.name), c);
    }

    let current_semester_name = inputs
        .profile
        .and_then(|p| p.current_semester.as_deref())
        .map(normalize_polish);

    let mut raw_items: Vec<StudyCourseItem> = Vec::new();

    // 1. Collect past semester records (excluding current semester if it appears in history).
    let mut sorted_history: Vec<&SemesterHistoryRecord> = inputs.semester_history.iter().collect();
    sorted_history.sort_by_key(|r| r.semester_id);

    for rec in sorted_history {
        let is_current = rec.semester_id == 0
            || current_semester_name
                .as_deref()
                .map(|cur| normalize_polish(&rec.semester_name) == cur)
                .unwrap_or(false);
        if is_current {
            continue;
        }
        for entry in &rec.courses {
            let item = build_zapisy_item(
                entry,
                Some(rec.semester_name.clone()),
                CourseSource::PastSemester,
                &spec,
                inputs,
                &catalog_by_slug,
                &catalog_by_name,
            );
            raw_items.push(item);
        }
    }

    // 2. Collect current semester active courses (from groups_by_id, queued_actions, and semester_id == 0 history).
    let current_sem_courses =
        collect_current_semester_courses(inputs, &catalog_by_slug, &catalog_by_name);

    let current_semester_summary =
        compute_current_semester_ects(&current_sem_courses, inputs.profile, inputs.now_utc);

    if inputs.scope != EvaluationScope::CompletedOnly {
        for cur in &current_sem_courses {
            if cur.source.is_planned_only() && inputs.scope != EvaluationScope::WithPlanned {
                continue;
            }
            let entry = TimetableCourseEntry {
                name: cur.name.clone(),
                slug: cur.slug.clone(),
                points: cur.points,
            };
            let item = build_zapisy_item(
                &entry,
                inputs
                    .profile
                    .and_then(|p| p.current_semester.clone())
                    .or_else(|| Some("Current".to_string())),
                cur.source,
                &spec,
                inputs,
                &catalog_by_slug,
                &catalog_by_name,
            );
            raw_items.push(item);
        }
    }

    // 3. Collect manual credits.
    for mc in inputs.manual_credits {
        let (cat, mc_team) =
            parse_manual_category(&mc.category).unwrap_or((CourseCategory::Other, false));
        let mut thematic_tags = Vec::new();
        let mut specialty_tags = Vec::new();
        let mut is_team_work = mc_team;
        let mut is_english = false;
        for t in &mc.tags {
            if let Some(tt) = parse_thematic_tag(t) {
                if !thematic_tags.contains(&tt) {
                    thematic_tags.push(tt);
                }
            }
            if let Some(st) = parse_specialty_tag(t) {
                if !specialty_tags.contains(&st) {
                    specialty_tags.push(st);
                }
            }
            let tn = normalize_polish(t);
            if crate::study::classifier::is_team_work_tag(t) {
                is_team_work = true;
            }
            if tn == "english" || tn == "angielski" || tn == "en" {
                is_english = true;
            }
        }
        let slug = format!("manual:{}", mc.id);
        let excluded = inputs
            .overrides
            .get(&slug)
            .map(|o| o.excluded)
            .unwrap_or(false);
        raw_items.push(StudyCourseItem {
            slug,
            name: mc.title.clone(),
            semester: mc.semester.clone(),
            ects: mc.ects,
            ects_known: true,
            category: cat,
            thematic_tags,
            specialty_tags,
            is_team_work,
            is_english,
            mandatory_id: crate::study::classifier::match_mandatory_course(&mc.title)
                .map(ToString::to_string),
            source: CourseSource::ManualCredit(mc.id),
            excluded,
            deduplicated_duplicate: false,
            needs_dean_consent: false,
        });
    }

    // 4. Deduplicate retaken Zapisy courses by normalized name (keep highest priority / latest).
    // Iterate in reverse so later semesters win when priority ranks are equal.
    let mut best_by_name: HashMap<String, usize> = HashMap::new();
    for (idx, item) in raw_items.iter().enumerate() {
        if item.excluded || matches!(item.source, CourseSource::ManualCredit(_)) {
            continue;
        }
        let key = normalize_polish(&item.name);
        match best_by_name.get(&key).copied() {
            None => {
                best_by_name.insert(key, idx);
            }
            Some(prev_idx) => {
                let prev_rank = raw_items[prev_idx].source.priority_rank();
                let cur_rank = item.source.priority_rank();
                if cur_rank >= prev_rank {
                    best_by_name.insert(key, idx);
                }
            }
        }
    }
    for (idx, item) in raw_items.iter_mut().enumerate() {
        if item.excluded || matches!(item.source, CourseSource::ManualCredit(_)) {
            continue;
        }
        let key = normalize_polish(&item.name);
        if best_by_name.get(&key).copied() != Some(idx) {
            item.deduplicated_duplicate = true;
        }
    }

    // 5. Partition active items into confirmed vs planned-inclusive.
    let confirmed_items: Vec<&StudyCourseItem> = raw_items
        .iter()
        .filter(|i| !i.excluded && !i.deduplicated_duplicate && !i.source.is_planned_only())
        .collect();
    let planned_items: Vec<&StudyCourseItem> = raw_items
        .iter()
        .filter(|i| !i.excluded && !i.deduplicated_duplicate)
        .collect();
    let completed_only_items: Vec<&StudyCourseItem> = raw_items
        .iter()
        .filter(|i| {
            !i.excluded
                && !i.deduplicated_duplicate
                && matches!(
                    i.source,
                    CourseSource::PastSemester | CourseSource::ManualCredit(_)
                )
        })
        .collect();

    let (_, total_ects_completed_only, _) = summarize_totals(&completed_only_items, &spec);
    let (_, confirmed_counted_ects, _) = summarize_totals(&confirmed_items, &spec);
    let (total_ects_raw, total_ects_counted, caps) = summarize_totals(&planned_items, &spec);

    let past_zapisy_ects: i32 = planned_items
        .iter()
        .filter(|i| matches!(i.source, CourseSource::PastSemester))
        .map(|i| i.ects)
        .sum();
    let current_enrolled_ects: i32 = confirmed_items
        .iter()
        .filter(|i| matches!(i.source, CourseSource::CurrentEnrolled))
        .map(|i| i.ects)
        .sum();
    let manual_credits_ects: i32 = planned_items
        .iter()
        .filter(|i| matches!(i.source, CourseSource::ManualCredit(_)))
        .map(|i| i.ects)
        .sum();
    let current_planned_delta_ects = total_ects_counted - confirmed_counted_ects;

    // 6. Evaluate all requirements for the chosen study plan.
    let requirements = evaluate_requirements(
        &spec,
        &confirmed_items,
        &planned_items,
        confirmed_counted_ects,
        total_ects_counted,
        inputs.az_exemptions,
    );

    let met_count = requirements
        .iter()
        .filter(|r| r.status == RequirementStatus::Met)
        .count();
    let planned_met_count = requirements
        .iter()
        .filter(|r| {
            matches!(
                r.status,
                RequirementStatus::Met | RequirementStatus::MetWithPlanned
            )
        })
        .count();
    let total_requirements_count = requirements.len();

    // 7. Semester progression summary.
    let semester_progress =
        compute_semester_progress(&spec, inputs.profile, &confirmed_items, &planned_items);

    StudyEvaluation {
        plan_id,
        auto_detected,
        scope: inputs.scope,
        total_ects_raw,
        total_ects_counted,
        total_ects_completed_only,
        total_ects_target: spec.total_ects_required,
        past_zapisy_ects,
        current_enrolled_ects,
        current_planned_delta_ects,
        manual_credits_ects,
        usos_prev_ects: inputs.profile.and_then(|p| p.prev_ects),
        current_semester: current_semester_summary,
        semester_progress,
        caps,
        requirements,
        courses: raw_items,
        met_count,
        planned_met_count,
        total_requirements_count,
    }
}

struct ActiveSemesterCourse {
    slug: String,
    name: String,
    points: Option<i32>,
    source: CourseSource,
}

fn collect_current_semester_courses(
    inputs: &StudyInputs<'_>,
    catalog_by_slug: &HashMap<&str, &CourseListItem>,
    catalog_by_name: &HashMap<String, &CourseListItem>,
) -> Vec<ActiveSemesterCourse> {
    let mut map: BTreeMap<String, ActiveSemesterCourse> = BTreeMap::new();

    let mut insert_candidate =
        |slug: String, name: String, points: Option<i32>, src: CourseSource| {
            let key = if !slug.is_empty() {
                slug.clone()
            } else {
                normalize_polish(&name)
            };
            if let Some(existing) = map.get_mut(&key) {
                if src.priority_rank() > existing.source.priority_rank() {
                    existing.source = src;
                }
                if existing.points.is_none() {
                    existing.points = points;
                }
                if existing.slug.is_empty() && !slug.is_empty() {
                    existing.slug = slug;
                }
            } else {
                map.insert(
                    key,
                    ActiveSemesterCourse {
                        slug,
                        name,
                        points,
                        source: src,
                    },
                );
            }
        };

    // From live /timetable/ cache (semester_id == 0 or matching current_semester).
    let cur_sem_norm = inputs
        .profile
        .and_then(|p| p.current_semester.as_deref())
        .map(normalize_polish);
    for rec in inputs.semester_history {
        let is_cur = rec.semester_id == 0
            || cur_sem_norm
                .as_deref()
                .map(|c| normalize_polish(&rec.semester_name) == c)
                .unwrap_or(false);
        if is_cur {
            for c in &rec.courses {
                insert_candidate(
                    c.slug.clone(),
                    c.name.clone(),
                    c.points,
                    CourseSource::CurrentEnrolled,
                );
            }
        }
    }

    // From prototype groups_by_id.
    for g in inputs.groups_by_id.values() {
        let src = if g.is_enrolled {
            Some(CourseSource::CurrentEnrolled)
        } else if g.is_enqueued {
            Some(CourseSource::CurrentEnqueued)
        } else if g.is_pinned {
            Some(CourseSource::CurrentPinned)
        } else {
            None
        };
        if let Some(src) = src {
            let slug = g.course.slug().unwrap_or_default().to_string();
            let pts = resolve_points(
                &slug,
                &g.course.name,
                None,
                inputs,
                catalog_by_slug,
                catalog_by_name,
            );
            insert_candidate(slug, g.course.name.clone(), pts, src);
        }
    }

    // From local pending queue actions.
    for act in inputs.queued_actions {
        if !act.status.is_pending() || act.action_type != ActionType::Enqueue {
            continue;
        }
        let (slug, name) = if let Some(g) = inputs.groups_by_id.get(&act.group_id) {
            (
                g.course.slug().unwrap_or_default().to_string(),
                g.course.name.clone(),
            )
        } else {
            let slug = act
                .course_id
                .and_then(|cid| inputs.courses_catalog.iter().find(|c| c.id == cid))
                .and_then(|c| c.slug.clone())
                .unwrap_or_default();
            (slug, act.course_name.clone())
        };
        let pts = resolve_points(&slug, &name, None, inputs, catalog_by_slug, catalog_by_name);
        insert_candidate(slug, name, pts, CourseSource::LocalStaged);
    }

    map.into_values().collect()
}

fn compute_current_semester_ects(
    courses: &[ActiveSemesterCourse],
    profile: Option<&StudentProfile>,
    now_utc: DateTime<Utc>,
) -> CurrentSemesterEcts {
    let mut enrolled = 0;
    let mut enqueued = 0;
    let mut pinned = 0;
    let mut staged = 0;
    let mut unknown = Vec::new();

    for c in courses {
        match c.points {
            Some(pts) => match c.source {
                CourseSource::CurrentEnrolled => enrolled += pts,
                CourseSource::CurrentEnqueued => enqueued += pts,
                CourseSource::CurrentPinned => pinned += pts,
                CourseSource::LocalStaged => staged += pts,
                _ => {}
            },
            None => unknown.push(c.name.clone()),
        }
    }

    if let Some(official) = profile.and_then(|p| p.current_semester_ects) {
        if official > enrolled {
            enrolled = official;
        }
    }

    let limit = profile.map(|p| p.current_ects_limit(now_utc)).unwrap_or(35);
    CurrentSemesterEcts {
        enrolled_ects: enrolled,
        enqueued_ects: enqueued,
        pinned_ects: pinned,
        staged_ects: staged,
        total_planned_ects: enrolled + enqueued + pinned + staged,
        limit,
        unknown_points_courses: unknown,
    }
}

fn resolve_points(
    slug: &str,
    name: &str,
    explicit: Option<i32>,
    inputs: &StudyInputs<'_>,
    catalog_by_slug: &HashMap<&str, &CourseListItem>,
    catalog_by_name: &HashMap<String, &CourseListItem>,
) -> Option<i32> {
    explicit
        .or_else(|| {
            if !slug.is_empty() {
                inputs.course_details.get(slug).and_then(|d| d.points)
            } else {
                None
            }
        })
        .or_else(|| {
            if !slug.is_empty() {
                catalog_by_slug.get(slug).and_then(|c| c.points)
            } else {
                None
            }
        })
        .or_else(|| {
            catalog_by_name
                .get(&normalize_polish(name))
                .and_then(|c| c.points)
        })
}

fn build_zapisy_item(
    entry: &TimetableCourseEntry,
    semester: Option<String>,
    source: CourseSource,
    spec: &StudyPlanSpec,
    inputs: &StudyInputs<'_>,
    catalog_by_slug: &HashMap<&str, &CourseListItem>,
    catalog_by_name: &HashMap<String, &CourseListItem>,
) -> StudyCourseItem {
    let detail = if !entry.slug.is_empty() {
        inputs.course_details.get(&entry.slug)
    } else {
        None
    };
    let catalog = (!entry.slug.is_empty())
        .then(|| catalog_by_slug.get(entry.slug.as_str()).copied())
        .flatten()
        .or_else(|| catalog_by_name.get(&normalize_polish(&entry.name)).copied());

    let resolved_name = detail
        .map(|d| d.name.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(&entry.name)
        .to_string();

    let resolved_points = resolve_points(
        &entry.slug,
        &resolved_name,
        entry.points,
        inputs,
        catalog_by_slug,
        catalog_by_name,
    );

    let course_type = detail
        .and_then(|d| d.course_type.as_deref())
        .map(ToString::to_string)
        .or_else(|| {
            catalog
                .and_then(|c| c.course_type)
                .and_then(|id| inputs.filters.all_types.get(&id))
                .cloned()
        });

    let tags: Vec<String> = detail
        .filter(|d| !d.tags.is_empty())
        .map(|d| d.tags.clone())
        .unwrap_or_else(|| {
            catalog
                .map(|c| {
                    c.tags
                        .iter()
                        .filter_map(|id| inputs.filters.all_tags.get(id).cloned())
                        .collect()
                })
                .unwrap_or_default()
        });

    let language = detail.and_then(|d| d.language.as_deref());
    let cls = classify_course(&resolved_name, course_type.as_deref(), &tags, language);
    let category = cls.category.unwrap_or(CourseCategory::Other);

    let key = if !entry.slug.is_empty() {
        entry.slug.clone()
    } else {
        format!("name:{}", normalize_polish(&resolved_name))
    };
    let excluded = inputs
        .overrides
        .get(&key)
        .map(|o| o.excluded)
        .unwrap_or(false);

    StudyCourseItem {
        slug: key,
        name: resolved_name,
        semester,
        ects: resolved_points.unwrap_or(0),
        ects_known: resolved_points.is_some(),
        category,
        thematic_tags: cls.thematic_tags,
        specialty_tags: cls.specialty_tags,
        is_team_work: cls.is_team_work,
        is_english: cls.is_english,
        mandatory_id: cls.mandatory_id.map(ToString::to_string),
        source,
        excluded,
        deduplicated_duplicate: false,
        needs_dean_consent: spec.id.is_first_cycle() && category.needs_dean_consent_first_cycle(),
    }
}

fn summarize_totals(
    items: &[&StudyCourseItem],
    spec: &StudyPlanSpec,
) -> (i32, i32, Vec<EctsCapSummary>) {
    let raw: i32 = items.iter().map(|i| i.ects).sum();
    let mut caps = Vec::new();
    let mut deduction = 0;

    let mut check_cap = |cat: CourseCategory, cap_opt: Option<i32>| {
        if let Some(cap) = cap_opt {
            let cat_raw: i32 = items
                .iter()
                .filter(|i| i.category == cat)
                .map(|i| i.ects)
                .sum();
            let counted = cat_raw.min(cap);
            if cat_raw > cap {
                deduction += cat_raw - cap;
            }
            caps.push(EctsCapSummary {
                category: cat,
                raw_ects: cat_raw,
                counted_ects: counted,
                cap,
                exceeded: cat_raw > cap,
            });
        }
    };

    check_cap(CourseCategory::HumanitiesSocial, Some(spec.hs_cap));
    check_cap(CourseCategory::Internship, spec.internship_cap);
    check_cap(CourseCategory::Language, Some(spec.language_cap));
    check_cap(CourseCategory::Publication, spec.publication_cap);

    (raw, (raw - deduction).max(0), caps)
}

fn evaluate_requirements(
    spec: &StudyPlanSpec,
    confirmed: &[&StudyCourseItem],
    planned: &[&StudyCourseItem],
    confirmed_total_ects: i32,
    planned_total_ects: i32,
    az_exemptions: u8,
) -> Vec<RequirementResult> {
    let mut out = Vec::new();

    // 1. Total degree ECTS.
    out.push(make_threshold_req(
        "total_ects",
        RequirementGroup::Total,
        "study.req_total_ects",
        "Total ECTS for degree",
        confirmed_total_ects,
        planned_total_ects,
        spec.total_ects_required,
        RequirementUnit::Ects,
        Vec::new(),
        false,
        None,
    ));

    // 2. Mandatory courses.
    for mc in &spec.mandatory_courses {
        let conf_matches: Vec<String> = confirmed
            .iter()
            .filter(|i| i.mandatory_id.as_deref() == Some(mc.id))
            .map(|i| i.name.clone())
            .collect();
        let plan_matches: Vec<String> = planned
            .iter()
            .filter(|i| i.mandatory_id.as_deref() == Some(mc.id))
            .map(|i| i.name.clone())
            .collect();
        let c_val = i32::from(!conf_matches.is_empty());
        let p_val = i32::from(!plan_matches.is_empty());
        out.push(make_threshold_req(
            &format!("mandatory_{}", mc.id),
            RequirementGroup::Mandatory,
            &format!("study.req_mandatory_{}", mc.id),
            mc.title_pl,
            c_val,
            p_val,
            1,
            RequirementUnit::Bool,
            plan_matches,
            false,
            Some(format!("Sem {}", mc.recommended_semester)),
        ));
    }

    // 3. First-cycle vs Second-cycle category & tag rules.
    if spec.id.is_first_cycle() {
        if let Some(min_i) = spec.min_i_ects {
            let c_val: i32 = confirmed
                .iter()
                .filter(|i| i.category.is_i())
                .map(|i| i.ects)
                .sum();
            let p_items: Vec<&StudyCourseItem> = planned
                .iter()
                .copied()
                .filter(|i| i.category.is_i())
                .collect();
            let p_val: i32 = p_items.iter().map(|i| i.ects).sum();
            out.push(make_threshold_req(
                "cat_i",
                RequirementGroup::Category,
                "study.req_cat_i",
                "CS courses (I)",
                c_val,
                p_val,
                min_i,
                RequirementUnit::Ects,
                p_items.iter().map(|i| i.name.clone()).collect(),
                false,
                None,
            ));
        }

        if let Some(min_iinz) = spec.min_iinz_ects {
            let c_val: i32 = confirmed
                .iter()
                .filter(|i| i.category == CourseCategory::IInz)
                .map(|i| i.ects)
                .sum();
            let p_items: Vec<&StudyCourseItem> = planned
                .iter()
                .copied()
                .filter(|i| i.category == CourseCategory::IInz)
                .collect();
            let p_val: i32 = p_items.iter().map(|i| i.ects).sum();
            out.push(make_threshold_req(
                "cat_iinz",
                RequirementGroup::Category,
                "study.req_cat_iinz",
                "Engineering CS (Iinż)",
                c_val,
                p_val,
                min_iinz,
                RequirementUnit::Ects,
                p_items.iter().map(|i| i.name.clone()).collect(),
                false,
                None,
            ));
        }

        if let Some(min_kinz) = spec.min_kinz_ects {
            let c_val: i32 = confirmed
                .iter()
                .filter(|i| i.category == CourseCategory::KInz)
                .map(|i| i.ects)
                .sum();
            let p_items: Vec<&StudyCourseItem> = planned
                .iter()
                .copied()
                .filter(|i| i.category == CourseCategory::KInz)
                .collect();
            let p_val: i32 = p_items.iter().map(|i| i.ects).sum();
            out.push(make_threshold_req(
                "cat_kinz",
                RequirementGroup::Category,
                "study.req_cat_kinz",
                "Engineering tool courses (Kinż)",
                c_val,
                p_val,
                min_kinz,
                RequirementUnit::Ects,
                p_items.iter().map(|i| i.name.clone()).collect(),
                false,
                None,
            ));
        }

        if let Some(min_oikp) = spec.min_oikp_ects {
            let c_val: i32 = confirmed
                .iter()
                .filter(|i| i.category.is_oikp() || i.mandatory_id.is_some())
                .map(|i| i.ects)
                .sum();
            let p_val: i32 = planned
                .iter()
                .filter(|i| i.category.is_oikp() || i.mandatory_id.is_some())
                .map(|i| i.ects)
                .sum();
            out.push(make_threshold_req(
                "cat_oikp",
                RequirementGroup::Category,
                "study.req_cat_oikp",
                "O + I + K + P combined",
                c_val,
                p_val,
                min_oikp,
                RequirementUnit::Ects,
                Vec::new(),
                false,
                None,
            ));
        }

        if spec.requires_project {
            let pred = |i: &&StudyCourseItem| {
                if spec.requires_team_project {
                    i.category == CourseCategory::Project && i.is_team_work
                } else {
                    i.category == CourseCategory::Project
                }
            };
            let c_val = confirmed.iter().copied().filter(pred).count() as i32;
            let p_items: Vec<&StudyCourseItem> = planned.iter().copied().filter(pred).collect();
            let p_val = p_items.len() as i32;
            let key = if spec.requires_team_project {
                "study.req_team_project"
            } else {
                "study.req_project"
            };
            out.push(make_threshold_req(
                "project",
                RequirementGroup::Category,
                key,
                "Programming project (P)",
                c_val,
                p_val,
                1,
                RequirementUnit::Courses,
                p_items.iter().map(|i| i.name.clone()).collect(),
                false,
                None,
            ));
        }

        if spec.requires_team_work_tag {
            let c_val = confirmed.iter().filter(|i| i.is_team_work).count() as i32;
            let p_items: Vec<&StudyCourseItem> =
                planned.iter().copied().filter(|i| i.is_team_work).collect();
            let p_val = p_items.len() as i32;
            out.push(make_threshold_req(
                "team_work",
                RequirementGroup::Category,
                "study.req_team_work",
                "Teamwork activity (2019 plan)",
                c_val,
                p_val,
                1,
                RequirementUnit::Courses,
                p_items.iter().map(|i| i.name.clone()).collect(),
                false,
                None,
            ));
        }

        // Thematic 7 pool (I1, IInz, K1, KInz only; deduplicated per course).
        if let Some(min_pool) = spec.min_thematic_pool_ects {
            let core_set: HashSet<ThematicTag> = ThematicTag::core_seven().into_iter().collect();
            let in_pool = |i: &&StudyCourseItem| {
                i.category.is_thematic_eligible_first_cycle()
                    && i.thematic_tags.iter().any(|t| core_set.contains(t))
            };
            let c_val: i32 = confirmed
                .iter()
                .copied()
                .filter(in_pool)
                .map(|i| i.ects)
                .sum();
            let p_items: Vec<&StudyCourseItem> = planned.iter().copied().filter(in_pool).collect();
            let p_val: i32 = p_items.iter().map(|i| i.ects).sum();
            out.push(make_threshold_req(
                "thematic_pool",
                RequirementGroup::ThematicTag,
                "study.req_thematic_pool",
                "Thematic tags pool (I1/Iinż/K1/Kinż)",
                c_val,
                p_val,
                min_pool,
                RequirementUnit::Ects,
                p_items.iter().map(|i| i.name.clone()).collect(),
                false,
                None,
            ));

            for tag in ThematicTag::core_seven() {
                let pred = |i: &&StudyCourseItem| {
                    i.category.is_thematic_eligible_first_cycle() && i.thematic_tags.contains(&tag)
                };
                let c_cnt = confirmed.iter().copied().filter(pred).count() as i32;
                let p_items: Vec<&StudyCourseItem> = planned.iter().copied().filter(pred).collect();
                let p_cnt = p_items.len() as i32;
                out.push(make_threshold_req(
                    &format!("tag_{}", tag.code().to_ascii_lowercase()),
                    RequirementGroup::ThematicTag,
                    &format!("study.req_tag_{}", tag.code().to_ascii_lowercase()),
                    tag.label_pl(),
                    c_cnt,
                    p_cnt,
                    1,
                    RequirementUnit::Courses,
                    p_items.iter().map(|i| i.name.clone()).collect(),
                    false,
                    Some(tag.code().to_string()),
                ));
            }
        }

        if let Some(min_ps) = spec.min_proseminars {
            let c_cnt = confirmed
                .iter()
                .filter(|i| i.category == CourseCategory::Proseminar)
                .count() as i32;
            let p_items: Vec<&StudyCourseItem> = planned
                .iter()
                .copied()
                .filter(|i| i.category == CourseCategory::Proseminar)
                .collect();
            let p_cnt = p_items.len() as i32;
            out.push(make_threshold_req(
                "proseminar",
                RequirementGroup::Category,
                "study.req_proseminar",
                "Proseminar (PS)",
                c_cnt,
                p_cnt,
                min_ps as i32,
                RequirementUnit::Courses,
                p_items.iter().map(|i| i.name.clone()).collect(),
                false,
                None,
            ));
        }

        if let Some(min_owi) = spec.min_owi_ects {
            let pred = |i: &&StudyCourseItem| i.thematic_tags.contains(&ThematicTag::OWI);
            let c_val: i32 = confirmed.iter().copied().filter(pred).map(|i| i.ects).sum();
            let p_items: Vec<&StudyCourseItem> = planned.iter().copied().filter(pred).collect();
            let p_val: i32 = p_items.iter().map(|i| i.ects).sum();
            out.push(make_threshold_req(
                "tag_owi",
                RequirementGroup::ThematicTag,
                "study.req_tag_owi",
                "Intellectual Property (OWI)",
                c_val,
                p_val,
                min_owi,
                RequirementUnit::Ects,
                p_items.iter().map(|i| i.name.clone()).collect(),
                false,
                None,
            ));
        }

        if let Some(min_e) = spec.min_e_ects {
            let pred = |i: &&StudyCourseItem| i.thematic_tags.contains(&ThematicTag::E);
            let c_val: i32 = confirmed.iter().copied().filter(pred).map(|i| i.ects).sum();
            let p_items: Vec<&StudyCourseItem> = planned.iter().copied().filter(pred).collect();
            let p_val: i32 = p_items.iter().map(|i| i.ects).sum();
            out.push(make_threshold_req(
                "tag_e",
                RequirementGroup::ThematicTag,
                "study.req_tag_e",
                "Economics (E)",
                c_val,
                p_val,
                min_e,
                RequirementUnit::Ects,
                p_items.iter().map(|i| i.name.clone()).collect(),
                false,
                None,
            ));
        }

        // HS (min 5)
        let hs_c: i32 = confirmed
            .iter()
            .filter(|i| i.category == CourseCategory::HumanitiesSocial)
            .map(|i| i.ects)
            .sum();
        let hs_items: Vec<&StudyCourseItem> = planned
            .iter()
            .copied()
            .filter(|i| i.category == CourseCategory::HumanitiesSocial)
            .collect();
        let hs_p: i32 = hs_items.iter().map(|i| i.ects).sum();
        out.push(make_threshold_req(
            "hs",
            RequirementGroup::Category,
            "study.req_hs",
            "Humanities & Social (HS)",
            hs_c,
            hs_p,
            spec.min_hs_ects,
            RequirementUnit::Ects,
            hs_items.iter().map(|i| i.name.clone()).collect(),
            false,
            None,
        ));

        // Internship (external / manual)
        if let Some(min_int) = spec.min_internship_ects {
            let c_val: i32 = confirmed
                .iter()
                .filter(|i| i.category == CourseCategory::Internship)
                .map(|i| i.ects)
                .sum();
            let p_items: Vec<&StudyCourseItem> = planned
                .iter()
                .copied()
                .filter(|i| i.category == CourseCategory::Internship)
                .collect();
            let p_val: i32 = p_items.iter().map(|i| i.ects).sum();
            out.push(make_threshold_req(
                "internship",
                RequirementGroup::External,
                "study.req_internship",
                "Internship",
                c_val,
                p_val,
                min_int,
                RequirementUnit::Ects,
                p_items.iter().map(|i| i.name.clone()).collect(),
                p_items.is_empty(),
                None,
            ));
        }

        // Foreign language B2
        let lang_items: Vec<&StudyCourseItem> = planned
            .iter()
            .copied()
            .filter(|i| i.category == CourseCategory::Language)
            .collect();
        let lang_c = confirmed
            .iter()
            .filter(|i| i.category == CourseCategory::Language)
            .count() as i32;
        let lang_p = lang_items.len() as i32;
        out.push(make_threshold_req(
            "language_b2",
            RequirementGroup::External,
            "study.req_language_b2",
            "English B2",
            lang_c.min(1),
            lang_p.min(1),
            1,
            RequirementUnit::Bool,
            lang_items.iter().map(|i| i.name.clone()).collect(),
            lang_items.is_empty(),
            None,
        ));

        // Diploma thesis (10 ECTS)
        let dip_c: i32 = confirmed
            .iter()
            .filter(|i| i.category == CourseCategory::DiplomaThesis)
            .map(|i| i.ects)
            .sum();
        let dip_items: Vec<&StudyCourseItem> = planned
            .iter()
            .copied()
            .filter(|i| i.category == CourseCategory::DiplomaThesis)
            .collect();
        let dip_p: i32 = dip_items.iter().map(|i| i.ects).sum();
        out.push(make_threshold_req(
            "diploma",
            RequirementGroup::External,
            "study.req_diploma",
            "Diploma thesis & exam",
            dip_c,
            dip_p,
            spec.diploma_ects,
            RequirementUnit::Ects,
            dip_items.iter().map(|i| i.name.clone()).collect(),
            dip_items.is_empty(),
            None,
        ));
    } else {
        // Second-cycle (InfMgr2024)
        if let Some(min_i2) = spec.min_i2_ects {
            let c_val: i32 = confirmed
                .iter()
                .filter(|i| i.category == CourseCategory::I2)
                .map(|i| i.ects)
                .sum();
            let p_items: Vec<&StudyCourseItem> = planned
                .iter()
                .copied()
                .filter(|i| i.category == CourseCategory::I2)
                .collect();
            let p_val: i32 = p_items.iter().map(|i| i.ects).sum();
            out.push(make_threshold_req(
                "cat_i2",
                RequirementGroup::Category,
                "study.req_cat_i2",
                "Advanced CS (I2)",
                c_val,
                p_val,
                min_i2,
                RequirementUnit::Ects,
                p_items.iter().map(|i| i.name.clone()).collect(),
                false,
                None,
            ));
        }

        if let Some(base_az) = spec.min_az_ects {
            let target_az = (base_az - 6 * i32::from(az_exemptions.min(2))).max(0);
            let pred = |i: &&StudyCourseItem| {
                matches!(i.category, CourseCategory::I2 | CourseCategory::Seminar)
                    && i.specialty_tags.contains(&SpecialtyTag::AZ)
            };
            let c_val: i32 = confirmed.iter().copied().filter(pred).map(|i| i.ects).sum();
            let p_items: Vec<&StudyCourseItem> = planned.iter().copied().filter(pred).collect();
            let p_val: i32 = p_items.iter().map(|i| i.ects).sum();
            out.push(make_threshold_req(
                "spec_az",
                RequirementGroup::SpecialtyTag,
                "study.req_spec_az",
                "Specialty AZ",
                c_val,
                p_val,
                target_az,
                RequirementUnit::Ects,
                p_items.iter().map(|i| i.name.clone()).collect(),
                false,
                None,
            ));
        }

        if let Some(min_spn) = spec.min_sy_pd_ng_ects {
            let pred = |i: &&StudyCourseItem| {
                matches!(i.category, CourseCategory::I2 | CourseCategory::Seminar)
                    && i.specialty_tags.iter().any(|t| {
                        matches!(t, SpecialtyTag::SY | SpecialtyTag::PD | SpecialtyTag::NG)
                    })
            };
            let c_val: i32 = confirmed.iter().copied().filter(pred).map(|i| i.ects).sum();
            let p_items: Vec<&StudyCourseItem> = planned.iter().copied().filter(pred).collect();
            let p_val: i32 = p_items.iter().map(|i| i.ects).sum();
            out.push(make_threshold_req(
                "spec_sy_pd_ng",
                RequirementGroup::SpecialtyTag,
                "study.req_spec_sy_pd_ng",
                "Specialty SY / PD / NG",
                c_val,
                p_val,
                min_spn,
                RequirementUnit::Ects,
                p_items.iter().map(|i| i.name.clone()).collect(),
                false,
                None,
            ));
        }

        if let Some(min_same) = spec.min_same_specialty_ects {
            let best_for =
                |items: &[&StudyCourseItem]| -> (i32, Option<SpecialtyTag>, Vec<String>) {
                    let mut best_ects = 0;
                    let mut best_tag = None;
                    let mut best_courses = Vec::new();
                    for tag in SpecialtyTag::all() {
                        let matching: Vec<&StudyCourseItem> = items
                            .iter()
                            .copied()
                            .filter(|i| {
                                matches!(i.category, CourseCategory::I2 | CourseCategory::Seminar)
                                    && i.specialty_tags.contains(&tag)
                            })
                            .collect();
                        let sum: i32 = matching.iter().map(|i| i.ects).sum();
                        if sum > best_ects || best_tag.is_none() {
                            best_ects = sum;
                            best_tag = Some(tag);
                            best_courses = matching.iter().map(|i| i.name.clone()).collect();
                        }
                    }
                    (best_ects, best_tag, best_courses)
                };
            let (c_val, _, _) = best_for(confirmed);
            let (p_val, best_tag, best_courses) = best_for(planned);
            out.push(make_threshold_req(
                "spec_same",
                RequirementGroup::SpecialtyTag,
                "study.req_spec_same",
                "Same specialty tag (I2+S)",
                c_val,
                p_val,
                min_same,
                RequirementUnit::Ects,
                best_courses,
                false,
                best_tag.map(|t| t.code().to_string()),
            ));
        }

        if let Some(min_s) = spec.min_seminars_ects {
            let pred = |i: &&StudyCourseItem| i.category == CourseCategory::Seminar;
            let c_val: i32 = confirmed.iter().copied().filter(pred).map(|i| i.ects).sum();
            let p_items: Vec<&StudyCourseItem> = planned.iter().copied().filter(pred).collect();
            let p_val: i32 = p_items.iter().map(|i| i.ects).sum();
            out.push(make_threshold_req(
                "seminar",
                RequirementGroup::Category,
                "study.req_seminar",
                "Seminars (S)",
                c_val,
                p_val,
                min_s,
                RequirementUnit::Ects,
                p_items.iter().map(|i| i.name.clone()).collect(),
                false,
                None,
            ));
        }

        let hs_c: i32 = confirmed
            .iter()
            .filter(|i| i.category == CourseCategory::HumanitiesSocial)
            .map(|i| i.ects)
            .sum();
        let hs_items: Vec<&StudyCourseItem> = planned
            .iter()
            .copied()
            .filter(|i| i.category == CourseCategory::HumanitiesSocial)
            .collect();
        let hs_p: i32 = hs_items.iter().map(|i| i.ects).sum();
        out.push(make_threshold_req(
            "hs",
            RequirementGroup::Category,
            "study.req_hs",
            "Humanities & Social (HS)",
            hs_c,
            hs_p,
            spec.min_hs_ects,
            RequirementUnit::Ects,
            hs_items.iter().map(|i| i.name.clone()).collect(),
            false,
            None,
        ));

        if spec.requires_english_course {
            let pred = |i: &&StudyCourseItem| {
                matches!(i.category, CourseCategory::I2 | CourseCategory::Seminar) && i.is_english
            };
            let c_cnt = confirmed.iter().copied().filter(pred).count() as i32;
            let p_items: Vec<&StudyCourseItem> = planned.iter().copied().filter(pred).collect();
            let p_cnt = p_items.len() as i32;
            out.push(make_threshold_req(
                "english_i2_s",
                RequirementGroup::Category,
                "study.req_english_course",
                "English-taught I2/S course",
                c_cnt,
                p_cnt,
                1,
                RequirementUnit::Courses,
                p_items.iter().map(|i| i.name.clone()).collect(),
                false,
                None,
            ));
        }

        let lang_items: Vec<&StudyCourseItem> = planned
            .iter()
            .copied()
            .filter(|i| i.category == CourseCategory::Language)
            .collect();
        let lang_c = confirmed
            .iter()
            .filter(|i| i.category == CourseCategory::Language)
            .count() as i32;
        let lang_p = lang_items.len() as i32;
        out.push(make_threshold_req(
            "language_b2plus",
            RequirementGroup::External,
            "study.req_language_b2plus",
            "English B2+",
            lang_c.min(1),
            lang_p.min(1),
            1,
            RequirementUnit::Bool,
            lang_items.iter().map(|i| i.name.clone()).collect(),
            lang_items.is_empty(),
            None,
        ));

        let dip_c: i32 = confirmed
            .iter()
            .filter(|i| i.category == CourseCategory::DiplomaThesis)
            .map(|i| i.ects)
            .sum();
        let dip_items: Vec<&StudyCourseItem> = planned
            .iter()
            .copied()
            .filter(|i| i.category == CourseCategory::DiplomaThesis)
            .collect();
        let dip_p: i32 = dip_items.iter().map(|i| i.ects).sum();
        out.push(make_threshold_req(
            "diploma",
            RequirementGroup::External,
            "study.req_diploma",
            "Master's thesis & exam",
            dip_c,
            dip_p,
            spec.diploma_ects,
            RequirementUnit::Ects,
            dip_items.iter().map(|i| i.name.clone()).collect(),
            dip_items.is_empty(),
            None,
        ));
    }

    out
}

#[allow(clippy::too_many_arguments)]
fn make_threshold_req(
    id: &str,
    group: RequirementGroup,
    label_key: &str,
    label_fallback: &str,
    current_value: i32,
    planned_value: i32,
    target_value: i32,
    unit: RequirementUnit,
    matched_courses: Vec<String>,
    external_if_zero: bool,
    note: Option<String>,
) -> RequirementResult {
    let status = if current_value >= target_value {
        RequirementStatus::Met
    } else if planned_value >= target_value {
        RequirementStatus::MetWithPlanned
    } else if external_if_zero && planned_value == 0 {
        RequirementStatus::ExternalPending
    } else {
        RequirementStatus::Unmet
    };
    RequirementResult {
        id: id.to_string(),
        group,
        label_key: label_key.to_string(),
        label_fallback: label_fallback.to_string(),
        current_value,
        planned_value,
        target_value,
        unit,
        status,
        matched_courses,
        note,
    }
}

fn compute_semester_progress(
    spec: &StudyPlanSpec,
    profile: Option<&StudentProfile>,
    confirmed: &[&StudyCourseItem],
    planned: &[&StudyCourseItem],
) -> Option<SemesterProgressSummary> {
    let sem_str = profile?.study_semester.as_deref()?.trim();
    let sem: u8 = sem_str.parse().ok()?;
    if sem == 0 {
        return None;
    }
    let target_ects = spec.semester_target(sem);
    let min_with_deficit = (target_ects - spec.allowable_deficit).max(0);

    let non_thesis_planned: Vec<&StudyCourseItem> = planned
        .iter()
        .copied()
        .filter(|i| i.category != CourseCategory::DiplomaThesis)
        .collect();
    let (_, counted_ects_excl_thesis, _) = summarize_totals(&non_thesis_planned, spec);

    let mut overdue_mandatory = Vec::new();
    if spec.id.is_first_cycle() {
        let passed_ids: HashSet<&str> = confirmed
            .iter()
            .filter_map(|i| i.mandatory_id.as_deref())
            .collect();

        if sem >= 1 && !passed_ids.contains("logika") {
            overdue_mandatory.push("Logika dla informatyków".to_string());
        }
        if sem >= 2 {
            let sem12_ids = ["analiza_matematyczna", "algebra", "metody_programowania"];
            let passed_count = sem12_ids
                .iter()
                .filter(|id| passed_ids.contains(**id))
                .count();
            if passed_count < 2 {
                for mc in &spec.mandatory_courses {
                    if sem12_ids.contains(&mc.id) && !passed_ids.contains(mc.id) {
                        overdue_mandatory.push(mc.title_pl.to_string());
                    }
                }
            }
        }
        if sem >= 3 {
            let cutoff = sem - 2;
            for mc in &spec.mandatory_courses {
                if mc.recommended_semester <= cutoff
                    && !passed_ids.contains(mc.id)
                    && !overdue_mandatory.iter().any(|s| s == mc.title_pl)
                {
                    overdue_mandatory.push(mc.title_pl.to_string());
                }
            }
        }
    }

    Some(SemesterProgressSummary {
        study_semester: sem,
        target_ects,
        min_with_deficit,
        counted_ects_excl_thesis,
        meets_target: counted_ects_excl_thesis >= target_ects,
        meets_with_deficit: counted_ects_excl_thesis >= min_with_deficit,
        overdue_mandatory,
    })
}

#[derive(Debug, Clone)]
pub struct CandidateCourse {
    pub name: String,
    pub category: CourseCategory,
    pub ects: Option<i32>,
    pub thematic_tags: Vec<ThematicTag>,
    pub specialty_tags: Vec<SpecialtyTag>,
    pub is_team_work: bool,
    pub is_english: bool,
    pub covers_unmet_tag: bool,
}

pub fn available_courses_for_requirement(
    req: &RequirementResult,
    eval: &StudyEvaluation,
    courses_catalog: &[CourseListItem],
    filters: &FilterData,
    course_details: &HashMap<String, CourseDetail>,
) -> Vec<CandidateCourse> {
    let mut taken_names: HashSet<String> = HashSet::new();
    let mut taken_slugs: HashSet<String> = HashSet::new();
    for item in &eval.courses {
        if item.excluded {
            continue;
        }
        taken_names.insert(normalize_polish(&item.name));
        if !item.slug.is_empty() && !item.slug.starts_with("name:") {
            taken_slugs.insert(item.slug.clone());
        }
    }

    let mut unmet_core_tags: HashSet<ThematicTag> = HashSet::new();
    for tag in ThematicTag::core_seven() {
        let req_id = format!("tag_{}", tag.code().to_ascii_lowercase());
        if eval
            .requirements
            .iter()
            .any(|r| r.id == req_id && r.status == RequirementStatus::Unmet)
        {
            unmet_core_tags.insert(tag);
        }
    }

    let spec = eval.plan_id.spec();
    let core_set: HashSet<ThematicTag> = ThematicTag::core_seven().into_iter().collect();
    let mut seen_candidates: HashSet<String> = HashSet::new();
    let mut candidates: Vec<CandidateCourse> = Vec::new();

    for c in courses_catalog {
        let norm_name = normalize_polish(&c.name);
        let slug = c.slug.as_deref().or_else(|| {
            c.url
                .trim()
                .trim_end_matches('/')
                .rsplit('/')
                .next()
                .map(str::trim)
                .filter(|s| !s.is_empty())
        });
        if taken_names.contains(&norm_name) || slug.is_some_and(|s| taken_slugs.contains(s)) {
            continue;
        }
        if !seen_candidates.insert(norm_name.clone()) {
            continue;
        }

        let detail = slug.and_then(|s| course_details.get(s));
        let course_type = detail.and_then(|d| d.course_type.as_deref()).or_else(|| {
            c.course_type
                .and_then(|id| filters.all_types.get(&id).map(String::as_str))
        });
        let tags: Vec<String> = detail
            .filter(|d| !d.tags.is_empty())
            .map(|d| d.tags.clone())
            .unwrap_or_else(|| {
                c.tags
                    .iter()
                    .filter_map(|id| filters.all_tags.get(id).cloned())
                    .collect()
            });
        let language = detail.and_then(|d| d.language.as_deref());
        let ects = c.points.or_else(|| detail.and_then(|d| d.points));

        let cls = classify_course(&c.name, course_type, &tags, language);
        let category = cls.category.unwrap_or(CourseCategory::Other);

        let matches_req = match req.id.as_str() {
            "total_ects" => !(category == CourseCategory::Other && ects == Some(0)),
            id if id.starts_with("mandatory_") => {
                cls.mandatory_id == Some(&id["mandatory_".len()..])
            }
            "cat_i" => category.is_i(),
            "cat_iinz" => category == CourseCategory::IInz,
            "cat_kinz" => category == CourseCategory::KInz,
            "cat_oikp" => category.is_oikp() || cls.mandatory_id.is_some(),
            "project" => {
                if spec.requires_team_project {
                    category == CourseCategory::Project && cls.is_team_work
                } else {
                    category == CourseCategory::Project
                }
            }
            "team_work" => cls.is_team_work,
            "thematic_pool" => {
                category.is_thematic_eligible_first_cycle()
                    && cls.thematic_tags.iter().any(|t| core_set.contains(t))
            }
            "tag_rpis" => {
                category.is_thematic_eligible_first_cycle()
                    && cls.thematic_tags.contains(&ThematicTag::RPiS)
            }
            "tag_io" => {
                category.is_thematic_eligible_first_cycle()
                    && cls.thematic_tags.contains(&ThematicTag::IO)
            }
            "tag_pipo" => {
                category.is_thematic_eligible_first_cycle()
                    && cls.thematic_tags.contains(&ThematicTag::PiPO)
            }
            "tag_ask" => {
                category.is_thematic_eligible_first_cycle()
                    && cls.thematic_tags.contains(&ThematicTag::ASK)
            }
            "tag_so" => {
                category.is_thematic_eligible_first_cycle()
                    && cls.thematic_tags.contains(&ThematicTag::SO)
            }
            "tag_sk" => {
                category.is_thematic_eligible_first_cycle()
                    && cls.thematic_tags.contains(&ThematicTag::SK)
            }
            "tag_bd" => {
                category.is_thematic_eligible_first_cycle()
                    && cls.thematic_tags.contains(&ThematicTag::BD)
            }
            "tag_owi" => cls.thematic_tags.contains(&ThematicTag::OWI),
            "tag_e" => cls.thematic_tags.contains(&ThematicTag::E),
            "proseminar" => category == CourseCategory::Proseminar,
            "hs" => category == CourseCategory::HumanitiesSocial,
            "cat_i2" => category == CourseCategory::I2,
            "spec_az" => {
                matches!(category, CourseCategory::I2 | CourseCategory::Seminar)
                    && cls.specialty_tags.contains(&SpecialtyTag::AZ)
            }
            "spec_sy_pd_ng" => {
                matches!(category, CourseCategory::I2 | CourseCategory::Seminar)
                    && cls.specialty_tags.iter().any(|t| {
                        matches!(t, SpecialtyTag::SY | SpecialtyTag::PD | SpecialtyTag::NG)
                    })
            }
            "spec_same" => {
                matches!(category, CourseCategory::I2 | CourseCategory::Seminar)
                    && !cls.specialty_tags.is_empty()
            }
            "seminar" => category == CourseCategory::Seminar,
            "english_i2_s" => {
                matches!(category, CourseCategory::I2 | CourseCategory::Seminar) && cls.is_english
            }
            "internship" => category == CourseCategory::Internship,
            "language_b2" | "language_b2plus" => category == CourseCategory::Language,
            "diploma" => category == CourseCategory::DiplomaThesis,
            _ => false,
        };

        if !matches_req {
            continue;
        }

        let covers_unmet_tag = cls
            .thematic_tags
            .iter()
            .any(|t| unmet_core_tags.contains(t));
        candidates.push(CandidateCourse {
            name: c.name.clone(),
            category,
            ects,
            thematic_tags: cls.thematic_tags,
            specialty_tags: cls.specialty_tags,
            is_team_work: cls.is_team_work,
            is_english: cls.is_english,
            covers_unmet_tag,
        });
    }

    let first_cycle = spec.id.is_first_cycle();
    let is_thematic_pool = req.id == "thematic_pool";
    candidates.sort_by(|a, b| {
        let a_dean = first_cycle && a.category.needs_dean_consent_first_cycle();
        let b_dean = first_cycle && b.category.needs_dean_consent_first_cycle();
        a_dean
            .cmp(&b_dean)
            .then_with(|| {
                if is_thematic_pool {
                    b.covers_unmet_tag.cmp(&a.covers_unmet_tag)
                } else {
                    std::cmp::Ordering::Equal
                }
            })
            .then_with(|| b.ects.unwrap_or(-1).cmp(&a.ects.unwrap_or(-1)))
            .then_with(|| normalize_polish(&a.name).cmp(&normalize_polish(&b.name)))
    });

    candidates
}
