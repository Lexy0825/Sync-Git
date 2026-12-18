use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::auth::{self, ProbeError};
use crate::cli::ListArgs;
use crate::config::{self, Config, RepoConfig, SnapshotMode};
use crate::git;
use crate::logging;
use crate::snapshot;
use crate::ui::Ui;
use crate::{Error, Result};

/// Snapshot folder used in nest mode, inside the repository.
pub const NEST_DIR: &str = ".gsync-snapshots";

pub fn cmd_list(args: &ListArgs, ui: &Ui) -> Result<()> {
    if args.show {
        return list_show(args.ux, ui);
    }
    if args.add.len() == 2 {
        return list_add(&args.add[0], &args.add[1], args.ux, ui);
    }
    if args.add.is_empty() && args.ux {
        let (local, remote) = add_form_input(ui)?;
        return list_add(&local, &remote, args.ux, ui);
    }
    if args.add.len() == 1 {
        return Err(Error::Message(
            "Give both LOCAL_PATH and GITHUB_URL: gsync list --a <LOCAL_PATH> <GITHUB_URL>, or use 'gsync list --a -ux' to type them in a table."
                .to_string(),
        ));
    }
    Err(Error::Message(
        "Use 'gsync list --s' to show repositories, 'gsync list --a <LOCAL_PATH> <GITHUB_URL>' to add one, or 'gsync list --a -ux' to type them in a table."
            .to_string(),
    ))
}

/// Read the GitHub URL and the local path for `list --a -ux`.
/// In a terminal: editable two-field table. Without a terminal: two stdin lines (URL, then path).
fn add_form_input(ui: &Ui) -> Result<(String, String)> {
    if ui.can_prompt() {
        let initial = vec![String::new(), String::new()];
        let values = ui
            .edit_form(&["Repo github", "Repo locale"], &initial)?
            .ok_or_else(|| Error::Message("Cancelled".to_string()))?;
        let remote = values[0].trim().to_string();
        let local = values[1].trim().to_string();
        if remote.is_empty() || local.is_empty() {
            return Err(Error::Message(
                "Both fields are required: Repo github and Repo locale.".to_string(),
            ));
        }
        return Ok((local, remote));
    }
    let mut lines = String::new();
    std::io::Read::read_to_string(&mut std::io::stdin(), &mut lines)
        .map_err(|e| Error::Message(format!("Cannot read stdin: {}", e)))?;
    let mut it = lines.lines().map(|l| l.trim()).filter(|l| !l.is_empty());
    let remote = it.next().unwrap_or("").to_string();
    let local = it.next().unwrap_or("").to_string();
    if remote.is_empty() || local.is_empty() {
        return Err(Error::Message(
            "Provide two lines on stdin: GitHub URL first, local path second.".to_string(),
        ));
    }
    Ok((local, remote))
}

pub fn not_configured_message(cfg: &Config, name: &str) -> String {
    let known: Vec<String> = cfg.repos.keys().cloned().collect();
    if known.is_empty() {
        format!("No repository named '{}'. No repositories configured.", name)
    } else {
        format!(
            "No repository named '{}'. Configured: {}",
            name,
            known.join(", ")
        )
    }
}

fn short(hash: &str) -> String {
    hash.chars().take(7).collect()
}

fn list_show(ux: bool, ui: &Ui) -> Result<()> {
    let dir = config::config_dir()?;
    let cfg = config::load_config(&dir)?;
    let state = config::load_state(&dir)?;
    ui.header();

    if cfg.repos.is_empty() {
        ui.info("No repositories configured yet.");
        ui.detail("Add one with: gsync list --a <local_repo_path> <github_url>");
        if ui.json {
            ui.emit_json(&serde_json::json!({"ok": true, "repos": []}));
        }
        return Ok(());
    }

    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut json_rows: Vec<serde_json::Value> = Vec::new();
    for (name, repo) in &cfg.repos {
        let branch = git::current_branch(Path::new(&repo.path)).unwrap_or_else(|| "-".to_string());
        let last_sync = state
            .repos
            .get(name)
            .and_then(|s| s.last_sync_time.clone())
            .unwrap_or_else(|| "never".to_string());
        let mode = match repo.snapshot_mode {
            SnapshotMode::Global => "global",
            SnapshotMode::Nest => "nest",
        };
        let synced_commit = state
            .repos
            .get(name)
            .and_then(|s| s.last_success_commit.clone())
            .map(|h| short(&h))
            .unwrap_or_else(|| "-".to_string());
        rows.push(vec![
            name.clone(),
            repo.path.clone(),
            synced_commit.clone(),
            last_sync.clone(),
        ]);
        json_rows.push(serde_json::json!({
            "name": name,
            "path": repo.path,
            "remote": repo.remote,
            "mode": mode,
            "branch": branch,
            "synced_commit": synced_commit,
            "last_sync": last_sync,
        }));
    }

    if ux {
        let headers = ["REPO", "LOCAL PATH", "SYNCED COMMIT", "LAST SYNC"];
        for (i, row) in rows.iter().enumerate() {
            if i > 0 {
                ui.blank();
            }
            ui.box_table(Some(&headers), std::slice::from_ref(row));
        }
    } else if !ui.quiet && !ui.json {
        for row in &rows {
            println!(
                "  {}  {}  {}  {}",
                ui.cyan(&row[0]),
                row[1],
                row[2],
                ui.gray(&row[3])
            );
        }
    }
    ui.blank();
    let count = cfg.repos.len();
    ui.detail(&format!(
        "{} {}",
        count,
        if count == 1 { "repository" } else { "repositories" }
    ));
    if ui.json {
        ui.emit_json(&serde_json::json!({"ok": true, "repos": json_rows}));
    }
    Ok(())
}

fn list_add(local_arg: &str, remote_arg: &str, ux: bool, ui: &Ui) -> Result<()> {
    let dir = config::config_dir()?;
    let mut cfg = config::load_config(&dir)?;
    ui.header();

    // 1. Remote URL (HTTPS; SSH stays SSH on Linux)
    let (remote, changed) = auth::normalize_remote_url(remote_arg).map_err(Error::Message)?;
    if changed {
        ui.info(&format!("Using remote: {}", ui.cyan(&remote)));
    }

    // 2. Local repository
    let local = PathBuf::from(local_arg);
    if !local.is_dir() {
        return Err(Error::Message(format!(
            "Local path is not a folder: {}",
            local.display()
        )));
    }
    let top = git::toplevel(&local)
        .map_err(Error::Message)?
        .ok_or_else(|| Error::Message(format!("Not a Git repository: {}", local.display())))?;
    let name = top
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.is_empty())
        .ok_or_else(|| {
            Error::Message(format!(
                "Cannot get a repository name from {}",
                top.display()
            ))
        })?;

    if let Some(existing) = cfg.repos.get(&name) {
        return Err(Error::Message(format!(
            "Repository '{}' is already configured ({}).\nUse 'gsync remove {}' first to change it.",
            name, existing.path, name
        )));
    }
    if ux {
        ui.box_table(
            None,
            &[
                vec!["REMOTE".to_string(), remote.clone()],
                vec!["LOCAL".to_string(), top.display().to_string()],
            ],
        );
    } else {
        ui.ok(&format!("Repository: {}", ui.cyan_bold(&name)));
        ui.detail(&format!("Local: {}", top.display()));
        ui.detail(&format!("Remote: {}", remote));
    }

    // 3. GitHub access check before changing anything
    let interactive = ui.can_prompt();
    match auth::probe_remote(&remote, interactive) {
        Ok(()) => ui.ok(&format!("GitHub access: {}", ui.green("OK"))),
        Err(ProbeError::Auth(d)) => {
            return Err(Error::Message(format!(
                "GitHub authentication failed: {}\n{}\nNothing was changed.",
                auth::compact(&d),
                auth::login_guide(&remote)
            )));
        }
        Err(ProbeError::Network(d)) => {
            return Err(Error::Message(format!(
                "GitHub is not reachable (network): {}\nNothing was changed. Try again when the network is back.",
                auth::compact(&d)
            )));
        }
        Err(ProbeError::NotFound(d)) => {
            return Err(Error::Message(format!(
                "Repository not found or no access on GitHub: {}\nCheck the URL and your permissions.\nNothing was changed.",
                auth::compact(&d)
            )));
        }
        Err(ProbeError::Other(d)) => {
            return Err(Error::Message(format!(
                "GitHub check failed: {}\nNothing was changed.",
                auth::compact(&d)
            )));
        }
    }

    // 4. Remote origin: verify or set
    let current = git::remote_url(&top, "origin").map_err(Error::Message)?;
    match current {
        Some(ref old) if old == &remote => {
            ui.ok(&format!(
                "Remote origin: {} {}",
                ui.gray(&remote),
                ui.gray("(already set)")
            ));
        }
        Some(ref old) => {
            git::set_remote_url(&top, "origin", &remote).map_err(Error::Message)?;
            ui.warn(&format!("Origin changed from {} to {}", old, remote));
        }
        None => {
            git::set_remote_url(&top, "origin", &remote).map_err(Error::Message)?;
            ui.ok(&format!("Remote origin: {} {}", ui.gray(&remote), ui.gray("(added)")));
        }
    }

    // 5. First comparison: local vs remote
    let local_head = git::head_commit(&top);
    let remote_head = git::ls_remote_head(&remote, interactive);
    let aligned: Option<bool> = match (&local_head, &remote_head) {
        (Some(l), Some(r)) => {
            if l == r {
                ui.ok(&format!(
                    "Initial comparison: {} {}",
                    ui.green("aligned"),
                    ui.gray(&format!("at {}", short(l)))
                ));
                Some(true)
            } else {
                ui.info(&format!(
                    "Initial comparison: local at {}, remote at {}",
                    short(l),
                    short(r)
                ));
                ui.detail("The first 'gsync sync' will align local to remote after a snapshot.");
                Some(false)
            }
        }
        (None, Some(r)) => {
            ui.info(&format!(
                "Initial comparison: local has no commits yet, remote at {}",
                short(r)
            ));
            None
        }
        (Some(l), None) => {
            ui.info(&format!(
                "Initial comparison: local at {}, remote is empty",
                short(l)
            ));
            None
        }
        (None, None) => {
            ui.info("Initial comparison: local and remote are both empty");
            None
        }
    };

    // 6. Save config
    cfg.repos.insert(
        name.clone(),
        RepoConfig {
            path: top.display().to_string(),
            remote: remote.clone(),
            snapshot_mode: SnapshotMode::Global,
        },
    );
    config::save_config(&dir, &cfg)?;
    logging::log_event(
        &dir,
        "INFO",
        &format!("list --a: added '{}' ({}) path {}", name, remote, top.display()),
    );

    ui.blank();
    ui.ok(&format!("'{}' added to gsync", name));
    if ui.json {
        ui.emit_json(&serde_json::json!({
            "ok": true,
            "name": name,
            "path": top.display().to_string(),
            "remote": remote,
            "mode": "global",
            "aligned": aligned,
        }));
    }
    Ok(())
}

pub fn cmd_remove(name: &str, ui: &Ui) -> Result<()> {
    let dir = config::config_dir()?;
    let mut cfg = config::load_config(&dir)?;
    ui.header();

    let repo = cfg
        .repos
        .get(name)
        .cloned()
        .ok_or_else(|| Error::Message(not_configured_message(&cfg, name)))?;

    if ui.can_prompt() {
        let question = format!(
            "Remove '{}' from gsync? Local files and snapshots stay.",
            name
        );
        if !ui.confirm(&question, false)? {
            return Err(Error::Message("Cancelled".to_string()));
        }
    }

    cfg.repos.remove(name);
    config::save_config(&dir, &cfg)?;

    let mut state = config::load_state(&dir)?;
    if state.repos.remove(name).is_some() {
        config::save_state(&dir, &state)?;
    }

    logging::log_event(&dir, "INFO", &format!("remove: '{}' removed", name));

    ui.ok(&format!("'{}' removed from gsync", name));
    ui.detail(&format!("Local files kept at {}", repo.path));
    if repo.snapshot_mode == SnapshotMode::Nest {
        ui.detail(&format!("Snapshots in {} stay there.", NEST_DIR));
    }
    if ui.json {
        ui.emit_json(&serde_json::json!({
            "ok": true,
            "removed": name,
            "path": repo.path,
        }));
    }
    Ok(())
}

pub fn cmd_nest(name: &str, global: bool, ui: &Ui) -> Result<()> {
    let dir = config::config_dir()?;
    let mut cfg = config::load_config(&dir)?;
    ui.header();

    let repo = cfg
        .repos
        .get(name)
        .cloned()
        .ok_or_else(|| Error::Message(not_configured_message(&cfg, name)))?;
    let path = PathBuf::from(&repo.path);

    if global {
        if let Some(entry) = cfg.repos.get_mut(name) {
            entry.snapshot_mode = SnapshotMode::Global;
        }
        config::save_config(&dir, &cfg)?;
        logging::log_event(&dir, "INFO", &format!("nest --global: '{}'", name));

        ui.ok(&format!("Nest mode off for '{}'", name));
        ui.detail(&format!(
            "New snapshots go to the global folder: {}",
            cfg.snapshot_dir
        ));
        ui.detail(&format!(
            "Old snapshots in {} stay where they are.",
            NEST_DIR
        ));
        if ui.json {
            ui.emit_json(&serde_json::json!({
                "ok": true,
                "name": name,
                "mode": "global",
                "snapshot_dir": cfg.snapshot_dir,
            }));
        }
        return Ok(());
    }

    // Local repository must exist and have no tracked files in .gsync-snapshots/
    let top = git::toplevel(&path)
        .map_err(Error::Message)?
        .ok_or_else(|| {
            Error::Message(format!(
                "Local repository not found or not a Git repository: {}",
                repo.path
            ))
        })?;

    let tracked = git::tracked_files_under(&top, NEST_DIR).map_err(Error::Message)?;
    if !tracked.is_empty() {
        return Err(Error::Message(format!(
            "Repository '{}' already has {} tracked file(s) under {}/ (for example {}).\nMove or untrack them before enabling nest.",
            name,
            tracked.len(),
            NEST_DIR,
            tracked[0]
        )));
    }

    // Keep the folder out of git with the local exclude file (.git/info/exclude)
    let exclude = git::git_path_absolute(&top, "info/exclude").map_err(Error::Message)?;
    let exclude_updated = ensure_exclude_entry(&exclude, NEST_DIR)?;

    if let Some(entry) = cfg.repos.get_mut(name) {
        entry.snapshot_mode = SnapshotMode::Nest;
    }
    config::save_config(&dir, &cfg)?;
    logging::log_event(&dir, "INFO", &format!("nest: '{}' snapshots in {}", name, NEST_DIR));

    let snap_dir = top.join(NEST_DIR);
    ui.ok(&format!("Nest mode on for '{}'", name));
    ui.detail(&format!("Snapshots go to {}", snap_dir.display()));
    if exclude_updated {
        ui.detail(&format!(
            "Added {}/ to {}",
            NEST_DIR,
            exclude.display()
        ));
    } else {
        ui.detail(&format!(
            "{}/ is already ignored in {}",
            NEST_DIR,
            exclude.display()
        ));
    }
    if ui.json {
        ui.emit_json(&serde_json::json!({
            "ok": true,
            "name": name,
            "mode": "nest",
            "snapshots_dir": snap_dir.display().to_string(),
            "exclude_file": exclude.display().to_string(),
            "exclude_updated": exclude_updated,
        }));
    }
    Ok(())
}

/// Select one repository by name, or all repositories when `name` is None.
pub fn select_repos(cfg: &Config, name: Option<&str>) -> Result<Vec<(String, RepoConfig)>> {
    match name {
        Some(n) => {
            let repo = cfg
                .repos
                .get(n)
                .cloned()
                .ok_or_else(|| Error::Message(not_configured_message(cfg, n)))?;
            Ok(vec![(n.to_string(), repo)])
        }
        None => Ok(cfg
            .repos
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()),
    }
}

fn repo_root(path: &Path) -> PathBuf {
    git::toplevel(path)
        .ok()
        .flatten()
        .unwrap_or_else(|| path.to_path_buf())
}

fn alignment_label(top: Option<&Path>, local: Option<&str>, remote: Option<&str>) -> String {
    match (local, remote) {
        (None, None) => "empty (no commits)".to_string(),
        (None, Some(_)) => "behind (local has no commits)".to_string(),
        (Some(_), None) => "ahead (remote is empty)".to_string(),
        (Some(l), Some(r)) if l == r => "up to date".to_string(),
        (Some(l), Some(r)) => {
            let dir = match top {
                Some(d) => d,
                None => return "different".to_string(),
            };
            if !git::commit_exists(dir, r) {
                return "different (remote commits not downloaded yet)".to_string();
            }
            let behind = git::rev_list_count(dir, &format!("{}..{}", l, r)).unwrap_or(0);
            let ahead = git::rev_list_count(dir, &format!("{}..{}", r, l)).unwrap_or(0);
            if ahead > 0 && behind > 0 {
                format!("diverged ({} ahead, {} behind)", ahead, behind)
            } else if ahead > 0 {
                format!("ahead ({} local commit(s) not on remote)", ahead)
            } else if behind > 0 {
                format!("behind ({} remote commit(s) to download)", behind)
            } else {
                "different".to_string()
            }
        }
    }
}

fn colorize_state(ui: &Ui, label: &str) -> String {
    if label.starts_with("up to date") {
        ui.green(label)
    } else if label.starts_with("unknown") || label.starts_with("git error") {
        ui.red(label)
    } else if label.starts_with("behind")
        || label.starts_with("ahead")
        || label.starts_with("diverged")
        || label.starts_with("different")
    {
        ui.yellow(label)
    } else {
        label.to_string()
    }
}

fn snapshot_rows(snaps: &[snapshot::SnapshotEntry]) -> Vec<Vec<String>> {
    snaps
        .iter()
        .map(|s| {
            let created = s
                .meta
                .as_ref()
                .map(|m| m.created_at.clone())
                .unwrap_or_else(|| "-".to_string());
            let head = s
                .meta
                .as_ref()
                .and_then(|m| m.head.as_ref())
                .map(|h| short(h))
                .unwrap_or_else(|| "-".to_string());
            let branch = s
                .meta
                .as_ref()
                .and_then(|m| m.branch.clone())
                .unwrap_or_else(|| "-".to_string());
            let reason = s
                .meta
                .as_ref()
                .map(|m| m.reason.clone())
                .unwrap_or_else(|| "incomplete".to_string());
            vec![s.id.clone(), created, head, branch, reason]
        })
        .collect()
}

pub fn cmd_status(name: Option<&str>, ui: &Ui) -> Result<()> {
    let dir = config::config_dir()?;
    let cfg = config::load_config(&dir)?;
    let state = config::load_state(&dir)?;
    ui.header();

    let selected = select_repos(&cfg, name)?;
    if selected.is_empty() {
        ui.info("No repositories configured. Add one with: gsync list --a <local_repo_path> <github_url>");
        if ui.json {
            ui.emit_json(&serde_json::json!({"ok": true, "repos": []}));
        }
        return Ok(());
    }

    let interactive = ui.can_prompt();
    let mut json_rows: Vec<serde_json::Value> = Vec::new();

    for (repo_name, repo) in &selected {
        let path = PathBuf::from(&repo.path);
        let top = git::toplevel(&path).ok().flatten();
        let local_head = top.as_ref().and_then(|t| git::head_commit(t));
        let branch = top.as_ref().and_then(|t| git::current_branch(t));

        let mut modified = 0usize;
        let mut untracked = 0usize;
        if let Some(t) = &top {
            if let Ok(lines) = git::status_porcelain(t) {
                let mut set: BTreeSet<String> = BTreeSet::new();
                for line in &lines {
                    if line.starts_with("??") {
                        untracked += 1;
                    } else if let Some(p) = line.get(3..) {
                        set.insert(p.trim().to_string());
                    }
                }
                modified = set.len();
            }
        }

        let (remote_hash, remote_branch, remote_problem) =
            match auth::remote_head(&repo.remote, interactive) {
                Ok(r) => (r.hash, r.branch, None),
                Err(e) => (
                    None,
                    None,
                    Some(match e {
                        ProbeError::Auth(_) => "GitHub sign-in needed".to_string(),
                        ProbeError::Network(_) => "GitHub not reachable (network)".to_string(),
                        ProbeError::NotFound(_) => "repository not found or no access".to_string(),
                        ProbeError::Other(d) => format!("git error: {}", auth::compact(&d)),
                    }),
                ),
            };

        let state_label = match &remote_problem {
            Some(p) => format!("unknown ({})", p),
            None => alignment_label(top.as_deref(), local_head.as_deref(), remote_hash.as_deref()),
        };

        let root = top.clone().unwrap_or_else(|| path.clone());
        let base = snapshot::base_dir(&cfg, repo_name, repo, &root);
        let last_snapshot = snapshot::latest_snapshot(&base).or_else(|| {
            state
                .repos
                .get(repo_name)
                .and_then(|s| s.last_snapshot_id.clone())
        });
        let saved_commit = state
            .repos
            .get(repo_name)
            .and_then(|s| s.last_success_commit.clone());
        let last_sync = state
            .repos
            .get(repo_name)
            .and_then(|s| s.last_sync_time.clone());
        let last_error = state
            .repos
            .get(repo_name)
            .and_then(|s| s.last_error.clone());

        ui.info(&format!("Repository '{}'", repo_name));
        let remote_commit = match (&remote_hash, &remote_branch) {
            (Some(h), Some(b)) => format!("{} ({})", short(h), b),
            (Some(h), None) => short(h),
            _ => "-".to_string(),
        };
        let mut rows = vec![
            vec!["LOCAL PATH".to_string(), repo.path.clone()],
            vec!["REMOTE".to_string(), repo.remote.clone()],
            vec![
                "BRANCH".to_string(),
                branch.clone().unwrap_or_else(|| "-".to_string()),
            ],
            vec![
                "LOCAL COMMIT".to_string(),
                local_head
                    .as_deref()
                    .map(short)
                    .unwrap_or_else(|| "-".to_string()),
            ],
            vec![
                "SAVED COMMIT".to_string(),
                saved_commit
                    .as_deref()
                    .map(short)
                    .unwrap_or_else(|| "-".to_string()),
            ],
            vec!["REMOTE COMMIT".to_string(), remote_commit],
            vec!["STATE".to_string(), colorize_state(ui, &state_label)],
            vec![
                "CHANGES".to_string(),
                format!("{} modified, {} untracked", modified, untracked),
            ],
            vec![
                "LAST SNAPSHOT".to_string(),
                last_snapshot.clone().unwrap_or_else(|| "none".to_string()),
            ],
            vec![
                "LAST SYNC".to_string(),
                last_sync.clone().unwrap_or_else(|| "never".to_string()),
            ],
        ];
        if let Some(e) = &last_error {
            rows.push(vec!["LAST ERROR".to_string(), e.clone()]);
        }
        ui.box_table(None, &rows);
        ui.blank();

        json_rows.push(serde_json::json!({
            "name": repo_name,
            "path": repo.path,
            "remote": repo.remote,
            "branch": branch,
            "local_commit": local_head,
            "remote_commit": remote_hash,
            "remote_branch": remote_branch,
            "saved_commit": saved_commit,
            "state": state_label,
            "remote_problem": remote_problem,
            "modified": modified,
            "untracked": untracked,
            "last_snapshot": last_snapshot,
            "last_sync": last_sync,
            "last_error": last_error,
        }));
    }

    if ui.json {
        ui.emit_json(&serde_json::json!({"ok": true, "repos": json_rows}));
    }
    Ok(())
}

struct RestoreReport {
    safety_snapshot: Option<String>,
}

/// Replace the content of `target` with the snapshot `snapshot_id`.
/// The current state is saved first in a `pre-restore` snapshot.
fn perform_restore(
    name: &str,
    target: &Path,
    base: &Path,
    snapshot_id: &str,
    exclude: &[String],
) -> Result<RestoreReport> {
    let snap_dir = base.join(snapshot_id);
    if !snap_dir.is_dir() {
        return Err(Error::Message(format!(
            "Snapshot folder not found: {}",
            snap_dir.display()
        )));
    }

    // 1. Safety snapshot of the current state
    let mut safety_snapshot = None;
    if target.is_dir() {
        let has_content = std::fs::read_dir(target)
            .map(|mut rd| rd.next().is_some())
            .unwrap_or(false);
        if has_content {
            let head = git::head_commit(target);
            let branch = git::current_branch(target);
            let created = snapshot::create_snapshot(
                base,
                name,
                target,
                head.as_deref(),
                branch.as_deref(),
                "pre-restore",
                exclude,
            )?;
            safety_snapshot = Some(created.id);
        }
    } else {
        std::fs::create_dir_all(target)
            .map_err(|e| Error::Message(format!("Cannot create {}: {}", target.display(), e)))?;
    }

    // 2. Clear target, keeping the nest base when it lives inside target
    let keep = if base.starts_with(target) {
        Some(base)
    } else {
        None
    };
    snapshot::clear_dir(target, keep)
        .map_err(|e| Error::Message(format!("Cannot clear {}: {}", target.display(), e)))?;

    // 3. Copy snapshot files back (meta.json is skipped)
    snapshot::restore_files(&snap_dir, target)
        .map_err(|e| Error::Message(format!("Cannot copy snapshot files: {}", e)))?;

    Ok(RestoreReport { safety_snapshot })
}

pub fn cmd_restore(name: &str, snapshot_id: Option<&str>, ui: &Ui) -> Result<()> {
    let dir = config::config_dir()?;
    let cfg = config::load_config(&dir)?;
    ui.header();

    let repo = cfg
        .repos
        .get(name)
        .cloned()
        .ok_or_else(|| Error::Message(not_configured_message(&cfg, name)))?;
    let path = PathBuf::from(&repo.path);
    let target_is_git = git::toplevel(&path).ok().flatten().is_some();
    let target_has_files = path.is_dir()
        && std::fs::read_dir(&path)
            .map(|mut rd| rd.next().is_some())
            .unwrap_or(false);
    if target_has_files && !target_is_git {
        return Err(Error::Message(format!(
            "Refusing to restore into '{}': the folder exists but is not a Git repository.",
            repo.path
        )));
    }
    let top = repo_root(&path);
    let base = snapshot::base_dir(&cfg, name, &repo, &top);
    let snaps = snapshot::list_snapshots(&base);
    if snaps.is_empty() {
        return Err(Error::Message(format!(
            "No snapshots found for '{}' (looked in {}).",
            name,
            base.display()
        )));
    }

    let id: String = match snapshot_id {
        Some(requested) => {
            if !snaps.iter().any(|s| s.id == requested) {
                let ids: Vec<String> = snaps.iter().take(10).map(|s| s.id.clone()).collect();
                return Err(Error::Message(format!(
                    "Snapshot '{}' not found for '{}'.\nAvailable: {}",
                    requested,
                    name,
                    ids.join(", ")
                )));
            }
            requested.to_string()
        }
        None => {
            if !ui.can_prompt() {
                // Listing only
                let rows = snapshot_rows(&snaps);
                ui.box_table(
                    Some(&["SNAPSHOT ID", "CREATED", "COMMIT", "BRANCH", "REASON"]),
                    &rows,
                );
                ui.blank();
                ui.detail(&format!(
                    "{} snapshot(s). Restore one with: gsync restore {} <snapshot_id>",
                    snaps.len(),
                    name
                ));
                if ui.json {
                    let list: Vec<serde_json::Value> = snaps
                        .iter()
                        .map(|s| {
                            serde_json::json!({
                                "id": s.id,
                                "created_at": s.meta.as_ref().map(|m| m.created_at.clone()),
                                "head": s.meta.as_ref().and_then(|m| m.head.clone()),
                                "branch": s.meta.as_ref().and_then(|m| m.branch.clone()),
                                "reason": s.meta.as_ref().map(|m| m.reason.clone()),
                            })
                        })
                        .collect();
                    ui.emit_json(&serde_json::json!({"ok": true, "name": name, "snapshots": list}));
                }
                return Ok(());
            }
            let items: Vec<String> = snaps
                .iter()
                .map(|s| {
                    let created = s
                        .meta
                        .as_ref()
                        .map(|m| m.created_at.clone())
                        .unwrap_or_else(|| "-".to_string());
                    let reason = s
                        .meta
                        .as_ref()
                        .map(|m| m.reason.clone())
                        .unwrap_or_else(|| "incomplete".to_string());
                    format!("{}  {}  {}", s.id, created, reason)
                })
                .collect();
            let picked = ui.select(
                &format!("Choose a snapshot to restore for '{}'", name),
                &items,
                0,
            )?;
            match picked {
                Some(i) => snaps[i].id.clone(),
                None => return Err(Error::Message("Cancelled".to_string())),
            }
        }
    };

    if ui.can_prompt() {
        let question = format!(
            "Restore snapshot {} into '{}'? Current files are saved first in a safety snapshot.",
            id, name
        );
        if !ui.confirm(&question, false)? {
            return Err(Error::Message("Cancelled".to_string()));
        }
    }

    let report = perform_restore(name, &top, &base, &id, &cfg.snapshot_exclude)?;

    if repo.snapshot_mode == SnapshotMode::Nest {
        if let Ok(exclude) = git::git_path_absolute(&top, "info/exclude") {
            let _ = ensure_exclude_entry(&exclude, NEST_DIR);
        }
    }

    let mut st = config::load_state(&dir)?;
    if let Some(entry) = st.repos.get_mut(name) {
        entry.last_error = None;
    }
    if let Err(e) = config::save_state(&dir, &st) {
        logging::log_event(&dir, "ERROR", &format!("restore: cannot save state: {}", e));
    }

    logging::log_event(
        &dir,
        "INFO",
        &format!("restore: '{}' restored snapshot {}", name, id),
    );
    ui.ok(&format!("Snapshot {} restored into '{}'", id, name));
    if let Some(safety) = &report.safety_snapshot {
        ui.detail(&format!(
            "Previous state saved in snapshot {}. Undo with: gsync restore {} {}",
            safety, name, safety
        ));
    }
    if ui.json {
        ui.emit_json(&serde_json::json!({
            "ok": true,
            "name": name,
            "restored": id,
            "safety_snapshot": report.safety_snapshot,
        }));
    }
    Ok(())
}

pub fn cmd_clean(older_than: Option<u32>, yes: bool, ui: &Ui) -> Result<()> {
    let dir = config::config_dir()?;
    let cfg = config::load_config(&dir)?;
    ui.header();

    let cutoff: Option<String> = older_than.map(|d| logging::utc_days_ago(d as u64));
    let mut candidates: Vec<(String, snapshot::SnapshotEntry)> = Vec::new();
    for (name, repo) in &cfg.repos {
        let path = PathBuf::from(&repo.path);
        let top = repo_root(&path);
        let base = snapshot::base_dir(&cfg, name, repo, &top);
        for entry in snapshot::list_snapshots(&base) {
            let matches = match &cutoff {
                Some(cut) => match &entry.meta {
                    Some(meta) => meta.created_at.as_str() < cut.as_str(),
                    None => false,
                },
                None => entry.meta.is_none(),
            };
            if matches {
                candidates.push((name.clone(), entry));
            }
        }
    }

    if candidates.is_empty() {
        match older_than {
            Some(d) => ui.info(&format!("No snapshots older than {} day(s).", d)),
            None => ui.info("No broken snapshots found."),
        }
        ui.detail("Use 'gsync clean --older-than <DAYS>' to delete old snapshots.");
        if ui.json {
            ui.emit_json(&serde_json::json!({"ok": true, "removed": []}));
        }
        return Ok(());
    }

    let rows: Vec<Vec<String>> = candidates
        .iter()
        .map(|(name, e)| {
            vec![
                name.clone(),
                e.id.clone(),
                e.meta
                    .as_ref()
                    .map(|m| m.created_at.clone())
                    .unwrap_or_else(|| "-".to_string()),
                e.meta
                    .as_ref()
                    .map(|m| m.reason.clone())
                    .unwrap_or_else(|| "incomplete".to_string()),
            ]
        })
        .collect();
    ui.box_table(Some(&["REPO", "SNAPSHOT ID", "CREATED", "REASON"]), &rows);
    ui.blank();

    if !yes {
        if ui.can_prompt() {
            let question = format!(
                "Delete {} snapshot(s)? This cannot be undone.",
                candidates.len()
            );
            if !ui.confirm(&question, false)? {
                return Err(Error::Message("Cancelled".to_string()));
            }
        } else {
            return Err(Error::Message(
                "Confirmation needs a terminal. Run again with --yes to delete snapshots."
                    .to_string(),
            ));
        }
    }

    let mut removed: Vec<serde_json::Value> = Vec::new();
    let mut failed = 0usize;
    let mut cleared_state_ids: Vec<(String, String)> = Vec::new();
    for (name, entry) in &candidates {
        match std::fs::remove_dir_all(&entry.path) {
            Ok(()) => {
                removed.push(serde_json::json!({
                    "repo": name,
                    "id": entry.id,
                    "path": entry.path.display().to_string(),
                }));
                cleared_state_ids.push((name.clone(), entry.id.clone()));
                ui.ok(&format!("Deleted snapshot {} of '{}'", entry.id, name));
                logging::log_event(
                    &dir,
                    "INFO",
                    &format!("clean: deleted {} ({})", entry.path.display(), entry.id),
                );
            }
            Err(e) => {
                failed += 1;
                ui.fail(&format!("Cannot delete {}: {}", entry.path.display(), e));
                logging::log_event(
                    &dir,
                    "ERROR",
                    &format!("clean: cannot delete {}: {}", entry.path.display(), e),
                );
            }
        }
    }

    if !cleared_state_ids.is_empty() {
        if let Ok(mut st) = config::load_state(&dir) {
            let mut changed = false;
            for (name, id) in &cleared_state_ids {
                if let Some(entry) = st.repos.get_mut(name) {
                    if entry.last_snapshot_id.as_deref() == Some(id.as_str()) {
                        entry.last_snapshot_id = None;
                        changed = true;
                    }
                }
            }
            if changed {
                let _ = config::save_state(&dir, &st);
            }
        }
    }

    ui.blank();
    if failed == 0 {
        ui.ok(&format!("Clean complete: deleted {} snapshot(s).", removed.len()));
    } else {
        ui.warn(&format!(
            "Clean complete with errors: {} deleted, {} failed.",
            removed.len(),
            failed
        ));
    }
    if ui.json {
        ui.emit_json(&serde_json::json!({"ok": failed == 0, "removed": removed}));
    }
    if failed == 0 {
        Ok(())
    } else {
        Err(Error::Message(format!(
            "{} snapshot folder(s) could not be deleted.",
            failed
        )))
    }
}

/// Add `.gsync-snapshots/` to an exclude file when missing. Returns true if the file changed.
fn ensure_exclude_entry(file: &Path, dir_name: &str) -> Result<bool> {
    let existing = match std::fs::read_to_string(file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => {
            return Err(Error::Message(format!(
                "Cannot read {}: {}",
                file.display(),
                e
            )))
        }
    };

    let present = existing.lines().map(|l| l.trim()).any(|l| {
        let clean = l.trim_start_matches('/').trim_end_matches('/');
        clean == dir_name
    });
    if present {
        return Ok(false);
    }

    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(|e| {
            Error::Message(format!("Cannot create {}: {}", parent.display(), e))
        })?;
    }
    let mut content = existing;
    if !content.is_empty() && !content.ends_with('\n') {
        content.push('\n');
    }
    content.push_str(dir_name);
    content.push_str("/\n");
    std::fs::write(file, content)
        .map_err(|e| Error::Message(format!("Cannot write {}: {}", file.display(), e)))?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "gsync-cmd-test-{}-{}-{}",
            tag,
            std::process::id(),
            nanos
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn short_hash_takes_seven_chars() {
        assert_eq!(short("0123456789abcdef"), "0123456");
        assert_eq!(short("abc"), "abc");
    }

    #[test]
    fn exclude_entry_is_added_once() {
        let dir = temp_dir("exclude");
        let file = dir.join("info").join("exclude");

        assert!(ensure_exclude_entry(&file, NEST_DIR).unwrap());
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            ".gsync-snapshots/\n"
        );
        assert!(!ensure_exclude_entry(&file, NEST_DIR).unwrap());

        std::fs::write(&file, "# comment\n.gsync-snapshots").unwrap();
        assert!(!ensure_exclude_entry(&file, NEST_DIR).unwrap());

        std::fs::write(&file, "/.gsync-snapshots/").unwrap();
        assert!(!ensure_exclude_entry(&file, NEST_DIR).unwrap());

        std::fs::write(&file, "*.log").unwrap();
        assert!(ensure_exclude_entry(&file, NEST_DIR).unwrap());
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "*.log\n.gsync-snapshots/\n"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn restore_replaces_repo_and_saves_safety_snapshot() {
        let dir = temp_dir("restore");
        let cfg = Config {
            snapshot_dir: dir.join("snaps").to_string_lossy().into_owned(),
            ..Config::default()
        };
        let repo_path = dir.join("repo");
        std::fs::create_dir_all(&repo_path).unwrap();
        std::fs::write(repo_path.join("a.txt"), "old\n").unwrap();
        std::fs::write(repo_path.join("only_old.txt"), "x\n").unwrap();
        let repo = RepoConfig {
            path: repo_path.to_string_lossy().into_owned(),
            remote: "https://github.com/x/y.git".to_string(),
            snapshot_mode: SnapshotMode::Global,
        };
        let base = snapshot::base_dir(&cfg, "repo", &repo, &repo_path);
        let created = snapshot::create_snapshot(
            &base,
            "repo",
            &repo_path,
            None,
            None,
            "pre-sync",
            &[],
        )
        .unwrap();

        std::fs::write(repo_path.join("a.txt"), "new\n").unwrap();
        std::fs::remove_file(repo_path.join("only_old.txt")).unwrap();
        std::fs::write(repo_path.join("added.txt"), "added\n").unwrap();

        let report = perform_restore("repo", &repo_path, &base, &created.id, &[]).unwrap();
        assert_eq!(std::fs::read_to_string(repo_path.join("a.txt")).unwrap(), "old\n");
        assert_eq!(std::fs::read_to_string(repo_path.join("only_old.txt")).unwrap(), "x\n");
        assert!(!repo_path.join("added.txt").exists());
        assert!(!repo_path.join(snapshot::META_FILE).exists());

        let safety = report.safety_snapshot.unwrap();
        assert_eq!(std::fs::read_to_string(base.join(&safety).join("a.txt")).unwrap(), "new\n");
        assert_eq!(std::fs::read_to_string(base.join(&safety).join("added.txt")).unwrap(), "added\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn git_helpers_on_temp_repo() {
        let dir = temp_dir("repo");
        let init = git::run_git(&["init", "-q", dir.to_str().unwrap()], false).unwrap();
        assert!(init.success);

        let top = git::toplevel(&dir).unwrap().unwrap();
        assert_eq!(top.file_name().unwrap(), dir.file_name().unwrap());
        assert!(git::tracked_files_under(&dir, NEST_DIR).unwrap().is_empty());
        assert!(git::remote_url(&dir, "origin").unwrap().is_none());

        std::fs::create_dir_all(dir.join(NEST_DIR)).unwrap();
        std::fs::write(dir.join(NEST_DIR).join("keep.txt"), "x").unwrap();
        let add = git::run_git_in(Some(&dir), &["add", ".gsync-snapshots/keep.txt"], false).unwrap();
        assert!(add.success);
        let tracked = git::tracked_files_under(&dir, NEST_DIR).unwrap();
        assert_eq!(tracked.len(), 1);
        assert!(tracked[0].ends_with("keep.txt"));

        let exclude = git::git_path_absolute(&dir, "info/exclude").unwrap();
        let text = exclude.display().to_string().replace('\\', "/");
        assert!(text.ends_with("info/exclude"), "got {}", text);
        assert!(ensure_exclude_entry(&exclude, NEST_DIR).unwrap());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
