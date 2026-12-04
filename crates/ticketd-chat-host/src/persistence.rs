//! Accept Chat observations independently of the Workspace, then apply them in order.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use ticketd_core::{
    ChatJournal, ChatObservationBatch, ChatReceiptReader, Error, FailureKind, JournaledChatBatch,
    Workspace,
};
use tokio::sync::watch;
use tokio::time::{Instant, sleep};
use tracing::Instrument;

use crate::host::HostLifecycle;
use crate::{TurnEnding, WorkspaceOpener};

const MAX_PENDING_BATCHES: usize = 4096;
pub(crate) const MAX_PENDING_BYTES: usize = 32 * 1024 * 1024;
const WORKSPACE_RETRY: Duration = Duration::from_millis(125);

#[derive(Clone)]
pub(crate) enum PendingObservation {
    Memory {
        position: u64,
        generation: u64,
        batch: Arc<ChatObservationBatch>,
    },
    Durable(Arc<JournaledChatBatch>),
}

impl PendingObservation {
    fn position(&self) -> u64 {
        match self {
            Self::Memory { position, .. } => *position,
            Self::Durable(entry) => entry.position(),
        }
    }

    fn batch(&self) -> &ChatObservationBatch {
        match self {
            Self::Memory { batch, .. } => batch,
            Self::Durable(entry) => entry.batch(),
        }
    }

    fn apply(&self, workspace: &mut Workspace, lifecycle: &HostLifecycle) -> Result<(), Error> {
        match self {
            Self::Memory {
                generation, batch, ..
            } => {
                if lifecycle.workspace_generation() == *generation {
                    workspace.apply_chat_observation_batch(batch)?;
                }
            }
            Self::Durable(entry) => {
                workspace.apply_journaled_chat_batch(entry)?;
            }
        }
        Ok(())
    }
}

pub(crate) trait PendingStore: Send {
    fn accept(&mut self, generation: u64, batch: ChatObservationBatch) -> Result<u64, Error>;
    fn first(&self) -> Result<Option<PendingObservation>, Error>;
    fn committed(&mut self, entry: &PendingObservation) -> Result<(), Error>;

    fn check_writable(&mut self) -> Result<(), Error> {
        Ok(())
    }

    fn workspace_still_at_path(&self) -> Result<bool, Error> {
        Ok(true)
    }

    fn matches_workspace(&self, _workspace: &Workspace) -> Result<bool, Error> {
        Ok(true)
    }

    fn rebind(&mut self, _workspace: &Workspace) -> Result<(), Error> {
        Ok(())
    }
}

pub(crate) type BeforeCleanup = Box<dyn Fn(&ChatObservationBatch) + Send>;

pub(crate) struct DurableStore {
    journal: ChatJournal,
    before_cleanup: Option<BeforeCleanup>,
}

impl DurableStore {
    pub(crate) fn open(
        workspace: &Workspace,
        max_bytes: usize,
        before_cleanup: Option<BeforeCleanup>,
    ) -> Result<Self, Error> {
        Ok(Self {
            journal: ChatJournal::open(workspace, max_bytes)?,
            before_cleanup,
        })
    }
}

impl PendingStore for DurableStore {
    fn accept(&mut self, _generation: u64, batch: ChatObservationBatch) -> Result<u64, Error> {
        self.journal.accept(batch)
    }

    fn first(&self) -> Result<Option<PendingObservation>, Error> {
        self.journal
            .first()
            .map(|pending| pending.map(|entry| PendingObservation::Durable(Arc::new(entry))))
    }

    fn committed(&mut self, entry: &PendingObservation) -> Result<(), Error> {
        if let Some(before_cleanup) = &self.before_cleanup {
            before_cleanup(entry.batch());
        }
        self.journal.confirm(entry.position())
    }

    fn check_writable(&mut self) -> Result<(), Error> {
        self.journal.check_writable()
    }

    fn workspace_still_at_path(&self) -> Result<bool, Error> {
        self.journal.workspace_still_at_path()
    }

    fn matches_workspace(&self, workspace: &Workspace) -> Result<bool, Error> {
        workspace.matches_chat_journal(&self.journal)
    }

    fn rebind(&mut self, workspace: &Workspace) -> Result<(), Error> {
        self.journal.rebind(workspace)
    }
}

pub(crate) fn replay_before_reconciliation(
    workspace: &mut Workspace,
    store: &mut dyn PendingStore,
    lifecycle: &HostLifecycle,
) -> Result<(), Error> {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while let Some(entry) = store.first()? {
        loop {
            match entry.apply(workspace, lifecycle) {
                Err(error)
                    if error.kind() == FailureKind::WorkspaceLocked
                        && std::time::Instant::now() < deadline =>
                {
                    std::thread::sleep(WORKSPACE_RETRY);
                }
                result => break result?,
            }
        }
        store.committed(&entry)?;
    }
    store.check_writable()?;
    let restarted = TurnEnding::ContactLost(Some("ticketd was restarted".to_owned()));
    workspace.mark_chat_contact_lost(
        None,
        &restarted.detail().unwrap_or_default(),
        &restarted.key(),
    )?;
    Ok(())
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
    fn accept(&mut self, generation: u64, batch: ChatObservationBatch) -> Result<u64, Error> {
        let bytes = serde_json::to_vec(&batch)
            .map_err(|error| {
                Error::ChatJournal(format!("Chat history could not be encoded: {error}"))
            })?
            .len();
        if self.pending.len() >= MAX_PENDING_BATCHES || bytes > self.max_bytes - self.bytes {
            return Err(Error::ChatJournal("Chat history waiting to save reached its local limit. Wait for the Workspace to become writable, then retry storage.".into()));
        }
        self.latest += 1;
        self.bytes += bytes;
        self.pending.push_back((
            PendingObservation::Memory {
                position: self.latest,
                generation,
                batch: Arc::new(batch),
            },
            bytes,
        ));
        Ok(self.latest)
    }

    fn first(&self) -> Result<Option<PendingObservation>, Error> {
        Ok(self.pending.front().map(|(entry, _)| entry.clone()))
    }

    fn committed(&mut self, entry: &PendingObservation) -> Result<(), Error> {
        let Some((_, bytes)) = self
            .pending
            .pop_front_if(|(first, _)| first.position() == entry.position())
        else {
            return Err(Error::ChatJournal(
                "Chat history was confirmed out of order.".into(),
            ));
        };
        self.bytes -= bytes;
        Ok(())
    }
}

#[derive(Default, Clone)]
pub(crate) struct Confirmation {
    pub committed: u64,
    pub waiting_for_workspace: bool,
    pub failure: Option<String>,
    pub admission_failure: Option<String>,
}

struct State {
    store: Box<dyn PendingStore>,
    draining: bool,
    epoch: u64,
    recovering: bool,
    accepted: u64,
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
                epoch: 0,
                recovering: false,
                accepted: 0,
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
        if generation != self.lifecycle.workspace_generation() {
            return Err("The Workspace changed while this Chat was running.".into());
        }
        if let Some(error) = &self.confirmation.borrow().admission_failure {
            return Err(error.clone());
        }
        let chat_id = batch.chat_id.clone();
        let position = state.store.accept(generation, batch).map_err(|error| {
            tracing::error!(
                chat_id,
                error_kind = error.kind().code(),
                "chat observation was not accepted"
            );
            let detail = error.to_string();
            self.confirmation
                .send_modify(|report| report.admission_failure = Some(detail.clone()));
            detail
        })?;
        state.accepted = position;
        self.start(&mut state);
        Ok(position)
    }

    pub(crate) fn retry(self: &Arc<Self>) {
        let mut state = self.state();
        self.confirmation
            .send_modify(|report| report.failure = None);
        self.start(&mut state);
    }

    pub(crate) fn retry_admission(&self) -> Result<(), String> {
        let mut state = self.state();
        if self.confirmation.borrow().admission_failure.is_some() {
            state
                .store
                .check_writable()
                .map_err(|error| error.to_string())?;
            self.confirmation
                .send_modify(|report| report.admission_failure = None);
        }
        Ok(())
    }

    fn start(self: &Arc<Self>, state: &mut State) {
        if !state.draining {
            state.draining = true;
            let persistence = Arc::clone(self);
            let epoch = state.epoch;
            tokio::spawn(async move { persistence.drain(epoch).await });
        }
    }

    fn fail(&self, state: &mut State, error: String) {
        state.draining = false;
        self.confirmation.send_modify(|report| {
            report.waiting_for_workspace = false;
            report.failure = Some(error);
        });
    }

    async fn drain(&self, epoch: u64) {
        loop {
            let entry = {
                let mut state = self.state();
                if state.epoch != epoch {
                    return;
                }
                match state.store.first() {
                    Ok(Some(entry)) => entry,
                    Ok(None) => {
                        state.draining = false;
                        return;
                    }
                    Err(error) => {
                        tracing::error!(
                            error_kind = error.kind().code(),
                            "chat backlog could not be read"
                        );
                        self.fail(&mut state, error.to_string());
                        return;
                    }
                }
            };
            let span = tracing::debug_span!(parent: None, "apply_chat_observations",
                chat_id = %entry.batch().chat_id, position = entry.position());
            if !self.apply(entry, span, epoch).await {
                return;
            }
        }
    }

    pub(crate) fn needs_rebind(&self) -> Result<bool, Error> {
        let state = self.state();
        Ok(state.recovering || !state.store.workspace_still_at_path()?)
    }

    pub(crate) fn workspace_opener(self: &Arc<Self>, generation: u64) -> WorkspaceOpener {
        let persistence = self.clone();
        Arc::new(move || {
            let workspace = (persistence.open)()?;
            persistence.verify_workspace(&workspace, generation)?;
            Ok(workspace)
        })
    }

    fn verify_workspace(&self, workspace: &Workspace, generation: u64) -> Result<(), Error> {
        // A replacement advances the generation before installing its binding.
        if self.state().store.matches_workspace(workspace)?
            && self.lifecycle.workspace_generation() == generation
        {
            Ok(())
        } else {
            Err(Error::ChatJournal(
                "The Workspace changed while this Chat was running.".into(),
            ))
        }
    }

    pub(crate) fn resume_on_workspace(&self, workspace: &mut Workspace) -> Result<(), Error> {
        let mut state = self.state();
        if !state.store.matches_workspace(workspace)? {
            state.epoch += 1;
            state.draining = false;
            state.recovering = true;
            state.store.rebind(workspace)?;
        }
        if state.recovering {
            replay_before_reconciliation(workspace, state.store.as_mut(), &self.lifecycle)?;
            state.recovering = false;
            self.confirmation.send_replace(Confirmation::default());
        }
        Ok(())
    }

    fn record_wait(
        &self,
        waiting: &mut Option<Instant>,
        state: &State,
        span: &tracing::Span,
        operation: &str,
        position: u64,
    ) {
        if waiting.is_none() {
            self.confirmation
                .send_modify(|report| report.waiting_for_workspace = true);
            span.in_scope(|| {
                tracing::warn!(
                    operation,
                    error_kind = FailureKind::WorkspaceLocked.code(),
                    pending_batches = state.accepted.saturating_sub(position) + 1,
                    "chat save is waiting for workspace"
                )
            });
            *waiting = Some(Instant::now());
        }
    }

    async fn apply(&self, entry: PendingObservation, span: tracing::Span, epoch: u64) -> bool {
        let mut waiting = None;
        loop {
            if self.state().epoch != epoch {
                return false;
            }
            let open = self.open.clone();
            let pending = entry.clone();
            let lifecycle = self.lifecycle.clone();
            let attempt = tokio::task::spawn_blocking(move || {
                let mut workspace = open().map_err(|error| ("checkout", error))?;
                pending
                    .apply(&mut workspace, &lifecycle)
                    .map_err(|error| ("apply", error))
            })
            .instrument(span.clone())
            .await;
            match attempt {
                Ok(Ok(())) => break,
                Ok(Err((operation, error))) if error.kind() == FailureKind::WorkspaceLocked => {
                    {
                        let state = self.state();
                        if state.epoch != epoch {
                            return false;
                        }
                        self.record_wait(&mut waiting, &state, &span, operation, entry.position());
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
                    let mut state = self.state();
                    if state.epoch == epoch {
                        self.fail(&mut state, error.to_string());
                    }
                    return false;
                }
                Err(error) => {
                    let mut state = self.state();
                    if state.epoch == epoch {
                        self.fail(&mut state, error.to_string());
                    }
                    return false;
                }
            }
        }
        // The Workspace receipt has committed. Retry the same journal entry,
        // allowing a replacement to advance the epoch between attempts.
        loop {
            {
                let mut state = self.state();
                if state.epoch != epoch {
                    return false;
                }
                match state.store.committed(&entry) {
                    Ok(()) => {
                        if let Some(started) = waiting {
                            span.in_scope(|| {
                                tracing::info!(
                                    wait_ms = started.elapsed().as_millis(),
                                    pending_batches =
                                        state.accepted.saturating_sub(entry.position()),
                                    "chat save resumed"
                                )
                            });
                        }
                        self.confirmation.send_modify(|report| {
                            report.committed = entry.position();
                            report.waiting_for_workspace = false;
                            report.failure = None;
                        });
                        return true;
                    }
                    Err(error) if error.kind() == FailureKind::WorkspaceLocked => {
                        self.record_wait(&mut waiting, &state, &span, "confirm", entry.position());
                    }
                    Err(error) => {
                        span.in_scope(|| {
                            tracing::error!(
                                error_kind = error.kind().code(),
                                "chat journal could not confirm the saved batch"
                            )
                        });
                        self.fail(&mut state, error.to_string());
                        return false;
                    }
                }
            }
            sleep(WORKSPACE_RETRY).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::{Connection, OpenFlags};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use ticketd_core::{ChatJournalCutoff, ChatObservation, NewChat, WorkspaceSession};
    use tokio::sync::oneshot;
    use tokio::time::timeout;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_sidecar_reader_delays_confirmation_without_replaying_the_workspace_batch() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let mut workspace = Workspace::open(&path).unwrap();
        let chat = workspace
            .create_chat(
                None,
                NewChat {
                    title: None,
                    harness: "codex".into(),
                    execution_folder: dir.path().display().to_string(),
                    folder_managed: false,
                    links: Vec::new(),
                },
            )
            .unwrap();
        let session = WorkspaceSession::for_file(&path).unwrap();
        let receipt_reader = session.workspace().unwrap().chat_receipt_reader();
        let sidecar = path.with_extension("sqlite3.chat-journal.sqlite3");
        let (reading, reader) = oneshot::channel();
        let reading = Mutex::new(Some(reading));
        let store = DurableStore::open(
            &workspace,
            MAX_PENDING_BYTES,
            Some(Box::new(move |_| {
                if let Some(reading) = reading.lock().unwrap().take() {
                    let snapshot =
                        Connection::open_with_flags(&sidecar, OpenFlags::SQLITE_OPEN_READ_ONLY)
                            .unwrap();
                    snapshot.execute_batch("BEGIN").unwrap();
                    let settled: u64 = snapshot
                        .query_row("SELECT settled FROM chat_pending_journals", [], |row| {
                            row.get(0)
                        })
                        .unwrap();
                    assert_eq!(settled, 0);
                    reading.send(snapshot).unwrap();
                }
            })),
        )
        .unwrap();
        drop(workspace);
        let opens = Arc::new(AtomicUsize::new(0));
        let open = {
            let opens = opens.clone();
            Arc::new(move || {
                opens.fetch_add(1, Ordering::Relaxed);
                session.workspace()
            })
        };
        let persistence = Persistence::new(
            open,
            Arc::new(HostLifecycle::default()),
            receipt_reader,
            Box::new(store),
        );
        let mut confirmations = persistence.confirmations();
        let batch = |id: &str| {
            ChatObservationBatch::new(
                chat.id.clone(),
                vec![ChatObservation::Notice {
                    notice_id: id.into(),
                    text: id.into(),
                    from_harness: true,
                }],
            )
        };
        let first = persistence.accept(0, batch("first")).unwrap();
        let reader = timeout(Duration::from_secs(10), reader)
            .await
            .unwrap()
            .unwrap();
        {
            let waiting = timeout(
                Duration::from_secs(10),
                confirmations
                    .wait_for(|report| report.waiting_for_workspace || report.failure.is_some()),
            )
            .await
            .unwrap()
            .unwrap();
            assert!(waiting.waiting_for_workspace);
            assert!(waiting.failure.is_none());
            assert!(waiting.committed < first);
        }
        drop(reader);
        {
            let committed = timeout(
                Duration::from_secs(10),
                confirmations.wait_for(|report| report.committed == first),
            )
            .await
            .unwrap()
            .unwrap();
            assert!(!committed.waiting_for_workspace);
            assert!(committed.failure.is_none());
        }
        assert_eq!(opens.load(Ordering::Relaxed), 1);
        let later = persistence.accept(0, batch("later")).unwrap();
        timeout(
            Duration::from_secs(10),
            confirmations.wait_for(|report| report.committed == later),
        )
        .await
        .unwrap()
        .unwrap();
        let cutoff = ChatJournalCutoff::capture(path).unwrap();
        assert_eq!(cutoff.accepted(), later);
        assert!(cutoff.settled().unwrap());
    }
}
