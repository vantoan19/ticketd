//! Moves the files of several records at once. Only the storage calls run on
//! other threads: every result comes back to the calling thread, the only one
//! that uses SQLite.

use std::sync::{Mutex, PoisonError, mpsc};

use crate::Error;

/// How many records one batch holds, which bounds the text kept in memory.
pub(in crate::sync) const BATCH: usize = 16;
/// How many files move at once, few enough for Google Drive's quotas.
const WORKERS: usize = 4;

/// Run `transfer` for each item, several at once, and give each result to
/// `finish` on this thread as soon as it is there. Items start in their order,
/// and a thread starts its next one only when its last result is taken.
/// Once `transfer` or `finish` fails no further item starts, while those under
/// way still end and reach `finish`. Returns the first error of `finish`.
pub(in crate::sync) fn run_batch<T: Send, R: Send>(
    items: Vec<T>,
    transfer: impl Fn(&T) -> Result<R, Error> + Sync,
    mut finish: impl FnMut(T, Result<R, Error>) -> Result<(), Error>,
) -> Result<(), Error> {
    let workers = WORKERS.min(items.len());
    let waiting = Mutex::new(items.into_iter());
    let queue = || waiting.lock().unwrap_or_else(PoisonError::into_inner);
    let next = || queue().next();
    let stop = || queue().by_ref().for_each(drop);
    // What a transfer logs belongs to the run that started it.
    let run = tracing::Span::current();
    let (results, finished) = mpsc::sync_channel(0);
    std::thread::scope(|scope| {
        for _ in 0..workers {
            let results = results.clone();
            let (next, stop, transfer, run) = (&next, &stop, &transfer, &run);
            scope.spawn(move || {
                let _entered = run.enter();
                while let Some(item) = next() {
                    let result = transfer(&item);
                    if result.is_err() {
                        stop();
                    }
                    if results.send((item, result)).is_err() {
                        break;
                    }
                }
            });
        }
        drop(results);
        let mut outcome = Ok(());
        for (item, result) in finished {
            let done = finish(item, result);
            if done.is_err() {
                stop();
            }
            outcome = outcome.and(done);
        }
        outcome
    })
}

#[cfg(test)]
mod tests {
    use std::{
        sync::{
            Barrier, Condvar,
            atomic::{AtomicUsize, Ordering},
        },
        time::Duration,
    };

    use super::*;
    use crate::sync::remote::RemoteError;

    /// Holds transfers under way until `finish` opens it, and fails the test
    /// instead of hanging when it never does.
    #[derive(Default)]
    struct Gate(Mutex<bool>, Condvar);

    impl Gate {
        fn open(&self) {
            *self.0.lock().unwrap() = true;
            self.1.notify_all();
        }

        fn opens_within(&self, limit: Duration) -> bool {
            let open = self.0.lock().unwrap();
            let (open, _) = self
                .1
                .wait_timeout_while(open, limit, |open| !*open)
                .unwrap();
            *open
        }

        fn wait(&self) {
            assert!(
                self.opens_within(Duration::from_secs(10)),
                "no result arrived while this transfer was under way"
            );
        }
    }

    #[test]
    fn a_result_is_handed_over_while_others_are_under_way() {
        let gate = Gate::default();
        let mut order = Vec::new();
        run_batch(
            vec!["slow", "quick"],
            |item| {
                if *item == "slow" {
                    gate.wait();
                }
                Ok(())
            },
            |item, _| {
                order.push(item);
                gate.open();
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(order, ["quick", "slow"]);
    }

    #[test]
    fn no_thread_starts_another_item_before_its_result_is_taken() {
        let (started, sixth) = (AtomicUsize::new(0), Gate::default());
        let mut opened = None;
        run_batch(
            (0..20).collect(),
            |_: &usize| {
                if started.fetch_add(1, Ordering::SeqCst) == WORKERS + 1 {
                    sixth.open();
                }
                Ok(())
            },
            |_, _| {
                // This result is taken, and each thread can hold one more.
                opened.get_or_insert_with(|| sixth.opens_within(Duration::from_millis(200)));
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(opened, Some(false));
    }

    #[test]
    fn a_failed_transfer_lets_those_under_way_end_and_starts_no_other() {
        let (started, gate) = (Barrier::new(WORKERS), Gate::default());
        let mut finished = Vec::new();
        let result = run_batch(
            (0..20).collect(),
            |item| {
                if *item < WORKERS {
                    started.wait();
                }
                if *item == 1 {
                    return Err(RemoteError::Offline.into());
                }
                gate.wait();
                Ok(())
            },
            |item, result| {
                if result.is_err() {
                    gate.open();
                }
                finished.push((item, result.is_ok()));
                result
            },
        );
        assert!(matches!(result, Err(Error::Remote(RemoteError::Offline))));
        finished.sort_unstable();
        assert_eq!(finished, [(0, true), (1, false), (2, true), (3, true)]);
    }

    #[test]
    fn a_result_that_cannot_be_recorded_lets_those_under_way_end_and_starts_no_other() {
        let (started, gate) = (Barrier::new(WORKERS), Gate::default());
        let mut finished = 0;
        let result = run_batch(
            (0..20).collect(),
            |item| {
                if *item < WORKERS {
                    started.wait();
                }
                if *item > 1 {
                    gate.wait();
                }
                Ok(())
            },
            |_, _| {
                finished += 1;
                if finished == 1 {
                    return Err(Error::Sync("the Workspace is locked".into()));
                }
                gate.open();
                Ok(())
            },
        );
        assert!(matches!(result, Err(Error::Sync(_))));
        // The thread of the first may have begun one more by then.
        assert!((WORKERS..=WORKERS + 1).contains(&finished), "{finished}");
    }
}
