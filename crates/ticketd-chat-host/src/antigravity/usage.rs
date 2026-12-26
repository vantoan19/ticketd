//! Official Antigravity CLI status (`agy login --status`) and usage (`agy usage --json`)
//! probes. Stdout and stderr are classified and parsed strictly in memory and never logged
//! because `agy login --status` includes the signed-in email address (ADR 0017).

use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;

use crate::install::parse_version;
use crate::stdio::run_probe;
use crate::{CHECK_TIMEOUT, HarnessUsage, LoginState, UsageState, UsageWindow};

pub(super) const USAGE_MINIMUM_VERSION: (u64, u64, u64) = (1, 5, 22);
const USAGE_PROBE_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_STATUS_OUTPUT_BYTES: usize = 64 * 1024;
const MAX_USAGE_OUTPUT_BYTES: usize = 256 * 1024;

pub(super) fn supports_usage_command(version: &str) -> bool {
    parse_version(version).is_some_and(|found| found >= USAGE_MINIMUM_VERSION)
}

/// Checks whether the user is signed in to Antigravity without starting ACP.
pub(super) async fn probe_login_status(executable: &Path) -> LoginState {
    let Ok(output) = run_probe(
        executable,
        &["login", "--status"],
        &[super::DISABLE_AUTO_UPDATE],
        CHECK_TIMEOUT,
        MAX_STATUS_OUTPUT_BYTES,
    )
    .await
    else {
        return LoginState::Unknown;
    };
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    parse_login_status(output.exit_code, &stdout, &stderr)
}

/// Reads quota groups from `agy usage --json` on `agy >= 1.5.22`. Older CLIs return
/// `NotReported` immediately with no `-p /usage` fallback (ADR 0060).
pub(super) async fn probe_usage(executable: &Path, version: &str) -> HarnessUsage {
    if !supports_usage_command(version) {
        return HarnessUsage::empty(UsageState::NotReported);
    }
    let Ok(output) = run_probe(
        executable,
        &["usage", "--json"],
        &[super::DISABLE_AUTO_UPDATE],
        USAGE_PROBE_TIMEOUT,
        MAX_USAGE_OUTPUT_BYTES,
    )
    .await
    else {
        return HarnessUsage::empty(UsageState::Unavailable);
    };
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    if output.exit_code != Some(0) {
        let combined = format!("{stdout}\n{stderr}").to_ascii_lowercase();
        let state = if is_signed_out_text(&combined) {
            UsageState::SignedOut
        } else {
            UsageState::Unavailable
        };
        return HarnessUsage::empty(state);
    }
    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    parse_usage_json(&stdout, now_secs)
}

fn is_signed_out_text(lower: &str) -> bool {
    lower.contains("not signed in")
        || lower.contains("not logged in")
        || lower.contains("signed out")
        || lower.contains("login required")
        || lower.contains("unauthenticated")
}

fn is_unsupported_flag_text(lower: &str) -> bool {
    lower.contains("unknown flag")
        || lower.contains("unknown command")
        || lower.contains("invalid flag")
        || lower.contains("unexpected argument")
        || lower.contains("unrecognized")
        || lower.contains("usage:")
}

pub(super) fn parse_login_status(exit_code: Option<i32>, stdout: &str, stderr: &str) -> LoginState {
    let combined = format!("{stdout}\n{stderr}").to_ascii_lowercase();
    match exit_code {
        Some(0) => {
            if combined.contains("not signed in")
                || combined.contains("not logged in")
                || combined.contains("signed out")
            {
                LoginState::SignedOut
            } else {
                LoginState::SignedIn
            }
        }
        Some(1) => {
            if is_unsupported_flag_text(&combined) {
                LoginState::Unknown
            } else {
                LoginState::SignedOut
            }
        }
        _ => LoginState::Unknown,
    }
}

pub(super) fn parse_usage_json(raw: &str, now_secs: u64) -> HarnessUsage {
    let Ok(root) = serde_json::from_str::<Value>(raw) else {
        return HarnessUsage::empty(UsageState::Unavailable);
    };
    if let Some(status) = root.get("status").and_then(Value::as_str)
        && !status.eq_ignore_ascii_case("SUCCESS")
    {
        let text = [
            root.get("response").and_then(Value::as_str),
            root.get("error").and_then(Value::as_str),
            root.pointer("/error/message").and_then(Value::as_str),
            root.get("message").and_then(Value::as_str),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join("\n")
        .to_ascii_lowercase();
        let state = if is_signed_out_text(&text) {
            UsageState::SignedOut
        } else {
            UsageState::Unavailable
        };
        return HarnessUsage::empty(state);
    }
    let Some(groups) = root
        .pointer("/command/data/groups")
        .or_else(|| root.pointer("/data/groups"))
        .or_else(|| root.get("groups"))
        .and_then(Value::as_array)
    else {
        return HarnessUsage::empty(UsageState::NotReported);
    };

    let mut windows = Vec::new();
    for group in groups {
        let group_prefix = group
            .get("name")
            .and_then(Value::as_str)
            .map(clean_group_name)
            .unwrap_or("");
        let Some(buckets) = group.get("buckets").and_then(Value::as_array) else {
            continue;
        };
        for bucket in buckets {
            let Some(used_percent) = bucket_used_percent(bucket) else {
                continue;
            };
            let resets_at = parse_bucket_reset(bucket);
            // Untouched buckets carry null/empty/epoch-0 resets and stay visible with `resets_at: None`.
            if resets_at.is_some_and(|reset| reset <= now_secs) {
                continue;
            }
            let window_label = bucket_window_label(bucket);
            let label = if group_prefix.is_empty() {
                window_label
            } else {
                format!("{group_prefix} {window_label}")
            };
            windows.push(UsageWindow {
                label,
                used_percent,
                resets_at,
                // Antigravity quota groups cover multiple models, not one model ID or the whole account.
                scope: None,
            });
        }
    }

    if windows.is_empty() {
        return HarnessUsage::empty(UsageState::NotReported);
    }
    HarnessUsage {
        state: UsageState::Reported,
        identity: None,
        account: None,
        plan: None,
        read_at: Some(now_secs),
        windows,
    }
}

/// Strips an ASCII suffix ignoring ASCII case without risking a UTF-8 char-boundary panic.
fn strip_ascii_suffix_ignore_case<'a>(text: &'a str, suffix: &str) -> Option<&'a str> {
    let bytes = text.as_bytes();
    let suffix_bytes = suffix.as_bytes();
    let start = bytes.len().checked_sub(suffix_bytes.len())?;
    if !bytes[start..].eq_ignore_ascii_case(suffix_bytes) {
        return None;
    }
    // An ASCII suffix match guarantees `start` lies on a valid UTF-8 boundary.
    text.get(..start)
}

fn clean_group_name(name: &str) -> &str {
    let trimmed = name.trim();
    strip_ascii_suffix_ignore_case(trimmed, " models")
        .map(str::trim_end)
        .filter(|prefix| !prefix.is_empty())
        .unwrap_or(trimmed)
}

fn bucket_used_percent(bucket: &Value) -> Option<f64> {
    if let Some(frac) = bucket.get("remaining_fraction").and_then(Value::as_f64)
        && frac.is_finite()
        && (0.0..=1.0).contains(&frac)
    {
        return Some((((1.0 - frac) * 1000.0).round() / 10.0).clamp(0.0, 100.0));
    }
    if let Some(used) = bucket.get("used_percent").and_then(Value::as_f64)
        && used.is_finite()
        && (0.0..=100.0).contains(&used)
    {
        return Some(used);
    }
    if let Some(rem) = bucket.get("remaining_percent").and_then(Value::as_f64)
        && rem.is_finite()
        && (0.0..=100.0).contains(&rem)
    {
        return Some((((100.0 - rem) * 10.0).round() / 10.0).clamp(0.0, 100.0));
    }
    None
}

fn parse_bucket_reset(bucket: &Value) -> Option<u64> {
    let value = bucket
        .get("reset_time")
        .filter(|value| !value.is_null())
        .or_else(|| bucket.get("resets_at"))?;
    let parsed = if let Some(text) = value.as_str() {
        parse_rfc3339_unix_secs(text.trim())?
    } else {
        u64::try_from(crate::reset_time(value)?).ok()?
    };
    (parsed > 0).then_some(parsed)
}

fn bucket_window_label(bucket: &Value) -> String {
    let window = bucket
        .get("window")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if let Some(window) = window {
        match window.to_ascii_lowercase().as_str() {
            "5h" | "five_hour" | "five-hour" => return "5h".to_owned(),
            "weekly" | "week" | "7d" => return "Weekly".to_owned(),
            _ => {}
        }
    }
    if let Some(name) = bucket
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        for suffix in [" limit remaining", " remaining"] {
            if let Some(prefix) = strip_ascii_suffix_ignore_case(name, suffix)
                .map(str::trim_end)
                .filter(|prefix| !prefix.is_empty())
            {
                return prefix.to_owned();
            }
        }
        return name.to_owned();
    }
    window.unwrap_or("Quota").to_owned()
}

/// Parses an RFC 3339 timestamp (`YYYY-MM-DDTHH:MM:SS[.frac](Z|±HH:MM)`) into Unix seconds
/// without pulling in a date crate. Returns `None` for non-ASCII, invalid, or pre-epoch inputs
/// (pre-epoch timestamps are treated as absent resets, matching epoch-0 untouched buckets).
pub(super) fn parse_rfc3339_unix_secs(input: &str) -> Option<u64> {
    if !input.is_ascii() {
        return None;
    }
    let bytes = input.as_bytes();
    if bytes.len() < 20 || bytes.get(4)? != &b'-' || bytes.get(7)? != &b'-' {
        return None;
    }
    let sep = *bytes.get(10)?;
    if sep != b'T' && sep != b't' && sep != b' ' {
        return None;
    }
    if bytes.get(13)? != &b':' || bytes.get(16)? != &b':' {
        return None;
    }
    let year: i64 = parse_digits(&input[0..4])?;
    let month: u32 = parse_digits(&input[5..7])?;
    let day: u32 = parse_digits(&input[8..10])?;
    let hour: u32 = parse_digits(&input[11..13])?;
    let minute: u32 = parse_digits(&input[14..16])?;
    let second: u32 = parse_digits(&input[17..19])?;
    if !(1..=12).contains(&month) || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let max_day = days_in_month(year, month);
    if day < 1 || day > max_day {
        return None;
    }
    let mut rest = &input[19..];
    if let Some(after_dot) = rest.strip_prefix('.') {
        let digits = after_dot.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            return None;
        }
        rest = &after_dot[digits..];
    }
    let offset_secs: i64 = if rest.eq_ignore_ascii_case("Z") {
        0
    } else if rest.len() == 6 && (rest.starts_with('+') || rest.starts_with('-')) {
        let sign = if rest.starts_with('+') { 1_i64 } else { -1_i64 };
        if rest.as_bytes().get(3)? != &b':' {
            return None;
        }
        let off_h: i64 = parse_digits(&rest[1..3])?;
        let off_m: i64 = parse_digits(&rest[4..6])?;
        if off_h > 23 || off_m > 59 {
            return None;
        }
        sign * (off_h * 3600 + off_m * 60)
    } else {
        return None;
    };
    if second == 60 && !(hour == 23 && minute == 59 && offset_secs == 0) {
        return None;
    }

    let days = days_from_civil(year, month, day);
    let local_secs = days
        .checked_mul(86_400)?
        .checked_add(i64::from(hour) * 3600 + i64::from(minute) * 60 + i64::from(second))?;
    let utc_secs = local_secs.checked_sub(offset_secs)?;
    u64::try_from(utc_secs)
        .ok()
        .filter(|&secs| secs <= ticketd_core::CHAT_RESET_TIME_MAX as u64)
}

fn parse_digits<T: std::str::FromStr>(slice: &str) -> Option<T> {
    if !slice.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    slice.parse().ok()
}

fn is_leap_year(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => 0,
    }
}

/// Howard Hinnant's civil-from-days inverse: returns days since 1970-01-01.
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let adjusted_year = year - i64::from(month <= 2);
    let era = if adjusted_year >= 0 {
        adjusted_year
    } else {
        adjusted_year - 399
    } / 400;
    let yoe = adjusted_year - era * 400;
    let m = i64::from(month);
    let mp = m + if m > 2 { -3 } else { 9 };
    let doy = (153 * mp + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    #[test]
    fn login_status_maps_exit_codes_and_output_safely() {
        assert_eq!(
            parse_login_status(
                Some(0),
                "Signed in as user@example.test (Google OAuth).",
                ""
            ),
            LoginState::SignedIn
        );
        assert_eq!(
            parse_login_status(Some(0), "Not signed in.", ""),
            LoginState::SignedOut
        );
        assert_eq!(
            parse_login_status(Some(1), "Not signed in", ""),
            LoginState::SignedOut
        );
        assert_eq!(
            parse_login_status(Some(1), "", "error: unknown flag --status"),
            LoginState::Unknown
        );
        assert_eq!(
            parse_login_status(Some(1), "", "error: invalid flag --status"),
            LoginState::Unknown
        );
        assert_eq!(
            parse_login_status(Some(1), "", "unexpected argument '--status'"),
            LoginState::Unknown
        );
        assert_eq!(parse_login_status(Some(2), "", ""), LoginState::Unknown);
        assert_eq!(parse_login_status(None, "", ""), LoginState::Unknown);
    }

    #[test]
    fn usage_command_requires_version_1_5_22_or_newer() {
        for older in ["1.5.2", "1.5.21", "agy 1.5.21", "unknown", ""] {
            assert!(!supports_usage_command(older), "{older}");
        }
        for supported in ["1.5.22", "agy 1.5.22", "1.6.3"] {
            assert!(supports_usage_command(supported), "{supported}");
        }
    }

    #[tokio::test]
    async fn probe_usage_returns_not_reported_below_1_5_22_without_spawning() {
        let missing = Path::new("/nonexistent/agy-should-not-run");
        let usage = probe_usage(missing, "1.5.21").await;
        assert_eq!(usage.state, UsageState::NotReported);
        assert!(usage.windows.is_empty());
    }

    #[test]
    fn non_ascii_inputs_never_panic_during_parsing() {
        assert_eq!(clean_group_name("xéééé"), "xéééé");
        assert_eq!(
            bucket_window_label(&serde_json::json!({"name": "aéxxxxxxxxxxxxxxx"})),
            "aéxxxxxxxxxxxxxxx"
        );
        assert_eq!(
            bucket_window_label(&serde_json::json!({"name": "éxxxxxxxxx"})),
            "éxxxxxxxxx"
        );
        assert_eq!(
            bucket_window_label(&serde_json::json!({"name": "日本語クオータ"})),
            "日本語クオータ"
        );
        assert_eq!(parse_rfc3339_unix_secs("2026-12-25T00:00:€Z"), None);
        assert_eq!(parse_rfc3339_unix_secs("2026-12-25T00:00:0éZ"), None);
        let non_ascii_json = r#"{
            "status": "SUCCESS",
            "command": {
                "data": {
                    "groups": [{
                        "name": "xéééé",
                        "buckets": [{
                            "name": "日本語クオータ",
                            "remaining_fraction": 0.5,
                            "reset_time": "2026-12-25T00:00:€Z"
                        }]
                    }]
                }
            }
        }"#;
        let parsed = parse_usage_json(non_ascii_json, 100);
        assert_eq!(parsed.state, UsageState::Reported);
        assert_eq!(parsed.windows[0].resets_at, None);
    }

    #[test]
    fn rfc3339_parser_handles_utc_offsets_leap_years_and_boundaries() {
        assert_eq!(parse_rfc3339_unix_secs("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(
            parse_rfc3339_unix_secs("1970-01-01T00:00:00+00:00"),
            Some(0)
        );
        assert_eq!(parse_rfc3339_unix_secs("1969-12-31T23:59:59Z"), None);
        assert_eq!(
            parse_rfc3339_unix_secs("2024-02-29T12:00:00Z"),
            Some(1_709_208_000)
        );
        assert_eq!(
            parse_rfc3339_unix_secs("2024-02-29T19:00:00+07:00"),
            Some(1_709_208_000)
        );
        assert_eq!(
            parse_rfc3339_unix_secs("2024-02-29T07:00:00.250-05:00"),
            Some(1_709_208_000)
        );
        assert_eq!(parse_rfc3339_unix_secs("2023-02-29T00:00:00Z"), None);
        assert_eq!(parse_rfc3339_unix_secs("2026-12-25T12:34:60Z"), None);
        assert_eq!(
            parse_rfc3339_unix_secs("2016-12-31T23:59:60Z"),
            Some(1_483_228_800)
        );
        assert_eq!(
            parse_rfc3339_unix_secs("9999-12-31T23:59:59Z"),
            Some(ticketd_core::CHAT_RESET_TIME_MAX as u64)
        );
        assert_eq!(parse_rfc3339_unix_secs(""), None);
    }

    #[test]
    fn parse_usage_json_maps_groups_filters_epoch_zero_and_drops_expired_resets() {
        let now = parse_rfc3339_unix_secs("2026-12-25T00:00:00Z").unwrap();
        let raw = r#"{
            "status": "SUCCESS",
            "command": {
                "name": "usage",
                "data": {
                    "groups": [
                        {
                            "name": "Gemini Models",
                            "buckets": [
                                {
                                    "id": "g-week",
                                    "name": "Weekly Limit Remaining",
                                    "window": "weekly",
                                    "remaining_fraction": 0.96,
                                    "reset_time": "2026-12-29T16:30:50Z"
                                },
                                {
                                    "id": "g-5h",
                                    "name": "Five Hour Limit Remaining",
                                    "window": "5h",
                                    "remaining_fraction": 0.85,
                                    "reset_time": "2026-12-25T05:10:01Z"
                                },
                                {
                                    "id": "g-expired",
                                    "name": "Expired Bucket",
                                    "window": "5h",
                                    "remaining_fraction": 0.5,
                                    "reset_time": "2026-12-24T23:59:59Z"
                                }
                            ]
                        },
                        {
                            "name": "Claude and GPT models",
                            "buckets": [
                                {
                                    "id": "c-week",
                                    "name": "Weekly Limit Remaining",
                                    "window": "weekly",
                                    "remaining_fraction": 1.0,
                                    "reset_time": "1970-01-01T00:00:00Z"
                                },
                                {
                                    "id": "c-5h",
                                    "name": "Five Hour Limit Remaining",
                                    "window": "5h",
                                    "remaining_fraction": 1.0,
                                    "reset_time": null,
                                    "resets_at": "2026-12-26T00:00:00Z"
                                }
                            ]
                        }
                    ]
                }
            }
        }"#;

        let usage = parse_usage_json(raw, now);
        assert_eq!(usage.state, UsageState::Reported);
        assert_eq!(usage.read_at, Some(now));
        let summary: Vec<_> = usage
            .windows
            .iter()
            .map(|w| (w.label.as_str(), w.used_percent, w.resets_at))
            .collect();
        assert_eq!(
            summary,
            vec![
                (
                    "Gemini Weekly",
                    4.0,
                    parse_rfc3339_unix_secs("2026-12-29T16:30:50Z")
                ),
                (
                    "Gemini 5h",
                    15.0,
                    parse_rfc3339_unix_secs("2026-12-25T05:10:01Z")
                ),
                ("Claude and GPT Weekly", 0.0, None),
                (
                    "Claude and GPT 5h",
                    0.0,
                    parse_rfc3339_unix_secs("2026-12-26T00:00:00Z")
                ),
            ]
        );
        assert!(usage.windows.iter().all(|w| w.scope.is_none()));
    }

    #[test]
    fn parse_usage_json_maps_auth_and_error_states() {
        assert_eq!(
            parse_usage_json("not json", 100).state,
            UsageState::Unavailable
        );
        assert_eq!(
            parse_usage_json(r#"{"status":"ERROR","message":"Not signed in"}"#, 100).state,
            UsageState::SignedOut
        );
        assert_eq!(
            parse_usage_json(
                r#"{"status":"ERROR","error":{"message":"Authentication signed out"}}"#,
                100
            )
            .state,
            UsageState::SignedOut
        );
        assert_eq!(
            parse_usage_json(r#"{"status":"ERROR","message":"Temporary error"}"#, 100).state,
            UsageState::Unavailable
        );
        assert_eq!(
            parse_usage_json(
                r#"{"status":"SUCCESS","command":{"data":{"groups":[]}}}"#,
                100
            )
            .state,
            UsageState::NotReported
        );
    }

    #[tokio::test]
    async fn run_probe_enforces_env_exit_code_overflow_timeout_and_cancellation() {
        use std::io::Write;

        const CHILD: &str = "TICKETD_TEST_AGY_PROBE_CHILD";
        const READY: &str = "TICKETD_TEST_AGY_PROBE_READY";
        const TEST: &str = "antigravity::usage::tests::run_probe_enforces_env_exit_code_overflow_timeout_and_cancellation";
        if let Some(mode) = std::env::var_os(CHILD) {
            match mode.to_str().unwrap_or("") {
                "ok" => {
                    assert_eq!(
                        std::env::var(super::super::DISABLE_AUTO_UPDATE.0).as_deref(),
                        Ok("true")
                    );
                    let mut out = std::io::stdout();
                    out.write_all(b"ok-output").unwrap();
                    out.flush().unwrap();
                }
                "overflow" => {
                    let mut out = std::io::stdout();
                    out.write_all(&vec![b'x'; 2048]).unwrap();
                    out.flush().unwrap();
                }
                "hang" => {
                    std::thread::sleep(Duration::from_secs(30));
                }
                "hang-marker" => {
                    let addr = std::env::var(READY).expect("ready addr must be set");
                    let _stream = std::net::TcpStream::connect(addr).expect("connect to parent");
                    std::thread::sleep(Duration::from_secs(30));
                }
                "exit-signed-out" => {
                    let mut err = std::io::stderr();
                    err.write_all(b"Not signed in\n").unwrap();
                    err.flush().unwrap();
                    std::process::exit(1);
                }
                other => panic!("unexpected child mode: {other}"),
            }
            return;
        }

        let exe = std::env::current_exe().unwrap();
        let ok = run_probe(
            &exe,
            &["--exact", TEST, "--nocapture"],
            &[(CHILD, "ok"), super::super::DISABLE_AUTO_UPDATE],
            Duration::from_secs(10),
            64 * 1024,
        )
        .await
        .expect("ok child should succeed");
        assert_eq!(ok.exit_code, Some(0));
        assert!(String::from_utf8_lossy(&ok.stdout).contains("ok-output"));

        let signed_out = run_probe(
            &exe,
            &["--exact", TEST, "--nocapture"],
            &[(CHILD, "exit-signed-out")],
            Duration::from_secs(10),
            64 * 1024,
        )
        .await
        .expect("non-zero child should still return ProbeOutput");
        assert_eq!(signed_out.exit_code, Some(1));
        assert!(
            String::from_utf8_lossy(&signed_out.stderr)
                .to_ascii_lowercase()
                .contains("not signed in")
        );

        let overflow = run_probe(
            &exe,
            &["--exact", TEST, "--nocapture"],
            &[(CHILD, "overflow")],
            Duration::from_secs(10),
            1024,
        )
        .await;
        assert!(overflow.is_err(), "oversized stdout must fail");

        let started = std::time::Instant::now();
        let timed_out = run_probe(
            &exe,
            &["--exact", TEST, "--nocapture"],
            &[(CHILD, "hang")],
            Duration::from_millis(250),
            64 * 1024,
        )
        .await;
        assert!(timed_out.is_err(), "hanging child must time out");
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "timeout must kill child promptly"
        );

        // Wait until the child connects to a test-owned loopback socket, drop the
        // in-flight future, and confirm the OS closes the socket (child terminated).
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let ready_addr = listener.local_addr().unwrap().to_string();
        let hang_env = [(CHILD, "hang-marker"), (READY, ready_addr.as_str())];
        let mut child_stream = {
            let probe = Box::pin(run_probe(
                &exe,
                &["--exact", TEST, "--nocapture"],
                &hang_env,
                Duration::from_secs(30),
                64 * 1024,
            ));
            tokio::select! {
                _ = probe => panic!("hanging child should not finish before cancel"),
                accepted = tokio::time::timeout(Duration::from_secs(5), listener.accept()) => {
                    accepted.expect("child did not connect before deadline").unwrap().0
                }
            }
        };
        let mut buf = [0u8; 1];
        let eof = tokio::time::timeout(
            Duration::from_secs(5),
            tokio::io::AsyncReadExt::read(&mut child_stream, &mut buf),
        )
        .await
        .expect("cancelled child did not exit promptly");
        assert!(
            !matches!(eof, Ok(n) if n > 0),
            "cancelled child should close socket without writing"
        );
    }
}
