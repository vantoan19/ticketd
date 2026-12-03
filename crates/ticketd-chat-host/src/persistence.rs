//! Accept Chat observations independently of the Workspace, then apply them in order.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use ticketd_core::{ChatObservationBatch, ChatReceiptReader, FailureKind};
use tokio::sync::watch;
use tokio::time::{Instant, sleep};
use tracing::Instrument;

use crate::WorkspaceOpener;
use crate::host::HostLifecycle;

const MAX_PENDING_BATCHES: usize = 4096;
const MAX_PENDING_BYTES: usize = 32 * 1024 * 1024;
const WORKSPACE_RETRY: Duration = Duration::from_millis(125);

#[derive(Clone)]
pub(crate) struct PendingObservation {
    pub position: u64,
    pub generation: u64,
    pub batch: Arc<ChatObservationBatch>,
}

pub(crate) trait PendingStore: Send {
    fn accept(&mut self, generation: u64, batch: ChatObservationBatch) -> Result<u64, String>;
    fn first(&self) -> Result<Option<PendingObservation>, String>;
    fn committed(&mut self, position: u64) -> Result<(), String>;
}

pub(crate) struct MemoryStore {
    latest: u64,
    max_bytes: usize,
    bytes: usize,
    pending: VecDeque<(PendingObservation, usize)>,
}

impl Default for MemoryStore {
    fn default() -> Self {
        Self::with_bytes(MAX_PENDING_BYTES)
    }
}

impl MemoryStore {
    pub(crate) fn with_bytes(max_bytes: usize) -> Self {
        Self {
            latest: 0,
            max_bytes,
            bytes: 0,
            pending: VecDeque::new(),
        }
    }
}

impl PendingStore for MemoryStore {
    fn accept(&mut self, generation: u64, batch: ChatObservationBatch) -> Result<u64, String> {
        let bytes = serde_json::to_vec(&batch)
            .map_err(|error| format!("Chat history could not be encoded: {error}"))?
            .len();
        if self.pending.len() >= MAX_PENDING_BATCHES || bytes > self.max_bytes - self.bytes {
            return Err("Chat history waiting to save reached its local limit. Wait for the Workspace to become writable, then retry storage.".into());
        }
        self.latest += 1;
        self.bytes += bytes;
        self.pending.push_back((
            PendingObservation {
                position: self.latest,
                generation,
                batch: Arc::new(batch),
            },
            bytes,
        ));
        Ok(self.latest)
    }

    fn first(&self) -> Result<Option<PendingObservation>, String> {
        Ok(self.pending.front().map(|(entry, _)| entry.clone()))
    }

    fn committed(&mut self, position: u64) -> Result<(), String> {
        let Some((_, bytes)) = self
            .pending
            .pop_front_if(|(entry, _)| entry.position == position)
        else {
            return Err("Chat history was confirmed out of order.".into());
        };
        self.bytes -= bytes;
        Ok(())
    }
}

#[derive(Default, Clone)]
pub(crate) struct Confirmation {
    pub committed: u64,
    pub failure: Option<String>,
}

struct State {
    store: Box<dyn PendingStore>,
    draining: bool,
}

pub(crate) struct Persistence {
    state: Mutex<State>,
    confirmation: watch::Sender<Confirmation>,
    pub(crate) open: WorkspaceOpener,
    pub(crate) receipt_reader: ChatReceiptReader,
    lifecycle: Arc<HostLifecycle>,
}

impl Persistence {
    pub(crate) fn new(
        open: WorkspaceOpener,
        lifecycle: Arc<HostLifecycle>,
        receipt_reader: ChatReceiptReader,
        store: Box<dyn PendingStore>,
    ) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(State {
                store,
                draining: false,
            }),
            confirmation: watch::channel(Confirmation::default()).0,
            open,
            receipt_reader,
            lifecycle,
        })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn confirmations(&self) -> watch::Receiver<Confirmation> {
        self.confirmation.subscribe()
    }

    pub(crate) fn accept(
        self: &Arc<Self>,
        generation: u64,
        batch: ChatObservationBatch,
    ) -> Result<u64, String> {
        let mut state = self.state();
        if let Some(error) = &self.confirmation.borrow().failure {
            return Err(error.clone());
        }
        let position = state.store.accept(generation, batch)?;
        self.start(&mut state);
        Ok(position)
    }

    pub(crate) fn retry(self: &Arc<Self>) {
        let mut state = self.state();
        self.confirmation
            .send_modify(|report| report.failure = None);
        self.start(&mut state);
    }

    fn start(self: &Arc<Self>, state: &mut State) {
        if !state.draining {
            state.draining = true;
            let persistence = Arc::clone(self);
            tokio::spawn(async move { persistence.drain().await });
        }
    }

    fn fail(&self, state: &mut State, error: String) {
        state.draining = false;
        self.confirmation
            .send_modify(|report| report.failure = Some(error));
    }

    async fn drain(&self) {
        loop {
            let entry = {
                let mut state = self.state();
                match state.store.first() {
                    Ok(Some(entry)) => entry,
                    Ok(None) => {
                        state.draining = false;
                        return;
                    }
                    Err(error) => {
                        self.fail(&mut state, error);
                        return;
                    }
                }
            };
            let span = tracing::debug_span!(parent: None, "apply_chat_observations",
                chat_id = %entry.batch.chat_id, position = entry.position);
            if !self.apply(entry, span).await {
                return;
            }
        }
    }

    async fn apply(&self, entry: PendingObservation, span: tracing::Span) -> bool {
        let mut waiting = None;
        loop {
            if self.lifecycle.workspace_generation() != entry.generation {
                // A restore invalidates pending memory observations for the replaced Workspace.
                break;
            }
            let open = self.open.clone();
            let batch = entry.batch.clone();
            let lifecycle = self.lifecycle.clone();
            let generation = entry.generation;
            let attempt = tokio::task::spawn_blocking(move || {
                let mut workspace = open().map_err(|error| ("checkout", error))?;
                if lifecycle.workspace_generation() != generation {
                    return Ok(());
                }
                workspace
                    .apply_chat_observation_batch(&batch)
                    .map(|_| ())
                    .map_err(|error| ("apply", error))
            })
            .instrument(span.clone())
            .await;
            match attempt {
                Ok(Ok(())) => break,
                Ok(Err((operation, error))) if error.kind() == FailureKind::WorkspaceLocked => {
                    if waiting.is_none() {
                        span.in_scope(|| {
                            tracing::warn!(
                                operation,
                                error_kind = error.kind().code(),
                                "chat save is waiting for workspace"
                            )
                        });
                        waiting = Some(Instant::now());
                    }
                    sleep(WORKSPACE_RETRY).await;
                }
                Ok(Err((operation, error))) => {
                    span.in_scope(|| {
                        tracing::error!(
                            operation,
                            error_kind = error.kind().code(),
                            "chat save failed"
                        );
                    });
                    self.fail(&mut self.state(), error.to_string());
                    return false;
                }
                Err(error) => {
                    self.fail(&mut self.state(), error.to_string());
                    return false;
                }
            }
        }
        if let Some(started) = waiting {
            span.in_scope(|| {
                tracing::info!(
                    wait_ms = started.elapsed().as_millis(),
                    "chat save caught up"
                )
            });
        }
        let mut state = self.state();
        if let Err(error) = state.store.committed(entry.position) {
            self.fail(&mut state, error);
            return false;
        }
        self.confirmation.send_replace(Confirmation {
            committed: entry.position,
            failure: None,
        });
        true
    }
}
