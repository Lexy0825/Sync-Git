use clap::{Args, Parser, Subcommand};

#[cfg(windows)]
const AFTER_HELP: &str = "\
Examples:
  gsync init
  gsync init --autostart --add-to-path
  gsync list --s
  gsync list --s -ux
  gsync list --a C:\\code\\myapp https://github.com/user/myapp.git
  gsync list --a C:\\code\\myapp https://github.com/user/myapp.git -ux
  gsync list --a -ux
  gsync --silent
  gsync nest myapp
  gsync nest myapp --global
  gsync sync
  gsync sync myapp --auto
  gsync status
  gsync restore myapp
  gsync clean --older-than 30
  gsync update

Notes:
  - Authentication uses Git Credential Manager (HTTPS only). gsync never stores tokens.
  - GitHub is read-only: gsync never commits or pushes.
  - --auto (or no terminal): waits for the network, retries, stays silent, log only.
  - --silent: turns system notifications on/off. The choice stays saved until changed again.
  - Log file: %APPDATA%\\gsync\\logs\\gsync.log
  - Exit codes: 0 success, 1 error, 2 invalid command line";

#[cfg(not(windows))]
const AFTER_HELP: &str = "\
Examples:
  gsync init
  gsync init --autostart --add-to-path
  gsync list --s
  gsync list --s -ux
  gsync list --a ~/code/myapp https://github.com/user/myapp.git
  gsync list --a ~/code/myapp git@github.com:user/myapp.git -ux
  gsync list --a -ux
  gsync --silent
  gsync nest myapp
  gsync nest myapp --global
  gsync sync
  gsync sync myapp --auto
  gsync status
  gsync restore myapp
  gsync clean --older-than 30

Notes:
  - Authentication is handled by git: any credential helper, or SSH remotes with your SSH key. gsync never stores tokens.
  - GitHub is read-only: gsync never commits or pushes.
  - --auto (or no terminal): waits for the network, retries, stays silent, log only.
  - --silent: turns system notifications on/off. The choice stays saved until changed again.
  - Config: $XDG_CONFIG_HOME/gsync or ~/.config/gsync. Log file: ~/.config/gsync/logs/gsync.log
  - Exit codes: 0 success, 1 error, 2 invalid command line";

#[derive(Parser, Debug)]
#[command(
    name = "gsync",
    version,
    about = "Synchronize local Git repositories with GitHub using safety snapshots",
    long_about = "gsync keeps local Git repositories aligned with GitHub.\nBefore overwriting local work it saves a full snapshot you can restore later.",
    after_help = AFTER_HELP
)]
pub struct Cli {
    /// Print machine-readable JSON output
    #[arg(long, global = true)]
    pub json: bool,

    /// Suppress non-error output
    #[arg(long, global = true)]
    pub quiet: bool,

    /// Turn system notifications on/off (saved until changed again)
    #[arg(long, global = true)]
    pub silent: bool,

    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// First-time setup: create config, choose snapshot folder, check Git, credentials and GitHub
    Init {
        /// Register 'gsync sync --auto' to start at logon (Task Scheduler on Windows, systemd user service on Linux)
        #[arg(long)]
        autostart: bool,
        /// Do not register automatic start at logon
        #[arg(long, conflicts_with = "autostart")]
        no_autostart: bool,
        /// Make gsync runnable from any folder (user PATH on Windows, ~/.local/bin link on Linux)
        #[arg(long)]
        add_to_path: bool,
    },

    /// List configured repositories (--s) or add one (--a <LOCAL_PATH> <GITHUB_URL>)
    List(ListArgs),

    /// Remove a repository from gsync control (keeps local files and snapshots)
    Remove {
        /// Repository name
        #[arg(value_name = "REPO")]
        name: String,
    },

    /// Save snapshots inside the repository (.gsync-snapshots/) instead of the global folder
    Nest {
        /// Repository name
        #[arg(value_name = "REPO")]
        name: String,
        /// Go back to the global snapshot folder (old snapshots stay where they are)
        #[arg(long)]
        global: bool,
    },

    /// Snapshot local work, then align repositories with GitHub
    Sync {
        /// Repository name (all repositories when omitted)
        #[arg(value_name = "REPO")]
        name: Option<String>,
        /// Automatic run (at logon): startup delay, retries, silent, log only
        #[arg(long)]
        auto: bool,
    },

    /// Show local state versus remote commit, changes and last snapshot
    Status {
        /// Repository name (all repositories when omitted)
        #[arg(value_name = "REPO")]
        name: Option<String>,
    },

    /// List snapshots of a repository, or restore one: restore <REPO> [SNAPSHOT_ID]
    Restore {
        /// Repository name
        #[arg(value_name = "REPO")]
        name: String,
        /// Snapshot id (omit to list snapshots)
        #[arg(value_name = "SNAPSHOT_ID")]
        snapshot_id: Option<String>,
    },

    /// Download and install the latest release from GitHub (Windows; on Linux update from source)
    Update {
        /// Reinstall even when the current version is already the latest
        #[arg(long)]
        force: bool,
    },

    /// Delete old snapshots (--older-than DAYS) or broken snapshot folders (no --older-than)
    Clean {
        /// Delete snapshots older than this many days
        #[arg(long, value_name = "DAYS")]
        older_than: Option<u32>,
        /// Do not ask for confirmation
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Args, Debug)]
pub struct ListArgs {
    /// Show configured repositories
    #[arg(short = 's', long = "s", conflicts_with = "add")]
    pub show: bool,

    /// Show the graphical box table (works with --s and --a; also written --ux)
    #[arg(long = "ux")]
    pub ux: bool,

    /// Add a repository: --a <LOCAL_PATH> <GITHUB_URL>. With -ux and no values, type them in a table.
    #[arg(
        short = 'a',
        long = "a",
        num_args = 0..=2,
        value_names = ["LOCAL_PATH", "GITHUB_URL"],
        conflicts_with = "show"
    )]
    pub add: Vec<String>,
}
