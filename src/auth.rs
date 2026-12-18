use std::io::ErrorKind as IoErrorKind;
use std::process::{Command, Stdio};

use crate::git;

/// Public GitHub repository used by `init` to check reachability.
pub const PROBE_URL: &str = "https://github.com/github/gitignore.git";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    Auth,
    Network,
    NotFound,
    Other,
}

#[derive(Debug)]
pub enum ProbeError {
    Auth(String),
    Network(String),
    NotFound(String),
    Other(String),
}

impl ProbeError {
    pub fn detail(&self) -> &str {
        match self {
            ProbeError::Auth(d) | ProbeError::Network(d) | ProbeError::NotFound(d) | ProbeError::Other(d) => d,
        }
    }
}

/// Collapse whitespace and cut long git output to one readable line.
pub fn compact(text: &str) -> String {
    let joined = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if joined.chars().count() > 300 {
        let cut: String = joined.chars().take(300).collect();
        format!("{}...", cut)
    } else {
        joined
    }
}

/// How to install Git on this platform.
pub fn git_install_hint() -> &'static str {
    #[cfg(windows)]
    {
        "Git was not found in PATH.\nInstall Git for Windows (https://git-scm.com/download/win) and run 'gsync init' again."
    }
    #[cfg(not(windows))]
    {
        "Git was not found in PATH.\nInstall it with your package manager (for example 'sudo apt install git' or 'sudo dnf install git') and run 'gsync init' again."
    }
}

/// Check that git is available in PATH. Returns the version line.
pub fn check_git() -> Result<String, String> {
    match Command::new("git")
        .arg("--version")
        .stdin(Stdio::null())
        .output()
    {
        Ok(o) if o.status.success() => {
            let v = String::from_utf8_lossy(&o.stdout).trim().to_string();
            if v.is_empty() {
                Ok("git".to_string())
            } else {
                Ok(v)
            }
        }
        Ok(o) => Err(format!(
            "Git is installed but 'git --version' failed: {}",
            compact(&String::from_utf8_lossy(&o.stderr))
        )),
        Err(e) if e.kind() == IoErrorKind::NotFound => Err(git_install_hint().to_string()),
        Err(e) => Err(format!("Cannot run git: {}", e)),
    }
}

/// True if one of the configured helpers is Git Credential Manager.
#[cfg(any(windows, test))]
pub fn helpers_include_gcm(stdout: &str) -> bool {
    stdout
        .lines()
        .map(|l| l.trim().to_lowercase())
        .any(|h| !h.is_empty() && h.contains("manager"))
}

/// Configured git credential helpers (empty when none is set).
pub fn credential_helpers() -> Result<Vec<String>, String> {
    let out = git::run_git(&["config", "--get-all", "credential.helper"], false)?;
    if out.success {
        return Ok(parse_helpers(&out.stdout));
    }
    if out.stderr.trim().is_empty() {
        return Ok(Vec::new());
    }
    Err(format!(
        "Cannot read git configuration: {}",
        compact(&out.stderr)
    ))
}

pub fn parse_helpers(stdout: &str) -> Vec<String> {
    stdout
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|h| !h.is_empty())
        .collect()
}

/// Check that Git Credential Manager is the configured credential helper.
#[cfg(windows)]
pub fn gcm_installed() -> Result<bool, String> {
    Ok(credential_helpers()?
        .iter()
        .any(|h| h.to_lowercase().contains("manager")))
}

/// Check how git will authenticate to GitHub on this platform.
///
/// Windows keeps the original rule: Git Credential Manager is required.
/// On Linux any configured credential helper is fine, and having none is
/// also fine: public repositories need no login and private ones can use
/// an SSH remote with your SSH key. Returns a short description of the
/// setup found, or `None` when no helper is configured (Linux only).
pub fn check_credentials() -> Result<Option<String>, String> {
    let helpers = credential_helpers()?;
    #[cfg(windows)]
    {
        if helpers.iter().any(|h| h.to_lowercase().contains("manager")) {
            Ok(Some("Git Credential Manager".to_string()))
        } else {
            Err(
                "Git Credential Manager is not configured as credential helper.\nFix it with:\n  git config --global credential.helper manager\nThen run 'gsync init' again."
                    .to_string(),
            )
        }
    }
    #[cfg(not(windows))]
    {
        match helpers.first() {
            Some(h) => Ok(Some(format!("credential helper '{}'", h))),
            None => Ok(None),
        }
    }
}

/// Classify git errors from stderr.
pub fn classify_git_error(stderr: &str) -> ErrorKind {
    let s = stderr.to_lowercase();
    let has_any = |keys: &[&str]| keys.iter().any(|k| s.contains(k));

    if has_any(&[
        "could not resolve host",
        "failed to connect",
        "connection timed out",
        "operation timed out",
        "timed out",
        "network is unreachable",
        "connection refused",
        "connection reset",
        "temporary failure in name resolution",
        "no such host",
        "could not resolve proxy",
        "ssl",
        "tls",
        "gnutls",
        "schannel",
        "proxy",
        "error: 6",
        "error: 7",
        "error: 28",
    ]) {
        return ErrorKind::Network;
    }

    if has_any(&[
        "authentication failed",
        "could not read username",
        "could not read password",
        "terminal prompts disabled",
        "invalid username",
        "invalid credentials",
        "permission denied",
        "access denied",
        "not authorized",
        "support for password authentication was removed",
        "error: 401",
        "error: 403",
        "401",
        "403",
    ]) {
        return ErrorKind::Auth;
    }

    if has_any(&["repository not found", "404", "not found", "does not exist"]) {
        return ErrorKind::NotFound;
    }

    ErrorKind::Other
}

/// Test access to a remote with `git ls-remote --exit-code <url> HEAD`.
pub fn probe_remote(url: &str, interactive: bool) -> Result<(), ProbeError> {
    let out = git::run_git(&["ls-remote", "--exit-code", url, "HEAD"], interactive)
        .map_err(ProbeError::Other)?;

    if out.success {
        return Ok(());
    }
    // Exit code 2: connection OK, no matching refs (for example an empty repository).
    if out.code == Some(2) && out.stderr.trim().is_empty() {
        return Ok(());
    }

    let detail = compact(&out.stderr);
    Err(match classify_git_error(&out.stderr) {
        ErrorKind::Auth => ProbeError::Auth(detail),
        ErrorKind::Network => ProbeError::Network(detail),
        ErrorKind::NotFound => ProbeError::NotFound(detail),
        ErrorKind::Other => ProbeError::Other(format!(
            "git exited with code {}: {}",
            out.code
                .map(|c| c.to_string())
                .unwrap_or_else(|| "none".to_string()),
            detail
        )),
    })
}

/// Text shown when GitHub authentication is missing or expired.
pub fn login_guide(url: &str) -> String {
    #[cfg(windows)]
    {
        format!(
            "Sign in to GitHub with Git Credential Manager:\n  1. Set the helper: git config --global credential.helper manager\n  2. Start the sign-in (a browser window opens): git ls-remote {} HEAD\n  3. Run gsync again.",
            url
        )
    }
    #[cfg(not(windows))]
    {
        format!(
            "GitHub authentication is handled by git itself, gsync never stores tokens. Options:\n  1. HTTPS with a credential helper, for example:\n       git config --global credential.helper libsecret\n     (or 'store' / 'cache' if libsecret is not available), then sign in once:\n       git ls-remote {} HEAD\n  2. SSH: add your SSH key to GitHub and add the repository with its SSH URL\n     (git@github.com:<owner>/<repo>.git).\n  3. Run gsync again.",
            url
        )
    }
}

fn is_github_host(host: &str) -> bool {
    host.eq_ignore_ascii_case("github.com") || host.eq_ignore_ascii_case("www.github.com")
}

fn host_and_path(rest: &str) -> (&str, &str) {
    match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i + 1..]),
        None => (rest, ""),
    }
}

fn split_owner_repo(rest: &str) -> Option<(String, String)> {
    let p = rest.trim().trim_start_matches('/').trim_end_matches('/');
    let p = p.strip_suffix(".git").unwrap_or(p);
    let parts: Vec<&str> = p.split('/').collect();
    if parts.len() != 2 {
        return None;
    }
    let valid = |s: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    if valid(parts[0]) && valid(parts[1]) {
        Some((parts[0].to_string(), parts[1].to_string()))
    } else {
        None
    }
}

/// Normalize a GitHub remote. On Windows the result is always HTTPS:
/// `https://github.com/<owner>/<repo>.git` (Git Credential Manager flow).
/// On Linux an SSH remote stays SSH (`git@github.com:<owner>/<repo>.git`),
/// so your SSH key is used; HTTPS stays HTTPS.
/// Returns `(url, changed)` where `changed` is true if the input was converted or cleaned up.
pub fn normalize_remote_url(input: &str) -> Result<(String, bool), String> {
    let raw = input.trim();
    if raw.is_empty() {
        return Err("Remote URL is empty.".to_string());
    }

    let mut ssh = false;
    let (rest, mut changed): (&str, bool) = if let Some(r) = raw.strip_prefix("git@github.com:") {
        ssh = true;
        (r, cfg!(windows))
    } else if let Some(r) = raw.strip_prefix("ssh://") {
        let r = r.strip_prefix("git@").unwrap_or(r);
        let (host, path) = host_and_path(r);
        if !is_github_host(host) {
            return Err(format!(
                "Only GitHub repositories are supported (got host '{}').",
                host
            ));
        }
        ssh = true;
        (path, true)
    } else if let Some(r) = raw.strip_prefix("https://") {
        let (host, path) = host_and_path(r);
        if !is_github_host(host) {
            return Err(format!(
                "Only GitHub repositories are supported (got host '{}').",
                host
            ));
        }
        (path, false)
    } else if let Some(r) = raw.strip_prefix("http://") {
        let (host, path) = host_and_path(r);
        if !is_github_host(host) {
            return Err(format!(
                "Only GitHub repositories are supported (got host '{}').",
                host
            ));
        }
        (path, true)
    } else if let Some(r) = raw.strip_prefix("github.com/") {
        (r, true)
    } else {
        return Err(format!(
            "Unsupported remote URL '{}'. Use https://github.com/<owner>/<repo>.git or git@github.com:<owner>/<repo>.git",
            raw
        ));
    };

    let (owner, repo) = split_owner_repo(rest).ok_or_else(|| {
        format!(
            "Invalid GitHub repository path in '{}'. Use https://github.com/<owner>/<repo>.git",
            raw
        )
    })?;

    let url = if ssh && cfg!(not(windows)) {
        format!("git@github.com:{}/{}.git", owner, repo)
    } else {
        format!("https://github.com/{}/{}.git", owner, repo)
    };
    if url != raw {
        changed = true;
    }
    Ok((url, changed))
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct RemoteHead {
    pub branch: Option<String>,
    pub hash: Option<String>,
}

/// Parse `git ls-remote --symref <url> HEAD` output.
pub fn parse_remote_head(output: &str) -> RemoteHead {
    let mut head = RemoteHead::default();
    for line in output.lines() {
        let mut it = line.split_whitespace();
        if line.starts_with("ref: ") {
            let _ = it.next();
            if let Some(r) = it.next() {
                if let Some(b) = r.strip_prefix("refs/heads/") {
                    head.branch = Some(b.to_string());
                }
            }
        } else if let (Some(h), Some(r)) = (it.next(), it.next()) {
            if r == "HEAD" && h.len() == 40 && h.chars().all(|c| c.is_ascii_hexdigit()) {
                head.hash = Some(h.to_string());
            }
        }
    }
    head
}

/// Remote HEAD branch and commit hash. An empty remote gives `RemoteHead::default()`.
pub fn remote_head(url: &str, interactive: bool) -> Result<RemoteHead, ProbeError> {
    let out = git::run_git(&["ls-remote", "--symref", url, "HEAD"], interactive)
        .map_err(ProbeError::Other)?;
    if !out.success {
        let detail = compact(&out.stderr);
        return Err(match classify_git_error(&out.stderr) {
            ErrorKind::Auth => ProbeError::Auth(detail),
            ErrorKind::Network => ProbeError::Network(detail),
            ErrorKind::NotFound => ProbeError::NotFound(detail),
            ErrorKind::Other => ProbeError::Other(format!(
                "git exited with code {}: {}",
                out.code
                    .map(|c| c.to_string())
                    .unwrap_or_else(|| "none".to_string()),
                detail
            )),
        });
    }
    Ok(parse_remote_head(&out.stdout))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_network_errors() {
        assert_eq!(
            classify_git_error("fatal: unable to access 'https://github.com/a/b.git/': Could not resolve host: github.com"),
            ErrorKind::Network
        );
        assert_eq!(
            classify_git_error("fatal: unable to access '...': Failed to connect to github.com port 443 after 21047 ms: Timed out"),
            ErrorKind::Network
        );
        assert_eq!(
            classify_git_error("fatal: unable to access '...': SSL certificate problem"),
            ErrorKind::Network
        );
    }

    #[test]
    fn classifies_auth_errors() {
        assert_eq!(
            classify_git_error("fatal: could not read Username for 'https://github.com': terminal prompts disabled"),
            ErrorKind::Auth
        );
        assert_eq!(
            classify_git_error("fatal: Authentication failed for 'https://github.com/a/b.git/'"),
            ErrorKind::Auth
        );
        assert_eq!(
            classify_git_error("remote: Support for password authentication was removed on August 13, 2021."),
            ErrorKind::Auth
        );
        assert_eq!(
            classify_git_error("fatal: unable to access '...': The requested URL returned error: 403"),
            ErrorKind::Auth
        );
    }

    #[test]
    fn classifies_not_found_and_other() {
        assert_eq!(
            classify_git_error("remote: Repository not found.\nfatal: repository 'https://github.com/a/b.git/' not found"),
            ErrorKind::NotFound
        );
        assert_eq!(classify_git_error("fatal: something strange"), ErrorKind::Other);
    }

    #[test]
    fn normalizes_https_url() {
        let (url, changed) = normalize_remote_url("https://github.com/owner/repo.git").unwrap();
        assert_eq!(url, "https://github.com/owner/repo.git");
        assert!(!changed);
    }

    #[test]
    fn converts_ssh_and_http_to_https() {
        // Windows converts SSH to HTTPS (Git Credential Manager);
        // Linux keeps SSH so the user's SSH key is used.
        let (url, changed) = normalize_remote_url("git@github.com:owner/repo.git").unwrap();
        #[cfg(windows)]
        {
            assert_eq!(url, "https://github.com/owner/repo.git");
            assert!(changed);
        }
        #[cfg(not(windows))]
        {
            assert_eq!(url, "git@github.com:owner/repo.git");
            assert!(!changed);
        }

        let (url, changed) = normalize_remote_url("ssh://git@github.com/owner/repo.git").unwrap();
        #[cfg(windows)]
        assert_eq!(url, "https://github.com/owner/repo.git");
        #[cfg(not(windows))]
        assert_eq!(url, "git@github.com:owner/repo.git");
        assert!(changed);

        let (url, changed) = normalize_remote_url("http://github.com/owner/repo").unwrap();
        assert_eq!(url, "https://github.com/owner/repo.git");
        assert!(changed);

        let (url, changed) = normalize_remote_url("https://github.com/owner/repo").unwrap();
        assert_eq!(url, "https://github.com/owner/repo.git");
        assert!(changed);
    }

    #[test]
    fn rejects_other_hosts_and_bad_paths() {
        assert!(normalize_remote_url("https://gitlab.com/owner/repo.git").is_err());
        assert!(normalize_remote_url("git@gitlab.com:owner/repo.git").is_err());
        assert!(normalize_remote_url("https://github.com/onlyowner").is_err());
        assert!(normalize_remote_url("https://github.com/a/b/c").is_err());
        assert!(normalize_remote_url("not a url").is_err());
        assert!(normalize_remote_url("").is_err());
    }

    #[test]
    fn parses_remote_head_output() {
        let sample = "ref: refs/heads/main\tHEAD\n0123456789abcdef0123456789abcdef01234567\tHEAD\n";
        let h = parse_remote_head(sample);
        assert_eq!(h.branch.as_deref(), Some("main"));
        assert_eq!(
            h.hash.as_deref(),
            Some("0123456789abcdef0123456789abcdef01234567")
        );

        assert_eq!(parse_remote_head(""), RemoteHead::default());

        let detached = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\tHEAD\n";
        let h = parse_remote_head(detached);
        assert_eq!(h.branch, None);
        assert_eq!(
            h.hash.as_deref(),
            Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")
        );
    }

    #[test]
    fn parses_credential_helpers() {
        assert_eq!(parse_helpers("libsecret\n"), vec!["libsecret"]);
        assert_eq!(parse_helpers(""), Vec::<String>::new());
        assert_eq!(
            parse_helpers("cache --timeout=300\nstore\n"),
            vec!["cache --timeout=300", "store"]
        );
    }

    #[test]
    fn detects_gcm_helper() {
        assert!(helpers_include_gcm("manager\n"));
        assert!(helpers_include_gcm("C:/Program Files/Git Credential Manager/git-credential-manager.exe"));
        assert!(helpers_include_gcm("manager-core"));
        assert!(!helpers_include_gcm("store\n"));
        assert!(!helpers_include_gcm("cache --timeout=300"));
        assert!(!helpers_include_gcm(""));
    }
}
