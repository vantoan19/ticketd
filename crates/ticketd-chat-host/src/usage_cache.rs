//! In-memory cache, coalescing, failure backoff, and force-refresh queueing for
//! device-local harness usage probes.
//!
//! Entries live only in process memory and are never written to Workspace
//! storage, disk, or diagnostic logs.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::sync::{broadcast, watch};
use tokio::time::Instant;

use crate::{HarnessAdapter, HarnessUsage, UsageState};

/// How long a settled usage reading stays fresh before the next automatic read.
pub const USAGE_CACHE_TTL: Duration = Duration::from_secs(3 * 60);

/// Maximum automatic retry delay after repeated transient `unavailable` reads.
pub const USAGE_FAILURE_BACKOFF_MAX: Duration = Duration::from_secs(15 * 60);

const MAX_FAILURE_STREAK: u32 = 8;
const USAGE_EVENT_BUFFER: usize = 32;
const USAGE_DISPLAY_TTL: Duration = Duration::from_secs(15 * 60);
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

/// A settled usage reading published by the host cache.
#[derive(Clone, serde::Serialize)]
pub struct HarnessUsageUpdate {
    pub harness_id: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account_id: Option<uuid::Uuid>,
    pub generation: u64,
    #[serde(skip)]
    login_epoch: u64,
    #[serde(skip)]
    observation: u64,
    pub usage: HarnessUsage,
    /// Last successful reading if the latest failure confirmed the same identity.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous: Option<HarnessUsage>,
}

impl HarnessUsageUpdate {
    fn target(&self) -> UsageTarget {
        UsageTarget {
            harness_id: self.harness_id,
            account_id: self.account_id,
        }
    }
}

#[derive(Clone)]
struct CachedEntry {
    usage: HarnessUsage,
    login_epoch: u64,
    next_auto_at: Instant,
    failure_streak: u32,
    previous: Option<(HarnessUsage, Instant)>,
}

impl CachedEntry {
    fn update(
        &self,
        target: UsageTarget,
        generation: u64,
        observation: u64,
        now: Instant,
    ) -> HarnessUsageUpdate {
        HarnessUsageUpdate {
            harness_id: target.harness_id,
            account_id: target.account_id,
            generation,
            login_epoch: self.login_epoch,
            observation,
            usage: self.usage.clone(),
            previous: self
                .previous
                .as_ref()
                .filter(|(_, expires)| {
                    self.usage.state == UsageState::Unavailable && now < *expires
                })
                .map(|(usage, _)| usage.clone()),
        }
    }
}

struct ActiveProbe {
    is_forced: bool,
    generation: u64,
    login_epoch: u64,
    result: watch::Receiver<Option<ProbeResult>>,
}

struct QueuedProbe {
    is_forced: bool,
    generation: u64,
    result_tx: watch::Sender<Option<ProbeResult>>,
    result_rx: watch::Receiver<Option<ProbeResult>>,
}

#[derive(Clone)]
struct ProbeResult {
    usage: HarnessUsage,
    login_epoch: u64,
    observation: u64,
}

#[derive(Default)]
struct UsageSlot {
    generation: u64,
    login_epoch: u64,
    observation: u64,
    cached: Option<CachedEntry>,
    active: Option<ActiveProbe>,
    queued: Option<QueuedProbe>,
    executable: Option<UsageExecutable>,
}

#[derive(Clone)]
enum UsageExecutable {
    Checked { path: PathBuf, fingerprint: u64 },
    Invalidated,
}

impl UsageSlot {
    fn matches_observation(&self, update: &HarnessUsageUpdate) -> bool {
        self.cached.is_some()
            && self.generation == update.generation
            && self.login_epoch == update.login_epoch
            && self.observation == update.observation
    }

    fn invalidate(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.cached = None;
        if self.executable.is_some() {
            self.executable = Some(UsageExecutable::Invalidated);
        }
        if let Some(queued) = self.queued.as_mut() {
            // The queued probe has not started yet, so it will observe the new state.
            queued.generation = self.generation;
        }
    }

    fn is_current(&self, active: &ActiveProbe) -> bool {
        active.generation == self.generation && active.login_epoch == self.login_epoch
    }

    fn has_current_probe(&self) -> bool {
        self.active
            .as_ref()
            .is_some_and(|active| self.is_current(active))
            || self
                .queued
                .as_ref()
                .is_some_and(|queued| queued.generation == self.generation)
    }

    fn record(&mut self, usage: HarnessUsage, login_epoch: u64, now: Instant) {
        let failure_streak = if usage.state == UsageState::Unavailable {
            self.cached
                .as_ref()
                .map_or(0, |entry| entry.failure_streak)
                .saturating_add(1)
                .min(MAX_FAILURE_STREAK)
        } else {
            0
        };
        let previous = if usage.state == UsageState::Reported {
            Some((usage.clone(), now + USAGE_DISPLAY_TTL))
        } else if usage.state == UsageState::Unavailable {
            self.cached
                .as_ref()
                .and_then(|entry| entry.previous.as_ref())
                .filter(|(last, expires)| {
                    now < *expires
                        && usage.identity.is_some()
                        && usage.identity == last.identity
                        && (usage.plan.is_none() || usage.plan == last.plan)
                })
                .cloned()
        } else {
            None
        };
        let next_auto_at = now
            + if failure_streak == 0 {
                next_success_delay(&usage)
            } else {
                backoff_for_streak(failure_streak)
            };
        self.observation = self.observation.wrapping_add(1);
        self.cached = Some(CachedEntry {
            usage,
            login_epoch,
            next_auto_at,
            failure_streak,
            previous,
        });
    }
}

fn is_login_failure(state: UsageState) -> bool {
    matches!(state, UsageState::SignedOut | UsageState::IdentityUnknown)
}

pub(crate) fn backoff_for_streak(streak: u32) -> Duration {
    let shift = streak.saturating_sub(1).min(4);
    let secs = USAGE_FAILURE_BACKOFF_INITIAL
        .as_secs()
        .saturating_mul(1u64 << shift);
    Duration::from_secs(secs).min(USAGE_FAILURE_BACKOFF_MAX)
}

fn next_success_delay(usage: &HarnessUsage) -> Duration {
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

enum ReadPlan {
    Hit(HarnessUsage),
    Wait(watch::Receiver<Option<ProbeResult>>),
    Spawn {
        generation: u64,
        result_tx: watch::Sender<Option<ProbeResult>>,
        result_rx: watch::Receiver<Option<ProbeResult>>,
    },
}

pub(crate) struct UsageCache {
    slots: Mutex<HashMap<UsageTarget, UsageSlot>>,
    updates: broadcast::Sender<HarnessUsageUpdate>,
}

impl Default for UsageCache {
    fn default() -> Self {
        let (updates, _) = broadcast::channel(USAGE_EVENT_BUFFER);
        Self {
            slots: Mutex::new(HashMap::new()),
            updates,
        }
    }
}

impl UsageCache {
    fn slots(&self) -> MutexGuard<'_, HashMap<UsageTarget, UsageSlot>> {
        self.slots.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn subscribe(&self) -> broadcast::Receiver<HarnessUsageUpdate> {
        self.updates.subscribe()
    }

    pub(crate) fn cached(&self, key: UsageTarget) -> Option<HarnessUsage> {
        self.slots()
            .get(&key)
            .and_then(|slot| slot.cached.as_ref())
            .map(|entry| entry.usage.clone())
    }

    pub(crate) fn generation(&self, key: UsageTarget) -> u64 {
        self.slots().get(&key).map_or(0, |slot| slot.generation)
    }

    pub(crate) fn confirm_login(&self, key: UsageTarget) {
        let mut slots = self.slots();
        let slot = slots.entry(key).or_default();
        slot.login_epoch = slot.login_epoch.wrapping_add(1);
        if slot
            .cached
            .as_ref()
            .is_some_and(|entry| is_login_failure(entry.usage.state))
        {
            slot.cached = None;
        }
    }

    pub(crate) fn login_is_current(&self, update: &HarnessUsageUpdate) -> bool {
        self.slots()
            .get(&update.target())
            .is_some_and(|slot| slot.matches_observation(update))
    }

    pub(crate) fn invalidate_current_login(&self, update: &HarnessUsageUpdate) -> Option<u64> {
        if !is_login_failure(update.usage.state) {
            return None;
        }
        let mut slots = self.slots();
        let slot = slots
            .get_mut(&update.target())
            .filter(|slot| slot.matches_observation(update))?;
        slot.invalidate();
        Some(slot.generation)
    }

    pub(crate) fn cached_all(&self) -> Vec<HarnessUsageUpdate> {
        Self::snapshot(&self.slots())
    }

    pub(crate) fn snapshot_and_updates(
        &self,
    ) -> (
        Vec<HarnessUsageUpdate>,
        broadcast::Receiver<HarnessUsageUpdate>,
    ) {
        let slots = self.slots();
        (Self::snapshot(&slots), self.updates.subscribe())
    }

    fn snapshot(slots: &HashMap<UsageTarget, UsageSlot>) -> Vec<HarnessUsageUpdate> {
        let now = Instant::now();
        slots
            .iter()
            .filter_map(|(&harness_id, slot)| {
                slot.cached
                    .as_ref()
                    .map(|entry| entry.update(harness_id, slot.generation, slot.observation, now))
            })
            .collect()
    }

    /// Harnesses from `keys` that are missing or past their next automatic refresh time
    /// and do not already have a current-generation probe active or queued.
    pub(crate) fn due_harnesses(&self, keys: &[UsageTarget], now: Instant) -> Vec<UsageTarget> {
        let slots = self.slots();
        keys.iter()
            .copied()
            .filter(|key| match slots.get(key) {
                None => true,
                Some(slot) => {
                    if slot.has_current_probe() {
                        return false;
                    }
                    slot.cached
                        .as_ref()
                        .is_none_or(|entry| now >= entry.next_auto_at)
                }
            })
            .collect()
    }

    /// The earliest instant at which any harness in `keys` will be due for an automatic
    /// refresh. Returns `Some(now)` when one is already due; `None` when `keys` is empty
    /// or every harness already has a current-generation probe active or queued.
    pub(crate) fn next_refresh_at(&self, keys: &[UsageTarget], now: Instant) -> Option<Instant> {
        let slots = self.slots();
        let mut earliest: Option<Instant> = None;
        for key in keys {
            let due_at = match slots.get(key) {
                None => Some(now),
                Some(slot) => {
                    if slot.has_current_probe() {
                        None
                    } else {
                        Some(
                            slot.cached
                                .as_ref()
                                .map_or(now, |entry| entry.next_auto_at.max(now)),
                        )
                    }
                }
            };
            if let Some(at) = due_at {
                earliest = Some(match earliest {
                    Some(current) => current.min(at),
                    None => at,
                });
            }
        }
        earliest
    }

    /// Drops the cached reading for `key` and prevents an earlier in-flight probe from
    /// repopulating it.
    pub(crate) fn invalidate(&self, key: UsageTarget) {
        let mut slots = self.slots();
        if let Some(slot) = slots.get_mut(&key) {
            slot.invalidate();
        }
    }

    pub(crate) fn invalidate_all(&self) {
        let mut slots = self.slots();
        for slot in slots.values_mut() {
            slot.generation = slot.generation.wrapping_add(1);
            slot.cached = None;
            if let Some(queued) = slot.queued.as_mut() {
                queued.generation = slot.generation;
            }
        }
    }

    pub(crate) fn bind_executable(&self, key: UsageTarget, path: PathBuf, fingerprint: u64) {
        self.slots().entry(key).or_default().executable =
            Some(UsageExecutable::Checked { path, fingerprint });
    }

    pub(crate) fn trigger_refresh(
        self: &Arc<Self>,
        key: UsageTarget,
        adapter: Arc<dyn HarnessAdapter>,
    ) {
        if !adapter.harness().supports_usage {
            return;
        }
        if let ReadPlan::Spawn {
            generation,
            result_tx,
            ..
        } = self.plan_read(key, false, Instant::now())
        {
            let cache = Arc::clone(self);
            tokio::spawn(async move {
                cache.run_worker(key, adapter, generation, result_tx).await;
            });
        }
    }

    pub(crate) async fn read(
        self: &Arc<Self>,
        key: UsageTarget,
        adapter: Arc<dyn HarnessAdapter>,
        force: bool,
    ) -> HarnessUsage {
        if !adapter.harness().supports_usage {
            return HarnessUsage::empty(UsageState::NotReported);
        }

        let plan = self.plan_read(key, force, Instant::now());
        let mut rx = match plan {
            ReadPlan::Hit(usage) => return usage,
            ReadPlan::Wait(rx) => rx,
            ReadPlan::Spawn {
                generation,
                result_tx,
                result_rx,
            } => {
                let cache = Arc::clone(self);
                // The probe owns its process lifecycle even if every caller stops waiting.
                tokio::spawn(async move {
                    cache.run_worker(key, adapter, generation, result_tx).await;
                });
                result_rx
            }
        };

        rx.wait_for(Option::is_some)
            .await
            .ok()
            .and_then(|result| (*result).clone())
            .filter(|result| {
                !is_login_failure(result.usage.state)
                    || self.slots().get(&key).is_some_and(|slot| {
                        slot.login_epoch == result.login_epoch
                            && slot.observation == result.observation
                    })
            })
            .map(|result| result.usage)
            .unwrap_or_else(|| HarnessUsage::empty(UsageState::Unavailable))
    }

    fn plan_read(&self, key: UsageTarget, force: bool, now: Instant) -> ReadPlan {
        let mut slots = self.slots();
        let slot = slots.entry(key).or_default();

        if matches!(slot.executable, Some(UsageExecutable::Invalidated)) {
            return ReadPlan::Hit(HarnessUsage::empty(UsageState::Unavailable));
        }

        if !force {
            if let Some(entry) = slot.cached.as_ref()
                && now < entry.next_auto_at
            {
                return ReadPlan::Hit(entry.usage.clone());
            }
            if let Some(active) = slot.active.as_ref() {
                if slot.is_current(active) {
                    return ReadPlan::Wait(active.result.clone());
                }
                return ReadPlan::Wait(Self::queue_follow_up(slot, false));
            }
            let (result_tx, result_rx) = watch::channel(None);
            slot.active = Some(ActiveProbe {
                is_forced: false,
                generation: slot.generation,
                login_epoch: slot.login_epoch,
                result: result_rx.clone(),
            });
            return ReadPlan::Spawn {
                generation: slot.generation,
                result_tx,
                result_rx,
            };
        }

        // Forced read: bypass TTL and backoff.
        if let Some(active) = slot.active.as_ref() {
            if active.is_forced && slot.is_current(active) && slot.queued.is_none() {
                return ReadPlan::Wait(active.result.clone());
            }
            return ReadPlan::Wait(Self::queue_follow_up(slot, true));
        }

        let (result_tx, result_rx) = watch::channel(None);
        slot.active = Some(ActiveProbe {
            is_forced: true,
            generation: slot.generation,
            login_epoch: slot.login_epoch,
            result: result_rx.clone(),
        });
        ReadPlan::Spawn {
            generation: slot.generation,
            result_tx,
            result_rx,
        }
    }

    fn queue_follow_up(slot: &mut UsageSlot, force: bool) -> watch::Receiver<Option<ProbeResult>> {
        if let Some(queued) = slot.queued.as_mut()
            && queued.generation == slot.generation
        {
            if force {
                queued.is_forced = true;
            }
            return queued.result_rx.clone();
        }
        let (result_tx, result_rx) = watch::channel(None);
        slot.queued = Some(QueuedProbe {
            is_forced: force,
            generation: slot.generation,
            result_tx,
            result_rx: result_rx.clone(),
        });
        result_rx
    }

    async fn run_worker(
        self: Arc<Self>,
        key: UsageTarget,
        adapter: Arc<dyn HarnessAdapter>,
        mut generation: u64,
        mut result_tx: watch::Sender<Option<ProbeResult>>,
    ) {
        loop {
            let (executable, login_epoch) = {
                let mut slots = self.slots();
                slots
                    .get_mut(&key)
                    .map(|slot| {
                        if let Some(active) = &mut slot.active {
                            active.login_epoch = slot.login_epoch;
                        }
                        (slot.executable.clone(), slot.login_epoch)
                    })
                    .unwrap_or_default()
            };
            let usage = match executable {
                Some(UsageExecutable::Checked { path, fingerprint })
                    if adapter.installation_fingerprint() == Some(fingerprint) =>
                {
                    let usage = adapter.read_usage_at(&path, key.account_id).await;
                    if adapter.installation_fingerprint() == Some(fingerprint) {
                        Some(usage)
                    } else {
                        None
                    }
                }
                Some(_) => None,
                None => Some(match key.account_id {
                    Some(id) => adapter.read_profile_usage(id).await,
                    None => adapter.read_usage().await,
                }),
            };
            let now = Instant::now();
            let next = {
                let mut slots = self.slots();
                let slot = slots.entry(key).or_default();
                let result = if generation == slot.generation
                    && let Some(usage) = usage
                    && (login_epoch == slot.login_epoch || !is_login_failure(usage.state))
                {
                    slot.record(usage.clone(), login_epoch, now);
                    if let Some(entry) = &slot.cached {
                        let _ =
                            self.updates
                                .send(entry.update(key, generation, slot.observation, now));
                    }
                    usage
                } else {
                    HarnessUsage::empty(UsageState::Unavailable)
                };
                let _ = result_tx.send(Some(ProbeResult {
                    usage: result,
                    login_epoch,
                    observation: slot.observation,
                }));
                if let Some(queued) = slot.queued.take() {
                    slot.active = Some(ActiveProbe {
                        is_forced: queued.is_forced,
                        generation: queued.generation,
                        login_epoch: slot.login_epoch,
                        result: queued.result_rx,
                    });
                    Some((queued.generation, queued.result_tx))
                } else {
                    slot.active = None;
                    None
                }
            };
            match next {
                Some((next_gen, next_tx)) => {
                    generation = next_gen;
                    result_tx = next_tx;
                }
                None => break,
            }
        }
    }
}
