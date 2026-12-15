//! XDG path discovery, TOML configuration loading, color themes, and Vim keymap compilation.

pub mod keymap;
pub mod theme;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::Context;
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};

use crate::config::keymap::{KeybindingsConfig, Keymap};
use crate::config::theme::{IconMode, Theme};

#[derive(Debug, Clone)]
pub struct AppPaths {
    pub config_dir: PathBuf,
    pub state_dir: PathBuf,
    pub config_file: PathBuf,
    pub db_file: PathBuf,
    pub session_file: PathBuf,
    pub credentials_file: PathBuf,
    pub log_dir: PathBuf,
    pub locales_dir: PathBuf,
}

impl AppPaths {
    pub fn discover(config_override: Option<&Path>) -> anyhow::Result<Self> {
        let proj = ProjectDirs::from("pl", "iiuni", "zapii")
            .context("Could not determine XDG project directories")?;

        let config_dir = if let Some(path) = config_override {
            path.parent()
                .filter(|p| !p.as_os_str().is_empty())
                .map(Path::to_path_buf)
                .unwrap_or_else(|| proj.config_dir().to_path_buf())
        } else if let Ok(env_dir) = std::env::var("ZAPII_CONFIG_DIR") {
            PathBuf::from(env_dir)
        } else {
            proj.config_dir().to_path_buf()
        };

        let state_dir = if let Ok(env_dir) = std::env::var("ZAPII_STATE_DIR") {
            PathBuf::from(env_dir)
        } else if let Some(sd) = proj.state_dir() {
            sd.to_path_buf()
        } else {
            proj.data_local_dir().to_path_buf()
        };

        let config_file = config_override
            .map(Path::to_path_buf)
            .unwrap_or_else(|| config_dir.join("config.toml"));

        Ok(Self {
            db_file: state_dir.join("zapii.db"),
            session_file: state_dir.join("session.json"),
            credentials_file: state_dir.join("credentials.json"),
            log_dir: state_dir.join("logs"),
            locales_dir: config_dir.join("locales"),
            config_dir,
            state_dir,
            config_file,
        })
    }

    pub fn ensure_dirs(&self) -> anyhow::Result<()> {
        std::fs::create_dir_all(&self.config_dir)?;
        std::fs::create_dir_all(&self.state_dir)?;
        std::fs::create_dir_all(&self.log_dir)?;
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum DefaultTab {
    #[default]
    Timetable,
    Courses,
    Queue,
    Profile,
    Inbox,
    #[serde(alias = "plan", alias = "study_plan")]
    StudyPlan,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum AuthMethod {
    #[default]
    Usos,
    Django,
    Cookie,
}

impl std::fmt::Display for AuthMethod {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = match self {
            Self::Usos => "usos",
            Self::Django => "django",
            Self::Cookie => "cookie",
        };
        f.write_str(s)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum SecretBackend {
    #[default]
    Keyring,
    File,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralConfig {
    pub base_url: String,
    pub cas_url: String,
    pub default_tab: DefaultTab,
    pub language: String,
    pub poll_interval_secs: u64,
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self {
            base_url: "https://zapisy.ii.uni.wroc.pl".to_string(),
            cas_url: "https://login.usos.uwr.edu.pl/cas/".to_string(),
            default_tab: DefaultTab::Timetable,
            language: "auto".to_string(),
            poll_interval_secs: 60,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AuthConfig {
    pub method: AuthMethod,
    pub store: SecretBackend,
    pub auto_relogin: bool,
}

impl Default for AuthConfig {
    fn default() -> Self {
        Self {
            method: AuthMethod::Usos,
            store: SecretBackend::Keyring,
            auto_relogin: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AutomationConfig {
    pub clock_sync: bool,
    pub fire_offset_ms: i64,
    pub warmup_secs: u64,
    pub max_retries: u32,
    pub max_requests_per_sec: u32,
    pub poll_when_open_secs: u64,
    pub notify_command: String,
    pub bell_on_event: bool,
}

impl Default for AutomationConfig {
    fn default() -> Self {
        Self {
            clock_sync: true,
            fire_offset_ms: 50,
            warmup_secs: 15,
            max_retries: 5,
            max_requests_per_sec: 4,
            poll_when_open_secs: 5,
            notify_command: String::new(),
            bell_on_event: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct UiConfig {
    pub theme: String,
    pub icons: IconMode,
    pub timetable_start_hour: u8,
    pub timetable_end_hour: u8,
    pub compact: bool,
    #[serde(default)]
    pub colors: HashMap<String, String>,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            theme: "catppuccin-mocha".to_string(),
            icons: IconMode::Unicode,
            timetable_start_hour: 8,
            timetable_end_hour: 20,
            compact: false,
            colors: HashMap::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct StudyConfig {
    pub plan: String,
    pub include_planned: bool,
    pub az_exemptions: u8,
}

impl Default for StudyConfig {
    fn default() -> Self {
        Self {
            plan: "auto".to_string(),
            include_planned: true,
            az_exemptions: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Config {
    pub general: GeneralConfig,
    pub auth: AuthConfig,
    pub automation: AutomationConfig,
    pub ui: UiConfig,
    pub study: StudyConfig,
    pub keybindings: KeybindingsConfig,
}

impl Config {
    pub fn load_or_default(paths: &AppPaths) -> anyhow::Result<Self> {
        if !paths.config_file.exists() {
            return Ok(Self::default());
        }
        let raw = std::fs::read_to_string(&paths.config_file)
            .with_context(|| format!("Reading config {}", paths.config_file.display()))?;
        let mut cfg: Self = toml::from_str(&raw)
            .with_context(|| format!("Parsing config {}", paths.config_file.display()))?;
        cfg.sanitize();
        Ok(cfg)
    }

    pub fn write_default_if_missing(&self, paths: &AppPaths) -> anyhow::Result<bool> {
        paths.ensure_dirs()?;
        if paths.config_file.exists() {
            return Ok(false);
        }
        let content = toml::to_string_pretty(self)?;
        std::fs::write(&paths.config_file, content)?;
        Ok(true)
    }

    pub fn write_default_force(&self, paths: &AppPaths) -> anyhow::Result<()> {
        paths.ensure_dirs()?;
        let content = toml::to_string_pretty(self)?;
        std::fs::write(&paths.config_file, content)?;
        Ok(())
    }

    pub fn save(&self, paths: &AppPaths) -> anyhow::Result<()> {
        self.write_default_force(paths)
    }

    pub fn sanitize(&mut self) {
        if self.automation.max_requests_per_sec == 0 {
            self.automation.max_requests_per_sec = 1;
        }
        if self.general.poll_interval_secs < 10 {
            self.general.poll_interval_secs = 10;
        }
        if self.ui.timetable_start_hour >= self.ui.timetable_end_hour {
            self.ui.timetable_start_hour = 8;
            self.ui.timetable_end_hour = 20;
        }
    }

    pub fn build_theme(&self) -> Theme {
        Theme::preset(&self.ui.theme).with_overrides(&self.ui.colors)
    }

    pub fn build_keymap(&self) -> Keymap {
        Keymap::from_config(&self.keybindings)
    }
}
