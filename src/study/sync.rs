use std::collections::{HashMap, HashSet};

use chrono::Utc;
use serde::{Deserialize, Serialize};

use crate::api::client::{ApiError, ZapisyClient};
use crate::api::models::{
    CourseDetail, CourseListItem, FilterData, GroupJson, SemesterRef, StudentProfile,
};
use crate::config::StudyConfig;
use crate::storage::db::{Database, QueuedActionRecord, SemesterHistoryRecord};
use crate::study::classifier::normalize_polish;
use crate::study::evaluator::{evaluate_study_plan, EvaluationScope, StudyEvaluation, StudyInputs};
use crate::study::plans::StudyPlanId;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SyncHistoryResult {
    pub semesters_checked: usize,
    pub semesters_fetched: usize,
    pub semesters_failed: usize,
    pub courses_enriched: usize,
    pub total_courses: usize,
    pub known_semesters: Vec<SemesterRef>,
}

const KV_KNOWN_SEMESTERS: &str = "known_semesters";

pub fn load_known_semesters(db: &Database) -> Vec<SemesterRef> {
    let mut by_id: HashMap<i64, SemesterRef> = HashMap::new();
    let history = db.load_semester_history().unwrap_or_default();
    let empty_ids: HashSet<i64> = history
        .iter()
        .filter(|rec| rec.semester_id > 0 && rec.courses.is_empty())
        .map(|rec| rec.semester_id)
        .collect();

    if let Ok(Some(raw)) = db.get_kv(KV_KNOWN_SEMESTERS) {
        if let Ok(list) = serde_json::from_str::<Vec<SemesterRef>>(&raw) {
            for s in list {
                if s.id > 0 && !empty_ids.contains(&s.id) {
                    by_id.insert(s.id, s);
                }
            }
        }
    }

    for rec in history {
        if rec.semester_id > 0 && !rec.courses.is_empty() {
            by_id.entry(rec.semester_id).or_insert_with(|| SemesterRef {
                id: rec.semester_id,
                name: rec.semester_name,
            });
        }
    }

    let mut out: Vec<SemesterRef> = by_id.into_values().collect();
    out.sort_by_key(|s| std::cmp::Reverse(s.id));
    out
}

pub fn merge_known_semesters(db: &Database, incoming: &[SemesterRef]) -> Vec<SemesterRef> {
    let empty_ids: HashSet<i64> = db
        .load_semester_history()
        .unwrap_or_default()
        .into_iter()
        .filter(|rec| rec.semester_id > 0 && rec.courses.is_empty())
        .map(|rec| rec.semester_id)
        .collect();

    let mut by_id: HashMap<i64, SemesterRef> = load_known_semesters(db)
        .into_iter()
        .map(|s| (s.id, s))
        .collect();

    for s in incoming {
        if s.id <= 0 || empty_ids.contains(&s.id) {
            continue;
        }
        match by_id.get_mut(&s.id) {
            Some(existing) => {
                if !s.name.trim().is_empty()
                    && (existing.name.trim().is_empty() || existing.name.starts_with("Semester #"))
                {
                    existing.name = s.name.clone();
                }
            }
            None => {
                by_id.insert(s.id, s.clone());
            }
        }
    }

    by_id.retain(|id, _| !empty_ids.contains(id));

    let mut out: Vec<SemesterRef> = by_id.into_values().collect();
    out.sort_by_key(|s| std::cmp::Reverse(s.id));
    if let Ok(json) = serde_json::to_string(&out) {
        let _ = db.set_kv(KV_KNOWN_SEMESTERS, &json);
    }
    out
}

pub async fn sync_study_history(
    client: &ZapisyClient,
    db: &Database,
    all_semesters: bool,
    force_refresh: bool,
) -> Result<SyncHistoryResult, ApiError> {
    let current_tt = client.fetch_timetable(None).await?;
    let current_sem_name = current_tt
        .current_semester
        .clone()
        .unwrap_or_else(|| "Current".to_string());

    let matched_current_id = current_tt
        .semesters
        .iter()
        .find(|s| normalize_polish(&s.name) == normalize_polish(&current_sem_name))
        .map(|s| s.id)
        .unwrap_or(0);

    let current_rec = SemesterHistoryRecord {
        semester_id: matched_current_id,
        semester_name: current_sem_name.clone(),
        total_ects: current_tt.total_ects,
        courses: current_tt.courses.clone(),
    };
    let _ = db.save_semester_history(&current_rec);
    update_catalog_from_entries(db, &current_tt.courses);

    let cached_history: HashMap<i64, SemesterHistoryRecord> = db
        .load_semester_history()
        .unwrap_or_default()
        .into_iter()
        .map(|r| (r.semester_id, r))
        .collect();

    let mut semesters_checked = 1usize;
    let mut semesters_fetched = 1usize;
    let mut semesters_failed = 0usize;
    let mut consecutive_empty = 0usize;
    let current_has_entries = !current_tt.courses.is_empty() || !current_tt.groups.is_empty();
    let mut non_empty_seen = current_has_entries;
    let mut discovered_semesters: Vec<SemesterRef> = Vec::new();
    if matched_current_id > 0 && current_has_entries {
        discovered_semesters.push(SemesterRef {
            id: matched_current_id,
            name: current_sem_name.clone(),
        });
    }

    // Zapisy lists visible semesters; sort descending by ID (newest first).
    let mut sem_refs = current_tt.semesters.clone();
    sem_refs.sort_by_key(|a| std::cmp::Reverse(a.id));

    for sref in &sem_refs {
        if (matched_current_id > 0 && sref.id == matched_current_id)
            || normalize_polish(&sref.name) == normalize_polish(&current_sem_name)
        {
            continue;
        }
        semesters_checked += 1;

        let cached_opt = if !force_refresh {
            cached_history.get(&sref.id)
        } else {
            None
        };

        let (rec, fetched_had_groups) = if let Some(cached) = cached_opt {
            (cached.clone(), false)
        } else {
            match client.fetch_timetable(Some(sref.id)).await {
                Ok(page) => {
                    semesters_fetched += 1;
                    let had_groups = !page.groups.is_empty();
                    let rec = SemesterHistoryRecord {
                        semester_id: sref.id,
                        semester_name: sref.name.clone(),
                        total_ects: page.total_ects,
                        courses: page.courses,
                    };
                    let _ = db.save_semester_history(&rec);
                    update_catalog_from_entries(db, &rec.courses);
                    (rec, had_groups)
                }
                Err(ApiError::AuthRequired) => return Err(ApiError::AuthRequired),
                Err(err) => {
                    tracing::warn!(
                        semester_id = sref.id,
                        semester = %sref.name,
                        "Failed to fetch visible semester timetable: {err}"
                    );
                    semesters_failed += 1;
                    continue;
                }
            }
        };

        let has_entries = !rec.courses.is_empty() || fetched_had_groups;
        if !has_entries {
            consecutive_empty += 1;
        } else {
            non_empty_seen = true;
            consecutive_empty = 0;
            discovered_semesters.push(sref.clone());
        }
    }

    // Probe older semesters not listed in the dropdown (`visible=False` on Zapisy).
    let min_visible_id = sem_refs
        .iter()
        .map(|s| s.id)
        .filter(|&id| id > 0)
        .chain((matched_current_id > 0).then_some(matched_current_id))
        .min();

    if let Some(start_id) = min_visible_id {
        let max_probes = if all_semesters { 24 } else { 12 };
        let mut consecutive_errors = 0usize;
        for offset in 1..=max_probes {
            let probe_id = start_id - offset;
            if probe_id <= 0 {
                break;
            }

            let cached_opt = if !force_refresh {
                cached_history.get(&probe_id)
            } else {
                None
            };

            if let Some(cached) = cached_opt {
                semesters_checked += 1;
                consecutive_errors = 0;
                if !cached.courses.is_empty() {
                    non_empty_seen = true;
                    consecutive_empty = 0;
                    discovered_semesters.push(SemesterRef {
                        id: probe_id,
                        name: cached.semester_name.clone(),
                    });
                } else {
                    consecutive_empty += 1;
                }
            } else {
                match client.fetch_timetable(Some(probe_id)).await {
                    Ok(page) => {
                        consecutive_errors = 0;
                        semesters_checked += 1;
                        semesters_fetched += 1;
                        let sem_name = page
                            .current_semester
                            .clone()
                            .unwrap_or_else(|| format!("Semester #{probe_id}"));
                        let has_entries = !page.courses.is_empty() || !page.groups.is_empty();
                        let rec = SemesterHistoryRecord {
                            semester_id: probe_id,
                            semester_name: sem_name.clone(),
                            total_ects: page.total_ects,
                            courses: page.courses,
                        };
                        let _ = db.save_semester_history(&rec);
                        update_catalog_from_entries(db, &rec.courses);
                        if has_entries {
                            non_empty_seen = true;
                            consecutive_empty = 0;
                            discovered_semesters.push(SemesterRef {
                                id: probe_id,
                                name: sem_name,
                            });
                        } else {
                            consecutive_empty += 1;
                        }
                    }
                    Err(ApiError::AuthRequired) => return Err(ApiError::AuthRequired),
                    Err(ApiError::NotFound(_)) => break,
                    Err(err) => {
                        tracing::warn!(
                            semester_id = probe_id,
                            "Failed to probe older semester timetable: {err}"
                        );
                        semesters_failed += 1;
                        consecutive_errors += 1;
                        if consecutive_errors >= 2 {
                            break;
                        }
                        continue;
                    }
                }
            }

            if !all_semesters
                && ((non_empty_seen && consecutive_empty >= 3)
                    || (!non_empty_seen && consecutive_empty >= 6))
            {
                break;
            }
        }
    }

    let known_semesters = merge_known_semesters(db, &discovered_semesters);

    // Collect all unique slugs across cached history + active prototype groups.
    let mut slugs: HashSet<String> = HashSet::new();
    let all_history = db.load_semester_history().unwrap_or_default();
    for rec in &all_history {
        for c in &rec.courses {
            if !c.slug.is_empty() {
                slugs.insert(c.slug.clone());
            }
        }
    }
    if let Ok(groups) = db.load_groups_cache() {
        for g in groups.values() {
            if g.is_enrolled || g.is_enqueued || g.is_pinned {
                if let Some(s) = g.course.slug() {
                    slugs.insert(s.to_string());
                }
            }
        }
    }

    let existing_details = db.load_all_course_details().unwrap_or_default();
    let mut courses_enriched = 0usize;

    for slug in &slugs {
        if !force_refresh && existing_details.contains_key(slug) {
            continue;
        }
        if let Ok(detail) = client.fetch_course_detail(slug).await {
            let _ = db.save_course_detail(&detail);
            update_catalog_from_detail(db, &detail);
            courses_enriched += 1;
        }
    }

    Ok(SyncHistoryResult {
        semesters_checked,
        semesters_fetched,
        semesters_failed,
        courses_enriched,
        total_courses: slugs.len(),
        known_semesters,
    })
}

fn update_catalog_from_entries(
    db: &Database,
    entries: &[crate::api::models::TimetableCourseEntry],
) {
    let Ok(catalog) = db.load_courses_cache() else {
        return;
    };
    for e in entries {
        if e.slug.is_empty() && e.points.is_none() {
            continue;
        }
        let found = catalog.iter().find(|c| {
            (!e.slug.is_empty() && c.slug.as_deref() == Some(e.slug.as_str()))
                || normalize_polish(&c.name) == normalize_polish(&e.name)
        });
        if let Some(c) = found {
            let slug_opt = (!e.slug.is_empty()).then_some(e.slug.as_str());
            let _ = db.update_course_metadata(c.id, e.points, slug_opt);
        }
    }
}

fn update_catalog_from_detail(db: &Database, detail: &CourseDetail) {
    let Ok(catalog) = db.load_courses_cache() else {
        return;
    };
    let found = catalog.iter().find(|c| {
        c.slug.as_deref() == Some(detail.slug.as_str())
            || normalize_polish(&c.name) == normalize_polish(&detail.name)
    });
    if let Some(c) = found {
        let _ = db.update_course_metadata(c.id, detail.points, Some(&detail.slug));
    }
}

pub struct StudyEvalContext<'a> {
    pub db: &'a Database,
    pub study_cfg: &'a StudyConfig,
    pub plan_cli_override: Option<StudyPlanId>,
    pub scope_override: Option<EvaluationScope>,
    pub profile: Option<&'a StudentProfile>,
    pub courses_catalog: &'a [CourseListItem],
    pub filters: &'a FilterData,
    pub groups_by_id: &'a HashMap<i64, GroupJson>,
    pub queued_actions: &'a [QueuedActionRecord],
}

pub fn build_study_evaluation(ctx: &StudyEvalContext<'_>) -> StudyEvaluation {
    let kv_plan = ctx
        .db
        .get_kv("study_plan_id")
        .ok()
        .flatten()
        .and_then(|s| StudyPlanId::parse(&s));
    let cfg_plan = if ctx.study_cfg.plan.eq_ignore_ascii_case("auto") {
        None
    } else {
        StudyPlanId::parse(&ctx.study_cfg.plan)
    };
    let plan_override = ctx.plan_cli_override.or(kv_plan).or(cfg_plan);

    let kv_scope = ctx
        .db
        .get_kv("study_scope")
        .ok()
        .flatten()
        .and_then(|s| EvaluationScope::parse(&s));
    let scope = ctx
        .scope_override
        .or(kv_scope)
        .unwrap_or(if ctx.study_cfg.include_planned {
            EvaluationScope::WithPlanned
        } else {
            EvaluationScope::WithEnrolled
        });

    let course_details = ctx.db.load_all_course_details().unwrap_or_default();
    let semester_history = ctx.db.load_semester_history().unwrap_or_default();
    let manual_credits = ctx.db.list_manual_credits().unwrap_or_default();
    let overrides = ctx.db.list_course_overrides().unwrap_or_default();

    evaluate_study_plan(&StudyInputs {
        plan_override,
        scope,
        az_exemptions: ctx.study_cfg.az_exemptions,
        now_utc: Utc::now(),
        profile: ctx.profile,
        courses_catalog: ctx.courses_catalog,
        filters: ctx.filters,
        groups_by_id: ctx.groups_by_id,
        queued_actions: ctx.queued_actions,
        course_details: &course_details,
        semester_history: &semester_history,
        manual_credits: &manual_credits,
        overrides: &overrides,
    })
}
