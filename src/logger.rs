use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const LOG_RETENTION_DAYS: i64 = 7;
const SECS_PER_DAY: u64 = 86_400;

/// Daily rolling file logger stored under the app data folder with 7-day retention.
pub struct FileLogger {
    logs_dir: PathBuf,
    last_cleanup_day: Option<i64>,
}

impl FileLogger {
    pub fn new(logs_dir: PathBuf) -> Self {
        let _ = fs::create_dir_all(&logs_dir);
        let now = now_unix_secs();
        let today_day = (now / SECS_PER_DAY) as i64;
        let logger = Self {
            logs_dir,
            last_cleanup_day: Some(today_day),
        };
        logger.cleanup_at_day(today_day, now);
        logger
    }

    pub fn log(&mut self, line: &str) {
        self.log_at_unix_secs(line, now_unix_secs());
    }

    pub fn total_size_bytes(&self) -> u64 {
        log_dir_size_bytes(&self.logs_dir)
    }

    pub fn clear_logs(&mut self) -> io::Result<()> {
        let entries = match fs::read_dir(&self.logs_dir) {
            Ok(entries) => entries,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(err) => return Err(err),
        };

        for entry in entries {
            let entry = entry?;
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if file_name.ends_with(".log") {
                fs::remove_file(path)?;
            }
        }

        Ok(())
    }

    pub fn log_at_unix_secs(&mut self, line: &str, unix_secs: u64) {
        let (year, month, day, hour, min, sec) = unix_secs_to_utc_parts(unix_secs);
        let today_day = (unix_secs / SECS_PER_DAY) as i64;

        if self.last_cleanup_day != Some(today_day) {
            self.cleanup_at_day(today_day, unix_secs);
            self.last_cleanup_day = Some(today_day);
        }

        if fs::create_dir_all(&self.logs_dir).is_err() {
            return;
        }

        let file_path = self
            .logs_dir
            .join(format!("{year:04}-{month:02}-{day:02}.log"));
        let Ok(mut file) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(file_path)
        else {
            return;
        };

        let _ = writeln!(
            file,
            "[{year:04}-{month:02}-{day:02} {hour:02}:{min:02}:{sec:02}Z] {line}"
        );
    }

    fn cleanup_at_day(&self, today_day: i64, now_unix_secs: u64) {
        let Ok(entries) = fs::read_dir(&self.logs_dir) else {
            return;
        };

        let max_age_secs = (LOG_RETENTION_DAYS as u64).saturating_mul(SECS_PER_DAY);

        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if !file_name.ends_with(".log") {
                continue;
            }

            let should_remove = if let Some(file_day) = parse_log_filename_day(file_name) {
                today_day.saturating_sub(file_day) >= LOG_RETENTION_DAYS
            } else {
                fs::metadata(&path)
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|mtime| mtime.duration_since(UNIX_EPOCH).ok())
                    .map(|dur| now_unix_secs.saturating_sub(dur.as_secs()) >= max_age_secs)
                    .unwrap_or(false)
            };

            if should_remove {
                let _ = fs::remove_file(path);
            }
        }
    }
}

/// Returns the combined byte size of all `.log` files inside `logs_dir`.
pub fn log_dir_size_bytes(logs_dir: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(logs_dir) else {
        return 0;
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let name = path.file_name()?.to_str()?;
            if !path.is_file() || !name.ends_with(".log") {
                return None;
            }
            fs::metadata(&path).ok().map(|m| m.len())
        })
        .sum()
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Converts Unix epoch seconds into UTC `(year, month, day, hour, minute, second)`.
/// Uses Howard Hinnant's civil-from-days algorithm.
pub fn unix_secs_to_utc_parts(unix_secs: u64) -> (i32, u8, u8, u8, u8, u8) {
    let days = (unix_secs / SECS_PER_DAY) as i64;
    let secs_of_day = unix_secs % SECS_PER_DAY;
    let hour = (secs_of_day / 3_600) as u8;
    let minute = ((secs_of_day % 3_600) / 60) as u8;
    let second = (secs_of_day % 60) as u8;

    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64; // [0, 146096]
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let d = doy - (153 * mp + 2) / 5 + 1; // [1, 31]
    let m = if mp < 10 { mp + 3 } else { mp - 9 }; // [1, 12]
    let year = y + if m <= 2 { 1 } else { 0 };

    (year as i32, m as u8, d as u8, hour, minute, second)
}

/// Converts a civil UTC date `(year, month, day)` into days since Unix epoch.
/// Uses Howard Hinnant's days-from-civil algorithm.
fn days_from_civil(year: i32, month: u8, day: u8) -> i64 {
    let y = year as i64 - if month <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64; // [0, 399]
    let m = month as u64;
    let d = day as u64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1; // [0, 365]
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy; // [0, 146096]
    era * 146_097 + doe as i64 - 719_468
}

/// Parses a `YYYY-MM-DD.log` filename into days since Unix epoch, validating calendar dates.
pub fn parse_log_filename_day(file_name: &str) -> Option<i64> {
    let stem = file_name.strip_suffix(".log")?;
    let bytes = stem.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }

    let year: i32 = stem[0..4].parse().ok()?;
    let month: u8 = stem[5..7].parse().ok()?;
    let day: u8 = stem[8..10].parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }

    let days = days_from_civil(year, month, day);
    if days < 0 {
        return None;
    }

    // Validate round-trip to reject impossible dates like 2026-02-29 or 2026-04-31.
    let (ry, rm, rd, _, _, _) = unix_secs_to_utc_parts((days as u64).saturating_mul(SECS_PER_DAY));
    if (ry, rm, rd) == (year, month, day) {
        Some(days)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;

    fn unique_temp_dir(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        env::temp_dir().join(format!(
            "amrp_log_test_{name}_{}_{nanos}",
            std::process::id()
        ))
    }

    #[test]
    fn formats_unix_timestamps_into_utc_dates_and_times() {
        assert_eq!(unix_secs_to_utc_parts(0), (1970, 1, 1, 0, 0, 0));

        // 2024-02-29 12:34:56 UTC (leap day)
        let leap_secs = (days_from_civil(2024, 2, 29) as u64) * SECS_PER_DAY + 12 * 3_600 + 34 * 60 + 56;
        assert_eq!(unix_secs_to_utc_parts(leap_secs), (2024, 2, 29, 12, 34, 56));

        // 2026-12-30 15:45:01 UTC
        let dec_secs = (days_from_civil(2026, 12, 30) as u64) * SECS_PER_DAY + 15 * 3_600 + 45 * 60 + 1;
        assert_eq!(unix_secs_to_utc_parts(dec_secs), (2026, 12, 30, 15, 45, 1));
    }

    #[test]
    fn parses_valid_log_filenames_and_rejects_invalid_ones() {
        assert_eq!(
            parse_log_filename_day("2026-12-30.log"),
            Some(days_from_civil(2026, 12, 30))
        );
        assert_eq!(parse_log_filename_day("2024-02-29.log"), Some(days_from_civil(2024, 2, 29)));
        assert_eq!(parse_log_filename_day("2026-02-29.log"), None);
        assert_eq!(parse_log_filename_day("2026-13-01.log"), None);
        assert_eq!(parse_log_filename_day("notes.txt"), None);
        assert_eq!(parse_log_filename_day("2026-12-30.txt"), None);
        assert_eq!(parse_log_filename_day("short.log"), None);
    }

    #[test]
    fn writes_daily_log_and_prunes_files_older_than_seven_days() {
        let dir = unique_temp_dir("retention");
        fs::create_dir_all(&dir).unwrap();

        let today_day = days_from_civil(2026, 12, 30);
        let name_for = |day_offset: i64| {
            let secs = ((today_day + day_offset) as u64) * SECS_PER_DAY;
            let (y, m, d, _, _, _) = unix_secs_to_utc_parts(secs);
            format!("{y:04}-{m:02}-{d:02}.log")
        };

        let old_8 = dir.join(name_for(-8));
        let old_7 = dir.join(name_for(-7));
        let keep_6 = dir.join(name_for(-6));
        let today = dir.join(name_for(0));
        let unrelated = dir.join("keep.txt");

        for p in [&old_8, &old_7, &keep_6, &today, &unrelated] {
            fs::write(p, "existing\n").unwrap();
        }

        let mut logger = FileLogger {
            logs_dir: dir.clone(),
            last_cleanup_day: None,
        };
        let now_secs = (today_day as u64) * SECS_PER_DAY + 10 * 3_600 + 20 * 60 + 30;
        logger.log_at_unix_secs("hello world", now_secs);

        assert!(!old_8.exists());
        assert!(!old_7.exists());
        assert!(keep_6.exists());
        assert!(today.exists());
        assert!(unrelated.exists());

        let content = fs::read_to_string(&today).unwrap();
        assert!(content.contains("[2026-12-30 10:20:30Z] hello world\n"));

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn computes_log_dir_size_and_clears_only_log_files() {
        let dir = unique_temp_dir("clear");
        fs::create_dir_all(&dir).unwrap();

        let log_a = dir.join("2026-12-29.log");
        let log_b = dir.join("2026-12-30.log");
        let unrelated = dir.join("keep.txt");

        fs::write(&log_a, "12345").unwrap();
        fs::write(&log_b, "abcdefg").unwrap();
        fs::write(&unrelated, "ignore-me").unwrap();

        let mut logger = FileLogger {
            logs_dir: dir.clone(),
            last_cleanup_day: None,
        };

        assert_eq!(logger.total_size_bytes(), 12);
        logger.clear_logs().unwrap();
        assert_eq!(logger.total_size_bytes(), 0);
        assert!(!log_a.exists());
        assert!(!log_b.exists());
        assert!(unrelated.exists());

        let _ = fs::remove_dir_all(dir);
    }
}
