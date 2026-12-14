//! Clap command-line parser and JSON/localized command handlers.

pub mod commands;

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};
use clap_complete::Shell;

use crate::config::AuthMethod;

#[derive(Debug, Parser)]
#[command(
    name = "zapii",
    version,
    about = "TUI and CLI client for zapisy.ii.uni.wroc.pl with long sessions, automation queue, Vim motions, and i18n"
)]
pub struct Cli {
    /// Output machine-readable JSON instead of human-readable tables
    #[arg(long, global = true)]
    pub json: bool,

    /// Override UI/output language (en or pl)
    #[arg(long, global = true)]
    pub lang: Option<String>,

    /// Custom path to config.toml
    #[arg(long, global = true, env = "ZAPII_CONFIG")]
    pub config: Option<PathBuf>,

    /// Override Zapisy base URL (defaults to config.general.base_url)
    #[arg(long, global = true)]
    pub base_url: Option<String>,

    #[command(subcommand)]
    pub command: Option<Commands>,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum CliAuthMethod {
    Usos,
    Django,
    Cookie,
}

impl From<CliAuthMethod> for AuthMethod {
    fn from(m: CliAuthMethod) -> Self {
        match m {
            CliAuthMethod::Usos => AuthMethod::Usos,
            CliAuthMethod::Django => AuthMethod::Django,
            CliAuthMethod::Cookie => AuthMethod::Cookie,
        }
    }
}

#[derive(Debug, Subcommand)]
pub enum Commands {
    /// Launch the interactive Ratatui TUI (default when no subcommand is given)
    Tui,
    /// Manage authentication and 14-day sessions
    Auth(AuthArgs),
    /// Show student profile, T0, ECTS, and per-group opening times
    Profile,
    /// Browse and inspect courses
    Courses(CoursesArgs),
    /// Inspect a specific group and its student/queue roster
    Groups(GroupsArgs),
    /// View or export timetable (.ics / .csv)
    Timetable(TimetableArgs),
    /// Immediately enroll / join group queue(s) (or stage in local queue if closed)
    Enroll(EnrollArgs),
    /// Leave group(s) or their queues
    Unenroll(UnenrollArgs),
    /// Pin a group to the timetable prototype
    Pin { group_id: i64 },
    /// Unpin a group from the timetable prototype
    Unpin { group_id: i64 },
    /// Set server-side queue priority (1..10, higher = preferred)
    Priority {
        group_id: i64,
        #[arg(value_parser = clap::value_parser!(u8).range(1..=10))]
        priority: u8,
    },
    /// Manage local enrollment automation queue and run headless executor
    Queue(QueueArgs),
    /// View or delete Zapisy notifications
    Notifications(NotificationsArgs),
    /// Read Institute of Computer Science news
    News(NewsArgs),
    /// Inspect or initialize config.toml
    Config(ConfigArgs),
    /// Generate shell completion scripts
    Completions { shell: Shell },
}

#[derive(Debug, Args)]
pub struct AuthArgs {
    #[command(subcommand)]
    pub action: AuthSubcommand,
}

#[derive(Debug, Subcommand)]
pub enum AuthSubcommand {
    /// Sign in using USOS CAS, Django credentials, or browser cookie
    Login {
        #[arg(long, value_enum)]
        method: Option<CliAuthMethod>,
        #[arg(long, short)]
        username: Option<String>,
        /// Store credentials in keyring/0600 store for automatic re-login beyond 14 days
        #[arg(long)]
        remember: bool,
    },
    /// Show saved session status and verify with the server
    Status {
        /// Skip live network verification check
        #[arg(long)]
        offline: bool,
    },
    /// Clear saved session and credentials
    Logout,
    /// Import sessionid (and optional csrftoken) cookie directly
    ImportCookie {
        #[arg(long)]
        sessionid: Option<String>,
        #[arg(long)]
        csrftoken: Option<String>,
    },
}

#[derive(Debug, Args)]
pub struct CoursesArgs {
    #[command(subcommand)]
    pub action: CoursesSubcommand,
}

#[derive(Debug, Subcommand)]
pub enum CoursesSubcommand {
    /// List courses in the upcoming semester
    List {
        #[arg(long, short)]
        search: Option<String>,
        #[arg(long)]
        tag: Option<String>,
        #[arg(long)]
        effect: Option<String>,
        #[arg(long, name = "type")]
        course_type: Option<String>,
        #[arg(long)]
        first_year: bool,
        #[arg(long)]
        refresh: bool,
    },
    /// Show course details and groups by course ID or slug
    Show { target: String },
}

#[derive(Debug, Args)]
pub struct GroupsArgs {
    #[command(subcommand)]
    pub action: GroupsSubcommand,
}

#[derive(Debug, Subcommand)]
pub enum GroupsSubcommand {
    /// Show group details and optionally enrolled/queued student roster
    Show {
        group_id: i64,
        #[arg(long)]
        roster: bool,
    },
}

#[derive(Debug, Args)]
pub struct TimetableArgs {
    /// Specific semester ID to fetch
    #[arg(long)]
    pub semester: Option<i64>,
    /// Fetch timetable prototype (enrolled + enqueued + pinned)
    #[arg(long)]
    pub prototype: bool,
    /// Export timetable to RFC 5545 .ics file
    #[arg(long)]
    pub export_ics: Option<PathBuf>,
    /// Export timetable to CSV file
    #[arg(long)]
    pub export_csv: Option<PathBuf>,
    /// Download official Zapisy CSV export
    #[arg(long)]
    pub official_csv: bool,
}

#[derive(Debug, Args)]
pub struct EnrollArgs {
    #[arg(required = true)]
    pub group_ids: Vec<i64>,
    #[arg(long, short, default_value_t = 5, value_parser = clap::value_parser!(u8).range(1..=10))]
    pub priority: u8,
    /// If group is closed (403 / !can_enqueue), stage it in the local automation queue
    #[arg(long)]
    pub stage_if_closed: bool,
}

#[derive(Debug, Args)]
pub struct UnenrollArgs {
    #[arg(required = true)]
    pub group_ids: Vec<i64>,
}

#[derive(Debug, Args)]
pub struct QueueArgs {
    #[command(subcommand)]
    pub action: QueueSubcommand,
}

#[derive(Debug, Subcommand)]
pub enum QueueSubcommand {
    /// Stage one or more group actions in the local automation queue
    Add {
        #[arg(required = true)]
        group_ids: Vec<i64>,
        #[arg(long, short, default_value_t = 5, value_parser = clap::value_parser!(u8).range(1..=10))]
        priority: u8,
        /// Trigger: "auto" (opening time / T0), "when-open" (poll), or RFC3339 timestamp
        #[arg(long, default_value = "auto")]
        at: String,
        /// Treat multiple group IDs as a ranked preference chain (priorities 10, 9, 8...)
        #[arg(long)]
        chain: bool,
        /// Queue a dequeue instead of enqueue
        #[arg(long)]
        dequeue: bool,
    },
    /// List staged/armed/completed local automation actions
    List,
    /// Remove an action from the local queue
    Rm { action_id: i64 },
    /// Clear all actions from the local queue
    Clear,
    /// Arm the local automation queue
    Arm,
    /// Disarm the local automation queue
    Disarm,
    /// Run pre-flight ECTS, time-conflict, and session checks
    Check,
    /// Show automation execution logs
    Logs {
        #[arg(long, default_value_t = 30)]
        limit: usize,
    },
    /// Run the headless automation scheduler loop
    Run {
        /// Exit automatically once no armed pending actions remain
        #[arg(long)]
        once: bool,
    },
}

#[derive(Debug, Args)]
pub struct NotificationsArgs {
    #[command(subcommand)]
    pub action: Option<NotificationsSubcommand>,
}

#[derive(Debug, Subcommand)]
pub enum NotificationsSubcommand {
    List,
    Delete { uuid: String },
    Clear,
}

#[derive(Debug, Args)]
pub struct NewsArgs {
    #[arg(long, default_value_t = 1)]
    pub page: u32,
    #[arg(long, short)]
    pub search: Option<String>,
}

#[derive(Debug, Args)]
pub struct ConfigArgs {
    #[command(subcommand)]
    pub action: ConfigSubcommand,
}

#[derive(Debug, Subcommand)]
pub enum ConfigSubcommand {
    /// Print paths used by zapii for config, database, logs, and secrets
    Path,
    /// Write a default config.toml if missing (or overwrite with --force)
    Init {
        #[arg(long)]
        force: bool,
    },
}
