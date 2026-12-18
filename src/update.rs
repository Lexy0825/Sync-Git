use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use crate::auth;
use crate::logging;
use crate::ui::Ui;
use crate::{Error, Result};

const API_LATEST: &str = "https://api.github.com/repos/Lexy0825/Sync-Git/releases/latest";

#[cfg(windows)]
const BIN_NAME: &str = "gsync.exe";
#[cfg(not(windows))]
const BIN_NAME: &str = "gsync";

#[derive(Debug, Clone, PartialEq)]
struct ReleaseAsset {
    name: String,
    url: String,
}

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

/// Platform keyword used in release asset names for this build.
fn platform_key() -> &'static str {
    #[cfg(windows)]
    {
        "windows"
    }
    #[cfg(target_os = "macos")]
    {
        "macos"
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        "linux"
    }
}

/// Pick the release asset for `platform` ("windows", "linux", "macos").
fn choose_asset_for<'a>(
    assets: &'a [ReleaseAsset],
    platform: &str,
) -> std::result::Result<&'a ReleaseAsset, String> {
    let exts: &[&str] = if platform == "windows" {
        &[".zip", ".exe"]
    } else {
        &[".tar.gz", ".zip"]
    };
    for ext in exts {
        if let Some(a) = assets.iter().find(|a| {
            let n = a.name.to_lowercase();
            n.contains(platform) && n.ends_with(ext)
        }) {
            return Ok(a);
        }
    }
    if let Some(a) = assets
        .iter()
        .find(|a| a.name.to_lowercase().contains(platform))
    {
        return Ok(a);
    }
    Err(format!(
        "Latest release has no asset for {}. Expected a name with '{}'.",
        platform, platform
    ))
}

fn choose_asset(assets: &[ReleaseAsset]) -> std::result::Result<&ReleaseAsset, String> {
    choose_asset_for(assets, platform_key())
}

fn version_from_tag(tag: &str) -> String {
    tag.trim().trim_start_matches(['v', 'V']).to_string()
}

fn version_from_output(output: &str) -> Option<String> {
    let mut parts = output.split_whitespace();
    let first = parts.next()?;
    if !first.eq_ignore_ascii_case("gsync") {
        return None;
    }
    parts.next().map(|s| s.to_string())
}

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

fn find_binary(dir: &Path) -> Option<PathBuf> {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        if let Ok(rd) = fs::read_dir(&current) {
            for entry in rd.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else if path
                    .file_name()
                    .map(|n| n.to_string_lossy().eq_ignore_ascii_case(BIN_NAME))
                    .unwrap_or(false)
                {
                    return Some(path);
                }
            }
        }
    }
    None
}

fn extract_zip(zip: &Path, dest: &Path) -> std::result::Result<(), String> {
    fs::create_dir_all(dest).map_err(|e| format!("Cannot create {}: {}", dest.display(), e))?;
    #[cfg(windows)]
    {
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
            return Ok(());
        }
        return Err(format!(
            "Cannot extract zip: {}",
            auth::compact(&String::from_utf8_lossy(&out.stderr))
        ));
    }
    #[cfg(not(windows))]
    {
        let out = Command::new("unzip")
            .args(["-q", "-o"])
            .arg(zip)
            .arg("-d")
            .arg(dest)
            .output()
            .map_err(|e| format!("Cannot run unzip: {}", e))?;
        if out.status.success() {
            return Ok(());
        }
        Err(format!(
            "Cannot extract zip: {}",
            auth::compact(&String::from_utf8_lossy(&out.stderr))
        ))
    }
}

fn extract_tar_gz(archive: &Path, dest: &Path) -> std::result::Result<(), String> {
    fs::create_dir_all(dest).map_err(|e| format!("Cannot create {}: {}", dest.display(), e))?;
    let out = Command::new("tar")
        .arg("-xzf")
        .arg(archive)
        .arg("-C")
        .arg(dest)
        .output()
        .map_err(|e| format!("Cannot run tar: {}", e))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "Cannot extract archive: {}",
            auth::compact(&String::from_utf8_lossy(&out.stderr))
        ))
    }
}

/// Replace the running executable: copy the new file next to it, rename the old one,
/// then move the new one in place. The old file is removed if the OS allows it.
fn install_binary(new_exe: &Path, current: &Path) -> std::result::Result<(), String> {
    let name = current
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "gsync".to_string());
    let staged = current.with_file_name(format!("{}.new", name));
    let old = current.with_file_name(format!("{}.old", name));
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

        let lower = asset.name.to_lowercase();
        let candidate = if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
            let extract_dir = tmp.join("extract");
            extract_tar_gz(&downloaded, &extract_dir).map_err(Error::Message)?;
            find_binary(&extract_dir).ok_or_else(|| {
                Error::Message(format!("{} not found inside the downloaded archive.", BIN_NAME))
            })?
        } else if lower.ends_with(".zip") {
            let extract_dir = tmp.join("extract");
            extract_zip(&downloaded, &extract_dir).map_err(Error::Message)?;
            find_binary(&extract_dir).ok_or_else(|| {
                Error::Message(format!("{} not found inside the downloaded zip.", BIN_NAME))
            })?
        } else {
            downloaded
        };

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if let Ok(meta) = fs::metadata(&candidate) {
                let mut perms = meta.permissions();
                perms.set_mode(perms.mode() | 0o755);
                let _ = fs::set_permissions(&candidate, perms);
            }
        }

        // Verify that the downloaded binary runs and reports the release version.
        let check = Command::new(&candidate)
            .arg("--version")
            .stdin(Stdio::null())
            .output()
            .map_err(|e| {
                Error::Message(format!("Downloaded {} cannot run: {}", BIN_NAME, e))
            })?;
        let out_text = String::from_utf8_lossy(&check.stdout).trim().to_string();
        let reported = version_from_output(&out_text).ok_or_else(|| {
            Error::Message(format!(
                "Unexpected version output from downloaded {}: '{}'",
                BIN_NAME, out_text
            ))
        })?;
        if reported != latest_version {
            return Err(Error::Message(format!(
                "Downloaded {} reports version {} but the release tag is {}.",
                BIN_NAME, reported, tag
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_release_and_picks_platform_asset() {
        let json = r#"{"tag_name":"v0.1.3","assets":[
            {"name":"gsync-linux-x64.tar.gz","browser_download_url":"https://example.com/l.tar.gz"},
            {"name":"gsync-macos-arm64.tar.gz","browser_download_url":"https://example.com/m.tar.gz"},
            {"name":"gsync-windows-x64.zip","browser_download_url":"https://example.com/w.zip"}
        ]}"#;
        let (tag, assets) = parse_release(json).unwrap();
        assert_eq!(tag, "v0.1.3");
        assert_eq!(
            choose_asset_for(&assets, "windows").unwrap().name,
            "gsync-windows-x64.zip"
        );
        assert_eq!(
            choose_asset_for(&assets, "linux").unwrap().name,
            "gsync-linux-x64.tar.gz"
        );
        assert_eq!(
            choose_asset_for(&assets, "macos").unwrap().name,
            "gsync-macos-arm64.tar.gz"
        );
        assert!(choose_asset_for(&[], "windows").is_err());
        assert!(choose_asset_for(&assets, "freebsd").is_err());
    }

    #[test]
    fn picks_exe_when_no_zip() {
        let assets = vec![ReleaseAsset {
            name: "gsync-windows-x64.exe".to_string(),
            url: "https://example.com/gsync.exe".to_string(),
        }];
        assert_eq!(
            choose_asset_for(&assets, "windows").unwrap().name,
            "gsync-windows-x64.exe"
        );
    }

    #[test]
    fn release_errors_are_reported() {
        assert!(parse_release(r#"{"message":"API rate limit exceeded"}"#).is_err());
        assert!(parse_release("not json").is_err());
        assert!(parse_release(r#"{"assets":[]}"#).is_err());
    }

    #[test]
    fn versions_are_compared_without_v() {
        assert_eq!(version_from_tag("v0.1.3"), "0.1.3");
        assert_eq!(version_from_tag("1.2.3"), "1.2.3");
        assert_eq!(
            version_from_output("gsync 0.1.3\n"),
            Some("0.1.3".to_string())
        );
        assert_eq!(version_from_output("something else"), None);
    }
}
