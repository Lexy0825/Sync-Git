use std::path::Path;
use std::process::Command;

pub const TASK_NAME: &str = "gsync sync";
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
pub fn startup_shortcut_script(exe: &Path) -> String {
    let exe_escaped = exe.display().to_string().replace('\'', "''");
    format!(
        "$dir = Join-Path $env:APPDATA 'Microsoft\\Windows\\Start Menu\\Programs\\Startup'; New-Item -ItemType Directory -Force -Path $dir | Out-Null; $ws = New-Object -ComObject WScript.Shell; $s = $ws.CreateShortcut((Join-Path $dir '{}')); $s.TargetPath = '{}'; $s.Arguments = 'sync --auto'; $s.WindowStyle = 7; $s.Description = 'gsync automatic sync at logon'; $s.Save(); Write-Output 'SAVED'",
        SHORTCUT_NAME, exe_escaped
    )
}

/// Create the Startup folder shortcut for the current user.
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

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Register auto-start at logon. Tries Task Scheduler first; if Windows denies it
/// (policy or missing rights), creates a shortcut in the user Startup folder instead.
/// Returns a short description of the method used.
pub fn register_autostart(exe: &Path) -> Result<&'static str, String> {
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

/// Add `dir` to the user PATH in the registry. Returns Ok(true) if added now,
/// Ok(false) if already present. New terminals see the change.
pub fn add_to_user_path(dir: &Path) -> Result<bool, String> {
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

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn startup_script_targets_exe_and_auto_mode() {
        let script = startup_shortcut_script(Path::new(r"C:\Tools\gsync\gsync.exe"));
        assert!(script.contains(r"C:\Tools\gsync\gsync.exe"));
        assert!(script.contains("gsync sync.lnk"));
        assert!(script.contains("sync --auto"));
        assert!(script.contains("Startup"));
    }

    #[test]
    fn on_path_check_does_not_panic() {
        let _ = is_on_path();
    }
}
