use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, Mutex, OnceLock, PoisonError, TryLockError, Weak},
    time::{Duration, Instant},
};

use chrono::{DateTime, TimeDelta, Utc};
use rusqlite::params;

use super::{
    CachedWatch, FOREGROUND_INTERVAL, GithubPullRequest, GithubPullRequestCheckState,
    GithubPullRequestCheckStatus, GithubPullRequestProblem, GithubPullRequestRead,
    GithubPullRequestState, GithubPullRequestWatch, PULL_REQUEST_BACKGROUND_INTERVAL,
    PULL_REQUEST_HOST, account_problem, cache, hides_observation, pull_request_problem,
    revoke_account, with_problem,
};
use crate::{
    Error, Status, Workspace, embedded_attachments, relationships, source::github::GithubConnector,
};

// Pace PR reads across tickets, while allowing a small burst when a ticket opens.
const REQUEST_SPACING: Duration = Duration::from_secs(3);
const BURST: u32 = 4;
const VERIFICATION_RETRY_INTERVAL: TimeDelta = TimeDelta::minutes(1);

type Fingerprint = [u8; 32];
type SelectedCredentials = BTreeMap<Option<String>, Fingerprint>;

#[derive(Default)]
struct Controls {
    gates: HashMap<Fingerprint, Weak<Mutex<()>>>,
    holds: HashMap<Fingerprint, DateTime<Utc>>,
    verification_holds: HashMap<Fingerprint, DateTime<Utc>>,
    revoked: HashMap<Fingerprint, DateTime<Utc>>,
    selected: HashMap<String, SelectedCredentials>,
    budgets: HashMap<String, Instant>,
}

struct Scope<'a> {
    cache: cache::Account,
    github: &'a GithubConnector,
    fingerprint: Fingerprint,
    pin: Option<&'a str>,
}

#[derive(Clone, Copy)]
enum Trigger {
    Scheduled,
    Ticket,
}

pub(crate) struct GithubPullRequestRefresher {
    clock: Box<dyn Fn() -> DateTime<Utc> + Send + Sync>,
    started_at: DateTime<Utc>,
    controls: Mutex<Controls>,
}

impl GithubPullRequestRefresher {
    pub(crate) fn new(clock: impl Fn() -> DateTime<Utc> + Send + Sync + 'static) -> Self {
        Self {
            started_at: clock(),
            clock: Box::new(clock),
            controls: Mutex::default(),
        }
    }

    pub(super) fn shared() -> &'static Self {
        static REFRESHER: OnceLock<GithubPullRequestRefresher> = OnceLock::new();
        REFRESHER.get_or_init(|| Self::new(Utc::now))
    }

    fn now(&self) -> DateTime<Utc> {
        (self.clock)()
    }

    pub(crate) fn tick(
        &self,
        workspace: &Workspace,
        foreground: Option<&str>,
        github: &GithubConnector,
    ) -> Result<bool, Error> {
        let groups = scheduled_links(workspace, foreground)?;
        if groups.is_empty() {
            return Ok(false);
        }
        let workspace_id = embedded_attachments::workspace_id(&workspace.connection)?;
        let now = self.now();
        let mut changed = false;
        let mut selected = SelectedCredentials::new();
        for (login, candidates) in groups {
            let pin = login.as_deref();
            let Ok((scoped, fingerprint)) = github.pull_request_credential(pin) else {
                continue;
            };
            selected.insert(login.clone(), fingerprint);
            if self
                .revoked_at(fingerprint)
                .is_some_and(|revoked| now - revoked < PULL_REQUEST_BACKGROUND_INTERVAL)
            {
                continue;
            }
            let scope = Scope {
                cache: cache::Account::new(
                    cache::open(&workspace.connection)?,
                    workspace_id.clone(),
                    fingerprint,
                ),
                github: &scoped,
                fingerprint,
                pin,
            };
            let mut due = Vec::new();
            for (key, foreground) in candidates {
                let cached = scope.cache.get(&key, pin)?;
                if self.is_due(&cached, foreground, now) {
                    due.push((!foreground, key, cached));
                }
            }
            if due.is_empty() {
                continue;
            }
            let gate = self.credential_gate(fingerprint);
            let _guard = match gate.try_lock() {
                Ok(guard) => guard,
                Err(TryLockError::Poisoned(error)) => error.into_inner(),
                Err(TryLockError::WouldBlock) => continue,
            };
            due.sort_by_key(|(ordinary, _, cached)| (*ordinary, cached.attempted_at));
            let mut watches = due
                .into_iter()
                .map(|(_, key, cached)| (key, cached))
                .collect::<Vec<_>>();
            changed |= self.refresh_watches(&scope, &mut watches, Trigger::Scheduled, |_| true)?;
        }
        // A signed-out or switched credential changes what a cache read can show.
        let mut controls = self.controls.lock().unwrap_or_else(PoisonError::into_inner);
        let previous = controls.selected.insert(workspace_id, selected.clone());
        Ok(changed || previous.is_some_and(|previous| previous != selected))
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
                matches!(
                    checks.status,
                    GithubPullRequestCheckStatus::Pending | GithubPullRequestCheckStatus::Running
                ) || checks.items.iter().any(|check| {
                    matches!(
                        check.state,
                        GithubPullRequestCheckState::Pending
                            | GithubPullRequestCheckState::Queued
                            | GithubPullRequestCheckState::Running
                            | GithubPullRequestCheckState::Waiting
                    )
                })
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
            attempted.timestamp_micros() < self.started_at.timestamp_micros()
                || now - checked >= interval
        })
    }

    fn hold(&self, fingerprint: Fingerprint, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        let mut controls = self.controls.lock().unwrap_or_else(PoisonError::into_inner);
        controls.holds.retain(|_, until| *until > now);
        controls.holds.get(&fingerprint).copied()
    }

    fn remember_hold(&self, fingerprint: Fingerprint, retry: DateTime<Utc>) {
        let mut controls = self.controls.lock().unwrap_or_else(PoisonError::into_inner);
        controls
            .holds
            .entry(fingerprint)
            .and_modify(|previous| *previous = (*previous).max(retry))
            .or_insert(retry);
    }

    fn verification_held(&self, fingerprint: Fingerprint, now: DateTime<Utc>) -> bool {
        let mut controls = self.controls.lock().unwrap_or_else(PoisonError::into_inner);
        controls.verification_holds.retain(|_, until| *until > now);
        controls.verification_holds.contains_key(&fingerprint)
    }

    fn revoked_at(&self, fingerprint: Fingerprint) -> Option<DateTime<Utc>> {
        let controls = self.controls.lock().unwrap_or_else(PoisonError::into_inner);
        controls.revoked.get(&fingerprint).copied()
    }

    fn revoke(
        &self,
        scope: &Scope<'_>,
        watches: &mut [(GithubPullRequest, CachedWatch)],
        problem: GithubPullRequestProblem,
        started: DateTime<Utc>,
    ) -> Result<bool, Error> {
        let changed = revoke_account(&scope.cache, watches, problem, started)?;
        let mut controls = self.controls.lock().unwrap_or_else(PoisonError::into_inner);
        let previous = controls.revoked.insert(scope.fingerprint, started);
        Ok(changed || previous.is_none())
    }

    fn admit(&self, account: &str, trigger: Trigger) -> bool {
        loop {
            let wait = {
                let mut controls = self.controls.lock().unwrap_or_else(PoisonError::into_inner);
                let now = Instant::now();
                controls.budgets.retain(|_, next_slot| *next_slot > now);
                let next_slot = controls.budgets.entry(account.to_owned()).or_insert(now);
                let available = next_slot
                    .checked_sub(REQUEST_SPACING * (BURST - 1))
                    .unwrap_or(now);
                if available <= now {
                    *next_slot = (*next_slot).max(now) + REQUEST_SPACING;
                    return true;
                }
                available - now
            };
            match trigger {
                Trigger::Scheduled => return false,
                Trigger::Ticket => std::thread::sleep(wait),
            }
        }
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
        let mut statement = workspace.connection.prepare(
            "SELECT e.value, login.login, t.reference
               FROM evidence e JOIN tickets t ON t.id = e.ticket_id
               LEFT JOIN github_project_logins login ON login.project_id = t.project_id AND login.host = ?1
              WHERE e.kind = 'pull_request' AND t.trashed = 0 AND t.status IN (?2, ?3, ?4)",
        )?;
        let mut rows = statement.query(params![
            PULL_REQUEST_HOST,
            Status::Todo.to_string(),
            Status::InProgress.to_string(),
            Status::InReview.to_string(),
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
            groups
                .entry(pin)
                .or_default()
                .entry(key)
                .and_modify(|present| *present |= visible)
                .or_insert(visible);
        }
        Ok(groups)
    })
}

impl GithubPullRequestRefresher {
    pub(crate) fn read_ticket(
        &self,
        workspace: &Workspace,
        reference: &str,
        read: GithubPullRequestRead,
        github: &GithubConnector,
    ) -> Result<Vec<GithubPullRequestWatch>, Error> {
        let (ticket_id, pin, keys) = workspace.read(|_| {
            let ticket_id = relationships::id(&workspace.connection, reference)?;
            let pin = workspace.pull_request_login(&ticket_id)?;
            let keys = workspace
                .linked_pull_request_evidence(&ticket_id)?
                .into_iter()
                .map(|link| link.key)
                .collect::<Vec<_>>();
            Ok((ticket_id, pin, keys))
        })?;
        if keys.is_empty() {
            return Ok(Vec::new());
        }

        let pin = pin.as_deref();
        let started = self.now();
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
        let cache = cache::open(&workspace.connection)?;
        let workspace_id = embedded_attachments::workspace_id(&workspace.connection)?;
        let scope = Scope {
            cache: cache::Account::new(cache, workspace_id, fingerprint),
            github: &scoped,
            fingerprint,
            pin,
        };
        let mut watches = keys
            .into_iter()
            .map(|key| {
                let cached = scope.cache.get(&key, pin)?;
                Ok((key, cached))
            })
            .collect::<Result<Vec<_>, Error>>()?;

        let needs_check = |cached: &CachedWatch| match read {
            GithubPullRequestRead::Cached => false,
            GithubPullRequestRead::IfStale => !cached.is_recent(started),
            GithubPullRequestRead::Refresh => true,
        };
        let refreshed = watches.iter().any(|(_, cached)| needs_check(cached));
        if refreshed {
            let gate = self.credential_gate(fingerprint);
            let _guard = gate.lock().unwrap_or_else(PoisonError::into_inner);
            self.refresh_watches(&scope, &mut watches, Trigger::Ticket, needs_check)?;
        }

        if matches!(read, GithubPullRequestRead::Cached) && self.revoked_at(fingerprint).is_some() {
            for (_, cached) in &mut watches {
                *cached = CachedWatch {
                    problem: Some(if pin.is_some() {
                        GithubPullRequestProblem::ProjectLoginUnavailable
                    } else {
                        GithubPullRequestProblem::GithubSignIn
                    }),
                    ..Default::default()
                };
            }
        }

        // A ticket can move Projects or the GitHub CLI can switch accounts
        // while HTTPS is in flight. Re-read the ticket's current selection
        // before returning anything read with the former credential.
        let still_selected = !refreshed
            || github
                .pull_request_credential(pin)
                .is_ok_and(|(_, current)| current == fingerprint);
        let current_pin = workspace.read(|_| workspace.pull_request_login(&ticket_id))?;
        if !still_selected || current_pin.as_deref() != pin {
            return Ok(with_problem(
                watches.into_iter().map(|(key, _)| key),
                current_pin.as_deref(),
                GithubPullRequestProblem::LoginChanged,
            ));
        }
        Ok(watches
            .into_iter()
            .map(|(key, cached)| cached.present(key, pin))
            .collect())
    }

    fn refresh_watches(
        &self,
        scope: &Scope<'_>,
        watches: &mut [(GithubPullRequest, CachedWatch)],
        trigger: Trigger,
        needs_check: impl Fn(&CachedWatch) -> bool,
    ) -> Result<bool, Error> {
        let started = self.now();
        let mut hold = self.hold(scope.fingerprint, started);
        let mut needed = Vec::new();
        for (index, (key, cached)) in watches.iter_mut().enumerate() {
            let latest = scope.cache.get(key, scope.pin)?;
            // A request queued while this PR was being read shares the completed
            // attempt, even when it asked for a manual refresh.
            if cached.attempted_at == latest.attempted_at && needs_check(&latest) {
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
        let held_problem = hold
            .map(|retry| GithubPullRequestProblem::RateLimited {
                retry_at: Some(retry),
            })
            .or_else(|| {
                self.verification_held(scope.fingerprint, started)
                    .then_some(GithubPullRequestProblem::GithubUnavailable)
            });
        if let Some(problem) = held_problem {
            let mut changed = false;
            for index in needed {
                let (key, cached) = &mut watches[index];
                if cached.problem.as_ref() != Some(&problem) {
                    changed |= save_problem(scope, key, cached, problem.clone(), started)?;
                }
            }
            return Ok(changed);
        }

        let account = match scope.github.verify_pull_request_account(scope.pin) {
            Ok(account) => account,
            Err(error) => {
                let now = self.now();
                let problem = account_problem(&error, scope.pin, now);
                if hides_observation(&problem) {
                    return self.revoke(scope, watches, problem, started);
                }
                if let Some(retry) = retry_at(Some(&problem)) {
                    self.remember_hold(scope.fingerprint, retry);
                } else {
                    // A cold cache cannot record an unverified attempt. Pause
                    // this credential locally so the next poll shares the failure.
                    self.controls
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .verification_holds
                        .insert(scope.fingerprint, now + VERIFICATION_RETRY_INTERVAL);
                }
                let mut changed = false;
                for index in needed {
                    let (key, cached) = &mut watches[index];
                    changed |= save_problem(scope, key, cached, problem.clone(), started)?;
                }
                return Ok(changed);
            }
        };

        self.controls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .revoked
            .remove(&scope.fingerprint);

        // Compare both the pin and the verified account. The credential namespace
        // still guards repository permissions even if two tokens belong to one user.
        for (_, cached) in watches.iter_mut() {
            if cached.account_id != account.account_id {
                *cached = CachedWatch::default();
            }
        }
        let budget_key = account.account_id.as_deref().unwrap_or(&account.account);
        let mut changed = false;
        let mut rate_limit: Option<GithubPullRequestProblem> = None;
        for index in needed {
            let (key, cached) = &mut watches[index];
            let result = match &rate_limit {
                Some(problem) => Err(problem.clone()),
                None if self.admit(budget_key, trigger) => scope
                    .github
                    .read_pull_request(key)
                    .map_err(|error| pull_request_problem(&error, scope.pin, self.now())),
                None => break,
            };
            cached.login = Some(account.account.clone());
            cached.account_id = account.account_id.clone();
            match result {
                Ok(mut observed) => {
                    observed.last_checked_at = self.now();
                    cached.observation = Some(observed);
                    cached.problem = None;
                }
                Err(
                    problem @ (GithubPullRequestProblem::GithubSignIn
                    | GithubPullRequestProblem::ProjectLoginUnavailable),
                ) => {
                    return Ok(self.revoke(scope, watches, problem, started)? || changed);
                }
                Err(problem) => {
                    if hides_observation(&problem) {
                        cached.observation = None;
                    }
                    if let Some(retry) = retry_at(Some(&problem)) {
                        self.remember_hold(scope.fingerprint, retry);
                        rate_limit = Some(problem.clone());
                    }
                    cached.problem = Some(problem);
                }
            }
            scope.cache.put(key, cached, started)?;
            *cached = scope.cache.get(key, scope.pin)?;
            changed = true;
        }
        Ok(changed)
    }
}

/// An unverified scope may report a problem; only verified observations are persisted.
fn save_problem(
    scope: &Scope<'_>,
    key: &GithubPullRequest,
    cached: &mut CachedWatch,
    problem: GithubPullRequestProblem,
    started: DateTime<Utc>,
) -> Result<bool, Error> {
    cached.problem = Some(problem);
    if cached.account_id.is_none() {
        return Ok(false);
    }
    scope.cache.put(key, cached, started)?;
    *cached = scope.cache.get(key, scope.pin)?;
    Ok(true)
}
