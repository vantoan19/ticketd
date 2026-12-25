//! Device-local usage types, retention, backoff, and live rate-limit merging
//! owned by [`super::HarnessMonitor`].
//!
//! Usage entries live strictly in process memory and are never written to
//! Workspace storage, disk, or diagnostic logs (ADR 0017).

use std::path::PathBuf;
use std::time::Duration;

use tokio::sync::watch;
use tokio::time::Instant;

use crate::{HarnessUsage, LiveRateLimitUpdate, RateLimitStatus, UsageState, UsageWindow};

/// How long a settled usage reading stays fresh before the next automatic read.
pub const USAGE_CACHE_TTL: Duration = Duration::from_secs(3 * 60);

/// Maximum automatic retry delay after repeated transient `unavailable` reads.
pub const USAGE_FAILURE_BACKOFF_MAX: Duration = Duration::from_secs(15 * 60);

pub(crate) const USAGE_DISPLAY_TTL: Duration = Duration::from_secs(15 * 60);
const USAGE_FAILURE_BACKOFF_INITIAL: Duration = Duration::from_secs(60);

/// Identifies a device-local login without using its display name.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct UsageTarget {
    pub harness_id: &'static str,
    pub account_id: Option<uuid::Uuid>,
}

impl UsageTarget {
    pub const fn system(harness_id: &'static str) -> Self {
        Self {
            harness_id,
            account_id: None,
        }
    }

    pub const fn codex(account_id: uuid::Uuid) -> Self {
        Self {
            harness_id: "codex",
            account_id: Some(account_id),
        }
    }
}

impl From<UsageTarget> for crate::HarnessTarget {
    fn from(target: UsageTarget) -> Self {
        Self {
            harness_id: target.harness_id,
            profile_id: target.account_id,
        }
    }
}

impl From<crate::HarnessTarget> for UsageTarget {
    fn from(target: crate::HarnessTarget) -> Self {
        Self {
            harness_id: target.harness_id,
            account_id: target.profile_id,
        }
    }
}

/// A settled usage reading published by the host monitor.
#[derive(Clone, serde::Serialize)]
pub struct HarnessUsageUpdate {
    pub harness_id: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account_id: Option<uuid::Uuid>,
    pub generation: u64,
    #[serde(skip)]
    pub(super) login_epoch: u64,
    #[serde(skip)]
    pub(super) observation: u64,
    pub usage: HarnessUsage,
    /// Last successful reading if the latest failure confirmed the same identity.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous: Option<HarnessUsage>,
}

impl HarnessUsageUpdate {
    pub(super) fn target(&self) -> crate::HarnessTarget {
        crate::HarnessTarget {
            harness_id: self.harness_id,
            profile_id: self.account_id,
        }
    }
}

/// Usage state carried inside [`super::HarnessSnapshot`].
#[derive(Clone)]
pub struct TargetUsageSnapshot {
    pub generation: u64,
    pub usage: HarnessUsage,
    /// Last successful reading retained for up to 15 minutes when the latest
    /// failure confirmed the same identity.
    pub previous: Option<HarnessUsage>,
}

#[derive(Clone)]
pub(super) struct CachedUsageEntry {
    pub(super) usage: HarnessUsage,
    pub(super) login_epoch: u64,
    pub(super) next_auto_at: Instant,
    pub(super) failure_streak: u32,
}

impl CachedUsageEntry {
    pub(super) fn update(
        &self,
        target: crate::HarnessTarget,
        generation: u64,
        observation: u64,
        retained_previous: Option<&(HarnessUsage, Instant)>,
        now: Instant,
    ) -> HarnessUsageUpdate {
        HarnessUsageUpdate {
            harness_id: target.harness_id,
            account_id: target.profile_id,
            generation,
            login_epoch: self.login_epoch,
            observation,
            usage: self.usage.clone(),
            previous: retained_previous
                .filter(|(_, expires)| {
                    self.usage.state == UsageState::Unavailable && now < *expires
                })
                .map(|(usage, _)| usage.clone()),
        }
    }

    pub(super) fn snapshot(
        &self,
        generation: u64,
        retained_previous: Option<&(HarnessUsage, Instant)>,
        now: Instant,
    ) -> TargetUsageSnapshot {
        TargetUsageSnapshot {
            generation,
            usage: self.usage.clone(),
            previous: retained_previous
                .filter(|(_, expires)| {
                    self.usage.state == UsageState::Unavailable && now < *expires
                })
                .map(|(usage, _)| usage.clone()),
        }
    }
}

#[derive(Clone)]
pub(super) struct UsageProbeResult {
    pub(super) usage: HarnessUsage,
    pub(super) login_epoch: u64,
    pub(super) observation: u64,
}

pub(super) struct ActiveUsageProbe {
    pub(super) is_forced: bool,
    pub(super) generation: u64,
    pub(super) login_epoch: u64,
    pub(super) result: watch::Receiver<Option<UsageProbeResult>>,
}

pub(super) struct QueuedUsageProbe {
    pub(super) is_forced: bool,
    pub(super) generation: u64,
    pub(super) result_tx: watch::Sender<Option<UsageProbeResult>>,
    pub(super) result_rx: watch::Receiver<Option<UsageProbeResult>>,
}

#[derive(Clone)]
pub(super) enum UsageExecutable {
    Checked { path: PathBuf, fingerprint: u64 },
    Invalidated,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct UsageBinding {
    pub(super) version: Option<String>,
    pub(super) path: Option<PathBuf>,
}

pub(super) fn is_login_failure(state: UsageState) -> bool {
    matches!(state, UsageState::SignedOut | UsageState::IdentityUnknown)
}

pub(super) fn backoff_for_streak(streak: u32) -> Duration {
    let shift = streak.saturating_sub(1).min(4);
    let secs = USAGE_FAILURE_BACKOFF_INITIAL
        .as_secs()
        .saturating_mul(1u64 << shift);
    Duration::from_secs(secs).min(USAGE_FAILURE_BACKOFF_MAX)
}

pub(super) fn next_success_delay(usage: &HarnessUsage) -> Duration {
    usage
        .read_at
        .and_then(|read| {
            usage
                .windows
                .iter()
                .filter_map(|window| {
                    let delay = window.resets_at?.checked_sub(read)?;
                    (delay > 0).then_some(Duration::from_secs(delay))
                })
                .min()
        })
        .unwrap_or(USAGE_CACHE_TTL)
        .min(USAGE_CACHE_TTL)
}

/// Folds a live mid-turn rate-limit update into `existing` (or `retained_previous`),
/// returning `None` when the update carries no usable windows and there was no prior
/// reading to keep.
pub(super) fn merge_live_rate_limits(
    existing: Option<&HarnessUsage>,
    retained_previous: Option<&(HarnessUsage, Instant)>,
    update: &LiveRateLimitUpdate,
    now: Instant,
) -> Option<HarnessUsage> {
    let mut base = existing
        .filter(|usage| usage.state == UsageState::Reported)
        .cloned()
        .or_else(|| {
            retained_previous
                .filter(|(_, expires)| now < *expires)
                .map(|(usage, _)| usage.clone())
        })
        .unwrap_or_else(|| HarnessUsage::empty(UsageState::Reported));

    let rejected = update.status == Some(RateLimitStatus::Rejected);
    let mut applied = false;
    if update.replaces_all {
        let windows: Vec<UsageWindow> = update
            .windows
            .iter()
            .filter_map(|window| {
                let used_percent = window.used_percent().or(rejected.then_some(100.0))?;
                Some(UsageWindow {
                    label: window.label.clone(),
                    used_percent,
                    resets_at: window.resets_at,
                    scope: window.scope.clone(),
                })
            })
            .collect();
        if !windows.is_empty() {
            base.windows = windows;
            applied = true;
        }
    } else {
        for window in &update.windows {
            let pct = window.used_percent().or(rejected.then_some(100.0));
            let matched = base.windows.iter_mut().find(|current| {
                current.label == window.label
                    && (window.scope.is_none() || current.scope == window.scope)
            });
            match matched {
                Some(current) => {
                    if let Some(used_percent) = pct {
                        current.used_percent = used_percent;
                        applied = true;
                    }
                    if window.resets_at.is_some() {
                        current.resets_at = window.resets_at;
                        applied = true;
                    }
                    if window.scope.is_some() {
                        current.scope = window.scope.clone();
                        applied = true;
                    }
                }
                None => {
                    if let Some(used_percent) = pct {
                        base.windows.push(UsageWindow {
                            label: window.label.clone(),
                            used_percent,
                            resets_at: window.resets_at,
                            scope: window.scope.clone(),
                        });
                        applied = true;
                    }
                }
            }
        }
    }

    if !applied || base.windows.is_empty() {
        return None;
    }

    base.state = UsageState::Reported;
    base.read_at = Some(update.observed_at);
    Some(base)
}
