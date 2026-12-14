use std::sync::Arc;

use clap::Parser;
use tracing_subscriber::EnvFilter;

use zapii::api::client::ZapisyClient;
use zapii::auth::{AuthService, AutoReloginHook};
use zapii::cli::commands::{execute_cli, AppRuntime};
use zapii::cli::{Cli, Commands};
use zapii::config::{AppPaths, Config};
use zapii::i18n::{I18n, Locale};
use zapii::queue::QueueManager;
use zapii::storage::db::Database;
use zapii::tui::run_tui;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();

    // Handle shell completions without touching config/DB/logs.
    if let Some(Commands::Completions { shell }) = cli.command {
        use clap::CommandFactory;
        let mut cmd = Cli::command();
        clap_complete::generate(shell, &mut cmd, "zapii", &mut std::io::stdout());
        return Ok(());
    }

    let paths = AppPaths::discover(cli.config.as_deref())?;
    paths.ensure_dirs()?;

    // File-only tracing so TUI alternate-screen stdout/stderr stays completely clean.
    let file_appender = tracing_appender::rolling::daily(&paths.log_dir, "zapii.log");
    let (non_blocking, _guard) = tracing_appender::non_blocking(file_appender);
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .with_writer(non_blocking)
        .with_ansi(false)
        .try_init();

    let mut config = Config::load_or_default(&paths)?;
    if let Some(ref url) = cli.base_url {
        config.general.base_url = url.clone();
    }

    let locale = Locale::from_str_or_env(&config.general.language, cli.lang.as_deref());
    let i18n = I18n::new(locale, Some(paths.locales_dir.clone()));

    let client = Arc::new(ZapisyClient::new(
        &config.general.base_url,
        &config.general.cas_url,
        config.automation.max_requests_per_sec,
        i18n.accept_language_header(),
    )?);

    let auth = AuthService::new(client.clone(), config.auth.clone(), &paths);
    let _ = auth.load_saved_session();
    if config.auth.auto_relogin {
        client.set_relogin_hook(Some(Arc::new(AutoReloginHook { auth: auth.clone() })));
    }

    let db = Arc::new(Database::open(&paths.db_file)?);
    let queue = QueueManager::new(client.clone(), db.clone(), config.automation.clone());

    let mut rt = AppRuntime {
        paths,
        config,
        i18n,
        client,
        auth,
        db,
        queue,
    };

    match &cli.command {
        None | Some(Commands::Tui) => run_tui(rt).await,
        Some(_) => execute_cli(cli, &mut rt).await,
    }
}
