//! Thin desktop projections and delegation wrappers over `HarnessMonitor`.
//!
//! All readiness, usage, options/skills caching, installation checks, and
//! monotonic snapshot ordering live inside `ticketd_chat_host::HarnessMonitor`.

use ticketd_chat_host::{
    HarnessSnapshot, HarnessTarget, HarnessUsage, PAUSED_ACCOUNT_REASON, REMOVED_ACCOUNT_REASON,
    TargetState,
};
use uuid::Uuid;

use super::*;

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Serialize)]
pub(crate) struct HarnessReadiness {
    pub harness_id: &'static str,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account_id: Option<Uuid>,
    pub status: Option<HarnessStatus>,
    pub removed: bool,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Serialize)]
pub struct TargetUsageView {
    pub generation: u64,
    pub usage: HarnessUsage,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous: Option<HarnessUsage>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Serialize)]
pub struct TargetCatalogView {
    pub options: Option<HarnessOptionsView>,
    pub error: Option<String>,
    pub stale: bool,
    pub version: Option<String>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Serialize)]
pub struct HarnessSnapshotView {
    pub seq: u64,
    pub target_seq: u64,
    pub harness_id: &'static str,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account_id: Option<Uuid>,
    pub status: Option<HarnessStatus>,
    pub usage: Option<TargetUsageView>,
    pub catalog: TargetCatalogView,
    pub paused: bool,
    pub removed: bool,
}

#[derive(Default)]
pub(crate) struct LiveProfiles {
    chats: HashSet<String>,
    profiles: HashMap<&'static str, HashSet<Uuid>>,
}

impl LiveProfiles {
    pub(crate) fn refresh(
        &mut self,
        running: HashSet<String>,
        read_profile: impl Fn(&str) -> Result<Option<(&'static str, Uuid)>, ticketd_core::Error>,
    ) -> bool {
        let mut profiles: HashMap<&'static str, HashSet<Uuid>> = HashMap::new();
        for id in &running {
            match read_profile(id) {
                Ok(Some((harness_id, profile_id))) => {
                    profiles.entry(harness_id).or_default().insert(profile_id);
                }
                Ok(None) | Err(ticketd_core::Error::ChatNotFound(_)) => {}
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

impl Chats {
    pub async fn harnesses(self: &Arc<Self>) -> Outcome<Vec<HarnessStatus>> {
        self.harnesses_with(false).await
    }

    pub async fn harnesses_with(self: &Arc<Self>, force: bool) -> Outcome<Vec<HarnessStatus>> {
        let host = self.host_async().await?;
        let snapshots = host.monitor().probe_system_harnesses(force).await;
        Ok(self.system_statuses_from_snapshots(&snapshots))
    }

    pub(crate) async fn recheck_signed_out_harnesses(
        self: &Arc<Self>,
    ) -> Outcome<Vec<HarnessStatus>> {
        let host = self.host_async().await?;
        let _ = host.monitor().recheck_on_focus().await;
        self.harnesses_with(false).await
    }

    pub async fn force_refresh_harnesses(self: &Arc<Self>) -> Outcome<Vec<HarnessStatus>> {
        let host = self.host_async().await?;
        let snapshots = host.monitor().force_refresh_all().await;
        self.wake_usage();
        Ok(self.system_statuses_from_snapshots(&snapshots))
    }

    pub fn harness_snapshots(self: &Arc<Self>) -> Outcome<Vec<HarnessSnapshotView>> {
        let host = self.host()?;
        let (snapshots, _) = host.monitor().snapshot_and_subscribe();
        let mut views = Vec::new();
        let mut seen_system = HashSet::new();
        for snapshot in &snapshots {
            if let Some(view) = self.snapshot_view(snapshot) {
                if view.account_id.is_none() {
                    seen_system.insert(view.harness_id);
                }
                views.push(view);
            }
        }
        for descriptor in self.catalog() {
            let key = descriptor.key.as_str();
            if host.monitor().adapter(key).is_none() && !seen_system.contains(key) {
                views.push(self.unavailable_snapshot_view(descriptor, HarnessTarget::system(key)));
            }
        }
        Ok(views)
    }

    pub(crate) fn resolve_harness_target(
        &self,
        harness_id: &str,
        account_id: Option<Uuid>,
        missing_error: impl FnOnce() -> String,
    ) -> Outcome<(Harness, ChatHost, HarnessTarget)> {
        let descriptor = self
            .catalog()
            .into_iter()
            .find(|descriptor| descriptor.key.as_str() == harness_id)
            .ok_or_else(|| failed(missing_error()))?;
        if account_id.is_some() && !descriptor.supports_profiles {
            return Err(failed(format!(
                "Named accounts are not supported by {}.",
                descriptor.name
            )));
        }
        let host = self.host()?;
        let target = HarnessTarget {
            harness_id: descriptor.key.as_str(),
            profile_id: account_id,
        };
        Ok((descriptor, host, target))
    }

    pub(crate) async fn resolve_harness_target_async(
        self: &Arc<Self>,
        harness_id: &str,
        account_id: Option<Uuid>,
        missing_error: impl FnOnce() -> String,
    ) -> Outcome<(Harness, ChatHost, HarnessTarget)> {
        let descriptor = self
            .catalog()
            .into_iter()
            .find(|descriptor| descriptor.key.as_str() == harness_id)
            .ok_or_else(|| failed(missing_error()))?;
        if account_id.is_some() && !descriptor.supports_profiles {
            return Err(failed(format!(
                "Named accounts are not supported by {}.",
                descriptor.name
            )));
        }
        let host = self.host_async().await?;
        let target = HarnessTarget {
            harness_id: descriptor.key.as_str(),
            profile_id: account_id,
        };
        Ok((descriptor, host, target))
    }

    pub async fn refresh_harness_target(
        self: &Arc<Self>,
        harness_id: &str,
        account_id: Option<Uuid>,
        force: bool,
        with_usage: bool,
    ) -> Outcome<HarnessSnapshotView> {
        let (descriptor, host, target) = self
            .resolve_harness_target_async(harness_id, account_id, || self.unavailable(harness_id))
            .await?;
        if host.monitor().adapter(target.harness_id).is_none() {
            return Ok(self.unavailable_snapshot_view(descriptor, target));
        }
        if force {
            self.refresh_locator_path().await;
        }
        let snapshot = host.monitor().probe_target(target, force, with_usage).await;
        Ok(self
            .snapshot_view(&snapshot)
            .unwrap_or_else(|| self.unavailable_snapshot_view(descriptor, target)))
    }

    pub(crate) async fn installations_for(
        self: &Arc<Self>,
        harness_id: &'static str,
    ) -> Option<ticketd_chat_host::Installations> {
        let host = self.host_async().await.ok()?;
        host.monitor().installations(harness_id, false).await
    }

    pub(crate) async fn codex_installation_info(
        self: &Arc<Self>,
    ) -> Option<ticketd_chat_host::Installations> {
        self.installations_for("codex").await
    }

    pub(crate) async fn prepare_harness_update(&self, harness_id: &str) {
        if let Some(host) = self.started_host() {
            host.monitor().prepare_update(harness_id).await;
        }
    }

    pub(crate) fn invalidate_harness_readiness(&self, id: &str) {
        let Some(key) = self
            .catalog()
            .into_iter()
            .map(|h| h.key.as_str())
            .find(|key| *key == id)
        else {
            return;
        };
        if let Some(host) = self.started_host() {
            host.monitor().invalidate_harness(key);
        }
        self.wake_usage();
    }

    pub(crate) fn set_target_login_state(
        &self,
        target: HarnessTarget,
        paused: bool,
        removed: bool,
    ) {
        if let Ok(host) = self.host() {
            host.monitor()
                .set_target_login_state(target, paused, removed);
        }
        self.wake_usage();
    }

    pub(crate) fn invalidate_codex_login(
        &self,
        account_id: Option<Uuid>,
        paused: bool,
        removed: bool,
    ) {
        self.invalidate_codex_account_names();
        self.set_target_login_state(
            HarnessTarget {
                harness_id: "codex",
                profile_id: account_id,
            },
            paused,
            removed,
        );
    }

    pub(crate) async fn evict_target(&self, target: HarnessTarget) {
        if target.harness_id == "codex" {
            self.invalidate_codex_account_names();
        }
        if let Some(host) = self.started_host() {
            host.monitor().evict_target(target).await;
        }
    }

    pub(crate) async fn notify_profiles_changed_async(&self, harness_id: &'static str) {
        if let Some(host) = self.started_host() {
            host.monitor()
                .notify_profiles_changed_async(harness_id)
                .await;
        }
        self.wake_usage();
        crate::wake::CHANGED.notify();
    }

    pub(crate) async fn notify_codex_account_added_async(&self) {
        self.invalidate_codex_account_names();
        self.notify_profiles_changed_async("codex").await;
    }

    pub(crate) fn track_profiles(
        &self,
        harness_id: &'static str,
        ids: HashSet<Uuid>,
    ) -> Outcome<Vec<HarnessReadiness>> {
        let host = self.host()?;
        let snapshots = host.monitor().track_profiles(harness_id, ids);
        self.wake_usage();
        Ok(snapshots
            .iter()
            .filter_map(|snapshot| self.readiness_from_snapshot(snapshot))
            .collect())
    }

    pub(crate) fn track_codex_accounts(
        &self,
        ids: HashSet<Uuid>,
    ) -> Outcome<Vec<HarnessReadiness>> {
        self.track_profiles("codex", ids)
    }

    fn cached_live_profiles(
        &self,
        running: &HashSet<String>,
    ) -> Option<HashMap<&'static str, HashSet<Uuid>>> {
        let mut live = lock(&self.live_profiles);
        if running.is_empty() {
            *live = LiveProfiles::default();
            return Some(HashMap::new());
        }
        if live.chats == *running {
            return Some(live.profiles.clone());
        }
        None
    }

    fn read_live_profiles(&self, running: HashSet<String>) -> Option<LiveProfiles> {
        let catalog = self.catalog();
        let workspace = self.workspace().ok()?;
        let mut next = LiveProfiles::default();
        let refreshed = next.refresh(running, |id| {
            let chat = workspace.chat(id)?;
            let Some(account) = chat.codex_account else {
                return Ok(None);
            };
            let key = catalog
                .iter()
                .find(|d| d.key.as_str() == chat.harness && d.supports_profiles)
                .map(|d| d.key.as_str());
            Ok(key.map(|k| (k, account.id)))
        });
        refreshed.then_some(next)
    }

    fn apply_live_profiles(&self, host: &ChatHost, fetched: Option<LiveProfiles>) -> bool {
        let (profiles, retry) = {
            let mut live = lock(&self.live_profiles);
            match fetched {
                Some(next) => {
                    *live = next;
                    (live.profiles.clone(), false)
                }
                None => (live.profiles.clone(), true),
            }
        };
        host.monitor().set_live_profiles(profiles);
        retry
    }

    #[cfg(test)]
    pub(crate) fn sync_live_profiles(&self, host: &ChatHost) -> bool {
        let running = host.running_chat_ids();
        if let Some(profiles) = self.cached_live_profiles(&running) {
            host.monitor().set_live_profiles(profiles);
            return false;
        }
        let fetched = self.read_live_profiles(running);
        self.apply_live_profiles(host, fetched)
    }

    /// Syncs named account profiles used by running Chats into `HarnessMonitor`.
    /// Returns `true` if a Workspace read failed and the caller should retry soon.
    pub(crate) async fn sync_live_profiles_async(self: &Arc<Self>, host: &ChatHost) -> bool {
        let running = host.running_chat_ids();
        if let Some(profiles) = self.cached_live_profiles(&running) {
            host.monitor().set_live_profiles(profiles);
            return false;
        }
        let chats = Arc::clone(self);
        let fetched = blocking(move || chats.read_live_profiles(running))
            .await
            .ok()
            .flatten();
        self.apply_live_profiles(host, fetched)
    }

    pub(crate) fn unavailable_status(&self, descriptor: Harness) -> HarnessStatus {
        let id = descriptor.key.as_str();
        let name = descriptor.name;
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

    pub(crate) fn status_from_snapshot(
        &self,
        descriptor: Harness,
        snapshot: &HarnessSnapshot,
    ) -> Option<HarnessStatus> {
        let inspection = match &snapshot.readiness {
            TargetState::Pending => return None,
            TargetState::Paused => Inspection::ProbeFailed {
                reason: PAUSED_ACCOUNT_REASON.to_owned(),
            },
            TargetState::Removed => Inspection::ProbeFailed {
                reason: REMOVED_ACCOUNT_REASON.to_owned(),
            },
            TargetState::Inspected(inspection) => inspection.clone(),
        };
        let mut status = harness_status(descriptor, inspection);
        status.usage_generation = snapshot.usage_generation;
        if snapshot.target.profile_id.is_some() {
            status.usable = status.status == HarnessState::Ready;
        }
        Some(status)
    }

    pub(crate) fn snapshot_view(&self, snapshot: &HarnessSnapshot) -> Option<HarnessSnapshotView> {
        let descriptor = self
            .catalog()
            .into_iter()
            .find(|descriptor| descriptor.key.as_str() == snapshot.target.harness_id)?;
        let status = self.status_from_snapshot(descriptor, snapshot);
        let usage = snapshot.usage.as_ref().map(|entry| TargetUsageView {
            generation: entry.generation,
            usage: entry.usage.clone(),
            previous: entry.previous.clone(),
        });
        let options = snapshot.catalog.options.as_ref().map(|opts| {
            chat_reports::options_view(descriptor.key.as_str(), descriptor.name, Ok(opts.clone()))
        });
        Some(HarnessSnapshotView {
            seq: snapshot.seq,
            target_seq: snapshot.target_seq,
            harness_id: descriptor.key.as_str(),
            account_id: snapshot.target.profile_id,
            status,
            usage,
            catalog: TargetCatalogView {
                options,
                error: snapshot.catalog.error.clone(),
                stale: snapshot.catalog.stale,
                version: snapshot.catalog.version.clone(),
            },
            paused: matches!(snapshot.readiness, TargetState::Paused),
            removed: snapshot.removed,
        })
    }

    pub(crate) fn readiness_from_snapshot(
        &self,
        snapshot: &HarnessSnapshot,
    ) -> Option<HarnessReadiness> {
        let descriptor = self
            .catalog()
            .into_iter()
            .find(|descriptor| descriptor.key.as_str() == snapshot.target.harness_id)?;
        let status = self.status_from_snapshot(descriptor, snapshot);
        Some(HarnessReadiness {
            harness_id: descriptor.key.as_str(),
            account_id: snapshot.target.profile_id,
            status,
            removed: snapshot.removed,
        })
    }

    fn unavailable_snapshot_view(
        &self,
        descriptor: Harness,
        target: HarnessTarget,
    ) -> HarnessSnapshotView {
        let status = self.unavailable_status(descriptor);
        HarnessSnapshotView {
            seq: 0,
            target_seq: 0,
            harness_id: descriptor.key.as_str(),
            account_id: target.profile_id,
            status: Some(status),
            usage: None,
            catalog: TargetCatalogView {
                options: None,
                error: None,
                stale: false,
                version: None,
            },
            paused: false,
            removed: false,
        }
    }

    fn system_statuses_from_snapshots(&self, snapshots: &[HarnessSnapshot]) -> Vec<HarnessStatus> {
        self.catalog()
            .into_iter()
            .map(|descriptor| {
                let key = descriptor.key.as_str();
                snapshots
                    .iter()
                    .find(|snap| snap.target.harness_id == key && snap.target.profile_id.is_none())
                    .and_then(|snap| self.status_from_snapshot(descriptor, snap))
                    .unwrap_or_else(|| self.unavailable_status(descriptor))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests;
