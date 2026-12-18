mod auth;
mod cli;
mod commands;
mod config;
mod git;
mod logging;
mod notify;
mod snapshot;
mod sync;
mod system;
mod ui;
mod update;

use std::fmt;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;

use crate::cli::{Cli, Command};

#[derive(Debug)]
pub enum Error {
    Message(String),
    Io(std::io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Message(m) => write!(f, "{}", m),
            Error::Io(e) => write!(f, "I/O error: {}", e),
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// Remove the previous executable left by `gsync update` after the old process exits.
fn cleanup_old_binary() {
    #[cfg(windows)]
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::fs::remove_file(exe.with_extension("exe.old"));
    }
}

fn main() -> ExitCode {
    cleanup_old_binary();
    // Accept the short form -ux as an alias of --ux.
    let args: Vec<String> = std::env::args()
        .map(|a| if a == "-ux" { "--ux".to_string() } else { a })
        .collect();
    let cli = Cli::parse_from(args);
    let ui = ui::Ui::from_flags(cli.json, cli.quiet);
    match run(&cli, &ui) {
        Ok(code) => code,
        Err(e) => {
            let msg = e.to_string();
            report_error(&ui, &msg);
            ExitCode::from(1)
        }
    }
}

fn run(cli: &Cli, ui: &ui::Ui) -> Result<ExitCode> {
    if cli.silent {
        toggle_notifications(ui)?;
        if cli.command.is_none() {
            return Ok(ExitCode::SUCCESS);
        }
    }
    let command = match &cli.command {
        Some(c) => c,
        None => {
            return Err(Error::Message(
                "No command given. Run 'gsync --help' or 'gsync --silent'.".to_string(),
            ))
        }
    };
    match command {
        Command::Init {
            autostart,
            no_autostart,
            add_to_path,
        } => {
            cmd_init(ui, *autostart, *no_autostart, *add_to_path)?;
            Ok(ExitCode::SUCCESS)
        }
        Command::List(args) => {
            commands::cmd_list(args, ui)?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Remove { name } => {
            commands::cmd_remove(name, ui)?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Nest { name, global } => {
            commands::cmd_nest(name, *global, ui)?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Sync { name, auto } => sync::cmd_sync(name.as_deref(), *auto, ui),
        Command::Status { name } => {
            commands::cmd_status(name.as_deref(), ui)?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Restore { name, snapshot_id } => {
            commands::cmd_restore(name, snapshot_id.as_deref(), ui)?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Clean { older_than, yes } => {
            commands::cmd_clean(*older_than, *yes, ui)?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Update { force } => update::cmd_update(*force, ui),
    }
}

fn toggle_notifications(ui: &ui::Ui) -> Result<()> {
    let dir = config::config_dir()?;
    let mut cfg = config::try_load_config(&dir)?.ok_or_else(|| {
        Error::Message("gsync is not initialized yet. Run 'gsync init' first.".to_string())
    })?;
    cfg.notifications = !cfg.notifications;
    config::save_config(&dir, &cfg)?;
    let state = if cfg.notifications { "on" } else { "off" };
    logging::log_event(&dir, "INFO", &format!("notifications: {}", state));
    if cfg.notifications {
        ui.ok(&format!("System notifications: {}", ui.green("ON")));
    } else {
        ui.ok(&format!("System notifications: {}", ui.yellow("OFF")));
    }
    ui.detail("Run 'gsync --silent' again to change it.");
    ui.emit_json(&serde_json::json!({"ok": true, "notifications": cfg.notifications}));
    Ok(())
}

fn report_error(ui: &ui::Ui, msg: &str) {
    logging::log_event_best_effort("ERROR", msg);
    if ui.json {
        let v = serde_json::json!({"ok": false, "error": msg});
        println!("{}", v);
        return;
    }
    let mut lines = msg.lines();
    if let Some(first) = lines.next() {
        eprintln!("  {} {}", ui.red("✖"), first);
    }
    for line in lines {
        eprintln!("    {}", line);
    }
}

fn autostart_prompt() -> &'static str {
    #[cfg(windows)]
    {
        "Start 'gsync sync --auto' at Windows logon (Task Scheduler)?"
    }
    #[cfg(not(windows))]
    {
        "Start 'gsync sync --auto' at login (systemd user service)?"
    }
}

fn autostart_manual_hint() -> &'static str {
    #[cfg(windows)]
    {
        "You can add it manually: see Planning/task-scheduler.md"
    }
    #[cfg(not(windows))]
    {
        "You can add it manually: create ~/.config/systemd/user/gsync.service and run 'systemctl --user enable gsync.service', or an entry in ~/.config/autostart/"
    }
}

fn cmd_init(ui: &ui::Ui, auto_start: bool, no_autostart: bool, add_path: bool) -> Result<()> {
    let dir = config::config_dir()?;
    ui.header();
    logging::log_event(&dir, "INFO", "init started");

    // 1. Git
    let git_version = auth::check_git().map_err(Error::Message)?;
    ui.ok(&format!("Git: {}", ui.gray(&git_version)));

    // 2. Snapshot folder
    let existing = config::try_load_config(&dir)?;
    let interactive = ui.can_prompt();
    let snapshot_dir = if interactive {
        #[cfg(windows)]
        let start = PathBuf::from(r"C:\");
        #[cfg(not(windows))]
        let start = config::home_dir().unwrap_or_else(|| PathBuf::from("/"));
        let default_new = PathBuf::from(config::default_snapshot_dir());
        match ui.folder_picker(&start, &default_new)? {
            Some(p) => p.display().to_string(),
            None => return Err(Error::Message("Cancelled".to_string())),
        }
    } else {
        existing
            .as_ref()
            .map(|c| c.snapshot_dir.clone())
            .unwrap_or_else(config::default_snapshot_dir)
    };

    let snap_path = PathBuf::from(&snapshot_dir);
    if !snap_path.is_absolute() {
        return Err(Error::Message(format!(
            "Snapshot folder must be an absolute path: {}",
            snapshot_dir
        )));
    }
    std::fs::create_dir_all(&snap_path).map_err(|e| {
        Error::Message(format!(
            "Cannot create snapshot folder '{}': {}",
            snapshot_dir, e
        ))
    })?;
    ui.ok(&format!("Snapshot folder: {}", ui.cyan(&snapshot_dir)));
    if !interactive && !ui.json {
        ui.detail("Non-interactive mode: used the existing or default folder.");
    }

    // 3. Save config
    let mut cfg = existing.unwrap_or_default();
    cfg.version = config::CONFIG_VERSION;
    cfg.snapshot_dir = snapshot_dir.clone();
    config::save_config(&dir, &cfg)?;
    ui.ok(&format!(
        "Config saved: {}",
        ui.gray(&config::config_path(&dir).display().to_string())
    ));
    logging::log_event(
        &dir,
        "INFO",
        &format!("init: config saved at {}", config::config_path(&dir).display()),
    );

    // 4. Git credentials (GCM on Windows; any helper or SSH on Linux)
    match auth::check_credentials().map_err(Error::Message)? {
        Some(desc) => ui.ok(&format!("Git credentials: {}", ui.green(&desc))),
        None => {
            ui.warn("No git credential helper configured.");
            ui.detail(
                "Public repositories work as-is. For private ones, configure a credential helper or add them with their SSH URL.",
            );
        }
    }

    // 5. GitHub access
    let probe_url = auth::PROBE_URL;
    match auth::probe_remote(probe_url, interactive) {
        Ok(()) => {
            ui.ok(&format!("GitHub access: {}", ui.green("OK")));
            logging::log_event(
                &dir,
                "INFO",
                &format!("init: GitHub reachable via {}", probe_url),
            );
        }
        Err(auth::ProbeError::Network(detail)) => {
            let detail = auth::compact(&detail);
            ui.warn(&format!("GitHub is not reachable now (network): {}", detail));
            ui.detail("Sync will wait for the network and retry at startup.");
            logging::log_event(&dir, "WARN", &format!("init: network probe failed: {}", detail));
        }
        Err(ref e @ auth::ProbeError::Auth(_)) => {
            let detail = auth::compact(e.detail());
            logging::log_event(&dir, "ERROR", &format!("init: auth failed: {}", detail));
            return Err(Error::Message(format!(
                "GitHub authentication failed: {}\n{}",
                detail,
                auth::login_guide(probe_url)
            )));
        }
        Err(ref e @ auth::ProbeError::NotFound(_)) => {
            return Err(Error::Message(format!(
                "GitHub repository not found or no access: {}\nCheck the URL and your permissions.",
                auth::compact(e.detail())
            )));
        }
        Err(ref e @ auth::ProbeError::Other(_)) => {
            return Err(Error::Message(format!(
                "GitHub check failed: {}",
                auth::compact(e.detail())
            )));
        }
    }

    // 6. Global command (PATH) and start at logon
    let exe_path = std::env::current_exe()
        .map_err(|e| Error::Message(format!("Cannot find the gsync executable path: {}", e)))?;
    let ask = ui.can_prompt();

    let on_path = system::is_on_path();
    if on_path {
        ui.ok(&format!(
            "Command 'gsync' available on PATH: {}",
            ui.gray(&exe_path.display().to_string())
        ));
    } else {
        #[cfg(windows)]
        let add_prompt = format!(
            "Add {} to your user PATH so 'gsync' works from any folder?",
            exe_path.display()
        );
        #[cfg(not(windows))]
        let add_prompt = format!(
            "Link {} into ~/.local/bin so 'gsync' works from any folder?",
            exe_path.display()
        );
        let do_add = add_path || (ask && ui.confirm(&add_prompt, true)?);
        if do_add {
            if let Some(exe_dir) = exe_path.parent() {
                match system::add_to_user_path(exe_dir) {
                    Ok(true) => {
                        #[cfg(windows)]
                        ui.ok(&format!(
                            "Added to user PATH: {}",
                            ui.cyan(&exe_dir.display().to_string())
                        ));
                        #[cfg(not(windows))]
                        ui.ok(&format!(
                            "Linked into ~/.local/bin: {}",
                            ui.cyan(&exe_path.display().to_string())
                        ));
                        ui.detail("Open a new terminal to run 'gsync' from any folder.");
                        logging::log_event(
                            &dir,
                            "INFO",
                            &format!("init: PATH updated with {}", exe_dir.display()),
                        );
                    }
                    Ok(false) => {
                        #[cfg(windows)]
                        ui.ok(&format!(
                            "Already in user PATH: {}",
                            ui.gray(&exe_dir.display().to_string())
                        ));
                        #[cfg(not(windows))]
                        ui.ok("Already linked in ~/.local/bin");
                    }
                    Err(e) => {
                        ui.warn(&format!("Cannot update PATH: {}", e));
                        ui.detail(&format!(
                            "Add this folder to PATH manually: {}",
                            exe_path.display()
                        ));
                        logging::log_event(&dir, "WARN", &format!("init: PATH update failed: {}", e));
                    }
                }
            }
        } else {
            ui.warn("'gsync' is not on PATH.");
            ui.detail(&format!(
                "To run it from any folder, add this folder to PATH: {}",
                exe_path.display()
            ));
        }
    }

    let do_autostart = if auto_start {
        true
    } else if no_autostart {
        false
    } else if ask {
        ui.confirm(autostart_prompt(), true)?
    } else {
        false
    };
    if do_autostart {
        match system::register_autostart(&exe_path) {
            Ok(method) => {
                ui.ok(&format!(
                    "Auto-start at logon: {} {}",
                    ui.green("registered"),
                    ui.gray(&format!("({})", method))
                ));
                logging::log_event(
                    &dir,
                    "INFO",
                    &format!("init: autostart registered via {}", method),
                );
            }
            Err(e) => {
                ui.warn(&format!("Cannot register auto-start: {}", e));
                ui.detail(autostart_manual_hint());
                logging::log_event(&dir, "WARN", &format!("init: autostart failed: {}", e));
            }
        }
    } else if !no_autostart {
        ui.detail("Auto-start at logon not enabled. Enable with: gsync init --autostart");
    }

    logging::log_event(&dir, "INFO", "init finished");
    ui.blank();
    ui.ok(&format!("{} is ready", ui.cyan_bold("gsync")));
    ui.detail("Next: gsync list --a <local_repo_path> <github_url>");

    if ui.json {
        ui.emit_json(&serde_json::json!({
            "ok": true,
            "config_dir": dir.display().to_string(),
            "config_file": config::config_path(&dir).display().to_string(),
            "snapshot_dir": snapshot_dir,
            "git": git_version,
            "executable": exe_path.display().to_string(),
            "on_path": on_path,
            "autostart": do_autostart,
        }));
    }
    Ok(())
}
