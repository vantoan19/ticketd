//! Readiness observations are device-local and bound to a specific login.

use std::sync::Weak;
use ticketd_chat_host::{UsageState, UsageTarget};
use tokio::sync::{OnceCell, broadcast};
use uuid::Uuid;

use super::*;

const READINESS_TTL: Duration = Duration::from_secs(15 * 60);
const RETRY_DELAY: Duration = Duration::from_secs(60);

#[derive(Clone, Serialize)]
pub(crate) struct HarnessReadiness {
    pub harness_id: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account_id: Option<Uuid>,
    pub status: Option<HarnessStatus>,
    pub removed: bool,
}

impl HarnessReadiness {
    fn observation(target: UsageTarget, status: Option<HarnessStatus>, removed: bool) -> Self {
        Self {
            harness_id: target.harness_id,
            account_id: target.account_id,
            status,
            removed,
        }
    }
}

type Reply = watch::Sender<Option<HarnessStatus>>;

#[derive(Default)]
struct Entry {
    generation: u64,
    checked: Option<(HarnessStatus, Instant)>,
    running: Option<Reply>,
    queued_force: Option<Reply>,
    force: Option<Weak<()>>,
    install_probe: Option<Weak<OnceCell<InstallationObservation>>>,
    paused: bool,
    removed: bool,
}

pub(crate) struct Readiness {
    entries: Mutex<HashMap<UsageTarget, Entry>>,
    viewed: Mutex<HashSet<Uuid>>,
    live_profiles: Mutex<LiveProfiles>,
    installation: Mutex<Option<InstallationCheck>>,
    last_installation: Mutex<Option<InstallationIdentity>>,
    updates: broadcast::Sender<HarnessReadiness>,
    force: Mutex<Weak<()>>,
    force_refresh: Mutex<Weak<OnceCell<Vec<HarnessStatus>>>>,
}

#[derive(Default)]
struct LiveProfiles {
    chats: HashSet<String>,
    profiles: HashSet<Uuid>,
}

impl LiveProfiles {
    fn refresh(
        &mut self,
        running: HashSet<String>,
        read_profile: impl Fn(&str) -> Result<Option<Uuid>, ticketd_core::Error>,
    ) -> bool {
        let mut profiles = HashSet::new();
        for id in &running {
            match read_profile(id) {
                Ok(profile) => profiles.extend(profile),
                Err(ticketd_core::Error::ChatNotFound(_)) => {}
                Err(_) => return false,
            }
        }
        *self = Self {
            chats: running,
            profiles,
        };
        true
    }
}

struct InstallationCheck {
    force: Option<Weak<()>>,
    result: Arc<OnceCell<InstallationObservation>>,
}

struct InstallationObservation {
    inspection: Option<ticketd_chat_host::Installations>,
    expires_at: Instant,
}

#[derive(Clone, PartialEq, Eq)]
struct InstallationIdentity {
    path: Option<PathBuf>,
    version: Option<String>,
    file: Option<(u64, std::time::SystemTime)>,
    fingerprint: Option<u64>,
}

impl InstallationIdentity {
    fn observed(inspection: &Inspection, fingerprint: Option<u64>) -> Self {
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
            } => Self {
                path: Some(executable.clone()),
                version: version.clone(),
                file: Self::file(executable),
                fingerprint,
            },
            Inspection::NotInstalled | Inspection::ProbeFailed { .. } => Self {
                path: None,
                version: None,
                file: None,
                fingerprint,
            },
        }
    }

    fn file(path: &std::path::Path) -> Option<(u64, std::time::SystemTime)> {
        let metadata = path.metadata().ok()?;
        Some((metadata.len(), metadata.modified().ok()?))
    }
}

impl Default for Readiness {
    fn default() -> Self {
        Self {
            entries: Mutex::default(),
            viewed: Mutex::default(),
            live_profiles: Mutex::default(),
            installation: Mutex::default(),
            last_installation: Mutex::default(),
            updates: broadcast::channel(32).0,
            force: Mutex::default(),
            force_refresh: Mutex::default(),
        }
    }
}

enum ReadinessRefresh {
    Due,
    SignedOut,
    All,
    WithUsage,
}

impl Chats {
    pub async fn harnesses(self: &Arc<Self>) -> Outcome<Vec<HarnessStatus>> {
        self.harnesses_with(false).await
    }

    pub async fn harnesses_with(self: &Arc<Self>, force: bool) -> Outcome<Vec<HarnessStatus>> {
        let refresh = if force {
            ReadinessRefresh::All
        } else {
            ReadinessRefresh::Due
        };
        self.probe_harnesses(&self.host()?, refresh).await
    }

    pub(crate) async fn recheck_signed_out_harnesses(
        self: &Arc<Self>,
    ) -> Outcome<Vec<HarnessStatus>> {
        self.probe_harnesses(&self.host()?, ReadinessRefresh::SignedOut)
            .await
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
            .get_or_try_init(|| self.probe_harnesses(&host, ReadinessRefresh::WithUsage))
            .await
            .cloned();
        drop(batch);
        self.wake_usage();
        statuses
    }

    pub(super) fn has_not_installed_harnesses(&self) -> bool {
        !self.not_installed_harnesses().is_empty()
    }

    fn not_installed_harnesses(&self) -> Vec<&'static str> {
        lock(&self.readiness.entries)
            .iter()
            .filter_map(|(target, entry)| {
                (target.account_id.is_none()
                    && entry
                        .checked
                        .as_ref()
                        .is_some_and(|(status, _)| status.status == HarnessState::NotInstalled))
                .then_some(target.harness_id)
            })
            .collect()
    }

    pub(super) async fn refresh_not_installed_harnesses(&self) -> Vec<&'static str> {
        let missing = self.not_installed_harnesses();
        if missing.is_empty() {
            return Vec::new();
        }
        let path_changed = self.refresh_locator_path().await;
        let mut recheck = Vec::new();
        for id in missing {
            if path_changed || self.locator.find_harness_by_key_async(id).await.is_some() {
                recheck.push(id);
            }
        }
        recheck
    }

    async fn probe_harnesses(
        self: &Arc<Self>,
        host: &ChatHost,
        refresh: ReadinessRefresh,
    ) -> Outcome<Vec<HarnessStatus>> {
        if matches!(refresh, ReadinessRefresh::All | ReadinessRefresh::WithUsage) {
            self.refresh_locator_path().await;
        }
        let not_installed_recheck = if matches!(refresh, ReadinessRefresh::SignedOut) {
            self.refresh_not_installed_harnesses().await
        } else {
            Vec::new()
        };
        self.check_codex_installation_async(host).await;
        let refresh_usage = matches!(refresh, ReadinessRefresh::WithUsage);
        let batch_force =
            (!matches!(refresh, ReadinessRefresh::Due)).then(|| self.readiness_force());
        let mut probes = tokio::task::JoinSet::new();
        for (index, descriptor) in self.catalog().into_iter().enumerate() {
            let system = UsageTarget::system(descriptor.key.as_str());
            let force = batch_force.as_ref().filter(|_| {
                !matches!(refresh, ReadinessRefresh::SignedOut)
                    || lock(&self.readiness.entries)
                        .get(&system)
                        .and_then(|entry| entry.checked.as_ref())
                        .is_some_and(|(status, _)| {
                            status.status == HarnessState::NotSignedIn
                                || (status.status == HarnessState::NotInstalled
                                    && not_installed_recheck.contains(&system.harness_id))
                        })
            });
            let profiles = if matches!(
                refresh,
                ReadinessRefresh::WithUsage | ReadinessRefresh::SignedOut
            ) && system.harness_id == "codex"
            {
                self.account_catalog(host)
                    .map_or_else(Vec::new, |(profiles, _)| profiles)
            } else {
                Vec::new()
            };
            for account in std::iter::once(None).chain(profiles.into_iter().map(Some)) {
                let target = UsageTarget {
                    account_id: account,
                    ..system
                };
                let target_force = if matches!(refresh, ReadinessRefresh::SignedOut) {
                    let entries = lock(&self.readiness.entries);
                    let entry = entries.get(&target);
                    if account.is_some() {
                        if entry.is_some_and(|e| e.paused || e.removed) {
                            continue;
                        }
                        let needs_recheck = match entry.and_then(|e| e.checked.as_ref()) {
                            None => true,
                            Some((status, _)) => {
                                matches!(
                                    status.status,
                                    HarnessState::NotSignedIn
                                        | HarnessState::SignInUnknown
                                        | HarnessState::Unknown
                                ) || (status.status == HarnessState::NotInstalled
                                    && not_installed_recheck.contains(&system.harness_id))
                            }
                        };
                        if !needs_recheck {
                            continue;
                        }
                        batch_force.clone()
                    } else {
                        force.cloned()
                    }
                } else {
                    force.cloned()
                };
                let (chats, host) = (self.clone(), host.clone());
                probes.spawn(async move {
                    let status = chats
                        .wait_for_readiness(&host, descriptor, target, target_force.as_ref())
                        .await;
                    if refresh_usage
                        && status.supports_usage
                        && status.status == HarnessState::Ready
                        && host.target_usage_generation(target) == status.usage_generation
                    {
                        let _ = host.read_target_usage(target, true).await;
                    }
                    account.is_none().then_some((index, status))
                });
            }
        }
        let mut statuses = Vec::new();
        while let Some(result) = probes.join_next().await {
            if let Some(status) = result.map_err(|error| failed(error.to_string()))? {
                statuses.push(status);
            }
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
        target: UsageTarget,
        force: bool,
    ) -> Outcome<HarnessStatus> {
        let host = self.host()?;
        let force = force.then(|| self.readiness_force());
        Ok(self
            .wait_for_readiness(&host, descriptor, target, force.as_ref())
            .await)
    }

    async fn wait_for_readiness(
        self: &Arc<Self>,
        host: &ChatHost,
        descriptor: Harness,
        target: UsageTarget,
        force: Option<&Arc<()>>,
    ) -> HarnessStatus {
        loop {
            let mut answer = {
                let mut entries = lock(&self.readiness.entries);
                let entry = entries.entry(target).or_default();
                if entry.paused {
                    return harness_status(
                        descriptor,
                        Inspection::ProbeFailed {
                            reason: ticketd_chat_host::PAUSED_ACCOUNT_REASON.to_owned(),
                        },
                    );
                }
                if entry.removed {
                    return harness_status(
                        descriptor,
                        Inspection::ProbeFailed {
                            reason: ticketd_chat_host::REMOVED_ACCOUNT_REASON.to_owned(),
                        },
                    );
                }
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
                    self.start_readiness(host, descriptor, target, entry)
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
        target: UsageTarget,
        entry: &mut Entry,
    ) -> watch::Receiver<Option<HarnessStatus>> {
        let (sender, receiver) = watch::channel(None);
        entry.running = Some(sender);
        let generation = entry.generation;
        let mut force = entry.force.as_ref().and_then(Weak::upgrade);
        let (chats, host) = (self.clone(), host.clone());
        tokio::spawn(async move {
            loop {
                let inspected = chats
                    .inspect_login(&host, target, force.as_ref(), Some(generation))
                    .await;
                if target.harness_id == "codex" {
                    chats.check_codex_installation_async(&host).await;
                }
                let mut entries = lock(&chats.readiness.entries);
                let Some(entry) = entries
                    .get_mut(&target)
                    .filter(|entry| entry.generation == generation)
                else {
                    return;
                };
                let status = chats.record_readiness(&host, descriptor, target, inspected);
                let ttl = match status.status {
                    HarnessState::Unknown | HarnessState::SignInUnknown => RETRY_DELAY,
                    _ => READINESS_TTL,
                };
                entry.checked = Some((status.clone(), Instant::now() + ttl));
                if let Some(running) = entry.running.take() {
                    running.send_replace(Some(status.clone()));
                }
                let _ = chats.readiness.updates.send(HarnessReadiness::observation(
                    target,
                    Some(status),
                    false,
                ));
                entry.running = entry.queued_force.take();
                force = entry.force.as_ref().and_then(Weak::upgrade);
                chats.wake_usage();
                if entry.running.is_none() {
                    return;
                }
            }
        });
        receiver
    }

    async fn inspect_login(
        &self,
        host: &ChatHost,
        target: UsageTarget,
        force: Option<&Arc<()>>,
        generation: Option<u64>,
    ) -> Result<Inspection, HostError> {
        if target.harness_id != "codex" {
            return host.inspect(target.harness_id).await;
        }
        let caller = generation.map(|g| (target, g));
        match self.codex_installations(host, force, caller).await {
            Some(checks) => {
                let mut installed = if target.account_id.is_some() {
                    checks.named
                } else {
                    checks.system
                };
                if let Inspection::Installed {
                    executable, login, ..
                } = &mut installed
                {
                    *login = host.inspect_login(target, executable).await;
                }
                Ok(installed)
            }
            None if target.account_id.is_none() => host.inspect("codex").await,
            None => Err(HostError::HarnessUnavailable("codex".to_owned())),
        }
    }

    pub(crate) async fn codex_installation_info(&self) -> Option<ticketd_chat_host::Installations> {
        let host = self.host().ok()?;
        self.check_codex_installation_async(&host).await;
        self.codex_installations(&host, None, None).await
    }

    async fn codex_installations(
        &self,
        host: &ChatHost,
        force: Option<&Arc<()>>,
        caller: Option<(UsageTarget, u64)>,
    ) -> Option<ticketd_chat_host::Installations> {
        let probe = {
            let mut cached = lock(&self.readiness.installation);
            let existing = cached.as_ref().filter(|check| match force {
                Some(force) => check
                    .force
                    .as_ref()
                    .and_then(Weak::upgrade)
                    .is_some_and(|current| Arc::ptr_eq(&current, force)),
                None => check
                    .result
                    .get()
                    .is_none_or(|observation| Instant::now() < observation.expires_at),
            });
            if let Some(existing) = existing {
                existing.result.clone()
            } else {
                let result = Arc::new(OnceCell::new());
                *cached = Some(InstallationCheck {
                    result: result.clone(),
                    force: force.map(Arc::downgrade),
                });
                result
            }
        };
        if let Some((target, generation)) = caller
            && let Some(entry) = lock(&self.readiness.entries)
                .get_mut(&target)
                .filter(|entry| entry.generation == generation)
        {
            entry.install_probe = Some(Arc::downgrade(&probe));
        }
        let observation = probe
            .get_or_init(|| async {
                let fingerprint = host.installation_fingerprint_async("codex").await;
                let mut inspection = host.inspect_installation("codex").await;
                if host.installation_fingerprint_async("codex").await != fingerprint {
                    let failed = Inspection::ProbeFailed {
                        reason: "The Codex installation changed during the check.".to_owned(),
                    };
                    inspection = Some(ticketd_chat_host::Installations {
                        system: failed.clone(),
                        named: failed,
                    });
                }
                let ttl = if inspection.as_ref().is_some_and(|checks| {
                    matches!(checks.system, Inspection::ProbeFailed { .. })
                        || matches!(checks.named, Inspection::ProbeFailed { .. })
                }) {
                    RETRY_DELAY
                } else {
                    READINESS_TTL
                };
                if let Some(facts) = &inspection {
                    self.observe_installation(&probe, &facts.system, fingerprint);
                }
                InstallationObservation {
                    inspection,
                    expires_at: Instant::now() + ttl,
                }
            })
            .await;
        observation.inspection.clone()
    }

    fn observe_installation(
        &self,
        probe: &Arc<OnceCell<InstallationObservation>>,
        facts: &Inspection,
        fingerprint: Option<u64>,
    ) {
        let mut entries = lock(&self.readiness.entries);
        let current = lock(&self.readiness.installation);
        if !current
            .as_ref()
            .is_some_and(|check| Arc::ptr_eq(probe, &check.result))
        {
            return;
        }
        let mut previous = lock(&self.readiness.last_installation);
        let observed = InstallationIdentity::observed(facts, fingerprint);
        if previous.as_ref().is_some_and(|old| *old != observed) {
            // Old per-login observations cannot outlive shared installation facts,
            // except probes currently running against this exact installation check.
            self.reset_installation_entries_except_probe("codex", &mut entries, probe);
        }
        *previous = Some(observed);
    }

    pub(crate) fn invalidate_if_not_installed(&self, id: &str) {
        let Some(id) = self
            .catalog()
            .into_iter()
            .map(|h| h.key.as_str())
            .find(|key| *key == id)
        else {
            return;
        };
        let mut entries = lock(&self.readiness.entries);
        let still_missing = entries
            .get(&UsageTarget::system(id))
            .and_then(|entry| entry.checked.as_ref())
            .is_some_and(|(status, _)| status.status == HarnessState::NotInstalled);
        if !still_missing {
            return;
        }
        if id == "codex" {
            *lock(&self.readiness.installation) = None;
            *lock(&self.readiness.last_installation) = None;
        }
        self.reset_installation_entries(id, &mut entries);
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
        if id == "codex" {
            *lock(&self.readiness.installation) = None;
            *lock(&self.readiness.last_installation) = None;
        }
        self.reset_installation_entries(id, &mut entries);
    }

    fn reset_installation_entries(
        &self,
        id: &'static str,
        entries: &mut HashMap<UsageTarget, Entry>,
    ) {
        self.reset_installation_entries_inner(id, entries, None);
    }

    fn reset_installation_entries_except_probe(
        &self,
        id: &'static str,
        entries: &mut HashMap<UsageTarget, Entry>,
        probe: &Arc<OnceCell<InstallationObservation>>,
    ) {
        self.reset_installation_entries_inner(id, entries, Some(probe));
    }

    fn reset_installation_entries_inner(
        &self,
        id: &'static str,
        entries: &mut HashMap<UsageTarget, Entry>,
        active_probe: Option<&Arc<OnceCell<InstallationObservation>>>,
    ) {
        let system = UsageTarget::system(id);
        entries.entry(system).or_default();
        for (&target, entry) in entries
            .iter_mut()
            .filter(|(target, _)| target.harness_id == id)
        {
            let matches_probe = active_probe.is_some_and(|probe| {
                entry
                    .install_probe
                    .as_ref()
                    .and_then(Weak::upgrade)
                    .is_some_and(|current| Arc::ptr_eq(&current, probe))
            });
            if matches_probe {
                entry.checked = None;
                lock(&self.usage_bindings).remove(&target);
                if let Some(host) = self.started_host() {
                    host.invalidate_target_usage(target);
                }
            } else {
                let (paused, removed) = (entry.paused, entry.removed);
                self.reset_readiness(target, entry, paused, removed);
            }
        }
        lock(&self.versions).remove(id);
        self.invalidate_options(id);
        self.wake_usage();
    }

    pub(crate) fn notify_codex_account_added(&self) {
        if let Some(host) = self.started_host() {
            let _ = self.account_catalog(&host);
            host.monitor().notify_profiles_changed("codex");
        }
        self.wake_usage();
        crate::wake::CHANGED.notify();
    }

    pub(crate) async fn evict_target(&self, target: ticketd_chat_host::HarnessTarget) {
        if let Ok(host) = self.host() {
            host.evict_target(target).await;
        }
    }

    pub(crate) fn invalidate_codex_login(
        &self,
        account_id: Option<Uuid>,
        paused: bool,
        removed: bool,
    ) {
        let target = UsageTarget {
            harness_id: "codex",
            account_id,
        };
        self.reset_readiness(
            target,
            lock(&self.readiness.entries).entry(target).or_default(),
            paused,
            removed,
        );
        self.wake_usage();
    }

    /// Observes the login and returns whether the usage event may reach the desktop.
    pub(crate) async fn accept_usage_update_async(
        &self,
        host: &ChatHost,
        update: &ticketd_chat_host::HarnessUsageUpdate,
    ) -> bool {
        if update.harness_id != "codex" {
            return true;
        }
        self.check_codex_installation_async(host).await;
        self.accept_codex_usage_update(host, update)
    }

    /// Observes the login and returns whether the usage event may reach the desktop.
    #[cfg(test)]
    pub(crate) fn accept_usage_update(
        &self,
        host: &ChatHost,
        update: &ticketd_chat_host::HarnessUsageUpdate,
    ) -> bool {
        if update.harness_id != "codex" {
            return true;
        }
        self.check_codex_installation(host);
        self.accept_codex_usage_update(host, update)
    }

    fn accept_codex_usage_update(
        &self,
        host: &ChatHost,
        update: &ticketd_chat_host::HarnessUsageUpdate,
    ) -> bool {
        let login = match update.usage.state {
            UsageState::SignedOut => LoginState::SignedOut,
            UsageState::IdentityUnknown => LoginState::Unknown,
            _ => return true,
        };
        let target = UsageTarget {
            harness_id: "codex",
            account_id: update.account_id,
        };
        let Some(descriptor) = self
            .catalog()
            .into_iter()
            .find(|descriptor| descriptor.key.as_str() == target.harness_id)
        else {
            return host.usage_login_is_current(update);
        };
        let mut entries = lock(&self.readiness.entries);
        if let Some(entry) = entries.get_mut(&target)
            && let Some((previous, _)) = &entry.checked
            && previous.status == HarnessState::Ready
        {
            let Some(executable) = previous.path.as_deref().map(PathBuf::from) else {
                return host.usage_login_is_current(update);
            };
            let Some(generation) = host.invalidate_current_usage_login(update) else {
                return false;
            };
            let previous = previous.clone();
            self.clear_readiness_entry(target, entry, false, false);
            self.publish_readiness_invalidation(target, false);
            let mut status = harness_status(
                descriptor,
                Inspection::Installed {
                    executable,
                    version: previous.version,
                    login,
                    capabilities: ticketd_chat_host::Capabilities {
                        steering: ticketd_chat_host::Capability::Unknown {
                            reason: "usage update".to_owned(),
                        },
                    },
                },
            );
            if target.account_id.is_some() {
                status.usable = status.status == HarnessState::Ready;
            }
            status.usage_generation = generation;
            entry.checked = Some((status.clone(), Instant::now() + RETRY_DELAY));
            let _ = self.readiness.updates.send(HarnessReadiness::observation(
                target,
                Some(status),
                false,
            ));
            self.wake_usage();
            true
        } else {
            host.usage_login_is_current(update)
        }
    }

    fn reset_readiness(&self, target: UsageTarget, entry: &mut Entry, paused: bool, removed: bool) {
        self.clear_readiness_entry(target, entry, paused, removed);
        if let Some(host) = self.started_host() {
            host.invalidate_target_usage(target);
        }
        self.publish_readiness_invalidation(target, removed);
    }

    fn clear_readiness_entry(
        &self,
        target: UsageTarget,
        entry: &mut Entry,
        paused: bool,
        removed: bool,
    ) {
        *entry = Entry {
            generation: entry.generation.wrapping_add(1),
            paused,
            removed,
            ..Entry::default()
        };
        lock(&self.usage_bindings).remove(&target);
    }

    fn publish_readiness_invalidation(&self, target: UsageTarget, removed: bool) {
        let _ = self
            .readiness
            .updates
            .send(HarnessReadiness::observation(target, None, removed));
    }

    pub(crate) fn subscribe_readiness(&self) -> broadcast::Receiver<HarnessReadiness> {
        self.readiness.updates.subscribe()
    }

    pub(crate) fn readiness_snapshot_and_updates(
        &self,
    ) -> (Vec<HarnessReadiness>, broadcast::Receiver<HarnessReadiness>) {
        let entries = lock(&self.readiness.entries);
        let snapshot = entries
            .iter()
            .map(|(&target, entry)| {
                HarnessReadiness::observation(
                    target,
                    entry.checked.as_ref().map(|(status, _)| status.clone()),
                    entry.removed,
                )
            })
            .collect();
        (snapshot, self.subscribe_readiness())
    }

    pub(crate) fn track_codex_accounts(
        &self,
        ids: HashSet<Uuid>,
    ) -> Outcome<Vec<HarnessReadiness>> {
        let host = self.host()?;
        let catalog = self.account_catalog(&host);
        let entries = lock(&self.readiness.entries);
        let observed = ids
            .iter()
            .map(|&id| {
                let target = UsageTarget::codex(id);
                let removed = catalog
                    .as_ref()
                    .is_some_and(|(profiles, _)| !profiles.contains(&id));
                let status = entries
                    .get(&target)
                    .and_then(|entry| entry.checked.as_ref())
                    .filter(|_| catalog.is_some() && !removed)
                    .map(|(status, _)| status.clone());
                HarnessReadiness::observation(target, status, removed)
            })
            .collect();
        *lock(&self.readiness.viewed) = ids;
        self.wake_usage();
        Ok(observed)
    }

    fn account_catalog(&self, host: &ChatHost) -> Option<(Vec<Uuid>, Option<Uuid>)> {
        let catalog = host.usage_profiles("codex").ok();
        let mut entries = lock(&self.readiness.entries);
        for (&target, entry) in entries.iter_mut() {
            let Some(id) = target.account_id.filter(|_| !entry.paused) else {
                continue;
            };
            if let Some((profiles, _)) = &catalog {
                let removed = !profiles.contains(&id);
                if removed != entry.removed {
                    self.reset_readiness(target, entry, false, removed);
                }
            } else if !entry.removed && (entry.checked.is_some() || entry.running.is_some()) {
                self.reset_readiness(target, entry, false, false);
            }
        }
        catalog
    }

    fn eligible_profiles(&self, host: &ChatHost) -> (HashSet<Uuid>, bool) {
        let Some((profiles, default)) = self.account_catalog(host) else {
            return (HashSet::new(), true);
        };
        if profiles.is_empty() {
            return (HashSet::new(), false);
        }
        let mut eligible = lock(&self.readiness.viewed).clone();
        eligible.extend(default);
        let running = host.running_chat_ids();
        let mut live = lock(&self.readiness.live_profiles);
        let mut retry = false;
        if running.is_empty() {
            *live = LiveProfiles::default();
        } else if live.chats != running {
            retry = !self.workspace().is_ok_and(|workspace| {
                live.refresh(running, |id| {
                    Ok(workspace.chat(id)?.codex_account.map(|account| account.id))
                })
            });
            if !retry {
                self.wake_usage();
            }
        }
        eligible.extend(&live.profiles);
        eligible.retain(|id| profiles.contains(id));
        (eligible, retry)
    }

    /// Rebinds ready Codex usage executables and refreshes `usage_generation` on all ready
    /// usage-reporting entries after `invalidate_all_usage()` when quitting is cancelled or
    /// backup restore finishes so neither backend polling nor the frontend stalls.
    ///
    /// Installation change detection runs off-thread when `wake_usage()` triggers the
    /// scheduler (and inside `UsageCache::run_worker`), so sync exit/drop paths never walk
    /// `PATH` or parse shims inline.
    pub(crate) fn resume_usage_after_invalidation(&self, host: &ChatHost) {
        let observations: Vec<HarnessReadiness> = {
            // Match `observe_installation` lock order (`entries` before `last_installation`)
            // so concurrent pause/remove/install resets cannot interleave stale bindings.
            let mut entries = lock(&self.readiness.entries);
            let fingerprint = lock(&self.readiness.last_installation)
                .as_ref()
                .and_then(|installation| installation.fingerprint);
            let mut observations = Vec::new();
            for (&target, entry) in entries.iter_mut() {
                if entry.paused || entry.removed {
                    continue;
                }
                let Some((status, _)) = entry.checked.as_mut() else {
                    continue;
                };
                if status.status != HarnessState::Ready || !status.supports_usage {
                    continue;
                }
                if target.harness_id == "codex"
                    && let Some(fingerprint) = fingerprint
                    && let Some(path) = status.path.as_deref()
                {
                    host.bind_usage_executable(target, PathBuf::from(path), fingerprint);
                }
                let generation = host.target_usage_generation(target);
                if status.usage_generation != generation {
                    status.usage_generation = generation;
                    observations.push(HarnessReadiness::observation(
                        target,
                        Some(status.clone()),
                        false,
                    ));
                }
            }
            observations
        };
        for observation in observations {
            let _ = self.readiness.updates.send(observation);
        }
    }

    pub(crate) async fn ready_usage_targets_async(&self, host: &ChatHost) -> Vec<UsageTarget> {
        self.check_codex_installation_async(host).await;
        self.ready_usage_targets_inner(host)
    }

    #[cfg(test)]
    pub(crate) fn ready_usage_targets(&self, host: &ChatHost) -> Vec<UsageTarget> {
        self.check_codex_installation(host);
        self.ready_usage_targets_inner(host)
    }

    fn ready_usage_targets_inner(&self, host: &ChatHost) -> Vec<UsageTarget> {
        if self.force_refreshing() {
            return Vec::new();
        }
        let (eligible, _) = self.eligible_profiles(host);
        lock(&self.usage_bindings)
            .iter()
            .filter_map(|(&target, binding)| {
                (binding.is_some() && target.account_id.is_none_or(|id| eligible.contains(&id)))
                    .then_some(target)
            })
            .collect()
    }

    pub(crate) async fn refresh_due_readiness_async(self: &Arc<Self>) -> Option<Instant> {
        let host = self.started_host()?;
        host.serving().ok()?;
        self.check_codex_installation_async(&host).await;
        self.refresh_due_readiness_inner(&host)
    }

    #[cfg(test)]
    pub(crate) fn refresh_due_readiness(self: &Arc<Self>) -> Option<Instant> {
        let host = self.started_host()?;
        host.serving().ok()?;
        self.check_codex_installation(&host);
        self.refresh_due_readiness_inner(&host)
    }

    fn refresh_due_readiness_inner(self: &Arc<Self>, host: &ChatHost) -> Option<Instant> {
        let (eligible, retry) = self.eligible_profiles(host);
        let mut entries = lock(&self.readiness.entries);
        let now = Instant::now();
        let mut next = retry.then_some(now + RETRY_DELAY);
        for descriptor in self.catalog() {
            let system = UsageTarget::system(descriptor.key.as_str());
            let accounts = eligible
                .iter()
                .copied()
                .filter(|_| system.harness_id == "codex");
            for target in std::iter::once(system).chain(accounts.map(UsageTarget::codex)) {
                let entry = if target.account_id.is_some() {
                    entries.entry(target).or_default()
                } else if let Some(entry) = entries.get_mut(&target) {
                    entry
                } else {
                    continue;
                };
                if entry.running.is_some() || entry.paused || entry.removed {
                    continue;
                }
                match entry.checked.as_ref().map(|(_, deadline)| *deadline) {
                    Some(deadline) if now < deadline => {
                        next =
                            Some(next.map_or(deadline, |current: Instant| current.min(deadline)));
                    }
                    _ => {
                        entry.force = None;
                        self.start_readiness(host, descriptor, target, entry);
                    }
                }
            }
        }
        next
    }

    pub(super) async fn check_codex_installation_async(&self, host: &ChatHost) {
        let Some(expected) = lock(&self.readiness.last_installation).clone() else {
            return;
        };
        let current_fp = host.installation_fingerprint_async("codex").await;
        let replaced = if expected.fingerprint != current_fp {
            true
        } else if expected.fingerprint.is_none() {
            let check = expected.clone();
            tokio::task::spawn_blocking(move || {
                check.path.as_deref().and_then(InstallationIdentity::file) != check.file
            })
            .await
            .unwrap_or(false)
        } else {
            false
        };
        if replaced && lock(&self.readiness.last_installation).as_ref() == Some(&expected) {
            self.invalidate_harness_readiness("codex");
        }
    }

    pub(super) fn check_codex_installation(&self, host: &ChatHost) {
        let replaced = lock(&self.readiness.last_installation)
            .as_ref()
            .is_some_and(|identity| {
                identity.fingerprint != host.installation_fingerprint("codex")
                    || (identity.fingerprint.is_none()
                        && identity
                            .path
                            .as_deref()
                            .and_then(InstallationIdentity::file)
                            != identity.file)
            });
        if replaced {
            self.invalidate_harness_readiness("codex");
        }
    }

    fn record_readiness(
        &self,
        host: &ChatHost,
        descriptor: Harness,
        target: UsageTarget,
        inspected: Result<Inspection, HostError>,
    ) -> HarnessStatus {
        let id = descriptor.key.as_str();
        let name = descriptor.name;
        let mut status = match inspected {
            Ok(inspection) => {
                let status = harness_status(descriptor, inspection);
                if target.account_id.is_none() {
                    let previous_version = lock(&self.versions)
                        .insert(id, status.version.clone())
                        .flatten();
                    if !status.usable || previous_version != status.version {
                        self.invalidate_options(id);
                    }
                }
                status
            }
            Err(_) => {
                if target.account_id.is_none() {
                    self.invalidate_options(id);
                }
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
        if target.account_id.is_some() {
            status.usable = status.status == HarnessState::Ready;
        }
        if id == "codex" && status.status == HarnessState::Ready {
            host.confirm_usage_login(target);
        }
        if descriptor.supports_usage {
            let binding = (status.status == HarnessState::Ready).then(|| UsageBinding {
                version: status.version.clone(),
                path: status.path.clone(),
            });
            let (invalidated, notify) = {
                let mut bindings = lock(&self.usage_bindings);
                match bindings.insert(target, binding.clone()) {
                    None => (false, binding.is_some()),
                    Some(previous) => (previous != binding, previous != binding),
                }
            };
            if invalidated || binding.is_none() {
                host.invalidate_target_usage(target);
            }
            if let Some(binding) = binding
                && id == "codex"
                && let Some(fingerprint) = lock(&self.readiness.last_installation)
                    .as_ref()
                    .and_then(|installation| installation.fingerprint)
                && let Some(path) = binding.path
            {
                host.bind_usage_executable(target, path.into(), fingerprint);
            }
            status.usage_generation = host.target_usage_generation(target);
            if notify {
                self.wake_usage();
            }
        }

        status
    }
}

#[cfg(test)]
mod tests;
