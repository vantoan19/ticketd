//! Wakes the desktop's background loops (sync, reminders, the Automation runner)
//! when something they follow may have changed, so they can sleep the rest of the
//! time. There is no change feed (ADR 0013): the desktop learns that the Workspace
//! changed when the interface's change poll sees the token move, and from its own
//! commands that change what a loop follows. Each loop still wakes on its own
//! deadline, at least every [`IDLE`], for changes nothing reported.

use std::sync::{Condvar, Mutex, OnceLock, PoisonError};
use std::time::Duration;
use tokio::sync::watch;

/// The longest a background loop sleeps with nothing due.
pub const IDLE: Duration = Duration::from_secs(30);

/// Counts notifications, so a loop that was busy when one came still sees it.
pub struct Signal {
    count: Mutex<u64>,
    changed: Condvar,
    listeners: OnceLock<watch::Sender<()>>,
}

impl Signal {
    pub const fn new() -> Self {
        Self {
            count: Mutex::new(0),
            changed: Condvar::new(),
            listeners: OnceLock::new(),
        }
    }

    pub fn notify(&self) {
        *self.count.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        self.changed.notify_all();
        if let Some(listeners) = self.listeners.get() {
            listeners.send_replace(());
        }
    }

    pub fn subscribe(&self) -> watch::Receiver<()> {
        self.listeners
            .get_or_init(|| watch::channel(()).0)
            .subscribe()
    }

    /// Returns once notified after the last notification `seen` counted, or when
    /// `timeout` has passed, and counts what it saw.
    pub fn wait(&self, seen: &mut u64, timeout: Duration) {
        let count = self.count.lock().unwrap_or_else(PoisonError::into_inner);
        let (count, _) = self
            .changed
            .wait_timeout_while(count, timeout, |count| *count == *seen)
            .unwrap_or_else(PoisonError::into_inner);
        *seen = *count;
    }

    /// Like [`Self::wait`], but when woken by a notification before `timeout` expires,
    /// waits briefly (at most `debounce` and never past `timeout`) to absorb bursts of
    /// rapid notifications into a single wake.
    pub fn wait_coalesced(&self, seen: &mut u64, timeout: Duration, debounce: Duration) {
        let deadline = std::time::Instant::now() + timeout;
        let count = self.count.lock().unwrap_or_else(PoisonError::into_inner);
        let (count, _) = self
            .changed
            .wait_timeout_while(count, timeout, |count| *count == *seen)
            .unwrap_or_else(PoisonError::into_inner);
        let woke_from_signal = *count != *seen;
        *seen = *count;
        drop(count);
        if woke_from_signal && !debounce.is_zero() {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            let settle = debounce.min(remaining);
            if !settle.is_zero() {
                std::thread::sleep(settle);
                *seen = *self.count.lock().unwrap_or_else(PoisonError::into_inner);
            }
        }
    }
}

/// The Workspace, or what a background loop follows, may have changed.
pub static CHANGED: Signal = Signal::new();

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn a_notification_wakes_a_loop_even_if_it_came_while_the_loop_was_busy() {
        let signal = Signal::new();
        let mut seen = 0;
        signal.notify();
        let started = Instant::now();
        signal.wait(&mut seen, Duration::from_secs(10));
        assert!(started.elapsed() < Duration::from_secs(5));

        // Counted: the next wait sleeps until its timeout.
        let started = Instant::now();
        signal.wait(&mut seen, Duration::from_millis(50));
        assert!(started.elapsed() >= Duration::from_millis(50));
    }

    #[test]
    fn coalesced_wait_absorbs_burst_notifications_without_delaying_timeouts() {
        let signal = std::sync::Arc::new(Signal::new());
        let mut seen = 0;

        // Timeout wake does not add debounce.
        let started = Instant::now();
        signal.wait_coalesced(
            &mut seen,
            Duration::from_millis(20),
            Duration::from_millis(200),
        );
        assert!(started.elapsed() < Duration::from_millis(150));

        // Burst of signals collapses into a single wake with latest count observed.
        let notifier = std::sync::Arc::clone(&signal);
        let (tx, rx) = std::sync::mpsc::channel();
        let handle = std::thread::spawn(move || {
            let _ = tx.send(());
            notifier.notify();
            std::thread::sleep(Duration::from_millis(10));
            notifier.notify();
            notifier.notify();
        });
        assert!(rx.recv().is_ok());
        signal.wait_coalesced(&mut seen, Duration::from_secs(5), Duration::from_millis(80));
        assert!(handle.join().is_ok());
        assert_eq!(seen, 3);
    }
}
