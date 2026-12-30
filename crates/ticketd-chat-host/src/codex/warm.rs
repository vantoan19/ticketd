//! Short-TTL warm `codex app-server` pool keyed by `(executable, home, experimental)`.
//!
//! Reuses one app-server process across readiness/usage, model listing, and skill
//! listing calls so New Chat, `$`, and Send do not repeatedly cold-start Codex.
//! Idle entries close after [`WARM_HELPER_IDLE_TTL`], and [`WarmPool::close_all`]
//! tears everything down immediately before a managed update so Windows releases
//! executable locks.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};
use std::time::Duration;

use tokio::sync::Mutex as AsyncMutex;
use tokio::task::AbortHandle;
use tokio::time::timeout;

use crate::RuntimeGeneration;
use crate::stdio::Io;

use super::runtime::{AppServer, InitializeInfo, Options};

pub(super) const WARM_HELPER_IDLE_TTL: Duration = Duration::from_secs(30);

fn pools() -> &'static Mutex<Vec<Weak<WarmPool>>> {
    static POOLS: OnceLock<Mutex<Vec<Weak<WarmPool>>>> = OnceLock::new();
    POOLS.get_or_init(Mutex::default)
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct WarmKey {
    pub executable: PathBuf,
    pub home: Option<PathBuf>,
    pub experimental: bool,
}

pub(super) enum OpOutcome<T> {
    Ok(T),
    /// Application-level error while the connection itself remained healthy.
    AppErr(String),
    /// Transport loss or timeout; discard the process (and retry once if reused).
    TransportLost(String),
}

struct CloseOnDrop(Option<Arc<AppServer>>);

impl Drop for CloseOnDrop {
    fn drop(&mut self) {
        if let Some(server) = self.0.take() {
            server.close_on_drop();
        }
    }
}

struct WarmEntry {
    server: Arc<AppServer>,
    init: InitializeInfo,
    token: u64,
    reaper: Option<AbortHandle>,
}

impl Drop for WarmEntry {
    fn drop(&mut self) {
        if let Some(reaper) = self.reaper.take() {
            reaper.abort();
        }
        // `json_rpc::Connection`'s reader holds an `Arc` until stdout EOF; closing
        // stdin guarantees dropped/cancelled warm entries never orphan app-server.
        self.server.close_on_drop();
    }
}

#[derive(Default)]
struct Slot {
    next_token: u64,
    entry: Option<WarmEntry>,
}

impl Slot {
    fn take(&mut self) -> Option<WarmEntry> {
        let mut entry = self.entry.take()?;
        if let Some(reaper) = entry.reaper.take() {
            reaper.abort();
        }
        Some(entry)
    }
}

pub(super) struct WarmPool {
    idle_ttl: Duration,
    epoch: AtomicU64,
    slots: Mutex<HashMap<WarmKey, Arc<AsyncMutex<Slot>>>>,
    #[cfg(test)]
    spawns: std::sync::atomic::AtomicUsize,
}

impl std::fmt::Debug for WarmPool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WarmPool")
            .field("idle_ttl", &self.idle_ttl)
            .finish_non_exhaustive()
    }
}

impl WarmPool {
    pub(super) fn new(idle_ttl: Duration) -> Arc<Self> {
        let pool = Arc::new(Self {
            idle_ttl,
            epoch: AtomicU64::new(0),
            slots: Mutex::new(HashMap::new()),
            #[cfg(test)]
            spawns: std::sync::atomic::AtomicUsize::new(0),
        });
        let mut registry = pools().lock().unwrap_or_else(PoisonError::into_inner);
        registry.retain(|weak| weak.strong_count() > 0);
        registry.push(Arc::downgrade(&pool));
        pool
    }

    pub(super) fn default_arc() -> Arc<Self> {
        Self::new(WARM_HELPER_IDLE_TTL)
    }

    #[cfg(test)]
    pub(super) fn spawns(&self) -> usize {
        self.spawns.load(Ordering::SeqCst)
    }

    fn slot_for(&self, key: &WarmKey) -> Arc<AsyncMutex<Slot>> {
        let mut slots = self.slots.lock().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(slots.entry(key.clone()).or_default())
    }

    /// Runs `op` against a warm `AppServer` for `key`, spawning one if none is cached.
    ///
    /// If a reused server fails with [`OpOutcome::TransportLost`], it is closed and
    /// `op` is retried once against a freshly spawned process.
    pub(super) async fn run<T, Spawn, Op, OpFut>(
        self: &Arc<Self>,
        key: WarmKey,
        options: Options,
        spawn: Spawn,
        mut op: Op,
    ) -> Result<(T, InitializeInfo), String>
    where
        Spawn: Fn() -> Result<Io, String>,
        Op: FnMut(Arc<AppServer>, InitializeInfo) -> OpFut,
        OpFut: std::future::Future<Output = OpOutcome<T>>,
    {
        let slot = self.slot_for(&key);
        let mut guard = slot.lock().await;
        for attempt in 0..2 {
            let epoch_at_start = self.epoch.load(Ordering::Acquire);
            let (entry, reused) = match guard.take() {
                Some(entry) if entry.server.is_alive() => (entry, true),
                Some(stale) => {
                    stale.server.close().await;
                    let entry = self.spawn_entry(&key, &options, &spawn).await?;
                    (entry, false)
                }
                None => {
                    let entry = self.spawn_entry(&key, &options, &spawn).await?;
                    (entry, false)
                }
            };
            let outcome = op(Arc::clone(&entry.server), entry.init.clone()).await;
            match outcome {
                OpOutcome::Ok(value) => {
                    let init = entry.init.clone();
                    self.park_or_close(&mut guard, &key, &slot, epoch_at_start, entry)
                        .await;
                    return Ok((value, init));
                }
                OpOutcome::AppErr(error) => {
                    if entry.server.is_alive() {
                        self.park_or_close(&mut guard, &key, &slot, epoch_at_start, entry)
                            .await;
                    } else {
                        entry.server.close().await;
                    }
                    return Err(error);
                }
                OpOutcome::TransportLost(error) => {
                    entry.server.close().await;
                    if reused
                        && attempt == 0
                        && self.epoch.load(Ordering::Acquire) == epoch_at_start
                    {
                        continue;
                    }
                    return Err(error);
                }
            }
        }
        Err("Codex app-server connection lost".to_owned())
    }

    async fn spawn_entry<Spawn>(
        &self,
        key: &WarmKey,
        options: &Options,
        spawn: &Spawn,
    ) -> Result<WarmEntry, String>
    where
        Spawn: Fn() -> Result<Io, String>,
    {
        let io = spawn()?;
        #[cfg(test)]
        self.spawns.fetch_add(1, Ordering::SeqCst);
        let (server, _events) = AppServer::start(io, RuntimeGeneration(0), options.clone());
        let mut drop_guard = CloseOnDrop(Some(Arc::clone(&server)));
        match timeout(crate::CHECK_TIMEOUT, server.initialize(key.experimental)).await {
            Ok(Ok(init)) => {
                // Transfer close-on-drop ownership into WarmEntry.
                let _ = drop_guard.0.take();
                Ok(WarmEntry {
                    server,
                    init,
                    token: 0,
                    reaper: None,
                })
            }
            Ok(Err(problem)) => {
                // Keep drop_guard armed across close().await so cancellation still closes stdin.
                server.close().await;
                let _ = drop_guard.0.take();
                Err(problem.message)
            }
            Err(_) => {
                server.close().await;
                let _ = drop_guard.0.take();
                Err("Codex did not answer initialize in time".to_owned())
            }
        }
    }

    async fn park_or_close(
        self: &Arc<Self>,
        guard: &mut Slot,
        key: &WarmKey,
        slot: &Arc<AsyncMutex<Slot>>,
        epoch_at_start: u64,
        mut entry: WarmEntry,
    ) {
        if self.epoch.load(Ordering::Acquire) != epoch_at_start || !entry.server.is_alive() {
            entry.server.close().await;
            return;
        }
        guard.next_token = guard.next_token.wrapping_add(1);
        let token = guard.next_token;
        entry.token = token;
        let idle_ttl = self.idle_ttl;
        let pool_weak = Arc::downgrade(self);
        let key_clone = key.clone();
        let slot_weak = Arc::downgrade(slot);
        let handle = tokio::spawn(async move {
            tokio::time::sleep(idle_ttl).await;
            let Some(slot) = slot_weak.upgrade() else {
                return;
            };
            let to_close = {
                let mut guard = slot.lock().await;
                if guard.entry.as_ref().is_some_and(|e| e.token == token) {
                    guard.entry.take().map(|e| Arc::clone(&e.server))
                } else {
                    None
                }
            };
            if let Some(server) = to_close {
                server.close().await;
                if let Some(pool) = pool_weak.upgrade() {
                    let mut map = pool.slots.lock().unwrap_or_else(PoisonError::into_inner);
                    if let Some(current) = map.get(&key_clone)
                        && Arc::ptr_eq(current, &slot)
                        && Arc::strong_count(&slot) <= 2
                        && slot.try_lock().is_ok_and(|g| g.entry.is_none())
                    {
                        map.remove(&key_clone);
                    }
                }
            }
        });
        entry.reaper = Some(handle.abort_handle());
        guard.entry = Some(entry);
    }

    async fn close_slots(slots: Vec<Arc<AsyncMutex<Slot>>>) {
        if slots.len() <= 1 {
            for slot in slots {
                let entry = slot.lock().await.take();
                if let Some(entry) = entry {
                    entry.server.close().await;
                }
            }
            return;
        }
        let mut set = tokio::task::JoinSet::new();
        for slot in slots {
            set.spawn(async move {
                let entry = slot.lock().await.take();
                if let Some(entry) = entry {
                    entry.server.close().await;
                }
            });
        }
        while set.join_next().await.is_some() {}
    }

    async fn evict_matching(&self, predicate: impl Fn(&WarmKey) -> bool) {
        let slots: Vec<_> = {
            let mut map = self.slots.lock().unwrap_or_else(PoisonError::into_inner);
            let keys: Vec<_> = map.keys().filter(|key| predicate(key)).cloned().collect();
            keys.into_iter()
                .filter_map(|key| map.remove(&key))
                .collect()
        };
        Self::close_slots(slots).await;
    }

    /// Closes and removes any cached helper for `key`.
    pub(super) async fn evict(&self, key: &WarmKey) {
        self.evict_matching(|k| k == key).await;
    }

    /// Closes and removes all cached helpers targeting `home`.
    pub(super) async fn evict_home(&self, home: &Path) {
        self.evict_matching(|k| k.home.as_deref() == Some(home))
            .await;
    }

    /// Closes and removes all cached system helpers (`home: None`).
    pub(super) async fn evict_system(&self) {
        self.evict_matching(|k| k.home.is_none()).await;
    }

    /// Non-blocking defense-in-depth eviction for direct `CodexAccounts::remove` callers.
    pub(super) fn evict_home_on_drop(home: &Path) {
        let live: Vec<_> = {
            let mut registry = pools().lock().unwrap_or_else(PoisonError::into_inner);
            registry.retain(|weak| weak.strong_count() > 0);
            registry.iter().filter_map(Weak::upgrade).collect()
        };
        for pool in live {
            let slots: Vec<_> = {
                let mut map = pool.slots.lock().unwrap_or_else(PoisonError::into_inner);
                let keys: Vec<_> = map
                    .keys()
                    .filter(|key| key.home.as_deref() == Some(home))
                    .cloned()
                    .collect();
                keys.into_iter()
                    .filter_map(|key| map.remove(&key))
                    .collect()
            };
            for slot in slots {
                if let Ok(mut guard) = slot.try_lock() {
                    drop(guard.take());
                }
            }
        }
    }

    #[cfg(test)]
    pub(super) async fn has_warm_entry(&self, key: &WarmKey) -> bool {
        let slot = {
            let map = self.slots.lock().unwrap_or_else(PoisonError::into_inner);
            map.get(key).cloned()
        };
        match slot {
            Some(slot) => slot.lock().await.entry.is_some(),
            None => false,
        }
    }

    /// Closes every cached helper process immediately and invalidates in-flight parks.
    pub(super) async fn close_all(&self) {
        self.epoch.fetch_add(1, Ordering::AcqRel);
        let slots: Vec<_> = {
            let mut map = self.slots.lock().unwrap_or_else(PoisonError::into_inner);
            map.drain().map(|(_, slot)| slot).collect()
        };
        Self::close_slots(slots).await;
    }
}
