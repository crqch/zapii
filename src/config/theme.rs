use std::collections::HashMap;

use ratatui::style::Color;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum IconMode {
    Nerd,
    #[default]
    Unicode,
    Ascii,
}

#[derive(Debug, Clone, Copy)]
pub struct IconSet {
    pub enrolled: &'static str,
    pub enqueued: &'static str,
    pub pinned: &'static str,
    pub armed: &'static str,
    pub draft: &'static str,
    pub conflict: &'static str,
    pub auto_enroll: &'static str,
    pub check: &'static str,
    pub cross: &'static str,
    pub warning: &'static str,
    pub arrow_right: &'static str,
}

impl IconSet {
    pub fn from_mode(mode: IconMode) -> Self {
        match mode {
            IconMode::Nerd => Self {
                enrolled: "",
                enqueued: "󰥔",
                pinned: "󰐃",
                armed: "",
                draft: "󰏫",
                conflict: "",
                auto_enroll: "󰄋",
                check: "✓",
                cross: "✗",
                warning: "",
                arrow_right: "▸",
            },
            IconMode::Unicode => Self {
                enrolled: "●",
                enqueued: "◔",
                pinned: "◆",
                armed: "⚡",
                draft: "○",
                conflict: "▲",
                auto_enroll: "⇄",
                check: "✓",
                cross: "✗",
                warning: "!",
                arrow_right: "›",
            },
            IconMode::Ascii => Self {
                enrolled: "[E]",
                enqueued: "[Q]",
                pinned: "[P]",
                armed: "[*]",
                draft: "[.]",
                conflict: "[!]",
                auto_enroll: "[A]",
                check: "+",
                cross: "x",
                warning: "!",
                arrow_right: ">",
            },
        }
    }
}

#[derive(Debug, Clone)]
pub struct Theme {
    pub name: String,
    pub bg: Color,
    pub fg: Color,
    pub panel_bg: Color,
    pub muted: Color,
    pub accent: Color,
    pub border: Color,
    pub border_focused: Color,
    pub enrolled: Color,
    pub enqueued: Color,
    pub pinned: Color,
    pub staged_draft: Color,
    pub staged_armed: Color,
    pub conflict: Color,
    pub error: Color,
    pub warning: Color,
    pub success: Color,
    pub selection_bg: Color,
    pub selection_fg: Color,
}

impl Default for Theme {
    fn default() -> Self {
        Self::preset("catppuccin-mocha")
    }
}

impl Theme {
    pub fn available_presets() -> &'static [&'static str] {
        &[
            "catppuccin-mocha",
            "gruvbox-dark",
            "tokyo-night",
            "nord",
            "light",
            "ansi",
        ]
    }

    pub fn find_preset(name: &str) -> Option<&'static str> {
        let trimmed = name.trim();
        Self::available_presets()
            .iter()
            .copied()
            .find(|p| p.eq_ignore_ascii_case(trimmed))
    }

    pub fn preset(name: &str) -> Self {
        match name.to_ascii_lowercase().as_str() {
            "ansi" => Self {
                name: "ansi".into(),
                bg: Color::Reset,
                fg: Color::Reset,
                panel_bg: Color::Reset,
                muted: Color::DarkGray,
                accent: Color::Cyan,
                border: Color::DarkGray,
                border_focused: Color::Cyan,
                enrolled: Color::Green,
                enqueued: Color::Yellow,
                pinned: Color::Blue,
                staged_draft: Color::Gray,
                staged_armed: Color::Magenta,
                conflict: Color::Red,
                error: Color::Red,
                warning: Color::Yellow,
                success: Color::Green,
                selection_bg: Color::Blue,
                selection_fg: Color::White,
            },
            "gruvbox-dark" => Self {
                name: "gruvbox-dark".into(),
                bg: Color::Rgb(40, 40, 40),
                fg: Color::Rgb(235, 219, 178),
                panel_bg: Color::Rgb(50, 48, 47),
                muted: Color::Rgb(146, 131, 116),
                accent: Color::Rgb(250, 189, 47),
                border: Color::Rgb(80, 73, 69),
                border_focused: Color::Rgb(250, 189, 47),
                enrolled: Color::Rgb(184, 187, 38),
                enqueued: Color::Rgb(250, 189, 47),
                pinned: Color::Rgb(131, 165, 152),
                staged_draft: Color::Rgb(168, 153, 132),
                staged_armed: Color::Rgb(211, 134, 155),
                conflict: Color::Rgb(251, 73, 52),
                error: Color::Rgb(251, 73, 52),
                warning: Color::Rgb(254, 128, 25),
                success: Color::Rgb(184, 187, 38),
                selection_bg: Color::Rgb(60, 56, 54),
                selection_fg: Color::Rgb(251, 241, 199),
            },
            "tokyo-night" => Self {
                name: "tokyo-night".into(),
                bg: Color::Rgb(26, 27, 38),
                fg: Color::Rgb(192, 202, 245),
                panel_bg: Color::Rgb(36, 40, 59),
                muted: Color::Rgb(86, 95, 137),
                accent: Color::Rgb(122, 162, 247),
                border: Color::Rgb(65, 72, 104),
                border_focused: Color::Rgb(122, 162, 247),
                enrolled: Color::Rgb(158, 206, 106),
                enqueued: Color::Rgb(224, 175, 104),
                pinned: Color::Rgb(125, 207, 255),
                staged_draft: Color::Rgb(169, 177, 214),
                staged_armed: Color::Rgb(187, 154, 247),
                conflict: Color::Rgb(247, 118, 142),
                error: Color::Rgb(247, 118, 142),
                warning: Color::Rgb(255, 158, 100),
                success: Color::Rgb(158, 206, 106),
                selection_bg: Color::Rgb(41, 46, 66),
                selection_fg: Color::Rgb(192, 202, 245),
            },
            "nord" => Self {
                name: "nord".into(),
                bg: Color::Rgb(46, 52, 64),
                fg: Color::Rgb(236, 239, 244),
                panel_bg: Color::Rgb(59, 66, 82),
                muted: Color::Rgb(129, 161, 193),
                accent: Color::Rgb(136, 192, 208),
                border: Color::Rgb(76, 86, 106),
                border_focused: Color::Rgb(136, 192, 208),
                enrolled: Color::Rgb(163, 190, 140),
                enqueued: Color::Rgb(235, 203, 139),
                pinned: Color::Rgb(129, 161, 193),
                staged_draft: Color::Rgb(216, 222, 233),
                staged_armed: Color::Rgb(180, 142, 173),
                conflict: Color::Rgb(191, 97, 106),
                error: Color::Rgb(191, 97, 106),
                warning: Color::Rgb(208, 135, 112),
                success: Color::Rgb(163, 190, 140),
                selection_bg: Color::Rgb(67, 76, 94),
                selection_fg: Color::Rgb(236, 239, 244),
            },
            "light" => Self {
                name: "light".into(),
                bg: Color::Rgb(239, 241, 245),
                fg: Color::Rgb(76, 79, 105),
                panel_bg: Color::Rgb(230, 233, 239),
                muted: Color::Rgb(108, 111, 133),
                accent: Color::Rgb(30, 102, 245),
                border: Color::Rgb(188, 192, 204),
                border_focused: Color::Rgb(30, 102, 245),
                enrolled: Color::Rgb(64, 160, 43),
                enqueued: Color::Rgb(223, 142, 29),
                pinned: Color::Rgb(4, 165, 229),
                staged_draft: Color::Rgb(124, 127, 147),
                staged_armed: Color::Rgb(136, 57, 239),
                conflict: Color::Rgb(210, 15, 57),
                error: Color::Rgb(210, 15, 57),
                warning: Color::Rgb(254, 100, 11),
                success: Color::Rgb(64, 160, 43),
                selection_bg: Color::Rgb(204, 208, 218),
                selection_fg: Color::Rgb(76, 79, 105),
            },
            _ => Self {
                name: "catppuccin-mocha".into(),
                bg: Color::Rgb(30, 30, 46),
                fg: Color::Rgb(205, 214, 244),
                panel_bg: Color::Rgb(24, 24, 37),
                muted: Color::Rgb(127, 132, 156),
                accent: Color::Rgb(137, 180, 250),
                border: Color::Rgb(69, 71, 90),
                border_focused: Color::Rgb(137, 180, 250),
                enrolled: Color::Rgb(166, 227, 161),
                enqueued: Color::Rgb(249, 226, 175),
                pinned: Color::Rgb(137, 220, 235),
                staged_draft: Color::Rgb(166, 173, 200),
                staged_armed: Color::Rgb(203, 166, 247),
                conflict: Color::Rgb(243, 139, 168),
                error: Color::Rgb(243, 139, 168),
                warning: Color::Rgb(250, 179, 135),
                success: Color::Rgb(166, 227, 161),
                selection_bg: Color::Rgb(49, 50, 68),
                selection_fg: Color::Rgb(205, 214, 244),
            },
        }
    }

    pub fn with_overrides(mut self, overrides: &HashMap<String, String>) -> Self {
        for (k, v) in overrides {
            if let Some(color) = parse_color(v) {
                match k.as_str() {
                    "bg" => self.bg = color,
                    "fg" => self.fg = color,
                    "panel_bg" => self.panel_bg = color,
                    "muted" => self.muted = color,
                    "accent" => self.accent = color,
                    "border" => self.border = color,
                    "border_focused" => self.border_focused = color,
                    "enrolled" => self.enrolled = color,
                    "enqueued" => self.enqueued = color,
                    "pinned" => self.pinned = color,
                    "staged_draft" => self.staged_draft = color,
                    "staged_armed" => self.staged_armed = color,
                    "conflict" => self.conflict = color,
                    "error" => self.error = color,
                    "warning" => self.warning = color,
                    "success" => self.success = color,
                    "selection_bg" => self.selection_bg = color,
                    "selection_fg" => self.selection_fg = color,
                    _ => {}
                }
            }
        }
        self
    }
}

pub fn parse_color(spec: &str) -> Option<Color> {
    let s = spec.trim();
    if let Some(hex) = s.strip_prefix('#') {
        if hex.len() == 6 {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            return Some(Color::Rgb(r, g, b));
        }
        return None;
    }
    match s.to_ascii_lowercase().as_str() {
        "reset" | "default" => Some(Color::Reset),
        "black" => Some(Color::Black),
        "red" => Some(Color::Red),
        "green" => Some(Color::Green),
        "yellow" => Some(Color::Yellow),
        "blue" => Some(Color::Blue),
        "magenta" => Some(Color::Magenta),
        "cyan" => Some(Color::Cyan),
        "gray" | "grey" => Some(Color::Gray),
        "dark_gray" | "darkgray" | "dark_grey" => Some(Color::DarkGray),
        "light_red" | "lightred" => Some(Color::LightRed),
        "light_green" | "lightgreen" => Some(Color::LightGreen),
        "light_yellow" | "lightyellow" => Some(Color::LightYellow),
        "light_blue" | "lightblue" => Some(Color::LightBlue),
        "light_magenta" | "lightmagenta" => Some(Color::LightMagenta),
        "light_cyan" | "lightcyan" => Some(Color::LightCyan),
        "white" => Some(Color::White),
        _ => None,
    }
}
