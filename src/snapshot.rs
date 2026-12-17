use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::{Config, RepoConfig, SnapshotMode};
use crate::logging;
use crate::{Error, Result};

pub const META_FILE: &str = "meta.json";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SnapshotMeta {
    pub id: String,
    pub repo: String,
    pub created_at: String,
    pub head: Option<String>,
    pub branch: Option<String>,
    pub reason: String,
}

#[derive(Debug, Clone)]
pub struct SnapshotCreated {
    pub id: String,
    pub path: PathBuf,
}

/// New unique snapshot id: UTC `YYYYMMDD-HHMMSS`, with `-2`, `-3`... when already used.
pub fn next_snapshot_id(base: &Path) -> String {
    let stamp = logging::timestamp_compact_utc();
    let mut id = stamp.clone();
    let mut n = 1u32;
    while base.join(&id).exists() {
        n += 1;
        id = format!("{}-{}", stamp, n);
    }
    id
}

/// Create a full copy of `source` in `<base>/<id>/`, with a `meta.json` file.
///
/// When `base` is inside `source` (nest mode), the snapshot base folder itself is skipped.
/// `exclude` lists file/folder names to skip (for example `target`, `node_modules`).
pub fn create_snapshot(
    base: &Path,
    repo_name: &str,
    source: &Path,
    head: Option<&str>,
    branch: Option<&str>,
    reason: &str,
    exclude: &[String],
) -> Result<SnapshotCreated> {
    create_snapshot_with_progress(
        base,
        repo_name,
        source,
        head,
        branch,
        reason,
        exclude,
        |_, _| {},
    )
}

/// Same as `create_snapshot`, with a progress callback `(copied_files, total_files)`.
/// The callback starts with `(0, total)` and ends with `(total, total)`.
pub fn create_snapshot_with_progress(
    base: &Path,
    repo_name: &str,
    source: &Path,
    head: Option<&str>,
    branch: Option<&str>,
    reason: &str,
    exclude: &[String],
    mut progress: impl FnMut(u64, u64),
) -> Result<SnapshotCreated> {
    fs::create_dir_all(base).map_err(|e| {
        Error::Message(format!(
            "Cannot create snapshot folder {}: {}",
            base.display(),
            e
        ))
    })?;
    let id = next_snapshot_id(base);
    let dir = base.join(&id);
    fs::create_dir(&dir).map_err(|e| {
        Error::Message(format!("Cannot create snapshot {}: {}", dir.display(), e))
    })?;

    let total = count_files(source, Some(base), exclude).unwrap_or(0);
    progress(0, total);
    let mut copied = 0u64;
    let step = (total / 100).max(1);
    let copied_result = copy_dir_progress(
        source,
        &dir,
        Some(base),
        exclude,
        &mut copied,
        total,
        step,
        &mut progress,
    );
    if let Err(e) = copied_result {
        let _ = fs::remove_dir_all(&dir);
        return Err(Error::Message(format!(
            "Snapshot copy failed ({}): {}",
            source.display(),
            e
        )));
    }
    progress(total, total);

    let meta = SnapshotMeta {
        id: id.clone(),
        repo: repo_name.to_string(),
        created_at: logging::timestamp_utc(),
        head: head.map(|s| s.to_string()),
        branch: branch.map(|s| s.to_string()),
        reason: reason.to_string(),
    };
    let meta_text = serde_json::to_string_pretty(&meta)
        .map_err(|e| Error::Message(format!("Cannot serialize snapshot metadata: {}", e)))?;
    fs::write(dir.join(META_FILE), format!("{}\n", meta_text)).map_err(|e| {
        let _ = fs::remove_dir_all(&dir);
        Error::Message(format!("Cannot write snapshot metadata: {}", e))
    })?;

    Ok(SnapshotCreated { id, path: dir })
}

/// True if the file/folder name matches one of the exclude names (case-insensitive).
fn is_excluded(path: &Path, exclude: &[String]) -> bool {
    let name = match path.file_name() {
        Some(n) => n.to_string_lossy().to_lowercase(),
        None => return false,
    };
    exclude.iter().any(|pattern| {
        let p = pattern
            .trim()
            .trim_end_matches(['/', '\\'])
            .to_lowercase();
        !p.is_empty() && p == name
    })
}

fn count_files(src: &Path, skip: Option<&Path>, exclude: &[String]) -> io::Result<u64> {
    let mut count = 0u64;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let path = entry.path();
        if let Some(s) = skip {
            if path == s {
                continue;
            }
        }
        if is_excluded(&path, exclude) {
            continue;
        }
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            count += count_files(&path, skip, exclude)?;
        } else if file_type.is_file() {
            count += 1;
        }
    }
    Ok(count)
}

#[allow(clippy::too_many_arguments)]
fn copy_dir_progress(
    src: &Path,
    dst: &Path,
    skip: Option<&Path>,
    exclude: &[String],
    copied: &mut u64,
    total: u64,
    step: u64,
    progress: &mut dyn FnMut(u64, u64),
) -> io::Result<()> {
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let path = entry.path();
        if let Some(s) = skip {
            if path == s {
                continue;
            }
        }
        if is_excluded(&path, exclude) {
            continue;
        }
        let file_type = entry.file_type()?;
        let target = dst.join(entry.file_name());
        if file_type.is_dir() {
            fs::create_dir_all(&target)?;
            copy_dir_progress(&path, &target, skip, exclude, copied, total, step, progress)?;
        } else if file_type.is_file() {
            fs::copy(&path, &target)?;
            *copied += 1;
            if *copied == total || *copied % step == 0 {
                progress(*copied, total);
            }
        }
        // Symlinks and special files are skipped.
    }
    Ok(())
}

/// Base folder for snapshots of a repository: global folder or nest folder.
pub fn base_dir(cfg: &Config, name: &str, repo: &RepoConfig, repo_path: &Path) -> PathBuf {
    match repo.snapshot_mode {
        SnapshotMode::Global => PathBuf::from(&cfg.snapshot_dir).join(name),
        SnapshotMode::Nest => repo_path.join(crate::commands::NEST_DIR),
    }
}

#[derive(Debug, Clone)]
pub struct SnapshotEntry {
    pub id: String,
    pub path: PathBuf,
    pub meta: Option<SnapshotMeta>,
}

/// Snapshots found in `base`, newest first (by id).
pub fn list_snapshots(base: &Path) -> Vec<SnapshotEntry> {
    let mut entries: Vec<SnapshotEntry> = match fs::read_dir(base) {
        Ok(rd) => rd
            .filter_map(|e| e.ok())
            .filter(|e| e.path().is_dir())
            .map(|e| {
                let path = e.path();
                let id = e.file_name().to_string_lossy().into_owned();
                let meta = fs::read_to_string(path.join(META_FILE))
                    .ok()
                    .and_then(|t| serde_json::from_str::<SnapshotMeta>(&t).ok());
                SnapshotEntry { id, path, meta }
            })
            .collect(),
        Err(_) => Vec::new(),
    };
    entries.sort_by(|a, b| b.id.cmp(&a.id));
    entries
}

/// Newest valid snapshot id in `base` (folders with `meta.json`).
pub fn latest_snapshot(base: &Path) -> Option<String> {
    let mut entries = list_snapshots(base);
    entries.sort_by(|a, b| b.id.cmp(&a.id));
    entries
        .into_iter()
        .find(|e| e.meta.is_some())
        .map(|e| e.id)
}

/// Delete every entry in `target_dir`, keeping `keep` when it lives inside it.
pub fn clear_dir(target: &Path, keep: Option<&Path>) -> io::Result<()> {
    for entry in fs::read_dir(target)? {
        let entry = entry?;
        let path = entry.path();
        if let Some(k) = keep {
            if path == k {
                continue;
            }
        }
        if entry.file_type()?.is_dir() {
            fs::remove_dir_all(&path)?;
        } else {
            fs::remove_file(&path)?;
        }
    }
    Ok(())
}

/// Copy the content of a snapshot folder back into `target`, skipping `meta.json`.
pub fn restore_files(snapshot_dir: &Path, target: &Path) -> io::Result<()> {
    copy_contents(snapshot_dir, target, &[META_FILE])
}

fn copy_contents(src: &Path, dst: &Path, skip_top_names: &[&str]) -> io::Result<()> {
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let name = entry.file_name();
        if skip_top_names
            .iter()
            .any(|s| name.to_string_lossy() == *s)
        {
            continue;
        }
        let path = entry.path();
        let target = dst.join(&name);
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            fs::create_dir_all(&target)?;
            copy_contents(&path, &target, &[])?;
        } else if file_type.is_file() {
            fs::copy(&path, &target)?;
        }
    }
    Ok(())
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
            "gsync-snap-test-{}-{}-{}",
            tag,
            std::process::id(),
            nanos
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn snapshot_copies_repo_and_skips_nested_base() {
        let dir = temp_dir("snap");
        let repo = dir.join("repo");
        fs::create_dir_all(repo.join("src")).unwrap();
        fs::create_dir_all(repo.join(".git")).unwrap();
        fs::write(repo.join("src").join("main.rs"), "fn main() {}").unwrap();
        fs::write(repo.join(".git").join("HEAD"), "ref: refs/heads/main\n").unwrap();

        // Nest base with an old snapshot: it must not be copied into the new one.
        let base = repo.join(".gsync-snapshots");
        fs::create_dir_all(base.join("old")).unwrap();
        fs::write(base.join("old").join("x.txt"), "old").unwrap();

        let created = create_snapshot(
            &base,
            "repo",
            &repo,
            Some("abc123"),
            Some("main"),
            "pre-sync",
            &[],
        )
        .unwrap();
        assert!(!created.id.is_empty());
        assert_eq!(
            fs::read_to_string(created.path.join("src").join("main.rs")).unwrap(),
            "fn main() {}"
        );
        assert_eq!(
            fs::read_to_string(created.path.join(".git").join("HEAD")).unwrap(),
            "ref: refs/heads/main\n"
        );
        assert!(!created.path.join(".gsync-snapshots").exists());
        assert!(created.path.join(META_FILE).is_file());

        let meta: SnapshotMeta =
            serde_json::from_str(&fs::read_to_string(created.path.join(META_FILE)).unwrap())
                .unwrap();
        assert_eq!(meta.id, created.id);
        assert_eq!(meta.repo, "repo");
        assert_eq!(meta.reason, "pre-sync");
        assert_eq!(meta.head.as_deref(), Some("abc123"));
        assert_eq!(meta.branch.as_deref(), Some("main"));

        let created2 = create_snapshot(&base, "repo", &repo, None, None, "pre-sync", &[]).unwrap();
        assert_ne!(created.id, created2.id);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn snapshot_progress_reports_files() {
        let dir = temp_dir("progress");
        let repo = dir.join("repo");
        fs::create_dir_all(repo.join("sub")).unwrap();
        fs::write(repo.join("a.txt"), "a").unwrap();
        fs::write(repo.join("sub").join("b.txt"), "b").unwrap();
        fs::write(repo.join("sub").join("c.txt"), "c").unwrap();
        let base = dir.join("snaps");
        let mut frames: Vec<(u64, u64)> = Vec::new();
        create_snapshot_with_progress(&base, "repo", &repo, None, None, "pre-sync", &[], |done, total| {
            frames.push((done, total));
        })
        .unwrap();
        assert_eq!(frames.first(), Some(&(0, 3)));
        assert_eq!(frames.last(), Some(&(3, 3)));
        assert!(frames.iter().all(|(_, total)| *total == 3));
        assert!(frames.windows(2).all(|w| w[0].0 <= w[1].0));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn snapshot_skips_excluded_names_at_any_depth() {
        let dir = temp_dir("exclude");
        let repo = dir.join("repo");
        fs::create_dir_all(repo.join("target").join("debug")).unwrap();
        fs::create_dir_all(repo.join("web").join("node_modules").join("pkg")).unwrap();
        fs::create_dir_all(repo.join("src")).unwrap();
        fs::write(repo.join("target").join("debug").join("app.exe"), "bin").unwrap();
        fs::write(repo.join("web").join("node_modules").join("pkg").join("index.js"), "js").unwrap();
        fs::write(repo.join("src").join("main.rs"), "fn main() {}").unwrap();
        fs::write(repo.join("Cargo.toml"), "[package]").unwrap();

        let exclude = vec![
            "target".to_string(),
            "node_modules/".to_string(),
            "  ".to_string(),
        ];
        let base = dir.join("snaps");
        let mut frames: Vec<(u64, u64)> = Vec::new();
        let created = create_snapshot_with_progress(
            &base,
            "repo",
            &repo,
            None,
            None,
            "pre-sync",
            &exclude,
            |done, total| frames.push((done, total)),
        )
        .unwrap();

        assert!(created.path.join("src").join("main.rs").is_file());
        assert!(created.path.join("Cargo.toml").is_file());
        assert!(!created.path.join("target").exists());
        assert!(!created.path.join("web").join("node_modules").exists());
        assert!(created.path.join("web").is_dir());
        // Only the 2 kept files are counted and copied.
        assert_eq!(frames.first(), Some(&(0, 2)));
        assert_eq!(frames.last(), Some(&(2, 2)));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn lists_snapshots_newest_first_and_finds_latest() {
        let dir = temp_dir("list");
        let repo = dir.join("repo");
        fs::create_dir_all(&repo).unwrap();
        fs::write(repo.join("a.txt"), "a").unwrap();
        let base = dir.join("snaps");
        fs::create_dir_all(base.join("20260101-000000")).unwrap();
        fs::create_dir_all(base.join("broken")).unwrap();
        let s1 = create_snapshot(&base, "repo", &repo, Some("h1"), Some("main"), "pre-sync", &[]).unwrap();
        let mut entries = list_snapshots(&base);
        entries.sort_by(|a, b| b.id.cmp(&a.id));
        assert!(entries.iter().any(|e| e.id == s1.id && e.meta.is_some()));
        assert!(entries.iter().any(|e| e.id == "broken" && e.meta.is_none()));
        assert!(entries.iter().any(|e| e.id == "20260101-000000" && e.meta.is_none()));
        // Newest by id is the one just created (current timestamp).
        assert_eq!(latest_snapshot(&base).as_deref(), Some(s1.id.as_str()));
        assert_eq!(latest_snapshot(&dir.join("missing")), None);
        let _ = fs::remove_dir_all(&dir);
    }
}
