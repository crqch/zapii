use std::collections::HashMap;

use chrono::Utc;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use zapii::api::client::ZapisyClient;
use zapii::api::models::{
    CourseDetail, CourseListItem, CourseRef, FilterData, GroupJson, StudentProfile, TeacherRef,
    TimetableCourseEntry,
};
use zapii::api::parsers::course::parse_course_detail_html;
use zapii::api::parsers::prototype::parse_timetable_html;
use zapii::config::keymap::{Action, KeyCombo, Keymap, ResolveResult};
use zapii::config::Config;
use zapii::storage::db::{
    CourseOverrideRecord, Database, ManualCreditRecord, NewManualCredit, QueuedActionRecord,
    SemesterHistoryRecord,
};
use zapii::study::{
    available_courses_for_requirement, classify_course, evaluate_study_plan, load_known_semesters,
    sync_study_history, CourseCategory, EvaluationScope, RequirementStatus, SpecialtyTag,
    StudyInputs, StudyPlanId, ThematicTag,
};

fn make_detail(
    slug: &str,
    name: &str,
    points: i32,
    course_type: &str,
    tags: &[&str],
    language: Option<&str>,
) -> CourseDetail {
    CourseDetail {
        slug: slug.to_string(),
        name: name.to_string(),
        points: Some(points),
        course_type: Some(course_type.to_string()),
        tags: tags.iter().map(|s| s.to_string()).collect(),
        language: language.map(ToString::to_string),
        ..Default::default()
    }
}

fn make_manual(
    id: i64,
    title: &str,
    ects: i32,
    category: &str,
    tags: &[&str],
) -> ManualCreditRecord {
    ManualCreditRecord {
        id,
        title: title.to_string(),
        ects,
        category: category.to_string(),
        tags: tags.iter().map(|s| s.to_string()).collect(),
        semester: None,
        note: None,
        created_at: Utc::now(),
    }
}

#[test]
fn classifies_live_zapisy_types_tags_and_mandatory_courses() {
    let weppo = classify_course(
        "Wybrane elementy praktyki projektowania oprogramowania",
        Some("Informatyczny inż."),
        &[
            "Inżynieria oprogramowania".into(),
            "Projektowanie i programowanie obiektowe".into(),
        ],
        Some("Polski"),
    );
    assert_eq!(weppo.category, Some(CourseCategory::IInz));
    assert_eq!(
        weppo.thematic_tags,
        vec![ThematicTag::IO, ThematicTag::PiPO]
    );
    assert!(!weppo.is_english);

    let ai_en = classify_course(
        "Algorithmic Game Theory",
        Some("I2.T - teoria inf."),
        &["algorytmika i złożoność obliczeniowa".into()],
        Some("Angielski"),
    );
    assert_eq!(ai_en.category, Some(CourseCategory::I2));
    assert_eq!(ai_en.specialty_tags, vec![SpecialtyTag::AZ]);
    assert!(ai_en.is_english);

    // Logika 3/2 must NOT match mandatory Logika dla informatyków
    let logika_32 = classify_course("Logika 3/2", Some("Informatyczny 1"), &[], None);
    assert_eq!(logika_32.mandatory_id, None);

    // Logika dla informatyków (zaawansowana) MUST match
    let logika_adv = classify_course(
        "Logika dla informatyków (zaawansowana)",
        Some("Obowiązkowy 1"),
        &[],
        None,
    );
    assert_eq!(logika_adv.mandatory_id, Some("logika"));

    // Wstęp do algebry liniowej 2D i 3D must NOT match mandatory Algebra
    let algebra_3d = classify_course(
        "Wstęp do algebry liniowej 2D i 3D",
        Some("Informatyczny 1"),
        &[],
        None,
    );
    assert_eq!(algebra_3d.mandatory_id, None);
    let algebra_im = classify_course("[IM] Algebra 1R", Some("Matematyczny"), &[], None);
    assert_eq!(algebra_im.mandatory_id, Some("algebra"));
}

#[test]
fn multi_tag_course_counts_once_in_thematic_pool_and_seminar_excluded() {
    let mut details = HashMap::new();
    // 6 ECTS course carrying BOTH IO and PiPO -> satisfies both tags, counts 6 ECTS once in 28-ECTS pool!
    details.insert(
        "weppo".to_string(),
        make_detail(
            "weppo",
            "Wybrane elementy praktyki projektowania oprogramowania",
            6,
            "Informatyczny inż.",
            &[
                "Inżynieria oprogramowania",
                "Projektowanie i programowanie obiektowe",
            ],
            None,
        ),
    );
    // Seminar carrying ASK tag -> must NOT satisfy first-cycle ASK or thematic pool!
    details.insert(
        "sem-ask".to_string(),
        make_detail(
            "sem-ask",
            "Seminarium: Postępy w Architekturach Komputerów",
            3,
            "Seminarium",
            &[
                "systemy sieciowe i komputerowe",
                "Architektury systemów komputerowych",
            ],
            None,
        ),
    );

    let history = vec![SemesterHistoryRecord {
        semester_id: 1,
        semester_name: "2025/26 zimowy".into(),
        total_ects: Some(9),
        courses: vec![
            TimetableCourseEntry {
                name: "Wybrane elementy praktyki projektowania oprogramowania".into(),
                slug: "weppo".into(),
                points: Some(6),
            },
            TimetableCourseEntry {
                name: "Seminarium: Postępy w Architekturach Komputerów".into(),
                slug: "sem-ask".into(),
                points: Some(3),
            },
        ],
    }];

    let eval = evaluate_study_plan(&StudyInputs {
        plan_override: Some(StudyPlanId::InfInz2024),
        scope: EvaluationScope::CompletedOnly,
        az_exemptions: 0,
        now_utc: Utc::now(),
        profile: None,
        courses_catalog: &[],
        filters: &FilterData::default(),
        groups_by_id: &HashMap::new(),
        queued_actions: &[],
        course_details: &details,
        semester_history: &history,
        manual_credits: &[],
        overrides: &HashMap::new(),
    });

    let find_req = |id: &str| eval.requirements.iter().find(|r| r.id == id).unwrap();
    assert_eq!(find_req("tag_io").status, RequirementStatus::Met);
    assert_eq!(find_req("tag_pipo").status, RequirementStatus::Met);
    assert_eq!(find_req("tag_ask").status, RequirementStatus::Unmet);
    // Pool must be 6 ECTS (only weppo), NOT 12 and NOT 9.
    assert_eq!(find_req("thematic_pool").current_value, 6);
}

#[test]
fn full_engineer_2024_plan_passes_when_all_requirements_met() {
    let mut details = HashMap::new();
    let entries = vec![
        ("am", "Analiza matematyczna", 10, "Obowiązkowy 1", vec![]),
        ("log", "Logika dla informatyków", 8, "Obowiązkowy 1", vec![]),
        ("alg", "Algebra", 8, "Obowiązkowy 1", vec![]),
        ("mp", "Metody programowania", 9, "Obowiązkowy 1", vec![]),
        ("an", "Analiza numeryczna", 8, "Obowiązkowy 2", vec![]),
        ("md", "Matematyka dyskretna (M)", 8, "Obowiązkowy 2", vec![]),
        (
            "aisd",
            "Algorytmy i struktury danych (L)",
            12,
            "Obowiązkowy 2",
            vec![],
        ),
        // Core thematic + I1/IInz/KInz courses
        (
            "rpis",
            "Rachunek prawdopodobieństwa i statystyka",
            6,
            "Informatyczny 1",
            vec!["Rachunek prawdopodobieństwa i statystyka"],
        ),
        (
            "io",
            "Inżynieria oprogramowania",
            6,
            "Informatyczny 1",
            vec!["Inżynieria oprogramowania"],
        ),
        (
            "pipo",
            "Programowanie obiektowe",
            6,
            "Informatyczny 1",
            vec!["Projektowanie i programowanie obiektowe"],
        ),
        (
            "so",
            "Systemy operacyjne",
            6,
            "Informatyczny 1",
            vec!["Systemy operacyjne"],
        ),
        (
            "sk",
            "Sieci komputerowe",
            6,
            "Informatyczny 1",
            vec!["Sieci komputerowe"],
        ),
        (
            "bd",
            "Bazy danych",
            6,
            "Informatyczny 1",
            vec!["Bazy danych"],
        ),
        (
            "pf",
            "Programowanie funkcyjne",
            6,
            "Informatyczny 1",
            vec![],
        ),
        (
            "pw",
            "Programowanie współbieżne",
            6,
            "Informatyczny 1",
            vec![],
        ),
        (
            "komp",
            "Konstrukcja kompilatorów",
            6,
            "Informatyczny 1",
            vec![],
        ),
        (
            "ask",
            "Systemy wbudowane",
            6,
            "Informatyczny inż.",
            vec!["Architektury systemów komputerowych"],
        ),
        (
            "grafika",
            "Podstawy grafiki komputerowej",
            6,
            "Informatyczny inż.",
            vec![],
        ),
        (
            "kinz1",
            "Kurs projektowania aplikacji ASP.NET",
            5,
            "Kurs inżynierski",
            vec![],
        ),
        (
            "kinz2",
            "Podstawy elektroniki, elektrotechniki i miernictwa",
            5,
            "Kurs inżynierski",
            vec![],
        ),
        (
            "proj",
            "Projekt: Kuźnia rdzeni",
            6,
            "Projekt",
            vec!["Praca zespołowa"],
        ),
        (
            "ps",
            "Proseminarium: Wizualizacja danych",
            3,
            "Proseminarium",
            vec![],
        ),
        (
            "owi",
            "Ochrona własności intelektualnej",
            2,
            "Nieinformatyczny",
            vec!["Ochrona własności intelektualnej"],
        ),
        (
            "ekon",
            "Ekonomia w IT",
            2,
            "Humanistyczno-społeczny",
            vec!["Ekonomia"],
        ),
        (
            "hs1",
            "Filozofia umysłu",
            5,
            "Humanistyczno-społeczny",
            vec![],
        ),
        ("k1", "Kurs języka Java", 6, "K1 - kurs podstawowy", vec![]),
        (
            "i1extra",
            "Sztuczna inteligencja",
            6,
            "Informatyczny 1",
            vec![],
        ),
        (
            "i1extra2",
            "Systemy rozproszone",
            6,
            "Informatyczny 1",
            vec![],
        ),
        (
            "i1extra3",
            "Bezpieczeństwo systemów",
            6,
            "Informatyczny 1",
            vec![],
        ),
    ];

    let mut sem_courses = Vec::new();
    for (slug, name, pts, ctype, tags) in entries {
        details.insert(
            slug.to_string(),
            make_detail(slug, name, pts, ctype, &tags, None),
        );
        sem_courses.push(TimetableCourseEntry {
            name: name.to_string(),
            slug: slug.to_string(),
            points: Some(pts),
        });
    }

    let history = vec![SemesterHistoryRecord {
        semester_id: 10,
        semester_name: "Past".into(),
        total_ects: None,
        courses: sem_courses,
    }];

    // Add manual credits: Internship (4), English B2 (12), Diploma thesis (10).
    let manual = vec![
        make_manual(1, "Praktyka zawodowa", 4, "internship", &[]),
        make_manual(2, "Lektorat angielski B2", 12, "language", &[]),
        make_manual(3, "Praca inżynierska", 10, "thesis", &[]),
    ];

    // Total raw:
    // O: 10+8+8+9+8+8+12 = 63
    // I1: 6*9 = 54; IInz: 12 -> total I = 66
    // KInz: 10; K1: 6 -> total K = 16
    // P: 6
    // O+I+K+P = 63 + 66 + 16 + 6 = 151? Wait: add one more 20 ECTS or 19 ECTS I1/K1 to reach O+I+K+P >= 170 and total >= 210!
    // Let's check what we currently have:
    // 63 + 66 + 16 + 6 + 3(PS) + 2(OWI) + 7(HS) + 4(Int) + 12(Lang) + 10(Thesis) = 189.
    // Let's add 21 ECTS of I1/K1 so O+I+K+P = 172 >= 170 and Total = 210!
    details.insert(
        "i1extra4".into(),
        make_detail(
            "i1extra4",
            "Zaawansowane bazy",
            6,
            "Informatyczny 1",
            &[],
            None,
        ),
    );
    details.insert(
        "i1extra5".into(),
        make_detail(
            "i1extra5",
            "Eksploracja danych",
            6,
            "Informatyczny 1",
            &[],
            None,
        ),
    );
    details.insert(
        "i1extra6".into(),
        make_detail("i1extra6", "Grafika 3D", 6, "Informatyczny 1", &[], None),
    );
    details.insert(
        "k1extra".into(),
        make_detail(
            "k1extra",
            "Kurs Linux",
            3,
            "K1 - kurs podstawowy",
            &[],
            None,
        ),
    );

    let mut history = history;
    history[0].courses.extend([
        TimetableCourseEntry {
            name: "Zaawansowane bazy".into(),
            slug: "i1extra4".into(),
            points: Some(6),
        },
        TimetableCourseEntry {
            name: "Eksploracja danych".into(),
            slug: "i1extra5".into(),
            points: Some(6),
        },
        TimetableCourseEntry {
            name: "Grafika 3D".into(),
            slug: "i1extra6".into(),
            points: Some(6),
        },
        TimetableCourseEntry {
            name: "Kurs Linux".into(),
            slug: "k1extra".into(),
            points: Some(3),
        },
    ]);

    let eval = evaluate_study_plan(&StudyInputs {
        plan_override: Some(StudyPlanId::InfInz2024),
        scope: EvaluationScope::CompletedOnly,
        az_exemptions: 0,
        now_utc: Utc::now(),
        profile: None,
        courses_catalog: &[],
        filters: &FilterData::default(),
        groups_by_id: &HashMap::new(),
        queued_actions: &[],
        course_details: &details,
        semester_history: &history,
        manual_credits: &manual,
        overrides: &HashMap::new(),
    });

    assert_eq!(eval.total_ects_counted, 227); // HS was 2+5 = 7, capped at 6 -> 228 - 1 = 227
    assert_eq!(eval.total_ects_raw, 228);
    let hs_cap = eval
        .caps
        .iter()
        .find(|c| c.category == CourseCategory::HumanitiesSocial)
        .expect("hs cap");
    assert!(hs_cap.exceeded);
    assert_eq!(
        (hs_cap.raw_ects, hs_cap.counted_ects, hs_cap.cap),
        (7, 6, 6)
    );

    let unmet: Vec<_> = eval
        .requirements
        .iter()
        .filter(|r| r.status != RequirementStatus::Met)
        .map(|r| r.id.clone())
        .collect();
    assert!(unmet.is_empty(), "Unexpected unmet requirements: {unmet:?}");
}

#[test]
fn bsc_2022_and_2019_plans_evaluate_specific_thresholds_and_thesis_exclusion() {
    let mut details = HashMap::new();
    let entries = vec![
        ("am", "Analiza matematyczna", 10, "Obowiązkowy 1", vec![]),
        ("log", "Logika dla informatyków", 8, "Obowiązkowy 1", vec![]),
        ("alg", "[IM] Algebra 1R", 8, "Matematyczny", vec![]),
        ("mp", "Metody programowania", 9, "Obowiązkowy 1", vec![]),
        ("an", "Analiza numeryczna", 8, "Obowiązkowy 2", vec![]),
        ("md", "Matematyka dyskretna (L)", 8, "Obowiązkowy 2", vec![]),
        (
            "aisd",
            "Algorytmy i struktury danych (L)",
            12,
            "Obowiązkowy 2",
            vec![],
        ),
        (
            "rpis",
            "RPiS",
            6,
            "Informatyczny 1",
            vec!["Rachunek prawdopodobieństwa i statystyka"],
        ),
        (
            "io",
            "IO",
            6,
            "Informatyczny 1",
            vec!["Inżynieria oprogramowania"],
        ),
        (
            "pipo",
            "PiPO",
            6,
            "Informatyczny 1",
            vec!["Projektowanie i programowanie obiektowe"],
        ),
        (
            "ask",
            "ASK",
            6,
            "Informatyczny 1",
            vec!["Architektury systemów komputerowych"],
        ),
        ("so", "SO", 6, "Informatyczny 1", vec!["Systemy operacyjne"]),
        ("sk", "SK", 6, "Informatyczny 1", vec!["Sieci komputerowe"]),
        ("bd", "BD", 6, "Informatyczny 1", vec!["Bazy danych"]),
        ("i1a", "PF", 6, "Informatyczny 1", vec![]),
        ("i1b", "PW", 6, "Informatyczny 1", vec![]),
        ("k1a", "Kurs C", 6, "K1 - kurs podstawowy", vec![]),
        ("k1b", "Kurs Python", 6, "K1 - kurs podstawowy", vec![]),
        ("k1c", "Kurs Rust", 6, "K1 - kurs podstawowy", vec![]),
        ("proj", "Projekt indywidualny", 6, "Projekt", vec![]),
        ("ps", "Proseminarium: Grafy", 3, "Proseminarium", vec![]),
        (
            "owi",
            "OWI",
            2,
            "Nieinformatyczny",
            vec!["Ochrona własności intelektualnej"],
        ),
        ("hs1", "HS1", 5, "Humanistyczno-społeczny", vec![]),
    ];

    let mut sem_courses = Vec::new();
    for (slug, name, pts, ctype, tags) in entries {
        details.insert(
            slug.to_string(),
            make_detail(slug, name, pts, ctype, &tags, None),
        );
        sem_courses.push(TimetableCourseEntry {
            name: name.to_string(),
            slug: slug.to_string(),
            points: Some(pts),
        });
    }
    let history = vec![SemesterHistoryRecord {
        semester_id: 1,
        semester_name: "Past".into(),
        total_ects: None,
        courses: sem_courses,
    }];
    let manual = vec![
        make_manual(1, "Praktyka", 3, "internship", &[]),
        make_manual(2, "Angielski B2", 12, "language", &[]),
        make_manual(3, "Praca licencjacka", 10, "thesis", &[]),
    ];
    let profile = StudentProfile {
        study_semester: Some("6".into()),
        ..Default::default()
    };

    // O(63) + I1(54) + K1(18) + P(6) = 141 >= 140; + PS(3) + OWI(2) + HS(5) + Int(3) + Lang(12) + Thesis(10) = 176 (need 180)
    // With 180 total check: add 4 ECTS course
    details.insert(
        "k1d".into(),
        make_detail("k1d", "Kurs Git", 4, "K1 - kurs podstawowy", &[], None),
    );
    let mut history = history;
    history[0].courses.push(TimetableCourseEntry {
        name: "Kurs Git".into(),
        slug: "k1d".into(),
        points: Some(4),
    });

    // 1. InfLic2022: individual project suffices, 180 ECTS met, thesis excluded from sem 6 progress (170 == 170!)
    let eval_lic22 = evaluate_study_plan(&StudyInputs {
        plan_override: Some(StudyPlanId::InfLic2022),
        scope: EvaluationScope::CompletedOnly,
        az_exemptions: 0,
        now_utc: Utc::now(),
        profile: Some(&profile),
        courses_catalog: &[],
        filters: &FilterData::default(),
        groups_by_id: &HashMap::new(),
        queued_actions: &[],
        course_details: &details,
        semester_history: &history,
        manual_credits: &manual,
        overrides: &HashMap::new(),
    });
    assert_eq!(eval_lic22.total_ects_counted, 180);
    assert!(eval_lic22
        .requirements
        .iter()
        .all(|r| r.status == RequirementStatus::Met));
    let sp = eval_lic22.semester_progress.expect("sem 6 progress");
    assert_eq!(sp.target_ects, 170);
    assert_eq!(sp.counted_ects_excl_thesis, 170);
    assert!(sp.meets_target);

    // 2. InfLic2019: requires explicit `Praca zespołowa` tag (currently missing!)
    let eval_lic19 = evaluate_study_plan(&StudyInputs {
        plan_override: Some(StudyPlanId::InfLic2019),
        scope: EvaluationScope::CompletedOnly,
        az_exemptions: 0,
        now_utc: Utc::now(),
        profile: Some(&profile),
        courses_catalog: &[],
        filters: &FilterData::default(),
        groups_by_id: &HashMap::new(),
        queued_actions: &[],
        course_details: &details,
        semester_history: &history,
        manual_credits: &manual,
        overrides: &HashMap::new(),
    });
    let tw_req = eval_lic19
        .requirements
        .iter()
        .find(|r| r.id == "team_work")
        .expect("team_work requirement in 2019 plan");
    assert_eq!(tw_req.status, RequirementStatus::Unmet);

    // 3. InfInz2019: requires team_project, team_work, kinz, iinz, economics, internship>=4
    let eval_inz19 = evaluate_study_plan(&StudyInputs {
        plan_override: Some(StudyPlanId::InfInz2019),
        scope: EvaluationScope::CompletedOnly,
        az_exemptions: 0,
        now_utc: Utc::now(),
        profile: Some(&profile),
        courses_catalog: &[],
        filters: &FilterData::default(),
        groups_by_id: &HashMap::new(),
        queued_actions: &[],
        course_details: &details,
        semester_history: &history,
        manual_credits: &manual,
        overrides: &HashMap::new(),
    });
    assert_eq!(eval_inz19.total_ects_target, 210);
    assert!(eval_inz19.requirements.iter().any(|r| r.id == "team_work"));
    assert!(eval_inz19.requirements.iter().any(|r| r.id == "cat_kinz"));
    assert!(eval_inz19.requirements.iter().any(|r| r.id == "tag_e"));
}

#[test]
fn msc_2024_plan_evaluates_specialty_depth_az_exemption_and_english_course() {
    let mut details = HashMap::new();
    details.insert(
        "jfizo".into(),
        make_detail(
            "jfizo",
            "Języki formalne i złożoność obliczeniowa",
            9,
            "Obowiązkowy 3",
            &[],
            None,
        ),
    );
    details.insert(
        "az1".into(),
        make_detail(
            "az1",
            "Algorytmy strumieniowe",
            6,
            "I2.T - teoria inf.",
            &["algorytmika i złożoność obliczeniowa"],
            None,
        ),
    );
    details.insert(
        "sy1".into(),
        make_detail(
            "sy1",
            "Kryptoanaliza stosowana",
            6,
            "I2.Z - zastosowania inf.",
            &["systemy sieciowe i komputerowe"],
            Some("Angielski"),
        ),
    );
    details.insert(
        "sy2".into(),
        make_detail(
            "sy2",
            "Programowanie układów FPGA",
            6,
            "I2.Z - zastosowania inf.",
            &["systemy sieciowe i komputerowe"],
            None,
        ),
    );
    details.insert(
        "pd1".into(),
        make_detail(
            "pd1",
            "Uczenie maszynowe",
            6,
            "I2.Z - zastosowania inf.",
            &["przetwarzanie danych"],
            None,
        ),
    );
    details.insert(
        "sem1".into(),
        make_detail(
            "sem1",
            "Seminarium: Postępy w Architekturach",
            6,
            "Seminarium",
            &["systemy sieciowe i komputerowe"],
            None,
        ),
    );
    details.insert(
        "hs".into(),
        make_detail("hs", "Etyka AI", 5, "Humanistyczno-społeczny", &[], None),
    );
    details.insert(
        "i2ext1".into(),
        make_detail(
            "i2ext1",
            "Kombinatoryka",
            6,
            "I2.T - teoria inf.",
            &[],
            None,
        ),
    );
    details.insert(
        "i2ext2".into(),
        make_detail(
            "i2ext2",
            "Modele językowe",
            6,
            "I2.Z - zastosowania inf.",
            &[],
            None,
        ),
    );

    let history = vec![SemesterHistoryRecord {
        semester_id: 1,
        semester_name: "2025/26 zimowy".into(),
        total_ects: None,
        courses: details
            .values()
            .map(|d| TimetableCourseEntry {
                name: d.name.clone(),
                slug: d.slug.clone(),
                points: d.points,
            })
            .collect(),
    }];

    let manual = vec![
        make_manual(1, "English B2+", 4, "language", &[]),
        make_manual(2, "Master's thesis", 20, "thesis", &[]),
    ];

    // With az_exemptions = 1, AZ requirement drops from 12 to 6 ECTS!
    let eval = evaluate_study_plan(&StudyInputs {
        plan_override: Some(StudyPlanId::InfMgr2024),
        scope: EvaluationScope::CompletedOnly,
        az_exemptions: 1,
        now_utc: Utc::now(),
        profile: None,
        courses_catalog: &[],
        filters: &FilterData::default(),
        groups_by_id: &HashMap::new(),
        queued_actions: &[],
        course_details: &details,
        semester_history: &history,
        manual_credits: &manual,
        overrides: &HashMap::new(),
    });

    // SY depth = 6(sy1) + 6(sy2) + 6(sem1) = 18 >= 15!
    // I2 = 6*6 = 36 >= 36!
    // S = 6 >= 6!
    // Total = 9 + 36 + 6 + 5 + 4 + 20 = 80 (need 90)
    let unmet: Vec<_> = eval
        .requirements
        .iter()
        .filter(|r| r.status != RequirementStatus::Met)
        .map(|r| r.id.clone())
        .collect();
    assert_eq!(unmet, vec!["total_ects"]);
}

#[test]
fn deduplicates_retakes_enforces_caps_and_checks_semester_progression() {
    let mut details = HashMap::new();
    details.insert(
        "log-old".into(),
        make_detail(
            "log-old",
            "Logika dla informatyków",
            8,
            "Obowiązkowy 1",
            &[],
            None,
        ),
    );
    details.insert(
        "log-new".into(),
        make_detail(
            "log-new",
            "Logika dla informatyków",
            8,
            "Obowiązkowy 1",
            &[],
            None,
        ),
    );
    details.insert(
        "hs1".into(),
        make_detail("hs1", "HS 1", 5, "Humanistyczno-społeczny", &[], None),
    );
    details.insert(
        "hs2".into(),
        make_detail("hs2", "HS 2", 5, "Humanistyczno-społeczny", &[], None),
    );

    let history = vec![
        SemesterHistoryRecord {
            semester_id: 1,
            semester_name: "2024/25 zimowy".into(),
            total_ects: Some(8),
            courses: vec![TimetableCourseEntry {
                name: "Logika dla informatyków".into(),
                slug: "log-old".into(),
                points: Some(8),
            }],
        },
        SemesterHistoryRecord {
            semester_id: 2,
            semester_name: "2025/26 zimowy".into(),
            total_ects: Some(18),
            courses: vec![
                TimetableCourseEntry {
                    name: "Logika dla informatyków".into(),
                    slug: "log-new".into(),
                    points: Some(8),
                },
                TimetableCourseEntry {
                    name: "HS 1".into(),
                    slug: "hs1".into(),
                    points: Some(5),
                },
                TimetableCourseEntry {
                    name: "HS 2".into(),
                    slug: "hs2".into(),
                    points: Some(5),
                },
            ],
        },
    ];

    let profile = StudentProfile {
        study_semester: Some("2".into()),
        ..Default::default()
    };

    let eval = evaluate_study_plan(&StudyInputs {
        plan_override: Some(StudyPlanId::InfLic2022),
        scope: EvaluationScope::CompletedOnly,
        az_exemptions: 0,
        now_utc: Utc::now(),
        profile: Some(&profile),
        courses_catalog: &[],
        filters: &FilterData::default(),
        groups_by_id: &HashMap::new(),
        queued_actions: &[],
        course_details: &details,
        semester_history: &history,
        manual_credits: &[],
        overrides: &HashMap::new(),
    });

    // Logika deduplicated (8 once) + HS raw 10 capped at 6 => raw 18, counted 14.
    assert_eq!(eval.total_ects_raw, 18);
    assert_eq!(eval.total_ects_counted, 14);
    assert_eq!(
        eval.courses
            .iter()
            .filter(|c| c.deduplicated_duplicate)
            .count(),
        1
    );
    let sp = eval.semester_progress.expect("semester progress");
    assert_eq!(sp.target_ects, 60);
    assert_eq!(sp.min_with_deficit, 50);
    assert!(!sp.meets_with_deficit);
    assert!(!sp.overdue_mandatory.is_empty());

    // Excluding hs2 drops raw to 13 and counted to 13.
    let mut overrides = HashMap::new();
    overrides.insert(
        "hs2".to_string(),
        CourseOverrideRecord {
            slug: "hs2".into(),
            excluded: true,
            note: None,
        },
    );
    let eval_excl = evaluate_study_plan(&StudyInputs {
        plan_override: Some(StudyPlanId::InfLic2022),
        scope: EvaluationScope::CompletedOnly,
        az_exemptions: 0,
        now_utc: Utc::now(),
        profile: Some(&profile),
        courses_catalog: &[],
        filters: &FilterData::default(),
        groups_by_id: &HashMap::new(),
        queued_actions: &[],
        course_details: &details,
        semester_history: &history,
        manual_credits: &[],
        overrides: &overrides,
    });
    assert_eq!(eval_excl.total_ects_counted, 13);
}

#[test]
fn planned_scope_marks_planned_only_requirements_and_current_semester_ects() {
    let mut details = HashMap::new();
    details.insert(
        "aisd-26z".into(),
        make_detail(
            "aisd-26z",
            "Algorytmy i struktury danych",
            12,
            "Obowiązkowy 2",
            &[],
            None,
        ),
    );
    details.insert(
        "so-26z".into(),
        make_detail(
            "so-26z",
            "Systemy operacyjne",
            6,
            "Informatyczny 1",
            &["Systemy operacyjne"],
            None,
        ),
    );

    let mut groups = HashMap::new();
    groups.insert(
        101,
        GroupJson {
            id: 101,
            limit: 20,
            extra: String::new(),
            auto_enrollment: false,
            course: CourseRef {
                url: "/courses/aisd-26z".into(),
                name: "Algorytmy i struktury danych".into(),
                short_name: "AiSD".into(),
            },
            group_type: "ćwiczenia".into(),
            url: String::new(),
            teacher: TeacherRef {
                id: None,
                url: String::new(),
                name: "Jan".into(),
            },
            num_enrolled: 10,
            term: Vec::new(),
            guaranteed_spots: Vec::new(),
            is_enrolled: true,
            is_enqueued: false,
            is_pinned: false,
            can_enqueue: false,
            can_dequeue: true,
            action_url: String::new(),
            num_enqueued: None,
            priority: None,
        },
    );
    groups.insert(
        102,
        GroupJson {
            id: 102,
            limit: 20,
            extra: String::new(),
            auto_enrollment: false,
            course: CourseRef {
                url: "/courses/so-26z".into(),
                name: "Systemy operacyjne".into(),
                short_name: "SO".into(),
            },
            group_type: "pracownia".into(),
            url: String::new(),
            teacher: TeacherRef {
                id: None,
                url: String::new(),
                name: "Jan".into(),
            },
            num_enrolled: 10,
            term: Vec::new(),
            guaranteed_spots: Vec::new(),
            is_enrolled: false,
            is_enqueued: false,
            is_pinned: true,
            can_enqueue: true,
            can_dequeue: false,
            action_url: String::new(),
            num_enqueued: None,
            priority: None,
        },
    );

    let eval = evaluate_study_plan(&StudyInputs {
        plan_override: Some(StudyPlanId::InfInz2024),
        scope: EvaluationScope::WithPlanned,
        az_exemptions: 0,
        now_utc: Utc::now(),
        profile: None,
        courses_catalog: &[],
        filters: &FilterData::default(),
        groups_by_id: &groups,
        queued_actions: &[],
        course_details: &details,
        semester_history: &[],
        manual_credits: &[],
        overrides: &HashMap::<String, CourseOverrideRecord>::new(),
    });

    assert_eq!(eval.current_semester.enrolled_ects, 12);
    assert_eq!(eval.current_semester.pinned_ects, 6);
    assert_eq!(eval.current_semester.total_planned_ects, 18);

    let aisd_req = eval
        .requirements
        .iter()
        .find(|r| r.id == "mandatory_aisd")
        .unwrap();
    assert_eq!(aisd_req.status, RequirementStatus::Met);

    let so_req = eval.requirements.iter().find(|r| r.id == "tag_so").unwrap();
    assert_eq!(so_req.status, RequirementStatus::MetWithPlanned);

    let actions: Vec<QueuedActionRecord> = Vec::new();
    assert!(actions.is_empty());
}

#[test]
fn parses_timetable_html_course_table_and_sqlite_roundtrips() {
    let html = r#"
    <!DOCTYPE html>
    <html><body>
      <div class="dropdown">
        <button disabled><strong>Semestr 2025/26 letni</strong></button>
        <a class="semester-link" href="/timetable/semester/12/">2025/26 zimowy</a>
      </div>
      <script id="timetable-data" type="application/json">[]</script>
      <table id="enr-schedule-listByCourse">
        <tfoot><tr><td>Suma:</td><td class="ects">15</td></tr></tfoot>
        <tbody>
          <tr class="courseHeader">
            <td class="name"><a href="/courses/aisd-25l">Algorytmy i struktury danych</a></td>
            <td class="ects">12</td>
          </tr>
          <tr class="courseHeader">
            <td class="name"><a href="/courses/ps-25l">Proseminarium</a></td>
            <td class="ects">3</td>
          </tr>
        </tbody>
      </table>
    </body></html>
    "#;

    let tt = parse_timetable_html(html).expect("parse timetable");
    assert_eq!(tt.current_semester.as_deref(), Some("2025/26 letni"));
    assert_eq!(tt.total_ects, Some(15));
    assert_eq!(tt.semesters.len(), 1);
    assert_eq!(tt.courses.len(), 2);
    assert_eq!(tt.courses[0].slug, "aisd-25l");
    assert_eq!(tt.courses[0].points, Some(12));

    let db = Database::open_in_memory().expect("in-memory db");
    let detail = make_detail(
        "aisd-25l",
        "Algorytmy i struktury danych",
        12,
        "Obowiązkowy 2",
        &[],
        None,
    );
    db.save_course_detail(&detail).unwrap();
    assert_eq!(
        db.load_course_detail("aisd-25l").unwrap().unwrap().points,
        Some(12)
    );

    db.save_semester_history(&SemesterHistoryRecord {
        semester_id: 12,
        semester_name: "2025/26 zimowy".into(),
        total_ects: Some(15),
        courses: tt.courses.clone(),
    })
    .unwrap();
    assert_eq!(db.load_semester_history().unwrap().len(), 1);

    let mid = db
        .insert_manual_credit(&NewManualCredit {
            title: "Praktyka".into(),
            ects: 4,
            category: "internship".into(),
            tags: vec![],
            semester: None,
            note: None,
        })
        .unwrap();
    assert_eq!(db.list_manual_credits().unwrap().len(), 1);
    assert!(db.delete_manual_credit(mid).unwrap());

    db.set_course_excluded("aisd-25l", true, Some("extra"))
        .unwrap();
    assert!(db.list_course_overrides().unwrap()["aisd-25l"].excluded);
}

#[test]
fn parses_timetable_html_with_nulls_and_null_is_enrolled() {
    let html = r#"
    <!DOCTYPE html>
    <html><body>
      <div class="dropdown">
        <button disabled><strong>2025/26 letni</strong></button>
        <div class="dropdown-menu">
          <a href="/timetable/semester/354/">2025/26 zimowy</a>
        </div>
      </div>
      <script id="timetable-data" type="application/json">
        [
          {
            "id": 1001,
            "type": "Wykład",
            "course": {"slug": "alg", "name": "Algebra", "url": "/courses/alg", "shortName": null},
            "teacher": {"id": 7, "name": null, "url": null},
            "term": [{"id": 10, "dayOfWeek": null, "start_time": null, "end_time": null, "classrooms": null}],
            "is_enrolled": null
          },
          {
            "id": "not-an-int-should-be-skipped"
          }
        ]
      </script>
    </body></html>
    "#;

    let tt = parse_timetable_html(html).expect("parse timetable with nulls");
    assert_eq!(tt.current_semester.as_deref(), Some("2025/26 letni"));
    assert_eq!(tt.semesters.len(), 1);
    assert_eq!(tt.semesters[0].id, 354);
    assert_eq!(tt.groups.len(), 1);
    assert!(tt.groups[0].is_enrolled);
    assert_eq!(tt.groups[0].course.name, "Algebra");
    assert_eq!(tt.groups[0].term.len(), 1);
}

#[test]
fn shift_lowercase_r_resolves_to_sync_history() {
    let keymap = Keymap::from_config(&Config::default().keybindings);
    let combo = KeyCombo::from_event(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::SHIFT));
    assert_eq!(
        keymap.normal.resolve(&[combo]),
        ResolveResult::Matched(Action::SyncHistory)
    );
}

#[tokio::test]
async fn sync_study_history_probes_older_semesters_and_survives_failures() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/timetable/"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"<!DOCTYPE html><html><body>
              <div class="dropdown">
                <button disabled><strong>2025/26 letni</strong></button>
                <a class="semester-link" href="/timetable/semester/354/">2025/26 zimowy</a>
                <a class="semester-link" href="/timetable/semester/353/">2024/25 letni</a>
              </div>
              <script id="timetable-data" type="application/json">[]</script>
              <table id="enr-schedule-listByCourse">
                <tfoot><tr><td>Suma:</td><td class="ects">10</td></tr></tfoot>
                <tbody>
                  <tr class="courseHeader">
                    <td class="name"><a href="/courses/analiza">Analiza matematyczna</a></td>
                    <td class="ects">10</td>
                  </tr>
                </tbody>
              </table>
            </body></html>"#,
        ))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/timetable/semester/354/"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"<!DOCTYPE html><html><body>
              <div class="dropdown">
                <button disabled><strong>2025/26 zimowy</strong></button>
                <a class="semester-link" href="/timetable/semester/354/">2025/26 zimowy</a>
                <a class="semester-link" href="/timetable/semester/353/">2024/25 letni</a>
              </div>
              <script id="timetable-data" type="application/json">
                [{"id": 500, "type": "Wykład", "course": {"slug": "aisd", "name": "AiSD", "url": "/courses/aisd"}, "term": [], "is_enrolled": null}]
              </script>
              <table id="enr-schedule-listByCourse">
                <tfoot><tr><td>Suma:</td><td class="ects">12</td></tr></tfoot>
                <tbody>
                  <tr class="courseHeader">
                    <td class="name"><a href="/courses/aisd">AiSD</a></td>
                    <td class="ects">12</td>
                  </tr>
                </tbody>
              </table>
            </body></html>"#,
        ))
        .mount(&server)
        .await;

    // Visible semester 353 fails transiently with 500 — sync should record failure, not abort.
    Mock::given(method("GET"))
        .and(path("/timetable/semester/353/"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;

    // Hidden (visible=False) older semester 352 discovered via backward probing!
    Mock::given(method("GET"))
        .and(path("/timetable/semester/352/"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"<!DOCTYPE html><html><body>
              <div class="dropdown">
                <button disabled><strong>2024/25 zimowy</strong></button>
              </div>
              <script id="timetable-data" type="application/json">[]</script>
              <table id="enr-schedule-listByCourse">
                <tfoot><tr><td>Suma:</td><td class="ects">9</td></tr></tfoot>
                <tbody>
                  <tr class="courseHeader">
                    <td class="name"><a href="/courses/mp">Metody programowania</a></td>
                    <td class="ects">9</td>
                  </tr>
                </tbody>
              </table>
            </body></html>"#,
        ))
        .mount(&server)
        .await;

    // Probing stops at 351 -> 404.
    Mock::given(method("GET"))
        .and(path("/timetable/semester/351/"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;

    for slug in ["analiza", "aisd", "mp"] {
        Mock::given(method("GET"))
            .and(path(format!("/courses/{slug}")))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_string(format!("<html><body><h1>{slug}</h1></body></html>")),
            )
            .mount(&server)
            .await;
    }

    let client =
        ZapisyClient::new(&server.uri(), &format!("{}/cas/", server.uri()), 20, "en").unwrap();
    let db = Database::open_in_memory().unwrap();

    let res = sync_study_history(&client, &db, true, false)
        .await
        .expect("sync should survive 500 on one semester and probe 352");

    assert_eq!(res.semesters_failed, 1);
    assert!(res.semesters_fetched >= 2);
    assert_eq!(res.total_courses, 3);

    let history = db.load_semester_history().unwrap();
    assert!(history.iter().any(|h| h.semester_id == 354));
    assert!(history
        .iter()
        .any(|h| h.semester_id == 352 && h.total_ects == Some(9)));

    let known = load_known_semesters(&db);
    assert!(known.iter().any(|s| s.id == 352));
    assert!(known.iter().any(|s| s.id == 354));
}

#[test]
fn parses_multiline_whitespace_semester_hrefs() {
    let html = r#"
    <!DOCTYPE html>
    <html><body>
      <div class="dropdown">
        <div class="btn-group">
          <button disabled><strong>Semestr 2026/27 zimowy</strong></button>
          <div class="dropdown-menu">
            <a class="dropdown-item semester-link" href="
                            /timetable/semester/354/
                        ">2026/27 zimowy</a>
            <a class="dropdown-item semester-link" href="
                            /timetable/semester/353/
                        ">2025/26 letni</a>
            <a class="dropdown-item semester-link" href="
                            /timetable/semester/352/
                        ">2025/26 zimowy</a>
            <a class="dropdown-item semester-link" href="
                            /timetable/semester/351/
                        ">2024/25 letni</a>
            <a class="dropdown-item semester-link" href="
                            /timetable/semester/350/
                        ">2024/25 zimowy</a>
          </div>
        </div>
      </div>
      <table id="enr-schedule-listByCourse">
        <tfoot><tr><td>Suma punktów ECTS:</td><td class="ects">32</td></tr></tfoot>
        <tbody>
          <tr class="courseHeader">
            <td class="name"><a href="
                /courses/kurs-wstep-do-programowania-w-jezyku-c-202526-zimowy
            ">Wstęp do programowania w języku C</a></td>
            <td class="ects">5</td>
          </tr>
        </tbody>
      </table>
    </body></html>
    "#;

    let tt = parse_timetable_html(html).expect("parse multiline whitespace hrefs");
    assert_eq!(tt.current_semester.as_deref(), Some("2026/27 zimowy"));
    let ids: Vec<i64> = tt.semesters.iter().map(|s| s.id).collect();
    assert_eq!(ids, vec![354, 353, 352, 351, 350]);
    assert_eq!(
        tt.courses[0].slug,
        "kurs-wstep-do-programowania-w-jezyku-c-202526-zimowy"
    );
}

#[tokio::test]
async fn sync_study_history_filters_out_empty_semesters() {
    let server = MockServer::start().await;

    let dropdown = r#"
      <a class="dropdown-item semester-link" href="
          /timetable/semester/354/
      ">2026/27 zimowy</a>
      <a class="dropdown-item semester-link" href="
          /timetable/semester/353/
      ">2025/26 letni</a>
      <a class="dropdown-item semester-link" href="
          /timetable/semester/352/
      ">2025/26 zimowy</a>
      <a class="dropdown-item semester-link" href="
          /timetable/semester/351/
      ">2024/25 letni</a>
      <a class="dropdown-item semester-link" href="
          /timetable/semester/350/
      ">2024/25 zimowy</a>
    "#;

    Mock::given(method("GET"))
        .and(path("/timetable/"))
        .respond_with(ResponseTemplate::new(200).set_body_string(format!(
            r#"<!DOCTYPE html><html><body>
              <div class="dropdown">
                <button disabled><strong>Semestr 2026/27 zimowy</strong></button>
                <div class="dropdown-menu">{dropdown}</div>
              </div>
              <table id="enr-schedule-listByCourse">
                <tfoot><tr><td>Suma:</td><td class="ects">38</td></tr></tfoot>
                <tbody>
                  <tr class="courseHeader">
                    <td class="name"><a href="/courses/mia-26z">MIA</a></td>
                    <td class="ects">4</td>
                  </tr>
                </tbody>
              </table>
            </body></html>"#
        )))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/timetable/semester/353/"))
        .respond_with(ResponseTemplate::new(200).set_body_string(format!(
            r#"<!DOCTYPE html><html><body>
              <div class="dropdown">
                <button disabled><strong>Semestr 2025/26 letni</strong></button>
                <div class="dropdown-menu">{dropdown}</div>
              </div>
              <table id="enr-schedule-listByCourse">
                <tfoot><tr><td>Suma:</td><td class="ects">30</td></tr></tfoot>
                <tbody>
                  <tr class="courseHeader">
                    <td class="name"><a href="/courses/po-25l">PO</a></td>
                    <td class="ects">6</td>
                  </tr>
                </tbody>
              </table>
            </body></html>"#
        )))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/timetable/semester/352/"))
        .respond_with(ResponseTemplate::new(200).set_body_string(format!(
            r#"<!DOCTYPE html><html><body>
              <div class="dropdown">
                <button disabled><strong>Semestr 2025/26 zimowy</strong></button>
                <div class="dropdown-menu">{dropdown}</div>
              </div>
              <table id="enr-schedule-listByCourse">
                <tfoot><tr><td>Suma:</td><td class="ects">32</td></tr></tfoot>
                <tbody>
                  <tr class="courseHeader">
                    <td class="name"><a href="/courses/c-25z">Wstęp do C</a></td>
                    <td class="ects">5</td>
                  </tr>
                </tbody>
              </table>
            </body></html>"#
        )))
        .mount(&server)
        .await;

    for (id, label) in [
        (351, "2024/25 letni"),
        (350, "2024/25 zimowy"),
        (349, "2023/24 letni"),
    ] {
        Mock::given(method("GET"))
            .and(path(format!("/timetable/semester/{id}/")))
            .respond_with(ResponseTemplate::new(200).set_body_string(format!(
                r#"<!DOCTYPE html><html><body>
                  <div class="dropdown">
                    <button disabled><strong>Semestr {label}</strong></button>
                  </div>
                  <table id="enr-schedule-listByCourse">
                    <tfoot><tr><td>Suma:</td><td class="ects">0</td></tr></tfoot>
                    <tbody></tbody>
                  </table>
                </body></html>"#
            )))
            .mount(&server)
            .await;
    }

    Mock::given(method("GET"))
        .and(path("/timetable/semester/348/"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;

    for slug in ["mia-26z", "po-25l", "c-25z"] {
        Mock::given(method("GET"))
            .and(path(format!("/courses/{slug}")))
            .respond_with(ResponseTemplate::new(200).set_body_string("<html></html>"))
            .mount(&server)
            .await;
    }

    let client =
        ZapisyClient::new(&server.uri(), &format!("{}/cas/", server.uri()), 20, "en").unwrap();
    let db = Database::open_in_memory().unwrap();

    let res = sync_study_history(&client, &db, false, false)
        .await
        .expect("sync should succeed");

    let ids: Vec<i64> = res.known_semesters.iter().map(|s| s.id).collect();
    assert_eq!(ids, vec![354, 353, 352]);
    let loaded_ids: Vec<i64> = load_known_semesters(&db).iter().map(|s| s.id).collect();
    assert_eq!(loaded_ids, vec![354, 353, 352]);
}

#[test]
fn parses_live_zapisy_infobox_parenthesized_tags_and_resolves_requirements() {
    let ask_html = r#"<!DOCTYPE html><html><body>
      <h1>Architektury systemów komputerowych <small>2025/26 letni</small></h1>
      <table class="table table-bordered table-md-responsive table-infobox"><tbody>
        <tr><th>Język wykładowy</th><td>Polski</td></tr>
        <tr><th>Rodzaj</th><td>Informatyczny 1</td></tr>
        <tr><th>ECTS</th><td>8</td></tr>
        <tr><th>Tagi</th><td class="badges"><ul><li class="badge bg-success me-2">ASK (Architektury systemów komputerowych)</li></ul></td></tr>
        <tr><th>Grupy efektów kształcenia</th><td class="badges"><ul><li class="badge bg-info me-2">Architektury systemów komputerowych</li></ul></td></tr>
      </tbody></table>
    </body></html>"#;

    let po_html = r#"<!DOCTYPE html><html><body>
      <h1>Programowanie obiektowe <small>2025/26 letni</small></h1>
      <table class="table table-bordered table-md-responsive table-infobox"><tbody>
        <tr><th>Język wykładowy</th><td>Polski</td></tr>
        <tr><th>Rodzaj</th><td>Informatyczny 1</td></tr>
        <tr><th>ECTS</th><td>6</td></tr>
        <tr><th>Tagi</th><td class="badges"><ul><li class="badge bg-success me-2">PiPO (Projektowanie i programowanie obiektowe)</li></ul></td></tr>
        <tr><th>Grupy efektów kształcenia</th><td class="badges"><ul>
          <li class="badge bg-info me-2">Podstawy inżynierii oprogramowania</li>
          <li class="badge bg-info me-2">Programowanie i projektowanie obiektowe</li>
        </ul></td></tr>
      </tbody></table>
    </body></html>"#;

    let so_html = r#"<!DOCTYPE html><html><body>
      <h1>Systemy operacyjne <small>2026/27 zimowy</small></h1>
      <table class="table table-bordered table-md-responsive table-infobox"><tbody>
        <tr><th>Język wykładowy</th><td>Polski</td></tr>
        <tr><th>Rodzaj</th><td>Informatyczny 1</td></tr>
        <tr><th>ECTS</th><td>8</td></tr>
        <tr><th>Tagi</th><td class="badges"><ul><li class="badge bg-success me-2">SO (Systemy operacyjne)</li></ul></td></tr>
        <tr><th>Grupy efektów kształcenia</th><td class="badges"><ul><li class="badge bg-info me-2">Systemy operacyjne</li></ul></td></tr>
      </tbody></table>
    </body></html>"#;

    let mia_html = r#"<!DOCTYPE html><html><body>
      <h1>Metody implementacji algorytmów <small>2026/27 zimowy</small></h1>
      <table class="table table-bordered table-md-responsive table-infobox"><tbody>
        <tr><th>Język wykładowy</th><td>Polski</td></tr>
        <tr><th>Rodzaj</th><td>Inne</td></tr>
        <tr><th>ECTS</th><td>4</td></tr>
        <tr><th>Tagi</th><td class="badges"><ul><li class="badge bg-success me-2">AZ (algorytmika i złożoność obliczeniowa)</li></ul></td></tr>
      </tbody></table>
    </body></html>"#;

    let projekt_html = r#"<!DOCTYPE html><html><body>
      <h1>Projekt: Implementacja języka Fram <small>2026/27 zimowy</small></h1>
      <table class="table table-bordered table-md-responsive table-infobox"><tbody>
        <tr><th>Język wykładowy</th><td>Polski</td></tr>
        <tr><th>Rodzaj</th><td>Projekt</td></tr>
        <tr><th>ECTS</th><td>4</td></tr>
        <tr><th>Tagi</th><td class="badges"><ul><li class="badge bg-success me-2">PZ (Praca zespołowa)</li></ul></td></tr>
      </tbody></table>
    </body></html>"#;

    let mut details = HashMap::new();
    for (slug, html) in [
        ("architektury-systemow-komputerowych-202526-letni", ask_html),
        ("programowanie-obiektowe-202526-letni", po_html),
        ("systemy-operacyjne-202627-zimowy", so_html),
        ("metody-implementacji-algorytmow-202627-zimowy", mia_html),
        (
            "projekt-implementacja-jezyka-fram-202627-zimowy",
            projekt_html,
        ),
    ] {
        details.insert(slug.to_string(), parse_course_detail_html(slug, html));
    }

    let history = vec![
        SemesterHistoryRecord {
            semester_id: 353,
            semester_name: "2025/26 letni".into(),
            total_ects: Some(14),
            courses: vec![
                TimetableCourseEntry {
                    name: "Architektury systemów komputerowych".into(),
                    slug: "architektury-systemow-komputerowych-202526-letni".into(),
                    points: Some(8),
                },
                TimetableCourseEntry {
                    name: "Programowanie obiektowe".into(),
                    slug: "programowanie-obiektowe-202526-letni".into(),
                    points: Some(6),
                },
            ],
        },
        SemesterHistoryRecord {
            semester_id: 0,
            semester_name: "2026/27 zimowy".into(),
            total_ects: Some(16),
            courses: vec![
                TimetableCourseEntry {
                    name: "Systemy operacyjne".into(),
                    slug: "systemy-operacyjne-202627-zimowy".into(),
                    points: Some(8),
                },
                TimetableCourseEntry {
                    name: "Metody implementacji algorytmów".into(),
                    slug: "metody-implementacji-algorytmow-202627-zimowy".into(),
                    points: Some(4),
                },
                TimetableCourseEntry {
                    name: "Projekt: Implementacja języka Fram".into(),
                    slug: "projekt-implementacja-jezyka-fram-202627-zimowy".into(),
                    points: Some(4),
                },
            ],
        },
    ];

    let profile = StudentProfile {
        current_semester: Some("2026/27 zimowy".into()),
        ..Default::default()
    };

    let eval = evaluate_study_plan(&StudyInputs {
        plan_override: Some(StudyPlanId::InfInz2024),
        scope: EvaluationScope::WithEnrolled,
        az_exemptions: 0,
        now_utc: Utc::now(),
        profile: Some(&profile),
        courses_catalog: &[],
        filters: &FilterData::default(),
        groups_by_id: &HashMap::new(),
        queued_actions: &[],
        course_details: &details,
        semester_history: &history,
        manual_credits: &[],
        overrides: &HashMap::new(),
    });

    let req_status = |id: &str| {
        eval.requirements
            .iter()
            .find(|r| r.id == id)
            .unwrap_or_else(|| panic!("missing requirement {id}"))
            .clone()
    };

    assert_eq!(req_status("tag_ask").status, RequirementStatus::Met);
    assert_eq!(req_status("tag_pipo").status, RequirementStatus::Met);
    assert_eq!(req_status("tag_so").status, RequirementStatus::Met);
    // `Podstawy inżynierii oprogramowania` in Grupy efektów kształcenia must NOT satisfy tag_io.
    assert_eq!(req_status("tag_io").status, RequirementStatus::Unmet);
    // Team project badge `PZ (Praca zespołowa)` + Projekt must satisfy team project requirement.
    assert_eq!(req_status("project").status, RequirementStatus::Met);

    let pool = req_status("thematic_pool");
    assert_eq!(pool.current_value, 22);
    assert_eq!(pool.target_value, 28);

    let mia = eval
        .courses
        .iter()
        .find(|c| c.slug == "metody-implementacji-algorytmow-202627-zimowy")
        .expect("MIA course item");
    assert_eq!(mia.specialty_tags, vec![SpecialtyTag::AZ]);
}

#[test]
fn available_courses_for_requirement_excludes_taken_and_prioritizes_unmet_tags() {
    let mut filters = FilterData::default();
    filters.all_types.insert(1, "Informatyczny 1".into());
    filters.all_types.insert(2, "Projekt".into());
    filters
        .all_tags
        .insert(10, "ASK (Architektury systemów komputerowych)".into());
    filters.all_tags.insert(11, "BD (Bazy danych)".into());
    filters.all_tags.insert(12, "SK (Sieci komputerowe)".into());
    filters.all_tags.insert(13, "PZ (Praca zespołowa)".into());

    let catalog = vec![
        CourseListItem {
            id: 1,
            name: "Architektury systemów komputerowych".into(),
            course_type: Some(1),
            recommended_for_first_year: false,
            owner: None,
            effects: vec![],
            tags: vec![10],
            url: "/courses/ask-26z".into(),
            slug: Some("ask-26z".into()),
            points: Some(8),
        },
        CourseListItem {
            id: 2,
            name: "Systemy wbudowane".into(),
            course_type: Some(1),
            recommended_for_first_year: false,
            owner: None,
            effects: vec![],
            tags: vec![10],
            url: "/courses/systemy-wbudowane-26z".into(),
            slug: Some("systemy-wbudowane-26z".into()),
            points: Some(8),
        },
        CourseListItem {
            id: 3,
            name: "Bazy danych".into(),
            course_type: Some(1),
            recommended_for_first_year: false,
            owner: None,
            effects: vec![],
            tags: vec![11],
            url: "/courses/bazy-danych-26z".into(),
            slug: Some("bazy-danych-26z".into()),
            points: Some(6),
        },
        CourseListItem {
            id: 4,
            name: "Sieci komputerowe".into(),
            course_type: Some(1),
            recommended_for_first_year: false,
            owner: None,
            effects: vec![],
            tags: vec![12],
            url: "/courses/sieci-komputerowe-26z".into(),
            slug: Some("sieci-komputerowe-26z".into()),
            points: Some(6),
        },
        CourseListItem {
            id: 5,
            name: "Projekt: Aplikacja webowa".into(),
            course_type: Some(2),
            recommended_for_first_year: false,
            owner: None,
            effects: vec![],
            tags: vec![13],
            url: "/courses/projekt-web-26z".into(),
            slug: Some("projekt-web-26z".into()),
            points: Some(4),
        },
    ];

    let mut details = HashMap::new();
    details.insert(
        "ask-25l".to_string(),
        make_detail(
            "ask-25l",
            "Architektury systemów komputerowych",
            8,
            "Informatyczny 1",
            &["ASK (Architektury systemów komputerowych)"],
            None,
        ),
    );
    let history = vec![SemesterHistoryRecord {
        semester_id: 353,
        semester_name: "2025/26 letni".into(),
        total_ects: Some(8),
        courses: vec![TimetableCourseEntry {
            name: "Architektury systemów komputerowych".into(),
            slug: "ask-25l".into(),
            points: Some(8),
        }],
    }];

    let eval = evaluate_study_plan(&StudyInputs {
        plan_override: Some(StudyPlanId::InfInz2024),
        scope: EvaluationScope::WithEnrolled,
        az_exemptions: 0,
        now_utc: Utc::now(),
        profile: None,
        courses_catalog: &catalog,
        filters: &filters,
        groups_by_id: &HashMap::new(),
        queued_actions: &[],
        course_details: &details,
        semester_history: &history,
        manual_credits: &[],
        overrides: &HashMap::new(),
    });

    let find_req = |id: &str| eval.requirements.iter().find(|r| r.id == id).expect("req");

    let pool_avail = available_courses_for_requirement(
        find_req("thematic_pool"),
        &eval,
        &catalog,
        &filters,
        &details,
    );
    let pool_names: Vec<&str> = pool_avail.iter().map(|c| c.name.as_str()).collect();
    assert!(!pool_names.contains(&"Architektury systemów komputerowych"));
    // Unmet tags (BD, SK) should appear before already-met ASK course despite fewer ECTS (6 vs 8).
    assert_eq!(
        pool_names,
        vec!["Bazy danych", "Sieci komputerowe", "Systemy wbudowane"]
    );
    assert!(pool_avail[0].covers_unmet_tag);
    assert!(!pool_avail[2].covers_unmet_tag);

    let bd_avail =
        available_courses_for_requirement(find_req("tag_bd"), &eval, &catalog, &filters, &details);
    assert_eq!(
        bd_avail.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
        vec!["Bazy danych"]
    );

    let proj_avail =
        available_courses_for_requirement(find_req("project"), &eval, &catalog, &filters, &details);
    assert_eq!(
        proj_avail
            .iter()
            .map(|c| c.name.as_str())
            .collect::<Vec<_>>(),
        vec!["Projekt: Aplikacja webowa"]
    );
}
