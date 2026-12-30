//! Accept Chat observations independently of the Workspace, then apply them in order.

use std::collections::HashMap;
#[cfg(any(test, feature = "test-support"))]
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError, Weak};
use std::time::Duration;

use ticketd_core::{
    ChatJournal, ChatObservationBatch, ChatReceiptReader, Error, FailureKind, JournaledChatBatch,
    Workspace,
};
use tokio::sync::{oneshot, watch};
use tokio::time::{Instant, sleep};
use tracing::Instrument;

use crate::host::{HostError, HostLifecycle};
use crate::{TurnEnding, WorkspaceOpener};

const MAX_PENDING_BATCHES: usize = 4096;
pub(crate) const MAX_PENDING_BYTES: usize = 32 * 1024 * 1024;
const MAX_CACHED_BATCHES: usize = 64;
const MAX_CACHED_BYTES: usize = 4 * 1024 * 1024;
pub(crate) const MAX_DRAIN_BATCH_ENTRIES: usize = 16;
const MAX_REPLAY_BATCH_ENTRIES: usize = 64;
pub(crate) const MAX_DRAIN_BATCH_BYTES: usize = 1024 * 1024;
const WORKSPACE_RETRY: Duration = Duration::from_millis(125);
const WORKSPACE_CHANGED: &str = "The Workspace changed while this Chat was running.";
const LIMIT_REACHED: &str = "Chat history waiting to save reached its local limit. Wait for the Workspace to become writable, then retry storage.";

#[derive(Clone)]
pub(crate) enum PendingObservation {
    #[cfg(any(test, feature = "test-support"))]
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
            #[cfg(any(test, feature = "test-support"))]
            Self::Memory { position, .. } => *position,
            Self::Durable(entry) => entry.position(),
        }
    }

    fn batch(&self) -> &ChatObservationBatch {
        match self {
            #[cfg(any(test, feature = "test-support"))]
            Self::Memory { batch, .. } => batch,
            Self::Durable(entry) => entry.batch(),
        }
    }

    fn apply(
        &self,
        workspace: &mut Workspace,
        _lifecycle: &HostLifecycle,
    ) -> Result<Vec<(String, bool)>, Error> {
        let applied = match self {
            #[cfg(any(test, feature = "test-support"))]
            Self::Memory {
                generation, batch, ..
            } => {
                if _lifecycle.workspace_generation() == *generation {
                    workspace.apply_chat_observation_batch_with_replies(batch)?
                } else {
                    return Ok(Vec::new());
                }
            }
            Self::Durable(entry) => workspace.apply_journaled_chat_batch_with_replies(entry)?,
        };
        Ok(applied.sub_agent_replies)
    }

    fn apply_batch(
        entries: &[Self],
        workspace: &mut Workspace,
        lifecycle: &HostLifecycle,
    ) -> Result<Vec<(String, bool)>, Error> {
        let Some((first, rest)) = entries.split_first() else {
            return Ok(Vec::new());
        };
        if rest.is_empty() {
            return first.apply(workspace, lifecycle);
        }
        let durable: Vec<&JournaledChatBatch> = entries
            .iter()
            .filter_map(|entry| match entry {
                Self::Durable(entry) => Some(entry.as_ref()),
                #[cfg(any(test, feature = "test-support"))]
                Self::Memory { .. } => None,
            })
            .collect();
        if durable.len() == entries.len() {
            let applied = workspace.apply_journaled_chat_batches_with_replies(&durable)?;
            return Ok(applied
                .into_iter()
                .flat_map(|item| item.sub_agent_replies)
                .collect());
        }
        let mut replies = Vec::new();
        for entry in entries {
            replies.extend(entry.apply(workspace, lifecycle)?);
        }
        Ok(replies)
    }
}

type WorkspaceWatch = Arc<dyn Fn() -> Result<bool, Error> + Send + Sync>;
type WorkspaceMatcher = Arc<dyn Fn(&Workspace) -> Result<bool, Error> + Send + Sync>;

pub(crate) type EncodedBatch = (Arc<ChatObservationBatch>, Arc<[u8]>);

pub(crate) struct WorkspaceBinding {
    still_at_path: WorkspaceWatch,
    matches_workspace: WorkspaceMatcher,
}

impl WorkspaceBinding {
    fn still_at_path(&self) -> Result<bool, Error> {
        (self.still_at_path)()
    }

    fn matches_workspace(&self, workspace: &Workspace) -> Result<bool, Error> {
        (self.matches_workspace)(workspace)
    }
}

pub(crate) trait PendingStore: Send {
    fn accept(&mut self, generation: u64, batch: &ChatObservationBatch) -> Result<u64, Error>;
    fn accept_encoded(
        &mut self,
        generation: u64,
        batch: Arc<ChatObservationBatch>,
        _encoded: &[u8],
    ) -> Result<u64, Error> {
        self.accept(generation, &batch)
    }
    fn accept_encoded_batch(
        &mut self,
        generation: u64,
        entries: &[EncodedBatch],
    ) -> Result<Vec<u64>, Error> {
        let mut positions = Vec::with_capacity(entries.len());
        for (batch, encoded) in entries {
            match self.accept_encoded(generation, batch.clone(), encoded) {
                Ok(position) => positions.push(position),
                Err(_) if !positions.is_empty() => break,
                Err(error) => return Err(error),
            }
        }
        Ok(positions)
    }
    fn max_batch_bytes(&self) -> usize {
        MAX_PENDING_BYTES
    }
    fn first(&self) -> Result<Option<PendingObservation>, Error>;
    fn peek_batch(
        &self,
        max_entries: usize,
        _max_bytes: usize,
    ) -> Result<Vec<PendingObservation>, Error> {
        if max_entries == 0 {
            return Ok(Vec::new());
        }
        Ok(self.first()?.into_iter().collect())
    }
    fn committed(&mut self, entry: &PendingObservation) -> Result<(), Error>;
    fn committed_batch(&mut self, entries: &[PendingObservation]) -> Result<(), Error> {
        for entry in entries {
            self.committed(entry)?;
        }
        Ok(())
    }

    fn check_writable(&mut self) -> Result<(), Error> {
        Ok(())
    }

    fn workspace_still_at_path(&self) -> Result<bool, Error> {
        Ok(true)
    }

    fn workspace_binding(&self) -> Option<Arc<WorkspaceBinding>> {
        None
    }

    fn matches_workspace(&self, _workspace: &Workspace) -> Result<bool, Error> {
        Ok(true)
    }

    fn rebind(&mut self, _workspace: &Workspace) -> Result<(), Error> {
        Ok(())
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) type BeforeCleanup = Box<dyn Fn(&ChatObservationBatch) + Send>;

pub(crate) struct DurableStore {
    journal: ChatJournal,
    max_bytes: usize,
    cached: HashMap<u64, (Arc<ChatObservationBatch>, usize)>,
    cached_bytes: usize,
    #[cfg(any(test, feature = "test-support"))]
    before_cleanup: Option<BeforeCleanup>,
}

impl DurableStore {
    pub(crate) fn open(
        workspace: &Workspace,
        max_bytes: usize,
        #[cfg(any(test, feature = "test-support"))] before_cleanup: Option<BeforeCleanup>,
    ) -> Result<Self, Error> {
        Ok(Self {
            journal: ChatJournal::open_without_busy_wait(workspace, max_bytes)?,
            max_bytes,
            cached: HashMap::new(),
            cached_bytes: 0,
            #[cfg(any(test, feature = "test-support"))]
            before_cleanup,
        })
    }

    fn cache_batch(&mut self, position: u64, batch: Arc<ChatObservationBatch>, bytes: usize) {
        if self.cached.len() < MAX_CACHED_BATCHES
            && bytes <= MAX_CACHED_BYTES.saturating_sub(self.cached_bytes)
        {
            self.cached_bytes += bytes;
            self.cached.insert(position, (batch, bytes));
        }
    }
}

impl PendingStore for DurableStore {
    fn max_batch_bytes(&self) -> usize {
        self.max_bytes
    }

    fn accept(&mut self, _generation: u64, batch: &ChatObservationBatch) -> Result<u64, Error> {
        self.journal.accept(batch)
    }

    fn accept_encoded(
        &mut self,
        _generation: u64,
        batch: Arc<ChatObservationBatch>,
        encoded: &[u8],
    ) -> Result<u64, Error> {
        let position = self.journal.accept_encoded(encoded)?;
        self.cache_batch(position, batch, encoded.len());
        Ok(position)
    }

    fn accept_encoded_batch(
        &mut self,
        _generation: u64,
        entries: &[EncodedBatch],
    ) -> Result<Vec<u64>, Error> {
        let payloads: Vec<&[u8]> = entries
            .iter()
            .map(|(_, encoded)| encoded.as_ref())
            .collect();
        let positions = self.journal.accept_encoded_batch(&payloads)?;
        for ((batch, encoded), &position) in entries.iter().zip(&positions) {
            self.cache_batch(position, batch.clone(), encoded.len());
        }
        Ok(positions)
    }

    fn first(&self) -> Result<Option<PendingObservation>, Error> {
        self.journal
            .first_cached(|position| self.cached.get(&position).map(|(batch, _)| batch.clone()))
            .map(|pending| pending.map(|entry| PendingObservation::Durable(Arc::new(entry))))
    }

    fn peek_batch(
        &self,
        max_entries: usize,
        max_bytes: usize,
    ) -> Result<Vec<PendingObservation>, Error> {
        #[cfg(any(test, feature = "test-support"))]
        let max_entries = if self.before_cleanup.is_some() {
            max_entries.min(1)
        } else {
            max_entries
        };
        self.journal
            .peek_batch_cached(max_entries, max_bytes, |position| {
                self.cached.get(&position).map(|(batch, _)| batch.clone())
            })
            .map(|entries| {
                entries
                    .into_iter()
                    .map(|entry| PendingObservation::Durable(Arc::new(entry)))
                    .collect()
            })
    }

    fn committed(&mut self, entry: &PendingObservation) -> Result<(), Error> {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(before_cleanup) = &self.before_cleanup {
            before_cleanup(entry.batch());
        }
        self.journal.confirm(entry.position())?;
        if let Some((_, bytes)) = self.cached.remove(&entry.position()) {
            self.cached_bytes -= bytes;
        }
        Ok(())
    }

    fn committed_batch(&mut self, entries: &[PendingObservation]) -> Result<(), Error> {
        let Some((first, rest)) = entries.split_first() else {
            return Ok(());
        };
        #[cfg(any(test, feature = "test-support"))]
        if self.before_cleanup.is_some() {
            for entry in entries {
                self.committed(entry)?;
            }
            return Ok(());
        }
        if rest.is_empty() {
            return self.committed(first);
        }
        let last = rest
            .last()
            .map_or(first.position(), PendingObservation::position);
        self.journal
            .confirm_batch(first.position(), last, entries.len())?;
        for entry in entries {
            if let Some((_, bytes)) = self.cached.remove(&entry.position()) {
                self.cached_bytes -= bytes;
            }
        }
        Ok(())
    }

    fn check_writable(&mut self) -> Result<(), Error> {
        self.journal.check_writable()
    }

    fn workspace_still_at_path(&self) -> Result<bool, Error> {
        self.journal.workspace_still_at_path()
    }

    fn workspace_binding(&self) -> Option<Arc<WorkspaceBinding>> {
        Some(Arc::new(WorkspaceBinding {
            still_at_path: self.journal.workspace_watch(),
            matches_workspace: self.journal.workspace_matcher(),
        }))
    }

    fn matches_workspace(&self, workspace: &Workspace) -> Result<bool, Error> {
        workspace.matches_chat_journal(&self.journal)
    }

    fn rebind(&mut self, workspace: &Workspace) -> Result<(), Error> {
        self.cached.clear();
        self.cached_bytes = 0;
        self.journal.rebind(workspace)
    }
}

pub(crate) fn replay_before_reconciliation(
    workspace: &mut Workspace,
    store: &mut dyn PendingStore,
    lifecycle: &HostLifecycle,
) -> Result<(), Error> {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        let entries = replay_with_retry(deadline, || {
            store.peek_batch(MAX_REPLAY_BATCH_ENTRIES, MAX_DRAIN_BATCH_BYTES)
        })?;
        if entries.is_empty() {
            break;
        }
        replay_with_retry(deadline, || {
            PendingObservation::apply_batch(&entries, workspace, lifecycle)
        })?;
        replay_with_retry(deadline, || store.committed_batch(&entries))?;
    }
    replay_with_retry(deadline, || store.check_writable())?;
    let restarted = TurnEnding::ContactLost(Some("ticketd was restarted".to_owned()));
    workspace.mark_chat_contact_lost(
        None,
        &restarted.detail().unwrap_or_default(),
        &restarted.key(),
    )?;
    Ok(())
}

fn replay_with_retry<T>(
    deadline: std::time::Instant,
    mut operation: impl FnMut() -> Result<T, Error>,
) -> Result<T, Error> {
    loop {
        match operation() {
            Err(error)
                if error.kind() == FailureKind::WorkspaceLocked
                    && std::time::Instant::now() < deadline =>
            {
                std::thread::sleep(WORKSPACE_RETRY);
            }
            result => return result,
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) struct MemoryStore {
    latest: u64,
    max_bytes: usize,
    bytes: usize,
    pending: VecDeque<(PendingObservation, usize)>,
}

#[cfg(any(test, feature = "test-support"))]
impl Default for MemoryStore {
    fn default() -> Self {
        Self::with_bytes(MAX_PENDING_BYTES)
    }
}

#[cfg(any(test, feature = "test-support"))]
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

#[cfg(any(test, feature = "test-support"))]
impl PendingStore for MemoryStore {
    fn max_batch_bytes(&self) -> usize {
        self.max_bytes
    }

    fn accept(&mut self, generation: u64, batch: &ChatObservationBatch) -> Result<u64, Error> {
        let bytes = batch_bytes(batch)?;
        self.accept_with_len(generation, Arc::new(batch.clone()), bytes)
    }

    fn accept_encoded(
        &mut self,
        generation: u64,
        batch: Arc<ChatObservationBatch>,
        encoded: &[u8],
    ) -> Result<u64, Error> {
        self.accept_with_len(generation, batch, encoded.len())
    }

    fn first(&self) -> Result<Option<PendingObservation>, Error> {
        Ok(self.pending.front().map(|(entry, _)| entry.clone()))
    }

    fn peek_batch(
        &self,
        max_entries: usize,
        max_bytes: usize,
    ) -> Result<Vec<PendingObservation>, Error> {
        if max_entries == 0 {
            return Ok(Vec::new());
        }
        let mut entries = Vec::new();
        let mut total_bytes = 0usize;
        for (entry, bytes) in &self.pending {
            if entries.len() >= max_entries
                || (!entries.is_empty() && total_bytes.saturating_add(*bytes) > max_bytes)
            {
                break;
            }
            total_bytes = total_bytes.saturating_add(*bytes);
            entries.push(entry.clone());
        }
        Ok(entries)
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

#[cfg(any(test, feature = "test-support"))]
impl MemoryStore {
    fn accept_with_len(
        &mut self,
        generation: u64,
        batch: Arc<ChatObservationBatch>,
        bytes: usize,
    ) -> Result<u64, Error> {
        if self.pending.len() >= MAX_PENDING_BATCHES || bytes > self.max_bytes - self.bytes {
            return Err(Error::ChatJournal(LIMIT_REACHED.into()));
        }
        self.latest += 1;
        self.bytes += bytes;
        self.pending.push_back((
            PendingObservation::Memory {
                position: self.latest,
                generation,
                batch,
            },
            bytes,
        ));
        Ok(self.latest)
    }
}

#[cfg(any(test, feature = "test-support"))]
fn batch_bytes(batch: &ChatObservationBatch) -> Result<usize, Error> {
    serde_json::to_vec(batch)
        .map(|payload| payload.len())
        .map_err(|error| Error::ChatJournal(format!("Chat history could not be encoded: {error}")))
}

#[cfg(test)]
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Admission {
    Accepted(u64),
    Busy,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum BatchAdmission {
    Accepted(Vec<u64>),
    Busy,
}

pub(crate) struct DeferredObservationBudget {
    persistence: Arc<Persistence>,
    epoch: u64,
    bytes: usize,
}

impl Drop for DeferredObservationBudget {
    fn drop(&mut self) {
        let mut state = self.persistence.state();
        if state.epoch == self.epoch {
            state.deferred_batches -= 1;
            state.deferred_bytes -= self.bytes;
        }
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
    draining: bool,
    drain_paused: bool,
    drain_runtime: Option<tokio::runtime::Handle>,
    epoch: u64,
    recovering: bool,
    accepted: u64,
    deferred_batches: usize,
    deferred_bytes: usize,
    sub_agent_replies: HashMap<String, SubAgentReply>,
}

struct SubAgentReply {
    owner: u64,
    admitted: bool,
    reply: oneshot::Sender<Result<bool, HostError>>,
}

pub(crate) struct SubAgentReplyLifetime {
    persistence: Weak<Persistence>,
    owner: u64,
}

impl Drop for SubAgentReplyLifetime {
    fn drop(&mut self) {
        if let Some(persistence) = self.persistence.upgrade() {
            persistence.stop_sub_agent_replies(self.owner);
        }
    }
}

struct DrainWorker {
    persistence: Arc<Persistence>,
    // Drop the journal reference before reporting that the worker is finished.
    _completion: DrainCompletion,
}

struct DrainCompletion(watch::Sender<usize>);

impl Drop for DrainCompletion {
    fn drop(&mut self) {
        self.0.send_modify(|workers| *workers -= 1);
    }
}

pub(crate) struct Persistence {
    // Take the store before state when an operation needs both. SQLite calls keep
    // the journal binding serialized without holding the drain state lock.
    store: Mutex<Box<dyn PendingStore>>,
    watched_workspace: Mutex<Option<Arc<WorkspaceBinding>>>,
    max_batch_bytes: usize,
    state: Mutex<State>,
    active_drains: watch::Sender<usize>,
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
        let watched_workspace = store.workspace_binding();
        Arc::new(Self {
            max_batch_bytes: store.max_batch_bytes(),
            store: Mutex::new(store),
            watched_workspace: Mutex::new(watched_workspace),
            state: Mutex::new(State {
                draining: false,
                drain_paused: false,
                drain_runtime: None,
                epoch: 0,
                recovering: false,
                accepted: 0,
                deferred_batches: 0,
                deferred_bytes: 0,
                sub_agent_replies: HashMap::new(),
            }),
            active_drains: watch::channel(0).0,
            confirmation: watch::channel(Confirmation::default()).0,
            open,
            receipt_reader,
            lifecycle,
        })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn store(&self) -> MutexGuard<'_, Box<dyn PendingStore>> {
        self.store.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn confirmations(&self) -> watch::Receiver<Confirmation> {
        self.confirmation.subscribe()
    }

    pub(crate) fn sub_agent_reply_lifetime(self: &Arc<Self>, owner: u64) -> SubAgentReplyLifetime {
        SubAgentReplyLifetime {
            persistence: Arc::downgrade(self),
            owner,
        }
    }

    pub(crate) fn sub_agent_reply(
        &self,
        owner: u64,
        id: String,
    ) -> oneshot::Receiver<Result<bool, HostError>> {
        let (reply, result) = oneshot::channel();
        let mut state = self.state();
        let confirmation = self.confirmation.borrow();
        if let Some(error) = confirmation
            .failure
            .as_ref()
            .or(confirmation.admission_failure.as_ref())
        {
            let _ = reply.send(Err(HostError::StorageFailed(error.clone())));
        } else {
            state.sub_agent_replies.insert(
                id,
                SubAgentReply {
                    owner,
                    admitted: false,
                    reply,
                },
            );
        }
        result
    }

    pub(crate) fn discard_sub_agent_reply(&self, id: &str) {
        self.state().sub_agent_replies.remove(id);
    }

    pub(crate) fn stop_sub_agent_replies(&self, owner: u64) {
        for (_, pending) in self
            .state()
            .sub_agent_replies
            .extract_if(|_, pending| pending.owner == owner)
        {
            let _ = pending.reply.send(Err(HostError::Quitting));
        }
    }

    pub(crate) fn fail_unadmitted_sub_agent_replies(&self, owner: u64, error: &str) {
        for (_, pending) in self
            .state()
            .sub_agent_replies
            .extract_if(|_, pending| pending.owner == owner && !pending.admitted)
        {
            let _ = pending
                .reply
                .send(Err(HostError::StorageFailed(error.to_owned())));
        }
    }

    #[cfg(test)]
    pub(crate) fn try_accept(
        self: &Arc<Self>,
        generation: u64,
        batch: Arc<ChatObservationBatch>,
        encoded: Option<&[u8]>,
    ) -> Result<Admission, String> {
        let result = self.try_accept_batch(generation, batch.clone(), encoded);
        if let Err(error) = &result {
            let mut replies = self.state();
            for id in batch.sub_agent_reply_ids() {
                if let Some(pending) = replies.sub_agent_replies.remove(id) {
                    let _ = pending
                        .reply
                        .send(Err(HostError::StorageFailed(error.clone())));
                }
            }
        }
        result
    }

    #[cfg(test)]
    fn try_accept_batch(
        self: &Arc<Self>,
        generation: u64,
        batch: Arc<ChatObservationBatch>,
        encoded: Option<&[u8]>,
    ) -> Result<Admission, String> {
        if generation != self.lifecycle.workspace_generation() {
            return Err(WORKSPACE_CHANGED.into());
        }
        let mut store = match self.store.try_lock() {
            Ok(store) => store,
            Err(TryLockError::Poisoned(error)) => error.into_inner(),
            Err(TryLockError::WouldBlock) => return Ok(Admission::Busy),
        };
        if generation != self.lifecycle.workspace_generation() {
            return Err(WORKSPACE_CHANGED.into());
        }
        {
            let report = self.confirmation.borrow();
            if let Some(error) = report
                .failure
                .as_ref()
                .or(report.admission_failure.as_ref())
            {
                return Err(error.clone());
            }
        }
        let accepted = match encoded {
            Some(bytes) => store.accept_encoded(generation, batch.clone(), bytes),
            None => store.accept(generation, &batch),
        };
        let position = match accepted {
            Ok(position) => position,
            Err(error) if error.kind() == FailureKind::WorkspaceLocked => {
                return Ok(Admission::Busy);
            }
            Err(error) => return Err(self.fail_admission(&batch, &error)),
        };
        let mut state = self.state();
        state.accepted = position;
        for id in batch.sub_agent_reply_ids() {
            if let Some(pending) = state.sub_agent_replies.get_mut(id) {
                pending.admitted = true;
            }
        }
        self.start(&mut state);
        Ok(Admission::Accepted(position))
    }

    pub(crate) fn try_accept_many(
        self: &Arc<Self>,
        generation: u64,
        entries: Vec<EncodedBatch>,
    ) -> Result<BatchAdmission, String> {
        let result = self.try_accept_many_batches(generation, &entries);
        if let Err(error) = &result {
            let mut replies = self.state();
            for (batch, _) in &entries {
                for id in batch.sub_agent_reply_ids() {
                    if let Some(pending) = replies.sub_agent_replies.remove(id) {
                        let _ = pending
                            .reply
                            .send(Err(HostError::StorageFailed(error.clone())));
                    }
                }
            }
        }
        result
    }

    fn try_accept_many_batches(
        self: &Arc<Self>,
        generation: u64,
        entries: &[EncodedBatch],
    ) -> Result<BatchAdmission, String> {
        let Some((first_batch, _)) = entries.first() else {
            return Ok(BatchAdmission::Accepted(Vec::new()));
        };
        if generation != self.lifecycle.workspace_generation() {
            return Err(WORKSPACE_CHANGED.into());
        }
        let mut store = match self.store.try_lock() {
            Ok(store) => store,
            Err(TryLockError::Poisoned(error)) => error.into_inner(),
            Err(TryLockError::WouldBlock) => return Ok(BatchAdmission::Busy),
        };
        if generation != self.lifecycle.workspace_generation() {
            return Err(WORKSPACE_CHANGED.into());
        }
        {
            let report = self.confirmation.borrow();
            if let Some(error) = report
                .failure
                .as_ref()
                .or(report.admission_failure.as_ref())
            {
                return Err(error.clone());
            }
        }
        let positions = match store.accept_encoded_batch(generation, entries) {
            Ok(positions) => positions,
            Err(error) if error.kind() == FailureKind::WorkspaceLocked => {
                return Ok(BatchAdmission::Busy);
            }
            Err(error) => return Err(self.fail_admission(first_batch, &error)),
        };
        if let Some(&last_position) = positions.last() {
            let mut state = self.state();
            state.accepted = last_position;
            for (batch, _) in entries.iter().take(positions.len()) {
                for id in batch.sub_agent_reply_ids() {
                    if let Some(pending) = state.sub_agent_replies.get_mut(id) {
                        pending.admitted = true;
                    }
                }
            }
            self.start(&mut state);
        }
        Ok(BatchAdmission::Accepted(positions))
    }

    pub(crate) fn recovery_batch_limit(&self) -> usize {
        self.max_batch_bytes.min(MAX_PENDING_BYTES)
    }

    pub(crate) fn reserve_deferred(
        self: &Arc<Self>,
        generation: u64,
        batch: &ChatObservationBatch,
    ) -> Result<(DeferredObservationBudget, Arc<[u8]>), String> {
        let encoded: Arc<[u8]> = serde_json::to_vec(batch)
            .map_err(|error| format!("Chat history could not be encoded: {error}"))?
            .into();
        let bytes = encoded.len();
        let mut state = self.state();
        if generation != self.lifecycle.workspace_generation() {
            return Err(WORKSPACE_CHANGED.into());
        }
        // A batch larger than the entire store can never be retried. Refuse
        // it before it can hold later recovery records behind it.
        if bytes > self.max_batch_bytes {
            drop(state);
            return Err(self.fail_admission(batch, &Error::ChatJournal(LIMIT_REACHED.into())));
        }
        if state.deferred_batches >= MAX_PENDING_BATCHES
            || bytes > MAX_PENDING_BYTES - state.deferred_bytes
        {
            return Err(LIMIT_REACHED.into());
        }
        state.deferred_batches += 1;
        state.deferred_bytes += bytes;
        Ok((
            DeferredObservationBudget {
                persistence: self.clone(),
                epoch: state.epoch,
                bytes,
            },
            encoded,
        ))
    }

    fn fail_admission(&self, batch: &ChatObservationBatch, error: &Error) -> String {
        tracing::error!(
            chat_id = %batch.chat_id,
            error_kind = error.diagnostic_name(),
            "chat observation was not accepted"
        );
        let detail = error.to_string();
        self.confirmation
            .send_modify(|report| report.admission_failure = Some(detail.clone()));
        detail
    }

    pub(crate) fn retry(self: &Arc<Self>) {
        let mut state = self.state();
        self.confirmation
            .send_modify(|report| report.failure = None);
        self.start(&mut state);
    }

    pub(crate) fn retry_admission(&self) -> Result<(), String> {
        if self.confirmation.borrow().admission_failure.is_some() {
            let mut store = self.store();
            store.check_writable().map_err(|error| error.to_string())?;
            self.confirmation
                .send_modify(|report| report.admission_failure = None);
        }
        Ok(())
    }

    pub(crate) async fn pause_drain(&self) {
        {
            let mut state = self.state();
            state.drain_paused = true;
            // An installer handoff can cancel from a synchronous thread on any platform.
            state.drain_runtime = Some(tokio::runtime::Handle::current());
        }
        let _ = self
            .active_drains
            .subscribe()
            .wait_for(|workers| *workers == 0)
            .await;
    }

    pub(crate) fn resume_drain(self: &Arc<Self>) {
        let mut state = self.state();
        state.drain_paused = false;
        let report = self.confirmation.borrow();
        if let Some(runtime) = state.drain_runtime.take()
            && state.accepted > report.committed
            && report.failure.is_none()
        {
            let _entered = runtime.enter();
            self.start(&mut state);
        }
    }

    fn start(self: &Arc<Self>, state: &mut State) {
        if !state.draining && !state.drain_paused {
            state.draining = true;
            self.active_drains.send_modify(|workers| *workers += 1);
            let worker = DrainWorker {
                persistence: self.clone(),
                _completion: DrainCompletion(self.active_drains.clone()),
            };
            let epoch = state.epoch;
            tokio::spawn(async move {
                worker.persistence.drain(epoch).await;
                drop(worker);
            });
        }
    }

    fn continue_drain(&self, epoch: u64) -> bool {
        let mut state = self.state();
        if state.epoch != epoch {
            return false;
        }
        if state.drain_paused {
            state.draining = false;
            return false;
        }
        true
    }

    fn fail(&self, state: &mut State, error: String) {
        state.draining = false;
        for (_, pending) in state.sub_agent_replies.drain() {
            let _ = pending
                .reply
                .send(Err(HostError::StorageFailed(error.clone())));
        }
        self.confirmation.send_modify(|report| {
            report.waiting_for_workspace = false;
            report.failure = Some(error);
        });
    }

    async fn drain(self: &Arc<Self>, epoch: u64) {
        let mut next_entries: Vec<PendingObservation> = Vec::new();
        let mut waiting: Option<Instant> = None;
        loop {
            if !self.continue_drain(epoch) {
                return;
            }
            let initial = std::mem::take(&mut next_entries);
            let persistence = self.clone();
            let step =
                tokio::task::spawn_blocking(move || persistence.drain_batch(initial, epoch)).await;
            let step = match step {
                Ok(step) => step,
                Err(error) => {
                    let mut state = self.state();
                    if state.epoch == epoch {
                        self.fail(&mut state, error.to_string());
                    }
                    return;
                }
            };
            match step {
                DrainStep::Done { confirmed, span } => {
                    if confirmed && let Some(started) = waiting.take() {
                        let log_resumed = || {
                            tracing::info!(
                                wait_ms = started.elapsed().as_millis(),
                                pending_batches = 0u64,
                                "chat save resumed"
                            );
                        };
                        if let Some(span) = span {
                            span.in_scope(log_resumed);
                        } else {
                            log_resumed();
                        }
                    }
                    return;
                }
                DrainStep::Continue {
                    next,
                    remaining,
                    span,
                } => {
                    if let Some(started) = waiting.take() {
                        span.in_scope(|| {
                            tracing::info!(
                                wait_ms = started.elapsed().as_millis(),
                                pending_batches = remaining,
                                "chat save resumed"
                            )
                        });
                    }
                    next_entries = next;
                }
                DrainStep::PollLocked => {
                    sleep(WORKSPACE_RETRY).await;
                }
                DrainStep::ApplyLocked {
                    entries,
                    operation,
                    span,
                } => {
                    {
                        let state = self.state();
                        if state.epoch != epoch {
                            return;
                        }
                        let position = entries.first().map_or(0, PendingObservation::position);
                        self.record_wait(&mut waiting, &state, &span, operation, position);
                    }
                    next_entries = entries;
                    sleep(WORKSPACE_RETRY).await;
                }
                DrainStep::ConfirmLocked { entries, span } => {
                    {
                        let state = self.state();
                        if state.epoch != epoch {
                            return;
                        }
                        let position = entries.first().map_or(0, PendingObservation::position);
                        self.record_wait(&mut waiting, &state, &span, "confirm", position);
                    }
                    sleep(WORKSPACE_RETRY).await;
                    match self
                        .confirm_pending(entries, &mut waiting, span, epoch)
                        .await
                    {
                        ApplyNext::Next(next) => {
                            next_entries = next;
                        }
                        ApplyNext::Poll => {}
                        ApplyNext::Done => return,
                    }
                }
                DrainStep::Failed {
                    operation,
                    error,
                    span,
                } => {
                    let log_failure = || match operation {
                        "poll" => tracing::error!(
                            error_kind = error.diagnostic_name(),
                            "chat backlog could not be read"
                        ),
                        "confirm" => tracing::error!(
                            error_kind = error.diagnostic_name(),
                            "chat journal could not confirm the saved batch"
                        ),
                        _ => tracing::error!(
                            operation,
                            error_kind = error.diagnostic_name(),
                            "chat save failed"
                        ),
                    };
                    if let Some(span) = span {
                        span.in_scope(log_failure);
                    } else {
                        log_failure();
                    }
                    let mut state = self.state();
                    if state.epoch == epoch {
                        self.fail(&mut state, error.to_string());
                    }
                    return;
                }
            }
        }
    }

    fn drain_batch(self: &Arc<Self>, initial: Vec<PendingObservation>, epoch: u64) -> DrainStep {
        let entries = if !initial.is_empty() {
            initial
        } else {
            let store = self.store();
            if !self.continue_drain(epoch) {
                return DrainStep::Done {
                    confirmed: false,
                    span: None,
                };
            }
            match store.peek_batch(MAX_DRAIN_BATCH_ENTRIES, MAX_DRAIN_BATCH_BYTES) {
                Ok(entries) if !entries.is_empty() => entries,
                Ok(_) => {
                    // Serialize the idle transition with acceptance, so a newly
                    // accepted batch always sees a drain running or starts one.
                    self.state().draining = false;
                    return DrainStep::Done {
                        confirmed: false,
                        span: None,
                    };
                }
                Err(error) if error.kind() == FailureKind::WorkspaceLocked => {
                    return DrainStep::PollLocked;
                }
                Err(error) => {
                    return DrainStep::Failed {
                        operation: "poll",
                        error,
                        span: None,
                    };
                }
            }
        };
        let Some(first) = entries.first() else {
            return DrainStep::Done {
                confirmed: false,
                span: None,
            };
        };
        let span = tracing::debug_span!(
            parent: None,
            "apply_chat_observations",
            chat_id = %first.batch().chat_id,
            position = first.position()
        );
        span.clone().in_scope(|| {
            let mut workspace = match (self.open)() {
                Ok(workspace) => workspace,
                Err(error) if error.kind() == FailureKind::WorkspaceLocked => {
                    return DrainStep::ApplyLocked {
                        entries,
                        operation: "checkout",
                        span,
                    };
                }
                Err(error) => {
                    return DrainStep::Failed {
                        operation: "checkout",
                        error,
                        span: Some(span),
                    };
                }
            };
            if !self.continue_drain(epoch) {
                return DrainStep::Done {
                    confirmed: false,
                    span: Some(span),
                };
            }
            let replies =
                match PendingObservation::apply_batch(&entries, &mut workspace, &self.lifecycle) {
                    Ok(replies) => replies,
                    Err(error) if error.kind() == FailureKind::WorkspaceLocked => {
                        return DrainStep::ApplyLocked {
                            entries,
                            operation: "apply",
                            span,
                        };
                    }
                    Err(error) => {
                        return DrainStep::Failed {
                            operation: "apply",
                            error,
                            span: Some(span),
                        };
                    }
                };
            drop(workspace);
            {
                let mut state = self.state();
                if state.epoch != epoch {
                    return DrainStep::Done {
                        confirmed: false,
                        span: Some(span),
                    };
                }
                for (id, accepted) in replies {
                    if let Some(pending) = state.sub_agent_replies.remove(&id) {
                        let _ = pending.reply.send(Ok(accepted));
                    }
                }
            }
            let last_position = entries.last().map_or(0, PendingObservation::position);
            let (more, remaining, next) = {
                let mut store = self.store();
                if !self.continue_drain(epoch) {
                    return DrainStep::Done {
                        confirmed: false,
                        span: Some(span),
                    };
                }
                if let Err(error) = store.committed_batch(&entries) {
                    if error.kind() == FailureKind::WorkspaceLocked {
                        return DrainStep::ConfirmLocked { entries, span };
                    }
                    return DrainStep::Failed {
                        operation: "confirm",
                        error,
                        span: Some(span),
                    };
                }
                // An append updates accepted and starts the drain under `state`.
                // Holding `store` serializes the idle transition, and releasing
                // `state` before peeking keeps SQLite calls off the state lock.
                let (more, remaining) = {
                    let mut state = self.state();
                    if state.epoch != epoch {
                        return DrainStep::Done {
                            confirmed: true,
                            span: Some(span),
                        };
                    }
                    let more = state.accepted > last_position && !state.drain_paused;
                    let remaining = state.accepted.saturating_sub(last_position);
                    state.draining = more;
                    self.confirmation.send_modify(|report| {
                        report.committed = last_position;
                        report.waiting_for_workspace = false;
                        report.failure = None;
                    });
                    (more, remaining)
                };
                let next = if more {
                    store
                        .peek_batch(MAX_DRAIN_BATCH_ENTRIES, MAX_DRAIN_BATCH_BYTES)
                        .unwrap_or_default()
                } else {
                    Vec::new()
                };
                (more, remaining, next)
            };
            if !more {
                DrainStep::Done {
                    confirmed: true,
                    span: Some(span),
                }
            } else {
                DrainStep::Continue {
                    next,
                    remaining,
                    span,
                }
            }
        })
    }

    pub(crate) fn needs_rebind(&self) -> Result<bool, Error> {
        if self.state().recovering {
            return Ok(true);
        }
        let binding = self
            .watched_workspace
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        match binding {
            Some(binding) => Ok(!binding.still_at_path()?),
            None => Ok(!self.store().workspace_still_at_path()?),
        }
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
        let binding = self
            .watched_workspace
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let matches = match binding {
            Some(binding) => binding.matches_workspace(workspace)?,
            None => self.store().matches_workspace(workspace)?,
        };
        if matches && self.lifecycle.workspace_generation() == generation {
            Ok(())
        } else {
            Err(Error::ChatJournal(WORKSPACE_CHANGED.into()))
        }
    }

    pub(crate) fn resume_on_workspace(&self, workspace: &mut Workspace) -> Result<(), Error> {
        let mut store = self.store();
        if !store.matches_workspace(workspace)? {
            {
                let mut state = self.state();
                state.epoch += 1;
                state.draining = false;
                state.recovering = true;
                state.accepted = 0;
                state.deferred_batches = 0;
                state.deferred_bytes = 0;
                for (_, pending) in state.sub_agent_replies.drain() {
                    let _ = pending
                        .reply
                        .send(Err(HostError::StorageFailed(WORKSPACE_CHANGED.into())));
                }
            }
            store.rebind(workspace)?;
            *self
                .watched_workspace
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = store.workspace_binding();
        }
        if self.state().recovering {
            replay_before_reconciliation(workspace, store.as_mut(), &self.lifecycle)?;
            self.state().recovering = false;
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

    async fn confirm_pending(
        self: &Arc<Self>,
        entries: Vec<PendingObservation>,
        waiting: &mut Option<Instant>,
        span: tracing::Span,
        epoch: u64,
    ) -> ApplyNext {
        let first_position = entries.first().map_or(0, PendingObservation::position);
        let last_position = entries.last().map_or(0, PendingObservation::position);
        // The Workspace receipt has committed. Retry the same journal entries,
        // allowing a replacement to advance the epoch between attempts.
        loop {
            let persistence = self.clone();
            let pending = entries.clone();
            let confirmation = tokio::task::spawn_blocking(move || {
                let mut store = persistence.store();
                if !persistence.continue_drain(epoch) {
                    return Ok::<_, Error>(ConfirmOutcome::Stopped);
                }
                store.committed_batch(&pending)?;
                // An append updates accepted and starts the drain under `state`.
                // Holding `store` serializes the idle transition, and releasing
                // `state` before peeking keeps SQLite calls off the state lock.
                let (more, remaining) = {
                    let mut state = persistence.state();
                    if state.epoch != epoch {
                        return Ok(ConfirmOutcome::Stopped);
                    }
                    let more = state.accepted > last_position && !state.drain_paused;
                    let remaining = state.accepted.saturating_sub(last_position);
                    state.draining = more;
                    persistence.confirmation.send_modify(|report| {
                        report.committed = last_position;
                        report.waiting_for_workspace = false;
                        report.failure = None;
                    });
                    (more, remaining)
                };
                let next = if more {
                    store
                        .peek_batch(MAX_DRAIN_BATCH_ENTRIES, MAX_DRAIN_BATCH_BYTES)
                        .unwrap_or_default()
                } else {
                    Vec::new()
                };
                Ok(ConfirmOutcome::Confirmed {
                    more,
                    remaining,
                    next,
                })
            })
            .instrument(span.clone())
            .await;
            match confirmation {
                Ok(Ok(ConfirmOutcome::Confirmed {
                    more,
                    remaining,
                    next,
                })) => {
                    if let Some(started) = waiting.take() {
                        span.in_scope(|| {
                            tracing::info!(
                                wait_ms = started.elapsed().as_millis(),
                                pending_batches = remaining,
                                "chat save resumed"
                            )
                        });
                    }
                    return match (more, next.is_empty()) {
                        (false, _) => ApplyNext::Done,
                        (true, false) => ApplyNext::Next(next),
                        (true, true) => ApplyNext::Poll,
                    };
                }
                Ok(Ok(ConfirmOutcome::Stopped)) => return ApplyNext::Done,
                Ok(Err(error)) if error.kind() == FailureKind::WorkspaceLocked => {
                    let state = self.state();
                    if state.epoch != epoch {
                        return ApplyNext::Done;
                    }
                    self.record_wait(waiting, &state, &span, "confirm", first_position);
                }
                Ok(Err(error)) => {
                    let mut state = self.state();
                    if state.epoch == epoch {
                        span.in_scope(|| {
                            tracing::error!(
                                error_kind = error.diagnostic_name(),
                                "chat journal could not confirm the saved batch"
                            )
                        });
                        self.fail(&mut state, error.to_string());
                    }
                    return ApplyNext::Done;
                }
                Err(error) => {
                    let mut state = self.state();
                    if state.epoch == epoch {
                        self.fail(&mut state, error.to_string());
                    }
                    return ApplyNext::Done;
                }
            }
            sleep(WORKSPACE_RETRY).await;
        }
    }
}

enum DrainStep {
    Done {
        confirmed: bool,
        span: Option<tracing::Span>,
    },
    Continue {
        next: Vec<PendingObservation>,
        remaining: u64,
        span: tracing::Span,
    },
    PollLocked,
    ApplyLocked {
        entries: Vec<PendingObservation>,
        operation: &'static str,
        span: tracing::Span,
    },
    ConfirmLocked {
        entries: Vec<PendingObservation>,
        span: tracing::Span,
    },
    Failed {
        operation: &'static str,
        error: Error,
        span: Option<tracing::Span>,
    },
}

enum ApplyNext {
    Next(Vec<PendingObservation>),
    Poll,
    Done,
}

enum ConfirmOutcome {
    Stopped,
    Confirmed {
        more: bool,
        remaining: u64,
        next: Vec<PendingObservation>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::{Connection, OpenFlags};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use ticketd_core::{ChatJournalCutoff, ChatObservation, NewChat, WorkspaceSession};
    use tokio::sync::oneshot;
    use tokio::time::timeout;

    #[tokio::test]
    async fn pending_sub_agent_replies_end_on_admission_failure_retirement_or_apply_failure() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        drop(Workspace::open(&path).unwrap());
        let session = WorkspaceSession::for_file(&path).unwrap();
        let receipt_reader = session.workspace().unwrap().chat_receipt_reader();
        let persistence = Persistence::new(
            Arc::new(move || session.workspace()),
            Arc::new(HostLifecycle::default()),
            receipt_reader,
            Box::new(MemoryStore::default()),
        );
        let retiring = persistence.sub_agent_reply_lifetime(1);
        let refused = persistence.sub_agent_reply(1, "not-admitted".into());
        let mut admitted = persistence.sub_agent_reply(1, "admitted".into());
        let applying = persistence.sub_agent_reply(2, "applying".into());
        persistence
            .state()
            .sub_agent_replies
            .get_mut("admitted")
            .unwrap()
            .admitted = true;

        persistence.fail_unadmitted_sub_agent_replies(1, "admission failed");
        assert!(
            matches!(refused.await.unwrap(), Err(HostError::StorageFailed(reason))
            if reason == "admission failed")
        );
        assert!(matches!(
            admitted.try_recv(),
            Err(oneshot::error::TryRecvError::Empty)
        ));

        drop(retiring);
        assert!(matches!(admitted.await.unwrap(), Err(HostError::Quitting)));
        persistence.fail(&mut persistence.state(), "apply failed".into());
        assert!(
            matches!(applying.await.unwrap(), Err(HostError::StorageFailed(reason))
            if reason == "apply failed")
        );
        assert!(persistence.state().sub_agent_replies.is_empty());
    }

    #[tokio::test]
    async fn a_sidecar_reader_delays_confirmation_and_admission_without_losing_either_batch() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let mut workspace = Workspace::open(&path).unwrap();
        let mut create_chat = || {
            workspace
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
                .unwrap()
                .id
        };
        let first_chat = create_chat();
        let second_chat = create_chat();
        let session = WorkspaceSession::for_file(&path).unwrap();
        let receipt_reader = session.workspace().unwrap().chat_receipt_reader();
        let sidecar = path.with_extension("sqlite3.chat-journal.sqlite3");
        let (reading, reader) = oneshot::channel();
        let reading = Mutex::new(Some(reading));
        let runtime_thread = std::thread::current().id();
        let store = DurableStore::open(
            &workspace,
            1024,
            Some(Box::new(move |_| {
                assert_ne!(std::thread::current().id(), runtime_thread);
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
        let batch = |chat: &str, id: &str| {
            Arc::new(ChatObservationBatch::new(
                chat.to_owned(),
                vec![ChatObservation::Notice {
                    notice_id: id.into(),
                    text: id.into(),
                    from_harness: true,
                }],
            ))
        };
        let Admission::Accepted(first) = persistence
            .try_accept(0, batch(&first_chat, "first"), None)
            .unwrap()
        else {
            panic!("the journal is available for the first batch");
        };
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
        let later = batch(&second_chat, "later");
        assert_eq!(
            persistence.try_accept(0, later.clone(), None).unwrap(),
            Admission::Busy
        );
        assert!(confirmations.borrow().admission_failure.is_none());
        assert_eq!(persistence.state().accepted, first);

        // A permanent admission failure must survive the unrelated confirmation.
        let oversized = batch(&second_chat, &"x".repeat(1024));
        let failure = timeout(Duration::from_secs(10), async {
            loop {
                match persistence.try_accept(0, oversized.clone(), None) {
                    Ok(Admission::Busy) => tokio::task::yield_now().await,
                    Ok(Admission::Accepted(_)) => panic!("an oversized batch cannot be accepted"),
                    Err(error) => break error,
                }
            }
        })
        .await
        .unwrap();
        assert_eq!(failure, LIMIT_REACHED);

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
            assert_eq!(committed.admission_failure.as_deref(), Some(LIMIT_REACHED));
        }
        assert_eq!(opens.load(Ordering::Relaxed), 1);
        persistence.retry_admission().unwrap();
        let later = timeout(Duration::from_secs(10), async {
            loop {
                match persistence.try_accept(0, later.clone(), None).unwrap() {
                    Admission::Accepted(position) => break position,
                    Admission::Busy => tokio::task::yield_now().await,
                }
            }
        })
        .await
        .unwrap();
        assert_eq!(later, first + 1);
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

    #[tokio::test]
    async fn a_paused_drain_releases_the_journal_with_accepted_history_still_pending() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let mut workspace = Workspace::open(&path).unwrap();
        let session = WorkspaceSession::for_file(&path).unwrap();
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
        let store = DurableStore::open(&workspace, MAX_PENDING_BYTES, None).unwrap();
        let receipt_reader = session.workspace().unwrap().chat_receipt_reader();
        let persistence = Persistence::new(
            Arc::new(move || session.workspace()),
            Arc::new(HostLifecycle::default()),
            receipt_reader,
            Box::new(store),
        );
        let writer = Connection::open(&path).unwrap();
        writer.execute_batch("BEGIN IMMEDIATE").unwrap();
        let batch = Arc::new(ChatObservationBatch::new(
            chat.id,
            vec![ChatObservation::Notice {
                notice_id: "pending".into(),
                text: "pending".into(),
                from_harness: true,
            }],
        ));
        let Admission::Accepted(position) = persistence.try_accept(0, batch, None).unwrap() else {
            panic!("the local journal can record history while the Workspace is busy");
        };
        let mut confirmations = persistence.confirmations();
        {
            let waiting = timeout(
                Duration::from_secs(10),
                confirmations.wait_for(|report| report.waiting_for_workspace),
            )
            .await
            .unwrap()
            .unwrap();
            assert!(waiting.committed < position);
        }

        timeout(Duration::from_secs(5), persistence.pause_drain())
            .await
            .unwrap();
        drop(persistence);

        let journal = ChatJournal::open(&workspace, MAX_PENDING_BYTES).unwrap();
        assert_eq!(journal.first().unwrap().unwrap().position(), position);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn try_accept_rejects_an_externally_replaced_directory_before_generation_refresh() {
        let dir = tempfile::tempdir().unwrap();
        let live = dir.path().join("live");
        let staged = dir.path().join("staged");
        let retired = dir.path().join("retired");
        std::fs::create_dir(&live).unwrap();
        std::fs::create_dir(&staged).unwrap();

        let path = live.join("workspace.sqlite3");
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
        let store = DurableStore::open(&workspace, MAX_PENDING_BYTES, None).unwrap();
        drop(workspace);

        let staged_path = staged.join("workspace.sqlite3");
        let replacement = Workspace::open(&staged_path).unwrap();
        ChatJournal::open(&replacement, MAX_PENDING_BYTES).unwrap();
        drop(replacement);
        let receipt_reader = WorkspaceSession::for_file(&staged_path)
            .unwrap()
            .workspace()
            .unwrap()
            .chat_receipt_reader();
        std::fs::rename(&live, &retired).unwrap();
        std::fs::rename(&staged, &live).unwrap();

        let persistence = Persistence::new(
            Arc::new({
                let path = path.clone();
                move || WorkspaceSession::for_file(&path)?.workspace()
            }),
            Arc::new(HostLifecycle::default()),
            receipt_reader,
            Box::new(store),
        );
        let batch = Arc::new(ChatObservationBatch::new(
            chat.id,
            vec![ChatObservation::Notice {
                notice_id: "after-swap".into(),
                text: "Must not land in retired sidecar".into(),
                from_harness: true,
            }],
        ));
        // Workspace generation has not been refreshed yet; try_accept must still refuse it.
        let error = persistence.try_accept(0, batch, None).unwrap_err();
        assert!(error.contains("local Chat journal"), "{error}");
        assert!(
            persistence
                .confirmations()
                .borrow()
                .admission_failure
                .is_some()
        );
        assert_eq!(ChatJournalCutoff::capture(&path).unwrap().accepted(), 0);
        let retired_sidecar =
            Connection::open(retired.join("workspace.sqlite3.chat-journal.sqlite3")).unwrap();
        let retired_rows: i64 = retired_sidecar
            .query_row(
                "SELECT count(*) FROM chat_pending_observations",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(retired_rows, 0);
    }
}
