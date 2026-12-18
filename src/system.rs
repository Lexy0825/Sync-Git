use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::config;

#[cfg(windows)]
pub const TASK_NAME: &str = "gsync sync";
#[cfg(windows)]
pub const SHORTCUT_NAME: &str = "gsync sync.lnk";

/// True if a folder in PATH contains gsync (so the command works from any directory).
pub fn is_on_path() -> bool {
    let exe_name = if cfg!(windows) { "gsync.exe" } else { "gsync" };
    std::env::var_os("PATH")
        .map(|paths| {
            std::env::split_paths(&paths).any(|dir| dir.join(exe_name).is_file())
        })
        .unwrap_or(false)
}

/// Arguments for `schtasks`: create or replace the logon task that runs `<exe> sync --auto`.
#[cfg(windows)]
pub fn autostart_args(exe: &Path) -> Vec<String> {
    vec![
        "/Create".to_string(),
        "/TN".to_string(),
        TASK_NAME.to_string(),
        "/TR".to_string(),
        format!("\"{}\" sync --auto", exe.display()),
        "/SC".to_string(),
        "ONLOGON".to_string(),
        "/RL".to_string(),
        "LIMITED".to_string(),
        "/F".to_string(),
    ]
}

/// PowerShell script that creates a minimized shortcut to `<exe> sync --auto` in the Startup folder.
#[cfg(windows)]
pub fn startup_shortcut_script(exe: &Path) -> String {
    let exe_escaped = exe.display().to_string().replace('\'', "''");
    format!(
        "$dir = Join-Path $env:APPDATA 'Microsoft\\Windows\\Start Menu\\Programs\\Startup'; New-Item -ItemType Directory -Force -Path $dir | Out-Null; $ws = New-Object -ComObject WScript.Shell; $s = $ws.CreateShortcut((Join-Path $dir '{}')); $s.TargetPath = '{}'; $s.Arguments = 'sync --auto'; $s.WindowStyle = 7; $s.Description = 'gsync automatic sync at logon'; $s.Save(); Write-Output 'SAVED'",
        SHORTCUT_NAME, exe_escaped
    )
}

/// Create the Startup folder shortcut for the current user.
#[cfg(windows)]
pub fn create_startup_shortcut(exe: &Path) -> Result<(), String> {
    let out = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            &startup_shortcut_script(exe),
        ])
        .output()
        .map_err(|e| format!("Cannot run PowerShell: {}", e))?;
    if out.status.success() && String::from_utf8_lossy(&out.stdout).contains("SAVED") {
        return Ok(());
    }
    Err(format!(
        "PowerShell shortcut failed: {}",
        one_line(&String::from_utf8_lossy(&out.stderr))
    ))
}

/// Register the Task Scheduler task "gsync sync" for the current user (no admin needed).
#[cfg(windows)]
pub fn register_task(exe: &Path) -> Result<(), String> {
    let out = Command::new("schtasks")
        .args(autostart_args(exe))
        .output()
        .map_err(|e| format!("Cannot run schtasks: {}", e))?;
    if out.status.success() {
        return Ok(());
    }
    let stdout = one_line(&String::from_utf8_lossy(&out.stdout));
    let stderr = one_line(&String::from_utf8_lossy(&out.stderr));
    let detail = if stderr.is_empty() {
        stdout
    } else if stdout.is_empty() {
        stderr
    } else {
        format!("{} {}", stdout, stderr)
    };
    Err(format!("schtasks failed ({}): {}", out.status, detail))
}

#[cfg(windows)]
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Register auto-start at logon and return a short description of the method used.
///
/// Windows: Task Scheduler first, Startup folder shortcut as fallback.
/// Linux: systemd user service (`~/.config/systemd/user/gsync.service`,
/// enabled with `systemctl --user enable`); when systemd is not available
/// (containers, WSL without systemd, other init systems) it falls back to a
/// freedesktop autostart entry in `~/.config/autostart/gsync.desktop`,
/// which desktop environments run at login.
pub fn register_autostart(exe: &Path) -> Result<&'static str, String> {
    #[cfg(windows)]
    {
        match register_task(exe) {
            Ok(()) => Ok("Task Scheduler task \"gsync sync\""),
            Err(task_err) => match create_startup_shortcut(exe) {
                Ok(()) => Ok("Startup folder shortcut \"gsync sync.lnk\""),
                Err(short_err) => Err(format!(
                    "Task Scheduler: {} | Startup folder: {}",
                    task_err, short_err
                )),
            },
        }
    }
    #[cfg(not(windows))]
    {
        register_autostart_linux(exe)
    }
}

/// XDG config home: `$XDG_CONFIG_HOME` or `~/.config`.
#[cfg(not(windows))]
fn xdg_config_home() -> Result<PathBuf, String> {
    if let Some(v) = std::env::var_os("XDG_CONFIG_HOME") {
        let p = PathBuf::from(&v);
        if p.is_absolute() {
            return Ok(p);
        }
    }
    config::home_dir()
        .map(|h| h.join(".config"))
        .ok_or_else(|| "HOME is not set, cannot find the config folder.".to_string())
}

/// systemd user unit that runs `<exe> sync --auto` at login.
pub fn systemd_unit(exe: &Path) -> String {
    format!(
        "[Unit]\nDescription=gsync automatic sync at login\nAfter=network-online.target\nWants=network-online.target\n\n[Service]\nType=oneshot\nExecStart=\"{}\" sync --auto\n\n[Install]\nWantedBy=default.target\n",
        exe.display()
    )
}

/// Freedesktop autostart entry that runs `<exe> sync --auto` at login.
pub fn desktop_entry(exe: &Path) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=gsync sync\nComment=gsync automatic sync at login\nExec=\"{}\" sync --auto\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
        exe.display()
    )
}

#[cfg(not(windows))]
fn register_autostart_linux(exe: &Path) -> Result<&'static str, String> {
    let cfg_home = xdg_config_home()?;
    let unit_dir = cfg_home.join("systemd").join("user");
    let unit_path = unit_dir.join("gsync.service");
    let write_unit = (|| -> Result<(), String> {
        fs::create_dir_all(&unit_dir)
            .map_err(|e| format!("Cannot create {}: {}", unit_dir.display(), e))?;
        fs::write(&unit_path, systemd_unit(exe))
            .map_err(|e| format!("Cannot write {}: {}", unit_path.display(), e))
    })();
    if let Ok(()) = write_unit {
        let reload = Command::new("systemctl")
            .args(["--user", "daemon-reload"])
            .output();
        if let Ok(out) = reload {
            if out.status.success() {
                let enable = Command::new("systemctl")
                    .args(["--user", "enable", "gsync.service"])
                    .output();
                if let Ok(out) = enable {
                    if out.status.success() {
                        return Ok("systemd user service \"gsync.service\"");
                    }
                }
            }
        }
    }
    // No working systemd user session: desktop autostart entry instead.
    // Remove the unit we just wrote so the two never run side by side later.
    let _ = fs::remove_file(&unit_path);
    let auto_dir = cfg_home.join("autostart");
    fs::create_dir_all(&auto_dir)
        .map_err(|e| format!("Cannot create {}: {}", auto_dir.display(), e))?;
    let entry_path = auto_dir.join("gsync.desktop");
    fs::write(&entry_path, desktop_entry(exe))
        .map_err(|e| format!("Cannot write {}: {}", entry_path.display(), e))?;
    Ok("autostart entry \"~/.config/autostart/gsync.desktop\"")
}

/// Make `gsync` runnable from any folder. Returns Ok(true) if changed now,
/// Ok(false) if it was already in place. New terminals see the change.
///
/// Windows: adds `dir` to the user PATH in the registry.
/// Linux: there is no user PATH registry to edit, and shell rc files are the
/// user's own territory, so instead gsync links the executable into
/// `~/.local/bin` (already on PATH on most distributions). An existing
/// different file there is never overwritten.
pub fn add_to_user_path(dir: &Path) -> Result<bool, String> {
    #[cfg(windows)]
    {
        add_to_user_path_windows(dir)
    }
    #[cfg(not(windows))]
    {
        add_to_user_path_linux(dir)
    }
}

#[cfg(windows)]
fn add_to_user_path_windows(dir: &Path) -> Result<bool, String> {

    let dir_str = dir.display().to_string();
    let escaped = dir_str.replace('\'', "''");
    let script = format!(
        "$d='{}'; $p=[Environment]::GetEnvironmentVariable('Path','User'); if ($null -eq $p) {{ $p='' }}; $parts=@($p -split ';' | Where-Object {{ $_ -ne '' }}); if ($parts -contains $d) {{ Write-Output 'PRESENT' }} else {{ $np=(@($parts) + $d) -join ';'; [Environment]::SetEnvironmentVariable('Path', $np, 'User'); Write-Output 'ADDED' }}",
        escaped
    );
    let out = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .output()
        .map_err(|e| format!("Cannot run PowerShell: {}", e))?;
    if !out.status.success() {
        return Err(format!(
            "PowerShell failed: {}",
            one_line(&String::from_utf8_lossy(&out.stderr))
        ));
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    if stdout.contains("ADDED") {
        Ok(true)
    } else if stdout.contains("PRESENT") {
        Ok(false)
    } else {
        Err(format!(
            "Unexpected PowerShell output: {}",
            one_line(&stdout)
        ))
    }
}

#[cfg(not(windows))]
fn add_to_user_path_linux(dir: &Path) -> Result<bool, String> {
    let exe = dir.join("gsync");
    if !exe.is_file() {
        return Err(format!("No gsync executable found in {}", dir.display()));
    }
    let home = config::home_dir()
        .ok_or_else(|| "HOME is not set, cannot find ~/.local/bin.".to_string())?;
    let bin = home.join(".local").join("bin");
    fs::create_dir_all(&bin)
        .map_err(|e| format!("Cannot create {}: {}", bin.display(), e))?;
    let link = bin.join("gsync");
    if let Ok(target) = fs::read_link(&link) {
        if target == exe {
            return Ok(false);
        }
        return Err(format!(
            "{} already links to {}. Remove it first if you want gsync to replace it.",
            link.display(),
            target.display()
        ));
    }
    if link.exists() {
        return Err(format!(
            "{} already exists and is not a symlink. Remove it first if you want gsync to replace it.",
            link.display()
        ));
    }
    std::os::unix::fs::symlink(&exe, &link)
        .map_err(|e| format!("Cannot link {}: {}", link.display(), e))?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn autostart_args_include_exe_and_auto_mode() {
        let exe = Path::new(r"C:\Tools\gsync\gsync.exe");
        let args = autostart_args(exe);
        assert_eq!(args[0], "/Create");
        assert!(args.contains(&"gsync sync".to_string()));
        assert!(args.contains(&"ONLOGON".to_string()));
        assert!(args.contains(&"LIMITED".to_string()));
        let tr = args.iter().find(|a| a.contains("sync --auto")).unwrap();
        assert_eq!(tr, r#""C:\Tools\gsync\gsync.exe" sync --auto"#);
    }

    #[cfg(windows)]
    #[test]
    fn startup_script_targets_exe_and_auto_mode() {
        let script = startup_shortcut_script(Path::new(r"C:\Tools\gsync\gsync.exe"));
        assert!(script.contains(r"C:\Tools\gsync\gsync.exe"));
        assert!(script.contains("gsync sync.lnk"));
        assert!(script.contains("sync --auto"));
        assert!(script.contains("Startup"));
    }

    #[test]
    fn systemd_unit_runs_auto_sync_at_login() {
        let unit = systemd_unit(Path::new("/home/leon/.local/bin/gsync"));
        assert!(unit.contains("ExecStart=\"/home/leon/.local/bin/gsync\" sync --auto"));
        assert!(unit.contains("WantedBy=default.target"));
        assert!(unit.contains("Type=oneshot"));
    }

    #[test]
    fn desktop_entry_runs_auto_sync_at_login() {
        let entry = desktop_entry(Path::new("/home/leon/.local/bin/gsync"));
        assert!(entry.contains("[Desktop Entry]"));
        assert!(entry.contains("Exec=\"/home/leon/.local/bin/gsync\" sync --auto"));
        assert!(entry.contains("Terminal=false"));
    }

    #[test]
    fn on_path_check_does_not_panic() {
        let _ = is_on_path();
    }
}
