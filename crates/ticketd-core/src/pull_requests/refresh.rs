use std::{
    borrow::Borrow,
    collections::{BTreeMap, HashMap},
    ffi::OsString,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock, PoisonError, TryLockError, Weak},
    time::{Duration, Instant, SystemTime},
};

use chrono::{DateTime, TimeDelta, Utc};
use rusqlite::params;

use super::{
    CachedWatch, FOREGROUND_INTERVAL, GithubPullRequest, GithubPullRequestProblem,
    GithubPullRequestRead, GithubPullRequestState, GithubPullRequestWatch,
    PULL_REQUEST_BACKGROUND_INTERVAL, PULL_REQUEST_HOST, account_problem, apply_rate_limit, cache,
    hides_observation, pull_request_problem, sign_in_problem, with_problem,
};
use crate::{
    Error, Status, Workspace, embedded_attachments, relationships,
    source::{
        SourceError,
        github::{GithubConnector, RequestError},
    },
};

// Pace PR reads across tickets, while allowing a small burst when a ticket opens.
const REQUEST_SPACING: Duration = Duration::from_secs(3);
const BURST: u32 = 4;
const VERIFICATION_RETRY_INTERVAL: TimeDelta = TimeDelta::minutes(1);
// Cap how long an idle PR schedule can short-circuit sidecar reads even when all
// PRs are settled, so external CLI updates are always re-checked promptly.
const MAX_IDLE_SCHEDULE_AGE: Duration = Duration::from_secs(30);

type Fingerprint = [u8; 32];
type SelectedCredentials = BTreeMap<Option<String>, Fingerprint>;

#[derive(Clone, PartialEq, Eq)]
struct SidecarStamp {
    main: Option<(u64, Option<SystemTime>)>,
    wal: Option<(u64, Option<SystemTime>)>,
}

fn sidecar_stamp(path: &Path) -> SidecarStamp {
    let metadata = |candidate: &Path| {
        std::fs::metadata(candidate)
            .ok()
            .map(|meta| (meta.len(), meta.modified().ok()))
    };
    let mut wal = OsString::from(path);
    wal.push("-wal");
    SidecarStamp {
        main: metadata(path),
        wal: metadata(Path::new(&wal)),
    }
}

#[derive(Default)]
struct Controls {
    gates: HashMap<Fingerprint, Weak<Mutex<()>>>,
    presented: HashMap<String, ScheduledPresentation>,
}

#[derive(Default)]
struct ScheduledPresentation {
    selected: Option<SelectedCredentials>,
    shared_retry_until: Option<Instant>,
    credential_retry_until: HashMap<Fingerprint, Instant>,
    idle_schedule: Option<IdleSchedule>,
}

struct IdleSchedule {
    signature: Candidates,
    selected: SelectedCredentials,
    sidecar_stamp: SidecarStamp,
    observed_at: DateTime<Utc>,
    earliest_next_due_at: Option<DateTime<Utc>>,
}

struct Scope<'a> {
    cache: cache::AccountRef<'a>,
    github: &'a GithubConnector,
    fingerprint: Fingerprint,
    pin: Option<&'a str>,
    on_progress: &'a dyn Fn(),
}

impl Scope<'_> {
    fn revoke(
        &self,
        watches: &mut [(GithubPullRequest, CachedWatch)],
        attempt: cache::Attempt,
        now: DateTime<Utc>,
    ) -> Result<bool, Error> {
        let changed = self.cache.revoke(attempt)?;
        self.cache.reload(watches, self.pin, now)?;
        Ok(changed)
    }
}

#[derive(Clone, Copy)]
enum Trigger {
    Scheduled,
    Ticket,
}

pub(crate) struct GithubPullRequestRefresher {
    clock: Box<dyn Fn() -> DateTime<Utc> + Send + Sync>,
    budget_clock: Arc<dyn Fn() -> Instant + Send + Sync>,
    budgets: Arc<Mutex<HashMap<Fingerprint, Instant>>>,
    started_at: DateTime<Utc>,
    controls: Mutex<Controls>,
    #[cfg(test)]
    on_ticket_cache_read: Option<Box<dyn Fn() + Send + Sync>>,
}

impl GithubPullRequestRefresher {
    pub(crate) fn new(clock: impl Fn() -> DateTime<Utc> + Send + Sync + 'static) -> Self {
        Self {
            started_at: clock(),
            clock: Box::new(clock),
            budget_clock: Arc::new(Instant::now),
            budgets: Arc::default(),
            controls: Mutex::default(),
            #[cfg(test)]
            on_ticket_cache_read: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn with_budget_clock(
        mut self,
        clock: impl Fn() -> Instant + Send + Sync + 'static,
    ) -> Self {
        self.budget_clock = Arc::new(clock);
        self
    }

    pub(super) fn shared() -> &'static Self {
        static REFRESHER: OnceLock<GithubPullRequestRefresher> = OnceLock::new();
        REFRESHER.get_or_init(|| Self::new(Utc::now))
    }

    fn now(&self) -> DateTime<Utc> {
        (self.clock)()
    }

    #[cfg(test)]
    pub(crate) fn tick(
        &self,
        workspace: &Workspace,
        foreground: Option<&str>,
        github: &GithubConnector,
    ) -> Result<bool, Error> {
        self.tick_with_progress(workspace, foreground, github, &|| {})
    }

    pub(super) fn tick_with_progress(
        &self,
        workspace: &Workspace,
        foreground: Option<&str>,
        github: &GithubConnector,
        on_progress: &dyn Fn(),
    ) -> Result<bool, Error> {
        let groups = scheduled_links(workspace, foreground)?;
        if groups.is_empty() && foreground.is_none() {
            return Ok(false);
        }
        let workspace_id = embedded_attachments::workspace_id(&workspace.connection)?;
        let cache_path = cache::path(&workspace.connection)?;
        self.tick_snapshot(
            groups,
            workspace_id,
            cache_path,
            foreground,
            github,
            on_progress,
            &|| cache::open(&workspace.connection),
        )
    }

    fn tick_detached<W>(
        &self,
        open: &impl Fn() -> Result<W, Error>,
        foreground: Option<&str>,
        github: &GithubConnector,
        on_progress: &dyn Fn(),
    ) -> Result<bool, Error>
    where
        W: Borrow<Workspace>,
    {
        // Phase 1: brief Workspace read of scheduled links, workspace ID, and sidecar path.
        let Some((groups, workspace_id, cache_path)) = ({
            let guard = open()?;
            let workspace = guard.borrow();
            let groups = scheduled_links(workspace, foreground)?;
            if groups.is_empty() && foreground.is_none() {
                None
            } else {
                let workspace_id = embedded_attachments::workspace_id(&workspace.connection)?;
                let cache_path = cache::path(&workspace.connection)?;
                Some((groups, workspace_id, cache_path))
            }
        }) else {
            return Ok(false);
        };
        // Phase 2: WorkspaceGuard is dropped; run `gh`/HTTPS + sidecar PR cache SQLite with
        // zero main-workspace pool hold.
        self.tick_snapshot(
            groups,
            workspace_id,
            cache_path.clone(),
            foreground,
            github,
            on_progress,
            &|| open_cache_detached(&cache_path, open),
        )
    }

    // Passes the pre-fetched snapshot, cache handle factory, and progress hook across the detached refresh path.
    #[allow(clippy::too_many_arguments)]
    fn tick_snapshot(
        &self,
        groups: Candidates,
        workspace_id: String,
        cache_path: PathBuf,
        foreground: Option<&str>,
        github: &GithubConnector,
        on_progress: &dyn Fn(),
        open_cache: &dyn Fn() -> Result<rusqlite::Connection, Error>,
    ) -> Result<bool, Error> {
        let has_credential_groups = !groups.is_empty();
        if !has_credential_groups && foreground.is_none() {
            return Ok(false);
        }
        let now = self.now();
        let idle_signature = foreground.is_none().then(|| groups.clone());
        let mut changed = false;
        let mut selected = SelectedCredentials::new();
        struct ResolvedGroup {
            login: Option<String>,
            candidates: BTreeMap<GithubPullRequest, bool>,
            credential: Option<(GithubConnector, Fingerprint)>,
        }
        let resolved: Vec<ResolvedGroup> = if groups.len() <= 1 {
            groups
                .into_iter()
                .map(|(login, candidates)| {
                    let credential = github.pull_request_credential(login.as_deref()).ok();
                    ResolvedGroup {
                        login,
                        candidates,
                        credential,
                    }
                })
                .collect()
        } else {
            const MAX_WORKERS: usize = 4;
            let entries: Vec<(Option<String>, BTreeMap<GithubPullRequest, bool>)> =
                groups.into_iter().collect();
            let total = entries.len();
            let workers = total.min(MAX_WORKERS);
            let queue = Mutex::new(entries.into_iter().enumerate());
            let slots: Vec<Mutex<Option<ResolvedGroup>>> =
                (0..total).map(|_| Mutex::new(None)).collect();
            let run_worker = || {
                loop {
                    let next = queue.lock().unwrap_or_else(PoisonError::into_inner).next();
                    let Some((index, (login, candidates))) = next else {
                        break;
                    };
                    let credential = github.pull_request_credential(login.as_deref()).ok();
                    *slots[index].lock().unwrap_or_else(PoisonError::into_inner) =
                        Some(ResolvedGroup {
                            login,
                            candidates,
                            credential,
                        });
                }
            };
            std::thread::scope(|scope| {
                let mut handles = Vec::with_capacity(workers.saturating_sub(1));
                for _ in 1..workers {
                    handles.push(scope.spawn(run_worker));
                }
                run_worker();
                for handle in handles {
                    let _ = handle.join();
                }
            });
            slots
                .into_iter()
                .filter_map(|slot| slot.into_inner().unwrap_or_else(PoisonError::into_inner))
                .collect()
        };

        // Only short-circuit sidecar SQLite reads after verifying current credentials,
        // sidecar file metadata, and the bounded idle TTL.
        if let Some(signature) = &idle_signature {
            let mut current_selected = SelectedCredentials::new();
            let mut resolved_all = true;
            for group in &resolved {
                if let Some((_, fingerprint)) = &group.credential {
                    current_selected.insert(group.login.clone(), *fingerprint);
                } else {
                    resolved_all = false;
                    break;
                }
            }
            if resolved_all {
                let max_idle_age = TimeDelta::from_std(MAX_IDLE_SCHEDULE_AGE)
                    .unwrap_or_else(|_| TimeDelta::seconds(30));
                let expected_stamp = {
                    let controls = self.controls.lock().unwrap_or_else(PoisonError::into_inner);
                    controls
                        .presented
                        .get(&workspace_id)
                        .and_then(|presented| presented.idle_schedule.as_ref())
                        .filter(|idle| {
                            idle.signature == *signature
                                && idle.selected == current_selected
                                && now >= idle.observed_at
                                && now.signed_duration_since(idle.observed_at) < max_idle_age
                                && idle.earliest_next_due_at.is_none_or(|due| now < due)
                                && github.pull_request_shared_retry_until().is_none()
                                && current_selected.values().all(|fingerprint| {
                                    github.pull_request_retry_until(Some(fingerprint)).is_none()
                                })
                        })
                        .map(|idle| idle.sidecar_stamp.clone())
                };
                if expected_stamp.is_some_and(|expected| expected == sidecar_stamp(&cache_path)) {
                    return Ok(false);
                }
            }
        }

        struct PinRefreshJob {
            login: Option<String>,
            scoped: GithubConnector,
            watches: Vec<(GithubPullRequest, CachedWatch)>,
        }
        let mut main_cache: Option<rusqlite::Connection> = None;
        let mut fingerprint_groups: Vec<(Fingerprint, Vec<PinRefreshJob>)> = Vec::new();
        let mut fingerprint_index: HashMap<Fingerprint, usize> = HashMap::new();
        let mut all_credentials_resolved = true;
        let mut earliest_next_due_at: Option<DateTime<Utc>> = None;
        for group in resolved {
            let Some((scoped, fingerprint)) = group.credential else {
                all_credentials_resolved = false;
                continue;
            };
            selected.insert(group.login.clone(), fingerprint);
            if group.candidates.is_empty() {
                continue;
            }
            let cache_conn = match &main_cache {
                Some(conn) => conn,
                None => main_cache.insert(open_cache()?),
            };
            let pin = group.login.as_deref();
            let account = cache::AccountRef::new(cache_conn, &workspace_id, fingerprint);
            let mut cached_by_key = account.get_many(group.candidates.keys(), pin)?;
            let mut due = Vec::new();
            for (key, foreground) in group.candidates {
                let cached = cached_by_key.remove(&key).unwrap_or_default();
                if self.is_due(&cached, foreground, now) {
                    due.push((!foreground, key, cached));
                } else if let Some(next_due) = self.next_due_at(&cached, foreground, now) {
                    earliest_next_due_at = Some(match earliest_next_due_at {
                        Some(existing) => existing.min(next_due),
                        None => next_due,
                    });
                }
            }
            if due.is_empty() {
                continue;
            }
            due.sort_by_key(|(ordinary, _, cached)| (*ordinary, cached.attempted_at));
            let watches = due
                .into_iter()
                .map(|(_, key, cached)| (key, cached))
                .collect::<Vec<_>>();
            let job = PinRefreshJob {
                login: group.login,
                scoped: self.with_budget(scoped, fingerprint),
                watches,
            };
            if let Some(&slot) = fingerprint_index.get(&fingerprint) {
                fingerprint_groups[slot].1.push(job);
            } else {
                let slot = fingerprint_groups.len();
                fingerprint_index.insert(fingerprint, slot);
                fingerprint_groups.push((fingerprint, vec![job]));
            }
        }
        let any_due = !fingerprint_groups.is_empty();

        if fingerprint_groups.len() == 1 {
            if let (Some(cache_conn), Some((fingerprint, jobs))) =
                (&main_cache, fingerprint_groups.into_iter().next())
            {
                for mut job in jobs {
                    let gate = self.credential_gate(fingerprint);
                    let _guard = match gate.try_lock() {
                        Ok(guard) => guard,
                        Err(TryLockError::Poisoned(error)) => error.into_inner(),
                        Err(TryLockError::WouldBlock) => continue,
                    };
                    let scope = Scope {
                        cache: cache::AccountRef::new(cache_conn, &workspace_id, fingerprint),
                        github: &job.scoped,
                        fingerprint,
                        pin: job.login.as_deref(),
                        on_progress,
                    };
                    changed |=
                        self.refresh_watches(&scope, &mut job.watches, Trigger::Scheduled, |_| {
                            true
                        })?;
                }
            }
        } else if fingerprint_groups.len() > 1 {
            const MAX_WORKERS: usize = 4;
            type GroupResultSlot = Mutex<Option<Result<bool, Error>>>;
            drop(main_cache);
            let total = fingerprint_groups.len();
            let workers = total.min(MAX_WORKERS);
            let queue = Mutex::new(fingerprint_groups.into_iter().enumerate());
            let results: Vec<GroupResultSlot> = (0..total).map(|_| Mutex::new(None)).collect();
            let (progress_tx, progress_rx) = std::sync::mpsc::channel::<()>();
            std::thread::scope(|scope| {
                let mut handles = Vec::with_capacity(workers);
                for _ in 0..workers {
                    let progress_tx = progress_tx.clone();
                    let queue = &queue;
                    let results = &results;
                    let cache_path = &cache_path;
                    let workspace_id = &workspace_id;
                    handles.push(scope.spawn(move || {
                        let mut worker_cache: Option<rusqlite::Connection> = None;
                        let notify_progress = || {
                            let _ = progress_tx.send(());
                        };
                        loop {
                            let next = queue.lock().unwrap_or_else(PoisonError::into_inner).next();
                            let Some((index, (fingerprint, jobs))) = next else {
                                break;
                            };
                            let outcome = (|| -> Result<bool, Error> {
                                let cache_conn = match &worker_cache {
                                    Some(conn) => conn,
                                    None => worker_cache
                                        .insert(cache::open_initialized_path(cache_path)?),
                                };
                                let mut group_changed = false;
                                for mut job in jobs {
                                    let gate = self.credential_gate(fingerprint);
                                    let _guard = match gate.try_lock() {
                                        Ok(guard) => guard,
                                        Err(TryLockError::Poisoned(error)) => error.into_inner(),
                                        Err(TryLockError::WouldBlock) => continue,
                                    };
                                    let pin_scope = Scope {
                                        cache: cache::AccountRef::new(
                                            cache_conn,
                                            workspace_id,
                                            fingerprint,
                                        ),
                                        github: &job.scoped,
                                        fingerprint,
                                        pin: job.login.as_deref(),
                                        on_progress: &notify_progress,
                                    };
                                    group_changed |= self.refresh_watches(
                                        &pin_scope,
                                        &mut job.watches,
                                        Trigger::Scheduled,
                                        |_| true,
                                    )?;
                                }
                                Ok(group_changed)
                            })();
                            *results[index]
                                .lock()
                                .unwrap_or_else(PoisonError::into_inner) = Some(outcome);
                        }
                    }));
                }
                drop(progress_tx);
                while progress_rx.recv().is_ok() {
                    on_progress();
                }
                for handle in handles {
                    if handle.join().is_err() {
                        return Err(Error::Source(SourceError::Protocol(
                            "A pull request refresh worker stopped unexpectedly.".into(),
                        )));
                    }
                }
                Ok::<_, Error>(())
            })?;
            for slot in results {
                if let Some(outcome) = slot.into_inner().unwrap_or_else(PoisonError::into_inner) {
                    changed |= outcome?;
                }
            }
        }
        let current_sidecar_stamp =
            (foreground.is_none() && all_credentials_resolved && !any_due && !changed)
                .then(|| sidecar_stamp(&cache_path));
        // Compare the deadlines themselves so the same pause only wakes Evidence once.
        let mut controls = self.controls.lock().unwrap_or_else(PoisonError::into_inner);
        let shared_retry_until = github.pull_request_shared_retry_until();
        let credential_retry_until = selected
            .values()
            .filter_map(|fingerprint| {
                let until = github.pull_request_retry_until(Some(fingerprint))?;
                (Some(until) > shared_retry_until).then_some((*fingerprint, until))
            })
            .collect();
        let presented = controls.presented.entry(workspace_id).or_default();
        let credential_changed = if has_credential_groups {
            let changed = presented
                .selected
                .as_ref()
                .is_some_and(|last| *last != selected);
            presented.selected = Some(selected);
            changed
        } else {
            false
        };
        let pause_changed = presented.shared_retry_until != shared_retry_until
            || presented.credential_retry_until != credential_retry_until;
        presented.shared_retry_until = shared_retry_until;
        presented.credential_retry_until = credential_retry_until;
        if foreground.is_none()
            && all_credentials_resolved
            && !any_due
            && !changed
            && !credential_changed
            && !pause_changed
            && shared_retry_until.is_none()
            && presented.credential_retry_until.is_empty()
            && let Some(signature) = idle_signature
            && let Some(selected) = presented.selected.clone()
            && let Some(sidecar_stamp) = current_sidecar_stamp
        {
            presented.idle_schedule = Some(IdleSchedule {
                signature,
                selected,
                sidecar_stamp,
                observed_at: now,
                earliest_next_due_at,
            });
        } else {
            presented.idle_schedule = None;
        }
        Ok(changed || credential_changed || pause_changed)
    }

    // Credential scopes preserve access when two tokens carry different repository
    // permissions. The owner verifies the token with GitHub before reading the PR.
    fn credential_gate(&self, fingerprint: Fingerprint) -> Arc<Mutex<()>> {
        let mut controls = self.controls.lock().unwrap_or_else(PoisonError::into_inner);
        let gates = &mut controls.gates;
        gates.retain(|_, gate| gate.strong_count() > 0);
        if let Some(gate) = gates.get(&fingerprint).and_then(Weak::upgrade) {
            return gate;
        }
        let gate = Arc::new(Mutex::new(()));
        gates.insert(fingerprint, Arc::downgrade(&gate));
        gate
    }

    fn is_due(&self, cached: &CachedWatch, foreground: bool, now: DateTime<Utc>) -> bool {
        let observation = cached.observation.as_ref();
        if observation.is_some_and(|observed| {
            matches!(
                observed.state,
                GithubPullRequestState::Merged | GithubPullRequestState::Closed
            )
        }) {
            return false;
        }
        if let Some(retry) = retry_at(cached.problem.as_ref()) {
            return now >= retry;
        }
        let checks_active = observation
            .and_then(|observed| observed.checks.as_ref())
            .is_some_and(|checks| {
                checks.status.is_active()
                    || checks
                        .items
                        .iter()
                        .any(|check| check.state.status().is_active())
            });
        let interval = if foreground && checks_active {
            FOREGROUND_INTERVAL
        } else {
            PULL_REQUEST_BACKGROUND_INTERVAL
        };
        cached.attempted_at.is_none_or(|attempted| {
            let checked = observation
                .filter(|_| cached.problem.is_none())
                .map_or(attempted, |observed| observed.last_checked_at);
            // A read during a rollback can precede startup on the wall clock.
            let before_startup = now >= self.started_at
                && attempted.timestamp_micros() < self.started_at.timestamp_micros();
            before_startup || checked > now || attempted > now || now - checked >= interval
        })
    }

    fn next_due_at(
        &self,
        cached: &CachedWatch,
        foreground: bool,
        now: DateTime<Utc>,
    ) -> Option<DateTime<Utc>> {
        let observation = cached.observation.as_ref();
        if observation.is_some_and(|observed| {
            matches!(
                observed.state,
                GithubPullRequestState::Merged | GithubPullRequestState::Closed
            )
        }) {
            return None;
        }
        if let Some(retry) = retry_at(cached.problem.as_ref()) {
            return Some(retry);
        }
        let attempted = cached.attempted_at?;
        let checks_active = observation
            .and_then(|observed| observed.checks.as_ref())
            .is_some_and(|checks| {
                checks.status.is_active()
                    || checks
                        .items
                        .iter()
                        .any(|check| check.state.status().is_active())
            });
        let interval = if foreground && checks_active {
            FOREGROUND_INTERVAL
        } else {
            PULL_REQUEST_BACKGROUND_INTERVAL
        };
        let checked = observation
            .filter(|_| cached.problem.is_none())
            .map_or(attempted, |observed| observed.last_checked_at);
        let mut due = checked + interval;
        if now < self.started_at
            && attempted.timestamp_micros() < self.started_at.timestamp_micros()
        {
            due = due.min(self.started_at);
        }
        Some(due)
    }

    fn has_budget(&self, fingerprint: Fingerprint, requests: u32) -> bool {
        let budgets = self.budgets.lock().unwrap_or_else(PoisonError::into_inner);
        let now = (self.budget_clock)();
        budgets
            .get(&fingerprint)
            .is_none_or(|next| *next <= now + REQUEST_SPACING * (BURST - requests))
    }

    fn with_budget(&self, github: GithubConnector, fingerprint: Fingerprint) -> GithubConnector {
        let clock = Arc::clone(&self.budget_clock);
        let budgets = Arc::clone(&self.budgets);
        github.with_pull_request_budget(move |stop| {
            let wait = {
                let mut budgets = budgets.lock().unwrap_or_else(PoisonError::into_inner);
                let now = clock();
                budgets.retain(|_, next| *next > now);
                let next = budgets.entry(fingerprint).or_insert(now);
                let wait = next
                    .saturating_duration_since(now)
                    .saturating_sub(REQUEST_SPACING * (BURST - 1));
                if wait >= stop.saturating_duration_since(Instant::now()) {
                    return Err(SourceError::Unavailable(
                        "The pull request request budget did not free up in time.".into(),
                    ));
                }
                *next += REQUEST_SPACING;
                wait
            };
            if !wait.is_zero() {
                std::thread::sleep(wait);
            }
            Ok(())
        })
    }
}

fn retry_at(problem: Option<&GithubPullRequestProblem>) -> Option<DateTime<Utc>> {
    match problem {
        Some(GithubPullRequestProblem::RateLimited { retry_at }) => *retry_at,
        _ => None,
    }
}

type Candidates = BTreeMap<Option<String>, BTreeMap<GithubPullRequest, bool>>;

fn scheduled_links(workspace: &Workspace, foreground: Option<&str>) -> Result<Candidates, Error> {
    workspace.read(|_| {
        let mut statement = workspace.connection.prepare_cached(
            "SELECT e.value, login.login, t.reference, t.status IN (?2, ?3, ?4)
               FROM evidence e JOIN tickets t ON t.id = e.ticket_id
               LEFT JOIN github_project_logins login ON login.project_id = t.project_id AND login.host = ?1
              WHERE e.kind = 'pull_request' AND t.trashed = 0
                AND (t.status IN (?2, ?3, ?4) OR t.reference = ?5)",
        )?;
        let mut rows = statement.query(params![
            PULL_REQUEST_HOST,
            Status::Todo.to_string(),
            Status::InProgress.to_string(),
            Status::InReview.to_string(),
            foreground,
        ])?;
        let mut groups = Candidates::new();
        while let Some(row) = rows.next()? {
            let value: String = row.get(0)?;
            let Some(key) = GithubPullRequest::from_url(&value) else {
                continue;
            };
            let pin: Option<String> = row.get(1)?;
            let reference: String = row.get(2)?;
            let visible = foreground == Some(reference.as_str());
            let eligible: bool = row.get(3)?;
            let candidates = groups.entry(pin).or_default();
            // A visible ticket still needs local account checks when its PRs
            // refresh only on open or on demand.
            if eligible {
                candidates
                    .entry(key)
                    .and_modify(|present| *present |= visible)
                    .or_insert(visible);
            }
        }
        Ok(groups)
    })
}

impl GithubPullRequestRefresher {
    #[cfg(test)]
    pub(crate) fn with_ticket_cache_read(
        mut self,
        callback: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        self.on_ticket_cache_read = Some(Box::new(callback));
        self
    }

    #[cfg(test)]
    pub(crate) fn read_ticket(
        &self,
        workspace: &Workspace,
        reference: &str,
        read: GithubPullRequestRead,
        github: &GithubConnector,
    ) -> Result<Vec<GithubPullRequestWatch>, Error> {
        self.read_ticket_with_progress(workspace, reference, read, github, &|| {})
    }

    fn read_ticket_detached<W>(
        &self,
        open: &impl Fn() -> Result<W, Error>,
        reference: &str,
        read: GithubPullRequestRead,
        github: &GithubConnector,
        on_progress: &dyn Fn(),
    ) -> Result<Vec<GithubPullRequestWatch>, Error>
    where
        W: Borrow<Workspace>,
    {
        // Phase 1: brief Workspace read of ticket PR scope, workspace ID, and sidecar path.
        let (ticket, workspace_id, cache_path) = {
            let guard = open()?;
            let workspace = guard.borrow();
            let ticket = workspace.read(|_| {
                let ticket_id = relationships::id(&workspace.connection, reference)?;
                workspace.ticket_pull_request_scope(&ticket_id, 0, usize::MAX)
            })?;
            if ticket.keys.is_empty() {
                return Ok(Vec::new());
            }
            let workspace_id = embedded_attachments::workspace_id(&workspace.connection)?;
            let cache_path = cache::path(&workspace.connection)?;
            (ticket, workspace_id, cache_path)
        };
        // Phase 2: WorkspaceGuard is dropped while resolving `gh` credentials and hitting GitHub.
        let super::TicketPullRequestScope {
            ticket_id,
            pin,
            keys,
        } = ticket;
        if matches!(read, GithubPullRequestRead::Cached) {
            let (_, fingerprint) = match github.pull_request_credential(pin.as_deref()) {
                Ok(credential) => credential,
                Err(error) => {
                    return Ok(with_problem(
                        keys,
                        pin.as_deref(),
                        account_problem(&error, pin.as_deref(), self.now()),
                    ));
                }
            };
            let account = open_existing_cache_path(&cache_path)?
                .map(|connection| cache::Account::new(connection, workspace_id, fingerprint));
            let watches = match account {
                Some(account) => account.read(&keys, pin.as_deref(), self.now())?,
                None => keys.iter().map(|_| CachedWatch::default()).collect(),
            };
            return present_watches_detached(
                open,
                &ticket_id,
                pin.as_deref(),
                github,
                fingerprint,
                self.clock.as_ref(),
                keys.into_iter().zip(watches),
            );
        }
        let started = self.now();
        let pin_ref = pin.as_deref();
        let (scoped, fingerprint) = match github.pull_request_credential(pin_ref) {
            Ok(credential) => credential,
            Err(error) => {
                return Ok(with_problem(
                    keys,
                    pin_ref,
                    account_problem(&error, pin_ref, started),
                ));
            }
        };
        let scoped = self.with_budget(scoped, fingerprint);
        let cache = open_cache_detached(&cache_path, open)?;
        if let Some(presented) = self
            .controls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .presented
            .get_mut(&workspace_id)
        {
            presented.idle_schedule = None;
        }
        let scope = Scope {
            cache: cache::AccountRef::new(&cache, &workspace_id, fingerprint),
            github: &scoped,
            fingerprint,
            pin: pin_ref,
            on_progress,
        };
        let mut cached_by_key = scope.cache.get_many(&keys, pin_ref)?;
        let mut watches = keys
            .into_iter()
            .map(|key| {
                let cached = cached_by_key.remove(&key).unwrap_or_default();
                (key, cached)
            })
            .collect::<Vec<_>>();

        let needs_check = |cached: &CachedWatch| match read {
            GithubPullRequestRead::Cached => false,
            GithubPullRequestRead::IfStale => !cached.is_recent(started),
            GithubPullRequestRead::Refresh => true,
        };
        let refreshed = watches.iter().any(|(_, cached)| needs_check(cached));
        if refreshed {
            #[cfg(test)]
            if let Some(on_ticket_cache_read) = &self.on_ticket_cache_read {
                on_ticket_cache_read();
            }
            let gate = self.credential_gate(fingerprint);
            let _guard = gate.lock().unwrap_or_else(PoisonError::into_inner);
            self.refresh_watches(&scope, &mut watches, Trigger::Ticket, needs_check)?;
            scope.cache.reconcile_revocation(&mut watches, pin_ref)?;
        } else {
            scope.cache.reload(&mut watches, pin_ref, started)?;
        }

        // Phase 3: brief Workspace re-open to verify the project's pinned login did not move.
        present_watches_detached(
            open,
            &ticket_id,
            pin_ref,
            github,
            fingerprint,
            self.clock.as_ref(),
            watches,
        )
    }

    pub(super) fn read_ticket_with_progress(
        &self,
        workspace: &Workspace,
        reference: &str,
        read: GithubPullRequestRead,
        github: &GithubConnector,
        on_progress: &dyn Fn(),
    ) -> Result<Vec<GithubPullRequestWatch>, Error> {
        let ticket = workspace.read(|_| {
            let ticket_id = relationships::id(&workspace.connection, reference)?;
            workspace.ticket_pull_request_scope(&ticket_id, 0, usize::MAX)
        })?;
        if matches!(read, GithubPullRequestRead::Cached) {
            return workspace.cached_pull_requests(ticket, github, self.clock.as_ref());
        }
        let started = self.now();
        let super::TicketPullRequestScope {
            ticket_id,
            pin,
            keys,
        } = ticket;
        if keys.is_empty() {
            return Ok(Vec::new());
        }

        let pin = pin.as_deref();
        let (scoped, fingerprint) = match github.pull_request_credential(pin) {
            Ok(credential) => credential,
            Err(error) => {
                return Ok(with_problem(
                    keys,
                    pin,
                    account_problem(&error, pin, started),
                ));
            }
        };
        let scoped = self.with_budget(scoped, fingerprint);
        let cache = cache::open(&workspace.connection)?;
        let workspace_id = embedded_attachments::workspace_id(&workspace.connection)?;
        if let Some(presented) = self
            .controls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .presented
            .get_mut(&workspace_id)
        {
            presented.idle_schedule = None;
        }
        let scope = Scope {
            cache: cache::AccountRef::new(&cache, &workspace_id, fingerprint),
            github: &scoped,
            fingerprint,
            pin,
            on_progress,
        };
        let mut cached_by_key = scope.cache.get_many(&keys, pin)?;
        let mut watches = keys
            .into_iter()
            .map(|key| {
                let cached = cached_by_key.remove(&key).unwrap_or_default();
                (key, cached)
            })
            .collect::<Vec<_>>();

        let needs_check = |cached: &CachedWatch| match read {
            GithubPullRequestRead::Cached => false,
            GithubPullRequestRead::IfStale => !cached.is_recent(started),
            GithubPullRequestRead::Refresh => true,
        };
        let refreshed = watches.iter().any(|(_, cached)| needs_check(cached));
        if refreshed {
            #[cfg(test)]
            if let Some(on_ticket_cache_read) = &self.on_ticket_cache_read {
                on_ticket_cache_read();
            }
            let gate = self.credential_gate(fingerprint);
            let _guard = gate.lock().unwrap_or_else(PoisonError::into_inner);
            self.refresh_watches(&scope, &mut watches, Trigger::Ticket, needs_check)?;
            scope.cache.reconcile_revocation(&mut watches, pin)?;
        } else {
            scope.cache.reload(&mut watches, pin, started)?;
        }

        workspace.present_pull_request_watches(
            &ticket_id,
            pin,
            github,
            fingerprint,
            self.clock.as_ref(),
            watches,
        )
    }

    fn refresh_watches(
        &self,
        scope: &Scope<'_>,
        watches: &mut [(GithubPullRequest, CachedWatch)],
        trigger: Trigger,
        needs_check: impl Fn(&CachedWatch) -> bool,
    ) -> Result<bool, Error> {
        let started = self.now();
        let plan = scope.cache.plan_attempt()?;
        let state = scope.cache.credential_state()?;
        let mut hold = state.retry_at.filter(|retry| *retry > started);
        let mut latest_by_key = scope
            .cache
            .get_many(watches.iter().map(|(key, _)| key), scope.pin)?;
        let mut needed = Vec::new();
        for (index, (key, cached)) in watches.iter_mut().enumerate() {
            let latest = latest_by_key.remove(key).unwrap_or_default();
            // A request queued while this PR was being read shares the completed
            // attempt, even when it asked for a manual refresh.
            if cached.attempt_order == latest.attempt_order
                && cached.awaiting_check_pages == latest.awaiting_check_pages
                && needs_check(&latest)
            {
                needed.push(index);
                if let Some(retry) =
                    retry_at(latest.problem.as_ref()).filter(|retry| *retry > started)
                {
                    hold = hold.max(Some(retry));
                }
            }
            *cached = latest;
        }
        if needed.is_empty() {
            return Ok(false);
        }
        if state.revoked_at.is_some_and(|revoked| {
            (TimeDelta::zero()..PULL_REQUEST_BACKGROUND_INTERVAL).contains(&(started - revoked))
        }) && matches!(trigger, Trigger::Scheduled)
        {
            return Ok(false);
        }
        let held_problem = hold
            .map(|retry| GithubPullRequestProblem::RateLimited {
                retry_at: Some(retry),
            })
            .or_else(|| state.hold(started));
        if let Some(problem) = held_problem {
            if state.revoked_at.is_some() {
                for (_, cached) in watches {
                    cached.problem = Some(sign_in_problem(scope.pin));
                }
                return Ok(false);
            }
            if let Some(retry) = retry_at(Some(&problem)) {
                for index in needed {
                    apply_rate_limit(&mut watches[index].1.problem, retry);
                }
            } else {
                for index in needed {
                    watches[index]
                        .1
                        .problem
                        .get_or_insert_with(|| problem.clone());
                }
            }
            return Ok(false);
        }

        // A scheduled check needs both verification and a PR read. Wait for
        // enough budget for both and for the selected credential's effective pause to end.
        if matches!(trigger, Trigger::Scheduled)
            && (scope
                .github
                .pull_request_retry_until(Some(&scope.fingerprint))
                .is_some()
                || !self.has_budget(scope.fingerprint, 2))
        {
            return Ok(false);
        }
        let attempt = scope.cache.reserve_attempt(started)?;
        plan.commit()?;
        // Present in-memory pauses from the transport alongside the latest watch state.
        let account = match scope.github.verify_pull_request_account(scope.pin) {
            Ok(account) => account,
            Err(RequestError::SharedRateLimit(_) | RequestError::LocalPrimaryRateLimit { .. }) => {
                scope.cache.reload(watches, scope.pin, self.now())?;
                return Ok(false);
            }
            Err(error) => {
                let error = error.into_credential_error();
                let now = self.now();
                let problem = account_problem(&error, scope.pin, now);
                if hides_observation(&problem) {
                    return scope.revoke(watches, attempt, now);
                }
                let retry = retry_at(Some(&problem));
                let changed = scope.cache.remember_hold(
                    retry,
                    retry.is_none().then_some(now + VERIFICATION_RETRY_INTERVAL),
                )?;
                // Present the hold alongside any access result saved during verification.
                scope.cache.reload(watches, scope.pin, now)?;
                return Ok(changed);
            }
        };

        let mut changed = scope.cache.remember_verification(attempt)?;
        if scope.cache.reconcile_revocation(watches, scope.pin)? {
            return Ok(changed);
        }

        // Compare both the pin and the verified account. The credential namespace
        // still guards repository permissions even if two tokens belong to one user.
        for (_, cached) in watches.iter_mut() {
            if cached.account_id != account.account_id {
                *cached = CachedWatch::default();
            }
        }
        let mut rate_limit = None;
        for index in needed {
            let (key, cached) = &mut watches[index];
            if let Some(retry) = rate_limit {
                // Another process may have completed a read since this attempt began.
                let latest = scope.cache.get(key, scope.pin)?;
                *cached = if latest.account_id == account.account_id {
                    latest
                } else {
                    CachedWatch::default()
                };
                apply_rate_limit(&mut cached.problem, retry);
                continue;
            }
            if matches!(trigger, Trigger::Scheduled) && !self.has_budget(scope.fingerprint, 1) {
                break;
            }
            let staged = scope.github.read_pull_request(key);
            cached.login = Some(account.account.clone());
            cached.account_id = account.account_id.clone();
            let result = match staged {
                Ok(mut staged) => {
                    if staged.needs_check_pages() && revision_changed(cached, &staged.observation) {
                        staged.observation.last_checked_at = self.now();
                        cached.observation = Some(staged.observation.clone());
                        cached.problem = None;
                        cached.awaiting_check_pages = true;
                        if !scope.cache.put(key, cached, attempt)? {
                            *cached = scope.cache.get(key, scope.pin)?;
                            continue;
                        }
                        changed = true;
                        (scope.on_progress)();
                    }
                    staged.complete(scope.github)
                }
                Err(error) => Err(error),
            };
            match result {
                Ok(mut observed) => {
                    observed.last_checked_at = self.now();
                    cached.observation = Some(observed);
                    cached.problem = None;
                }
                Err(
                    RequestError::SharedRateLimit(_) | RequestError::LocalPrimaryRateLimit { .. },
                ) => {
                    scope.cache.reload(watches, scope.pin, self.now())?;
                    for (_, cached) in watches.iter_mut() {
                        if cached.observation.is_some() && cached.account_id != account.account_id {
                            *cached = CachedWatch::default();
                        }
                    }
                    break;
                }
                Err(error) => {
                    let error = error.into_credential_error();
                    let problem = pull_request_problem(&error, scope.pin, self.now());
                    if matches!(
                        problem,
                        GithubPullRequestProblem::GithubSignIn
                            | GithubPullRequestProblem::ProjectLoginUnavailable
                    ) {
                        return Ok(scope.revoke(watches, attempt, self.now())? || changed);
                    }
                    if hides_observation(&problem) {
                        cached.observation = None;
                    }
                    match problem {
                        GithubPullRequestProblem::RateLimited {
                            retry_at: Some(retry),
                        } => {
                            // The watch readback below also announces the new hold.
                            scope.cache.remember_hold(Some(retry), None)?;
                            rate_limit = Some(retry);
                            apply_rate_limit(&mut cached.problem, retry);
                        }
                        GithubPullRequestProblem::RateLimited { retry_at: None }
                            if cached.problem.as_ref().is_some_and(hides_observation) => {}
                        problem => cached.problem = Some(problem),
                    }
                }
            }
            cached.awaiting_check_pages = false;
            scope.cache.put(key, cached, attempt)?;
            *cached = scope.cache.get(key, scope.pin)?;
            // The readback can publish a newer result written by another process.
            changed = true;
        }
        Ok(changed)
    }
}

fn revision_changed(cached: &CachedWatch, next: &super::GithubPullRequestObservation) -> bool {
    let previous = cached
        .observation
        .as_ref()
        .and_then(|observation| observation.checks.as_ref());
    let incoming = next.checks.as_ref();
    previous.map(|checks| (&checks.head_sha, &checks.revision))
        != incoming.map(|checks| (&checks.head_sha, &checks.revision))
}

fn open_existing_cache_path(path: &Path) -> Result<Option<rusqlite::Connection>, Error> {
    if !path.try_exists()? {
        return Ok(None);
    }
    let cache =
        rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    cache.busy_timeout(Duration::from_secs(5))?;
    let initialized: bool = cache.query_row(
        "SELECT COUNT(*) = 2
         FROM sqlite_schema WHERE type = 'table'
           AND name IN ('pull_request_observations', 'pull_request_revocations')",
        [],
        |row| row.get(0),
    )?;
    Ok(initialized.then_some(cache))
}

fn open_cache_detached<W>(
    cache_path: &Path,
    open: &impl Fn() -> Result<W, Error>,
) -> Result<rusqlite::Connection, Error>
where
    W: Borrow<Workspace>,
{
    if cache_path.try_exists()? {
        let conn = cache::open_initialized_path(cache_path)?;
        let initialized: bool = conn.query_row(
            "SELECT COUNT(*) = 2 AND EXISTS (
                 SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = 'pull_request_attempt_sequence'
             )
             FROM sqlite_schema WHERE type = 'table'
               AND name IN ('pull_request_observations', 'pull_request_revocations')",
            [],
            |row| row.get(0),
        )?;
        if initialized {
            return Ok(conn);
        }
    }
    let guard = open()?;
    cache::open(&guard.borrow().connection)
}

fn present_watches_detached<W>(
    open: &impl Fn() -> Result<W, Error>,
    ticket_id: &str,
    pin: Option<&str>,
    github: &GithubConnector,
    fingerprint: [u8; 32],
    clock: &dyn Fn() -> DateTime<Utc>,
    watches: impl IntoIterator<Item = (GithubPullRequest, CachedWatch)>,
) -> Result<Vec<GithubPullRequestWatch>, Error>
where
    W: Borrow<Workspace>,
{
    let still_selected = github.matches_pull_request_credential(pin, fingerprint);
    let current_pin = {
        let guard = open()?;
        let workspace = guard.borrow();
        workspace.read(|_| workspace.pull_request_login(ticket_id))?
    };
    if !still_selected || current_pin.as_deref() != pin {
        return Ok(with_problem(
            watches.into_iter().map(|(key, _)| key),
            current_pin.as_deref(),
            GithubPullRequestProblem::LoginChanged,
        ));
    }
    let retry = github
        .pull_request_retry_until(Some(&fingerprint))
        .and_then(|until| {
            let remaining = until.checked_duration_since(Instant::now())?;
            clock().checked_add_signed(TimeDelta::from_std(remaining).ok()?)
        });
    Ok(watches
        .into_iter()
        .map(|(key, cached)| {
            let mut watch = cached.present(key, pin);
            if let Some(retry) = retry {
                apply_rate_limit(&mut watch.problem, retry);
            }
            watch
        })
        .collect())
}

impl Workspace {
    /// Updates due observations on this device without holding the main Workspace
    /// connection across `gh` subprocesses or GitHub HTTPS requests.
    pub fn refresh_linked_pull_requests_detached<W>(
        open: impl Fn() -> Result<W, Error>,
        foreground: Option<&str>,
        on_progress: impl Fn(),
    ) -> Result<bool, Error>
    where
        W: Borrow<Self>,
    {
        GithubPullRequestRefresher::shared().tick_detached(
            &open,
            foreground,
            &GithubConnector::for_pull_requests(),
            &on_progress,
        )
    }

    /// Reads (and optionally refreshes) one ticket's linked pull requests without
    /// holding the main Workspace connection across `gh` subprocesses or HTTPS requests.
    pub fn linked_pull_requests_detached<W>(
        open: impl Fn() -> Result<W, Error>,
        reference: &str,
        read: GithubPullRequestRead,
        on_progress: impl Fn(),
    ) -> Result<Vec<GithubPullRequestWatch>, Error>
    where
        W: Borrow<Self>,
    {
        GithubPullRequestRefresher::shared().read_ticket_detached(
            &open,
            reference,
            read,
            &GithubConnector::for_pull_requests(),
            &on_progress,
        )
    }
}
