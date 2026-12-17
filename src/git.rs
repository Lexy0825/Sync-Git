use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Debug)]
pub struct GitOutput {
    pub code: Option<i32>,
    pub success: bool,
    pub stdout: String,
    pub stderr: String,
}

/// Run git with controlled environment.
///
/// - `GIT_TERMINAL_PROMPT=0`: git never waits for typed input.
/// - `interactive = true`: Git Credential Manager may open its own login (used by `init` in a TTY).
/// - `interactive = false`: `GCM_INTERACTIVE=never`, no login window, no blocking.
pub fn run_git(args: &[&str], interactive: bool) -> Result<GitOutput, String> {
    run_git_in(None, args, interactive)
}

/// Same as `run_git`, with `-C <dir>` to work inside a repository folder.
pub fn run_git_in(dir: Option<&Path>, args: &[&str], interactive: bool) -> Result<GitOutput, String> {
    let mut cmd = Command::new("git");
    if let Some(d) = dir {
        cmd.arg("-C").arg(d);
    }
    cmd.args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C")
        .env("LANG", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    if interactive {
        cmd.env("GCM_INTERACTIVE", "auto");
    } else {
        cmd.env("GCM_INTERACTIVE", "never");
    }

    #[cfg(windows)]
    if !interactive {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: avoid console flashes during automatic runs.
        cmd.creation_flags(0x0800_0000);
    }

    let out = cmd
        .output()
        .map_err(|e| format!("Cannot start git: {}", e))?;

    Ok(GitOutput {
        code: out.status.code(),
        success: out.status.success(),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    })
}

fn first_words(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Top-level folder of the Git repository that contains `dir`. None if not a repository.
pub fn toplevel(dir: &Path) -> Result<Option<PathBuf>, String> {
    let out = run_git_in(Some(dir), &["rev-parse", "--show-toplevel"], false)?;
    if !out.success {
        return Ok(None);
    }
    let p = out.stdout.trim();
    if p.is_empty() {
        Ok(None)
    } else {
        Ok(Some(PathBuf::from(p)))
    }
}

/// Current branch name. None when the repository has no commits yet.
pub fn current_branch(dir: &Path) -> Option<String> {
    let out = run_git_in(Some(dir), &["rev-parse", "--abbrev-ref", "HEAD"], false).ok()?;
    if !out.success {
        return None;
    }
    let b = out.stdout.trim();
    if b.is_empty() {
        None
    } else {
        Some(b.to_string())
    }
}

/// Commit hash at HEAD. None for an empty repository.
pub fn head_commit(dir: &Path) -> Option<String> {
    let out = run_git_in(Some(dir), &["rev-parse", "HEAD"], false).ok()?;
    if !out.success {
        return None;
    }
    let h = out.stdout.trim();
    if h.is_empty() {
        None
    } else {
        Some(h.to_string())
    }
}

/// URL of a named remote, or None when the remote does not exist.
pub fn remote_url(dir: &Path, name: &str) -> Result<Option<String>, String> {
    let out = run_git_in(Some(dir), &["remote", "get-url", name], false)?;
    if out.success {
        let u = out.stdout.trim();
        return Ok(if u.is_empty() {
            None
        } else {
            Some(u.to_string())
        });
    }
    if out.stderr.to_lowercase().contains("no such remote") {
        return Ok(None);
    }
    Err(format!(
        "Cannot read remote '{}': {}",
        name,
        first_words(&out.stderr)
    ))
}

/// Add or update a named remote.
pub fn set_remote_url(dir: &Path, name: &str, url: &str) -> Result<(), String> {
    let exists = remote_url(dir, name)?.is_some();
    let out = if exists {
        run_git_in(Some(dir), &["remote", "set-url", name, url], false)?
    } else {
        run_git_in(Some(dir), &["remote", "add", name, url], false)?
    };
    if out.success {
        Ok(())
    } else {
        Err(format!(
            "Cannot set remote '{}': {}",
            name,
            first_words(&out.stderr)
        ))
    }
}

/// Commit hash of HEAD on the remote (first line of `git ls-remote <url> HEAD`).
pub fn ls_remote_head(url: &str, interactive: bool) -> Option<String> {
    let out = run_git(&["ls-remote", url, "HEAD"], interactive).ok()?;
    if !out.success {
        return None;
    }
    out.stdout
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().next())
        .map(|s| s.to_string())
}

/// Files tracked by git under `path` inside the repository `dir`.
pub fn tracked_files_under(dir: &Path, path: &str) -> Result<Vec<String>, String> {
    let out = run_git_in(Some(dir), &["ls-files", "--", path], false)?;
    if !out.success {
        return Err(format!(
            "Cannot list tracked files: {}",
            first_words(&out.stderr)
        ));
    }
    Ok(out
        .stdout
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect())
}

/// Lines of `git status --porcelain` (empty when clean).
pub fn status_porcelain(dir: &Path) -> Result<Vec<String>, String> {
    let out = run_git_in(Some(dir), &["status", "--porcelain"], false)?;
    if !out.success {
        return Err(format!(
            "Cannot read repository status: {}",
            first_words(&out.stderr)
        ));
    }
    Ok(out
        .stdout
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.to_string())
        .collect())
}

/// True if the commit object exists in the local repository.
pub fn commit_exists(dir: &Path, hash: &str) -> bool {
    let spec = format!("{}^{{commit}}", hash);
    run_git_in(Some(dir), &["cat-file", "-e", &spec], false)
        .map(|o| o.success)
        .unwrap_or(false)
}

/// Count commits in a revision range like `A..B`. None on error.
pub fn rev_list_count(dir: &Path, range: &str) -> Option<u32> {
    let out = run_git_in(Some(dir), &["rev-list", "--count", range], false).ok()?;
    if !out.success {
        return None;
    }
    out.stdout.trim().parse::<u32>().ok()
}

/// Absolute path of a file inside the repository's .git folder, e.g. `info/exclude`.
pub fn git_path_absolute(dir: &Path, rel: &str) -> Result<PathBuf, String> {
    let out = run_git_in(
        Some(dir),
        &["rev-parse", "--path-format=absolute", "--git-path", rel],
        false,
    )?;
    if !out.success {
        return Err(format!(
            "Cannot find git path '{}': {}",
            rel,
            first_words(&out.stderr)
        ));
    }
    let p = out.stdout.trim();
    if p.is_empty() {
        return Err(format!("Cannot find git path '{}'", rel));
    }
    Ok(PathBuf::from(p))
}
