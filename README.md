<div align="center">

# ◆ gsync

**Your Windows PC, always aligned with GitHub — and your local work is never lost.**

[![Latest release](https://img.shields.io/github/v/release/Lexy0825/Sync-Git?style=flat-square&color=0891b2)](https://github.com/Lexy0825/Sync-Git/releases/latest)
[![Platform](https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-2563eb?style=flat-square)](#requirements)
[![Built with Rust](https://img.shields.io/badge/built%20with-Rust-orange?style=flat-square)](https://www.rust-lang.org/)
[![License: MIT](https://img.shields.io/badge/license-MIT-green?style=flat-square)](LICENSE)

A fast, safe command-line tool for Windows that keeps local Git repositories in sync with GitHub.
Before every sync it saves a full snapshot, so a discarded local change is always one command away.

</div>

---

## Why gsync?

- **Async work, made easy.** Commit and push from your phone or another machine. Your PC aligns itself at Windows logon.
- **Built for AI agents on virtual PCs.** Gemini, Amber and other agents can edit your GitHub project from their own environment. `gsync sync` brings the result to your real PC.
- **Safe by design.** Before `git reset --hard`, gsync saves a complete snapshot of the repository (including `.git`). Untracked files stay in place.
- **Never overwrites silently.** When it discards local changes or local commits, it tells you clearly and gives you the snapshot ID to restore them.
- **GitHub is read-only.** gsync pulls. It never commits or pushes to your remote.
- **No tokens in gsync files.** Authentication uses Git Credential Manager, over HTTPS only.
- **Zero noise.** In automatic mode it waits for the network, retries, stays silent and writes only the log.
- **No admin rights needed.** PATH update, auto-start and updates work as a normal user.
- **Single small executable.** No runtime, no installer. One `.exe`.

## See it in action

### Sync with a safety snapshot

`gsync sync` checks GitHub, saves a full snapshot of the local repository, then aligns it to the latest remote commit. If local work is discarded, gsync says so clearly and gives you the snapshot ID and the exact restore command.

![gsync sync saving a snapshot before aligning a repository, with a warning about discarded local work](docs/screenshots/01-sync-snapshot.jpg)

### Your repositories at a glance

`gsync list --s -ux` shows every configured repository with its local path, synced commit and last sync time, in a double-line box table.

![gsync list showing configured repositories in a box table](docs/screenshots/02-list.jpg)

### Local state versus GitHub

`gsync status` compares the local commit with the remote one and shows pending changes, the last snapshot and the last sync, so you always know where a repository stands before syncing.

![gsync status showing local and remote commits, changes and last sync](docs/screenshots/03-status.jpg)

### Snapshots you can restore

`gsync restore` lists the saved snapshots with their creation time, commit and reason. Restoring one first snapshots the current state, so even a restore can be undone.

![gsync restore listing saved snapshots with IDs, commits and reasons](docs/screenshots/04-restore.jpg)

```
$ gsync update
  › Current version: v0.1.1
  › Checking the latest release on GitHub...
  ✔ Latest release: v0.1.1
  ✔ Already up to date (v0.1.1). Use --force to reinstall.
```

## For agents on virtual PCs

gsync is not only for people at a keyboard. AI agents that work on a virtual PC (for example **Gemini** or **Amber**) can edit a GitHub project from their own environment. Then `gsync sync` on the real Windows PC checks GitHub, saves a full snapshot of the local repository and aligns it to the latest remote commit.

If the agent made a mistake, the previous state is in a snapshot: `gsync restore` brings it back. gsync is read-only on GitHub, so the agent keeps its normal workflow (commit and push), and gsync only pulls the result. Local files are never overwritten without a snapshot first.

**The flow:**

```
Agent on virtual PC ──commit + push──▶ GitHub ──gsync sync──▶ Your Windows PC
                                                        │
                                                        └─ full snapshot first
```

## Requirements

- Windows 10 or 11.
- [Git for Windows](https://git-scm.com/download/win) with Git Credential Manager (included in the default installation).
- Rust is needed only to build from source. The release zip is ready to run.

## Quick start

### Install from the release zip (no source code needed)

1. Download `gsync-windows-x64.zip` from the [latest release](https://github.com/Lexy0825/Sync-Git/releases/latest).
2. Extract `gsync.exe` to a stable folder, for example `C:\Tools\gsync`:

   ```powershell
   mkdir C:\Tools\gsync -Force
   Expand-Archive .\gsync-windows-x64.zip -DestinationPath C:\Tools\gsync -Force
   ```

3. Run the setup as a normal user (not administrator):

   ```powershell
   C:\Tools\gsync\gsync.exe init
   ```

   `init` checks Git, Git Credential Manager and GitHub, opens a folder picker for the snapshot folder (default `C:\gitSnapshots`), saves `%APPDATA%\gsync\config.toml`, and asks to add `gsync` to your user PATH and to start it at logon.

   Without an interactive terminal, use:

   ```powershell
   C:\Tools\gsync\gsync.exe init --add-to-path --autostart
   ```

4. Open a new terminal and check the installation:

   ```powershell
   gsync --version
   ```

5. Add a repository and sync:

   ```powershell
   gsync list --a C:\Users\you\Projects\myapp https://github.com/you/myapp.git
   gsync sync
   ```

### Build from source

```bash
cargo build --release
```

The executable is `target\release\gsync.exe`. Copy it to `C:\Tools\gsync\gsync.exe` and run `gsync init` as above. Alternative: `cargo install --path .` installs it to `%USERPROFILE%\.cargo\bin`.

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

The `-ux` flag (also accepted as `--ux`) turns on the double-line box table UI for `list --s` and `list --a`, for example `gsync list --s -ux`. Without it, gsync prints simple lines.

Global flags: `--json` (machine-readable output), `--quiet` (suppress normal output). CLI text is in English.

## What `init` does

1. Checks Git.
2. Opens the folder picker in English (Up/Down arrows, Enter selects, Right opens a folder, Backspace goes up, Esc cancels). The first entry `[NEW FOLDER] C:\gitSnapshots\` is the default folder.
3. Saves `%APPDATA%\gsync\config.toml`.
4. Checks Git Credential Manager and GitHub access.
5. Asks to add the gsync folder to your user PATH (to run `gsync` from any folder).
6. Asks to start `gsync sync --auto` at Windows logon.

## How `sync` works

For each repository:

1. Checks the branch and HEAD commit on GitHub (with retries when the network does not answer).
2. Downloads the remote commit (fetch): it does not touch working files.
3. If local and remote are already aligned and there are no tracked changes, it does nothing.
4. Otherwise it creates the full snapshot (without excluded folders), then runs `git reset --hard` to the remote commit.

When it discards local changes, gsync shows a warning with modified files and local commits not on the remote, and the snapshot to use with `restore`. Untracked files stay in place (files that collide with the remote commit are covered by the snapshot).

In automatic mode (`--auto` or no terminal): initial wait, retries, no output, log only. It exits with 0 if the only problem is the network, and with 1 for authentication or configuration errors (manual runs exit with 1 on any error).

## Snapshots and restore

- Global mode: `<snapshot_dir>\<repo>\<ID>\`.
- Nest mode: `<repo>\.gsync-snapshots\<ID>\`.
- ID: UTC date and time, format `YYYYMMDD-HHMMSS`.
- Each snapshot holds a copy of the repository (including `.git`, without excluded folders) and `meta.json` with id, repo, date, commit, branch and reason (`pre-sync`, `pre-restore`).

`gsync restore <repo>` lists snapshots. In a terminal you can pick one with the arrows and confirm. `gsync restore <repo> <ID>` restores directly. Before restoring, a `pre-restore` snapshot is created, so you can undo with `gsync restore <repo> <pre-restore-ID>`.

`gsync clean --older-than 30` deletes snapshots older than 30 days. Without `--older-than` it deletes only folders without `meta.json`. Without a terminal and without `--yes` it refuses.

## Auto-start at logon

`init` registers `gsync sync --auto` at logon. It tries Task Scheduler first:

```
schtasks /Create /TN "gsync sync" /TR "\"C:\Tools\gsync\gsync.exe\" sync --auto" /SC ONLOGON /RL LIMITED /F
```

If Windows denies Task Scheduler ("Access denied"), `init` creates a shortcut `gsync sync.lnk` in the user Startup folder instead (`%APPDATA%\Microsoft\Windows\Start Menu\Programs\Startup`). No administrator rights are needed. Delete that shortcut to disable auto-start. More details: [Planning/task-scheduler.md](Planning/task-scheduler.md).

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

## Authentication

- HTTPS GitHub only. SSH links are converted to HTTPS.
- Credentials are handled by Git Credential Manager: gsync never stores tokens in its own files.
- When access is missing, gsync shows the login command and stops.

## Development

```bash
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
src/system.rs     user PATH and auto-start
src/update.rs     update from GitHub releases
src/ui.rs         colors, double-line tables, menus, progress bar
src/logging.rs    log and UTC dates
Planning/         notes, spec and command reference
```

## Contributing

Ideas, bug reports and pull requests are welcome. Open an issue on [GitHub Issues](https://github.com/Lexy0825/Sync-Git/issues) or send a PR. Run `cargo test` before opening a PR. CLI text is in English.

## License

MIT. See [LICENSE](LICENSE).

> Note on the name: here "gsync" simply means git sync. This project is not affiliated with NVIDIA or its G-SYNC display technology.
