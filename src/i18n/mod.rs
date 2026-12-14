//! Internationalization (`en` and `pl`) with embedded TOML catalogs and user overrides.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

const EN_TOML: &str = include_str!("../../locales/en.toml");
const PL_TOML: &str = include_str!("../../locales/pl.toml");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Locale {
    #[default]
    En,
    Pl,
}

impl Locale {
    pub fn as_code(self) -> &'static str {
        match self {
            Locale::En => "en",
            Locale::Pl => "pl",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        let norm = s.trim().to_ascii_lowercase();
        if norm.starts_with("pl") || norm == "polish" || norm == "polski" {
            Some(Locale::Pl)
        } else if norm.starts_with("en") || norm == "english" || norm == "angielski" {
            Some(Locale::En)
        } else {
            None
        }
    }

    pub fn from_str_or_env(cfg_val: &str, cli_override: Option<&str>) -> Self {
        if let Some(cli) = cli_override {
            if let Some(loc) = Self::parse(cli) {
                return loc;
            }
        }
        if let Ok(env_lang) = std::env::var("ZAPII_LANG") {
            if let Some(loc) = Self::parse(&env_lang) {
                return loc;
            }
        }
        if !cfg_val.eq_ignore_ascii_case("auto") && !cfg_val.trim().is_empty() {
            if let Some(loc) = Self::parse(cfg_val) {
                return loc;
            }
        }
        for var in ["LC_ALL", "LC_MESSAGES", "LANG"] {
            if let Ok(val) = std::env::var(var) {
                if let Some(loc) = Self::parse(&val) {
                    return loc;
                }
            }
        }
        Locale::En
    }

    pub fn toggle(self) -> Self {
        match self {
            Locale::En => Locale::Pl,
            Locale::Pl => Locale::En,
        }
    }
}

impl std::fmt::Display for Locale {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_code())
    }
}

#[derive(Debug, Clone)]
pub struct I18n {
    locale: Locale,
    en: BTreeMap<String, String>,
    pl: BTreeMap<String, String>,
    override_dir: Option<PathBuf>,
}

impl Default for I18n {
    fn default() -> Self {
        Self::new(Locale::En, None)
    }
}

impl I18n {
    pub fn new(locale: Locale, override_dir: Option<PathBuf>) -> Self {
        let mut en = parse_toml_catalog(EN_TOML).expect("embedded en.toml must be valid");
        let mut pl = parse_toml_catalog(PL_TOML).expect("embedded pl.toml must be valid");

        if let Some(dir) = &override_dir {
            apply_override_file(dir, "en.toml", &mut en);
            apply_override_file(dir, "pl.toml", &mut pl);
        }

        Self {
            locale,
            en,
            pl,
            override_dir,
        }
    }

    pub fn locale(&self) -> Locale {
        self.locale
    }

    pub fn set_locale(&mut self, locale: Locale) {
        self.locale = locale;
    }

    pub fn reload_overrides(&mut self) {
        self.en = parse_toml_catalog(EN_TOML).expect("embedded en.toml must be valid");
        self.pl = parse_toml_catalog(PL_TOML).expect("embedded pl.toml must be valid");
        if let Some(dir) = &self.override_dir {
            apply_override_file(dir, "en.toml", &mut self.en);
            apply_override_file(dir, "pl.toml", &mut self.pl);
        }
    }

    pub fn accept_language_header(&self) -> &'static str {
        match self.locale {
            Locale::Pl => "pl-PL,pl;q=0.9,en;q=0.8",
            Locale::En => "en-US,en;q=0.9,pl;q=0.5",
        }
    }

    pub fn t<'a>(&'a self, key: &str) -> &'a str {
        let primary = match self.locale {
            Locale::En => &self.en,
            Locale::Pl => &self.pl,
        };
        if let Some(val) = primary.get(key) {
            return val.as_str();
        }
        if let Some(val) = self.en.get(key) {
            return val.as_str();
        }
        "[missing]"
    }

    pub fn t_owned(&self, key: &str) -> String {
        let primary = match self.locale {
            Locale::En => &self.en,
            Locale::Pl => &self.pl,
        };
        primary
            .get(key)
            .or_else(|| self.en.get(key))
            .cloned()
            .unwrap_or_else(|| format!("[missing:{key}]"))
    }

    pub fn tf(&self, key: &str, args: &[(&str, &str)]) -> String {
        let mut out = self.t_owned(key);
        for (name, val) in args {
            let needle = format!("{{{name}}}");
            out = out.replace(&needle, val);
        }
        out
    }

    pub fn weekday_short(&self, day: u8) -> &str {
        match day {
            1 => self.t("weekdays_short.mon"),
            2 => self.t("weekdays_short.tue"),
            3 => self.t("weekdays_short.wed"),
            4 => self.t("weekdays_short.thu"),
            5 => self.t("weekdays_short.fri"),
            6 => self.t("weekdays_short.sat"),
            7 => self.t("weekdays_short.sun"),
            _ => self.t("common.unknown"),
        }
    }

    pub fn weekday_full(&self, day: u8) -> &str {
        match day {
            1 => self.t("weekdays_full.mon"),
            2 => self.t("weekdays_full.tue"),
            3 => self.t("weekdays_full.wed"),
            4 => self.t("weekdays_full.thu"),
            5 => self.t("weekdays_full.fri"),
            6 => self.t("weekdays_full.sat"),
            7 => self.t("weekdays_full.sun"),
            _ => self.t("common.unknown"),
        }
    }

    pub fn catalog(&self, locale: Locale) -> &BTreeMap<String, String> {
        match locale {
            Locale::En => &self.en,
            Locale::Pl => &self.pl,
        }
    }
}

fn apply_override_file(dir: &Path, filename: &str, target: &mut BTreeMap<String, String>) {
    let path = dir.join(filename);
    if let Ok(raw) = std::fs::read_to_string(path) {
        if let Ok(extra) = parse_toml_catalog(&raw) {
            for (k, v) in extra {
                target.insert(k, v);
            }
        }
    }
}

pub fn parse_toml_catalog(raw: &str) -> Result<BTreeMap<String, String>, toml::de::Error> {
    let val: toml::Value = toml::from_str(raw)?;
    let mut map = BTreeMap::new();
    flatten_toml("", &val, &mut map);
    Ok(map)
}

fn flatten_toml(prefix: &str, val: &toml::Value, out: &mut BTreeMap<String, String>) {
    match val {
        toml::Value::Table(tbl) => {
            for (k, v) in tbl {
                let next = if prefix.is_empty() {
                    k.clone()
                } else {
                    format!("{prefix}.{k}")
                };
                flatten_toml(&next, v, out);
            }
        }
        toml::Value::String(s) => {
            if !prefix.is_empty() {
                out.insert(prefix.to_string(), s.clone());
            }
        }
        other => {
            if !prefix.is_empty() {
                out.insert(prefix.to_string(), other.to_string());
            }
        }
    }
}

pub fn extract_placeholders(template: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut chars = template.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '{' {
            let mut name = String::new();
            for nc in chars.by_ref() {
                if nc == '}' {
                    if !name.is_empty() {
                        out.insert(name);
                    }
                    break;
                }
                name.push(nc);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locale_fallback_and_interpolation() {
        let mut i18n = I18n::new(Locale::En, None);
        assert_eq!(i18n.t("tabs.timetable"), "Timetable");
        assert_eq!(
            i18n.tf("status.authenticated", &[("user", "jan")]),
            "Logged in as jan"
        );
        i18n.set_locale(Locale::Pl);
        assert_eq!(i18n.t("tabs.timetable"), "Plan zajęć");
        assert_eq!(
            i18n.tf("status.authenticated", &[("user", "jan")]),
            "Zalogowano: jan"
        );
    }

    #[test]
    fn embedded_catalogs_have_identical_keys_and_placeholders() {
        let i18n = I18n::default();
        let en = i18n.catalog(Locale::En);
        let pl = i18n.catalog(Locale::Pl);
        let en_keys: BTreeSet<_> = en.keys().cloned().collect();
        let pl_keys: BTreeSet<_> = pl.keys().cloned().collect();
        assert_eq!(en_keys, pl_keys);
        for key in &en_keys {
            let en_ph = extract_placeholders(&en[key]);
            let pl_ph = extract_placeholders(&pl[key]);
            assert_eq!(en_ph, pl_ph, "placeholder mismatch for key {key}");
        }
    }
}
