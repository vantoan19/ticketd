//! Projects app-server account data into the device-local usage card.

use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

use crate::{
    HarnessUsage, LiveRateLimitUpdate, LiveUsageWindow, LoginState, UsageScope, UsageState,
    UsageWindow, device_usage_identity,
};

use super::runtime::{account_identity, account_workspace, login_state};

pub(super) fn account_usage(reply: &Value) -> HarnessUsage {
    let account = &reply["account"];
    let state = match login_state(reply) {
        LoginState::SignedIn | LoginState::Unknown => UsageState::Unavailable,
        LoginState::SignedOut => UsageState::SignedOut,
        LoginState::NonSubscription => UsageState::NotReported,
    };
    let mut usage = HarnessUsage::empty(state);
    if login_state(reply) == LoginState::SignedIn {
        let identifiers = [text(&account["email"]), account_workspace(reply)];
        if let Some(identity) = account_identity(reply) {
            usage.identity = Some(device_usage_identity(identity));
        } else if identifiers.iter().any(Option::is_some) {
            usage.identity = Some(device_usage_identity(identifiers));
        }
        usage.account = text(&account["email"])
            .or_else(|| text(&account["workspaceName"]))
            .map(str::to_owned);
        usage.plan = text(&account["planType"])
            .filter(|plan| *plan != "unknown")
            .map(plan_label);
    }
    usage
}

/// Use the same key for a handoff's fresh probes and its destination process.
pub(super) fn handover_identity(reply: &Value) -> Option<String> {
    if let Some(identity) = account_identity(reply) {
        return Some(device_usage_identity(identity));
    }
    // A workspace ID on its own can be shared by several people.
    let email = text(&reply["account"]["email"])?;
    Some(device_usage_identity([
        Some(email),
        account_workspace(reply),
    ]))
}

/// Compare the identifiers in memory only. Older versions have email and newer
/// ones may have an opaque user ID or workspace. With no stable identifier,
/// the two reads still check the observed auth mode and detect account events.
pub(super) fn same_account(before: &Value, after: &Value) -> bool {
    if let Some(identity) = account_identity(before) {
        return account_identity(after).as_deref() == Some(identity.as_str());
    }
    login_state(after) == LoginState::SignedIn
        && before["userId"] == after["userId"]
        && before.pointer("/workspaceRouting/chatgptAccountId")
            == after.pointer("/workspaceRouting/chatgptAccountId")
        && ["email", "workspaceName", "planType"]
            .iter()
            .all(|field| before["account"][field] == after["account"][field])
}

pub(super) fn limits_for_account(limits: &Value, account: &Value) -> bool {
    match (text(&limits["accountId"]), account_workspace(account)) {
        (Some(used), Some(current)) => used == current,
        _ => true,
    }
}

fn collect_limit_windows(limits: &Value, now: u64) -> Vec<UsageWindow> {
    let legacy = &limits["rateLimits"];
    let mut windows = Vec::new();
    let mut has_legacy_bucket = false;
    let mut has_codex_bucket = false;
    if let Some(buckets) = limits["rateLimitsByLimitId"].as_object() {
        let legacy_id = text(&legacy["limitId"]).unwrap_or("codex");
        let mut primary_buckets = Vec::new();
        let mut other_buckets = Vec::new();
        for (key, bucket) in buckets {
            let id = text(&bucket["limitId"]).unwrap_or(key);
            let is_legacy = id == legacy_id || key == legacy_id;
            let is_codex = id == "codex" || key == "codex";
            if is_codex || is_legacy {
                primary_buckets.push((id, bucket, is_legacy, is_codex));
            } else {
                other_buckets.push((id, bucket));
            }
        }
        // Pin account-wide ("codex") bucket before legacy and alphabetically earlier model buckets.
        primary_buckets.sort_by_key(|(_, _, _, is_codex)| if *is_codex { 0 } else { 1 });
        for (id, bucket, is_legacy, is_codex) in primary_buckets {
            let name = (!is_codex).then(|| text(&bucket["limitName"]).unwrap_or(id));
            let fallback = if is_legacy { legacy } else { &Value::Null };
            windows.extend(bucket_windows(bucket, fallback, name, is_codex));
            has_legacy_bucket |= is_legacy;
            has_codex_bucket |= is_codex;
        }
        for (id, bucket) in other_buckets {
            let name = Some(text(&bucket["limitName"]).unwrap_or(id));
            windows.extend(bucket_windows(bucket, &Value::Null, name, false));
        }
    }
    if !has_legacy_bucket {
        let account_wide = text(&legacy["limitId"]).is_none_or(|id| id == "codex");
        let primary: Vec<_> = bucket_windows(legacy, &Value::Null, None, account_wide).collect();
        if account_wide || !has_codex_bucket {
            windows.splice(..0, primary);
        } else {
            windows.extend(primary);
        }
    }
    windows.retain(|window| window.resets_at.is_none_or(|reset| reset > now));
    windows
}

pub(super) fn apply_limits(usage: &mut HarnessUsage, limits: &Value) {
    let Ok(now) = SystemTime::now().duration_since(UNIX_EPOCH) else {
        return;
    };
    let now = now.as_secs();
    let windows = collect_limit_windows(limits, now);
    if !windows.is_empty() {
        usage.read_at = Some(now);
        usage.state = UsageState::Reported;
        usage.windows = windows;
    }
}

pub(super) fn live_rate_limits_update(params: &Value) -> Option<LiveRateLimitUpdate> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
    let windows: Vec<_> = collect_limit_windows(params, now)
        .into_iter()
        .filter_map(|window| {
            let used_percent_x100 = LiveUsageWindow::from_percent(window.used_percent)?;
            Some(LiveUsageWindow {
                label: window.label,
                used_percent_x100: Some(used_percent_x100),
                resets_at: window.resets_at,
                scope: window.scope,
            })
        })
        .collect();
    (!windows.is_empty()).then_some(LiveRateLimitUpdate {
        status: None,
        replaces_all: true,
        windows,
        observed_at: now,
    })
}

fn bucket_windows<'a>(
    bucket: &'a Value,
    fallback: &'a Value,
    name: Option<&'a str>,
    account_wide: bool,
) -> impl Iterator<Item = UsageWindow> + 'a {
    ["primary", "secondary"].into_iter().filter_map(move |key| {
        let window = [&bucket[key], &fallback[key]].into_iter().find(|window| {
            window["usedPercent"]
                .as_f64()
                .is_some_and(|used| (0.0..=100.0).contains(&used))
        })?;
        let duration = match window["windowDurationMins"].as_u64() {
            Some(300) => if name.is_some() { "session" } else { "Session" }.to_owned(),
            Some(10080) => if name.is_some() { "weekly" } else { "Weekly" }.to_owned(),
            Some(minutes) if minutes > 0 && minutes.is_multiple_of(60) => {
                format!("{} h", minutes / 60)
            }
            Some(minutes) if minutes > 0 => format!("{minutes} min"),
            _ => if key == "primary" {
                "Primary"
            } else {
                "Secondary"
            }
            .to_owned(),
        };
        let label = match name {
            Some(name) => format!("{name} {duration}"),
            None => duration,
        };
        Some(UsageWindow {
            label,
            used_percent: window["usedPercent"].as_f64()?,
            resets_at: window["resetsAt"]
                .as_u64()
                .filter(|timestamp| (1..=253402300799).contains(timestamp)),
            scope: text(&bucket["modelId"])
                .map(|id| UsageScope::Model(Some(id.to_owned())))
                .or_else(|| account_wide.then_some(UsageScope::Account)),
        })
    })
}

fn text(value: &Value) -> Option<&str> {
    value
        .as_str()
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

fn plan_label(plan: &str) -> String {
    match plan {
        "promax" => "Pro Max".to_owned(),
        "prolite" => "Pro Lite".to_owned(),
        "edu" => "Edu".to_owned(),
        plan => plan
            .split('_')
            .map(|word| {
                let mut chars = word.chars();
                chars.next().map_or_else(String::new, |first| {
                    format!("{}{}", first.to_uppercase(), chars.as_str())
                })
            })
            .collect::<Vec<_>>()
            .join(" "),
    }
}
