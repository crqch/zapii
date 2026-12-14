use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};

use crate::api::models::{CourseListItem, GroupJson, StudentProfile};
use crate::auth::store::PersistedSession;
use crate::queue::model::{ValidationReport, ValidationWarning};
use crate::storage::db::{ActionType, QueuedActionRecord, TriggerKind};

pub fn validate_queue(
    actions: &[QueuedActionRecord],
    groups_cache: &HashMap<i64, GroupJson>,
    courses_cache: &HashMap<i64, CourseListItem>,
    profile: Option<&StudentProfile>,
    session: Option<&PersistedSession>,
    now_utc: DateTime<Utc>,
) -> ValidationReport {
    let mut warnings = Vec::new();
    let ects_limit = profile.map(|p| p.current_ects_limit(now_utc)).unwrap_or(35);

    // Map course_url/slug -> points from courses_cache.
    let mut points_by_id: HashMap<i64, i32> = HashMap::new();
    let mut points_by_slug: HashMap<String, i32> = HashMap::new();
    let mut points_by_name: HashMap<String, i32> = HashMap::new();
    for c in courses_cache.values() {
        if let Some(pts) = c.points {
            points_by_id.insert(c.id, pts);
            if let Some(slug) = &c.slug {
                points_by_slug.insert(slug.clone(), pts);
            }
            points_by_name.insert(c.name.clone(), pts);
        }
    }

    // Track courses currently enrolled in (deduplicated per course, matching projektzapisy).
    let mut enrolled_courses: HashMap<String, i32> = HashMap::new();
    let mut enrolled_groups: Vec<&GroupJson> = Vec::new();
    for g in groups_cache.values() {
        if g.is_enrolled {
            enrolled_groups.push(g);
            let course_key = g
                .course
                .slug()
                .map(ToString::to_string)
                .unwrap_or_else(|| g.course.name.clone());
            let pts = g
                .course
                .slug()
                .and_then(|s| points_by_slug.get(s).copied())
                .or_else(|| points_by_name.get(&g.course.name).copied())
                .unwrap_or(0);
            enrolled_courses.entry(course_key).or_insert(pts);
        }
    }

    let current_ects: i32 = enrolled_courses
        .values()
        .sum::<i32>()
        .max(profile.and_then(|p| p.current_semester_ects).unwrap_or(0));

    let pending_actions: Vec<&QueuedActionRecord> =
        actions.iter().filter(|a| a.status.is_pending()).collect();

    // Check duplicates, auto_enrollment, missing opening time, and session expiry.
    let mut seen_groups: HashSet<i64> = HashSet::new();
    let mut staged_courses: HashMap<String, i32> = HashMap::new();

    for act in &pending_actions {
        if !seen_groups.insert(act.group_id) {
            warnings.push(ValidationWarning::DuplicateGroup {
                group_id: act.group_id,
            });
        }

        if let Some(g) = groups_cache.get(&act.group_id) {
            if g.auto_enrollment && act.action_type == ActionType::Enqueue {
                warnings.push(ValidationWarning::AutoEnrollmentGroup {
                    group_id: act.group_id,
                });
            }

            if act.action_type == ActionType::Enqueue {
                let course_key = g
                    .course
                    .slug()
                    .map(ToString::to_string)
                    .unwrap_or_else(|| g.course.name.clone());
                if !enrolled_courses.contains_key(&course_key) {
                    let pts = act
                        .course_id
                        .and_then(|cid| points_by_id.get(&cid).copied())
                        .or_else(|| g.course.slug().and_then(|s| points_by_slug.get(s).copied()))
                        .or_else(|| points_by_name.get(&g.course.name).copied())
                        .unwrap_or(0);
                    staged_courses.entry(course_key).or_insert(pts);
                }
            }
        } else if act.action_type == ActionType::Enqueue {
            let course_key = act
                .course_id
                .map(|id| id.to_string())
                .unwrap_or_else(|| act.course_name.clone());
            if !enrolled_courses.contains_key(&course_key) {
                let pts = act
                    .course_id
                    .and_then(|cid| points_by_id.get(&cid).copied())
                    .or_else(|| points_by_name.get(&act.course_name).copied())
                    .unwrap_or(0);
                staged_courses.entry(course_key).or_insert(pts);
            }
        }

        if matches!(act.trigger, TriggerKind::AutoOpeningTime) && act.resolved_target_time.is_none()
        {
            warnings.push(ValidationWarning::MissingOpeningTime {
                group_id: act.group_id,
            });
        }

        if let (Some(sess), Some(opens)) = (session, act.resolved_target_time) {
            if sess.expires_before(opens) {
                warnings.push(ValidationWarning::SessionExpiresBeforeOpening {
                    expires: sess.estimated_expiry(),
                    opens,
                });
            }
        }
    }

    let staged_added_ects: i32 = staged_courses.values().sum();
    let projected_total_ects = current_ects + staged_added_ects;
    if projected_total_ects > ects_limit && staged_added_ects > 0 {
        warnings.push(ValidationWarning::EctsLimitExceeded {
            current: current_ects,
            staged: staged_added_ects,
            total: projected_total_ects,
            limit: ects_limit,
        });
    }

    // Time conflict checks: pending enqueue vs enrolled, and pending enqueue vs pending enqueue
    // (skipping pairs in the same preference chain).
    let pending_enqueues: Vec<&QueuedActionRecord> = pending_actions
        .iter()
        .copied()
        .filter(|a| a.action_type == ActionType::Enqueue)
        .collect();

    for act in &pending_enqueues {
        let Some(g_a) = groups_cache.get(&act.group_id) else {
            continue;
        };
        for g_enr in &enrolled_groups {
            if g_a.conflicts_with(g_enr) {
                warnings.push(ValidationWarning::TimeConflict {
                    group_a: g_a.id,
                    group_b: g_enr.id,
                    details: format!("{} vs {}", g_a.course.name, g_enr.course.name),
                });
            }
        }
    }

    for i in 0..pending_enqueues.len() {
        for j in (i + 1)..pending_enqueues.len() {
            let a = pending_enqueues[i];
            let b = pending_enqueues[j];
            if a.chain_id.is_some() && a.chain_id == b.chain_id {
                continue;
            }
            if let (Some(g_a), Some(g_b)) =
                (groups_cache.get(&a.group_id), groups_cache.get(&b.group_id))
            {
                if g_a.conflicts_with(g_b) {
                    warnings.push(ValidationWarning::TimeConflict {
                        group_a: g_a.id,
                        group_b: g_b.id,
                        details: format!("{} vs {}", g_a.course.name, g_b.course.name),
                    });
                }
            }
        }
    }

    ValidationReport {
        current_ects,
        staged_added_ects,
        projected_total_ects,
        ects_limit,
        warnings,
    }
}
