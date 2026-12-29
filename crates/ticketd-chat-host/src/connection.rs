//! Shared lifecycle, transmission and reply tracking for the Harness transports.

use std::borrow::Borrow;
use std::collections::{HashMap, VecDeque};
use std::hash::Hash;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::BufReader;
use tokio::sync::{Mutex as AsyncMutex, mpsc, oneshot};
use tokio::time::{Instant, timeout, timeout_at};

use crate::stdio::{
    ChildProcess, Io, Line, Reader, StderrTail, Writer, close_outcome, read_line, runtime_lost,
    write_bounded,
};
use crate::{
    CloseOutcome, EVENT_BUFFER, EventKind, Harness, PromptAdmission, Refusal, RuntimeEvent,
    RuntimeGeneration, WRITE_TIMEOUT,
};

pub(crate) const MAX_FRAME_BYTES: usize = 8 * 1024 * 1024;
/// Bound backpressure because the reader is also responsible for command replies.
pub(crate) const EVENT_BUFFER_GRACE: Duration = Duration::from_secs(1);
pub(crate) const MAX_TOMBSTONES: usize = 64;

pub(crate) enum WriteFailure {
    /// A check failed before the frame was written.
    Refused(Refusal),
    /// A frame may have been written in part or the process went away.
    Lost,
}

pub(crate) struct Connection {
    generation: RuntimeGeneration,
    stdin: AsyncMutex<Option<Writer>>,
    child: AsyncMutex<Box<dyn ChildProcess>>,
    stderr: StderrTail,
}

impl Connection {
    pub(crate) fn new(io: Io, generation: RuntimeGeneration, harness: Harness) -> (Self, Reader) {
        let stderr = StderrTail::default();
        if let Some(pipe) = io.stderr {
            stderr.clone().spawn_drain(pipe, harness);
        }
        let connection = Self {
            generation,
            stdin: AsyncMutex::new(Some(io.stdin)),
            child: AsyncMutex::new(io.child),
            stderr,
        };
        (connection, io.stdout)
    }

    pub(crate) fn generation(&self) -> RuntimeGeneration {
        self.generation
    }

    pub(crate) fn stderr(&self) -> String {
        self.stderr.snapshot()
    }

    pub(crate) fn readable_stderr(&self) -> String {
        self.stderr.readable()
    }

    pub(crate) fn event(&self, kind: EventKind) -> RuntimeEvent {
        RuntimeEvent {
            generation: self.generation,
            kind,
        }
    }

    /// Check admission and protocol state under the writer lock, then write the
    /// entire batch under one deadline.
    pub(crate) async fn write_checked<T, Frames: IntoIterator<Item = Vec<u8>>>(
        &self,
        prepare: impl FnOnce() -> Result<(Frames, T), Refusal>,
        admission: Option<PromptAdmission>,
    ) -> Result<T, WriteFailure> {
        let mut stdin = self.stdin.lock().await;
        let (mut first, _prompt) = match admission {
            Some(PromptAdmission::Chat(chat)) => {
                chat.before_prepare().map_err(WriteFailure::Refused)?;
                (Some(chat), None)
            }
            Some(PromptAdmission::Automation(run)) => {
                let guard = run.fence.clone().lock_owned().await;
                run.check_owner().map_err(WriteFailure::Refused)?;
                if let Some(chat) = &run.chat {
                    chat.before_prepare().map_err(WriteFailure::Refused)?;
                }
                (run.chat, Some(guard))
            }
            None => (None, None),
        };
        let (frames, prepared) = prepare().map_err(WriteFailure::Refused)?;
        let deadline = Instant::now() + WRITE_TIMEOUT;
        for frame in frames {
            let remaining = deadline.saturating_duration_since(Instant::now());
            write_bounded(
                &mut stdin,
                &self.child,
                &frame,
                remaining,
                first.take().as_deref(),
            )
            .await?;
        }
        Ok(prepared)
    }

    pub(crate) async fn close(&self, bound: Duration, who: &str, may_run: &str) -> CloseOutcome {
        close_outcome(&self.stdin, &self.child, bound, who, may_run).await
    }

    pub(crate) fn close_on_drop(&self) {
        if let Ok(mut stdin) = self.stdin.try_lock() {
            *stdin = None;
        }
    }
}

pub(crate) enum NextFrame {
    Continue,
    CloseInput,
    Lost(&'static str),
}

/// Interpret a complete line in protocol order. Protocols decide when to resolve
/// replies and how to form follow-up commands.
pub(crate) trait Protocol: Send + Sync + 'static {
    type FollowUp: Send;

    fn connection(&self) -> &Connection;
    fn apply_line(
        self: &Arc<Self>,
        line: Line,
        delivery: &EventDelivery<'_>,
    ) -> (Option<Vec<EventKind>>, Self::FollowUp);
    fn after_delivery(self: &Arc<Self>, follow_up: Self::FollowUp) -> NextFrame;
    fn disconnect(&self, tail: &mut Vec<EventKind>) -> bool;
}

pub(crate) struct EventDelivery<'a> {
    connection: &'a Connection,
    events: &'a mpsc::Sender<RuntimeEvent>,
}

impl EventDelivery<'_> {
    /// Deliver immediately while the protocol state is coherent. If the channel
    /// fills, return the batch so the reader can wait without the state lock.
    pub(crate) fn offer(&self, events: Vec<EventKind>) -> Option<Vec<EventKind>> {
        match self.events.try_reserve_many(events.len()) {
            Ok(permits) => {
                for (permit, kind) in permits.zip(events) {
                    permit.send(self.connection.event(kind));
                }
                None
            }
            Err(mpsc::error::TrySendError::Full(())) => Some(events),
            // Short-lived protocol calls can deliberately discard their events.
            Err(mpsc::error::TrySendError::Closed(())) => None,
        }
    }

    async fn flush(&self, events: Vec<EventKind>) -> Option<Vec<EventKind>> {
        let deadline = Instant::now() + EVENT_BUFFER_GRACE;
        let max_chunk = (EVENT_BUFFER / 4).max(1);
        let mut pending = VecDeque::from(events);
        while !pending.is_empty() {
            let count = pending.len().min(max_chunk);
            match timeout_at(deadline, self.events.reserve_many(count)).await {
                Ok(Ok(permits)) => {
                    for (permit, kind) in permits.zip(pending.drain(..count)) {
                        permit.send(self.connection.event(kind));
                    }
                }
                Ok(Err(_)) if self.events.is_closed() => return None,
                _ => return Some(pending.into_iter().collect()),
            }
        }
        None
    }
}

pub(crate) async fn read_protocol<P: Protocol>(
    protocol: Arc<P>,
    stdout: Reader,
    events: mpsc::Sender<RuntimeEvent>,
) {
    let connection = protocol.connection();
    let delivery = EventDelivery {
        connection,
        events: &events,
    };
    let mut stdout = BufReader::new(stdout);
    let (mut tail, reason) = loop {
        let Ok(Some(line)) = read_line(&mut stdout, MAX_FRAME_BYTES).await else {
            break (Vec::new(), None);
        };
        let (blocked, after) = protocol.apply_line(line, &delivery);
        if let Some(blocked) = blocked
            && let Some(tail) = delivery.flush(blocked).await
        {
            break (tail, Some("the harness event buffer filled"));
        }
        match protocol.after_delivery(after) {
            NextFrame::Continue => {}
            NextFrame::CloseInput => *connection.stdin.lock().await = None,
            NextFrame::Lost(reason) => break (Vec::new(), Some(reason)),
        }
    };
    let was_open = protocol.disconnect(&mut tail);
    drop(stdout);
    if was_open {
        let mut loss = runtime_lost(&connection.stdin, &connection.child, &connection.stderr).await;
        if let (Some(reason), EventKind::RuntimeLost { diagnostics, .. }) = (reason, &mut loss) {
            if !diagnostics.is_empty() {
                diagnostics.insert(0, '\n');
            }
            diagnostics.insert_str(0, reason);
        }
        tail.push(loss);
    } else if reason.is_some() {
        // A terminal protocol frame can mark the state closed before its
        // delivery fills the event queue.
        *connection.stdin.lock().await = None;
    }
    let generation = connection.generation();
    drop(protocol);
    // The connection is already lost. Deliver the rest in order if the consumer resumes.
    for kind in tail {
        if events
            .send(RuntimeEvent { generation, kind })
            .await
            .is_err()
        {
            break;
        }
    }
}

pub(crate) enum Abandon {
    /// Keep tracking the command in the protocol state after its caller leaves.
    Retain,
    Forget,
    /// Keep bounded evidence for a reply that may arrive late.
    Tombstone,
}

pub(crate) struct PendingCall<C, R> {
    pub(crate) kind: C,
    pub(crate) waiter: Option<oneshot::Sender<R>>,
}

pub(crate) struct PendingCalls<K, C, R> {
    calls: HashMap<K, PendingCall<C, R>>,
    tombstones: VecDeque<(K, C)>,
}

impl<K: Eq + Hash + Clone, C, R> PendingCalls<K, C, R> {
    pub(crate) fn new() -> Self {
        Self {
            calls: HashMap::new(),
            tombstones: VecDeque::new(),
        }
    }

    pub(crate) fn register(&mut self, id: K, kind: C) -> oneshot::Receiver<R> {
        let (waiter, receiver) = oneshot::channel();
        self.calls.insert(
            id,
            PendingCall {
                kind,
                waiter: Some(waiter),
            },
        );
        receiver
    }

    pub(crate) fn remember(&mut self, id: K, kind: C) {
        self.calls.insert(id, PendingCall { kind, waiter: None });
    }

    pub(crate) fn get<Q: Eq + Hash + ?Sized>(&self, id: &Q) -> Option<&PendingCall<C, R>>
    where
        K: Borrow<Q>,
    {
        self.calls.get(id)
    }

    pub(crate) fn remove<Q: Eq + Hash + ?Sized>(&mut self, id: &Q) -> Option<PendingCall<C, R>>
    where
        K: Borrow<Q>,
    {
        self.calls.remove(id)
    }

    pub(crate) fn retain(&mut self, mut keep: impl FnMut(&K, &PendingCall<C, R>) -> bool) {
        self.calls.retain(|id, call| keep(id, call));
    }

    pub(crate) fn first_matching(&self, mut matches: impl FnMut(&K, &C) -> bool) -> Option<K> {
        self.calls
            .iter()
            .find(|(id, call)| matches(id, &call.kind))
            .map(|(id, _)| id.clone())
    }

    pub(crate) fn resolve(&mut self, id: &K) -> Option<PendingCall<C, R>> {
        self.calls.remove(id).or_else(|| {
            let index = self.tombstones.iter().position(|(dead, _)| dead == id)?;
            let (_, kind) = self.tombstones.remove(index)?;
            Some(PendingCall { kind, waiter: None })
        })
    }

    /// False means the reply raced the timeout and is already in the receiver.
    pub(crate) fn abandon(&mut self, id: &K, disposition: impl FnOnce(&C) -> Abandon) -> bool {
        let Some(call) = self.calls.get_mut(id) else {
            return false;
        };
        match disposition(&call.kind) {
            Abandon::Retain => call.waiter = None,
            Abandon::Forget => {
                self.calls.remove(id);
            }
            Abandon::Tombstone => {
                if let Some(call) = self.calls.remove(id) {
                    if self.tombstones.len() == MAX_TOMBSTONES {
                        self.tombstones.pop_front();
                    }
                    self.tombstones.push_back((id.clone(), call.kind));
                }
            }
        }
        true
    }

    pub(crate) fn drain(&mut self) -> impl Iterator<Item = (K, PendingCall<C, R>)> + '_ {
        self.calls.drain()
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.calls.len()
    }

    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.calls.is_empty()
    }

    pub(crate) fn clear(&mut self) {
        self.calls.clear();
        self.tombstones.clear();
    }
}

pub(crate) enum ReplyFailure {
    TimedOut,
    Lost,
}

pub(crate) async fn wait_for_reply<R>(
    bound: Duration,
    mut receiver: oneshot::Receiver<R>,
    abandon: impl FnOnce() -> bool,
) -> Result<R, ReplyFailure> {
    match timeout(bound, &mut receiver).await {
        Ok(reply) => reply.map_err(|_| ReplyFailure::Lost),
        Err(_) if abandon() => Err(ReplyFailure::TimedOut),
        Err(_) => receiver.try_recv().map_err(|_| ReplyFailure::Lost),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_timed_out_request_resolves_late_once_and_tombstones_are_bounded() {
        let mut pending = PendingCalls::<_, _, ()>::new();
        let _receiver = pending.register(1, "first");
        assert!(pending.abandon(&1, |_| Abandon::Tombstone));
        assert!(!pending.abandon(&1, |_| Abandon::Tombstone));
        assert!(matches!(
            pending.resolve(&1),
            Some(PendingCall {
                kind: "first",
                waiter: None
            })
        ));
        assert!(pending.resolve(&1).is_none());

        for id in 10..(10 + MAX_TOMBSTONES as u64 + 1) {
            let _receiver = pending.register(id, "later");
            pending.abandon(&id, |_| Abandon::Tombstone);
        }
        assert!(pending.resolve(&10).is_none());
        assert!(matches!(
            pending.resolve(&11),
            Some(PendingCall { waiter: None, .. })
        ));
    }
}
