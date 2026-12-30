//! Scheduling and in-process coordination of source refreshes.
//!
//! The desktop (and only a process that chooses to) asks a [`RefreshCoordinator`]
//! to refresh on startup and periodically; there is no daemon. The coordinator
//! owns three rules and nothing about the network or the database:
//!
//! - **One refresh at a time per process.** A periodic tick that finds a refresh
//!   running is skipped; a manual refresh waits for it and then runs.
//! - **No tight retry loop.** A failed run doubles the wait up to a ceiling, and a
//!   rate limit waits up to the 1-hour hold ceiling (`MAX_RATE_LIMIT_SECS`). A
//!   successful full refresh clears any hold and resumes the normal interval.
//! - **A rate limit survives a restart.** The first tick of a process honors the
//!   hold persisted by earlier runs (including the CLI's).
//!
//! Time comes from a [`Clock`], so schedules are deterministic in tests.
//! Processes (desktop, CLI) are not coordinated here: the refresh write is
//! atomic, identity-unique and ignores observations older than what it holds.

use std::{
    borrow::BorrowMut,
    collections::{HashMap, HashSet},
    sync::{Arc, Condvar, Mutex, MutexGuard},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use super::{
    Engine, RefreshControl, RefreshOptions, RefreshReport, SourceError, SourceRefreshActivity,
    freshness::ScheduledConnection,
    refresh_activity::RefreshActivity,
    tracking::{RefreshReporting, RefreshRun},
};
use crate::{Error, Workspace};

/// A source of "now" since the Unix epoch.
pub trait Clock: Send + Sync {
    fn now_secs(&self) -> u64;

    /// Current time in milliseconds since the Unix epoch.
    fn now_millis(&self) -> u64 {
        self.now_secs().saturating_mul(1000)
    }

    /// Timestamp supplied to a refresh as `RefreshOptions::now` and `received_at`.
    /// Returns `None` to use the Workspace's atomic SQLite millisecond clock.
    fn refresh_timestamp(&self) -> Option<String> {
        timestamp_millis(self.now_millis())
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now_secs(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs())
    }

    fn now_millis(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| {
                u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
            })
    }

    fn refresh_timestamp(&self) -> Option<String> {
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RefreshPolicy {
    /// Wait between successful runs.
    pub interval_secs: u64,
    /// The longest wait after consecutive failures.
    pub max_backoff_secs: u64,
}

impl Default for RefreshPolicy {
    fn default() -> Self {
        Self {
            interval_secs: 300,
            max_backoff_secs: 3600,
        }
    }
}

impl RefreshPolicy {
    fn delay_after_run(self, failures: &mut u32, failed: bool, retry_after: u64) -> u64 {
        if !failed {
            *failures = 0;
            return self.interval_secs;
        }
        *failures = failures.saturating_add(1);
        self.interval_secs
            .saturating_mul(1_u64 << (*failures).min(20))
            .min(self.max_backoff_secs)
            .max(retry_after.min(super::freshness::MAX_RATE_LIMIT_SECS))
    }
}

/// Why a scheduled tick did not run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Skip {
    /// Another refresh is in progress.
    Running,
    /// The next run is not due yet.
    NotDue { in_secs: u64 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Run<T> {
    Ran(T),
    Skipped(Skip),
}

struct State {
    running: bool,
    next_due: u64,
    failures: u32,
    connections: HashMap<String, ConnectionSchedule>,
}

#[derive(Clone, Copy)]
struct ObservedHold {
    raw: u64,
    capped: u64,
}

struct ConnectionSchedule {
    next_due: u64,
    failures: u32,
    observed_hold: Option<ObservedHold>,
    // The newest local attempt or persisted full success this schedule reflects.
    seen_through_millis: Option<u64>,
}

impl ConnectionSchedule {
    fn observe_success(&mut self, last_success_millis: Option<u64>, interval_secs: u64) {
        if let Some(success) = last_success_millis
            && Some(success) > self.seen_through_millis
        {
            self.seen_through_millis = Some(success);
            self.failures = 0;
            self.next_due = success.div_ceil(1000).saturating_add(interval_secs);
        }
    }

    /// Caps any unpersisted hold beyond `MAX_RATE_LIMIT_SECS` on first sight so
    /// intermediate ticks do not slide the deadline forward.
    fn resolve_hold(&mut self, raw_hold: u64, cap: u64) -> u64 {
        match self.observed_hold {
            Some(observed) if observed.raw == raw_hold => observed.capped,
            _ if raw_hold <= cap => {
                self.observed_hold = None;
                raw_hold
            }
            _ => {
                self.observed_hold = Some(ObservedHold {
                    raw: raw_hold,
                    capped: cap,
                });
                cap
            }
        }
    }
}

pub struct RefreshCoordinator {
    clock: Arc<dyn Clock>,
    policy: RefreshPolicy,
    state: Mutex<State>,
    idle: Condvar,
    activity: RefreshActivity,
}

/// Marks the coordinator idle again even if the work panics.
struct Running<'a>(&'a RefreshCoordinator);

impl Drop for Running<'_> {
    fn drop(&mut self) {
        let mut state = self.0.lock();
        state.running = false;
        self.0.idle.notify_all();
    }
}

fn timestamp_millis(millis: u64) -> Option<String> {
    i64::try_from(millis)
        .ok()
        .and_then(chrono::DateTime::from_timestamp_millis)
        .map(|time| time.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
}

impl RefreshCoordinator {
    /// The first scheduled tick is due immediately (desktop startup).
    pub fn new(clock: Arc<dyn Clock>, policy: RefreshPolicy) -> Self {
        let next_due = clock.now_secs();
        Self {
            clock,
            policy,
            state: Mutex::new(State {
                running: false,
                next_due,
                failures: 0,
                connections: HashMap::new(),
            }),
            idle: Condvar::new(),
            activity: RefreshActivity::default(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn is_refreshing(&self) -> bool {
        self.lock().running
    }

    /// Observes the saved connections selected for the current full refresh.
    pub fn activity(&self) -> tokio::sync::watch::Receiver<SourceRefreshActivity> {
        self.activity.observe()
    }

    /// Runs `work` when nothing is running and the schedule says it is due.
    pub fn run_if_due(
        &self,
        work: impl FnOnce() -> Result<RefreshReport, Error>,
    ) -> Result<Run<RefreshReport>, Error> {
        {
            let mut state = self.lock();
            if state.running {
                return Ok(Run::Skipped(Skip::Running));
            }
            let now = self.clock.now_secs();
            if now < state.next_due {
                return Ok(Run::Skipped(Skip::NotDue {
                    in_secs: state.next_due - now,
                }));
            }
            state.running = true;
        }
        self.execute(work).map(Run::Ran)
    }

    /// Runs `work` now for an explicit request, after any running refresh finishes.
    /// An explicit request ignores the schedule but still feeds it.
    pub fn run_now(
        &self,
        work: impl FnOnce() -> Result<RefreshReport, Error>,
    ) -> Result<RefreshReport, Error> {
        self.run_explicit(true, None, work)
    }

    /// Like [`Self::run_now`]. A run that covers one ticket only (`feeds_schedule`
    /// false) says nothing about the source as a whole, so it neither resets nor
    /// extends the schedule of the full refresh.
    fn run_explicit(
        &self,
        feeds_schedule: bool,
        control: Option<&RefreshControl>,
        work: impl FnOnce() -> Result<RefreshReport, Error>,
    ) -> Result<RefreshReport, Error> {
        {
            let mut state = self.lock();
            while state.running {
                state = if let Some(control) = control {
                    control.check()?;
                    self.idle
                        .wait_timeout(state, Duration::from_millis(100))
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .0
                } else {
                    self.idle
                        .wait(state)
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                };
            }
            if let Some(control) = control {
                control.check()?;
            }
            state.running = true;
        }
        if feeds_schedule {
            self.execute(work)
        } else {
            let _running = Running(self);
            work()
        }
    }

    fn execute(
        &self,
        work: impl FnOnce() -> Result<RefreshReport, Error>,
    ) -> Result<RefreshReport, Error> {
        let _running = Running(self);
        let result = work();
        if !matches!(result, Err(Error::Source(SourceError::RefreshCanceled))) {
            let mut state = self.lock();
            let failed = result
                .as_ref()
                .map_or(true, RefreshReport::interrupted_by_source);
            let retry_after = result
                .as_ref()
                .ok()
                .and_then(RefreshReport::retry_after_secs)
                .unwrap_or(0);
            let wait = self
                .policy
                .delay_after_run(&mut state.failures, failed, retry_after);
            state.next_due = self.clock.now_secs().saturating_add(wait);
        }
        result
    }

    /// Refreshes only connections that are due. The first connection starts
    /// immediately; the others join at two-second intervals on startup.
    pub fn tick<W: BorrowMut<Workspace>>(
        &self,
        engine: &Engine,
        open: &dyn Fn() -> Result<W, Error>,
    ) -> Result<Run<RefreshReport>, Error> {
        {
            let mut state = self.lock();
            if state.running {
                return Ok(Run::Skipped(Skip::Running));
            }
            state.running = true;
        }
        let _running = Running(self);
        let mut workspace = open()?;
        let workspace = workspace.borrow_mut();
        let now = self.clock.now_secs();
        let cap = now.saturating_add(super::freshness::MAX_RATE_LIMIT_SECS);
        let mut sources = workspace.source_schedule()?;
        let needs_persist = {
            let state = self.lock();
            sources.iter().any(|source| {
                source.hold_until > cap
                    && !matches!(
                        state.connections.get(&source.id).and_then(|s| s.observed_hold),
                        Some(observed) if observed.raw == source.hold_until
                    )
            })
        };
        if needs_persist {
            // Normalize legacy holds in SQLite so status views and restarted
            // coordinators agree on the capped deadline; fall back to an in-memory
            // cap only if persistence cannot run (e.g., read-only workspace).
            match workspace.clamp_source_holds(now) {
                Ok(0) => {}
                Ok(_) => sources = workspace.source_schedule()?,
                Err(error) => {
                    tracing::debug!(
                        error_kind = error.diagnostic_name(),
                        "could not persist normalized source rate-limit hold; using in-memory cap"
                    );
                }
            }
        }
        let due = {
            let mut state = self.lock();
            let mut due = Vec::new();
            let mut wait = u64::MAX;
            for (index, source) in sources.into_iter().enumerate() {
                let ScheduledConnection {
                    id,
                    hold_until,
                    last_success_millis,
                } = source;
                let schedule =
                    state
                        .connections
                        .entry(id.clone())
                        .or_insert_with(|| ConnectionSchedule {
                            next_due: now.saturating_add(
                                u64::try_from(index).unwrap_or(u64::MAX).saturating_mul(2),
                            ),
                            failures: 0,
                            observed_hold: None,
                            seen_through_millis: last_success_millis,
                        });
                schedule.observe_success(last_success_millis, self.policy.interval_secs);
                let hold = schedule.resolve_hold(hold_until, cap);
                let next = schedule.next_due.max(hold);
                if now >= next {
                    due.push(id);
                } else {
                    wait = wait.min(next - now);
                }
            }
            if due.is_empty() {
                return Ok(Run::Skipped(Skip::NotDue {
                    in_secs: if wait == u64::MAX {
                        self.policy.interval_secs
                    } else {
                        wait
                    },
                }));
            }
            due
        };
        let options = RefreshOptions {
            ticket: None,
            now: self.clock.refresh_timestamp(),
        };
        let result = workspace.refresh_selected_with_clock(
            engine,
            &options,
            Some(&due),
            &|| self.clock.refresh_timestamp(),
            Some(&self.activity),
            RefreshReporting::Scheduled,
        );
        self.feed_connections(&due, now, result).map(Run::Ran)
    }

    /// An explicit refresh of everything, or of one ticket by reference.
    pub fn refresh_now<W: BorrowMut<Workspace>>(
        &self,
        engine: &Engine,
        open: &dyn Fn() -> Result<W, Error>,
        ticket: Option<&str>,
    ) -> Result<RefreshReport, Error> {
        self.refresh_connection_now(engine, open, None, ticket)
    }

    pub fn refresh_connection_now<W: BorrowMut<Workspace>>(
        &self,
        engine: &Engine,
        open: &dyn Fn() -> Result<W, Error>,
        connection: Option<&str>,
        ticket: Option<&str>,
    ) -> Result<RefreshReport, Error> {
        self.run_explicit(false, engine.refresh_control(), || {
            let mut workspace = open()?;
            let workspace = workspace.borrow_mut();
            let started_at = self.clock.now_secs();
            let options = RefreshOptions {
                ticket: ticket.map(str::to_owned),
                now: self.clock.refresh_timestamp(),
            };
            let due = if let Some(id) = connection {
                vec![id.to_owned()]
            } else {
                workspace
                    .saved_sources()?
                    .into_iter()
                    .map(|source| source.id)
                    .collect()
            };
            if let Some(id) = connection.filter(|id| *id != super::GITHUB_INTEGRATION) {
                workspace.source_connection(id)?;
            }
            let result = workspace.refresh_selected_with_clock(
                engine,
                &options,
                connection.map(|_| due.as_slice()),
                &|| self.clock.refresh_timestamp(),
                ticket.is_none().then_some(&self.activity),
                RefreshReporting::DesktopManual,
            );
            if ticket.is_none() {
                self.feed_connections(&due, started_at, result)
            } else {
                result.map(|run| run.report.for_client())
            }
        })
    }

    fn feed_connections(
        &self,
        fallback: &[String],
        started_at: u64,
        result: Result<RefreshRun, Error>,
    ) -> Result<RefreshReport, Error> {
        if matches!(result, Err(Error::Source(SourceError::RefreshCanceled))) {
            return result.map(|run| run.report.for_client());
        }
        let due = result
            .as_ref()
            .map_or(fallback, |run| run.connections.as_slice());
        let interrupted: Option<HashSet<&str>> = result.as_ref().ok().map(|run| {
            run.report
                .failures
                .iter()
                .filter(|failure| failure.interrupts())
                .filter_map(|failure| failure.connection_id.as_deref())
                .collect()
        });
        let now = self.clock.now_secs();
        let mut state = self.lock();
        for id in due {
            let schedule = state
                .connections
                .entry(id.clone())
                .or_insert(ConnectionSchedule {
                    next_due: now,
                    failures: 0,
                    observed_hold: None,
                    seen_through_millis: None,
                });
            schedule.seen_through_millis = schedule
                .seen_through_millis
                .max(Some(started_at.saturating_mul(1000)));
            let failed = interrupted
                .as_ref()
                .is_none_or(|set| set.contains(id.as_str()));
            // The next tick reads the authoritative tracker hold from SQLite.
            let wait = self
                .policy
                .delay_after_run(&mut schedule.failures, failed, 0);
            schedule.next_due = now.saturating_add(wait);
            schedule.observed_hold = None;
        }
        result.map(|run| run.report.for_client())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delay_after_run_caps_rate_limit_retry_after_to_one_hour() {
        let policy = RefreshPolicy::default();
        let mut failures = 0;

        assert_eq!(policy.delay_after_run(&mut failures, true, 1800), 1800);
        assert_eq!(failures, 1);
        assert_eq!(
            policy.delay_after_run(&mut failures, true, 315_360_000),
            3600
        );
        assert_eq!(policy.delay_after_run(&mut failures, true, u64::MAX), 3600);
        assert_eq!(policy.delay_after_run(&mut failures, false, 999_999), 300);
        assert_eq!(failures, 0);
    }

    #[test]
    fn resolve_hold_keeps_initial_anchor_when_read_only_fallback_advances() {
        let mut schedule = ConnectionSchedule {
            next_due: 0,
            failures: 0,
            observed_hold: None,
            seen_through_millis: None,
        };
        // A legacy 90-minute hold (5400s) is capped to 3600s on first sight.
        assert_eq!(schedule.resolve_hold(5400, 3600), 3600);
        // At t = 30m (1800s), cap = 5400s matches raw_hold; keep the original 3600s anchor.
        assert_eq!(schedule.resolve_hold(5400, 5400), 3600);
        // Once the hold clears or changes within the cap, the anchor resets.
        assert_eq!(schedule.resolve_hold(0, 7200), 0);
        assert!(schedule.observed_hold.is_none());
    }

    #[test]
    fn system_clock_uses_workspace_clock_and_custom_clocks_preserve_millis() {
        struct MillisClock(u64);
        impl Clock for MillisClock {
            fn now_secs(&self) -> u64 {
                self.0 / 1000
            }
            fn now_millis(&self) -> u64 {
                self.0
            }
        }
        assert_eq!(SystemClock.refresh_timestamp(), None);
        assert!(
            SystemClock.now_millis()
                >= SystemClock
                    .now_secs()
                    .saturating_mul(1000)
                    .saturating_sub(1000)
        );
        let custom = MillisClock(1_769_904_000_750);
        assert_eq!(
            custom.refresh_timestamp().as_deref(),
            Some("2026-02-01T00:00:00.750Z")
        );
    }
}
