use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use crate::auth::{self, ProbeError};
use crate::commands;
use crate::config::{self, Config, RepoConfig};
use crate::git;
use crate::logging;
use crate::snapshot;
use crate::ui::Ui;
use crate::Result;

#[derive(Debug)]
enum Outcome {
    UpToDate {
        head: String,
    },
    EmptyRemote,
    Synced {
        head: String,
        snapshot_id: String,
        snapshot_path: PathBuf,
        discarded_files: usize,
        discarded_commits: u32,
        untracked_left: usize,
    },
    Failed {
        network: bool,
        message: String,
    },
}

impl Outcome {
    fn failed(message: String) -> Outcome {
        Outcome::Failed {
            network: false,
            message,
        }
    }
}

fn short(hash: &str) -> String {
    hash.chars().take(7).collect()
}

fn snapshot_base(cfg: &Config, name: &str, repo: &RepoConfig, top: &Path) -> PathBuf {
    snapshot::base_dir(cfg, name, repo, top)
}

fn probe_to_outcome(err: ProbeError, remote: &str) -> Outcome {
    match err {
        ProbeError::Network(d) => Outcome::Failed {
            network: true,
            message: format!("GitHub not reachable (network): {}", auth::compact(&d)),
        },
        ProbeError::Auth(d) => Outcome::failed(format!(
            "GitHub authentication failed: {}\n{}",
            auth::compact(&d),
            auth::login_guide(remote)
        )),
        ProbeError::NotFound(d) => Outcome::failed(format!(
            "Repository not found or no access on GitHub: {}",
            auth::compact(&d)
        )),
        ProbeError::Other(d) => Outcome::failed(format!(
            "GitHub check failed: {}",
            auth::compact(&d)
        )),
    }
}

/// Run a network operation and retry when the failure is a network error.
/// `network_retries` is the total number of attempts (minimum 1).
fn with_network_retries<T>(
    dir: &Path,
    cfg: &Config,
    ui: &Ui,
    label: &str,
    mut op: impl FnMut() -> std::result::Result<T, ProbeError>,
) -> std::result::Result<T, ProbeError> {
    let attempts = cfg.network_retries.max(1);
    let mut last: Option<ProbeError> = None;

    for attempt in 1..=attempts {
        match ui.with_spinner(&format!("{} ...", label), &mut op) {
            Ok(value) => return Ok(value),
            Err(ProbeError::Network(detail)) => {
                logging::log_event(
                    dir,
                    "WARN",
                    &format!(
                        "sync: {} network error (attempt {}/{}): {}",
                        label,
                        attempt,
                        attempts,
                        auth::compact(&detail)
                    ),
                );
                if attempt < attempts {
                    ui.info(&format!(
                        "Network not ready (attempt {}/{}), retry in {}s...",
                        attempt, attempts, cfg.network_retry_delay_seconds
                    ));
                    if cfg.network_retry_delay_seconds > 0 {
                        std::thread::sleep(Duration::from_secs(cfg.network_retry_delay_seconds));
                    }
                }
                last = Some(ProbeError::Network(detail));
            }
            Err(e) => return Err(e),
        }
    }

    Err(last.unwrap_or_else(|| ProbeError::Network("network error".to_string())))
}

fn fetch_remote(
    top: &Path,
    repo: &RepoConfig,
    branch: Option<&str>,
    interactive: bool,
) -> std::result::Result<(), ProbeError> {
    let args: Vec<&str> = match branch {
        Some(b) => vec!["fetch", "--quiet", &repo.remote, b],
        None => vec!["fetch", "--quiet", &repo.remote],
    };
    let out = git::run_git_in(Some(top), &args, interactive).map_err(ProbeError::Other)?;
    if out.success {
        return Ok(());
    }
    let detail = auth::compact(&out.stderr);
    Err(match auth::classify_git_error(&out.stderr) {
        auth::ErrorKind::Auth => ProbeError::Auth(detail),
        auth::ErrorKind::Network => ProbeError::Network(detail),
        auth::ErrorKind::NotFound => ProbeError::NotFound(detail),
        auth::ErrorKind::Other => ProbeError::Other(detail),
    })
}

fn sync_repo(
    dir: &Path,
    cfg: &Config,
    name: &str,
    repo: &RepoConfig,
    auto: bool,
    ui: &Ui,
) -> Outcome {
    let path = PathBuf::from(&repo.path);
    let top = match git::toplevel(&path) {
        Ok(Some(t)) => t,
        Ok(None) => {
            return Outcome::failed(format!(
                "Local repository not found or not a Git repository: {}",
                repo.path
            ))
        }
        Err(e) => return Outcome::failed(e),
    };
    let interactive = !auto && ui.can_prompt();

    // 1. Remote HEAD on GitHub (retry on network errors)
    let label = format!("Checking {} on GitHub", name);
    let remote = match with_network_retries(dir, cfg, ui, &label, || {
        auth::remote_head(&repo.remote, interactive)
    }) {
        Ok(r) => r,
        Err(e) => return probe_to_outcome(e, &repo.remote),
    };
    let remote_hash = match remote.hash.clone() {
        Some(h) => h,
        None => return Outcome::EmptyRemote,
    };

    // 2. Local state
    let status = match git::status_porcelain(&top) {
        Ok(s) => s,
        Err(e) => return Outcome::failed(e),
    };
    let mut modified_paths: BTreeSet<String> = BTreeSet::new();
    let mut untracked_left = 0usize;
    for line in &status {
        if line.starts_with("??") {
            untracked_left += 1;
        } else if let Some(p) = line.get(3..) {
            modified_paths.insert(p.trim().to_string());
        }
    }
    let tracked_dirty = modified_paths.len();
    let local_head = git::head_commit(&top);

    if local_head.as_deref() == Some(remote_hash.as_str()) && tracked_dirty == 0 {
        return Outcome::UpToDate { head: remote_hash };
    }

    // 3. Fetch the remote commit (changes only .git refs, never the working tree)
    let label = format!("Fetching {} from GitHub", name);
    let branch = remote.branch.clone();
    if let Err(e) = with_network_retries(dir, cfg, ui, &label, || {
        fetch_remote(&top, repo, branch.as_deref(), interactive)
    }) {
        return probe_to_outcome(e, &repo.remote);
    }

    // 4. What will be discarded
    let target = if branch.is_some() {
        "FETCH_HEAD".to_string()
    } else {
        remote_hash.clone()
    };
    let discarded_commits = match local_head {
        Some(_) => git::rev_list_count(&top, &format!("{}..HEAD", target)).unwrap_or(0),
        None => 0,
    };

    // 5. Snapshot before touching the working tree (with progress bar in interactive TTY)
    let base = snapshot_base(cfg, name, repo, &top);
    let branch_now = git::current_branch(&top);
    let show_progress = ui.color && !ui.quiet && !ui.json;
    let commit_short = short(&remote_hash);
    let mut frame_started = false;
    let created = match snapshot::create_snapshot_with_progress(
        &base,
        name,
        &top,
        local_head.as_deref(),
        branch_now.as_deref(),
        "pre-sync",
        &cfg.snapshot_exclude,
        |done, total| {
            if show_progress {
                ui.sync_progress_frame(name, &commit_short, done, total, frame_started);
                frame_started = true;
            }
        },
    ) {
        Ok(c) => c,
        Err(e) => return Outcome::failed(format!("Cannot create snapshot: {}", e)),
    };

    // 6. Align working tree to the remote commit
    let reset = match git::run_git_in(Some(&top), &["reset", "--hard", "--quiet", &target], false) {
        Ok(o) => o,
        Err(e) => {
            return Outcome::failed(format!(
                "Snapshot saved as {} at {}.\ngit reset failed: {}",
                created.id,
                created.path.display(),
                e
            ))
        }
    };
    if !reset.success {
        return Outcome::failed(format!(
            "Snapshot saved as {} at {}.\ngit reset --hard failed: {}",
            created.id,
            created.path.display(),
            auth::compact(&reset.stderr)
        ));
    }

    let new_head = git::head_commit(&top).unwrap_or_default();
    if new_head != remote_hash {
        return Outcome::failed(format!(
            "Snapshot saved as {} at {}.\nAfter reset HEAD is {} but remote is {}.",
            created.id,
            created.path.display(),
            short(&new_head),
            short(&remote_hash)
        ));
    }

    Outcome::Synced {
        head: remote_hash,
        snapshot_id: created.id,
        snapshot_path: created.path,
        discarded_files: tracked_dirty,
        discarded_commits,
        untracked_left,
    }
}

fn record_state(dir: &Path, name: &str, update: impl FnOnce(&mut config::RepoState)) {
    match config::load_state(dir) {
        Ok(mut state) => {
            let entry = state.repos.entry(name.to_string()).or_default();
            update(entry);
            if let Err(e) = config::save_state(dir, &state) {
                logging::log_event(dir, "ERROR", &format!("sync: cannot save state: {}", e));
            }
        }
        Err(e) => logging::log_event(dir, "ERROR", &format!("sync: cannot load state: {}", e)),
    }
}

pub fn cmd_sync(name: Option<&str>, auto_flag: bool, ui: &Ui) -> Result<ExitCode> {
    let dir = config::config_dir()?;
    let cfg = config::load_config(&dir)?;

    // Automatic mode: --auto flag or no terminal. Silent, waits, retries, exit 0 on network errors.
    let auto = auto_flag || !ui.prompts_enabled();
    let ui_eff = Ui {
        color: ui.color && !auto,
        quiet: ui.quiet || (auto && !ui.json),
        json: ui.json,
    };

    let selected = commands::select_repos(&cfg, name)?;

    ui_eff.header();
    if selected.is_empty() {
        ui_eff.info("No repositories configured. Add one with: gsync list --a <local_repo_path> <github_url>");
        if ui.json {
            ui.emit_json(&serde_json::json!({"ok": true, "repos": [], "auto": auto}));
        }
        return Ok(ExitCode::SUCCESS);
    }

    if auto && cfg.startup_delay_seconds > 0 {
        logging::log_event(
            &dir,
            "INFO",
            &format!(
                "sync: startup delay {}s, waiting for network hardware",
                cfg.startup_delay_seconds
            ),
        );
        std::thread::sleep(Duration::from_secs(cfg.startup_delay_seconds));
    }
    logging::log_event(
        &dir,
        "INFO",
        &format!("sync: started (auto={}, repos={})", auto, selected.len()),
    );

    let mut synced = 0usize;
    let mut up_to_date = 0usize;
    let mut failed = 0usize;
    let mut non_network_failure = false;
    let mut json_repos: Vec<serde_json::Value> = Vec::new();

    for (repo_name, repo) in &selected {
        ui_eff.info(&format!("Syncing '{}'...", repo_name));
        let outcome = sync_repo(&dir, &cfg, repo_name, repo, auto, &ui_eff);
        let now = logging::timestamp_utc();

        match &outcome {
            Outcome::UpToDate { head } => {
                up_to_date += 1;
                record_state(&dir, repo_name, |s| {
                    s.last_success_commit = Some(head.clone());
                    s.last_sync_time = Some(now.clone());
                    s.last_error = None;
                });
                ui_eff.ok(&format!(
                    "'{}': already up to date ({})",
                    repo_name,
                    short(head)
                ));
                logging::log_event(
                    &dir,
                    "INFO",
                    &format!("sync: '{}': up to date at {}", repo_name, short(head)),
                );
                json_repos.push(serde_json::json!({
                    "name": repo_name,
                    "status": "up_to_date",
                    "head": head,
                }));
            }
            Outcome::EmptyRemote => {
                up_to_date += 1;
                record_state(&dir, repo_name, |s| {
                    s.last_sync_time = Some(now.clone());
                    s.last_error = None;
                });
                ui_eff.info(&format!(
                    "'{}': remote is empty, nothing to align",
                    repo_name
                ));
                logging::log_event(
                    &dir,
                    "INFO",
                    &format!("sync: '{}': remote is empty", repo_name),
                );
                json_repos.push(serde_json::json!({
                    "name": repo_name,
                    "status": "empty_remote",
                }));
            }
            Outcome::Synced {
                head,
                snapshot_id,
                snapshot_path,
                discarded_files,
                discarded_commits,
                untracked_left,
            } => {
                synced += 1;
                record_state(&dir, repo_name, |s| {
                    s.last_success_commit = Some(head.clone());
                    s.last_snapshot_id = Some(snapshot_id.clone());
                    s.last_sync_time = Some(now.clone());
                    s.last_error = None;
                });

                if *discarded_files > 0 || *discarded_commits > 0 {
                    let mut parts: Vec<String> = Vec::new();
                    if *discarded_files > 0 {
                        parts.push(format!("{} modified file(s)", discarded_files));
                    }
                    if *discarded_commits > 0 {
                        parts.push(format!("{} local commit(s) not on remote", discarded_commits));
                    }
                    let text = parts.join(" and ");
                    ui_eff.warn(&format!(
                        "'{}': discarded local work: {}",
                        repo_name, text
                    ));
                    ui_eff.detail(&format!(
                        "Saved first in snapshot {}. Restore with: gsync restore {} {}",
                        snapshot_id, repo_name, snapshot_id
                    ));
                    logging::log_event(
                        &dir,
                        "WARN",
                        &format!(
                            "sync: '{}': discarded {} (snapshot {})",
                            repo_name, text, snapshot_id
                        ),
                    );
                }
                if *untracked_left > 0 {
                    ui_eff.detail(&format!(
                        "{} untracked file(s) left in place (not touched).",
                        untracked_left
                    ));
                }
                ui_eff.ok(&format!(
                    "'{}': aligned to {} (snapshot {})",
                    repo_name,
                    short(head),
                    snapshot_id
                ));
                logging::log_event(
                    &dir,
                    "INFO",
                    &format!(
                        "sync: '{}': snapshot {} then aligned to {} at {}",
                        repo_name,
                        snapshot_id,
                        short(head),
                        snapshot_path.display()
                    ),
                );
                json_repos.push(serde_json::json!({
                    "name": repo_name,
                    "status": "synced",
                    "head": head,
                    "snapshot_id": snapshot_id,
                    "discarded_files": discarded_files,
                    "discarded_commits": discarded_commits,
                }));
            }
            Outcome::Failed { network, message } => {
                failed += 1;
                if !*network {
                    non_network_failure = true;
                }
                record_state(&dir, repo_name, |s| {
                    s.last_error = Some(auth::compact(message));
                });
                ui_eff.fail(&format!("'{}': {}", repo_name, message));
                logging::log_event(
                    &dir,
                    "ERROR",
                    &format!("sync: '{}': failed: {}", repo_name, auth::compact(message)),
                );
                json_repos.push(serde_json::json!({
                    "name": repo_name,
                    "status": "failed",
                    "network": network,
                    "error": message,
                }));
            }
        }
    }

    ui_eff.blank();
    let summary = format!(
        "{} synced, {} up to date, {} failed",
        synced, up_to_date, failed
    );
    if failed == 0 {
        ui_eff.ok(&format!("Sync complete: {}", summary));
    } else {
        ui_eff.warn(&format!("Sync complete with errors: {}", summary));
    }
    logging::log_event(&dir, "INFO", &format!("sync: finished ({})", summary));

    if cfg.notifications && !ui.json {
        let title = format!("gsync v{}", env!("CARGO_PKG_VERSION"));
        let body = if failed == 0 {
            format!("Sync complete: {}", summary)
        } else {
            format!("Sync with errors: {}", summary)
        };
        crate::notify::toast(&title, &body);
    }

    let ok_exit = failed == 0 || (auto && !non_network_failure);
    if ui.json {
        ui.emit_json(&serde_json::json!({
            "ok": ok_exit,
            "auto": auto,
            "repos": json_repos,
        }));
    }

    if ok_exit {
        Ok(ExitCode::SUCCESS)
    } else {
        Ok(ExitCode::from(1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::SnapshotMode;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "gsync-sync-test-{}-{}-{}",
            tag,
            std::process::id(),
            nanos
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn git_ok(dir: &Path, args: &[&str]) {
        let out = git::run_git_in(Some(dir), args, false).unwrap();
        assert!(out.success, "git {:?} failed: {}", args, out.stderr);
    }

    fn commit(dir: &Path, msg: &str, file: &str, content: &str) {
        fs::write(dir.join(file), content).unwrap();
        git_ok(dir, &["add", file]);
        git_ok(
            dir,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.com",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-q",
                "-m",
                msg,
            ],
        );
    }

    #[test]
    fn network_retries_until_success() {
        let dir = temp_dir("retry");
        let cfg = Config {
            network_retries: 3,
            network_retry_delay_seconds: 0,
            ..Config::default()
        };
        let ui = Ui {
            color: false,
            quiet: true,
            json: false,
        };
        let calls = std::cell::Cell::new(0u32);
        let res: std::result::Result<u32, ProbeError> =
            with_network_retries(&dir, &cfg, &ui, "test", || {
                calls.set(calls.get() + 1);
                if calls.get() < 3 {
                    Err(ProbeError::Network("offline".to_string()))
                } else {
                    Ok(7)
                }
            });
        assert_eq!(res.unwrap(), 7);
        assert_eq!(calls.get(), 3);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sync_snapshots_then_aligns_and_discards_local_work() {
        let dir = temp_dir("e2e");
        let seed = dir.join("seed");
        fs::create_dir_all(&seed).unwrap();
        git_ok(&seed, &["init", "-q"]);
        commit(&seed, "one", "a.txt", "one\n");
        let branch = git::current_branch(&seed).unwrap();

        git_ok(
            &dir,
            &[
                "clone",
                "-q",
                "--bare",
                seed.to_str().unwrap(),
                "remote.git",
            ],
        );
        git_ok(
            &dir,
            &["clone", "-q", "remote.git", "local"],
        );
        git_ok(
            &dir,
            &["clone", "-q", "remote.git", "clone2"],
        );

        let local = dir.join("local");
        let clone2 = dir.join("clone2");
        let remote = dir.join("remote.git");

        // New commit on the remote
        commit(&clone2, "two", "a.txt", "two\n");
        git_ok(&clone2, &["push", "-q", "origin", &branch]);

        // Local work: uncommitted change + untracked file
        fs::write(local.join("a.txt"), "local change\n").unwrap();
        fs::write(local.join("b.txt"), "untracked\n").unwrap();

        let cfg = Config {
            snapshot_dir: dir.join("snaps").to_string_lossy().into_owned(),
            startup_delay_seconds: 0,
            network_retries: 1,
            network_retry_delay_seconds: 0,
            ..Config::default()
        };
        let repo = RepoConfig {
            path: local.to_string_lossy().into_owned(),
            remote: remote.to_string_lossy().into_owned(),
            snapshot_mode: SnapshotMode::Global,
        };
        let ui = Ui {
            color: false,
            quiet: true,
            json: false,
        };

        let outcome = sync_repo(&dir, &cfg, "local", &repo, true, &ui);
        match outcome {
            Outcome::Synced {
                head,
                snapshot_id,
                snapshot_path,
                discarded_files,
                discarded_commits,
                untracked_left,
            } => {
                assert_eq!(discarded_files, 1);
                assert_eq!(discarded_commits, 0);
                assert_eq!(untracked_left, 1);
                assert_eq!(head.len(), 40);
                assert!(!snapshot_id.is_empty());
                assert_eq!(
                    fs::read_to_string(local.join("a.txt")).unwrap().trim(),
                    "two"
                );
                assert!(local.join("b.txt").exists());
                assert_eq!(
                    fs::read_to_string(snapshot_path.join("a.txt"))
                        .unwrap()
                        .trim(),
                    "local change"
                );
                assert!(snapshot_path.join(snapshot::META_FILE).is_file());
                assert!(snapshot_path.join("b.txt").is_file());
                assert!(snapshot_path.join(".git").is_dir());
            }
            other => panic!("unexpected outcome: {:?}", other),
        }

        // Second run: nothing to do
        let again = sync_repo(&dir, &cfg, "local", &repo, true, &ui);
        match again {
            Outcome::UpToDate { .. } => {}
            other => panic!("unexpected second outcome: {:?}", other),
        }

        let _ = fs::remove_dir_all(&dir);
    }
}
