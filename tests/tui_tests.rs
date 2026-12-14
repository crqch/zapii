use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::backend::TestBackend;
use ratatui::Terminal;

use zapii::api::models::SemesterRef;
use zapii::api::parsers::{
    news::parse_news_html, profile::parse_profile_html, prototype::parse_prototype_html,
};
use zapii::config::Config;
use zapii::i18n::{I18n, Locale};
use zapii::tui::app::{AppState, Mode, SideEffect, Tab, TimetableSource};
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
