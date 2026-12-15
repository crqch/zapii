use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::backend::TestBackend;
use ratatui::Terminal;

use zapii::api::models::{CourseDetail, CourseListItem, SemesterRef, TimetableCourseEntry};
use zapii::api::parsers::{
    news::parse_news_html, profile::parse_profile_html, prototype::parse_prototype_html,
};
use zapii::config::{AppPaths, Config};
use zapii::i18n::{I18n, Locale};
use zapii::storage::db::SemesterHistoryRecord;
use zapii::tui::app::{
    AppState, Mode, SemesterOption, SideEffect, StudyPlanFocus, Tab, TimetableSource,
};
use zapii::tui::draw;
use zapii::tui::input::handle_key_event;

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn ctrl(c: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
}

fn seeded_state(locale: Locale) -> AppState {
    let cfg = Config::default();
    let i18n = I18n::new(locale, None);
    let mut state = AppState::new(cfg, i18n, None);

    let boot = parse_prototype_html(include_str!("fixtures/prototype.html")).unwrap();
    state.courses = boot.courses;
    state.filters = boot.filters;
    state.ingest_groups(None, boot.groups);
    state.recompute_course_filter();

    state.profile = Some(parse_profile_html(
        include_str!("fixtures/profile_en.html"),
        Some(2026),
    ));
    state.news = parse_news_html(include_str!("fixtures/news.html"), 1).items;
    state
}

#[test]
fn vim_counts_chords_and_commands_work() {
    let mut state = seeded_state(Locale::En);
    state.tab = Tab::Courses;

    // `2gt` jumps directly to tab 2 (Courses), `3gt` to Queue, `1gt` to Timetable.
    handle_key_event(&mut state, key(KeyCode::Char('3')));
    handle_key_event(&mut state, key(KeyCode::Char('g')));
    handle_key_event(&mut state, key(KeyCode::Char('t')));
    assert_eq!(state.tab, Tab::Queue);

    handle_key_event(&mut state, key(KeyCode::Char('2')));
    handle_key_event(&mut state, key(KeyCode::Char('g')));
    handle_key_event(&mut state, key(KeyCode::Char('t')));
    assert_eq!(state.tab, Tab::Courses);

    // Numeric count `1j` moves cursor down, `G` goes to bottom, `gg` goes to top.
    handle_key_event(&mut state, key(KeyCode::Char('G')));
    assert_eq!(state.course_cursor, 1);
    handle_key_event(&mut state, key(KeyCode::Char('g')));
    handle_key_event(&mut state, key(KeyCode::Char('g')));
    assert_eq!(state.course_cursor, 0);

    // `:lang pl` switches language live; `:theme nord` switches theme.
    handle_key_event(&mut state, key(KeyCode::Char(':')));
    assert_eq!(state.mode, Mode::Command);
    for ch in "lang pl".chars() {
        handle_key_event(&mut state, key(KeyCode::Char(ch)));
    }
    handle_key_event(&mut state, key(KeyCode::Enter));
    assert_eq!(state.mode, Mode::Normal);
    assert_eq!(state.i18n.locale(), Locale::Pl);

    // `6gt` jumps to StudyPlan tab, `m` cycles plan, `s` cycles scope.
    handle_key_event(&mut state, key(KeyCode::Char('6')));
    handle_key_event(&mut state, key(KeyCode::Char('g')));
    handle_key_event(&mut state, key(KeyCode::Char('t')));
    assert_eq!(state.tab, Tab::StudyPlan);
    let initial_plan = state.study_evaluation.plan_id;
    handle_key_event(&mut state, key(KeyCode::Char('m')));
    assert_ne!(state.study_evaluation.plan_id, initial_plan);
    let initial_scope = state.study_scope;
    handle_key_event(&mut state, key(KeyCode::Char('s')));
    assert_ne!(state.study_scope, initial_scope);

    // `:plan inf-mgr-2024` sets explicit plan.
    handle_key_event(&mut state, key(KeyCode::Char(':')));
    for ch in "plan inf-mgr-2024".chars() {
        handle_key_event(&mut state, key(KeyCode::Char(ch)));
    }
    handle_key_event(&mut state, key(KeyCode::Enter));
    assert_eq!(state.study_evaluation.plan_id.as_str(), "inf-mgr-2024");

    // Ctrl+c quits cleanly.
    let eff = handle_key_event(&mut state, ctrl('c'));
    assert!(state.should_quit);
    assert!(eff.iter().any(|e| matches!(e, SideEffect::Quit)));
}

#[test]
fn renders_all_tabs_and_modals_in_en_and_pl_without_panicking() {
    for locale in [Locale::En, Locale::Pl] {
        for (w, h) in [(80, 24), (140, 45)] {
            let mut state = seeded_state(locale);
            let backend = TestBackend::new(w, h);
            let mut terminal = Terminal::new(backend).unwrap();

            for tab in Tab::all() {
                state.tab = tab;
                state.mode = Mode::Normal;
                terminal.draw(|f| draw(&mut state, f)).unwrap();
            }

            for mode in [
                Mode::Help,
                Mode::Filter,
                Mode::Priority,
                Mode::Login,
                Mode::AddCredit,
                Mode::SemesterSelect,
            ] {
                state.mode = mode;
                terminal.draw(|f| draw(&mut state, f)).unwrap();
            }

            state.tab = Tab::StudyPlan;
            state.mode = Mode::StudyDetail;
            for focus in [StudyPlanFocus::Requirements, StudyPlanFocus::Courses] {
                state.study_focus = focus;
                terminal.draw(|f| draw(&mut state, f)).unwrap();
            }
        }
    }

    // Verify Polish tab label is actually rendered into the TestBackend buffer.
    let mut pl_state = seeded_state(Locale::Pl);
    let backend = TestBackend::new(120, 30);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|f| draw(&mut pl_state, f)).unwrap();
    let buf = terminal.backend().buffer().clone();
    let text: String = buf.content().iter().map(|c| c.symbol()).collect();
    assert!(text.contains("Plan zajęć"));
    assert!(text.contains("Przedmioty"));
}

#[test]
fn semester_selector_modal_and_cycling_work_on_timetable_tab() {
    let mut state = seeded_state(Locale::En);
    state.tab = Tab::Timetable;
    state.available_semesters = vec![
        SemesterRef {
            id: 354,
            name: "2025/26 zimowy".into(),
        },
        SemesterRef {
            id: 349,
            name: "2022/23 letni".into(),
        },
    ];

    // Pressing `s` on Timetable opens the semester selector modal.
    handle_key_event(&mut state, key(KeyCode::Char('s')));
    assert_eq!(state.mode, Mode::SemesterSelect);

    // Typing "349" filters to matching semester or custom ID and Enter emits FetchTimetable(Some(349)).
    for ch in "349".chars() {
        handle_key_event(&mut state, key(KeyCode::Char(ch)));
    }
    let effects = handle_key_event(&mut state, key(KeyCode::Enter));
    assert_eq!(state.mode, Mode::Normal);
    assert!(effects
        .iter()
        .any(|e| matches!(e, SideEffect::FetchTimetable(Some(349)))));
    assert!(matches!(
        state.timetable_source,
        TimetableSource::Semester { id: Some(349), .. }
    ));

    // `[` moves toward newer/prototype, `]` moves toward older semesters.
    let next_eff = handle_key_event(&mut state, key(KeyCode::Char('[')));
    assert!(next_eff
        .iter()
        .any(|e| matches!(e, SideEffect::FetchTimetable(Some(354)))));

    let prev_eff = handle_key_event(&mut state, key(KeyCode::Char(']')));
    assert!(prev_eff
        .iter()
        .any(|e| matches!(e, SideEffect::FetchTimetable(Some(349)))));
}

#[test]
fn empty_semesters_are_excluded_and_current_semester_not_duplicated() {
    let mut state = seeded_state(Locale::En);
    state.tab = Tab::Timetable;
    let cur_name = state
        .profile
        .as_ref()
        .and_then(|p| p.current_semester.clone())
        .unwrap_or_else(|| "2026/27 zimowy".into());

    state.available_semesters = vec![
        SemesterRef {
            id: 354,
            name: cur_name.clone(),
        },
        SemesterRef {
            id: 352,
            name: "2025/26 zimowy".into(),
        },
        SemesterRef {
            id: 350,
            name: "2024/25 zimowy".into(),
        },
    ];
    state.semester_history = vec![
        SemesterHistoryRecord {
            semester_id: 354,
            semester_name: cur_name,
            total_ects: Some(38),
            courses: vec![TimetableCourseEntry {
                name: "MIA".into(),
                slug: "mia".into(),
                points: Some(4),
            }],
        },
        SemesterHistoryRecord {
            semester_id: 352,
            semester_name: "2025/26 zimowy".into(),
            total_ects: Some(32),
            courses: vec![TimetableCourseEntry {
                name: "Wstęp do C".into(),
                slug: "c".into(),
                points: Some(5),
            }],
        },
        SemesterHistoryRecord {
            semester_id: 350,
            semester_name: "2024/25 zimowy".into(),
            total_ects: Some(0),
            courses: vec![],
        },
    ];

    let options = state.filtered_semester_options();
    assert!(!options
        .iter()
        .any(|o| matches!(o, SemesterOption::PastSemester { id: 350, .. })));
    // Current semester #354 is shown via CurrentSemester and not duplicated in PastSemester.
    assert!(!options
        .iter()
        .any(|o| matches!(o, SemesterOption::PastSemester { id: 354, .. })));
    assert!(options
        .iter()
        .any(|o| matches!(o, SemesterOption::CurrentSemester(_))));
    assert!(options
        .iter()
        .any(|o| matches!(o, SemesterOption::PastSemester { id: 352, .. })));

    // Cycling (`]`) from #352 should skip empty #350 and wrap back to Prototype.
    state.timetable_source = TimetableSource::Semester {
        id: Some(352),
        name: "2025/26 zimowy".into(),
    };
    let eff = handle_key_event(&mut state, key(KeyCode::Char(']')));
    assert!(eff.is_empty());
    assert!(matches!(state.timetable_source, TimetableSource::Prototype));
}

#[test]
fn study_plan_enter_expands_requirement_and_course_details() {
    let mut state = seeded_state(Locale::En);
    state.tab = Tab::StudyPlan;

    state
        .filters
        .all_types
        .insert(1, "Informatyczny 1".to_string());
    state
        .filters
        .all_tags
        .insert(10, "ASK (Architektury systemów komputerowych)".to_string());
    state.courses.push(CourseListItem {
        id: 9991,
        name: "Systemy wbudowane".to_string(),
        course_type: Some(1),
        recommended_for_first_year: false,
        owner: None,
        effects: vec![],
        tags: vec![10],
        url: "/courses/systemy-wbudowane-202627-zimowy".to_string(),
        slug: Some("systemy-wbudowane-202627-zimowy".to_string()),
        points: Some(6),
    });
    state.courses.push(CourseListItem {
        id: 9992,
        name: "Architektury systemów komputerowych".to_string(),
        course_type: Some(1),
        recommended_for_first_year: false,
        owner: None,
        effects: vec![],
        tags: vec![10],
        url: "/courses/architektury-systemow-komputerowych-202627-zimowy".to_string(),
        slug: Some("architektury-systemow-komputerowych-202627-zimowy".to_string()),
        points: Some(8),
    });

    let slug = "architektury-systemow-komputerowych-202526-letni";
    state.course_details_by_slug.insert(
        slug.to_string(),
        CourseDetail {
            slug: slug.to_string(),
            name: "Architektury systemów komputerowych".to_string(),
            points: Some(8),
            course_type: Some("Informatyczny 1".to_string()),
            tags: vec!["ASK (Architektury systemów komputerowych)".to_string()],
            language: Some("Polski".to_string()),
            ..Default::default()
        },
    );
    state.semester_history.push(SemesterHistoryRecord {
        semester_id: 353,
        semester_name: "2025/26 letni".to_string(),
        total_ects: Some(8),
        courses: vec![TimetableCourseEntry {
            name: "Architektury systemów komputerowych".to_string(),
            slug: slug.to_string(),
            points: Some(8),
        }],
    });
    state.recompute_study_evaluation();

    // Move cursor on Requirements pane to ASK tag requirement and press Enter.
    let ask_idx = state
        .study_evaluation
        .requirements
        .iter()
        .position(|r| r.id == "tag_ask")
        .expect("tag_ask requirement");
    state.study_focus = StudyPlanFocus::Requirements;
    state.study_req_cursor = ask_idx;

    handle_key_event(&mut state, key(KeyCode::Enter));
    assert_eq!(state.mode, Mode::StudyDetail);

    // Scroll controls j / k adjust scroll offset.
    handle_key_event(&mut state, key(KeyCode::Char('j')));
    assert_eq!(state.study_detail_scroll, 1);
    handle_key_event(&mut state, key(KeyCode::Char('k')));
    assert_eq!(state.study_detail_scroll, 0);

    let backend = TestBackend::new(100, 32);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|f| draw(&mut state, f)).unwrap();
    let req_buf = terminal.backend().buffer().clone();
    let req_text: String = req_buf.content().iter().map(|c| c.symbol()).collect();
    assert!(req_text.contains("Tag ASK"));
    assert!(req_text.contains("Architektury systemów komputerowych"));
    assert!(req_text.contains("Available to Pick"));
    assert!(req_text.contains("Systemy wbudowane"));

    // Pressing Enter again closes the modal.
    handle_key_event(&mut state, key(KeyCode::Enter));
    assert_eq!(state.mode, Mode::Normal);

    // Switch to Courses pane (`l`) on the ASK course and press Enter.
    handle_key_event(&mut state, key(KeyCode::Char('l')));
    assert_eq!(state.study_focus, StudyPlanFocus::Courses);
    let course_idx = state
        .study_evaluation
        .courses
        .iter()
        .position(|c| c.slug == slug)
        .expect("ASK course in evaluation");
    state.study_course_cursor = course_idx;

    handle_key_event(&mut state, key(KeyCode::Enter));
    assert_eq!(state.mode, Mode::StudyDetail);

    terminal.draw(|f| draw(&mut state, f)).unwrap();
    let course_buf = terminal.backend().buffer().clone();
    let course_text: String = course_buf.content().iter().map(|c| c.symbol()).collect();
    assert!(course_text.contains("Architektury systemów komputerowych"));
    assert!(course_text.contains("ASK"));

    // Pressing Esc closes back to Normal.
    handle_key_event(&mut state, key(KeyCode::Esc));
    assert_eq!(state.mode, Mode::Normal);
}

#[test]
fn command_mode_theme_tab_completion_and_persistent_options() {
    let mut state = seeded_state(Locale::En);

    // Entering `:` and typing `th` then Tab completes `theme ` and lists all 6 presets.
    handle_key_event(&mut state, key(KeyCode::Char(':')));
    assert_eq!(state.mode, Mode::Command);
    handle_key_event(&mut state, key(KeyCode::Char('t')));
    handle_key_event(&mut state, key(KeyCode::Char('h')));
    handle_key_event(&mut state, key(KeyCode::Tab));
    assert_eq!(state.command_input, "theme ");
    assert_eq!(state.command_suggestions.len(), 6);
    assert!(state
        .command_suggestions
        .contains(&"theme nord".to_string()));
    assert!(state
        .command_suggestions
        .contains(&"theme catppuccin-mocha".to_string()));

    // Tab cycles forward through theme suggestions, BackTab cycles backward.
    handle_key_event(&mut state, key(KeyCode::Tab));
    let first = state.command_input.clone();
    assert_eq!(first, "theme catppuccin-mocha");
    handle_key_event(&mut state, key(KeyCode::Tab));
    let second = state.command_input.clone();
    assert_eq!(second, "theme gruvbox-dark");
    handle_key_event(&mut state, key(KeyCode::BackTab));
    assert_eq!(state.command_input, first);

    // Cancel and test prefix filtering + execution + persistence side effect.
    handle_key_event(&mut state, key(KeyCode::Esc));
    handle_key_event(&mut state, key(KeyCode::Char(':')));
    for ch in "theme no".chars() {
        handle_key_event(&mut state, key(KeyCode::Char(ch)));
    }
    handle_key_event(&mut state, key(KeyCode::Tab));
    assert_eq!(state.command_input, "theme nord");

    let theme_effects = handle_key_event(&mut state, key(KeyCode::Enter));
    assert_eq!(state.mode, Mode::Normal);
    assert_eq!(state.theme.name, "nord");
    assert_eq!(state.config.ui.theme, "nord");
    assert!(theme_effects
        .iter()
        .any(|e| matches!(e, SideEffect::SaveTheme(t) if t == "nord")));

    // `:lang pl` switches locale and emits SaveLanguage(Locale::Pl).
    handle_key_event(&mut state, key(KeyCode::Char(':')));
    for ch in "lang pl".chars() {
        handle_key_event(&mut state, key(KeyCode::Char(ch)));
    }
    let lang_effects = handle_key_event(&mut state, key(KeyCode::Enter));
    assert_eq!(state.i18n.locale(), Locale::Pl);
    assert_eq!(state.config.general.language, "pl");
    assert!(lang_effects
        .iter()
        .any(|e| matches!(e, SideEffect::SaveLanguage(Locale::Pl))));

    // Config::save and Config::load_or_default roundtrip preserves language & theme.
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path();
    let paths = AppPaths {
        config_dir: base.join("cfg"),
        state_dir: base.join("state"),
        config_file: base.join("cfg/config.toml"),
        db_file: base.join("state/zapii.db"),
        session_file: base.join("state/session.json"),
        credentials_file: base.join("state/credentials.json"),
        log_dir: base.join("state/logs"),
        locales_dir: base.join("cfg/locales"),
    };
    state.config.save(&paths).unwrap();
    let loaded = Config::load_or_default(&paths).unwrap();
    assert_eq!(loaded.general.language, "pl");
    assert_eq!(loaded.ui.theme, "nord");
}
