use std::process::Command;

/// Show a system toast notification. Never fails the caller: errors are ignored.
/// Set GSYNC_NO_NOTIFY=1 to skip notifications (tests, scripts).
pub fn toast(title: &str, body: &str) {
    if std::env::var_os("GSYNC_NO_NOTIFY").is_some() {
        return;
    }
    #[cfg(windows)]
    send_windows(title, body);
    #[cfg(target_os = "macos")]
    send_macos(title, body);
    #[cfg(all(unix, not(target_os = "macos")))]
    send_linux(title, body);
}

/// Escape text for XML and wrap it for the toast template.
fn xml_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// PowerShell toast script (Windows 10/11). Uses the built-in PowerShell AppID
/// so no shortcut or registry entry is needed.
#[cfg(any(windows, test))]
fn windows_toast_script(title: &str, body: &str) -> String {
    let t = xml_escape(title);
    let b = xml_escape(body);
    format!(
        "$ErrorActionPreference='SilentlyContinue'; \
[void][Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime]; \
[void][Windows.Data.Xml.Dom.XmlDocument, Windows.Data.Xml.Dom.XmlDocument, ContentType = WindowsRuntime]; \
$xml = New-Object Windows.Data.Xml.Dom.XmlDocument; \
$xml.LoadXml('<toast><visual><binding template=\"ToastText02\"><text id=\"1\">{t}</text><text id=\"2\">{b}</text></binding></visual></toast>'); \
$toast = New-Object Windows.UI.Notifications.ToastNotification $xml; \
[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier('{{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}}\\WindowsPowerShell\\v1.0\\powershell.exe').Show($toast)"
    )
}

#[cfg(any(windows, test))]
fn base64_utf16le(text: &str) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut bytes: Vec<u8> = Vec::with_capacity(text.len() * 2);
    for unit in text.encode_utf16() {
        bytes.push((unit & 0xff) as u8);
        bytes.push((unit >> 8) as u8);
    }
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

#[cfg(windows)]
fn send_windows(title: &str, body: &str) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let script = windows_toast_script(title, body);
    let encoded = base64_utf16le(&script);
    let _ = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-EncodedCommand",
            &encoded,
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
}

#[cfg(target_os = "macos")]
fn send_macos(title: &str, body: &str) {
    let _ = Command::new("osascript")
        .args([
            "-e",
            "on run argv",
            "-e",
            "display notification (item 2 of argv) with title (item 1 of argv)",
            "-e",
            "end run",
            title,
            body,
        ])
        .spawn();
}

#[cfg(all(unix, not(target_os = "macos")))]
fn send_linux(title: &str, body: &str) {
    let _ = Command::new("notify-send")
        .args(["--app-name=gsync", title, body])
        .spawn();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xml_escape_handles_markup() {
        assert_eq!(xml_escape("a & b <c>"), "a &amp; b &lt;c&gt;");
        assert_eq!(xml_escape("'x' \"y\""), "&apos;x&apos; &quot;y&quot;");
    }

    #[test]
    fn toast_script_contains_both_texts() {
        let script = windows_toast_script("gsync", "Sync complete: 1 synced");
        assert!(script.contains("<text id=\"1\">gsync</text>"));
        assert!(script.contains("<text id=\"2\">Sync complete: 1 synced</text>"));
        assert!(script.contains("ToastNotificationManager"));
    }

    #[test]
    fn base64_matches_known_values() {
        assert_eq!(base64_utf16le("A"), "QQA=");
        assert_eq!(base64_utf16le("AB"), "QQBCAA==");
        assert_eq!(base64_utf16le(""), "");
    }
}
