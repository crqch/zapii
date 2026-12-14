use std::collections::HashMap;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use serde::{Deserialize, Serialize};

use crate::i18n::I18n;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    CursorDown,
    CursorUp,
    CursorLeft,
    CursorRight,
    CursorTop,
    CursorBottom,
    HalfPageDown,
    HalfPageUp,
    PageDown,
    PageUp,
    TopOfScreen,
    MiddleOfScreen,
    BottomOfScreen,
    PaneLeft,
    PaneRight,
    Select,
    EnqueueOrStage,
    DequeueOrRemove,
    TogglePin,
    SetPriority,
    IncreasePriority,
    DecreasePriority,
    ToggleArmQueue,
    RunCheck,
    Refresh,
    SearchForward,
    SearchBackward,
    SearchNext,
    SearchPrev,
    CommandMode,
    VisualMode,
    FilterModal,
    HelpToggle,
    Quit,
    NextTab,
    PrevTab,
    Tab1,
    Tab2,
    Tab3,
    Tab4,
    Tab5,
    Tab6,
    ToggleSemester,
    ToggleSyllabus,
    DeleteItem,
    ClearAllItems,
    SwitchSubPane,
    CyclePlan,
    AddCredit,
    SyncHistory,
    PrevSemester,
    NextSemester,
    Cancel,
}

impl Action {
    pub fn from_name(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "cursor_down" | "down" => Some(Self::CursorDown),
            "cursor_up" | "up" => Some(Self::CursorUp),
            "cursor_left" | "left" => Some(Self::CursorLeft),
            "cursor_right" | "right" => Some(Self::CursorRight),
            "cursor_top" | "top" => Some(Self::CursorTop),
            "cursor_bottom" | "bottom" => Some(Self::CursorBottom),
            "half_page_down" => Some(Self::HalfPageDown),
            "half_page_up" => Some(Self::HalfPageUp),
            "page_down" => Some(Self::PageDown),
            "page_up" => Some(Self::PageUp),
            "top_of_screen" => Some(Self::TopOfScreen),
            "middle_of_screen" => Some(Self::MiddleOfScreen),
            "bottom_of_screen" => Some(Self::BottomOfScreen),
            "pane_left" => Some(Self::PaneLeft),
            "pane_right" => Some(Self::PaneRight),
            "select" | "open" => Some(Self::Select),
            "enqueue_or_stage" | "enqueue" => Some(Self::EnqueueOrStage),
            "dequeue_or_remove" | "dequeue" => Some(Self::DequeueOrRemove),
            "toggle_pin" | "pin" => Some(Self::TogglePin),
            "set_priority" | "priority" => Some(Self::SetPriority),
            "increase_priority" => Some(Self::IncreasePriority),
            "decrease_priority" => Some(Self::DecreasePriority),
            "toggle_arm_queue" | "toggle_arm" | "arm" => Some(Self::ToggleArmQueue),
            "run_check" | "check" => Some(Self::RunCheck),
            "refresh" | "sync" => Some(Self::Refresh),
            "search_forward" | "search" => Some(Self::SearchForward),
            "search_backward" => Some(Self::SearchBackward),
            "search_next" => Some(Self::SearchNext),
            "search_prev" => Some(Self::SearchPrev),
            "command_mode" | "command" => Some(Self::CommandMode),
            "visual_mode" | "visual" => Some(Self::VisualMode),
            "filter_modal" | "filter" => Some(Self::FilterModal),
            "help_toggle" | "help" => Some(Self::HelpToggle),
            "quit" => Some(Self::Quit),
            "next_tab" => Some(Self::NextTab),
            "prev_tab" => Some(Self::PrevTab),
            "tab_1" => Some(Self::Tab1),
            "tab_2" => Some(Self::Tab2),
            "tab_3" => Some(Self::Tab3),
            "tab_4" => Some(Self::Tab4),
            "tab_5" => Some(Self::Tab5),
            "tab_6" => Some(Self::Tab6),
            "toggle_semester" => Some(Self::ToggleSemester),
            "toggle_syllabus" => Some(Self::ToggleSyllabus),
            "delete_item" => Some(Self::DeleteItem),
            "clear_all_items" => Some(Self::ClearAllItems),
            "switch_sub_pane" => Some(Self::SwitchSubPane),
            "cycle_plan" => Some(Self::CyclePlan),
            "add_credit" => Some(Self::AddCredit),
            "sync_history" => Some(Self::SyncHistory),
            "prev_semester" => Some(Self::PrevSemester),
            "next_semester" => Some(Self::NextSemester),
            "cancel" => Some(Self::Cancel),
            _ => None,
        }
    }

    pub fn help_key(self) -> &'static str {
        match self {
            Self::CursorDown => "help.act_cursor_down",
            Self::CursorUp => "help.act_cursor_up",
            Self::CursorLeft | Self::PaneLeft => "help.act_cursor_left",
            Self::CursorRight | Self::PaneRight => "help.act_cursor_right",
            Self::CursorTop => "help.act_cursor_top",
            Self::CursorBottom => "help.act_cursor_bottom",
            Self::HalfPageDown => "help.act_half_page_down",
            Self::HalfPageUp => "help.act_half_page_up",
            Self::PageDown => "help.act_page_down",
            Self::PageUp => "help.act_page_up",
            Self::Select => "help.act_select",
            Self::EnqueueOrStage => "help.act_enqueue",
            Self::DequeueOrRemove => "help.act_dequeue",
            Self::TogglePin => "help.act_toggle_pin",
            Self::SetPriority | Self::IncreasePriority | Self::DecreasePriority => {
                "help.act_set_priority"
            }
            Self::ToggleArmQueue => "help.act_toggle_arm",
            Self::RunCheck => "help.act_run_check",
            Self::Refresh => "help.act_refresh",
            Self::SearchForward | Self::SearchBackward => "help.act_search",
            Self::SearchNext => "help.act_search_next",
            Self::SearchPrev => "help.act_search_prev",
            Self::CommandMode => "help.act_command",
            Self::VisualMode => "help.act_visual",
            Self::FilterModal => "help.act_filter",
            Self::HelpToggle => "help.act_help",
            Self::Quit => "help.act_quit",
            Self::NextTab => "help.act_next_tab",
            Self::PrevTab => "help.act_prev_tab",
            Self::ToggleSemester => "help.act_toggle_semester",
            Self::ToggleSyllabus => "help.act_toggle_syllabus",
            Self::DeleteItem | Self::ClearAllItems => "help.act_delete_item",
            Self::CyclePlan => "help.act_cycle_plan",
            Self::AddCredit => "help.act_add_credit",
            Self::SyncHistory => "help.act_sync_history",
            Self::PrevSemester => "help.act_prev_semester",
            Self::NextSemester => "help.act_next_semester",
            Self::TopOfScreen
            | Self::MiddleOfScreen
            | Self::BottomOfScreen
            | Self::Tab1
            | Self::Tab2
            | Self::Tab3
            | Self::Tab4
            | Self::Tab5
            | Self::Tab6
            | Self::SwitchSubPane
            | Self::Cancel => "help.act_select",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct KeyCombo {
    pub code: KeyCode,
    pub modifiers: KeyModifiers,
}

impl KeyCombo {
    pub fn from_event(ev: KeyEvent) -> Self {
        let mut mods = ev.modifiers;
        let code = match ev.code {
            KeyCode::Char(c) if c.is_ascii_uppercase() => {
                mods.remove(KeyModifiers::SHIFT);
                KeyCode::Char(c)
            }
            KeyCode::Char(c) => {
                if !mods.contains(KeyModifiers::CONTROL) && !mods.contains(KeyModifiers::ALT) {
                    if mods.contains(KeyModifiers::SHIFT) && c.is_ascii_alphabetic() {
                        mods.remove(KeyModifiers::SHIFT);
                        KeyCode::Char(c.to_ascii_uppercase())
                    } else {
                        mods.remove(KeyModifiers::SHIFT);
                        KeyCode::Char(c)
                    }
                } else {
                    KeyCode::Char(c)
                }
            }
            KeyCode::BackTab => {
                mods.remove(KeyModifiers::SHIFT);
                KeyCode::BackTab
            }
            other => other,
        };
        Self {
            code,
            modifiers: mods,
        }
    }

    pub fn parse_single(token: &str) -> Option<Self> {
        let t = token.trim();
        if t.starts_with('<') && t.ends_with('>') && t.len() > 2 {
            let inner = &t[1..t.len() - 1];
            let parts: Vec<&str> = inner.split('-').collect();
            let mut mods = KeyModifiers::NONE;
            let key_part = parts.last().copied()?;
            for m in &parts[..parts.len() - 1] {
                match m.to_ascii_uppercase().as_str() {
                    "C" | "CTRL" => mods |= KeyModifiers::CONTROL,
                    "A" | "ALT" | "M" => mods |= KeyModifiers::ALT,
                    "S" | "SHIFT" => mods |= KeyModifiers::SHIFT,
                    _ => return None,
                }
            }
            let code = match key_part.to_ascii_lowercase().as_str() {
                "space" => KeyCode::Char(' '),
                "enter" | "cr" => KeyCode::Enter,
                "esc" => KeyCode::Esc,
                "tab" => {
                    if mods.contains(KeyModifiers::SHIFT) {
                        mods.remove(KeyModifiers::SHIFT);
                        KeyCode::BackTab
                    } else {
                        KeyCode::Tab
                    }
                }
                "backtab" => {
                    mods.remove(KeyModifiers::SHIFT);
                    KeyCode::BackTab
                }
                "bs" | "backspace" => KeyCode::Backspace,
                "up" => KeyCode::Up,
                "down" => KeyCode::Down,
                "left" => KeyCode::Left,
                "right" => KeyCode::Right,
                "home" => KeyCode::Home,
                "end" => KeyCode::End,
                "pageup" => KeyCode::PageUp,
                "pagedown" => KeyCode::PageDown,
                s if s.chars().count() == 1 => {
                    let ch = key_part.chars().next()?;
                    if mods.contains(KeyModifiers::SHIFT) && ch.is_ascii_alphabetic() {
                        mods.remove(KeyModifiers::SHIFT);
                        KeyCode::Char(ch.to_ascii_uppercase())
                    } else if mods.contains(KeyModifiers::CONTROL) {
                        KeyCode::Char(ch.to_ascii_lowercase())
                    } else {
                        KeyCode::Char(ch)
                    }
                }
                _ => return None,
            };
            return Some(Self {
                code,
                modifiers: mods,
            });
        }
        let mut chars = t.chars();
        let ch = chars.next()?;
        if chars.next().is_some() {
            return None;
        }
        Some(Self {
            code: KeyCode::Char(ch),
            modifiers: KeyModifiers::NONE,
        })
    }

    pub fn parse_sequence(seq: &str) -> Option<Vec<Self>> {
        let trimmed = seq.trim();
        if trimmed.is_empty() {
            return None;
        }
        if !trimmed.contains(' ') && !trimmed.starts_with('<') {
            let combos: Option<Vec<_>> = trimmed
                .chars()
                .map(|c| {
                    Some(Self {
                        code: KeyCode::Char(c),
                        modifiers: KeyModifiers::NONE,
                    })
                })
                .collect();
            return combos;
        }
        let mut out = Vec::new();
        for tok in trimmed.split_whitespace() {
            if tok.starts_with('<') || tok.chars().count() == 1 {
                out.push(Self::parse_single(tok)?);
            } else {
                for ch in tok.chars() {
                    out.push(Self {
                        code: KeyCode::Char(ch),
                        modifiers: KeyModifiers::NONE,
                    });
                }
            }
        }
        if out.is_empty() {
            None
        } else {
            Some(out)
        }
    }

    pub fn format(self) -> String {
        let mut prefix = String::new();
        if self.modifiers.contains(KeyModifiers::CONTROL) {
            prefix.push_str("C-");
        }
        if self.modifiers.contains(KeyModifiers::ALT) {
            prefix.push_str("A-");
        }
        if self.modifiers.contains(KeyModifiers::SHIFT) {
            prefix.push_str("S-");
        }
        let key = match self.code {
            KeyCode::Char(' ') => "Space".into(),
            KeyCode::Char(c) if prefix.is_empty() => return c.to_string(),
            KeyCode::Char(c) => c.to_string(),
            KeyCode::Enter => "Enter".into(),
            KeyCode::Esc => "Esc".into(),
            KeyCode::Tab => "Tab".into(),
            KeyCode::BackTab => return "<S-Tab>".into(),
            KeyCode::Up => "Up".into(),
            KeyCode::Down => "Down".into(),
            KeyCode::Left => "Left".into(),
            KeyCode::Right => "Right".into(),
            KeyCode::PageUp => "PageUp".into(),
            KeyCode::PageDown => "PageDown".into(),
            KeyCode::Home => "Home".into(),
            KeyCode::End => "End".into(),
            KeyCode::Backspace => "BS".into(),
            other => format!("{other:?}"),
        };
        format!("<{prefix}{key}>")
    }
}

pub fn format_sequence(seq: &[KeyCombo]) -> String {
    seq.iter().map(|k| k.format()).collect::<Vec<_>>().join(" ")
}

#[derive(Debug, Clone, Default)]
pub struct TrieNode {
    pub action: Option<Action>,
    pub children: HashMap<KeyCombo, TrieNode>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolveResult {
    Matched(Action),
    Pending,
    NoMatch,
}

#[derive(Debug, Clone)]
pub struct KeyTrie {
    root: TrieNode,
    bindings: Vec<(String, Action)>,
}

impl Default for KeyTrie {
    fn default() -> Self {
        Self::new()
    }
}

impl KeyTrie {
    pub fn new() -> Self {
        Self {
            root: TrieNode::default(),
            bindings: Vec::new(),
        }
    }

    pub fn insert(&mut self, seq: &[KeyCombo], action: Action) {
        let mut node = &mut self.root;
        for combo in seq {
            node = node.children.entry(*combo).or_default();
        }
        node.action = Some(action);
        let label = format_sequence(seq);
        if let Some(existing) = self.bindings.iter_mut().find(|(s, _)| s == &label) {
            existing.1 = action;
        } else {
            self.bindings.push((label, action));
        }
    }

    pub fn resolve(&self, seq: &[KeyCombo]) -> ResolveResult {
        let mut node = &self.root;
        for combo in seq {
            match node.children.get(combo) {
                Some(next) => node = next,
                None => return ResolveResult::NoMatch,
            }
        }
        if let Some(action) = node.action {
            return ResolveResult::Matched(action);
        }
        if !node.children.is_empty() {
            ResolveResult::Pending
        } else {
            ResolveResult::NoMatch
        }
    }

    pub fn bindings(&self) -> &[(String, Action)] {
        &self.bindings
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct KeybindingsConfig {
    #[serde(default)]
    pub normal: HashMap<String, String>,
    #[serde(default)]
    pub visual: HashMap<String, String>,
}

#[derive(Debug, Clone)]
pub struct Keymap {
    pub normal: KeyTrie,
    pub visual: KeyTrie,
}

impl Keymap {
    pub fn from_config(cfg: &KeybindingsConfig) -> Self {
        let mut normal = default_normal_trie();
        for (seq_str, action_str) in &cfg.normal {
            if let (Some(seq), Some(act)) = (
                KeyCombo::parse_sequence(seq_str),
                Action::from_name(action_str),
            ) {
                normal.insert(&seq, act);
            }
        }

        let mut visual = default_visual_trie();
        for (seq_str, action_str) in &cfg.visual {
            if let (Some(seq), Some(act)) = (
                KeyCombo::parse_sequence(seq_str),
                Action::from_name(action_str),
            ) {
                visual.insert(&seq, act);
            }
        }

        Self { normal, visual }
    }

    pub fn describe_bindings(&self, visual_mode: bool, i18n: &I18n) -> Vec<(String, String)> {
        let trie = if visual_mode {
            &self.visual
        } else {
            &self.normal
        };
        trie.bindings()
            .iter()
            .map(|(k, a)| (k.clone(), i18n.t_owned(a.help_key())))
            .collect()
    }
}

fn bind(trie: &mut KeyTrie, seq: &str, action: Action) {
    if let Some(parsed) = KeyCombo::parse_sequence(seq) {
        trie.insert(&parsed, action);
    }
}

pub fn default_normal_trie() -> KeyTrie {
    let mut t = KeyTrie::new();
    bind(&mut t, "j", Action::CursorDown);
    bind(&mut t, "<Down>", Action::CursorDown);
    bind(&mut t, "k", Action::CursorUp);
    bind(&mut t, "<Up>", Action::CursorUp);
    bind(&mut t, "h", Action::CursorLeft);
    bind(&mut t, "<Left>", Action::CursorLeft);
    bind(&mut t, "l", Action::CursorRight);
    bind(&mut t, "<Right>", Action::CursorRight);
    bind(&mut t, "g g", Action::CursorTop);
    bind(&mut t, "<Home>", Action::CursorTop);
    bind(&mut t, "G", Action::CursorBottom);
    bind(&mut t, "<End>", Action::CursorBottom);
    bind(&mut t, "<C-d>", Action::HalfPageDown);
    bind(&mut t, "<C-u>", Action::HalfPageUp);
    bind(&mut t, "<C-f>", Action::PageDown);
    bind(&mut t, "<PageDown>", Action::PageDown);
    bind(&mut t, "<C-b>", Action::PageUp);
    bind(&mut t, "<PageUp>", Action::PageUp);
    bind(&mut t, "H", Action::TopOfScreen);
    bind(&mut t, "M", Action::MiddleOfScreen);
    bind(&mut t, "L", Action::BottomOfScreen);
    bind(&mut t, "<C-w> h", Action::PaneLeft);
    bind(&mut t, "<C-w> l", Action::PaneRight);
    bind(&mut t, "<C-w> <Left>", Action::PaneLeft);
    bind(&mut t, "<C-w> <Right>", Action::PaneRight);

    bind(&mut t, "<Enter>", Action::Select);
    bind(&mut t, "e", Action::EnqueueOrStage);
    bind(&mut t, "x", Action::DequeueOrRemove);
    bind(&mut t, "p", Action::TogglePin);
    bind(&mut t, "P", Action::SetPriority);
    bind(&mut t, "+", Action::IncreasePriority);
    bind(&mut t, "=", Action::IncreasePriority);
    bind(&mut t, "-", Action::DecreasePriority);
    bind(&mut t, "a", Action::ToggleArmQueue);
    bind(&mut t, "c", Action::RunCheck);
    bind(&mut t, "r", Action::Refresh);
    bind(&mut t, "<Space> r", Action::Refresh);
    bind(&mut t, "s", Action::ToggleSemester);
    bind(&mut t, "S", Action::ToggleSyllabus);
    bind(&mut t, "d", Action::DeleteItem);
    bind(&mut t, "D", Action::ClearAllItems);
    bind(&mut t, "m", Action::CyclePlan);
    bind(&mut t, "o", Action::AddCredit);
    bind(&mut t, "R", Action::SyncHistory);
    bind(&mut t, "[", Action::PrevSemester);
    bind(&mut t, "]", Action::NextSemester);

    bind(&mut t, "/", Action::SearchForward);
    bind(&mut t, "?", Action::HelpToggle);
    bind(&mut t, "n", Action::SearchNext);
    bind(&mut t, "N", Action::SearchPrev);
    bind(&mut t, ":", Action::CommandMode);
    bind(&mut t, "v", Action::VisualMode);
    bind(&mut t, "f", Action::FilterModal);
    bind(&mut t, "<F1>", Action::HelpToggle);
    bind(&mut t, "q", Action::Quit);
    bind(&mut t, "<C-c>", Action::Quit);
    bind(&mut t, "<Esc>", Action::Cancel);

    bind(&mut t, "g t", Action::NextTab);
    bind(&mut t, "<Tab>", Action::NextTab);
    bind(&mut t, "g T", Action::PrevTab);
    bind(&mut t, "<S-Tab>", Action::PrevTab);
    bind(&mut t, "<A-1>", Action::Tab1);
    bind(&mut t, "<A-2>", Action::Tab2);
    bind(&mut t, "<A-3>", Action::Tab3);
    bind(&mut t, "<A-4>", Action::Tab4);
    bind(&mut t, "<A-5>", Action::Tab5);
    bind(&mut t, "<A-6>", Action::Tab6);
    t
}

pub fn default_visual_trie() -> KeyTrie {
    let mut t = KeyTrie::new();
    bind(&mut t, "j", Action::CursorDown);
    bind(&mut t, "<Down>", Action::CursorDown);
    bind(&mut t, "k", Action::CursorUp);
    bind(&mut t, "<Up>", Action::CursorUp);
    bind(&mut t, "g g", Action::CursorTop);
    bind(&mut t, "G", Action::CursorBottom);
    bind(&mut t, "e", Action::EnqueueOrStage);
    bind(&mut t, "p", Action::TogglePin);
    bind(&mut t, "<Space>", Action::Select);
    bind(&mut t, "<Esc>", Action::Cancel);
    bind(&mut t, "v", Action::Cancel);
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sequences_and_resolves_trie() {
        let mut cfg = KeybindingsConfig::default();
        cfg.normal
            .insert("<Space> z".to_string(), "toggle_arm".to_string());
        let km = Keymap::from_config(&cfg);

        let g = KeyCombo::parse_single("g").unwrap();
        assert_eq!(km.normal.resolve(&[g]), ResolveResult::Pending);
        assert_eq!(
            km.normal.resolve(&[g, g]),
            ResolveResult::Matched(Action::CursorTop)
        );

        let sp = KeyCombo::parse_single("<Space>").unwrap();
        let z = KeyCombo::parse_single("z").unwrap();
        assert_eq!(
            km.normal.resolve(&[sp, z]),
            ResolveResult::Matched(Action::ToggleArmQueue)
        );
    }
}
