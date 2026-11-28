//! Projects app-server account data into the device-local usage card.

use std::{
    hash::{BuildHasher, RandomState},
    sync::OnceLock,
    time::{SystemTime, UNIX_EPOCH},
};

use serde_json::Value;

use crate::{HarnessUsage, LoginState, UsageState, UsageWindow};

use super::runtime::login_state;

pub(super) fn account_usage(reply: &Value) -> HarnessUsage {
    let account = &reply["account"];
    let state = match login_state(reply) {
        LoginState::SignedIn | LoginState::Unknown => UsageState::Unavailable,
        LoginState::SignedOut => UsageState::SignedOut,
        LoginState::NonSubscription => UsageState::NotReported,
    };
    let mut usage = HarnessUsage::empty(state);
    if login_state(reply) == LoginState::SignedIn {
        static IDENTITIES: OnceLock<RandomState> = OnceLock::new();
        let identifiers = [
            text(&reply["userId"]),
            text(&account["userId"]),
            text(&account["workspaceId"]),
            reply
                .pointer("/workspaceRouting/chatgptAccountId")
                .and_then(text),
        ];
        if identifiers.iter().any(Option::is_some) {
            let keys = IDENTITIES.get_or_init(RandomState::new);
            usage.identity = Some(format!("{:016x}", keys.hash_one(identifiers)));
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

/// Compare the identifiers in memory only. Older versions have email and newer
/// ones may have an opaque user ID or workspace. With no stable identifier,
/// the two reads still check the observed auth mode and detect account events.
pub(super) fn same_account(before: &Value, after: &Value) -> bool {
    login_state(after) == LoginState::SignedIn
        && before["userId"] == after["userId"]
        && before.pointer("/workspaceRouting/chatgptAccountId")
            == after.pointer("/workspaceRouting/chatgptAccountId")
        && [
            "userId",
            "email",
            "workspaceId",
            "workspaceName",
            "planType",
        ]
        .iter()
        .all(|field| before["account"][field] == after["account"][field])
}

pub(super) fn limits_for_account(limits: &Value, account: &Value) -> bool {
    match (
        text(&limits["accountId"]),
        account
            .pointer("/workspaceRouting/chatgptAccountId")
            .and_then(text),
    ) {
        (Some(used), Some(current)) => used == current,
        _ => true,
    }
}

pub(super) fn apply_limits(usage: &mut HarnessUsage, limits: &Value) {
    let legacy = &limits["rateLimits"];
    let mut windows = Vec::new();
    let mut has_legacy_bucket = false;
    if let Some(buckets) = limits["rateLimitsByLimitId"].as_object() {
        let legacy_id = text(&legacy["limitId"]).unwrap_or("codex");
        for (key, bucket) in buckets {
            let id = text(&bucket["limitId"]).unwrap_or(key);
            let is_legacy = id == legacy_id || key == legacy_id;
            let name = (!is_legacy).then(|| text(&bucket["limitName"]).unwrap_or(id));
            let fallback = if is_legacy { legacy } else { &Value::Null };
            windows.extend(bucket_windows(bucket, fallback, name));
            has_legacy_bucket |= is_legacy;
        }
    }
    if !has_legacy_bucket {
        let primary: Vec<_> = bucket_windows(legacy, &Value::Null, None).collect();
        windows.splice(..0, primary);
    }
    if let Ok(now) = SystemTime::now().duration_since(UNIX_EPOCH) {
        let now = now.as_secs();
        windows.retain(|window| window.resets_at.is_none_or(|reset| reset > now));
        if !windows.is_empty() {
            usage.read_at = Some(now);
            usage.state = UsageState::Reported;
            usage.windows = windows;
        }
    }
}

fn bucket_windows<'a>(
    bucket: &'a Value,
    fallback: &'a Value,
    name: Option<&'a str>,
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
