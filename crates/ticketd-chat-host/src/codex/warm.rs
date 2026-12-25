//! Short-TTL warm `codex app-server` pool keyed by `(executable, home, experimental)`.
//!
//! Reuses one app-server process across readiness/usage, model listing, and skill
//! listing calls so New Chat, `$`, and Send do not repeatedly cold-start Codex.
//! Idle entries close after [`WARM_HELPER_IDLE_TTL`], and [`WarmPool::close_all`]
//! tears everything down immediately before a managed update so Windows releases
//! executable locks.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tokio::sync::Mutex as AsyncMutex;
use tokio::task::AbortHandle;
use tokio::time::timeout;

use crate::RuntimeGeneration;
use crate::stdio::Io;

use super::runtime::{AppServer, InitializeInfo, Options};

pub(super) const WARM_HELPER_IDLE_TTL: Duration = Duration::from_secs(30);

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

impl Default for WarmPool {
    fn default() -> Self {
        Self::with_idle_ttl(WARM_HELPER_IDLE_TTL)
    }
}

impl WarmPool {
    pub(super) fn with_idle_ttl(idle_ttl: Duration) -> Self {
        Self {
            idle_ttl,
            epoch: AtomicU64::new(0),
            slots: Mutex::new(HashMap::new()),
            #[cfg(test)]
            spawns: std::sync::atomic::AtomicUsize::new(0),
        }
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
                    self.park_or_close(&mut guard, &slot, epoch_at_start, entry)
                        .await;
                    return Ok((value, init));
                }
                OpOutcome::AppErr(error) => {
                    if entry.server.is_alive() {
                        self.park_or_close(&mut guard, &slot, epoch_at_start, entry)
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
        match timeout(crate::CHECK_TIMEOUT, server.initialize(key.experimental)).await {
            Ok(Ok(init)) => Ok(WarmEntry {
                server,
                init,
                token: 0,
                reaper: None,
            }),
            Ok(Err(problem)) => {
                server.close().await;
                Err(problem.message)
            }
            Err(_) => {
                server.close().await;
                Err("Codex did not answer initialize in time".to_owned())
            }
        }
    }

    async fn park_or_close(
        &self,
        guard: &mut Slot,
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
            }
        });
        entry.reaper = Some(handle.abort_handle());
        guard.entry = Some(entry);
    }

    /// Closes and removes any cached helper for `key`.
    pub(super) async fn evict(&self, key: &WarmKey) {
        let slot = {
            let mut map = self.slots.lock().unwrap_or_else(PoisonError::into_inner);
            map.remove(key)
        };
        if let Some(slot) = slot {
            let entry = slot.lock().await.take();
            if let Some(entry) = entry {
                entry.server.close().await;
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
        for slot in slots {
            let entry = slot.lock().await.take();
            if let Some(entry) = entry {
                entry.server.close().await;
            }
        }
    }
}
