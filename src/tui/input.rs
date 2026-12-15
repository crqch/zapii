use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::config::keymap::{Action, KeyCombo, ResolveResult};
use crate::storage::db::NewManualCredit;
use crate::tui::app::{
    AppState, Mode, PriorityTarget, SemesterOption, SideEffect, TimetableSource,
};

pub fn handle_key_event(state: &mut AppState, key: KeyEvent) -> Vec<SideEffect> {
    match state.mode {
        Mode::Normal | Mode::Visual => handle_vim_mode(state, key),
        Mode::Search => handle_search_mode(state, key),
        Mode::Command => handle_command_mode(state, key),
        Mode::Filter => handle_filter_mode(state, key),
        Mode::Priority => handle_priority_mode(state, key),
        Mode::Login => handle_login_mode(state, key),
        Mode::Help => handle_help_mode(state, key),
        Mode::Roster => handle_roster_mode(state, key),
        Mode::AddCredit => handle_add_credit_mode(state, key),
        Mode::SemesterSelect => handle_semester_select_mode(state, key),
        Mode::StudyDetail => handle_study_detail_mode(state, key),
    }
}

fn handle_vim_mode(state: &mut AppState, key: KeyEvent) -> Vec<SideEffect> {
    if key.code == KeyCode::Esc {
        if !state.pending_keys.is_empty() || !state.count_buf.is_empty() {
            state.pending_keys.clear();
            state.count_buf.clear();
            return Vec::new();
        }
        return state.apply_action(Action::Cancel, None);
    }

    // Numeric count prefix in Normal mode when no chord is pending.
    if state.mode == Mode::Normal
        && state.pending_keys.is_empty()
        && key.modifiers == KeyModifiers::NONE
    {
        if let KeyCode::Char(c) = key.code {
            if c.is_ascii_digit() && (c != '0' || !state.count_buf.is_empty()) {
                state.count_buf.push(c);
                return Vec::new();
            }
        }
    }

    let combo = KeyCombo::from_event(key);
    state.pending_keys.push(combo);

    let trie = if state.mode == Mode::Visual {
        &state.keymap.visual
    } else {
        &state.keymap.normal
    };

    match trie.resolve(&state.pending_keys) {
        ResolveResult::Pending => Vec::new(),
        ResolveResult::Matched(action) => {
            state.pending_keys.clear();
            let count = if state.count_buf.is_empty() {
                None
            } else {
                let parsed = state.count_buf.parse::<usize>().ok();
                state.count_buf.clear();
                parsed
            };
            state.apply_action(action, count)
        }
        ResolveResult::NoMatch => {
            state.pending_keys.clear();
            state.count_buf.clear();
            Vec::new()
        }
    }
}

fn handle_search_mode(state: &mut AppState, key: KeyEvent) -> Vec<SideEffect> {
    match key.code {
        KeyCode::Esc => {
            state.search_query.clear();
            state.recompute_course_filter();
            state.mode = Mode::Normal;
        }
        KeyCode::Enter => {
            state.recompute_course_filter();
            state.mode = Mode::Normal;
        }
        KeyCode::Backspace => {
            state.search_query.pop();
            state.recompute_course_filter();
        }
        KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
            state.search_query.push(c);
            state.recompute_course_filter();
        }
        _ => {}
    }
    Vec::new()
}

fn handle_command_mode(state: &mut AppState, key: KeyEvent) -> Vec<SideEffect> {
    match key.code {
        KeyCode::Esc => {
            state.command_input.clear();
            state.mode = Mode::Normal;
            Vec::new()
        }
        KeyCode::Enter => {
            let cmd = state.command_input.clone();
            state.command_input.clear();
            state.mode = Mode::Normal;
            state.execute_command(&cmd)
        }
        KeyCode::Tab => {
            if state.command_suggestions.is_empty() {
                state.update_command_suggestions();
            }
            if !state.command_suggestions.is_empty() {
                let len = state.command_suggestions.len();
                let cur = state.command_sugg_idx.min(len - 1);
                let next_idx = if state.command_input == state.command_suggestions[cur] {
                    (cur + 1) % len
                } else {
                    cur
                };
                state.command_sugg_idx = next_idx;
                let chosen = state.command_suggestions[next_idx].clone();
                state.command_input = chosen.clone();
                if len == 1 && chosen.ends_with(' ') {
                    state.update_command_suggestions();
                }
            }
            Vec::new()
        }
        KeyCode::BackTab => {
            if state.command_suggestions.is_empty() {
                state.update_command_suggestions();
            }
            if !state.command_suggestions.is_empty() {
                let len = state.command_suggestions.len();
                let cur = state.command_sugg_idx.min(len - 1);
                let prev = (cur + len - 1) % len;
                state.command_sugg_idx = prev;
                let chosen = state.command_suggestions[prev].clone();
                state.command_input = chosen.clone();
                if len == 1 && chosen.ends_with(' ') {
                    state.update_command_suggestions();
                }
            }
            Vec::new()
        }
        KeyCode::Backspace => {
            state.command_input.pop();
            state.update_command_suggestions();
            Vec::new()
        }
        KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
            state.command_input.push(c);
            state.update_command_suggestions();
            Vec::new()
        }
        _ => Vec::new(),
    }
}

fn handle_filter_mode(state: &mut AppState, key: KeyEvent) -> Vec<SideEffect> {
    let total_items = 3
        + state.filters.all_types.len()
        + state.filters.all_tags.len()
        + state.filters.all_effects.len();

    match key.code {
        KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('f') => {
            state.mode = Mode::Normal;
        }
        KeyCode::Char('j') | KeyCode::Down => {
            if total_items > 0 {
                state.filter_state.cursor = (state.filter_state.cursor + 1).min(total_items - 1);
            }
        }
        KeyCode::Char('k') | KeyCode::Up => {
            state.filter_state.cursor = state.filter_state.cursor.saturating_sub(1);
        }
        KeyCode::Char('c') => {
            state.filter_state.clear();
            state.recompute_course_filter();
        }
        KeyCode::Char(' ') | KeyCode::Enter => {
            let cur = state.filter_state.cursor;
            if cur == 0 {
                state.filter_state.first_year_only = !state.filter_state.first_year_only;
            } else if cur == 1 {
                state.filter_state.open_only = !state.filter_state.open_only;
            } else if cur == 2 {
                state.filter_state.enrolled_only = !state.filter_state.enrolled_only;
            } else {
                let mut offset = cur - 3;
                let type_ids: Vec<i64> = state.filters.all_types.keys().copied().collect();
                if offset < type_ids.len() {
                    let id = type_ids[offset];
                    if !state.filter_state.selected_types.remove(&id) {
                        state.filter_state.selected_types.insert(id);
                    }
                } else {
                    offset -= type_ids.len();
                    let tag_ids: Vec<i64> = state.filters.all_tags.keys().copied().collect();
                    if offset < tag_ids.len() {
                        let id = tag_ids[offset];
                        if !state.filter_state.selected_tags.remove(&id) {
                            state.filter_state.selected_tags.insert(id);
                        }
                    } else {
                        offset -= tag_ids.len();
                        let eff_ids: Vec<i64> = state.filters.all_effects.keys().copied().collect();
                        if let Some(&id) = eff_ids.get(offset) {
                            if !state.filter_state.selected_effects.remove(&id) {
                                state.filter_state.selected_effects.insert(id);
                            }
                        }
                    }
                }
            }
            state.recompute_course_filter();
        }
        _ => {}
    }
    Vec::new()
}

fn handle_priority_mode(state: &mut AppState, key: KeyEvent) -> Vec<SideEffect> {
    match key.code {
        KeyCode::Esc => {
            state.priority_target = None;
            state.priority_buf.clear();
            state.mode = Mode::Normal;
            Vec::new()
        }
        KeyCode::Backspace => {
            state.priority_buf.pop();
            Vec::new()
        }
        KeyCode::Char(c) if c.is_ascii_digit() => {
            if state.priority_buf.len() >= 2 {
                state.priority_buf.clear();
            }
            state.priority_buf.push(c);
            Vec::new()
        }
        KeyCode::Enter => {
            let prio = state.priority_buf.parse::<u8>().unwrap_or(5).clamp(1, 10);
            let target = state.priority_target.take();
            state.priority_buf.clear();
            state.mode = Mode::Normal;
            match target {
                Some(PriorityTarget::ServerGroup(group_id)) => {
                    vec![SideEffect::SetPriority {
                        group_id,
                        priority: prio,
                    }]
                }
                Some(PriorityTarget::LocalAction(action_id)) => {
                    vec![SideEffect::SetLocalQueuePriority {
                        action_id,
                        priority: prio,
                    }]
                }
                None => Vec::new(),
            }
        }
        _ => Vec::new(),
    }
}

fn handle_login_mode(state: &mut AppState, key: KeyEvent) -> Vec<SideEffect> {
    match key.code {
        KeyCode::Esc => {
            state.login_modal.error = None;
            state.mode = Mode::Normal;
            Vec::new()
        }
        KeyCode::Tab | KeyCode::Down => {
            state.login_modal.active_field = (state.login_modal.active_field + 1) % 4;
            Vec::new()
        }
        KeyCode::BackTab | KeyCode::Up => {
            state.login_modal.active_field = (state.login_modal.active_field + 3) % 4;
            Vec::new()
        }
        KeyCode::Left if state.login_modal.active_field == 0 => {
            state.login_modal.cycle_method(false);
            Vec::new()
        }
        KeyCode::Right if state.login_modal.active_field == 0 => {
            state.login_modal.cycle_method(true);
            Vec::new()
        }
        KeyCode::Char(' ') if state.login_modal.active_field == 3 => {
            state.login_modal.remember = !state.login_modal.remember;
            Vec::new()
        }
        KeyCode::Enter => {
            let m = state.login_modal.method;
            let u = state.login_modal.username.clone();
            let p = state.login_modal.password.clone();
            let rem = state.login_modal.remember;
            state.login_modal.password.clear();
            state.login_modal.error = None;
            vec![SideEffect::Login {
                method: m,
                username: u,
                password: p,
                remember: rem,
            }]
        }
        KeyCode::Backspace => {
            match state.login_modal.active_field {
                1 => {
                    state.login_modal.username.pop();
                }
                2 => {
                    state.login_modal.password.pop();
                }
                _ => {}
            }
            Vec::new()
        }
        KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
            match state.login_modal.active_field {
                0 if c == 'l' || c == 'h' || c == ' ' => {
                    state.login_modal.cycle_method(c != 'h');
                }
                1 => state.login_modal.username.push(c),
                2 => state.login_modal.password.push(c),
                _ => {}
            }
            Vec::new()
        }
        _ => Vec::new(),
    }
}

fn handle_help_mode(state: &mut AppState, key: KeyEvent) -> Vec<SideEffect> {
    match key.code {
        KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('?') | KeyCode::F(1) => {
            state.mode = Mode::Normal;
        }
        KeyCode::Char('j') | KeyCode::Down => {
            state.help_scroll = state.help_scroll.saturating_add(1);
        }
        KeyCode::Char('k') | KeyCode::Up => {
            state.help_scroll = state.help_scroll.saturating_sub(1);
        }
        _ => {}
    }
    Vec::new()
}

fn handle_roster_mode(state: &mut AppState, key: KeyEvent) -> Vec<SideEffect> {
    match key.code {
        KeyCode::Esc | KeyCode::Char('q') => {
            state.roster_modal = None;
            state.mode = Mode::Normal;
        }
        KeyCode::Char('j') | KeyCode::Down => {
            state.roster_scroll = state.roster_scroll.saturating_add(1);
        }
        KeyCode::Char('k') | KeyCode::Up => {
            state.roster_scroll = state.roster_scroll.saturating_sub(1);
        }
        _ => {}
    }
    Vec::new()
}

fn handle_add_credit_mode(state: &mut AppState, key: KeyEvent) -> Vec<SideEffect> {
    match key.code {
        KeyCode::Esc => {
            state.mode = Mode::Normal;
            Vec::new()
        }
        KeyCode::Tab | KeyCode::Down => {
            state.add_credit_modal.active_field = (state.add_credit_modal.active_field + 1) % 4;
            Vec::new()
        }
        KeyCode::BackTab | KeyCode::Up => {
            state.add_credit_modal.active_field = (state.add_credit_modal.active_field + 3) % 4;
            Vec::new()
        }
        KeyCode::Left => {
            match state.add_credit_modal.active_field {
                0 => {
                    let i18n = state.i18n.clone();
                    state.add_credit_modal.cycle_preset(false, &i18n);
                }
                3 => state.add_credit_modal.cycle_category(false),
                _ => {}
            }
            Vec::new()
        }
        KeyCode::Right => {
            match state.add_credit_modal.active_field {
                0 => {
                    let i18n = state.i18n.clone();
                    state.add_credit_modal.cycle_preset(true, &i18n);
                }
                3 => state.add_credit_modal.cycle_category(true),
                _ => {}
            }
            Vec::new()
        }
        KeyCode::Backspace => {
            match state.add_credit_modal.active_field {
                1 => {
                    state.add_credit_modal.title.pop();
                }
                2 => {
                    state.add_credit_modal.ects_buf.pop();
                }
                _ => {}
            }
            Vec::new()
        }
        KeyCode::Enter => {
            let ects = state.add_credit_modal.ects_buf.trim().parse::<i32>().ok();
            let title = state.add_credit_modal.title.trim().to_string();
            let category = state.add_credit_modal.current_category().to_string();
            if let Some(ects_val) = ects {
                if !title.is_empty() && ects_val > 0 {
                    state.mode = Mode::Normal;
                    return vec![SideEffect::AddManualCredit(NewManualCredit {
                        title,
                        ects: ects_val,
                        category,
                        tags: Vec::new(),
                        semester: None,
                        note: None,
                    })];
                }
            }
            Vec::new()
        }
        KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
            match state.add_credit_modal.active_field {
                0 if c == 'h' || c == 'l' || c == ' ' => {
                    let i18n = state.i18n.clone();
                    state.add_credit_modal.cycle_preset(c != 'h', &i18n);
                }
                1 => state.add_credit_modal.title.push(c),
                2 if c.is_ascii_digit() => state.add_credit_modal.ects_buf.push(c),
                3 if c == 'h' || c == 'l' || c == ' ' => {
                    state.add_credit_modal.cycle_category(c != 'h');
                }
                _ => {}
            }
            Vec::new()
        }
        _ => Vec::new(),
    }
}

fn handle_semester_select_mode(state: &mut AppState, key: KeyEvent) -> Vec<SideEffect> {
    let options = state.filtered_semester_options();
    let len = options.len();

    match key.code {
        KeyCode::Esc => {
            state.mode = Mode::Normal;
            Vec::new()
        }
        KeyCode::Down | KeyCode::Tab => {
            if len > 0 {
                state.semester_selector.cursor = (state.semester_selector.cursor + 1).min(len - 1);
            }
            Vec::new()
        }
        KeyCode::Up | KeyCode::BackTab => {
            state.semester_selector.cursor = state.semester_selector.cursor.saturating_sub(1);
            Vec::new()
        }
        KeyCode::Char('n') | KeyCode::Char('j')
            if key.modifiers.contains(KeyModifiers::CONTROL) =>
        {
            if len > 0 {
                state.semester_selector.cursor = (state.semester_selector.cursor + 1).min(len - 1);
            }
            Vec::new()
        }
        KeyCode::Char('p') | KeyCode::Char('k')
            if key.modifiers.contains(KeyModifiers::CONTROL) =>
        {
            state.semester_selector.cursor = state.semester_selector.cursor.saturating_sub(1);
            Vec::new()
        }
        KeyCode::Backspace => {
            state.semester_selector.query.pop();
            let new_len = state.filtered_semester_options().len();
            if state.semester_selector.cursor >= new_len {
                state.semester_selector.cursor = new_len.saturating_sub(1);
            }
            Vec::new()
        }
        KeyCode::Enter => {
            let chosen = options.get(state.semester_selector.cursor).cloned();
            state.mode = Mode::Normal;
            let Some(opt) = chosen else {
                return Vec::new();
            };
            state.timetable_cursor = 0;
            match opt {
                SemesterOption::Prototype => {
                    state.timetable_prototype_mode = true;
                    state.timetable_source = TimetableSource::Prototype;
                    Vec::new()
                }
                SemesterOption::CurrentSemester(name_opt) => {
                    state.timetable_prototype_mode = false;
                    state.timetable_source = TimetableSource::Semester {
                        id: None,
                        name: name_opt.unwrap_or_else(|| "-".to_string()),
                    };
                    vec![SideEffect::FetchTimetable(None)]
                }
                SemesterOption::PastSemester { id, name, .. } => {
                    state.timetable_prototype_mode = false;
                    state.timetable_source = TimetableSource::Semester { id: Some(id), name };
                    vec![SideEffect::FetchTimetable(Some(id))]
                }
                SemesterOption::CustomId(id) => {
                    state.timetable_prototype_mode = false;
                    state.timetable_source = TimetableSource::Semester {
                        id: Some(id),
                        name: format!("#{id}"),
                    };
                    vec![SideEffect::FetchTimetable(Some(id))]
                }
            }
        }
        KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
            state.semester_selector.query.push(c);
            let new_len = state.filtered_semester_options().len();
            if state.semester_selector.cursor >= new_len {
                state.semester_selector.cursor = new_len.saturating_sub(1);
            }
            Vec::new()
        }
        _ => Vec::new(),
    }
}

fn handle_study_detail_mode(state: &mut AppState, key: KeyEvent) -> Vec<SideEffect> {
    match key.code {
        KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') => {
            state.mode = Mode::Normal;
        }
        KeyCode::Char('j') | KeyCode::Down => {
            state.study_detail_scroll = state.study_detail_scroll.saturating_add(1);
        }
        KeyCode::Char('k') | KeyCode::Up => {
            state.study_detail_scroll = state.study_detail_scroll.saturating_sub(1);
        }
        KeyCode::PageDown => {
            state.study_detail_scroll = state.study_detail_scroll.saturating_add(8);
        }
        KeyCode::PageUp => {
            state.study_detail_scroll = state.study_detail_scroll.saturating_sub(8);
        }
        KeyCode::Char('d') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            state.study_detail_scroll = state.study_detail_scroll.saturating_add(8);
        }
        KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            state.study_detail_scroll = state.study_detail_scroll.saturating_sub(8);
        }
        KeyCode::Char('g') | KeyCode::Home => {
            state.study_detail_scroll = 0;
        }
        _ => {}
    }
    Vec::new()
}
