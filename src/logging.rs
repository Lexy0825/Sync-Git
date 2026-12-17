use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_LOG_BYTES: u64 = 1_048_576; // 1 MiB

pub fn logs_dir(config_dir: &Path) -> PathBuf {
    config_dir.join("logs")
}

pub fn log_path(config_dir: &Path) -> PathBuf {
    logs_dir(config_dir).join("gsync.log")
}

/// Append one line to the log file. Never fails the caller.
pub fn log_event(config_dir: &Path, level: &str, message: &str) {
    let _ = log_event_inner(config_dir, level, message);
}

/// Same as `log_event`, but finds the config folder itself.
pub fn log_event_best_effort(level: &str, message: &str) {
    if let Ok(dir) = crate::config::config_dir() {
        log_event(&dir, level, message);
    }
}

fn log_event_inner(config_dir: &Path, level: &str, message: &str) -> std::io::Result<()> {
    let logs = logs_dir(config_dir);
    fs::create_dir_all(&logs)?;
    let path = log_path(config_dir);

    if let Ok(meta) = fs::metadata(&path) {
        if meta.len() > MAX_LOG_BYTES {
            let _ = fs::rename(&path, logs.join("gsync.log.1"));
        }
    }

    let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
    let one_line = message.split_whitespace().collect::<Vec<_>>().join(" ");
    writeln!(file, "[{}] [{}] {}", timestamp_utc(), level, one_line)?;
    Ok(())
}

/// Current UTC time as `YYYY-MM-DD HH:MM:SSZ`.
pub fn timestamp_utc() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format_utc(secs)
}

/// UTC timestamp `days` days ago, same format as `timestamp_utc`.
/// ISO-like UTC strings can be compared lexicographically for age checks.
pub fn utc_days_ago(days: u64) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format_utc(now.saturating_sub(days.saturating_mul(86_400)))
}

/// Current UTC time as `YYYYMMDD-HHMMSS` (used for snapshot ids).
pub fn timestamp_compact_utc() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    compact_utc(secs)
}

fn compact_utc(secs: u64) -> String {
    let full = format_utc(secs);
    let digits: String = full.chars().filter(|c| c.is_ascii_digit()).collect();
    format!("{}-{}", &digits[0..8], &digits[8..14])
}

fn format_utc(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let (y, m, d) = civil_from_days(days);
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}Z",
        y,
        m,
        d,
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

/// Days since 1970-01-01 to (year, month, day), UTC.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (y + if m <= 2 { 1 } else { 0 }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn converts_days_to_dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(10_957), (2000, 1, 1));
        assert_eq!(civil_from_days(19_712), (2023, 12, 21));
    }

    #[test]
    fn formats_utc_time() {
        assert_eq!(format_utc(0), "1970-01-01 00:00:00Z");
        assert_eq!(format_utc(86_400 + 3_661), "1970-01-02 01:01:01Z");
    }

    #[test]
    fn cutoff_is_in_the_past() {
        let now = timestamp_utc();
        let day_ago = utc_days_ago(1);
        let month_ago = utc_days_ago(30);
        assert_eq!(day_ago.len(), 20);
        assert!(month_ago < day_ago);
        assert!(day_ago < now);
        assert_eq!(utc_days_ago(0).len(), 20);
    }

    #[test]
    fn compact_timestamp_for_snapshot_ids() {
        assert_eq!(compact_utc(0), "19700101-000000");
        assert_eq!(compact_utc(86_400 + 3_661), "19700102-010101");
        let now = timestamp_compact_utc();
        assert_eq!(now.len(), 15);
        assert_eq!(now.chars().nth(8), Some('-'));
    }

    #[test]
    fn writes_log_lines() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "gsync-log-test-{}-{}",
            std::process::id(),
            nanos
        ));
        log_event(&dir, "INFO", "hello\nworld");
        let text = fs::read_to_string(log_path(&dir)).unwrap();
        assert!(text.contains("[INFO] hello world"));
        let _ = fs::remove_dir_all(&dir);
    }
}
