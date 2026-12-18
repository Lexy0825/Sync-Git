#[cfg(windows)]
use std::fs;
#[cfg(windows)]
use std::path::{Path, PathBuf};
use std::process::ExitCode;
#[cfg(windows)]
use std::process::{Command, Stdio};

#[cfg(windows)]
use crate::auth;
#[cfg(windows)]
use crate::logging;
use crate::ui::Ui;
use crate::Result;
#[cfg(windows)]
use crate::Error;

#[cfg(windows)]
const API_LATEST: &str = "https://api.github.com/repos/Lexy0825/Sync-Git/releases/latest";

#[derive(Debug, Clone, PartialEq)]
#[cfg(any(windows, test))]
struct ReleaseAsset {
    name: String,
    url: String,
}

#[cfg(any(windows, test))]
fn parse_release(json: &str) -> std::result::Result<(String, Vec<ReleaseAsset>), String> {
    let value: serde_json::Value =
        serde_json::from_str(json).map_err(|e| format!("Invalid GitHub response: {}", e))?;
    if let Some(msg) = value.get("message").and_then(|m| m.as_str()) {
        return Err(format!("GitHub API error: {}", msg));
    }
    let tag = value
        .get("tag_name")
        .and_then(|t| t.as_str())
        .ok_or_else(|| "Missing tag_name in GitHub response".to_string())?
        .to_string();
    let assets = value
        .get("assets")
        .and_then(|a| a.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|a| {
                    let name = a.get("name")?.as_str()?.to_string();
                    let url = a.get("browser_download_url")?.as_str()?.to_string();
                    Some(ReleaseAsset { name, url })
                })
                .collect()
        })
        .unwrap_or_default();
    Ok((tag, assets))
}

#[cfg(any(windows, test))]
fn choose_asset(assets: &[ReleaseAsset]) -> std::result::Result<&ReleaseAsset, String> {
    let find = |windows_only: bool, ext: &str| -> Option<&ReleaseAsset> {
        assets.iter().find(|a| {
            let n = a.name.to_lowercase();
            n.ends_with(ext) && (!windows_only || n.contains("windows"))
        })
    };
    if let Some(a) = find(true, ".zip") {
        return Ok(a);
    }
    if let Some(a) = find(true, ".exe") {
        return Ok(a);
    }
    if let Some(a) = find(false, ".zip") {
        return Ok(a);
    }
    if let Some(a) = find(false, ".exe") {
        return Ok(a);
    }
    Err("Latest release has no .zip or .exe asset to download.".to_string())
}

#[cfg(any(windows, test))]
fn version_from_tag(tag: &str) -> String {
    tag.trim().trim_start_matches(['v', 'V']).to_string()
}

#[cfg(any(windows, test))]
fn version_from_output(output: &str) -> Option<String> {
    let mut parts = output.split_whitespace();
    let first = parts.next()?;
    if !first.eq_ignore_ascii_case("gsync") {
        return None;
    }
    parts.next().map(|s| s.to_string())
}

#[cfg(windows)]
fn http_get(url: &str) -> std::result::Result<String, String> {
    let out = Command::new("curl")
        .args([
            "-sS",
            "-f",
            "-L",
            "-H",
            "User-Agent: gsync",
            "-H",
            "Accept: application/vnd.github+json",
            url,
        ])
        .output()
        .map_err(|e| format!("Cannot run curl: {}", e))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(format!(
            "GitHub request failed ({}): {}",
            out.status,
            auth::compact(&err)
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(windows)]
fn download(url: &str, dest: &Path) -> std::result::Result<(), String> {
    let out = Command::new("curl")
        .args([
            "-sS",
            "-f",
            "-L",
            "-H",
            "User-Agent: gsync",
            "-o",
            &dest.display().to_string(),
            url,
        ])
        .output()
        .map_err(|e| format!("Cannot run curl: {}", e))?;
    if out.status.success() {
        Ok(())
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(format!(
            "Download failed ({}): {}",
            out.status,
            auth::compact(&err)
        ))
    }
}

#[cfg(windows)]
fn find_gsync_exe(dir: &Path) -> Option<PathBuf> {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        if let Ok(rd) = fs::read_dir(&current) {
            for entry in rd.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else if path
                    .file_name()
                    .map(|n| n.to_string_lossy().eq_ignore_ascii_case("gsync.exe"))
                    .unwrap_or(false)
                {
                    return Some(path);
                }
            }
        }
    }
    None
}

#[cfg(windows)]
fn extract_zip(zip: &Path, dest: &Path) -> std::result::Result<(), String> {
    fs::create_dir_all(dest).map_err(|e| format!("Cannot create {}: {}", dest.display(), e))?;
    let zip_s = zip.display().to_string().replace('\'', "''");
    let dest_s = dest.display().to_string().replace('\'', "''");
    let script = format!(
        "Expand-Archive -LiteralPath '{}' -DestinationPath '{}' -Force",
        zip_s, dest_s
    );
    let out = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .output()
        .map_err(|e| format!("Cannot run PowerShell: {}", e))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "Cannot extract zip: {}",
            auth::compact(&String::from_utf8_lossy(&out.stderr))
        ))
    }
}

/// Replace the running executable: copy the new file next to it, rename the old one,
/// then move the new one in place. The old file is removed if Windows allows it.
#[cfg(windows)]
fn install_binary(new_exe: &Path, current: &Path) -> std::result::Result<(), String> {
    let staged = current.with_extension("exe.new");
    let old = current.with_extension("exe.old");
    let _ = fs::remove_file(&old);
    let _ = fs::remove_file(&staged);
    fs::copy(new_exe, &staged)
        .map_err(|e| format!("Cannot write {}: {}", staged.display(), e))?;
    fs::rename(current, &old).map_err(|e| {
        let _ = fs::remove_file(&staged);
        format!("Cannot replace {}: {}", current.display(), e)
    })?;
    if let Err(e) = fs::rename(&staged, current) {
        let _ = fs::rename(&old, current);
        let _ = fs::remove_file(&staged);
        return Err(format!("Cannot install {}: {}", current.display(), e));
    }
    // Windows locks the running executable, so this usually fails here.
    // The next gsync start removes the leftover file (see `cleanup_old_binary` in main).
    let _ = fs::remove_file(&old);
    Ok(())
}

pub fn cmd_update(force: bool, ui: &Ui) -> Result<ExitCode> {
    ui.header();
    #[cfg(not(windows))]
    {
        // Releases currently ship a Windows executable only. Never download
        // that on Linux: explain how to update instead.
        let _ = force;
        let current_version = env!("CARGO_PKG_VERSION").to_string();
        ui.info(&format!(
            "Current version: {}",
            ui.cyan(&format!("v{}", current_version))
        ));
        ui.warn("Automatic update is Windows-only for now: releases ship a Windows executable.");
        ui.detail("On Linux, update from source: git pull in your gsync clone, then 'cargo build --release' (or 'cargo install --path .').");
        ui.detail("A Linux release asset will make 'gsync update' work here too.");
        if ui.json {
            ui.emit_json(&serde_json::json!({
                "ok": true,
                "current": current_version,
                "updated": false,
                "reason": "automatic update is Windows-only for now",
            }));
        }
        return Ok(ExitCode::SUCCESS);
    }
    #[cfg(windows)]
    {
    let current_version = env!("CARGO_PKG_VERSION").to_string();
    let current_exe = std::env::current_exe()
        .map_err(|e| Error::Message(format!("Cannot find the gsync executable path: {}", e)))?;

    ui.info(&format!(
        "Current version: {}",
        ui.cyan(&format!("v{}", current_version))
    ));
    ui.info("Checking the latest release on GitHub...");
    let body = http_get(API_LATEST).map_err(|e| {
        Error::Message(format!(
            "Cannot check GitHub releases: {}\nCheck your network connection and try again.",
            e
        ))
    })?;
    let (tag, assets) = parse_release(&body).map_err(Error::Message)?;
    let latest_version = version_from_tag(&tag);
    ui.ok(&format!("Latest release: {}", ui.cyan(&tag)));
    logging::log_event_best_effort(
        "INFO",
        &format!("update: check current v{} latest {}", current_version, tag),
    );

    if latest_version == current_version && !force {
        ui.ok(&format!(
            "Already up to date (v{}). Use --force to reinstall.",
            current_version
        ));
        if ui.json {
            ui.emit_json(&serde_json::json!({
                "ok": true,
                "current": current_version,
                "latest": latest_version,
                "updated": false,
            }));
        }
        return Ok(ExitCode::SUCCESS);
    }

    let asset = choose_asset(&assets).map_err(|e| Error::Message(format!("Release {}: {}", tag, e)))?;
    let tmp = std::env::temp_dir().join(format!("gsync-update-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp)
        .map_err(|e| Error::Message(format!("Cannot create temp folder: {}", e)))?;

    let result = (|| -> Result<()> {
        let file_name = Path::new(&asset.name)
            .file_name()
            .ok_or_else(|| Error::Message("Bad asset name in the release.".to_string()))?
            .to_os_string();
        let downloaded = tmp.join(&file_name);
        ui.info(&format!("Downloading {}...", ui.gray(&asset.name)));
        download(&asset.url, &downloaded).map_err(Error::Message)?;

        let candidate = if asset.name.to_lowercase().ends_with(".zip") {
            let extract_dir = tmp.join("extract");
            extract_zip(&downloaded, &extract_dir).map_err(Error::Message)?;
            find_gsync_exe(&extract_dir).ok_or_else(|| {
                Error::Message("gsync.exe not found inside the downloaded zip.".to_string())
            })?
        } else {
            downloaded
        };

        // Verify that the downloaded binary runs and reports the release version.
        let check = Command::new(&candidate)
            .arg("--version")
            .stdin(Stdio::null())
            .output()
            .map_err(|e| {
                Error::Message(format!("Downloaded gsync.exe cannot run: {}", e))
            })?;
        let out_text = String::from_utf8_lossy(&check.stdout).trim().to_string();
        let reported = version_from_output(&out_text).ok_or_else(|| {
            Error::Message(format!(
                "Unexpected version output from downloaded gsync.exe: '{}'",
                out_text
            ))
        })?;
        if reported != latest_version {
            return Err(Error::Message(format!(
                "Downloaded gsync.exe reports version {} but the release tag is {}.",
                reported, tag
            )));
        }
        ui.ok(&format!("Downloaded gsync {}", ui.gray(&reported)));

        install_binary(&candidate, &current_exe).map_err(|e| {
            Error::Message(format!(
                "{}\nClose other gsync processes and try again, or replace the file manually.",
                e
            ))
        })?;
        Ok(())
    })();

    let _ = fs::remove_dir_all(&tmp);
    result?;

    logging::log_event_best_effort(
        "INFO",
        &format!("update: installed v{} at {}", latest_version, current_exe.display()),
    );
    ui.ok(&format!(
        "Installed gsync {} at {}",
        ui.green(&latest_version),
        ui.cyan(&current_exe.display().to_string())
    ));
    ui.detail("Open a new terminal to use the new version.");
    if ui.json {
        ui.emit_json(&serde_json::json!({
            "ok": true,
            "current": current_version,
            "latest": latest_version,
            "updated": true,
            "executable": current_exe.display().to_string(),
        }));
    }
    Ok(ExitCode::SUCCESS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_release_and_picks_windows_zip() {
        let json = r#"{"tag_name":"v0.1.0","assets":[
            {"name":"gsync-linux.tar.gz","browser_download_url":"https://example.com/l"},
            {"name":"gsync-windows-x64-v0.1.0.zip","browser_download_url":"https://example.com/w.zip"}
        ]}"#;
        let (tag, assets) = parse_release(json).unwrap();
        assert_eq!(tag, "v0.1.0");
        let asset = choose_asset(&assets).unwrap();
        assert_eq!(asset.name, "gsync-windows-x64-v0.1.0.zip");
        assert!(choose_asset(&[]).is_err());
    }

    #[test]
    fn picks_exe_when_no_zip() {
        let assets = vec![ReleaseAsset {
            name: "gsync-windows-x64.exe".to_string(),
            url: "https://example.com/gsync.exe".to_string(),
        }];
        assert_eq!(choose_asset(&assets).unwrap().name, "gsync-windows-x64.exe");
    }

    #[test]
    fn release_errors_are_reported() {
        assert!(parse_release(r#"{"message":"API rate limit exceeded"}"#).is_err());
        assert!(parse_release("not json").is_err());
        assert!(parse_release(r#"{"assets":[]}"#).is_err());
    }

    #[test]
    fn versions_are_compared_without_v() {
        assert_eq!(version_from_tag("v0.1.0"), "0.1.0");
        assert_eq!(version_from_tag("1.2.3"), "1.2.3");
        assert_eq!(
            version_from_output("gsync 0.1.0\n"),
            Some("0.1.0".to_string())
        );
        assert_eq!(version_from_output("something else"), None);
    }
}
