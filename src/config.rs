use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{Error, Result};

pub const CONFIG_VERSION: u32 = 1;
/// Default snapshot folder on Windows. On Linux the default is `~/gitSnapshots`
/// (see [`default_snapshot_dir`]).
#[cfg(windows)]
pub const DEFAULT_SNAPSHOT_DIR: &str = r"C:\gitSnapshots";

/// Home folder of the current user (`USERPROFILE` on Windows, `HOME` elsewhere).
pub fn home_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    let var = "USERPROFILE";
    #[cfg(not(windows))]
    let var = "HOME";
    env::var_os(var).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// Default snapshot folder for this platform: `C:\gitSnapshots` on Windows,
/// `~/gitSnapshots` on Linux and other Unix systems.
pub fn default_snapshot_dir() -> String {
    #[cfg(windows)]
    {
        DEFAULT_SNAPSHOT_DIR.to_string()
    }
    #[cfg(not(windows))]
    {
        default_snapshot_dir_from(home_dir().as_deref())
    }
}

/// Linux/Unix default snapshot folder for a given home folder.
pub fn default_snapshot_dir_from(home: Option<&Path>) -> String {
    match home {
        Some(h) => h.join("gitSnapshots").display().to_string(),
        None => "~/gitSnapshots".to_string(),
    }
}

/// XDG config folder for gsync: `$XDG_CONFIG_HOME/gsync`, or
/// `~/.config/gsync` when `XDG_CONFIG_HOME` is unset or relative
/// (the XDG spec says relative values must be ignored).
pub fn xdg_config_dir(xdg: Option<&Path>, home: Option<&Path>) -> Option<PathBuf> {
    if let Some(x) = xdg {
        if x.is_absolute() {
            return Some(x.join("gsync"));
        }
    }
    home.map(|h| h.join(".config").join("gsync"))
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    pub version: u32,
    pub snapshot_dir: String,
    pub startup_delay_seconds: u64,
    pub network_retries: u32,
    pub network_retry_delay_seconds: u64,
    /// Names of files or folders skipped in snapshots (matched at any depth, case-insensitive)
    pub snapshot_exclude: Vec<String>,
    /// System toast notifications on sync (toggle with `gsync --silent`)
    pub notifications: bool,
    pub repos: BTreeMap<String, RepoConfig>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            version: CONFIG_VERSION,
            snapshot_dir: default_snapshot_dir(),
            startup_delay_seconds: 20,
            network_retries: 3,
            network_retry_delay_seconds: 5,
            snapshot_exclude: vec!["target".to_string(), "node_modules".to_string()],
            notifications: true,
            repos: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum SnapshotMode {
    #[default]
    Global,
    Nest,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RepoConfig {
    pub path: String,
    pub remote: String,
    #[serde(default)]
    pub snapshot_mode: SnapshotMode,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq)]
pub struct State {
    #[serde(default)]
    pub repos: BTreeMap<String, RepoState>,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq)]
pub struct RepoState {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_success_commit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_snapshot_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_sync_time: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
}

/// Global folder: `%APPDATA%\gsync` on Windows,
/// `$XDG_CONFIG_HOME/gsync` or `~/.config/gsync` on Linux.
/// `GSYNC_CONFIG_DIR` overrides both (tests, portable use).
pub fn config_dir() -> Result<PathBuf> {
    if let Some(v) = env::var_os("GSYNC_CONFIG_DIR") {
        if !v.is_empty() {
            return Ok(PathBuf::from(v));
        }
    }
    #[cfg(windows)]
    {
        if let Some(v) = env::var_os("APPDATA") {
            if !v.is_empty() {
                return Ok(PathBuf::from(v).join("gsync"));
            }
        }
        if let Some(home) = home_dir() {
            return Ok(home.join(".gsync"));
        }
        Err(Error::Message(
            "Cannot find the user config folder (APPDATA is not set).".to_string(),
        ))
    }
    #[cfg(not(windows))]
    {
        let xdg = env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from);
        xdg_config_dir(xdg.as_deref(), home_dir().as_deref()).ok_or_else(|| {
            Error::Message(
                "Cannot find the user config folder (HOME and XDG_CONFIG_HOME are not set)."
                    .to_string(),
            )
        })
    }
}

pub fn config_path(dir: &Path) -> PathBuf {
    dir.join("config.toml")
}

pub fn state_path(dir: &Path) -> PathBuf {
    dir.join("state.json")
}

pub fn try_load_config(dir: &Path) -> Result<Option<Config>> {
    let path = config_path(dir);
    if !path.is_file() {
        return Ok(None);
    }
    let text = fs::read_to_string(&path)
        .map_err(|e| Error::Message(format!("Cannot read {}: {}", path.display(), e)))?;
    let cfg: Config = toml::from_str(&text)
        .map_err(|e| Error::Message(format!("Invalid config file {}: {}", path.display(), e)))?;
    Ok(Some(cfg))
}

pub fn load_config(dir: &Path) -> Result<Config> {
    match try_load_config(dir)? {
        Some(c) => Ok(c),
        None => Err(Error::Message(
            "gsync is not initialized yet. Run 'gsync init' first.".to_string(),
        )),
    }
}

pub fn save_config(dir: &Path, cfg: &Config) -> Result<()> {
    fs::create_dir_all(dir)
        .map_err(|e| Error::Message(format!("Cannot create config folder {}: {}", dir.display(), e)))?;
    let text = toml::to_string_pretty(cfg)
        .map_err(|e| Error::Message(format!("Cannot serialize config: {}", e)))?;
    write_atomic(&config_path(dir), text.as_bytes())
}

pub fn load_state(dir: &Path) -> Result<State> {
    let path = state_path(dir);
    if !path.is_file() {
        return Ok(State::default());
    }
    let text = fs::read_to_string(&path)
        .map_err(|e| Error::Message(format!("Cannot read {}: {}", path.display(), e)))?;
    serde_json::from_str(&text)
        .map_err(|e| Error::Message(format!("Invalid state file {}: {}", path.display(), e)))
}

pub fn save_state(dir: &Path, state: &State) -> Result<()> {
    fs::create_dir_all(dir)
        .map_err(|e| Error::Message(format!("Cannot create config folder {}: {}", dir.display(), e)))?;
    let mut text = serde_json::to_string_pretty(state)
        .map_err(|e| Error::Message(format!("Cannot serialize state: {}", e)))?;
    text.push('\n');
    write_atomic(&state_path(dir), text.as_bytes())
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, bytes)
        .map_err(|e| Error::Message(format!("Cannot write {}: {}", tmp.display(), e)))?;
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        Error::Message(format!("Cannot replace {}: {}", path.display(), e))
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = env::temp_dir().join(format!(
            "gsync-test-{}-{}-{}",
            name,
            std::process::id(),
            nanos
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn default_values_match_plan() {
        let cfg = Config::default();
        assert_eq!(cfg.version, 1);
        #[cfg(windows)]
        assert_eq!(cfg.snapshot_dir, r"C:\gitSnapshots");
        #[cfg(not(windows))]
        assert!(cfg.snapshot_dir.ends_with("gitSnapshots"));
        assert_eq!(cfg.startup_delay_seconds, 20);
        assert_eq!(cfg.network_retries, 3);
        assert_eq!(cfg.network_retry_delay_seconds, 5);
        assert_eq!(cfg.snapshot_exclude, vec!["target", "node_modules"]);
        assert!(cfg.notifications);
        assert!(cfg.repos.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn xdg_config_dir_follows_spec() {
        let home = Path::new("/home/leon");
        assert_eq!(
            xdg_config_dir(Some(Path::new("/home/leon/.cfg")), Some(home)),
            Some(PathBuf::from("/home/leon/.cfg/gsync"))
        );
        assert_eq!(
            xdg_config_dir(None, Some(home)),
            Some(PathBuf::from("/home/leon/.config/gsync"))
        );
        // Relative XDG_CONFIG_HOME must be ignored.
        assert_eq!(
            xdg_config_dir(Some(Path::new("relative/cfg")), Some(home)),
            Some(PathBuf::from("/home/leon/.config/gsync"))
        );
        assert_eq!(xdg_config_dir(None, None), None);
    }

    #[cfg(unix)]
    #[test]
    fn linux_default_snapshot_dir_is_under_home() {
        assert_eq!(
            default_snapshot_dir_from(Some(Path::new("/home/leon"))),
            "/home/leon/gitSnapshots"
        );
        assert_eq!(default_snapshot_dir_from(None), "~/gitSnapshots");
    }

    #[test]
    fn config_roundtrip() {
        let dir = temp_dir("config");
        let mut cfg = Config::default();
        cfg.snapshot_exclude = vec!["target".to_string(), "dist".to_string()];
        cfg.repos.insert(
            "sync-git".to_string(),
            RepoConfig {
                path: r"C:\Users\Leon\Documents\Projects\sync-git".to_string(),
                remote: "https://github.com/owner/sync-git.git".to_string(),
                snapshot_mode: SnapshotMode::Nest,
            },
        );
        save_config(&dir, &cfg).unwrap();
        assert!(config_path(&dir).is_file());
        assert_eq!(load_config(&dir).unwrap(), cfg);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_config_is_reported() {
        let dir = temp_dir("missing");
        assert!(try_load_config(&dir).unwrap().is_none());
        let err = load_config(&dir).unwrap_err().to_string();
        assert!(err.contains("not initialized"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn partial_config_uses_defaults() {
        let dir = temp_dir("partial");
        fs::write(
            config_path(&dir),
            "version = 1\nsnapshot_dir = 'D:\\snaps'\n",
        )
        .unwrap();
        let cfg = load_config(&dir).unwrap();
        assert_eq!(cfg.snapshot_dir, r"D:\snaps");
        assert_eq!(cfg.startup_delay_seconds, 20);
        assert_eq!(cfg.snapshot_exclude, vec!["target", "node_modules"]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn state_roundtrip() {
        let dir = temp_dir("state");
        let mut st = State::default();
        st.repos.insert(
            "sync-git".to_string(),
            RepoState {
                last_success_commit: Some("abc123".to_string()),
                last_snapshot_id: Some("20261217-120000".to_string()),
                last_sync_time: Some("2026-12-17 12:00:00Z".to_string()),
                last_error: None,
            },
        );
        save_state(&dir, &st).unwrap();
        assert_eq!(load_state(&dir).unwrap(), st);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_state_is_empty() {
        let dir = temp_dir("state-missing");
        assert_eq!(load_state(&dir).unwrap(), State::default());
        let _ = fs::remove_dir_all(&dir);
    }
}
