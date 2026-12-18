//! In-memory controls for one explicit refresh.

use std::sync::Arc;

use serde::Serialize;
use tokio::sync::watch;

use super::SourceError;

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// The count reported by a source extension during its current call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct RefreshProgress {
    pub completed: u32,
    pub total: Option<u32>,
}

type ReportProgress = Arc<dyn Fn(Option<RefreshProgress>) + Send + Sync>;

#[derive(Clone)]
pub struct RefreshControl {
    canceled: watch::Sender<bool>,
    progress: watch::Sender<Option<RefreshProgress>>,
    cancel_on_progress: bool,
    acknowledged: Arc<std::sync::atomic::AtomicBool>,
    connection_progress: Option<ReportProgress>,
}

impl Default for RefreshControl {
    fn default() -> Self {
        Self {
            canceled: watch::channel(false).0,
            progress: watch::channel(None).0,
            cancel_on_progress: false,
            acknowledged: Default::default(),
            connection_progress: None,
        }
    }
}

impl RefreshControl {
    pub fn cancel(&self) {
        self.canceled.send_replace(true);
    }

    /// Reports the latest count. Slow clients can skip intermediate updates.
    pub fn progress(&self) -> watch::Receiver<Option<RefreshProgress>> {
        self.progress.subscribe()
    }

    pub(super) fn check(&self) -> Result<(), SourceError> {
        if *self.canceled.borrow() {
            return Err(SourceError::RefreshCanceled);
        }
        Ok(())
    }

    pub(super) async fn canceled(&self) {
        let _ = self.canceled.subscribe().wait_for(|cancel| *cancel).await;
    }

    /// Shares cancellation and the explicit request's channel with its job.
    pub(super) fn observe_connection(
        mut self,
        progress: impl Fn(Option<RefreshProgress>) + Send + Sync + 'static,
    ) -> Self {
        self.connection_progress = Some(Arc::new(progress));
        self
    }

    /// Counts describe one extension exchange. A different call starts indeterminate.
    pub(super) fn begin_call(&self) {
        if let Some(observe) = &self.connection_progress {
            observe(None);
        }
    }

    pub(super) fn report(&self, progress: RefreshProgress) {
        self.progress.send_if_modified(|last| {
            if *last == Some(progress) {
                return false;
            }
            *last = Some(progress);
            true
        });
        if let Some(observe) = &self.connection_progress {
            observe(Some(progress));
        }
        if self.cancel_on_progress {
            self.cancel();
        }
    }

    pub(super) fn cancellation_probe() -> Self {
        Self {
            cancel_on_progress: true,
            ..Self::default()
        }
    }

    pub(super) fn acknowledge(&self) {
        use std::sync::atomic::Ordering;
        self.acknowledged.store(true, Ordering::Relaxed);
    }

    pub(super) fn acknowledged(&self) -> bool {
        use std::sync::atomic::Ordering;
        self.acknowledged.load(Ordering::Relaxed)
    }
}
