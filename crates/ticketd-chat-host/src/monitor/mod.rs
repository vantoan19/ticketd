//! Unified device-local monitor for Harness readiness, usage, target-keyed
//! `options`/`skills` caching with in-flight coalescing, cold-paint non-sensitive
//! snapshot hydration, and live mid-turn rate-limit ingestion.
//!
//! All mutable state lives under one mutex (`state`), never held across `.await`.
//! Every [`HarnessSnapshot`] is emitted on the broadcast channel while holding
//! `state` so global `seq` and per-target `target_seq` are strictly monotonic
//! for every subscriber.

mod usage;

#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, SystemTime};

use tokio::sync::{OnceCell, broadcast, watch};
use tokio::time::Instant;
use uuid::Uuid;

use crate::cli::Locator;
use crate::{
    HarnessAdapter, HarnessOptions, HarnessSkill, HarnessTarget, HarnessUsage, Inspection,
    Installations, LiveRateLimitUpdate, LoginState, OPTIONS_TTL, TargetProbe, UsageState,
};

use usage::{
    ActiveUsageProbe, CachedUsageEntry, QueuedUsageProbe, USAGE_DISPLAY_TTL, UsageBinding,
    UsageExecutable, UsageProbeResult, backoff_for_streak, is_login_failure,
    merge_live_rate_limits, next_success_delay,
};
pub use usage::{
    HarnessUsageUpdate, TargetUsageSnapshot, USAGE_CACHE_TTL, USAGE_FAILURE_BACKOFF_MAX,
};

/// How long a settled readiness observation stays fresh before automatic recheck.
pub const READINESS_TTL: Duration = Duration::from_secs(15 * 60);

/// Automatic retry delay after an inconclusive or failed readiness check.
pub const READINESS_RETRY_DELAY: Duration = Duration::from_secs(60);

/// Reason reported when a target is paused for sign-in or restore.
pub const PAUSED_ACCOUNT_REASON: &str = "Account sign-in is in progress.";

/// Reason reported when a named Codex account has been removed (distinct from paused).
pub const REMOVED_ACCOUNT_REASON: &str =
    "This Codex account was removed. Restore it or choose another account in Settings.";

const SNAPSHOT_BUFFER: usize = 64;
const USAGE_EVENT_BUFFER: usize = 32;
const MAX_FAILURE_STREAK: u32 = 8;
const MAX_CACHED_SKILL_FOLDERS: usize = 32;

/// Readiness lifecycle of one [`HarnessTarget`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TargetState {
    Pending,
    Inspected(Inspection),
    Paused,
    Removed,
}

/// Non-sensitive catalog snapshot paired with staleness and last load error.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TargetCatalogSnapshot {
    pub options: Option<HarnessOptions>,
    pub error: Option<String>,
    pub stale: bool,
    pub version: Option<String>,
}

/// One monotonic per-target snapshot emitted by [`HarnessMonitor`].
#[derive(Clone)]
pub struct HarnessSnapshot {
    pub seq: u64,
    pub target_seq: u64,
    pub target: HarnessTarget,
    pub readiness: TargetState,
    pub usage_generation: u64,
    pub usage: Option<TargetUsageSnapshot>,
    pub catalog: TargetCatalogSnapshot,
    pub removed: bool,
}

impl HarnessSnapshot {
    /// Projects this snapshot's usage reading into the legacy [`HarnessUsageUpdate`] event payload.
    pub fn usage_update(&self) -> Option<HarnessUsageUpdate> {
        let entry = self.usage.as_ref()?;
        Some(HarnessUsageUpdate {
            harness_id: self.target.harness_id,
            account_id: self.target.profile_id,
            generation: entry.generation,
            login_epoch: entry.login_epoch,
            observation: entry.observation,
            usage: entry.usage.clone(),
            previous: entry.previous.clone(),
        })
    }
}

#[derive(Clone, PartialEq, Eq)]
struct InstallationIdentity {
    path: Option<PathBuf>,
    version: Option<String>,
    file: Option<(u64, SystemTime)>,
    fingerprint: Option<u64>,
}

impl InstallationIdentity {
    async fn observe_async(inspection: &Inspection, fingerprint: Option<u64>) -> Self {
        match inspection {
            Inspection::Installed {
                executable,
                version,
                ..
            }
            | Inspection::Incompatible {
                executable,
                version,
                ..
            } => {
                let path = executable.clone();
                let stat_path = path.clone();
                let file = tokio::task::spawn_blocking(move || Self::file(&stat_path))
                    .await
                    .ok()
                    .flatten();
                Self {
                    path: Some(path),
                    version: version.clone(),
                    file,
                    fingerprint,
                }
            }
            Inspection::NotInstalled | Inspection::ProbeFailed { .. } => Self {
                path: None,
                version: None,
                file: None,
                fingerprint,
            },
        }
    }

    fn file(path: &Path) -> Option<(u64, SystemTime)> {
        let metadata = path.metadata().ok()?;
        Some((metadata.len(), metadata.modified().ok()?))
    }
}

struct InstallationObservation {
    inspection: Option<Installations>,
    fingerprint: Option<u64>,
    expires_at: Instant,
}

struct InstallationCheck {
    id: u64,
    force: Option<Weak<()>>,
    cell: Arc<OnceCell<InstallationObservation>>,
}

struct RunningReadiness {
    generation: u64,
    install_check_id: Option<u64>,
    reply: watch::Sender<Option<HarnessSnapshot>>,
}

struct CachedOptionsEntry {
    version: Option<String>,
    asked_at: Instant,
    options: HarnessOptions,
}

struct InflightOptions {
    is_forced: bool,
    generation: u64,
    version: Option<String>,
    cell: OnceCell<Result<HarnessOptions, String>>,
    committed: AtomicBool,
}

struct CachedSkillsEntry {
    asked_at: Instant,
    skills: Vec<HarnessSkill>,
    last_used: u64,
}

struct InflightSkills {
    is_forced: bool,
    target_gen: u64,
    folder_gen: u64,
    cell: OnceCell<Result<Vec<HarnessSkill>, String>>,
    committed: AtomicBool,
}

#[derive(Default)]
struct TargetSlot {
    target_seq: u64,
    last_seq: u64,
    paused: bool,
    removed: bool,
    ever_checked: bool,

    // Readiness
    readiness_gen: u64,
    checked_inspection: Option<(Inspection, Instant)>,
    readiness_running: Option<RunningReadiness>,
    readiness_queued: Option<watch::Sender<Option<HarnessSnapshot>>>,
    readiness_force: Option<Weak<()>>,
    observed_version: Option<String>,
    usage_binding: Option<UsageBinding>,

    // Usage (absorbed from UsageCache)
    usage_generation: u64,
    login_epoch: u64,
    observation: u64,
    usage_cached: Option<CachedUsageEntry>,
    /// Retained outside `usage_cached` so transient invalidation keeps the
    /// last-known reading available for up to `USAGE_DISPLAY_TTL` on matching identity.
    retained_previous: Option<(HarnessUsage, Instant)>,
    usage_active: Option<ActiveUsageProbe>,
    usage_queued: Option<QueuedUsageProbe>,
    usage_executable: Option<UsageExecutable>,

    // Catalog (`options` and `skills`)
    options_gen: u64,
    options_cached: Option<CachedOptionsEntry>,
    options_inflight: Option<Weak<InflightOptions>>,
    catalog: TargetCatalogSnapshot,

    skills_gen: u64,
    skills_folder_gen: HashMap<PathBuf, u64>,
    skills_tick: u64,
    skills_cached: HashMap<PathBuf, CachedSkillsEntry>,
    skills_inflight: HashMap<PathBuf, Weak<InflightSkills>>,
}

impl TargetSlot {
    fn effective_readiness(&self) -> TargetState {
        if self.paused {
            TargetState::Paused
        } else if self.removed {
            TargetState::Removed
        } else if let Some((inspection, _)) = &self.checked_inspection {
            TargetState::Inspected(inspection.clone())
        } else {
            TargetState::Pending
        }
    }

    fn snapshot_with(&self, target: HarnessTarget, seq: u64, now: Instant) -> HarnessSnapshot {
        HarnessSnapshot {
            seq,
            target_seq: self.target_seq,
            target,
            readiness: self.effective_readiness(),
            usage_generation: self.usage_generation,
            usage: self.usage_cached.as_ref().map(|entry| {
                entry.snapshot(
                    self.usage_generation,
                    self.observation,
                    self.retained_previous.as_ref(),
                    now,
                )
            }),
            catalog: self.catalog.clone(),
            removed: self.removed,
        }
    }

    fn matches_observation(&self, update: &HarnessUsageUpdate) -> bool {
        self.usage_cached.is_some()
            && self.usage_generation == update.generation
            && self.login_epoch == update.login_epoch
            && self.observation == update.observation
    }

    fn invalidate_usage(&mut self) {
        self.usage_generation = self.usage_generation.wrapping_add(1);
        self.usage_cached = None;
        if self.usage_executable.is_some() {
            self.usage_executable = Some(UsageExecutable::Invalidated);
        }
        if let Some(queued) = self.usage_queued.as_mut() {
            // The queued probe has not started yet, so it will observe the new state.
            queued.generation = self.usage_generation;
        }
    }

    fn is_current_usage(&self, active: &ActiveUsageProbe) -> bool {
        active.generation == self.usage_generation && active.login_epoch == self.login_epoch
    }

    fn has_current_usage_probe(&self) -> bool {
        self.usage_active
            .as_ref()
            .is_some_and(|active| self.is_current_usage(active))
            || self
                .usage_queued
                .as_ref()
                .is_some_and(|queued| queued.generation == self.usage_generation)
    }

    fn record_usage(&mut self, usage: HarnessUsage, login_epoch: u64, now: Instant) {
        let failure_streak = if usage.state == UsageState::Unavailable {
            self.usage_cached
                .as_ref()
                .map_or(0, |entry| entry.failure_streak)
                .saturating_add(1)
                .min(MAX_FAILURE_STREAK)
        } else {
            0
        };
        if usage.state == UsageState::Reported {
            self.retained_previous = Some((usage.clone(), now + USAGE_DISPLAY_TTL));
        } else if usage.state == UsageState::Unavailable {
            let still_valid = self
                .retained_previous
                .as_ref()
                .is_some_and(|(last, expires)| {
                    now < *expires
                        && usage.identity.is_some()
                        && usage.identity == last.identity
                        && (usage.plan.is_none() || usage.plan == last.plan)
                });
            if !still_valid {
                self.retained_previous = None;
            }
        } else {
            self.retained_previous = None;
        }
        let next_auto_at = now
            + if failure_streak == 0 {
                next_success_delay(&usage)
            } else {
                backoff_for_streak(failure_streak)
            };
        self.observation = self.observation.wrapping_add(1);
        self.usage_cached = Some(CachedUsageEntry {
            usage,
            login_epoch,
            next_auto_at,
            failure_streak,
        });
    }

    fn bump_usage_generation(&mut self) {
        self.usage_generation = self.usage_generation.wrapping_add(1);
        if let Some(queued) = self.usage_queued.as_mut() {
            queued.generation = self.usage_generation;
        }
    }

    fn current_usage_update(
        &self,
        target: HarnessTarget,
        now: Instant,
    ) -> Option<HarnessUsageUpdate> {
        self.usage_cached.as_ref().map(|entry| {
            entry.update(
                target,
                self.usage_generation,
                self.observation,
                self.retained_previous.as_ref(),
                now,
            )
        })
    }

    fn record_options_result(
        &mut self,
        harness_name: &str,
        target: HarnessTarget,
        version: Option<String>,
        result: &Result<HarnessOptions, String>,
        now: Instant,
    ) -> Option<(Option<String>, HarnessOptions)> {
        match result {
            Ok(opts) if opts.model_list_error.is_none() && !opts.models.is_empty() => {
                self.options_cached = Some(CachedOptionsEntry {
                    version: version.clone(),
                    asked_at: now,
                    options: opts.clone(),
                });
                self.catalog = TargetCatalogSnapshot {
                    options: Some(opts.clone()),
                    error: None,
                    stale: false,
                    version: version.clone(),
                };
                (target.profile_id.is_none()).then(|| (version, opts.clone()))
            }
            Ok(opts) => {
                self.options_cached = None;
                self.catalog.error = opts.model_list_error.clone().or_else(|| {
                    opts.models
                        .is_empty()
                        .then(|| format!("{harness_name} listed no models"))
                });
                if !opts.models.is_empty() {
                    self.catalog.options = Some(opts.clone());
                    self.catalog.stale = false;
                }
                None
            }
            Err(err) => {
                self.options_cached = None;
                self.catalog.error = Some(err.clone());
                None
            }
        }
    }

    fn clear_options_cache(&mut self) {
        self.options_gen = self.options_gen.wrapping_add(1);
        self.options_cached = None;
        self.options_inflight = None;
    }

    fn clear_catalog_and_options(&mut self) {
        self.clear_options_cache();
        self.catalog.options = None;
        self.catalog.error = None;
        self.catalog.stale = false;
        self.catalog.version = None;
    }

    fn clear_skills_cache(&mut self) {
        self.skills_gen = self.skills_gen.wrapping_add(1);
        self.skills_cached.clear();
        self.skills_inflight.clear();
    }

    fn downgrade_readiness_on_login_failure(&mut self, state: UsageState, now: Instant) -> bool {
        let new_login = match state {
            UsageState::SignedOut => LoginState::SignedOut,
            UsageState::IdentityUnknown => LoginState::Unknown,
            _ => return false,
        };
        let Some((
            Inspection::Installed {
                executable,
                version,
                login: LoginState::SignedIn,
                capabilities,
            },
            _,
        )) = self.checked_inspection.clone()
        else {
            return false;
        };
        self.checked_inspection = Some((
            Inspection::Installed {
                executable,
                version,
                login: new_login,
                capabilities,
            },
            now + READINESS_RETRY_DELAY,
        ));
        self.usage_binding = None;
        true
    }

    fn reset_all(&mut self, paused: bool, removed: bool) {
        self.readiness_gen = self.readiness_gen.wrapping_add(1);
        self.paused = paused;
        self.removed = removed;
        self.checked_inspection = None;
        // Dropping `readiness_running` closes the old watch sender so waiters retry.
        self.readiness_running = None;
        self.readiness_queued = None;
        self.readiness_force = None;
        self.usage_binding = None;
        self.invalidate_usage();
        if removed && !paused {
            self.retained_previous = None;
        }
        if removed {
            self.clear_catalog_and_options();
        } else {
            self.clear_options_cache();
            self.catalog.stale = self.catalog.options.is_some();
        }
        self.clear_skills_cache();
    }

    fn reset_preserving_active_probe(&mut self) {
        self.checked_inspection = None;
        self.usage_binding = None;
        self.invalidate_usage();
        self.clear_options_cache();
        self.catalog.stale = self.catalog.options.is_some();
        self.clear_skills_cache();
    }
}

struct MonitorState {
    seq: u64,
    next_metadata_seq: u64,
    slots: HashMap<HarnessTarget, TargetSlot>,
    last_installations: HashMap<&'static str, InstallationIdentity>,
    installations: HashMap<&'static str, InstallationCheck>,
    next_install_check_id: u64,
    force_token: Weak<()>,
    force_refresh: Weak<OnceCell<Vec<HarnessSnapshot>>>,
    force_system_refresh: Weak<OnceCell<Vec<HarnessSnapshot>>>,
    tracked_profiles: HashMap<&'static str, HashSet<Uuid>>,
    live_profiles: HashMap<&'static str, HashSet<Uuid>>,
}

impl Default for MonitorState {
    fn default() -> Self {
        Self {
            seq: 0,
            next_metadata_seq: 0,
            slots: HashMap::new(),
            last_installations: HashMap::new(),
            installations: HashMap::new(),
            next_install_check_id: 1,
            force_token: Weak::new(),
            force_refresh: Weak::new(),
            force_system_refresh: Weak::new(),
            tracked_profiles: HashMap::new(),
            live_profiles: HashMap::new(),
        }
    }
}

impl MonitorState {
    fn next_metadata_seq(&mut self) -> u64 {
        self.next_metadata_seq = self.next_metadata_seq.wrapping_add(1);
        self.next_metadata_seq
    }

    fn record_snapshot(
        &mut self,
        target: HarnessTarget,
        snapshots: &broadcast::Sender<HarnessSnapshot>,
        now: Instant,
    ) -> HarnessSnapshot {
        self.seq = self.seq.wrapping_add(1);
        let seq = self.seq;
        let slot = self.slots.entry(target).or_default();
        slot.target_seq = slot.target_seq.wrapping_add(1);
        slot.last_seq = seq;
        let snapshot = slot.snapshot_with(target, seq, now);
        let _ = snapshots.send(snapshot.clone());
        snapshot
    }

    fn force_token(&mut self) -> Arc<()> {
        if let Some(token) = self.force_token.upgrade() {
            return token;
        }
        let token = Arc::new(());
        self.force_token = Arc::downgrade(&token);
        token
    }

    fn reset_harness_entries(
        &mut self,
        harness_id: &'static str,
        preserve_target: Option<(HarnessTarget, u64)>,
        preserve_install_check_id: Option<u64>,
        snapshots: &broadcast::Sender<HarnessSnapshot>,
        now: Instant,
    ) -> Option<u64> {
        let system = HarnessTarget::system(harness_id);
        self.slots.entry(system).or_default();
        let targets: Vec<HarnessTarget> = self
            .slots
            .keys()
            .copied()
            .filter(|t| t.harness_id == harness_id)
            .collect();
        let mut system_metadata_seq = None;
        for target in targets {
            let preserve = self.slots.get(&target).is_some_and(|slot| {
                preserve_target.is_some_and(|(t, g)| t == target && slot.readiness_gen == g)
                    || preserve_install_check_id.is_some_and(|cid| {
                        slot.readiness_running
                            .as_ref()
                            .is_some_and(|r| r.install_check_id == Some(cid))
                    })
            });
            if let Some(slot) = self.slots.get_mut(&target) {
                if preserve {
                    slot.reset_preserving_active_probe();
                    if target.profile_id.is_none() {
                        system_metadata_seq = Some(self.next_metadata_seq());
                    }
                } else {
                    let (paused, removed) = (slot.paused, slot.removed);
                    slot.reset_all(paused, removed);
                    if target.profile_id.is_none() {
                        slot.observed_version = None;
                        system_metadata_seq = Some(self.next_metadata_seq());
                    }
                    self.record_snapshot(target, snapshots, now);
                }
            }
        }
        system_metadata_seq
    }

    fn reconcile_profiles_catalog(
        &mut self,
        harness_id: &'static str,
        catalog: Option<&(Vec<Uuid>, Option<Uuid>)>,
        snapshots: &broadcast::Sender<HarnessSnapshot>,
        now: Instant,
    ) -> Vec<HarnessTarget> {
        let mut added = Vec::new();
        let existing: Vec<HarnessTarget> = self
            .slots
            .keys()
            .copied()
            .filter(|t| t.harness_id == harness_id && t.profile_id.is_some())
            .collect();
        match catalog {
            Some((profiles, _)) => {
                let profile_set: HashSet<Uuid> = profiles.iter().copied().collect();
                for &id in profiles {
                    let target = HarnessTarget::profile(harness_id, id);
                    if let std::collections::hash_map::Entry::Vacant(entry) =
                        self.slots.entry(target)
                    {
                        entry.insert(TargetSlot::default());
                        self.record_snapshot(target, snapshots, now);
                        added.push(target);
                    } else if let Some(slot) = self.slots.get_mut(&target)
                        && slot.removed
                        && !slot.paused
                    {
                        slot.reset_all(false, false);
                        self.record_snapshot(target, snapshots, now);
                        added.push(target);
                    }
                }
                for target in existing {
                    let Some(id) = target.profile_id else {
                        continue;
                    };
                    let vanished = !profile_set.contains(&id);
                    if let Some(slot) = self.slots.get_mut(&target)
                        && !slot.paused
                        && vanished != slot.removed
                    {
                        slot.reset_all(false, vanished);
                        self.record_snapshot(target, snapshots, now);
                    }
                }
            }
            None => {
                for target in existing {
                    if let Some(slot) = self.slots.get_mut(&target)
                        && !slot.paused
                        && !slot.removed
                        && (slot.checked_inspection.is_some() || slot.readiness_running.is_some())
                    {
                        slot.reset_all(false, false);
                        self.record_snapshot(target, snapshots, now);
                    }
                }
            }
        }
        added
    }
}

enum UsageReadPlan {
    Hit(HarnessUsage),
    Wait(watch::Receiver<Option<UsageProbeResult>>),
    Spawn {
        generation: u64,
        result_tx: watch::Sender<Option<UsageProbeResult>>,
        result_rx: watch::Receiver<Option<UsageProbeResult>>,
    },
}

struct ActivityOnDrop {
    armed: bool,
    probe_activity: watch::Sender<u64>,
    wake: watch::Sender<u64>,
}

impl ActivityOnDrop {
    fn new(probe_activity: watch::Sender<u64>, wake: watch::Sender<u64>) -> Self {
        Self {
            armed: true,
            probe_activity,
            wake,
        }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for ActivityOnDrop {
    fn drop(&mut self) {
        if self.armed {
            self.probe_activity
                .send_modify(|tick| *tick = tick.wrapping_add(1));
            self.wake.send_modify(|tick| *tick = tick.wrapping_add(1));
        }
    }
}

/// Deep host module owning Harness readiness, usage, coalesced target-keyed
/// options/skills caching, cold-paint metadata hydration, and live mid-turn
/// rate-limit ingestion behind one monotonic per-target snapshot stream.
pub struct HarnessMonitor {
    adapters: HashMap<&'static str, Arc<dyn HarnessAdapter>>,
    order: Vec<&'static str>,
    locator: Arc<Locator>,
    state: Mutex<MonitorState>,
    snapshots: broadcast::Sender<HarnessSnapshot>,
    usage_updates: broadcast::Sender<HarnessUsageUpdate>,
    probe_activity: watch::Sender<u64>,
    wake: watch::Sender<u64>,
}

impl HarnessMonitor {
    pub fn new(adapters: Vec<Arc<dyn HarnessAdapter>>, locator: Arc<Locator>) -> Self {
        let mut map = HashMap::with_capacity(adapters.len());
        let mut order = Vec::with_capacity(adapters.len());
        let mut state = MonitorState::default();
        let (snapshots, _) = broadcast::channel(SNAPSHOT_BUFFER);
        let (usage_updates, _) = broadcast::channel(USAGE_EVENT_BUFFER);
        let (probe_activity, _) = watch::channel(0);
        let (wake, _) = watch::channel(0);
        let now = Instant::now();

        for adapter in adapters {
            let key = adapter.harness().key.as_str();
            if map.insert(key, adapter).is_none() {
                order.push(key);
            }
            let target = HarnessTarget::system(key);
            let slot = state.slots.entry(target).or_default();
            if let Some(loaded) = locator.picker_metadata(key) {
                slot.catalog = TargetCatalogSnapshot {
                    options: Some(loaded.snapshot.to_options()),
                    error: None,
                    stale: loaded.stale,
                    version: loaded.snapshot.version,
                };
                state.record_snapshot(target, &snapshots, now);
            }
        }

        Self {
            adapters: map,
            order,
            locator,
            state: Mutex::new(state),
            snapshots,
            usage_updates,
            probe_activity,
            wake,
        }
    }

    fn state(&self) -> MutexGuard<'_, MonitorState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn notify_wake(&self) {
        self.wake.send_modify(|tick| *tick = tick.wrapping_add(1));
    }

    fn notify_activity(&self) {
        self.probe_activity
            .send_modify(|tick| *tick = tick.wrapping_add(1));
        self.notify_wake();
    }

    pub fn locator(&self) -> Arc<Locator> {
        Arc::clone(&self.locator)
    }

    pub fn adapter(&self, harness_id: &str) -> Option<Arc<dyn HarnessAdapter>> {
        self.adapters.get(harness_id).cloned()
    }

    pub fn order(&self) -> &[&'static str] {
        &self.order
    }

    /// Subscribes to monotonic per-target snapshots.
    pub fn subscribe(&self) -> broadcast::Receiver<HarnessSnapshot> {
        self.snapshots.subscribe()
    }

    /// Returns current snapshots for all known targets and subscribes only to
    /// snapshots emitted after this instant, atomically under `state`.
    pub fn snapshot_and_subscribe(
        &self,
    ) -> (Vec<HarnessSnapshot>, broadcast::Receiver<HarnessSnapshot>) {
        let state = self.state();
        let now = Instant::now();
        let mut list: Vec<HarnessSnapshot> = state
            .slots
            .iter()
            .map(|(&target, slot)| slot.snapshot_with(target, slot.last_seq, now))
            .collect();
        list.sort_by_key(|snap| (snap.seq, snap.target.harness_id, snap.target.profile_id));
        (list, self.snapshots.subscribe())
    }

    pub fn snapshot(&self, target: HarnessTarget) -> Option<HarnessSnapshot> {
        let state = self.state();
        let now = Instant::now();
        state
            .slots
            .get(&target)
            .map(|slot| slot.snapshot_with(target, slot.last_seq, now))
    }

    pub fn subscribe_wake(&self) -> watch::Receiver<u64> {
        self.wake.subscribe()
    }

    pub fn subscribe_usage(&self) -> broadcast::Receiver<HarnessUsageUpdate> {
        self.usage_updates.subscribe()
    }

    pub fn subscribe_usage_activity(&self) -> watch::Receiver<u64> {
        self.probe_activity.subscribe()
    }

    pub fn usage_snapshot_and_updates(
        &self,
    ) -> (
        Vec<HarnessUsageUpdate>,
        broadcast::Receiver<HarnessUsageUpdate>,
    ) {
        let state = self.state();
        (Self::usage_snapshot(&state), self.usage_updates.subscribe())
    }

    fn usage_snapshot(state: &MonitorState) -> Vec<HarnessUsageUpdate> {
        let now = Instant::now();
        state
            .slots
            .iter()
            .filter_map(|(&target, slot)| {
                slot.usage_cached.as_ref().map(|entry| {
                    entry.update(
                        target,
                        slot.usage_generation,
                        slot.observation,
                        slot.retained_previous.as_ref(),
                        now,
                    )
                })
            })
            .collect()
    }

    // ------------------------------------------------------------------
    // Readiness & combined probes
    // ------------------------------------------------------------------

    /// Probes readiness (and optionally usage) for `target`, coalescing concurrent
    /// requests and keeping `Paused` and `Removed` distinct.
    pub async fn probe_target(
        self: &Arc<Self>,
        target: HarnessTarget,
        force: bool,
        with_usage: bool,
    ) -> HarnessSnapshot {
        let token = force.then(|| self.state().force_token());
        let checked_fp = self.check_installation_fingerprint(target.harness_id).await;
        let snapshot = self
            .wait_for_readiness(target, token, with_usage, checked_fp)
            .await;
        self.maybe_read_usage_after_readiness(target, snapshot, force, with_usage)
            .await
    }

    async fn maybe_read_usage_after_readiness(
        self: &Arc<Self>,
        target: HarnessTarget,
        snapshot: HarnessSnapshot,
        force: bool,
        with_usage: bool,
    ) -> HarnessSnapshot {
        if with_usage
            && let Some(adapter) = self.adapter(target.harness_id)
            && !adapter.combines_readiness_and_usage()
            && adapter.harness().supports_usage
            && matches!(
                snapshot.readiness,
                TargetState::Inspected(Inspection::Installed {
                    login: LoginState::SignedIn,
                    ..
                })
            )
            && self.usage_generation(target) == snapshot.usage_generation
        {
            let _ = self.read_usage(target, force).await;
            return self.snapshot(target).unwrap_or(snapshot);
        }
        snapshot
    }

    /// Probes every registered system target in order, coalescing overlapping forced
    /// calls and refreshing `PATH` once per forced batch.
    pub async fn probe_system_harnesses(self: &Arc<Self>, force: bool) -> Vec<HarnessSnapshot> {
        if !force {
            let checked_fps = self.check_installations_fingerprints().await;
            return self.probe_system_targets(None, &checked_fps).await;
        }
        let batch = {
            let mut state = self.state();
            state.force_system_refresh.upgrade().unwrap_or_else(|| {
                let batch = Arc::new(OnceCell::new());
                state.force_system_refresh = Arc::downgrade(&batch);
                batch
            })
        };
        let result = batch
            .get_or_init(|| async {
                let token = self.state().force_token();
                self.locator.refresh_path_async().await;
                let checked_fps = self.check_installations_fingerprints().await;
                self.probe_system_targets(Some(token), &checked_fps).await
            })
            .await
            .clone();
        drop(batch);
        result
    }

    async fn probe_system_targets(
        self: &Arc<Self>,
        token: Option<Arc<()>>,
        checked_fps: &HashMap<&'static str, u64>,
    ) -> Vec<HarnessSnapshot> {
        let mut set = tokio::task::JoinSet::new();
        for (index, &id) in self.order.iter().enumerate() {
            let monitor = Arc::clone(self);
            let token = token.clone();
            let prefetched_fp = checked_fps.get(id).copied();
            set.spawn(async move {
                let snap = monitor
                    .wait_for_readiness(HarnessTarget::system(id), token, false, prefetched_fp)
                    .await;
                (index, snap)
            });
        }
        let mut results = Vec::new();
        while let Some(res) = set.join_next().await {
            if let Ok(entry) = res {
                results.push(entry);
            }
        }
        results.sort_unstable_by_key(|(index, _)| *index);
        results.into_iter().map(|(_, snap)| snap).collect()
    }

    async fn wait_for_readiness(
        self: &Arc<Self>,
        target: HarnessTarget,
        force: Option<Arc<()>>,
        with_usage: bool,
        mut prefetched_fp: Option<u64>,
    ) -> HarnessSnapshot {
        let Some(adapter) = self.adapter(target.harness_id) else {
            let mut state = self.state();
            let now = Instant::now();
            let slot = state.slots.entry(target).or_default();
            slot.ever_checked = true;
            slot.checked_inspection = Some((
                Inspection::ProbeFailed {
                    reason: format!(
                        "no adapter is available for harness '{}'",
                        target.harness_id
                    ),
                },
                now + READINESS_RETRY_DELAY,
            ));
            return state.record_snapshot(target, &self.snapshots, now);
        };
        if let Err(reason) = adapter.validate_target(target) {
            let mut state = self.state();
            let now = Instant::now();
            let slot = state.slots.entry(target).or_default();
            slot.ever_checked = true;
            slot.checked_inspection = Some((
                Inspection::ProbeFailed { reason },
                now + READINESS_RETRY_DELAY,
            ));
            return state.record_snapshot(target, &self.snapshots, now);
        }

        loop {
            let mut answer = {
                let mut state = self.state();
                let now = Instant::now();
                let slot = state.slots.entry(target).or_default();
                slot.ever_checked = true;
                if slot.paused || slot.removed {
                    return slot.snapshot_with(target, slot.last_seq, now);
                }
                let same_force = force.as_ref().is_some_and(|token| {
                    slot.readiness_force
                        .as_ref()
                        .and_then(Weak::upgrade)
                        .is_some_and(|current| Arc::ptr_eq(&current, token))
                });
                if let Some(running) = &slot.readiness_running {
                    if force.is_none() || (same_force && slot.readiness_queued.is_none()) {
                        running.reply.subscribe()
                    } else {
                        slot.readiness_force = force.as_ref().map(Arc::downgrade);
                        slot.readiness_queued
                            .get_or_insert_with(|| watch::channel(None).0)
                            .subscribe()
                    }
                } else if let Some((insp, next_at)) = &slot.checked_inspection
                    && (same_force || (force.is_none() && now < *next_at))
                    && (!with_usage
                        || !adapter.combines_readiness_and_usage()
                        || slot.usage_cached.is_some()
                        || !adapter.harness().supports_usage
                        || !matches!(
                            insp,
                            Inspection::Installed {
                                login: LoginState::SignedIn,
                                ..
                            }
                        ))
                {
                    return slot.snapshot_with(target, slot.last_seq, now);
                } else {
                    slot.readiness_force = force.as_ref().map(Arc::downgrade);
                    let (sender, receiver) = watch::channel(None);
                    let generation = slot.readiness_gen;
                    slot.readiness_running = Some(RunningReadiness {
                        generation,
                        install_check_id: None,
                        reply: sender,
                    });
                    let monitor = Arc::clone(self);
                    let adapter = Arc::clone(&adapter);
                    let force_clone = force.clone();
                    let worker_fp = prefetched_fp.take();
                    tokio::spawn(async move {
                        monitor
                            .run_readiness_worker(
                                target,
                                adapter,
                                generation,
                                force_clone,
                                worker_fp,
                            )
                            .await;
                    });
                    receiver
                }
            };
            if let Ok(result) = answer.wait_for(Option::is_some).await
                && let Some(snapshot) = result.clone()
            {
                return snapshot;
            }
            // Invalidation dropped the obsolete sender; retry against the new generation.
            prefetched_fp = None;
        }
    }

    pub fn trigger_readiness(self: &Arc<Self>, target: HarnessTarget, force: bool) {
        let Some(adapter) = self.adapter(target.harness_id) else {
            return;
        };
        if adapter.validate_target(target).is_err() {
            return;
        }
        let mut state = self.state();
        let force_token = force.then(|| state.force_token());
        let slot = state.slots.entry(target).or_default();
        slot.ever_checked = true;
        if slot.paused || slot.removed || slot.readiness_running.is_some() {
            return;
        }
        slot.readiness_force = force_token.as_ref().map(Arc::downgrade);
        let (sender, _) = watch::channel(None);
        let generation = slot.readiness_gen;
        slot.readiness_running = Some(RunningReadiness {
            generation,
            install_check_id: None,
            reply: sender,
        });
        let monitor = Arc::clone(self);
        tokio::spawn(async move {
            monitor
                .run_readiness_worker(target, adapter, generation, force_token, None)
                .await;
        });
    }

    async fn run_readiness_worker(
        self: Arc<Self>,
        target: HarnessTarget,
        adapter: Arc<dyn HarnessAdapter>,
        generation: u64,
        mut force: Option<Arc<()>>,
        mut prefetched_fp: Option<u64>,
    ) {
        let mut drop_guard = ActivityOnDrop::new(self.probe_activity.clone(), self.wake.clone());
        loop {
            let (probe, fp_before) = self
                .execute_readiness_probe(
                    target,
                    &adapter,
                    generation,
                    force.as_ref(),
                    prefetched_fp.take(),
                )
                .await;
            let observed_identity =
                InstallationIdentity::observe_async(&probe.inspection, fp_before).await;

            // Update shared installation facts from system installations only so distinct
            // managed named executables or transient per-account failures cannot reset siblings.
            if adapter.combines_readiness_and_usage()
                && target.profile_id.is_none()
                && matches!(
                    probe.inspection,
                    Inspection::Installed { .. } | Inspection::Incompatible { .. }
                )
            {
                let reset_seq = {
                    let mut state = self.state();
                    let current_gen = state
                        .slots
                        .get(&target)
                        .is_some_and(|slot| slot.readiness_gen == generation);
                    let mut reset_seq = None;
                    if current_gen {
                        let prev = state.last_installations.get(target.harness_id);
                        if prev.is_some_and(|old| old != &observed_identity) {
                            reset_seq = state.reset_harness_entries(
                                target.harness_id,
                                Some((target, generation)),
                                None,
                                &self.snapshots,
                                Instant::now(),
                            );
                        }
                        state
                            .last_installations
                            .insert(target.harness_id, observed_identity);
                    }
                    reset_seq
                };
                if let Some(seq) = reset_seq {
                    self.locator
                        .advance_picker_metadata_seq(target.harness_id, seq);
                }
            }

            let mut persist_metadata: Option<(u64, Option<String>, HarnessOptions)> = None;
            let mut invalidate_metadata: Option<(u64, bool)> = None;
            let mut recorded_usage = false;
            let next_queued = {
                let mut state = self.state();
                let now = Instant::now();
                let Some(slot) = state
                    .slots
                    .get(&target)
                    .filter(|slot| slot.readiness_gen == generation)
                else {
                    break;
                };
                if slot.paused || slot.removed {
                    let snapshot = slot.snapshot_with(target, slot.last_seq, now);
                    if let Some(slot) = state.slots.get_mut(&target)
                        && let Some(running) = slot.readiness_running.take()
                    {
                        running.reply.send_replace(Some(snapshot));
                    }
                    break;
                }

                let mut inspection = probe.inspection;
                if let Inspection::Installed { login, .. } = &mut inspection
                    && *login == LoginState::SignedIn
                    && let Some(usage) = &probe.usage
                {
                    match usage.state {
                        UsageState::SignedOut => *login = LoginState::SignedOut,
                        UsageState::IdentityUnknown => *login = LoginState::Unknown,
                        _ => {}
                    }
                }

                let ttl = match &inspection {
                    Inspection::ProbeFailed { .. }
                    | Inspection::Installed {
                        login: LoginState::Unknown,
                        ..
                    } => READINESS_RETRY_DELAY,
                    _ => READINESS_TTL,
                };

                let new_version = match &inspection {
                    Inspection::Installed { version, .. }
                    | Inspection::Incompatible { version, .. } => version.clone(),
                    Inspection::NotInstalled | Inspection::ProbeFailed { .. } => None,
                };
                let usable = matches!(
                    &inspection,
                    Inspection::Installed {
                        login: LoginState::SignedIn
                            | LoginState::NonSubscription
                            | LoginState::Unknown,
                        ..
                    }
                ) && (target.profile_id.is_none()
                    || matches!(
                        &inspection,
                        Inspection::Installed {
                            login: LoginState::SignedIn,
                            ..
                        }
                    ));

                let mut usage_update_to_send = None;
                {
                    let slot = state.slots.entry(target).or_default();
                    let prev_version = slot.observed_version.clone();
                    if target.profile_id.is_none() {
                        slot.observed_version = new_version.clone();
                    }

                    match &inspection {
                        Inspection::NotInstalled => {
                            slot.clear_catalog_and_options();
                            slot.clear_skills_cache();
                            slot.retained_previous = None;
                            if target.profile_id.is_none() {
                                invalidate_metadata = Some((0, true));
                            }
                        }
                        Inspection::Incompatible { .. } => {
                            slot.clear_catalog_and_options();
                            slot.clear_skills_cache();
                            if target.profile_id.is_none() {
                                invalidate_metadata = Some((0, false));
                            }
                        }
                        _ if !usable
                            || (target.profile_id.is_none() && prev_version != new_version) =>
                        {
                            slot.clear_options_cache();
                            slot.clear_skills_cache();
                            if target.profile_id.is_none() {
                                invalidate_metadata = Some((0, false));
                            }
                        }
                        _ => {}
                    }

                    if adapter.harness().supports_usage {
                        match &inspection {
                            Inspection::Installed {
                                executable,
                                version,
                                login: LoginState::SignedIn,
                                ..
                            } => {
                                slot.login_epoch = slot.login_epoch.wrapping_add(1);
                                if slot
                                    .usage_cached
                                    .as_ref()
                                    .is_some_and(|e| is_login_failure(e.usage.state))
                                {
                                    slot.usage_cached = None;
                                }
                                let binding = UsageBinding {
                                    version: version.clone(),
                                    path: Some(executable.clone()),
                                };
                                let changed = slot
                                    .usage_binding
                                    .as_ref()
                                    .is_some_and(|prev| prev != &binding);
                                slot.usage_binding = Some(binding);
                                if changed {
                                    slot.invalidate_usage();
                                }
                                if let Some(fp) = fp_before {
                                    slot.usage_executable = Some(UsageExecutable::Checked {
                                        path: executable.clone(),
                                        fingerprint: fp,
                                    });
                                } else if changed
                                    || matches!(
                                        slot.usage_executable,
                                        Some(UsageExecutable::Invalidated)
                                    )
                                {
                                    slot.usage_executable = None;
                                }
                                if let Some(usage) = probe.usage {
                                    slot.bump_usage_generation();
                                    slot.record_usage(usage, slot.login_epoch, now);
                                    recorded_usage = true;
                                    usage_update_to_send = slot.current_usage_update(target, now);
                                }
                            }
                            _ => {
                                slot.usage_binding = None;
                                if let Some(usage) = probe.usage {
                                    slot.bump_usage_generation();
                                    slot.record_usage(usage, slot.login_epoch, now);
                                    recorded_usage = true;
                                    usage_update_to_send = slot.current_usage_update(target, now);
                                } else {
                                    slot.invalidate_usage();
                                }
                            }
                        }
                    }

                    if let Some(options_result) = probe.options {
                        slot.clear_options_cache();
                        if let Some((version, opts)) = slot.record_options_result(
                            adapter.harness().name,
                            target,
                            new_version,
                            &options_result,
                            now,
                        ) {
                            persist_metadata = Some((0, version, opts));
                            invalidate_metadata = None;
                        }
                    }

                    slot.checked_inspection = Some((inspection, now + ttl));
                }

                if target.profile_id.is_none() {
                    if let Some((seq, _, _)) = persist_metadata.as_mut() {
                        *seq = state.next_metadata_seq();
                    } else if let Some((seq, _)) = invalidate_metadata.as_mut() {
                        *seq = state.next_metadata_seq();
                    }
                } else {
                    persist_metadata = None;
                    invalidate_metadata = None;
                }

                if let Some(usage_update) = usage_update_to_send {
                    let _ = self.usage_updates.send(usage_update);
                }

                let snapshot = state.record_snapshot(target, &self.snapshots, now);
                let slot = state.slots.entry(target).or_default();
                if let Some(running) = slot.readiness_running.take() {
                    running.reply.send_replace(Some(snapshot));
                }
                if let Some(queued_reply) = slot.readiness_queued.take() {
                    slot.readiness_running = Some(RunningReadiness {
                        generation,
                        install_check_id: None,
                        reply: queued_reply,
                    });
                    Some(slot.readiness_force.as_ref().and_then(Weak::upgrade))
                } else {
                    None
                }
            };

            if let Some((seq, version, opts)) = persist_metadata {
                self.locator
                    .save_picker_metadata_sequenced_async(target.harness_id, seq, version, opts)
                    .await;
            } else if let Some((seq, remove_from_disk)) = invalidate_metadata {
                self.locator
                    .invalidate_picker_metadata_async(target.harness_id, seq, remove_from_disk)
                    .await;
            }
            drop_guard.disarm();
            if recorded_usage {
                self.notify_wake();
            } else {
                self.notify_activity();
            }

            match next_queued {
                Some(next_force) => {
                    drop_guard =
                        ActivityOnDrop::new(self.probe_activity.clone(), self.wake.clone());
                    force = next_force;
                }
                None => return,
            }
        }
    }

    async fn execute_readiness_probe(
        &self,
        target: HarnessTarget,
        adapter: &Arc<dyn HarnessAdapter>,
        generation: u64,
        force: Option<&Arc<()>>,
        prefetched_fp: Option<u64>,
    ) -> (TargetProbe, Option<u64>) {
        if adapter.combines_readiness_and_usage() {
            let fp_before = match prefetched_fp {
                Some(fp) => Some(fp),
                None => {
                    let fp_check = Arc::clone(adapter);
                    tokio::task::spawn_blocking(move || fp_check.installation_fingerprint())
                        .await
                        .ok()
                        .flatten()
                }
            };
            let probe = adapter.probe_target(target).await;
            let fp_check = Arc::clone(adapter);
            let fp_after = tokio::task::spawn_blocking(move || fp_check.installation_fingerprint())
                .await
                .ok()
                .flatten();
            if fp_before != fp_after {
                return (
                    TargetProbe {
                        inspection: Inspection::ProbeFailed {
                            reason: "The installation changed during the check.".to_owned(),
                        },
                        usage: None,
                        options: None,
                    },
                    fp_after,
                );
            }
            return (probe, fp_before);
        }

        if adapter.supports_profiles()
            && let Some((checks, fp)) = self
                .shared_installations(
                    target.harness_id,
                    force,
                    Some((target, generation)),
                    prefetched_fp,
                )
                .await
        {
            let mut inspection = if target.profile_id.is_some() {
                checks.named
            } else {
                checks.system
            };
            if let Inspection::Installed {
                executable, login, ..
            } = &mut inspection
            {
                *login = adapter.inspect_login(executable, target.profile_id).await;
            }
            return (
                TargetProbe {
                    inspection,
                    usage: None,
                    options: None,
                },
                fp,
            );
        }

        (
            TargetProbe {
                inspection: adapter.inspect_target(target).await,
                usage: None,
                options: None,
            },
            None,
        )
    }

    pub async fn check_installations(&self) {
        let _ = self.check_installations_fingerprints().await;
    }

    async fn check_installations_fingerprints(&self) -> HashMap<&'static str, u64> {
        let tracked: Vec<(&'static str, InstallationIdentity, Arc<dyn HarnessAdapter>)> = {
            let state = self.state();
            state
                .last_installations
                .iter()
                .filter_map(|(&id, identity)| {
                    self.adapters
                        .get(id)
                        .map(|adapter| (id, identity.clone(), Arc::clone(adapter)))
                })
                .collect()
        };
        if tracked.is_empty() {
            return HashMap::new();
        }
        let results = tokio::task::spawn_blocking(move || {
            tracked
                .into_iter()
                .map(|(id, expected, adapter)| {
                    let current_fp = adapter.installation_fingerprint();
                    let replaced = if expected.fingerprint != current_fp {
                        true
                    } else if expected.fingerprint.is_none() {
                        expected
                            .path
                            .as_deref()
                            .and_then(InstallationIdentity::file)
                            != expected.file
                    } else {
                        false
                    };
                    (id, expected, current_fp, replaced)
                })
                .collect::<Vec<_>>()
        })
        .await
        .unwrap_or_default();
        let mut fingerprints = HashMap::new();
        let mut woke = false;
        let mut advanced = Vec::new();
        {
            let mut state = self.state();
            let now = Instant::now();
            for (id, expected, current_fp, replaced) in results {
                if let Some(fp) = current_fp {
                    fingerprints.insert(id, fp);
                }
                if replaced && state.last_installations.get(id) == Some(&expected) {
                    state.installations.remove(id);
                    state.last_installations.remove(id);
                    if let Some(seq) =
                        state.reset_harness_entries(id, None, None, &self.snapshots, now)
                    {
                        advanced.push((id, seq));
                    }
                    woke = true;
                }
            }
        }
        for (id, seq) in advanced {
            self.locator.advance_picker_metadata_seq(id, seq);
        }
        if woke {
            self.notify_wake();
        }
        fingerprints
    }

    pub async fn check_installation(&self, harness_id: &'static str) {
        let _ = self.check_installation_fingerprint(harness_id).await;
    }

    async fn check_installation_fingerprint(&self, harness_id: &'static str) -> Option<u64> {
        let expected = self.state().last_installations.get(harness_id).cloned()?;
        self.check_installation_expected(harness_id, expected).await
    }

    async fn check_installation_expected(
        &self,
        harness_id: &'static str,
        expected: InstallationIdentity,
    ) -> Option<u64> {
        let adapter = self.adapter(harness_id)?;
        let fp_check = Arc::clone(&adapter);
        let check = expected.clone();
        let (current_fp, replaced) = tokio::task::spawn_blocking(move || {
            let current_fp = fp_check.installation_fingerprint();
            let replaced = if check.fingerprint != current_fp {
                true
            } else if check.fingerprint.is_none() {
                check.path.as_deref().and_then(InstallationIdentity::file) != check.file
            } else {
                false
            };
            (current_fp, replaced)
        })
        .await
        .unwrap_or((None, false));
        if replaced {
            let mut state = self.state();
            if state.last_installations.get(harness_id) == Some(&expected) {
                state.installations.remove(harness_id);
                state.last_installations.remove(harness_id);
                let reset_seq = state.reset_harness_entries(
                    harness_id,
                    None,
                    None,
                    &self.snapshots,
                    Instant::now(),
                );
                drop(state);
                if let Some(seq) = reset_seq {
                    self.locator.advance_picker_metadata_seq(harness_id, seq);
                }
                self.notify_wake();
            }
        }
        current_fp
    }

    pub async fn installations(
        &self,
        harness_id: &'static str,
        force: bool,
    ) -> Option<Installations> {
        let checked_fp = self.check_installation_fingerprint(harness_id).await;
        let token = force.then(|| self.state().force_token());
        self.shared_installations(harness_id, token.as_ref(), None, checked_fp)
            .await
            .map(|(checks, _)| checks)
    }

    async fn shared_installations(
        &self,
        harness_id: &'static str,
        force: Option<&Arc<()>>,
        caller: Option<(HarnessTarget, u64)>,
        prefetched_fp: Option<u64>,
    ) -> Option<(Installations, Option<u64>)> {
        let adapter = self.adapter(harness_id)?;
        let (check_id, cell) = {
            let mut state = self.state();
            let now = Instant::now();
            let existing = state
                .installations
                .get(harness_id)
                .filter(|check| match force {
                    Some(token) => check
                        .force
                        .as_ref()
                        .and_then(Weak::upgrade)
                        .is_some_and(|current| Arc::ptr_eq(&current, token)),
                    None => check.cell.get().is_none_or(|obs| now < obs.expires_at),
                });
            let (check_id, cell) = if let Some(existing) = existing {
                (existing.id, Arc::clone(&existing.cell))
            } else {
                let id = state.next_install_check_id;
                state.next_install_check_id = id.wrapping_add(1);
                let cell = Arc::new(OnceCell::new());
                state.installations.insert(
                    harness_id,
                    InstallationCheck {
                        id,
                        force: force.map(Arc::downgrade),
                        cell: Arc::clone(&cell),
                    },
                );
                (id, cell)
            };
            if let Some((target, generation)) = caller
                && let Some(slot) = state.slots.get_mut(&target)
                && let Some(running) = slot.readiness_running.as_mut()
                && running.generation == generation
            {
                running.install_check_id = Some(check_id);
            }
            (check_id, cell)
        };

        let obs = cell
            .get_or_init(|| async {
                let fp_before = match prefetched_fp {
                    Some(fp) => Some(fp),
                    None => {
                        let fp_check = Arc::clone(&adapter);
                        tokio::task::spawn_blocking(move || fp_check.installation_fingerprint())
                            .await
                            .ok()
                            .flatten()
                    }
                };
                let mut inspection = adapter.inspect_installation().await;
                let fp_check = Arc::clone(&adapter);
                let fp_after =
                    tokio::task::spawn_blocking(move || fp_check.installation_fingerprint())
                        .await
                        .ok()
                        .flatten();
                if fp_before != fp_after {
                    let failed = Inspection::ProbeFailed {
                        reason: "The installation changed during the check.".to_owned(),
                    };
                    inspection = Some(Installations {
                        system: failed.clone(),
                        named: failed,
                    });
                }
                let ttl = if inspection.as_ref().is_some_and(|checks| {
                    matches!(checks.system, Inspection::ProbeFailed { .. })
                        || matches!(checks.named, Inspection::ProbeFailed { .. })
                }) {
                    READINESS_RETRY_DELAY
                } else {
                    READINESS_TTL
                };
                if let Some(facts) = &inspection {
                    let observed =
                        InstallationIdentity::observe_async(&facts.system, fp_before).await;
                    let reset_seq = {
                        let mut state = self.state();
                        let still_current = state
                            .installations
                            .get(harness_id)
                            .is_some_and(|check| Arc::ptr_eq(&cell, &check.cell));
                        let mut reset_seq = None;
                        if still_current {
                            if state
                                .last_installations
                                .get(harness_id)
                                .is_some_and(|old| old != &observed)
                            {
                                reset_seq = state.reset_harness_entries(
                                    harness_id,
                                    None,
                                    Some(check_id),
                                    &self.snapshots,
                                    Instant::now(),
                                );
                            }
                            state.last_installations.insert(harness_id, observed);
                        }
                        reset_seq
                    };
                    if let Some(seq) = reset_seq {
                        self.locator.advance_picker_metadata_seq(harness_id, seq);
                    }
                }
                InstallationObservation {
                    inspection,
                    fingerprint: fp_before,
                    expires_at: Instant::now() + ttl,
                }
            })
            .await;
        obs.inspection
            .clone()
            .map(|checks| (checks, obs.fingerprint))
    }

    // ------------------------------------------------------------------
    // Usage engine (absorbed from UsageCache) & live rate-limit ingestion
    // ------------------------------------------------------------------

    pub fn bind_usage_executable(&self, target: HarnessTarget, path: PathBuf, fingerprint: u64) {
        self.state()
            .slots
            .entry(target)
            .or_default()
            .usage_executable = Some(UsageExecutable::Checked { path, fingerprint });
    }

    pub fn confirm_usage_login(&self, target: HarnessTarget) {
        let mut state = self.state();
        let now = Instant::now();
        let cleared = {
            let slot = state.slots.entry(target).or_default();
            slot.login_epoch = slot.login_epoch.wrapping_add(1);
            if slot
                .usage_cached
                .as_ref()
                .is_some_and(|entry| is_login_failure(entry.usage.state))
            {
                slot.usage_cached = None;
                true
            } else {
                false
            }
        };
        if cleared {
            state.record_snapshot(target, &self.snapshots, now);
        }
    }

    pub fn usage_login_is_current(&self, update: &HarnessUsageUpdate) -> bool {
        self.state()
            .slots
            .get(&update.target())
            .is_some_and(|slot| slot.matches_observation(update))
    }

    pub fn invalidate_current_usage_login(&self, update: &HarnessUsageUpdate) -> Option<u64> {
        if !is_login_failure(update.usage.state) {
            return None;
        }
        let mut state = self.state();
        let target = update.target();
        let slot = state
            .slots
            .get_mut(&target)
            .filter(|slot| slot.matches_observation(update))?;
        slot.invalidate_usage();
        let generation = slot.usage_generation;
        state.record_snapshot(target, &self.snapshots, Instant::now());
        Some(generation)
    }

    pub fn cached_usage(&self, target: HarnessTarget) -> Option<HarnessUsage> {
        self.state()
            .slots
            .get(&target)
            .and_then(|slot| slot.usage_cached.as_ref())
            .map(|entry| entry.usage.clone())
    }

    pub fn usage_generation(&self, target: HarnessTarget) -> u64 {
        self.state()
            .slots
            .get(&target)
            .map_or(0, |slot| slot.usage_generation)
    }

    pub fn cached_usages(&self) -> Vec<HarnessUsageUpdate> {
        Self::usage_snapshot(&self.state())
    }

    pub fn due_usage_targets(&self, targets: &[HarnessTarget], now: Instant) -> Vec<HarnessTarget> {
        let state = self.state();
        targets
            .iter()
            .copied()
            .filter(|target| match state.slots.get(target) {
                None => true,
                Some(slot) => {
                    if slot.paused
                        || slot.removed
                        || slot.has_current_usage_probe()
                        || matches!(slot.usage_executable, Some(UsageExecutable::Invalidated))
                    {
                        return false;
                    }
                    slot.usage_cached
                        .as_ref()
                        .is_none_or(|entry| now >= entry.next_auto_at)
                }
            })
            .collect()
    }

    pub fn next_usage_refresh_at(
        &self,
        targets: &[HarnessTarget],
        now: Instant,
    ) -> Option<Instant> {
        let state = self.state();
        let mut earliest: Option<Instant> = None;
        for target in targets {
            let due_at = match state.slots.get(target) {
                None => Some(now),
                Some(slot) => {
                    if slot.paused
                        || slot.removed
                        || slot.has_current_usage_probe()
                        || matches!(slot.usage_executable, Some(UsageExecutable::Invalidated))
                    {
                        None
                    } else {
                        Some(
                            slot.usage_cached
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

    pub fn invalidate_target_usage(&self, target: HarnessTarget) {
        let mut state = self.state();
        if let Some(slot) = state.slots.get_mut(&target) {
            slot.invalidate_usage();
            state.record_snapshot(target, &self.snapshots, Instant::now());
        }
    }

    pub fn invalidate_all_usage(&self) {
        let mut state = self.state();
        let now = Instant::now();
        let targets: Vec<HarnessTarget> = state.slots.keys().copied().collect();
        for target in targets {
            if let Some(slot) = state.slots.get_mut(&target) {
                slot.invalidate_usage();
                state.record_snapshot(target, &self.snapshots, now);
            }
        }
    }

    /// Rebinds ready usage-reporting slots after `invalidate_all_usage()` so
    /// polling resumes with refreshed generations.
    pub fn resume_usage_after_invalidation(&self) {
        let mut state = self.state();
        let now = Instant::now();
        let targets: Vec<HarnessTarget> = state.slots.keys().copied().collect();
        for target in targets {
            let fp = state
                .last_installations
                .get(target.harness_id)
                .and_then(|install| install.fingerprint);
            let supports_usage = self
                .adapters
                .get(target.harness_id)
                .is_some_and(|adapter| adapter.harness().supports_usage);
            if !supports_usage {
                continue;
            }
            let rebound = if let Some(slot) = state.slots.get_mut(&target) {
                if slot.paused || slot.removed {
                    false
                } else if let Some((
                    Inspection::Installed {
                        executable,
                        login: LoginState::SignedIn,
                        ..
                    },
                    _,
                )) = slot.checked_inspection.clone()
                {
                    if let Some(fp) = fp {
                        slot.usage_executable = Some(UsageExecutable::Checked {
                            path: executable,
                            fingerprint: fp,
                        });
                    } else if matches!(slot.usage_executable, Some(UsageExecutable::Invalidated)) {
                        slot.usage_executable = None;
                    }
                    true
                } else {
                    false
                }
            } else {
                false
            };
            if rebound {
                state.record_snapshot(target, &self.snapshots, now);
            }
        }
        drop(state);
        self.notify_wake();
    }

    pub fn trigger_usage(self: &Arc<Self>, target: HarnessTarget) {
        let Some(adapter) = self.adapter(target.harness_id) else {
            return;
        };
        if !adapter.harness().supports_usage || adapter.validate_target(target).is_err() {
            return;
        }
        if let UsageReadPlan::Spawn {
            generation,
            result_tx,
            ..
        } = self.plan_usage_read(target, false, Instant::now())
        {
            let monitor = Arc::clone(self);
            tokio::spawn(async move {
                monitor
                    .run_usage_worker(target, adapter, generation, result_tx)
                    .await;
            });
        }
    }

    pub async fn read_usage(self: &Arc<Self>, target: HarnessTarget, force: bool) -> HarnessUsage {
        let Some(adapter) = self.adapter(target.harness_id) else {
            return HarnessUsage::empty(UsageState::Unavailable);
        };
        if !adapter.harness().supports_usage {
            return HarnessUsage::empty(UsageState::NotReported);
        }
        if adapter.validate_target(target).is_err() {
            return HarnessUsage::empty(UsageState::Unavailable);
        }
        self.check_installation(target.harness_id).await;

        let plan = self.plan_usage_read(target, force, Instant::now());
        let mut rx = match plan {
            UsageReadPlan::Hit(usage) => return usage,
            UsageReadPlan::Wait(rx) => rx,
            UsageReadPlan::Spawn {
                generation,
                result_tx,
                result_rx,
            } => {
                let monitor = Arc::clone(self);
                // The worker owns its process lifecycle even if every caller stops waiting.
                tokio::spawn(async move {
                    monitor
                        .run_usage_worker(target, adapter, generation, result_tx)
                        .await;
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
                    || self.state().slots.get(&target).is_some_and(|slot| {
                        slot.login_epoch == result.login_epoch
                            && slot.observation == result.observation
                    })
            })
            .map(|result| result.usage)
            .unwrap_or_else(|| HarnessUsage::empty(UsageState::Unavailable))
    }

    fn plan_usage_read(&self, target: HarnessTarget, force: bool, now: Instant) -> UsageReadPlan {
        let mut state = self.state();
        let slot = state.slots.entry(target).or_default();

        if slot.paused
            || slot.removed
            || matches!(slot.usage_executable, Some(UsageExecutable::Invalidated))
        {
            return UsageReadPlan::Hit(HarnessUsage::empty(UsageState::Unavailable));
        }

        if !force {
            if let Some(entry) = slot.usage_cached.as_ref()
                && now < entry.next_auto_at
            {
                return UsageReadPlan::Hit(entry.usage.clone());
            }
            if let Some(active) = slot.usage_active.as_ref() {
                if slot.is_current_usage(active) {
                    return UsageReadPlan::Wait(active.result.clone());
                }
                return UsageReadPlan::Wait(Self::queue_usage_follow_up(slot, false));
            }
            let (result_tx, result_rx) = watch::channel(None);
            slot.usage_active = Some(ActiveUsageProbe {
                is_forced: false,
                generation: slot.usage_generation,
                login_epoch: slot.login_epoch,
                result: result_rx.clone(),
            });
            return UsageReadPlan::Spawn {
                generation: slot.usage_generation,
                result_tx,
                result_rx,
            };
        }

        // Forced read: bypass TTL and backoff.
        if let Some(active) = slot.usage_active.as_ref() {
            if active.is_forced && slot.is_current_usage(active) && slot.usage_queued.is_none() {
                return UsageReadPlan::Wait(active.result.clone());
            }
            return UsageReadPlan::Wait(Self::queue_usage_follow_up(slot, true));
        }

        let (result_tx, result_rx) = watch::channel(None);
        slot.usage_active = Some(ActiveUsageProbe {
            is_forced: true,
            generation: slot.usage_generation,
            login_epoch: slot.login_epoch,
            result: result_rx.clone(),
        });
        UsageReadPlan::Spawn {
            generation: slot.usage_generation,
            result_tx,
            result_rx,
        }
    }

    fn queue_usage_follow_up(
        slot: &mut TargetSlot,
        force: bool,
    ) -> watch::Receiver<Option<UsageProbeResult>> {
        if let Some(queued) = slot.usage_queued.as_mut()
            && queued.generation == slot.usage_generation
        {
            if force {
                queued.is_forced = true;
            }
            return queued.result_rx.clone();
        }
        let (result_tx, result_rx) = watch::channel(None);
        slot.usage_queued = Some(QueuedUsageProbe {
            is_forced: force,
            generation: slot.usage_generation,
            result_tx,
            result_rx: result_rx.clone(),
        });
        result_rx
    }

    async fn run_usage_worker(
        self: Arc<Self>,
        target: HarnessTarget,
        adapter: Arc<dyn HarnessAdapter>,
        mut generation: u64,
        mut result_tx: watch::Sender<Option<UsageProbeResult>>,
    ) {
        let mut drop_guard = ActivityOnDrop::new(self.probe_activity.clone(), self.wake.clone());
        loop {
            let (executable, login_epoch) = {
                let mut state = self.state();
                state
                    .slots
                    .get_mut(&target)
                    .map(|slot| {
                        if let Some(active) = &mut slot.usage_active {
                            active.login_epoch = slot.login_epoch;
                        }
                        (slot.usage_executable.clone(), slot.login_epoch)
                    })
                    .unwrap_or_default()
            };
            let usage = match executable {
                Some(UsageExecutable::Checked { path, fingerprint }) => {
                    let check = Arc::clone(&adapter);
                    let before =
                        tokio::task::spawn_blocking(move || check.installation_fingerprint())
                            .await
                            .ok()
                            .flatten();
                    if before == Some(fingerprint) {
                        let usage = adapter.read_usage_at(&path, target.profile_id).await;
                        let check = Arc::clone(&adapter);
                        let after =
                            tokio::task::spawn_blocking(move || check.installation_fingerprint())
                                .await
                                .ok()
                                .flatten();
                        (after == Some(fingerprint)).then_some(usage)
                    } else {
                        None
                    }
                }
                Some(UsageExecutable::Invalidated) => None,
                None => Some(adapter.read_usage_target(target).await),
            };
            let now = Instant::now();
            let (next, recorded) = {
                let mut state = self.state();
                let mut recorded = false;
                let mut usage_update = None;
                let (result, observation) = {
                    let slot = state.slots.entry(target).or_default();
                    let result = if !slot.paused
                        && !slot.removed
                        && generation == slot.usage_generation
                        && let Some(usage) = usage
                        && (login_epoch == slot.login_epoch || !is_login_failure(usage.state))
                    {
                        let state_kind = usage.state;
                        slot.record_usage(usage.clone(), login_epoch, now);
                        if is_login_failure(state_kind) {
                            slot.downgrade_readiness_on_login_failure(state_kind, now);
                        }
                        recorded = true;
                        usage_update = slot.current_usage_update(target, now);
                        usage
                    } else {
                        HarnessUsage::empty(UsageState::Unavailable)
                    };
                    (result, slot.observation)
                };
                if let Some(update) = usage_update {
                    let _ = self.usage_updates.send(update);
                    state.record_snapshot(target, &self.snapshots, now);
                }
                let _ = result_tx.send(Some(UsageProbeResult {
                    usage: result,
                    login_epoch,
                    observation,
                }));
                let slot = state.slots.entry(target).or_default();
                let next = if let Some(queued) = slot.usage_queued.take() {
                    slot.usage_active = Some(ActiveUsageProbe {
                        is_forced: queued.is_forced,
                        generation: queued.generation,
                        login_epoch: slot.login_epoch,
                        result: queued.result_rx,
                    });
                    Some((queued.generation, queued.result_tx))
                } else {
                    slot.usage_active = None;
                    None
                };
                (next, recorded)
            };
            drop_guard.disarm();
            if recorded {
                self.notify_wake();
            } else {
                self.notify_activity();
            }
            match next {
                Some((next_gen, next_tx)) => {
                    drop_guard =
                        ActivityOnDrop::new(self.probe_activity.clone(), self.wake.clone());
                    generation = next_gen;
                    result_tx = next_tx;
                }
                None => return,
            }
        }
    }

    /// Folds a live mid-turn rate-limit update from an active Chat session into
    /// `target`'s usage slot and resets its 3-minute cold poll timer.
    pub fn ingest_live_rate_limits(&self, target: HarnessTarget, update: LiveRateLimitUpdate) {
        let Some(adapter) = self.adapter(target.harness_id) else {
            return;
        };
        if !adapter.harness().supports_usage || adapter.validate_target(target).is_err() {
            return;
        }
        let mut state = self.state();
        let now = Instant::now();
        let slot = state.slots.entry(target).or_default();
        if slot.paused
            || slot.removed
            || matches!(slot.usage_executable, Some(UsageExecutable::Invalidated))
            || slot
                .usage_cached
                .as_ref()
                .is_some_and(|entry| is_login_failure(entry.usage.state))
            || slot.checked_inspection.as_ref().is_some_and(|(insp, _)| {
                !matches!(
                    insp,
                    Inspection::Installed {
                        login: LoginState::SignedIn | LoginState::NonSubscription,
                        ..
                    }
                )
            })
        {
            return;
        }
        let existing = slot.usage_cached.as_ref().map(|entry| &entry.usage);
        let baseline = existing
            .filter(|usage| usage.state == UsageState::Reported)
            .or_else(|| {
                slot.retained_previous
                    .as_ref()
                    .filter(|(_, expires)| now < *expires)
                    .map(|(usage, _)| usage)
            });
        if baseline.is_some_and(|usage| usage.read_at.is_some_and(|read| update.observed_at < read))
        {
            return;
        }
        let Some(merged) =
            merge_live_rate_limits(existing, slot.retained_previous.as_ref(), &update, now)
        else {
            return;
        };
        let login_epoch = slot.login_epoch;
        slot.bump_usage_generation();
        slot.record_usage(merged, login_epoch, now);
        if let Some(usage_update) = slot.current_usage_update(target, now) {
            let _ = self.usage_updates.send(usage_update);
        }
        state.record_snapshot(target, &self.snapshots, now);
        drop(state);
        self.notify_wake();
    }

    // ------------------------------------------------------------------
    // Target-keyed coalesced options & skills caches (SingleFlight)
    // ------------------------------------------------------------------

    /// Reads options (models, efforts, permissions) for `target` with `OPTIONS_TTL`
    /// caching and `SingleFlight` coalescing across concurrent callers.
    pub async fn options(
        self: &Arc<Self>,
        target: HarnessTarget,
        force: bool,
    ) -> Result<HarnessOptions, String> {
        let adapter = self.adapter(target.harness_id).ok_or_else(|| {
            format!(
                "no adapter is available for harness '{}'",
                target.harness_id
            )
        })?;
        adapter.validate_target(target)?;

        let (inflight, version) = {
            let mut state = self.state();
            let slot = state.slots.entry(target).or_default();
            if slot.paused {
                return Err(PAUSED_ACCOUNT_REASON.to_owned());
            }
            if slot.removed {
                return Err(REMOVED_ACCOUNT_REASON.to_owned());
            }
            let version = slot.observed_version.clone();
            if !force
                && let Some(cached) = &slot.options_cached
                && cached.version == version
                && cached.asked_at.elapsed() < OPTIONS_TTL
            {
                return Ok(cached.options.clone());
            }
            if let Some(existing) = slot.options_inflight.as_ref().and_then(Weak::upgrade)
                && existing.generation == slot.options_gen
                && existing.version == version
                && (!force || existing.is_forced)
            {
                (existing, version)
            } else {
                slot.options_gen = slot.options_gen.wrapping_add(1);
                let generation = slot.options_gen;
                let inflight = Arc::new(InflightOptions {
                    is_forced: force,
                    generation,
                    version: version.clone(),
                    cell: OnceCell::new(),
                    committed: AtomicBool::new(false),
                });
                slot.options_inflight = Some(Arc::downgrade(&inflight));
                (inflight, version)
            }
        };

        let result = inflight
            .cell
            .get_or_init(|| async { adapter.options_target(target).await })
            .await
            .clone();

        if !inflight.committed.swap(true, Ordering::AcqRel) {
            let mut persist_metadata: Option<(u64, Option<String>, HarnessOptions)> = None;
            {
                let mut state = self.state();
                let now = Instant::now();
                let should_emit = if let Some(slot) = state.slots.get_mut(&target)
                    && slot.options_gen == inflight.generation
                    && !slot.paused
                    && !slot.removed
                {
                    slot.options_inflight = None;
                    if let Some((version, opts)) = slot.record_options_result(
                        adapter.harness().name,
                        target,
                        version,
                        &result,
                        now,
                    ) && target.profile_id.is_none()
                    {
                        let seq = state.next_metadata_seq();
                        persist_metadata = Some((seq, version, opts));
                    }
                    true
                } else {
                    false
                };
                if should_emit {
                    state.record_snapshot(target, &self.snapshots, now);
                }
            }
            if let Some((seq, version, opts)) = persist_metadata {
                self.locator
                    .save_picker_metadata_sequenced_async(target.harness_id, seq, version, opts)
                    .await;
            }
        }

        result
    }

    /// Lists enabled skills for `(target, folder)` with `OPTIONS_TTL` caching,
    /// bounded per-target folder retention, and `SingleFlight` coalescing.
    pub async fn skills(
        self: &Arc<Self>,
        target: HarnessTarget,
        folder: &Path,
        force: bool,
    ) -> Result<Vec<HarnessSkill>, String> {
        let adapter = self.adapter(target.harness_id).ok_or_else(|| {
            format!(
                "no adapter is available for harness '{}'",
                target.harness_id
            )
        })?;
        adapter.validate_target(target)?;
        let folder_key = folder.to_path_buf();

        let inflight = {
            let mut state = self.state();
            let slot = state.slots.entry(target).or_default();
            if slot.paused {
                return Err(PAUSED_ACCOUNT_REASON.to_owned());
            }
            if slot.removed {
                return Err(REMOVED_ACCOUNT_REASON.to_owned());
            }
            if !force
                && let Some(entry) = slot.skills_cached.get_mut(&folder_key)
                && entry.asked_at.elapsed() < OPTIONS_TTL
            {
                slot.skills_tick = slot.skills_tick.wrapping_add(1);
                entry.last_used = slot.skills_tick;
                return Ok(entry.skills.clone());
            }
            let folder_gen = *slot.skills_folder_gen.get(&folder_key).unwrap_or(&0);
            if let Some(existing) = slot
                .skills_inflight
                .get(&folder_key)
                .and_then(Weak::upgrade)
                && existing.target_gen == slot.skills_gen
                && existing.folder_gen == folder_gen
                && (!force || existing.is_forced)
            {
                existing
            } else {
                let next_folder_gen = folder_gen.wrapping_add(1);
                slot.skills_folder_gen
                    .insert(folder_key.clone(), next_folder_gen);
                let inflight = Arc::new(InflightSkills {
                    is_forced: force,
                    target_gen: slot.skills_gen,
                    folder_gen: next_folder_gen,
                    cell: OnceCell::new(),
                    committed: AtomicBool::new(false),
                });
                slot.skills_inflight
                    .insert(folder_key.clone(), Arc::downgrade(&inflight));
                inflight
            }
        };

        let result = inflight
            .cell
            .get_or_init(|| async { adapter.skills_target(target, folder).await })
            .await
            .clone();

        if !inflight.committed.swap(true, Ordering::AcqRel) {
            let mut state = self.state();
            if let Some(slot) = state.slots.get_mut(&target)
                && slot.skills_gen == inflight.target_gen
                && slot
                    .skills_folder_gen
                    .get(&folder_key)
                    .copied()
                    .unwrap_or(0)
                    == inflight.folder_gen
                && !slot.paused
                && !slot.removed
            {
                slot.skills_inflight.remove(&folder_key);
                if let Ok(skills) = &result {
                    if !slot.skills_cached.contains_key(&folder_key)
                        && slot.skills_cached.len() >= MAX_CACHED_SKILL_FOLDERS
                        && let Some(oldest_key) = slot
                            .skills_cached
                            .iter()
                            .min_by_key(|(_, entry)| entry.last_used)
                            .map(|(k, _)| k.clone())
                    {
                        slot.skills_cached.remove(&oldest_key);
                    }
                    slot.skills_tick = slot.skills_tick.wrapping_add(1);
                    let tick = slot.skills_tick;
                    slot.skills_cached.insert(
                        folder_key,
                        CachedSkillsEntry {
                            asked_at: Instant::now(),
                            skills: skills.clone(),
                            last_used: tick,
                        },
                    );
                }
            }
        }

        result
    }

    // ------------------------------------------------------------------
    // Focus recheck, profiles, invalidation, updates
    // ------------------------------------------------------------------

    /// Sets pause/removed flags on `target` (`paused` takes precedence during restore).
    pub fn set_target_login_state(&self, target: HarnessTarget, paused: bool, removed: bool) {
        let mut state = self.state();
        let now = Instant::now();
        let slot = state.slots.entry(target).or_default();
        slot.reset_all(paused, removed);
        state.record_snapshot(target, &self.snapshots, now);
        drop(state);
        self.notify_wake();
    }

    /// Re-reads `adapter.usage_profiles()` off the async executor, registers new
    /// profiles as `Pending`, marks vanished non-paused profiles as `Removed`, and wakes scheduling.
    pub async fn notify_profiles_changed_async(
        &self,
        harness_id: &'static str,
    ) -> Vec<HarnessTarget> {
        let Some(adapter) = self.adapter(harness_id) else {
            return Vec::new();
        };
        if !adapter.supports_profiles() {
            return Vec::new();
        }
        let catalog = read_usage_profiles_async(adapter).await;
        let mut state = self.state();
        let now = Instant::now();
        let added =
            state.reconcile_profiles_catalog(harness_id, catalog.as_ref(), &self.snapshots, now);
        drop(state);
        self.notify_wake();
        added
    }

    /// Re-reads `adapter.usage_profiles()`, registers new profiles as `Pending`,
    /// marks vanished non-paused profiles as `Removed`, and wakes scheduling.
    pub fn notify_profiles_changed(&self, harness_id: &'static str) -> Vec<HarnessTarget> {
        let Some(adapter) = self.adapter(harness_id) else {
            return Vec::new();
        };
        if !adapter.supports_profiles() {
            return Vec::new();
        }
        let catalog = adapter.usage_profiles().ok();
        let mut state = self.state();
        let now = Instant::now();
        let added =
            state.reconcile_profiles_catalog(harness_id, catalog.as_ref(), &self.snapshots, now);
        drop(state);
        self.notify_wake();
        added
    }

    /// Updates the set of named profiles kept alive by running Chats.
    pub fn set_live_profiles(&self, profiles: HashMap<&'static str, HashSet<Uuid>>) {
        let mut state = self.state();
        if state.live_profiles != profiles {
            state.live_profiles = profiles;
            drop(state);
            self.notify_wake();
        }
    }

    pub fn is_force_refreshing(&self) -> bool {
        self.state()
            .force_refresh
            .upgrade()
            .is_some_and(|batch| batch.get().is_none())
    }

    pub fn has_not_installed(&self) -> bool {
        let state = self.state();
        self.order.iter().any(|&id| {
            state
                .slots
                .get(&HarnessTarget::system(id))
                .and_then(|slot| slot.checked_inspection.as_ref())
                .is_some_and(|(insp, _)| matches!(insp, Inspection::NotInstalled))
        })
    }

    pub fn has_ready_usage_targets(&self) -> bool {
        let state = self.state();
        state.slots.iter().any(|(&target, slot)| {
            !slot.paused
                && !slot.removed
                && !matches!(slot.usage_executable, Some(UsageExecutable::Invalidated))
                && self
                    .adapters
                    .get(target.harness_id)
                    .is_some_and(|adapter| adapter.harness().supports_usage)
                && matches!(
                    slot.checked_inspection,
                    Some((
                        Inspection::Installed {
                            login: LoginState::SignedIn,
                            ..
                        },
                        _
                    ))
                )
        })
    }

    /// Refreshes `PATH` in the background when any system Harness is `NotInstalled`,
    /// invalidating only those that are still `NotInstalled` when the refresh finishes.
    pub async fn refresh_not_installed_on_focus(self: &Arc<Self>) {
        let missing: Vec<&'static str> = {
            let state = self.state();
            self.order
                .iter()
                .copied()
                .filter(|&id| {
                    state
                        .slots
                        .get(&HarnessTarget::system(id))
                        .and_then(|slot| slot.checked_inspection.as_ref())
                        .is_some_and(|(insp, _)| matches!(insp, Inspection::NotInstalled))
                })
                .collect()
        };
        if missing.is_empty() {
            return;
        }
        let path_changed = self.locator.refresh_path_async().await;
        let found_missing: HashSet<&'static str> = if path_changed {
            missing.iter().copied().collect()
        } else {
            let mut set = tokio::task::JoinSet::new();
            for &id in &missing {
                let locator = Arc::clone(&self.locator);
                set.spawn(
                    async move { (id, locator.find_harness_by_key_async(id).await.is_some()) },
                );
            }
            let mut found = HashSet::new();
            while let Some(res) = set.join_next().await {
                if let Ok((id, true)) = res {
                    found.insert(id);
                }
            }
            found
        };
        let mut invalidated = false;
        for id in missing {
            if !found_missing.contains(id) {
                continue;
            }
            let reset_seq = {
                let mut state = self.state();
                let still_missing = state
                    .slots
                    .get(&HarnessTarget::system(id))
                    .and_then(|slot| slot.checked_inspection.as_ref())
                    .is_some_and(|(insp, _)| matches!(insp, Inspection::NotInstalled));
                if still_missing {
                    state.installations.remove(id);
                    state.last_installations.remove(id);
                    let seq = state.reset_harness_entries(
                        id,
                        None,
                        None,
                        &self.snapshots,
                        Instant::now(),
                    );
                    invalidated = true;
                    seq
                } else {
                    None
                }
            };
            if let Some(seq) = reset_seq {
                self.locator.advance_picker_metadata_seq(id, seq);
            }
        }
        if invalidated {
            self.notify_wake();
        }
    }

    /// Advances due readiness checks (and usage polls when `allow_usage` is true)
    /// and returns the next wake deadline.
    pub async fn tick_due(self: &Arc<Self>, now: Instant, allow_usage: bool) -> Option<Instant> {
        let (checked_fps, catalogs) = tokio::join!(
            self.check_installations_fingerprints(),
            self.read_all_usage_profiles()
        );

        let mut next: Option<Instant> = None;
        let mut ready_usage_targets = Vec::new();
        {
            let mut state = self.state();
            let mut eligible_by_harness: HashMap<&'static str, HashSet<Uuid>> = HashMap::new();
            for &id in &self.order {
                if let Some(catalog) = catalogs.get(id) {
                    state.reconcile_profiles_catalog(id, catalog.as_ref(), &self.snapshots, now);
                    match catalog {
                        None => {
                            let retry_at = now + READINESS_RETRY_DELAY;
                            next = Some(next.map_or(retry_at, |cur| cur.min(retry_at)));
                        }
                        Some((profiles, default)) => {
                            let mut eligible: HashSet<Uuid> =
                                state.tracked_profiles.get(id).cloned().unwrap_or_default();
                            eligible.extend(*default);
                            if let Some(live) = state.live_profiles.get(id) {
                                eligible.extend(live.iter().copied());
                            }
                            eligible.retain(|pid| profiles.contains(pid));
                            eligible_by_harness.insert(id, eligible);
                        }
                    }
                }
            }

            for &id in &self.order {
                let Some(adapter) = self.adapter(id) else {
                    continue;
                };
                let mut targets = vec![HarnessTarget::system(id)];
                if let Some(eligible) = eligible_by_harness.get(id) {
                    targets.extend(
                        eligible
                            .iter()
                            .copied()
                            .map(|pid| HarnessTarget::profile(id, pid)),
                    );
                }
                for target in targets {
                    let is_profile = target.profile_id.is_some();
                    if is_profile {
                        state.slots.entry(target).or_default();
                    }
                    let Some(slot) = state.slots.get_mut(&target) else {
                        continue;
                    };
                    if !is_profile && !slot.ever_checked {
                        continue;
                    }
                    if slot.paused || slot.removed {
                        continue;
                    }
                    let mut readiness_fresh = false;
                    if slot.readiness_running.is_none() {
                        match slot
                            .checked_inspection
                            .as_ref()
                            .map(|(_, deadline)| *deadline)
                        {
                            Some(deadline) if now < deadline => {
                                readiness_fresh = true;
                                next = Some(next.map_or(deadline, |cur| cur.min(deadline)));
                            }
                            _ => {
                                slot.ever_checked = true;
                                slot.readiness_force = None;
                                let (sender, _) = watch::channel(None);
                                let generation = slot.readiness_gen;
                                slot.readiness_running = Some(RunningReadiness {
                                    generation,
                                    install_check_id: None,
                                    reply: sender,
                                });
                                let monitor = Arc::clone(self);
                                let adapter = Arc::clone(&adapter);
                                let prefetched_fp = checked_fps.get(id).copied();
                                tokio::spawn(async move {
                                    monitor
                                        .run_readiness_worker(
                                            target,
                                            adapter,
                                            generation,
                                            None,
                                            prefetched_fp,
                                        )
                                        .await;
                                });
                            }
                        }
                    }
                    if readiness_fresh
                        && adapter.harness().supports_usage
                        && !matches!(slot.usage_executable, Some(UsageExecutable::Invalidated))
                        && matches!(
                            slot.checked_inspection,
                            Some((
                                Inspection::Installed {
                                    login: LoginState::SignedIn,
                                    ..
                                },
                                _
                            ))
                        )
                    {
                        ready_usage_targets.push(target);
                    }
                }
            }
        }

        if allow_usage && !ready_usage_targets.is_empty() && !self.is_force_refreshing() {
            for target in self.due_usage_targets(&ready_usage_targets, now) {
                self.trigger_usage(target);
            }
            if let Some(usage_at) = self.next_usage_refresh_at(&ready_usage_targets, now) {
                next = Some(next.map_or(usage_at, |cur| cur.min(usage_at)));
            }
        }

        next
    }

    /// Tracks profile IDs currently visible in UI and returns their current snapshots.
    pub fn track_profiles(
        &self,
        harness_id: &'static str,
        ids: HashSet<Uuid>,
    ) -> Vec<HarnessSnapshot> {
        let catalog = self
            .adapter(harness_id)
            .and_then(|adapter| adapter.usage_profiles().ok());
        let mut state = self.state();
        let now = Instant::now();
        state.reconcile_profiles_catalog(harness_id, catalog.as_ref(), &self.snapshots, now);
        let mut snapshots = Vec::new();
        for &id in &ids {
            let target = HarnessTarget::profile(harness_id, id);
            let vanished = catalog
                .as_ref()
                .is_some_and(|(profiles, _)| !profiles.contains(&id));
            let slot = state.slots.entry(target).or_default();
            if vanished && !slot.paused && !slot.removed {
                slot.reset_all(false, true);
                snapshots.push(state.record_snapshot(target, &self.snapshots, now));
            } else {
                snapshots.push(slot.snapshot_with(target, slot.last_seq, now));
            }
        }
        state.tracked_profiles.insert(harness_id, ids);
        drop(state);
        self.notify_wake();
        snapshots
    }

    /// Focus recheck: refreshes PATH only when a system Harness is `NotInstalled`,
    /// then rechecks signed-out / unknown / newly-discovered system targets AND
    /// named profiles while skipping `Paused`, `Removed`, and already-`Ready` targets.
    pub async fn recheck_on_focus(self: &Arc<Self>) -> Vec<HarnessSnapshot> {
        let token = self.state().force_token();
        let missing: Vec<&'static str> = {
            let state = self.state();
            self.order
                .iter()
                .copied()
                .filter(|&id| {
                    state
                        .slots
                        .get(&HarnessTarget::system(id))
                        .and_then(|slot| slot.checked_inspection.as_ref())
                        .is_some_and(|(insp, _)| matches!(insp, Inspection::NotInstalled))
                })
                .collect()
        };
        let mut recheck_missing = HashSet::new();
        if !missing.is_empty() {
            let path_changed = self.locator.refresh_path_async().await;
            if path_changed {
                recheck_missing.extend(missing);
            } else {
                let mut set = tokio::task::JoinSet::new();
                for id in missing {
                    let locator = Arc::clone(&self.locator);
                    set.spawn(async move {
                        (id, locator.find_harness_by_key_async(id).await.is_some())
                    });
                }
                while let Some(res) = set.join_next().await {
                    if let Ok((id, true)) = res {
                        recheck_missing.insert(id);
                    }
                }
            }
        }
        let (checked_fps, catalogs) = tokio::join!(
            self.check_installations_fingerprints(),
            self.read_all_usage_profiles()
        );

        let mut targets = Vec::new();
        for &id in &self.order {
            if !self.adapters.contains_key(id) {
                continue;
            }
            let system = HarnessTarget::system(id);
            if self.needs_focus_recheck(system, recheck_missing.contains(id)) {
                targets.push(system);
            }
            if let Some(Some((profiles, _))) = catalogs.get(id) {
                for &profile_id in profiles {
                    let target = HarnessTarget::profile(id, profile_id);
                    if self.needs_focus_recheck(target, recheck_missing.contains(id)) {
                        targets.push(target);
                    }
                }
            }
        }

        let mut set = tokio::task::JoinSet::new();
        for target in targets {
            let monitor = Arc::clone(self);
            let token = Arc::clone(&token);
            let prefetched_fp = checked_fps.get(target.harness_id).copied();
            set.spawn(async move {
                monitor
                    .wait_for_readiness(target, Some(token), false, prefetched_fp)
                    .await
            });
        }
        let mut results = Vec::new();
        while let Some(res) = set.join_next().await {
            if let Ok(snap) = res {
                results.push(snap);
            }
        }
        results
    }

    fn needs_focus_recheck(&self, target: HarnessTarget, missing_recheck: bool) -> bool {
        let state = self.state();
        let Some(slot) = state.slots.get(&target) else {
            return target.profile_id.is_some();
        };
        if slot.paused || slot.removed {
            return false;
        }
        match slot.checked_inspection.as_ref().map(|(insp, _)| insp) {
            None => target.profile_id.is_some(),
            Some(Inspection::NotInstalled) => missing_recheck,
            Some(Inspection::ProbeFailed { .. }) => true,
            Some(Inspection::Installed { login, .. }) => {
                matches!(login, LoginState::SignedOut | LoginState::Unknown)
            }
            Some(Inspection::Incompatible { .. }) => false,
        }
    }

    /// Refreshes PATH, coalesces overlapping force-refresh batches, and probes
    /// every system target and named profile with `force = true, with_usage = true`.
    pub async fn force_refresh_all(self: &Arc<Self>) -> Vec<HarnessSnapshot> {
        let batch = {
            let mut state = self.state();
            state.force_refresh.upgrade().unwrap_or_else(|| {
                let batch = Arc::new(OnceCell::new());
                state.force_refresh = Arc::downgrade(&batch);
                batch
            })
        };
        let result = batch
            .get_or_init(|| async {
                let token = self.state().force_token();
                self.locator.refresh_path_async().await;
                let (checked_fps, catalogs) = tokio::join!(
                    self.check_installations_fingerprints(),
                    self.read_all_usage_profiles()
                );
                let mut targets = Vec::new();
                for &id in &self.order {
                    targets.push(HarnessTarget::system(id));
                    if let Some(Some((profiles, _))) = catalogs.get(id) {
                        for &profile_id in profiles {
                            targets.push(HarnessTarget::profile(id, profile_id));
                        }
                    }
                }
                let advanced_seqs: Vec<(&'static str, u64)> = {
                    let mut state = self.state();
                    let mut seqs = Vec::new();
                    for &target in &targets {
                        if let Some(slot) = state.slots.get_mut(&target)
                            && (slot.catalog.error.is_some() || slot.catalog.stale)
                        {
                            slot.clear_options_cache();
                            if target.profile_id.is_none() {
                                seqs.push((target.harness_id, state.next_metadata_seq()));
                            }
                        }
                    }
                    seqs
                };
                for (id, seq) in advanced_seqs {
                    self.locator.advance_picker_metadata_seq(id, seq);
                }
                let mut set = tokio::task::JoinSet::new();
                for target in targets {
                    let monitor = Arc::clone(self);
                    let token = Arc::clone(&token);
                    let prefetched_fp = checked_fps.get(target.harness_id).copied();
                    set.spawn(async move {
                        let snap = monitor
                            .wait_for_readiness(target, Some(token), true, prefetched_fp)
                            .await;
                        monitor
                            .maybe_read_usage_after_readiness(target, snap, true, true)
                            .await
                    });
                }
                let mut snapshots = Vec::new();
                while let Some(res) = set.join_next().await {
                    if let Ok(snap) = res {
                        snapshots.push(snap);
                    }
                }
                snapshots
            })
            .await
            .clone();
        drop(batch);
        self.notify_wake();
        result
    }

    pub fn invalidate_target(&self, target: HarnessTarget) {
        let mut state = self.state();
        let now = Instant::now();
        let slot = state.slots.entry(target).or_default();
        let (paused, removed) = (slot.paused, slot.removed);
        slot.reset_all(paused, removed);
        let reset_seq = (target.profile_id.is_none()).then(|| state.next_metadata_seq());
        state.record_snapshot(target, &self.snapshots, now);
        drop(state);
        if let Some(seq) = reset_seq {
            self.locator
                .advance_picker_metadata_seq(target.harness_id, seq);
        }
        self.notify_wake();
    }

    pub fn invalidate_harness(&self, harness_id: &'static str) {
        let mut state = self.state();
        let now = Instant::now();
        state.installations.remove(harness_id);
        state.last_installations.remove(harness_id);
        let reset_seq = state.reset_harness_entries(harness_id, None, None, &self.snapshots, now);
        drop(state);
        if let Some(seq) = reset_seq {
            self.locator.advance_picker_metadata_seq(harness_id, seq);
        }
        self.notify_wake();
    }

    pub async fn prepare_update(&self, harness_id: &str) {
        if let Some(adapter) = self.adapter(harness_id) {
            adapter.prepare_update().await;
        }
    }

    pub async fn evict_target(&self, target: HarnessTarget) {
        if let Some(adapter) = self.adapter(target.harness_id) {
            adapter.evict_target(target).await;
        }
    }

    async fn read_all_usage_profiles(
        &self,
    ) -> HashMap<&'static str, Option<(Vec<Uuid>, Option<Uuid>)>> {
        let mut set = tokio::task::JoinSet::new();
        for &id in &self.order {
            if let Some(adapter) = self.adapter(id)
                && adapter.supports_profiles()
            {
                set.spawn(async move { (id, read_usage_profiles_async(adapter).await) });
            }
        }
        let mut catalogs = HashMap::new();
        while let Some(res) = set.join_next().await {
            if let Ok((id, catalog)) = res {
                catalogs.insert(id, catalog);
            }
        }
        catalogs
    }
}

async fn read_usage_profiles_async(
    adapter: Arc<dyn HarnessAdapter>,
) -> Option<(Vec<Uuid>, Option<Uuid>)> {
    tokio::task::spawn_blocking(move || adapter.usage_profiles().ok())
        .await
        .ok()
        .flatten()
}
