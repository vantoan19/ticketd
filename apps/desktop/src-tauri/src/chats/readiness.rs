//! Readiness observations are device-local and bound to the current system login.

use std::sync::Weak;
use tokio::sync::{OnceCell, broadcast};

use super::*;

const READINESS_TTL: Duration = Duration::from_secs(15 * 60);
const RETRY_DELAY: Duration = Duration::from_secs(60);

#[derive(Clone, Serialize)]
pub(crate) struct HarnessReadiness {
    pub harness_id: &'static str,
    pub status: Option<HarnessStatus>,
}

type Reply = watch::Sender<Option<HarnessStatus>>;

#[derive(Default)]
struct Entry {
    generation: u64,
    checked: Option<(HarnessStatus, Instant)>,
    running: Option<Reply>,
    queued_force: Option<Reply>,
    force: Option<Weak<()>>,
}

pub(crate) struct Readiness {
    entries: Mutex<HashMap<&'static str, Entry>>,
    updates: broadcast::Sender<HarnessReadiness>,
    force: Mutex<Weak<()>>,
    force_refresh: Mutex<Weak<OnceCell<Vec<HarnessStatus>>>>,
}

impl Default for Readiness {
    fn default() -> Self {
        Self {
            entries: Mutex::default(),
            updates: broadcast::channel(32).0,
            force: Mutex::default(),
            force_refresh: Mutex::default(),
        }
    }
}

impl Chats {
    pub async fn harnesses(self: &Arc<Self>) -> Outcome<Vec<HarnessStatus>> {
        self.harnesses_with(false).await
    }

    pub async fn harnesses_with(self: &Arc<Self>, force: bool) -> Outcome<Vec<HarnessStatus>> {
        self.probe_harnesses(&self.host()?, force, false).await
    }

    pub async fn force_refresh_harnesses(self: &Arc<Self>) -> Outcome<Vec<HarnessStatus>> {
        let host = self.host()?;
        let batch = {
            let mut current = lock(&self.readiness.force_refresh);
            current.upgrade().unwrap_or_else(|| {
                let batch = Arc::new(OnceCell::new());
                *current = Arc::downgrade(&batch);
                batch
            })
        };
        let statuses = batch
            .get_or_try_init(|| self.probe_harnesses(&host, true, true))
            .await
            .cloned();
        drop(batch);
        self.wake_usage();
        statuses
    }

    async fn probe_harnesses(
        self: &Arc<Self>,
        host: &ChatHost,
        force: bool,
        refresh_usage: bool,
    ) -> Outcome<Vec<HarnessStatus>> {
        let force = force.then(|| self.readiness_force());
        let mut probes = tokio::task::JoinSet::new();
        for (index, descriptor) in self.catalog().into_iter().enumerate() {
            let (chats, host, force) = (self.clone(), host.clone(), force.clone());
            probes.spawn(async move {
                let status = chats
                    .wait_for_readiness(&host, descriptor, force.as_ref())
                    .await;
                if refresh_usage && status.supports_usage && status.status == HarnessState::Ready {
                    let _ = host.force_read_usage(status.id).await;
                }
                (index, status)
            });
        }
        let mut statuses = Vec::new();
        while let Some(result) = probes.join_next().await {
            statuses.push(result.map_err(|error| failed(error.to_string()))?);
        }
        statuses.sort_unstable_by_key(|(index, _)| *index);
        Ok(statuses.into_iter().map(|(_, status)| status).collect())
    }

    pub(super) fn force_refreshing(&self) -> bool {
        lock(&self.readiness.force_refresh)
            .upgrade()
            .is_some_and(|batch| batch.get().is_none())
    }

    // Keep the same request identity for overlapping force reads, even after a fast row settles.
    fn readiness_force(&self) -> Arc<()> {
        let mut current = lock(&self.readiness.force);
        if let Some(force) = current.upgrade() {
            return force;
        }
        let force = Arc::new(());
        *current = Arc::downgrade(&force);
        force
    }

    pub(super) async fn read_harness_readiness(
        self: &Arc<Self>,
        descriptor: Harness,
        force: bool,
    ) -> Outcome<HarnessStatus> {
        let host = self.host()?;
        let force = force.then(|| self.readiness_force());
        Ok(self
            .wait_for_readiness(&host, descriptor, force.as_ref())
            .await)
    }

    async fn wait_for_readiness(
        self: &Arc<Self>,
        host: &ChatHost,
        descriptor: Harness,
        force: Option<&Arc<()>>,
    ) -> HarnessStatus {
        loop {
            let mut answer = {
                let mut entries = lock(&self.readiness.entries);
                let entry = entries.entry(descriptor.key.as_str()).or_default();
                let same_force = force.is_some_and(|force| {
                    entry
                        .force
                        .as_ref()
                        .and_then(Weak::upgrade)
                        .is_some_and(|current| Arc::ptr_eq(&current, force))
                });
                if let Some(running) = &entry.running {
                    if force.is_none() || (same_force && entry.queued_force.is_none()) {
                        running.subscribe()
                    } else {
                        entry.force = force.map(Arc::downgrade);
                        entry
                            .queued_force
                            .get_or_insert_with(|| watch::channel(None).0)
                            .subscribe()
                    }
                } else if let Some((status, next_at)) = &entry.checked
                    && (same_force || (force.is_none() && Instant::now() < *next_at))
                {
                    return status.clone();
                } else {
                    entry.force = force.map(Arc::downgrade);
                    self.start_readiness(host, descriptor, entry)
                }
            };
            if let Ok(result) = answer.wait_for(Option::is_some).await
                && let Some(status) = &*result
            {
                return status.clone();
            }
            // Invalidation closes the obsolete reply and asks against the new generation.
        }
    }

    fn start_readiness(
        self: &Arc<Self>,
        host: &ChatHost,
        descriptor: Harness,
        entry: &mut Entry,
    ) -> watch::Receiver<Option<HarnessStatus>> {
        let (sender, receiver) = watch::channel(None);
        entry.running = Some(sender);
        let generation = entry.generation;
        let (chats, host) = (self.clone(), host.clone());
        tokio::spawn(async move {
            let id = descriptor.key.as_str();
            loop {
                let inspected = host.inspect(id).await;
                let mut entries = lock(&chats.readiness.entries);
                let Some(entry) = entries
                    .get_mut(id)
                    .filter(|entry| entry.generation == generation)
                else {
                    return;
                };
                let status = chats.record_readiness(&host, descriptor, inspected);
                let ttl = match status.status {
                    HarnessState::Unknown | HarnessState::SignInUnknown => RETRY_DELAY,
                    _ => READINESS_TTL,
                };
                entry.checked = Some((status.clone(), Instant::now() + ttl));
                if let Some(running) = entry.running.take() {
                    running.send_replace(Some(status.clone()));
                }
                let _ = chats.readiness.updates.send(HarnessReadiness {
                    harness_id: id,
                    status: Some(status),
                });
                entry.running = entry.queued_force.take();
                chats.wake_usage();
                if entry.running.is_none() {
                    return;
                }
            }
        });
        receiver
    }

    pub(crate) fn invalidate_harness_readiness(&self, id: &str) {
        let Some(id) = self
            .catalog()
            .into_iter()
            .map(|h| h.key.as_str())
            .find(|key| *key == id)
        else {
            return;
        };
        let mut entries = lock(&self.readiness.entries);
        let entry = entries.entry(id).or_default();
        *entry = Entry {
            generation: entry.generation.wrapping_add(1),
            ..Entry::default()
        };
        lock(&self.versions).remove(id);
        self.invalidate_options(id);
        lock(&self.usage_bindings).remove(id);
        if let Some(host) = self.started_host() {
            host.invalidate_usage(id);
        }
        let _ = self.readiness.updates.send(HarnessReadiness {
            harness_id: id,
            status: None,
        });
        self.wake_usage();
    }

    pub(crate) fn subscribe_readiness(&self) -> broadcast::Receiver<HarnessReadiness> {
        self.readiness.updates.subscribe()
    }

    pub(crate) fn readiness_snapshot(&self) -> Vec<HarnessReadiness> {
        lock(&self.readiness.entries)
            .iter()
            .map(|(&harness_id, entry)| HarnessReadiness {
                harness_id,
                status: entry.checked.as_ref().map(|(status, _)| status.clone()),
            })
            .collect()
    }

    pub(crate) fn refresh_due_readiness(self: &Arc<Self>) -> Option<Instant> {
        let host = self.started_host()?;
        host.serving().ok()?;
        let mut entries = lock(&self.readiness.entries);
        let now = Instant::now();
        let mut next = None;
        for descriptor in self.catalog() {
            let Some(entry) = entries.get_mut(descriptor.key.as_str()) else {
                continue;
            };
            if entry.running.is_some() {
                continue;
            }
            match entry.checked.as_ref().map(|(_, deadline)| *deadline) {
                Some(deadline) if now < deadline => {
                    next = Some(next.map_or(deadline, |current: Instant| current.min(deadline)));
                }
                _ => {
                    entry.force = None;
                    self.start_readiness(&host, descriptor, entry);
                }
            }
        }
        next
    }

    fn record_readiness(
        &self,
        host: &ChatHost,
        descriptor: Harness,
        inspected: Result<Inspection, HostError>,
    ) -> HarnessStatus {
        let id = descriptor.key.as_str();
        let name = descriptor.name;
        let mut status = match inspected {
            Ok(inspection) => {
                let status = harness_status(descriptor, inspection);
                let previous_version = lock(&self.versions)
                    .insert(id, status.version.clone())
                    .flatten();
                if !status.usable || previous_version != status.version {
                    self.invalidate_options(id);
                }
                status
            }
            Err(_) => {
                self.invalidate_options(id);
                let reason = self.unavailable(id);
                HarnessStatus {
                    mark_id: descriptor.mark_id,
                    sync_status_mark_id: descriptor.sync_status_mark_id,
                    supports_usage: descriptor.supports_usage,
                    usage_generation: 0,
                    id,
                    name,
                    status: HarnessState::Unavailable,
                    usable: false,
                    word: HarnessState::Unavailable.word(),
                    problem: Some(chat_view::Problem::for_harness(
                        name,
                        ChatProblemKind::Unavailable,
                        &HarnessFound {
                            message: Some(reason.clone()),
                            command: None,
                            help_url: None,
                            path: None,
                        },
                    )),
                    message: Some(reason),
                    command: None,
                    sign_in_command: descriptor.sign_in_command,
                    minimum_version: minimum_version(id),
                    help_url: None,
                    path: None,
                    version: None,
                }
            }
        };
        if descriptor.supports_usage {
            let binding = (status.status == HarnessState::Ready).then(|| UsageBinding {
                version: status.version.clone(),
                path: status.path.clone(),
            });
            let (invalidated, notify) = {
                let mut bindings = lock(&self.usage_bindings);
                match bindings.insert(id, binding.clone()) {
                    None => (false, binding.is_some()),
                    Some(previous) => (previous != binding, previous != binding),
                }
            };
            if invalidated || binding.is_none() {
                host.invalidate_usage(id);
            }
            status.usage_generation = host.usage_generation(id);
            if notify {
                self.wake_usage();
            }
        }

        status
    }
}

#[cfg(test)]
mod tests;
