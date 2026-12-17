# gsync

A Rust command-line tool for Windows that keeps local Git repositories aligned with GitHub in a safe way. Before it touches your local files, it saves a full snapshot, so you can always get your previous work back.

It is made for asynchronous work (for example with an agent on your phone): your PC aligns itself at startup and you do not lose local changes.

## For agents on virtual PCs

gsync is not only for people at a keyboard. AI agents that work on a virtual PC (for example Gemini or Amber) can edit a GitHub project from their own environment. Then `gsync sync` on the real Windows PC checks GitHub, saves a full snapshot of the local repository and aligns it to the latest remote commit. If the agent made a mistake, the previous state is in a snapshot and you can get it back with `gsync restore`.

gsync is read-only on GitHub: the agent commits and pushes to the repository as usual, and gsync only pulls the result. Local files are never overwritten without a snapshot first.

## What it does

- Checks GitHub and downloads new commits (GitHub is read-only: gsync never commits or pushes).
- Before aligning, it creates a full snapshot of the local repository.
- Aligns the repository to the latest remote commit (`git reset --hard`).
- Tells you clearly when it discards local changes, and which snapshot holds them.
- Lets you recover a commit or changes with `restore`.
- Can run at Windows logon through Task Scheduler.

## Requirements

- Windows 10 or 11.
- Git for Windows with Git Credential Manager (included in Git for Windows).
- Rust (only to build the project): https://rustup.rs

## Commands

| Command | What it does |
| --- | --- |
| `gsync init` | First run: creates the config, chooses the snapshot folder, checks Git, Git Credential Manager and GitHub. Asks to add gsync to PATH and to start it at logon. |
| `gsync list --s [-ux]` | List of configured repositories: name, local path, synced commit, last sync. With `-ux` it shows the box table. |
| `gsync list --a <LOCAL_PATH> <GITHUB_URL> [-ux]` | Adds a repository: sets `origin`, checks GitHub access and compares commits. SSH links are converted to HTTPS. With `-ux` it shows the box table. |
| `gsync remove <REPO>` | Removes the repository from gsync. Local files and snapshots stay. |
| `gsync nest <REPO>` | Keeps snapshots inside the repository (`.gsync-snapshots/`), ignored by git with `.git/info/exclude`. With `--global` it goes back to the global folder. |
| `gsync sync [REPO]` | Creates the snapshot and aligns repositories with GitHub. With `--auto` (or without a terminal) it waits for the network, retries, stays silent and writes the log only. |
| `gsync status [REPO]` | Local state versus remote: commit, changes, last snapshot, last error. |
| `gsync restore <REPO> [ID]` | Lists snapshots or restores one. Before restoring, it saves the current state in a safety snapshot. |
| `gsync clean [--older-than DAYS] [--yes]` | Deletes snapshots older than N days. Without `--older-than` it deletes only broken snapshot folders. It always asks for confirmation, unless `--yes` is given. |
| `gsync update [--force]` | Downloads the latest GitHub release and installs it in place of the running `gsync.exe`. `--force` reinstalls the same version. |
| `gsync -h` | Help with commands, flags and examples. |

The `-ux` flag (also accepted as `--ux`) turns on the double-line box table UI for `list --s` and `list --a`, for example `gsync list --s -ux`.

Global flags: `--json` (machine-readable output), `--quiet` (suppress normal output). CLI text is in English.

## Install and first run

### 1. Build

```bash
cargo build --release
```

The executable is `target\release\gsync.exe`. Copy it to a stable folder, for example `C:\Tools\gsync\gsync.exe`.

Alternative: `cargo install --path .` installs it to `%USERPROFILE%\.cargo\bin`.

### 2. Initialize

From a normal terminal (not administrator):

```
C:\Tools\gsync\gsync.exe init
```

`init` does this, in order:

1. checks Git;
2. opens the folder picker in English (Up/Down arrows, Enter selects, Right opens a folder, Backspace goes up, Esc cancels). The first entry `[NEW FOLDER] C:\gitSnapshots\` is the default folder;
3. saves `%APPDATA%\gsync\config.toml`;
4. checks Git Credential Manager and GitHub access;
5. asks to add the gsync folder to your user PATH (to run `gsync` from any folder);
6. asks to start `gsync sync --auto` at Windows logon (Task Scheduler).

Without an interactive terminal it asks no questions: use `--add-to-path`, `--autostart`, `--no-autostart`. After a PATH change, open a new terminal.

### 3. Add a repository

```
gsync list --a C:\Users\yourname\Documents\Projects\myapp https://github.com/yourname/myapp.git
```

The local repository must exist and be a Git repository. gsync uses the folder name as repository name.

### 4. Check and sync

```
gsync status myapp
gsync sync myapp
```

In a color terminal, `sync` shows a progress bar while saving the snapshot:

```
[myapp] - [abc1234]
 50/100   ██████████▒▒▒▒▒▒▒▒▒▒
```

### 5. Automatic start

Automatic from `init`, or:

```
gsync init --autostart
```

Or manually, see [Planning/task-scheduler.md](Planning/task-scheduler.md):

```
schtasks /Create /TN "gsync sync" /TR "\"C:\Tools\gsync\gsync.exe\" sync --auto" /SC ONLOGON /RL LIMITED /F
```

If Windows denies Task Scheduler ("Access denied"), `init` creates a shortcut `gsync sync.lnk` in the user Startup folder instead (`%APPDATA%\Microsoft\Windows\Start Menu\Programs\Startup`). No administrator rights are needed. Delete that shortcut to disable auto-start.

## Updating gsync

```
gsync update
```

It checks the latest release on GitHub, downloads the Windows zip, verifies the binary version and replaces the running `gsync.exe`. Use `gsync update --force` to reinstall the same version. Your config and snapshots stay unchanged.

## Configuration

File: `%APPDATA%\gsync\config.toml` (override for tests: `GSYNC_CONFIG_DIR` environment variable).

```toml
version = 1
snapshot_dir = "C:\\gitSnapshots"
startup_delay_seconds = 20
network_retries = 3
network_retry_delay_seconds = 5
snapshot_exclude = ["target", "node_modules"]

[repos.myapp]
path = "C:\\Users\\yourname\\Documents\\Projects\\myapp"
remote = "https://github.com/yourname/myapp.git"
snapshot_mode = "global"   # or "nest"
```

- `startup_delay_seconds`: initial wait in automatic mode, to give wifi/ethernet time to start.
- `network_retries`: total attempts when the network does not answer. `network_retry_delay_seconds`: wait between attempts.
- `snapshot_exclude`: names of files or folders not copied into snapshots. Matching uses the name only, at any depth, case-insensitive. Default: `target` and `node_modules`. Applies to sync and restore snapshots.

Other files in `%APPDATA%\gsync\`: `state.json` (per-repo state), `logs\gsync.log` (log, rotates at 1 MB).

## How `sync` works

For each repository:

1. checks the branch and HEAD commit on GitHub (with retries when the network does not answer);
2. downloads the remote commit (fetch): it does not touch working files;
3. if local and remote are already aligned and there are no tracked changes, it does nothing;
4. otherwise it creates the full snapshot (without excluded folders), then runs `git reset --hard` to the remote commit.

When it discards local changes, gsync shows a warning with modified files and local commits not on the remote, and the snapshot to use with `restore`. Untracked files stay in place (files that collide with the remote commit are covered by the snapshot).

In automatic mode (`--auto` or no terminal): initial wait, retries, no output, log only. It exits with 0 if the only problem is the network, and with 1 for authentication or configuration errors (manual runs exit with 1 on any error).

## Snapshots and restore

- Global mode: `<snapshot_dir>\<repo>\<ID>\`.
- Nest mode: `<repo>\.gsync-snapshots\<ID>\`.
- ID: UTC date and time, format `YYYYMMDD-HHMMSS`.
- Each snapshot holds: a copy of the repository (including `.git`, without excluded folders) and `meta.json` with id, repo, date, commit, branch and reason (`pre-sync`, `pre-restore`).

`gsync restore <repo>` lists snapshots. In a terminal you can pick one with the arrows and confirm. `gsync restore <repo> <ID>` restores directly. Before restoring, a `pre-restore` snapshot is created, so you can undo with `gsync restore <repo> <pre-restore-ID>`.

`gsync clean --older-than 30` deletes snapshots older than 30 days. Without `--older-than` it deletes only folders without `meta.json`. Without a terminal and without `--yes` it refuses.

## Authentication

- HTTPS GitHub only. SSH links are converted to HTTPS.
- Credentials are handled by Git Credential Manager: gsync never stores tokens in its own files.
- When access is missing, gsync shows the login command and stops.

## Development

```
cargo test
```

Tests use temporary Git repositories and folders. Structure:

```
src/main.rs       entry point, init
src/cli.rs        commands and flags (clap)
src/commands.rs   list, remove, nest, status, restore, clean
src/sync.rs       sync with snapshot, waits and retries
src/snapshot.rs   snapshot copy, meta.json, exclusions, restore
src/auth.rs       Git Credential Manager, GitHub access, URLs
src/git.rs        git commands
src/config.rs     config.toml and state.json
src/system.rs     user PATH and Task Scheduler
src/update.rs     update from GitHub releases
src/ui.rs         colors, double-line tables, menus, progress bar
src/logging.rs    log and UTC dates
Planning/         notes, spec and Task Scheduler example
```
