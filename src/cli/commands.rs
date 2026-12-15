use std::io::{self, Write};
use std::sync::Arc;

use anyhow::{bail, Context};
use chrono::{DateTime, Utc};
use clap::CommandFactory;
use serde_json::json;
use tokio::sync::watch;

use crate::api::client::{ApiError, ZapisyClient};
use crate::api::export::{groups_to_csv, groups_to_ics};
use crate::api::models::{CourseListItem, PrototypeAction, StudentProfile};
use crate::auth::AuthService;
use crate::cli::{
    AuthSubcommand, Cli, Commands, ConfigSubcommand, CoursesSubcommand, CreditsSubcommand,
    GroupsSubcommand, NotificationsSubcommand, PlanArgs, PlanSubcommand, QueueSubcommand,
};
use crate::config::theme::Theme;
use crate::config::{AppPaths, AuthMethod, Config};
use crate::i18n::{I18n, Locale};
use crate::queue::{QueueManager, StageActionParams};
use crate::storage::db::{ActionType, Database, NewManualCredit, TriggerKind};
use crate::study::{
    build_study_evaluation, merge_known_semesters, parse_manual_category, sync_study_history,
    EvaluationScope, RequirementStatus, RequirementUnit, StudyEvalContext, StudyEvaluation,
    StudyPlanId,
};

pub struct AppRuntime {
    pub paths: AppPaths,
    pub config: Config,
    pub i18n: I18n,
    pub client: Arc<ZapisyClient>,
    pub auth: AuthService,
    pub db: Arc<Database>,
    pub queue: QueueManager,
}

pub fn write_completions(shell: clap_complete::Shell) -> anyhow::Result<()> {
    let mut app = Cli::command();
    let mut buf = Vec::new();
    clap_complete::generate(shell, &mut app, "zapii", &mut buf);
    match io::stdout().write_all(&buf) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        Err(err) => Err(err.into()),
    }
}

pub async fn execute_cli(cli: Cli, rt: &mut AppRuntime) -> anyhow::Result<()> {
    let json_mode = cli.json;
    let Some(cmd) = cli.command else {
        return Ok(());
    };

    match cmd {
        Commands::Tui => Ok(()),
        Commands::Completions { shell } => write_completions(shell),
        Commands::Config(cfg_args) => match cfg_args.action {
            ConfigSubcommand::Path => {
                if json_mode {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&json!({
                            "config_file": rt.paths.config_file,
                            "db_file": rt.paths.db_file,
                            "log_dir": rt.paths.log_dir,
                            "locales_dir": rt.paths.locales_dir,
                        }))?
                    );
                } else {
                    println!("config:  {}", rt.paths.config_file.display());
                    println!("db:      {}", rt.paths.db_file.display());
                    println!("logs:    {}", rt.paths.log_dir.display());
                    println!("locales: {}", rt.paths.locales_dir.display());
                }
                Ok(())
            }
            ConfigSubcommand::Init { force } => {
                if force {
                    rt.config.write_default_force(&rt.paths)?;
                } else {
                    rt.config.write_default_if_missing(&rt.paths)?;
                }
                if json_mode {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&json!({
                            "saved": rt.paths.config_file,
                        }))?
                    );
                } else {
                    println!(
                        "{}",
                        rt.i18n.tf(
                            "cli.saved_config",
                            &[("path", &rt.paths.config_file.display().to_string())]
                        )
                    );
                }
                Ok(())
            }
            ConfigSubcommand::Set { key, value } => {
                match key.to_ascii_lowercase().as_str() {
                    "theme" => {
                        let canonical = Theme::find_preset(&value).ok_or_else(|| {
                            anyhow::anyhow!(
                                "Unknown theme '{}'. Available: {}",
                                value,
                                Theme::available_presets().join(", ")
                            )
                        })?;
                        rt.config.ui.theme = canonical.to_string();
                        rt.config.save(&rt.paths)?;
                        let _ = rt.db.set_kv("ui_theme", canonical);
                        if json_mode {
                            println!(
                                "{}",
                                serde_json::to_string_pretty(&json!({
                                    "key": "theme",
                                    "value": canonical,
                                    "config": rt.paths.config_file,
                                }))?
                            );
                        } else {
                            println!(
                                "theme = {canonical} (saved to {})",
                                rt.paths.config_file.display()
                            );
                        }
                    }
                    "language" | "lang" | "locale" => {
                        let stored = if value.eq_ignore_ascii_case("auto") {
                            "auto".to_string()
                        } else {
                            let parsed = Locale::parse(&value).ok_or_else(|| {
                                anyhow::anyhow!("Unknown locale '{}'. Use en, pl, or auto.", value)
                            })?;
                            parsed.as_code().to_string()
                        };
                        rt.config.general.language = stored.clone();
                        rt.config.save(&rt.paths)?;
                        if stored == "auto" {
                            let _ = rt.db.delete_kv("ui_language");
                        } else {
                            let _ = rt.db.set_kv("ui_language", &stored);
                        }
                        if json_mode {
                            println!(
                                "{}",
                                serde_json::to_string_pretty(&json!({
                                    "key": "language",
                                    "value": stored,
                                    "config": rt.paths.config_file,
                                }))?
                            );
                        } else {
                            println!(
                                "language = {stored} (saved to {})",
                                rt.paths.config_file.display()
                            );
                        }
                    }
                    other => {
                        bail!("Unsupported config key '{other}'. Supported keys: theme, language")
                    }
                }
                Ok(())
            }
        },
        Commands::Auth(auth_args) => handle_auth(auth_args.action, rt, json_mode).await,
        Commands::Profile => {
            let profile = rt.client.fetch_profile().await?;
            let _ = rt.db.save_profile_cache(&profile);
            if json_mode {
                println!("{}", serde_json::to_string_pretty(&profile)?);
            } else {
                print_profile(&profile, &rt.i18n);
                let courses = rt.db.load_courses_cache().unwrap_or_default();
                let filters = rt
                    .db
                    .load_filters_cache()
                    .ok()
                    .flatten()
                    .unwrap_or_default();
                let groups = rt.db.load_groups_cache().unwrap_or_default();
                let actions = rt.queue.list_actions().unwrap_or_default();
                let eval = build_study_evaluation(&StudyEvalContext {
                    db: &rt.db,
                    study_cfg: &rt.config.study,
                    plan_cli_override: None,
                    scope_override: None,
                    profile: Some(&profile),
                    courses_catalog: &courses,
                    filters: &filters,
                    groups_by_id: &groups,
                    queued_actions: &actions,
                });
                println!(
                    "{}",
                    rt.i18n.tf(
                        "study.current_sem_ects",
                        &[
                            ("enrolled", &eval.current_semester.enrolled_ects.to_string()),
                            (
                                "planned",
                                &(eval.current_semester.enqueued_ects
                                    + eval.current_semester.pinned_ects
                                    + eval.current_semester.staged_ects)
                                    .to_string()
                            ),
                            ("limit", &eval.current_semester.limit.to_string()),
                        ]
                    )
                );
                println!(
                    "{}",
                    rt.i18n.tf(
                        "study.total_ects_summary",
                        &[
                            ("counted", &eval.total_ects_counted.to_string()),
                            ("target", &eval.total_ects_target.to_string()),
                            ("raw", &eval.total_ects_raw.to_string()),
                        ]
                    )
                );
            }
            Ok(())
        }
        Commands::Courses(c_args) => match c_args.action {
            CoursesSubcommand::List {
                search,
                tag,
                effect,
                course_type,
                first_year,
                refresh,
            } => {
                let (mut courses, filters) = if !refresh {
                    let cached = rt.db.load_courses_cache().unwrap_or_default();
                    let f = rt.db.load_filters_cache().ok().flatten();
                    if !cached.is_empty() && f.is_some() {
                        (cached, f.unwrap_or_default())
                    } else {
                        sync_prototype_to_cache(rt).await?
                    }
                } else {
                    sync_prototype_to_cache(rt).await?
                };

                if let Some(q) = &search {
                    let ql = q.to_ascii_lowercase();
                    courses.retain(|c| c.name.to_ascii_lowercase().contains(&ql));
                }
                if first_year {
                    courses.retain(|c| c.recommended_for_first_year);
                }
                if let Some(t) = &tag {
                    let tl = t.to_ascii_lowercase();
                    let matching_ids: Vec<i64> = filters
                        .all_tags
                        .iter()
                        .filter(|(_, name)| name.to_ascii_lowercase().contains(&tl))
                        .map(|(&id, _)| id)
                        .collect();
                    courses.retain(|c| c.tags.iter().any(|id| matching_ids.contains(id)));
                }
                if let Some(ef) = &effect {
                    let efl = ef.to_ascii_lowercase();
                    let matching_ids: Vec<i64> = filters
                        .all_effects
                        .iter()
                        .filter(|(_, name)| name.to_ascii_lowercase().contains(&efl))
                        .map(|(&id, _)| id)
                        .collect();
                    courses.retain(|c| c.effects.iter().any(|id| matching_ids.contains(id)));
                }
                if let Some(ct) = &course_type {
                    let ctl = ct.to_ascii_lowercase();
                    let matching_ids: Vec<i64> = filters
                        .all_types
                        .iter()
                        .filter(|(_, name)| name.to_ascii_lowercase().contains(&ctl))
                        .map(|(&id, _)| id)
                        .collect();
                    courses.retain(|c| {
                        c.course_type
                            .map(|id| matching_ids.contains(&id))
                            .unwrap_or(false)
                    });
                }

                if json_mode {
                    println!("{}", serde_json::to_string_pretty(&courses)?);
                } else {
                    for c in &courses {
                        let owner = c
                            .owner
                            .and_then(|id| filters.owner_name(id))
                            .unwrap_or_else(|| "-".to_string());
                        let ects = c
                            .points
                            .map(|p| format!("{p} ECTS"))
                            .unwrap_or_else(|| "-".to_string());
                        println!("[{:>4}] {:<48} | {:<24} | {}", c.id, c.name, owner, ects);
                    }
                }
                Ok(())
            }
            CoursesSubcommand::Show { target } => {
                if let Ok(cid) = target.parse::<i64>() {
                    let groups = rt.client.fetch_course_groups(cid).await?;
                    let _ = rt.db.upsert_groups_cache(Some(cid), &groups);
                    let slug = groups
                        .first()
                        .and_then(|g| g.course.slug())
                        .map(ToString::to_string);
                    let detail = if let Some(s) = slug {
                        let d = rt.client.fetch_course_detail(&s).await.ok();
                        if let Some(ref det) = d {
                            let _ = rt.db.update_course_metadata(cid, det.points, Some(&s));
                        }
                        d
                    } else {
                        None
                    };
                    if json_mode {
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&json!({
                                "course_id": cid,
                                "detail": detail,
                                "groups": groups,
                            }))?
                        );
                    } else {
                        if let Some(ref d) = detail {
                            println!(
                                "{} ({}) — {} ECTS",
                                d.name,
                                d.semester_short.as_deref().unwrap_or(""),
                                d.points
                                    .map(|p| p.to_string())
                                    .unwrap_or_else(|| "?".into())
                            );
                            if !d.description.is_empty() {
                                println!("\n{}\n", d.description);
                            }
                        }
                        for g in &groups {
                            let terms = g.display_terms(|d| rt.i18n.weekday_short(d).to_string());
                            println!(
                                "#{:<6} {:<12} {:<24} {:>2}/{:<2} | {}",
                                g.id,
                                g.group_type,
                                g.teacher.name,
                                g.num_enrolled,
                                g.total_limit(),
                                terms
                            );
                        }
                    }
                } else {
                    let detail = rt.client.fetch_course_detail(&target).await?;
                    if json_mode {
                        println!("{}", serde_json::to_string_pretty(&detail)?);
                    } else {
                        println!(
                            "{} — {} ECTS",
                            detail.name,
                            detail
                                .points
                                .map(|p| p.to_string())
                                .unwrap_or_else(|| "?".into())
                        );
                        if !detail.description.is_empty() {
                            println!("\n{}", detail.description);
                        }
                        for ge in &detail.groups_extra {
                            println!(
                                "Group #{}: {}/queued {} (prio={:?})",
                                ge.group_id, ge.num_enrolled, ge.num_enqueued, ge.priority
                            );
                        }
                    }
                }
                Ok(())
            }
        },
        Commands::Groups(g_args) => match g_args.action {
            GroupsSubcommand::Show { group_id, roster } => {
                if roster {
                    let r = rt.client.fetch_group_roster(group_id).await?;
                    if json_mode {
                        println!("{}", serde_json::to_string_pretty(&r)?);
                    } else {
                        println!("{} — {}", r.course_name, r.group_title);
                        println!("{} | {}", r.terms_text, r.limit_summary);
                        println!(
                            "\n{}:",
                            rt.i18n.tf(
                                "courses.roster_enrolled",
                                &[("count", &r.enrolled.len().to_string()), ("limit", "?")]
                            )
                        );
                        for (i, s) in r.enrolled.iter().enumerate() {
                            println!("  {:>2}. {} ({})", i + 1, s.full_name(), s.album);
                        }
                        if !r.queued.is_empty() {
                            println!("\nQueue ({}):", r.queued.len());
                            for (i, s) in r.queued.iter().enumerate() {
                                println!("  {:>2}. {} ({})", i + 1, s.full_name(), s.album);
                            }
                        }
                    }
                } else {
                    let updated = rt.client.update_groups(&[group_id]).await?;
                    let _ = rt.db.upsert_groups_cache(None, &updated);
                    let group = updated
                        .into_iter()
                        .find(|g| g.id == group_id)
                        .context("Group not returned by server")?;
                    if json_mode {
                        println!("{}", serde_json::to_string_pretty(&group)?);
                    } else {
                        let terms = group.display_terms(|d| rt.i18n.weekday_short(d).to_string());
                        println!(
                            "#{} {} ({}) — {}",
                            group.id, group.course.name, group.group_type, group.teacher.name
                        );
                        println!(
                            "Terms: {terms} | Enrolled: {}/{} | can_enqueue={} | enrolled={} | enqueued={}",
                            group.num_enrolled,
                            group.total_limit(),
                            group.can_enqueue,
                            group.is_enrolled,
                            group.is_enqueued
                        );
                    }
                }
                Ok(())
            }
        },
        Commands::Timetable(t_args) => {
            if t_args.list_semesters {
                let res = sync_study_history(&rt.client, &rt.db, false, false).await?;
                let known = res.known_semesters;
                let cached_history = rt.db.load_semester_history().unwrap_or_default();
                let current_sem = rt
                    .db
                    .load_profile_cache()
                    .ok()
                    .flatten()
                    .and_then(|p| p.current_semester)
                    .or_else(|| known.first().map(|s| s.name.clone()));
                if json_mode {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&json!({
                            "current_semester": current_sem,
                            "semesters": known,
                        }))?
                    );
                } else {
                    if let Some(cur) = &current_sem {
                        println!("Current: {cur}");
                    }
                    for sem in &known {
                        let cached = cached_history.iter().find(|h| h.semester_id == sem.id);
                        if let Some(c) = cached {
                            let ects = c
                                .total_ects
                                .map(|e| format!("{e} ECTS"))
                                .unwrap_or_else(|| "- ECTS".to_string());
                            println!(
                                "#{:<4} {} | {ects} ({} courses)",
                                sem.id,
                                sem.name,
                                c.courses.len()
                            );
                        } else {
                            println!("#{:<4} {}", sem.id, sem.name);
                        }
                    }
                }
                return Ok(());
            }

            if t_args.official_csv {
                let csv = rt.client.fetch_calendar_csv().await?;
                if let Some(path) = t_args.export_csv {
                    std::fs::write(&path, csv)?;
                    println!(
                        "{}",
                        rt.i18n.tf(
                            "timetable.exported_csv",
                            &[("path", &path.display().to_string())]
                        )
                    );
                } else {
                    print!("{csv}");
                }
                return Ok(());
            }

            let (groups, total_ects, semester_name) = if t_args.prototype {
                let proto = rt.client.fetch_prototype().await?;
                let _ = rt.db.save_courses_cache(&proto.courses);
                let _ = rt.db.save_filters_cache(&proto.filters);
                let _ = rt.db.upsert_groups_cache(None, &proto.groups);
                let mut details = rt.db.load_all_course_details().unwrap_or_default();
                let mut active_slugs: Vec<String> = Vec::new();
                for g in &proto.groups {
                    if g.is_enrolled || g.is_enqueued || g.is_pinned {
                        if let Some(slug) = g.course.slug() {
                            if !details.contains_key(slug)
                                && !active_slugs.iter().any(|s| s == slug)
                            {
                                active_slugs.push(slug.to_string());
                            }
                        }
                    }
                }
                for slug in active_slugs {
                    if let Ok(det) = rt.client.fetch_course_detail(&slug).await {
                        let _ = rt.db.save_course_detail(&det);
                        details.insert(slug, det);
                    }
                }
                let mut seen_courses = std::collections::HashSet::new();
                let mut sum = 0i32;
                let mut any_pts = false;
                for g in &proto.groups {
                    if !(g.is_enrolled || g.is_enqueued || g.is_pinned) {
                        continue;
                    }
                    let key = g
                        .course
                        .slug()
                        .map(ToString::to_string)
                        .unwrap_or_else(|| g.course.name.clone());
                    if !seen_courses.insert(key.clone()) {
                        continue;
                    }
                    let pts = g
                        .course
                        .slug()
                        .and_then(|s| details.get(s).and_then(|d| d.points))
                        .or_else(|| {
                            proto
                                .courses
                                .iter()
                                .find(|c| {
                                    c.slug.as_deref() == g.course.slug() || c.name == g.course.name
                                })
                                .and_then(|c| c.points)
                        });
                    if let Some(p) = pts {
                        sum += p;
                        any_pts = true;
                    }
                }
                (
                    proto.groups,
                    any_pts.then_some(sum),
                    Some(rt.i18n.t_owned("timetable.prototype_mode")),
                )
            } else {
                let tt = rt.client.fetch_timetable(t_args.semester).await?;
                let _ = rt.db.upsert_groups_cache(None, &tt.groups);
                let sem_name = tt.current_semester.clone().unwrap_or_else(|| {
                    t_args
                        .semester
                        .map(|id| format!("Semester #{id}"))
                        .unwrap_or_else(|| "Current".to_string())
                });
                let resolved_id = t_args.semester.or_else(|| {
                    tt.semesters
                        .iter()
                        .find(|s| {
                            crate::study::classifier::normalize_polish(&s.name)
                                == crate::study::classifier::normalize_polish(&sem_name)
                        })
                        .map(|s| s.id)
                });
                let has_entries = !tt.courses.is_empty() || !tt.groups.is_empty();
                if let Some(id) = resolved_id {
                    let rec = crate::storage::db::SemesterHistoryRecord {
                        semester_id: id,
                        semester_name: sem_name.clone(),
                        total_ects: tt.total_ects,
                        courses: tt.courses.clone(),
                    };
                    let _ = rt.db.save_semester_history(&rec);
                    if has_entries {
                        let _ = merge_known_semesters(
                            &rt.db,
                            &[crate::api::models::SemesterRef { id, name: sem_name }],
                        );
                    } else {
                        let _ = merge_known_semesters(&rt.db, &[]);
                    }
                }
                (tt.groups, tt.total_ects, tt.current_semester)
            };

            if let Some(path) = t_args.export_ics {
                let ics = groups_to_ics(&groups, None);
                std::fs::write(&path, ics)?;
                if !json_mode {
                    println!(
                        "{}",
                        rt.i18n.tf(
                            "timetable.exported_ics",
                            &[("path", &path.display().to_string())]
                        )
                    );
                }
                return Ok(());
            }
            if let Some(path) = t_args.export_csv {
                let csv = groups_to_csv(&groups);
                std::fs::write(&path, csv)?;
                if !json_mode {
                    println!(
                        "{}",
                        rt.i18n.tf(
                            "timetable.exported_csv",
                            &[("path", &path.display().to_string())]
                        )
                    );
                }
                return Ok(());
            }

            if json_mode {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "semester": semester_name,
                        "total_ects": total_ects,
                        "groups": groups,
                    }))?
                );
            } else {
                if let Some(sem) = semester_name {
                    println!("=== {sem} ===");
                }
                if let Some(ects) = total_ects {
                    println!("ECTS: {ects}");
                }
                for g in &groups {
                    let status = if g.is_enrolled {
                        rt.i18n.t("status.enrolled")
                    } else if g.is_enqueued {
                        rt.i18n.t("status.enqueued")
                    } else if g.is_pinned {
                        rt.i18n.t("status.pinned")
                    } else {
                        "-"
                    };
                    let terms = g.display_terms(|d| rt.i18n.weekday_short(d).to_string());
                    println!(
                        "[#{:<5}] {:<10} | {:<32} | {:<20} | {}",
                        g.id, status, g.course.name, g.group_type, terms
                    );
                }
            }
            Ok(())
        }
        Commands::Enroll(e_args) => {
            let mut results = Vec::new();
            for gid in e_args.group_ids {
                match rt
                    .client
                    .prototype_action(gid, PrototypeAction::Enqueue)
                    .await
                {
                    Ok(()) => {
                        if e_args.priority != 5 {
                            let _ = rt.client.set_queue_priority(gid, e_args.priority).await;
                        }
                        if !json_mode {
                            println!(
                                "{}",
                                rt.i18n.tf("cli.enqueued_ok", &[("id", &gid.to_string())])
                            );
                        }
                        results.push(json!({"group_id": gid, "status": "enqueued"}));
                    }
                    Err(ApiError::Forbidden(_)) if e_args.stage_if_closed => {
                        let cached = rt.db.load_group_cached(gid).ok().flatten();
                        let action_id = rt.queue.stage_action(StageActionParams {
                            action_type: ActionType::Enqueue,
                            group: cached.as_ref(),
                            group_id: gid,
                            course_id: None,
                            priority: e_args.priority,
                            trigger: TriggerKind::AutoOpeningTime,
                            chain_id: None,
                        })?;
                        if !json_mode {
                            println!(
                                "{}",
                                rt.i18n.tf(
                                    "cli.staged_closed",
                                    &[
                                        ("id", &gid.to_string()),
                                        ("action_id", &action_id.to_string())
                                    ]
                                )
                            );
                        }
                        results.push(json!({
                            "group_id": gid,
                            "status": "staged",
                            "action_id": action_id
                        }));
                    }
                    Err(err) => return Err(err.into()),
                }
            }
            if json_mode {
                println!("{}", serde_json::to_string_pretty(&results)?);
            }
            Ok(())
        }
        Commands::Unenroll(u_args) => {
            let mut results = Vec::new();
            for gid in u_args.group_ids {
                rt.client
                    .prototype_action(gid, PrototypeAction::Dequeue)
                    .await?;
                if !json_mode {
                    println!(
                        "{}",
                        rt.i18n.tf("cli.dequeued_ok", &[("id", &gid.to_string())])
                    );
                }
                results.push(json!({"group_id": gid, "status": "dequeued"}));
            }
            if json_mode {
                println!("{}", serde_json::to_string_pretty(&results)?);
            }
            Ok(())
        }
        Commands::Pin { group_id } => {
            rt.client
                .prototype_action(group_id, PrototypeAction::Pin)
                .await?;
            if json_mode {
                println!("{}", json!({"group_id": group_id, "pinned": true}));
            } else {
                println!(
                    "{}",
                    rt.i18n
                        .tf("cli.pinned_ok", &[("id", &group_id.to_string())])
                );
            }
            Ok(())
        }
        Commands::Unpin { group_id } => {
            rt.client
                .prototype_action(group_id, PrototypeAction::Unpin)
                .await?;
            if json_mode {
                println!("{}", json!({"group_id": group_id, "pinned": false}));
            } else {
                println!(
                    "{}",
                    rt.i18n
                        .tf("cli.unpinned_ok", &[("id", &group_id.to_string())])
                );
            }
            Ok(())
        }
        Commands::Priority { group_id, priority } => {
            rt.client.set_queue_priority(group_id, priority).await?;
            if json_mode {
                println!("{}", json!({"group_id": group_id, "priority": priority}));
            } else {
                println!(
                    "{}",
                    rt.i18n.tf(
                        "cli.priority_ok",
                        &[
                            ("id", &group_id.to_string()),
                            ("prio", &priority.to_string())
                        ]
                    )
                );
            }
            Ok(())
        }
        Commands::Queue(q_args) => handle_queue(q_args.action, rt, json_mode).await,
        Commands::Notifications(n_args) => {
            let sub = n_args.action.unwrap_or(NotificationsSubcommand::List);
            match sub {
                NotificationsSubcommand::List => {
                    let list = rt.client.fetch_notifications().await?;
                    if json_mode {
                        println!("{}", serde_json::to_string_pretty(&list)?);
                    } else if list.is_empty() {
                        println!("{}", rt.i18n.t("inbox.empty_notifications"));
                    } else {
                        for n in list {
                            println!("[{}] ({}) {}", n.id, n.issued_on, n.description);
                        }
                    }
                }
                NotificationsSubcommand::Delete { uuid } => {
                    let list = rt.client.delete_notification(&uuid).await?;
                    if json_mode {
                        println!("{}", serde_json::to_string_pretty(&list)?);
                    } else {
                        println!("{}", rt.i18n.t("inbox.deleted_notification"));
                    }
                }
                NotificationsSubcommand::Clear => {
                    let list = rt.client.delete_all_notifications().await?;
                    if json_mode {
                        println!("{}", serde_json::to_string_pretty(&list)?);
                    } else {
                        println!("{}", rt.i18n.t("inbox.cleared_notifications"));
                    }
                }
            }
            Ok(())
        }
        Commands::News(n_args) => {
            let page = rt
                .client
                .fetch_news(n_args.page, n_args.search.as_deref())
                .await?;
            if json_mode {
                println!("{}", serde_json::to_string_pretty(&page)?);
            } else {
                for item in page.items {
                    println!("=== {} ===", item.title);
                    println!("{} · {}", item.date, item.author);
                    println!("{}\n", item.body);
                }
            }
            Ok(())
        }
        Commands::Plan(p_args) => handle_plan(p_args, rt, json_mode).await,
    }
}

async fn handle_auth(sub: AuthSubcommand, rt: &AppRuntime, json_mode: bool) -> anyhow::Result<()> {
    match sub {
        AuthSubcommand::Login {
            method,
            username,
            remember,
        } => {
            let m: AuthMethod = method.map(Into::into).unwrap_or(rt.config.auth.method);
            let remember = remember || rt.config.auth.auto_relogin;
            let (user, secret) = match m {
                AuthMethod::Cookie => {
                    let cookie = rpassword::prompt_password("sessionid: ")?;
                    (username.unwrap_or_default(), cookie)
                }
                AuthMethod::Usos | AuthMethod::Django => {
                    let u = match username {
                        Some(u) => u,
                        None => prompt_line(&format!("{}: ", rt.i18n.t("auth.username_label")))?,
                    };
                    let p = rpassword::prompt_password(format!(
                        "{}: ",
                        rt.i18n.t("auth.password_label")
                    ))?;
                    (u, p)
                }
            };

            let sess = rt
                .auth
                .login_with_credentials(m, &user, &secret, remember)
                .await?;
            if json_mode {
                println!("{}", serde_json::to_string_pretty(&sess)?);
            } else {
                println!(
                    "{}",
                    rt.i18n.tf(
                        "auth.login_success",
                        &[("user", sess.username.as_deref().unwrap_or(&user))]
                    )
                );
            }
            Ok(())
        }
        AuthSubcommand::ImportCookie {
            sessionid,
            csrftoken,
        } => {
            let sid = match sessionid {
                Some(s) => s,
                None => rpassword::prompt_password("sessionid: ")?,
            };
            let sess = rt.auth.import_cookie(&sid, csrftoken.as_deref()).await?;
            if json_mode {
                println!("{}", serde_json::to_string_pretty(&sess)?);
            } else {
                println!("{}", rt.i18n.t("auth.cookie_imported"));
            }
            Ok(())
        }
        AuthSubcommand::Status { offline } => {
            let saved = rt.auth.store().load_session().ok().flatten();
            let (live_valid, current_sess) = if offline || saved.is_none() {
                (None, saved)
            } else {
                match rt.auth.verify_and_update().await {
                    Ok(s) => (Some(true), Some(s)),
                    Err(_) => (Some(false), saved),
                }
            };
            if json_mode {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "authenticated": current_sess.is_some(),
                        "live_valid": live_valid,
                        "clock_offset_ms": rt.client.clock_offset_ms(),
                        "session": current_sess,
                    }))?
                );
            } else if let Some(s) = current_sess {
                println!(
                    "{}",
                    rt.i18n.tf(
                        "auth.login_success",
                        &[("user", s.username.as_deref().unwrap_or("unknown"))]
                    )
                );
                println!("Method: {}", s.auth_method);
                println!(
                    "Estimated expiry: {}",
                    StudentProfile::format_warsaw(s.estimated_expiry())
                );
                if let Some(valid) = live_valid {
                    println!(
                        "{}",
                        if valid {
                            rt.i18n.t("auth.status_valid")
                        } else {
                            rt.i18n.t("auth.status_invalid")
                        }
                    );
                }
            } else {
                println!("{}", rt.i18n.t("status.unauthenticated"));
            }
            Ok(())
        }
        AuthSubcommand::Logout => {
            rt.auth.logout().await;
            if json_mode {
                println!("{}", json!({"logged_out": true}));
            } else {
                println!("{}", rt.i18n.t("auth.logout_success"));
            }
            Ok(())
        }
    }
}

async fn handle_queue(
    sub: QueueSubcommand,
    rt: &AppRuntime,
    json_mode: bool,
) -> anyhow::Result<()> {
    match sub {
        QueueSubcommand::Add {
            group_ids,
            priority,
            at,
            chain,
            dequeue,
        } => {
            let trigger = parse_trigger_arg(&at)?;
            let groups_map = rt.db.load_groups_cache().unwrap_or_default();
            let action_type = if dequeue {
                ActionType::Dequeue
            } else {
                ActionType::Enqueue
            };

            let ids = if chain && !dequeue && group_ids.len() > 1 {
                rt.queue
                    .stage_preference_chain(&group_ids, &groups_map, trigger)?
            } else {
                let mut out = Vec::new();
                for gid in group_ids {
                    let g = groups_map.get(&gid);
                    let id = rt.queue.stage_action(StageActionParams {
                        action_type,
                        group: g,
                        group_id: gid,
                        course_id: None,
                        priority,
                        trigger: trigger.clone(),
                        chain_id: None,
                    })?;
                    out.push(id);
                }
                out
            };

            if json_mode {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({"added_ids": ids}))?
                );
            } else {
                println!("Staged action IDs: {:?}", ids);
            }
            Ok(())
        }
        QueueSubcommand::List => {
            let items = rt.queue.list_actions()?;
            let armed = rt.queue.is_armed();
            if json_mode {
                let mapped: Vec<_> = items
                    .iter()
                    .map(|a| {
                        json!({
                            "id": a.id,
                            "action": a.action_type.as_str(),
                            "group_id": a.group_id,
                            "course_name": a.course_name,
                            "group_label": a.group_label,
                            "priority": a.priority,
                            "chain_id": a.chain_id,
                            "target_time": a.resolved_target_time,
                            "status": a.status.as_str(),
                            "attempts": a.attempts,
                            "last_error": a.last_error,
                        })
                    })
                    .collect();
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({"armed": armed, "actions": mapped}))?
                );
            } else {
                println!(
                    "Queue status: {}",
                    if armed {
                        rt.i18n.t("status.armed")
                    } else {
                        rt.i18n.t("status.disarmed")
                    }
                );
                for a in items {
                    let t = a
                        .resolved_target_time
                        .map(StudentProfile::format_warsaw)
                        .unwrap_or_else(|| "when-open".to_string());
                    println!(
                        "#{:<3} [{:<8}] {:<7} group={:<6} prio={:<2} | {} | {}",
                        a.id,
                        a.status.as_str(),
                        a.action_type.as_str(),
                        a.group_id,
                        a.priority,
                        t,
                        a.course_name
                    );
                }
            }
            Ok(())
        }
        QueueSubcommand::Rm { action_id } => {
            let removed = rt.queue.remove_action(action_id)?;
            if json_mode {
                println!("{}", json!({"removed": removed, "id": action_id}));
            } else if removed {
                println!(
                    "{}",
                    rt.i18n
                        .tf("queue.removed_toast", &[("id", &action_id.to_string())])
                );
            } else {
                bail!("Action #{action_id} not found");
            }
            Ok(())
        }
        QueueSubcommand::Clear => {
            let count = rt.queue.clear_actions()?;
            if json_mode {
                println!("{}", json!({"cleared": count}));
            } else {
                println!("Cleared {count} actions");
            }
            Ok(())
        }
        QueueSubcommand::Arm => {
            let count = rt.queue.arm()?;
            if json_mode {
                println!("{}", json!({"armed": true, "activated_drafts": count}));
            } else {
                println!("{}", rt.i18n.t("queue.armed_toast"));
            }
            Ok(())
        }
        QueueSubcommand::Disarm => {
            let count = rt.queue.disarm()?;
            if json_mode {
                println!("{}", json!({"armed": false, "paused_actions": count}));
            } else {
                println!("{}", rt.i18n.t("queue.disarmed_toast"));
            }
            Ok(())
        }
        QueueSubcommand::Check => {
            let sess = rt.auth.store().load_session().ok().flatten();
            let report = rt.queue.validate(sess.as_ref());
            if json_mode {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                println!(
                    "{}",
                    rt.i18n.tf(
                        "queue.ects_budget",
                        &[
                            ("current", &report.current_ects.to_string()),
                            ("staged", &report.staged_added_ects.to_string()),
                            ("total", &report.projected_total_ects.to_string()),
                            ("limit", &report.ects_limit.to_string()),
                        ]
                    )
                );
                let msgs = report.format_warnings(&rt.i18n);
                if msgs.is_empty() {
                    println!("{}", rt.i18n.t("queue.no_warnings"));
                } else {
                    for w in msgs {
                        println!("! {w}");
                    }
                }
            }
            Ok(())
        }
        QueueSubcommand::Logs { limit } => {
            let logs = rt.queue.list_logs(limit)?;
            if json_mode {
                let mapped: Vec<_> = logs
                    .iter()
                    .map(|l| {
                        json!({
                            "id": l.id,
                            "action_id": l.action_id,
                            "timestamp": l.timestamp,
                            "level": l.level,
                            "message": l.message,
                        })
                    })
                    .collect();
                println!("{}", serde_json::to_string_pretty(&mapped)?);
            } else {
                for l in logs {
                    println!(
                        "{} [{}] {}",
                        StudentProfile::format_warsaw(l.timestamp),
                        l.level,
                        l.message
                    );
                }
            }
            Ok(())
        }
        QueueSubcommand::Run { once } => {
            if !rt.queue.is_armed() {
                println!("{}", rt.i18n.t("queue.banner_disarmed"));
            }
            println!(
                "{}",
                rt.i18n.tf(
                    "cli.daemon_started",
                    &[("armed", &rt.queue.is_armed().to_string())]
                )
            );
            let (shutdown_tx, shutdown_rx) = watch::channel(false);
            let ctrl_c_tx = shutdown_tx.clone();
            tokio::spawn(async move {
                let _ = tokio::signal::ctrl_c().await;
                let _ = ctrl_c_tx.send(true);
            });
            rt.queue.run_scheduler(shutdown_rx, once).await;
            if once {
                println!("{}", rt.i18n.t("cli.daemon_idle"));
            }
            Ok(())
        }
    }
}

pub async fn sync_prototype_to_cache(
    rt: &AppRuntime,
) -> anyhow::Result<(Vec<CourseListItem>, crate::api::models::FilterData)> {
    let proto = rt.client.fetch_prototype().await?;
    rt.db.save_courses_cache(&proto.courses)?;
    rt.db.save_filters_cache(&proto.filters)?;
    rt.db.upsert_groups_cache(None, &proto.groups)?;
    Ok((proto.courses, proto.filters))
}

fn parse_trigger_arg(raw: &str) -> anyhow::Result<TriggerKind> {
    let norm = raw.trim().to_ascii_lowercase();
    if norm == "auto" {
        return Ok(TriggerKind::AutoOpeningTime);
    }
    if norm == "when-open" || norm == "when_open" {
        return Ok(TriggerKind::WhenOpen);
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(raw.trim()) {
        return Ok(TriggerKind::AtTime(dt.with_timezone(&Utc)));
    }
    bail!("Invalid --at value '{raw}'. Expected 'auto', 'when-open', or RFC3339 timestamp.")
}

fn print_profile(p: &StudentProfile, i18n: &I18n) {
    println!("=== {} ===", i18n.t("profile.title"));
    println!("{}: {}", i18n.t("profile.login_label"), p.username);
    println!("{}: {}", i18n.t("profile.email_label"), p.email);
    if let Some(prog) = &p.program {
        println!("{}: {prog}", i18n.t("profile.program_label"));
    }
    if let Some(sem) = &p.current_semester {
        println!("{}: {sem}", i18n.t("profile.current_semester"));
    }
    if let Some(ects) = p.prev_ects {
        println!("{}: {ects}", i18n.t("profile.prev_ects"));
    }
    if let Some(t0) = p.t0_time {
        println!(
            "{}: {}",
            i18n.t("profile.t0_label"),
            StudentProfile::format_warsaw(t0)
        );
    }
    if let Some(ab) = p.ects_limit_abolition {
        println!(
            "{}: {}",
            i18n.t("profile.abolition_label"),
            StudentProfile::format_warsaw(ab)
        );
    }
    if let Some(end) = p.records_ending {
        println!(
            "{}: {}",
            i18n.t("profile.unenroll_end_label"),
            StudentProfile::format_warsaw(end)
        );
    }
    if let Some(close) = p.records_closing {
        println!(
            "{}: {}",
            i18n.t("profile.records_close_label"),
            StudentProfile::format_warsaw(close)
        );
    }
    if !p.group_opening_times.is_empty() {
        println!("\n{}:", i18n.t("profile.opening_times_title"));
        for g in &p.group_opening_times {
            println!(
                "  {} | #{:<5} {} — {}",
                StudentProfile::format_warsaw(g.opening_time),
                g.group_id,
                g.course_name,
                g.group_label
            );
        }
    }
}

fn prompt_line(prompt: &str) -> anyhow::Result<String> {
    print!("{prompt}");
    io::stdout().flush()?;
    let mut buf = String::new();
    io::stdin().read_line(&mut buf)?;
    Ok(buf.trim().to_string())
}

async fn handle_plan(args: PlanArgs, rt: &AppRuntime, json_mode: bool) -> anyhow::Result<()> {
    let plan_override = match args.plan.as_deref() {
        Some(raw) if !raw.eq_ignore_ascii_case("auto") => Some(
            StudyPlanId::parse(raw).with_context(|| format!("Unknown study plan ID '{raw}'"))?,
        ),
        _ => None,
    };
    let scope_override = match args.scope.as_deref() {
        Some(raw) => Some(EvaluationScope::parse(raw).with_context(|| {
            format!("Unknown scope '{raw}'. Use completed, enrolled, or planned.")
        })?),
        None => None,
    };

    match args.action {
        Some(PlanSubcommand::Plans) => {
            if json_mode {
                let items: Vec<_> = StudyPlanId::all()
                    .iter()
                    .map(|p| {
                        let s = p.spec();
                        json!({
                            "id": p.as_str(),
                            "name": rt.i18n.t(p.i18n_name_key()),
                            "total_ects": s.total_ects_required,
                            "semesters": s.semesters_count,
                            "diploma_ects": s.diploma_ects,
                        })
                    })
                    .collect();
                println!("{}", serde_json::to_string_pretty(&items)?);
            } else {
                for p in StudyPlanId::all() {
                    let s = p.spec();
                    println!(
                        "{:<14} | {:>3} ECTS ({} sem, {} dyplom) | {}",
                        p.as_str(),
                        s.total_ects_required,
                        s.semesters_count,
                        s.diploma_ects,
                        rt.i18n.t(p.i18n_name_key())
                    );
                }
            }
            Ok(())
        }
        Some(PlanSubcommand::Set { plan }) => {
            if plan.eq_ignore_ascii_case("auto") {
                rt.db.delete_kv("study_plan_id")?;
                if json_mode {
                    println!("{}", json!({"plan": "auto"}));
                } else {
                    println!(
                        "{}",
                        rt.i18n.tf("study.plan_set_toast", &[("plan", "auto")])
                    );
                }
            } else {
                let parsed = StudyPlanId::parse(&plan)
                    .with_context(|| format!("Unknown study plan ID '{plan}'"))?;
                rt.db.set_kv("study_plan_id", parsed.as_str())?;
                if json_mode {
                    println!("{}", json!({"plan": parsed.as_str()}));
                } else {
                    println!(
                        "{}",
                        rt.i18n
                            .tf("study.plan_set_toast", &[("plan", parsed.as_str())])
                    );
                }
            }
            Ok(())
        }
        Some(PlanSubcommand::Sync {
            all_semesters,
            force,
        }) => {
            let res = sync_study_history(&rt.client, &rt.db, all_semesters, force).await?;
            if let Ok(prof) = rt.client.fetch_profile().await {
                let _ = rt.db.save_profile_cache(&prof);
            }
            if json_mode {
                println!("{}", serde_json::to_string_pretty(&res)?);
            } else if res.semesters_failed > 0 {
                println!(
                    "{}",
                    rt.i18n.tf(
                        "study.sync_done_with_failures",
                        &[
                            ("semesters", &res.semesters_checked.to_string()),
                            ("enriched", &res.courses_enriched.to_string()),
                            ("total", &res.total_courses.to_string()),
                            ("failed", &res.semesters_failed.to_string()),
                        ]
                    )
                );
            } else {
                println!(
                    "{}",
                    rt.i18n.tf(
                        "study.sync_done",
                        &[
                            ("semesters", &res.semesters_checked.to_string()),
                            ("enriched", &res.courses_enriched.to_string()),
                            ("total", &res.total_courses.to_string()),
                        ]
                    )
                );
            }
            Ok(())
        }
        Some(PlanSubcommand::Credits(c_args)) => match c_args.action {
            CreditsSubcommand::List => {
                let list = rt.db.list_manual_credits()?;
                if json_mode {
                    println!("{}", serde_json::to_string_pretty(&list)?);
                } else if list.is_empty() {
                    println!("No manual credits recorded.");
                } else {
                    for c in list {
                        println!(
                            "#{:<3} {:>2} ECTS | {:<12} | {} | tags={:?}",
                            c.id, c.ects, c.category, c.title, c.tags
                        );
                    }
                }
                Ok(())
            }
            CreditsSubcommand::Add {
                category,
                ects,
                title,
                tags,
                semester,
                note,
            } => {
                if parse_manual_category(&category).is_none() {
                    bail!("Unknown category '{category}'. Examples: internship, hs, language, thesis, publication, project, team-project, team-work, i1, iinz, i2, k1, kinz, k2, ps, s");
                }
                let id = rt.db.insert_manual_credit(&NewManualCredit {
                    title: title.clone(),
                    ects,
                    category: category.clone(),
                    tags,
                    semester,
                    note,
                })?;
                if json_mode {
                    println!("{}", json!({"id": id, "title": title, "ects": ects}));
                } else {
                    println!(
                        "{}",
                        rt.i18n.tf(
                            "study.credit_added_toast",
                            &[("title", &title), ("ects", &ects.to_string())]
                        )
                    );
                }
                Ok(())
            }
            CreditsSubcommand::Rm { id } => {
                let removed = rt.db.delete_manual_credit(id)?;
                if json_mode {
                    println!("{}", json!({"removed": removed, "id": id}));
                } else if removed {
                    println!(
                        "{}",
                        rt.i18n
                            .tf("study.credit_removed_toast", &[("id", &id.to_string())])
                    );
                } else {
                    bail!("Manual credit #{id} not found");
                }
                Ok(())
            }
        },
        Some(PlanSubcommand::Exclude { slug, note }) => {
            rt.db.set_course_excluded(&slug, true, note.as_deref())?;
            if json_mode {
                println!("{}", json!({"slug": slug, "excluded": true}));
            } else {
                println!(
                    "{}",
                    rt.i18n
                        .tf("study.course_excluded_toast", &[("name", &slug)])
                );
            }
            Ok(())
        }
        Some(PlanSubcommand::Include { slug }) => {
            rt.db.set_course_excluded(&slug, false, None)?;
            if json_mode {
                println!("{}", json!({"slug": slug, "excluded": false}));
            } else {
                println!(
                    "{}",
                    rt.i18n
                        .tf("study.course_included_toast", &[("name", &slug)])
                );
            }
            Ok(())
        }
        None | Some(PlanSubcommand::Status) => {
            if args.sync {
                let _ = sync_study_history(&rt.client, &rt.db, args.all_semesters, false).await?;
                if let Ok(prof) = rt.client.fetch_profile().await {
                    let _ = rt.db.save_profile_cache(&prof);
                }
            }
            let profile = rt.db.load_profile_cache().ok().flatten();
            let courses = rt.db.load_courses_cache().unwrap_or_default();
            let filters = rt
                .db
                .load_filters_cache()
                .ok()
                .flatten()
                .unwrap_or_default();
            let groups = rt.db.load_groups_cache().unwrap_or_default();
            let actions = rt.queue.list_actions().unwrap_or_default();

            let eval = build_study_evaluation(&StudyEvalContext {
                db: &rt.db,
                study_cfg: &rt.config.study,
                plan_cli_override: plan_override,
                scope_override,
                profile: profile.as_ref(),
                courses_catalog: &courses,
                filters: &filters,
                groups_by_id: &groups,
                queued_actions: &actions,
            });

            if json_mode {
                println!("{}", serde_json::to_string_pretty(&eval)?);
            } else {
                print_study_evaluation(&eval, &rt.i18n);
            }
            Ok(())
        }
    }
}

fn print_study_evaluation(eval: &StudyEvaluation, i18n: &I18n) {
    let plan_name = i18n.t(eval.plan_id.i18n_name_key());
    let mode_badge = if eval.auto_detected {
        i18n.t("study.auto_badge")
    } else {
        i18n.t("study.manual_badge")
    };
    let scope_name = i18n.t(eval.scope.i18n_key());
    println!("=== {} ===", i18n.t("study.title"));
    println!(
        "{}: {} ({}, {mode_badge}) | {scope_name}",
        i18n.t("study.plan_label"),
        plan_name,
        eval.plan_id.as_str()
    );
    println!(
        "{}",
        i18n.tf(
            "study.total_ects_summary",
            &[
                ("counted", &eval.total_ects_counted.to_string()),
                ("target", &eval.total_ects_target.to_string()),
                ("raw", &eval.total_ects_raw.to_string()),
            ]
        )
    );
    println!(
        "{}",
        i18n.tf(
            "study.breakdown_line",
            &[
                ("past", &eval.past_zapisy_ects.to_string()),
                ("enrolled", &eval.current_enrolled_ects.to_string()),
                ("planned", &eval.current_planned_delta_ects.to_string()),
                ("manual", &eval.manual_credits_ects.to_string()),
            ]
        )
    );
    if let Some(prev) = eval.usos_prev_ects {
        println!(
            "{}",
            i18n.tf("study.usos_prev_label", &[("ects", &prev.to_string())])
        );
    }
    println!(
        "{}",
        i18n.tf(
            "study.current_sem_ects",
            &[
                ("enrolled", &eval.current_semester.enrolled_ects.to_string()),
                (
                    "planned",
                    &(eval.current_semester.enqueued_ects
                        + eval.current_semester.pinned_ects
                        + eval.current_semester.staged_ects)
                        .to_string()
                ),
                ("limit", &eval.current_semester.limit.to_string()),
            ]
        )
    );
    if let Some(sp) = &eval.semester_progress {
        let status = if sp.meets_target {
            i18n.t("study.semester_ok")
        } else if sp.meets_with_deficit {
            i18n.t("study.semester_deficit")
        } else {
            i18n.t("study.semester_fail")
        };
        println!(
            "{} — {status}",
            i18n.tf(
                "study.semester_progress_line",
                &[
                    ("sem", &sp.study_semester.to_string()),
                    ("current", &sp.counted_ects_excl_thesis.to_string()),
                    ("target", &sp.target_ects.to_string()),
                    ("min", &sp.min_with_deficit.to_string()),
                ]
            )
        );
        if !sp.overdue_mandatory.is_empty() {
            println!(
                "! {}",
                i18n.tf(
                    "study.overdue_mandatory",
                    &[("courses", &sp.overdue_mandatory.join(", "))]
                )
            );
        }
    }

    println!(
        "\n{}:",
        i18n.tf(
            "study.requirements_title",
            &[
                ("met", &eval.met_count.to_string()),
                ("planned", &eval.planned_met_count.to_string()),
                ("total", &eval.total_requirements_count.to_string()),
            ]
        )
    );
    for req in &eval.requirements {
        let badge = match req.status {
            RequirementStatus::Met => "[OK]",
            RequirementStatus::MetWithPlanned => "[~ ]",
            RequirementStatus::Unmet => "[X ]",
            RequirementStatus::ExternalPending => "[? ]",
        };
        let label = i18n.t(&req.label_key);
        let prog = match req.unit {
            RequirementUnit::Bool => format!("{}/{}", req.planned_value, req.target_value),
            RequirementUnit::Courses => format!("{}/{} szt.", req.planned_value, req.target_value),
            RequirementUnit::Ects => {
                if req.planned_value != req.current_value {
                    format!(
                        "{} (+{}) / {} ECTS",
                        req.current_value,
                        req.planned_value - req.current_value,
                        req.target_value
                    )
                } else {
                    format!("{} / {} ECTS", req.current_value, req.target_value)
                }
            }
        };
        let matched = if req.matched_courses.is_empty() {
            req.note.clone().unwrap_or_default()
        } else {
            req.matched_courses.join(", ")
        };
        println!("  {badge} {label:<44} | {prog:<18} | {matched}");
    }
}
