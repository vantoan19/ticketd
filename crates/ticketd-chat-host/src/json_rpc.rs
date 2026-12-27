//! A newline-delimited JSON-RPC connection over a harness's stdio.
//!
//! One reader applies incoming frames in wire order, including late replies. Harnesses
//! interpret messages through a synchronous handler. Writes and deferred answers run
//! independently of the reader.

use std::future::Future;
#[cfg(test)]
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde_json::{Value, json};
#[cfg(test)]
use tokio::io::AsyncBufRead;
use tokio::sync::{Semaphore, mpsc, oneshot};

use crate::connection::{
    Abandon, Connection as HarnessConnection, EventDelivery, NextFrame, PendingCall, PendingCalls,
    Protocol, ReplyFailure, WriteFailure, read_protocol, wait_for_reply,
};
#[cfg(test)]
use crate::connection::{EVENT_BUFFER_GRACE, MAX_TOMBSTONES};
#[cfg(test)]
use crate::stdio::read_line;
use crate::stdio::{Io, Line};
use crate::{
    AutomationPromptAdmission, CloseOutcome, EVENT_BUFFER, EventKind, EventStream, Harness,
    Refusal, RuntimeEvent, RuntimeGeneration,
};

const MAX_PENDING_RESPONSES: usize = 16;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RpcError {
    pub code: i64,
    pub message: String,
    pub data: Value,
}

pub(crate) type Reply = Result<Value, RpcError>;

#[derive(Debug, PartialEq)]
enum Frame {
    Reply { id: Value, reply: Reply },
    Incoming(Incoming),
}

#[derive(Debug, PartialEq)]
pub(crate) enum Incoming {
    Request {
        id: Value,
        method: String,
        params: Value,
    },
    Notification {
        method: String,
        params: Value,
    },
    /// A reply with no matching request, including one that already resolved.
    UnknownReply {
        id: Value,
    },
    /// A line that is not a JSON-RPC message. Its content is not kept.
    Malformed {
        bytes: usize,
    },
    /// A line longer than the frame bound, skipped without buffering it.
    Oversized {
        bytes: usize,
    },
}

#[cfg(test)]
async fn read_frame<R>(reader: &mut R, max_bytes: usize) -> io::Result<Option<Frame>>
where
    R: AsyncBufRead + Unpin,
{
    Ok(read_line(reader, max_bytes).await?.map(frame_from_line))
}

fn frame_from_line(line: Line) -> Frame {
    match line {
        Line::Complete(line) => parse_frame(&line),
        Line::Oversized { bytes } => Frame::Incoming(Incoming::Oversized { bytes }),
    }
}

fn parse_frame(line: &[u8]) -> Frame {
    let malformed = Frame::Incoming(Incoming::Malformed { bytes: line.len() });
    let Ok(Value::Object(mut message)) = serde_json::from_slice::<Value>(line) else {
        return malformed;
    };
    let id = message.remove("id").filter(|id| !id.is_null());
    if let Some(Value::String(method)) = message.remove("method") {
        let params = message.remove("params").unwrap_or(Value::Null);
        return Frame::Incoming(match id {
            Some(id) => Incoming::Request { id, method, params },
            None => Incoming::Notification { method, params },
        });
    }
    let Some(id) = id else {
        return malformed;
    };
    if let Some(error) = message.remove("error") {
        let reply = Err(RpcError {
            code: error.get("code").and_then(Value::as_i64).unwrap_or(0),
            message: error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned(),
            data: error.get("data").cloned().unwrap_or(Value::Null),
        });
        return Frame::Reply { id, reply };
    }
    match message.remove("result") {
        Some(result) => Frame::Reply {
            id,
            reply: Ok(result),
        },
        None => malformed,
    }
}

/// One serialized frame with its line terminator.
fn encode(mut frame: Value, include_version: bool) -> Vec<u8> {
    if include_version && let Value::Object(fields) = &mut frame {
        fields.insert("jsonrpc".to_owned(), json!("2.0"));
    }
    let mut line = frame.to_string().into_bytes();
    line.push(b'\n');
    line
}

/// The harness's synchronous interpretation of incoming messages. Handlers run in
/// arrival order, under the same lock as command preparation.
pub(crate) trait Peer: Send + 'static {
    type Call: Send;

    fn replied(&mut self, call: Self::Call, reply: &Reply, late: bool) -> Vec<EventKind>;
    fn received(&mut self, incoming: Incoming) -> (Vec<EventKind>, Option<Response>);
    /// Requests the peer wants written after the frame it just applied: `(method, params,
    /// call)`. Their replies come back through `replied`, as late replies (nobody waits).
    fn follow_ups(&mut self) -> Vec<(String, Value, Self::Call)> {
        Vec::new()
    }
    /// Retains buffered observations before the reader announces a loss.
    fn retain_on_loss(&mut self, _events: &mut Vec<EventKind>) {}
    fn disconnected(&mut self);
}

/// An automatic response to a harness request. An expensive answer can run on a
/// separate task while the reader keeps applying incoming frames.
pub(crate) enum Response {
    Immediate(Value),
    Deferred(Pin<Box<dyn Future<Output = Value> + Send>>),
}

pub(crate) struct Options {
    pub harness: Harness,
    /// Add the JSON-RPC 2.0 version member to outgoing messages. The reader
    /// accepts messages with or without the member.
    pub include_version: bool,
    pub reply_timeout: Duration,
}

pub(crate) enum CallOutcome {
    Refused(Refusal),
    Reply(Value),
    /// The harness answered with a JSON-RPC error.
    Error(RpcError),
    /// Written, no reply in time. A tombstone remains for a late reply.
    TimedOut,
    /// Written or possibly written, then the process went away.
    Lost,
}

pub(crate) struct State<P: Peer> {
    closed: bool,
    pub peer: P,
    next_id: u64,
    pending: PendingCalls<u64, P::Call, Reply>,
}

impl<P: Peer> State<P> {
    pub(crate) fn is_closed(&self) -> bool {
        self.closed
    }

    /// Disconnects the peer and returns whether the runtime was still open.
    fn disconnect(&mut self) -> bool {
        let was_open = !self.closed;
        // Retire any peer work before releasing callers waiting on the connection.
        self.peer.disconnected();
        self.closed = true;
        self.pending.clear();
        was_open
    }

    fn lose_connection(&mut self, events: &mut Vec<EventKind>) -> bool {
        if !self.closed {
            self.peer.retain_on_loss(events);
        }
        self.disconnect()
    }

    fn apply(&mut self, frame: Frame) -> (Vec<EventKind>, Option<Response>) {
        // Once ticketd closed the connection it is done with the harness: what the process
        // still says while it ends (a child's last frames after Stop) is not applied. The
        // peer already dropped its state, so a late frame would open it again.
        if self.closed {
            return (Vec::new(), None);
        }
        let (id, reply) = match frame {
            Frame::Reply { id, reply } => (id, reply),
            Frame::Incoming(incoming) => return self.peer.received(incoming),
        };
        let events = match id.as_u64().and_then(|id| self.pending.resolve(&id)) {
            // Apply evidence before the caller can act on the reply. A dropped
            // receiver means the caller stopped waiting before its own timeout.
            Some(PendingCall {
                kind,
                waiter: Some(sender),
            }) if !sender.is_closed() => {
                let events = self.peer.replied(kind, &reply, false);
                let _ = sender.send(reply);
                events
            }
            Some(PendingCall { kind, .. }) => self.peer.replied(kind, &reply, true),
            None => return self.peer.received(Incoming::UnknownReply { id }),
        };
        (events, None)
    }
}

pub(crate) struct Connection<P: Peer> {
    state: Mutex<State<P>>,
    wire: HarnessConnection,
    options: Options,
    response_slots: Arc<Semaphore>,
}

impl<P: Peer> Connection<P> {
    pub(crate) fn start(
        io: Io,
        peer: P,
        generation: RuntimeGeneration,
        options: Options,
    ) -> (Arc<Self>, EventStream, mpsc::Sender<RuntimeEvent>) {
        let (wire, stdout) = HarnessConnection::new(io, generation, options.harness);
        let connection = Arc::new(Self {
            state: Mutex::new(State {
                closed: false,
                peer,
                next_id: 1,
                pending: PendingCalls::new(),
            }),
            wire,
            options,
            response_slots: Arc::new(Semaphore::new(MAX_PENDING_RESPONSES)),
        });
        let (sender, events) = mpsc::channel(EVENT_BUFFER);
        tokio::spawn(read_protocol(
            Arc::clone(&connection),
            stdout,
            sender.clone(),
        ));
        (connection, events, sender)
    }

    pub(crate) fn generation(&self) -> RuntimeGeneration {
        self.wire.generation()
    }

    pub(crate) fn state(&self) -> MutexGuard<'_, State<P>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn stderr(&self) -> String {
        self.wire.stderr()
    }

    /// Runs the final state checks after obtaining the input pipe, so nothing can
    /// write between the checks and the start of the write.
    async fn write_checked<T, Frames: IntoIterator<Item = Value>>(
        &self,
        prepare: impl FnOnce(&mut State<P>) -> Result<(Frames, T), Refusal>,
        admission: Option<AutomationPromptAdmission>,
    ) -> Result<T, WriteFailure> {
        let include_version = self.options.include_version;
        self.wire
            .write_checked(
                || {
                    let mut state = self.state();
                    if state.closed {
                        return Err(Refusal::RuntimeClosed);
                    }
                    let (frames, prepared) = prepare(&mut state)?;
                    Ok((
                        frames
                            .into_iter()
                            .map(move |frame| encode(frame, include_version)),
                        prepared,
                    ))
                },
                admission,
            )
            .await
    }

    pub(crate) async fn write(
        &self,
        prepare: impl FnOnce(&mut P) -> Result<Value, Refusal>,
    ) -> Result<(), WriteFailure> {
        self.write_frames(|peer| Ok([prepare(peer)?])).await
    }

    /// Writes a checked sequence under one input lock and one deadline.
    pub(crate) async fn write_frames<Frames: IntoIterator<Item = Value>>(
        &self,
        prepare: impl FnOnce(&mut P) -> Result<Frames, Refusal>,
    ) -> Result<(), WriteFailure> {
        self.write_checked(|state| Ok((prepare(&mut state.peer)?, ())), None)
            .await
    }

    /// Sends one request and waits a bounded time for its reply. Registration and
    /// command preparation use the same lock as frame application.
    pub(crate) async fn call(
        &self,
        method: &str,
        prepare: impl FnOnce(&mut P) -> Result<(Value, P::Call), Refusal>,
    ) -> CallOutcome {
        self.call_with_admission(method, prepare, None).await
    }

    pub(crate) async fn call_with_admission(
        &self,
        method: &str,
        prepare: impl FnOnce(&mut P) -> Result<(Value, P::Call), Refusal>,
        admission: Option<AutomationPromptAdmission>,
    ) -> CallOutcome {
        let written = self
            .send_request_with_admission(method, prepare, admission)
            .await;
        let (id, receiver) = match written {
            Ok(registered) => registered,
            Err(WriteFailure::Refused(refusal)) => return CallOutcome::Refused(refusal),
            Err(WriteFailure::Lost) => return CallOutcome::Lost,
        };
        match wait_for_reply(self.options.reply_timeout, receiver, || {
            self.state().pending.abandon(&id, |_| Abandon::Tombstone)
        })
        .await
        {
            Ok(Ok(result)) => CallOutcome::Reply(result),
            Ok(Err(error)) => CallOutcome::Error(error),
            Err(ReplyFailure::TimedOut) => CallOutcome::TimedOut,
            Err(ReplyFailure::Lost) => CallOutcome::Lost,
        }
    }

    /// Writes requests nobody waits for; the reader applies their replies like late ones.
    pub(crate) async fn write_follow_ups(&self, follow_ups: Vec<(String, Value, P::Call)>) {
        for (method, params, call) in follow_ups {
            if let Ok((id, receiver)) = self.send_request(&method, |_| Ok((params, call))).await {
                // Nobody waits: keep it as a bounded tombstone so a late reply still
                // reaches the peer, and an unanswered one cannot pile up.
                drop(receiver);
                self.state().pending.abandon(&id, |_| Abandon::Tombstone);
            }
        }
    }

    /// Writes the follow-up requests the peer has queued outside a received frame.
    pub(crate) async fn flush_follow_ups(&self) {
        let follow_ups = self.state().peer.follow_ups();
        self.write_follow_ups(follow_ups).await;
    }

    /// Writes a request whose eventual reply is handled by the reader.
    pub(crate) async fn send_request(
        &self,
        method: &str,
        prepare: impl FnOnce(&mut P) -> Result<(Value, P::Call), Refusal>,
    ) -> Result<(u64, oneshot::Receiver<Reply>), WriteFailure> {
        self.send_request_with_admission(method, prepare, None)
            .await
    }

    async fn send_request_with_admission(
        &self,
        method: &str,
        prepare: impl FnOnce(&mut P) -> Result<(Value, P::Call), Refusal>,
        admission: Option<AutomationPromptAdmission>,
    ) -> Result<(u64, oneshot::Receiver<Reply>), WriteFailure> {
        self.write_checked(
            |state| {
                let (params, call) = prepare(&mut state.peer)?;
                let id = state.next_id;
                state.next_id += 1;
                let receiver = state.pending.register(id, call);
                let frame = json!({"id": id, "method": method, "params": params});
                Ok(([frame], (id, receiver)))
            },
            admission,
        )
        .await
    }

    pub(crate) async fn close(&self, bound: Duration, who: &str, may_run: &str) -> CloseOutcome {
        self.state().disconnect();
        self.wire.close(bound, who, may_run).await
    }

    /// Releases the input pipe if a runtime is dropped without an explicit close.
    pub(crate) fn close_on_drop(&self) {
        self.state().disconnect();
        self.wire.close_on_drop();
    }
}

type FollowUps<C> = Vec<(String, Value, C)>;

impl<P: Peer> Protocol for Connection<P> {
    type FollowUp = (FollowUps<P::Call>, Option<Response>);

    fn connection(&self) -> &HarnessConnection {
        &self.wire
    }

    fn apply_line(
        self: &Arc<Self>,
        line: Line,
        delivery: &EventDelivery<'_>,
    ) -> (Option<Vec<EventKind>>, Self::FollowUp) {
        let mut state = self.state();
        let (kinds, response) = state.apply(frame_from_line(line));
        let follow_ups = state.peer.follow_ups();
        (delivery.offer(kinds), (follow_ups, response))
    }

    fn after_delivery(self: &Arc<Self>, (follow_ups, response): Self::FollowUp) -> NextFrame {
        if !follow_ups.is_empty() {
            let connection = Arc::clone(self);
            tokio::spawn(async move { connection.write_follow_ups(follow_ups).await });
        }
        if let Some(response) = response {
            // The reader cannot wait on a full input pipe or an expensive answer.
            let Ok(slot) = Arc::clone(&self.response_slots).try_acquire_owned() else {
                return NextFrame::Lost("the harness response queue filled");
            };
            let connection = Arc::clone(self);
            tokio::spawn(async move {
                let _slot = slot;
                let frame = match response {
                    Response::Immediate(frame) => frame,
                    Response::Deferred(answer) => answer.await,
                };
                let _ = connection.write(|_| Ok(frame)).await;
            });
        }
        NextFrame::Continue
    }

    fn disconnect(&self, tail: &mut Vec<EventKind>) -> bool {
        self.state().lose_connection(tail)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use tokio::io::BufReader;

    use super::*;

    async fn frames(input: &[u8], max_bytes: usize) -> Vec<Frame> {
        let mut reader = BufReader::with_capacity(8, input);
        let mut frames = Vec::new();
        while let Ok(Some(frame)) = read_frame(&mut reader, max_bytes).await {
            frames.push(frame);
        }
        frames
    }

    #[test]
    fn versioned_framing_writes_json_rpc_2_0_messages() {
        for mut message in [
            json!({"id": 1, "method": "initialize", "params": {}}),
            json!({"method": "session/cancel", "params": {"sessionId": "s"}}),
            json!({"id": "server-1", "result": null}),
            json!({"id": "server-2", "error": {"code": -32601, "message": "unknown"}}),
        ] {
            let line = encode(message.clone(), true);
            assert_eq!(line.last(), Some(&b'\n'));
            message["jsonrpc"] = json!("2.0");
            assert_eq!(serde_json::from_slice::<Value>(&line).ok(), Some(message));
        }
    }

    struct EchoPeer;

    impl Peer for EchoPeer {
        type Call = ();

        fn replied(&mut self, (): (), reply: &Reply, _: bool) -> Vec<EventKind> {
            if matches!(reply, Ok(result) if result == "completed") {
                return vec![EventKind::TurnEnded {
                    turn: crate::NativeTurnId::new("turn"),
                    outcome: crate::TurnOutcome::Completed,
                    submissions: vec![crate::SubmissionId::new("first")],
                }];
            }
            Vec::new()
        }

        fn received(&mut self, incoming: Incoming) -> (Vec<EventKind>, Option<Response>) {
            let response = match incoming {
                Incoming::Request { id, method, params } if method == "example/echo" => {
                    Some(Response::Immediate(json!({"id": id, "result": params})))
                }
                Incoming::Notification { method, params } if method == "example/progress" => {
                    return (
                        vec![EventKind::TextDelta {
                            turn: crate::NativeTurnId::new("turn"),
                            item: crate::NativeItemId::new("item"),
                            text: params.to_string(),
                        }],
                        None,
                    );
                }
                _ => None,
            };
            (Vec::new(), response)
        }

        fn disconnected(&mut self) {}
    }

    #[tokio::test]
    async fn unanswered_follow_ups_stay_bounded_and_a_late_reply_still_resolves() {
        let (mut peer, io) = crate::scripted::pipes();
        let (connection, _events, _) = Connection::start(
            io,
            EchoPeer,
            RuntimeGeneration(1),
            Options {
                harness: &ticketd_core::harnesses::CLAUDE_CODE,
                include_version: false,
                reply_timeout: Duration::from_secs(5),
            },
        );
        let many = MAX_TOMBSTONES * 2;
        let follow_ups = (0..many)
            .map(|_| ("example/list".to_owned(), json!({}), ()))
            .collect();
        connection.write_follow_ups(follow_ups).await;
        for _ in 0..many {
            peer.written().await;
        }
        {
            let mut state = connection.state();
            assert!(state.pending.is_empty());
            assert!(state.pending.resolve(&1).is_none());
        }
        // The newest is still remembered: its reply is late evidence, not unknown.
        assert!(matches!(
            connection.state().pending.resolve(&(many as u64)),
            Some(PendingCall {
                kind: (),
                waiter: None
            })
        ));
    }

    #[tokio::test]
    async fn a_versioned_peer_answers_incoming_requests_while_waiting_for_a_reply() {
        let (mut peer, io) = crate::scripted::pipes();
        let (connection, _events, _) = Connection::start(
            io,
            EchoPeer,
            RuntimeGeneration(1),
            Options {
                harness: &ticketd_core::harnesses::CLAUDE_CODE,
                include_version: true,
                reply_timeout: Duration::from_secs(5),
            },
        );
        let command = tokio::spawn(async move {
            connection
                .call("example/start", |_| Ok((json!({}), ())))
                .await
        });
        assert_eq!(
            peer.written().await,
            json!({"jsonrpc": "2.0", "id": 1, "method": "example/start", "params": {}})
        );

        peer.send(
            "{\"jsonrpc\":\"2.0\",\"id\":\"server-1\",\"method\":\"example/echo\",\"params\":{\"a\":1}}\n",
        )
        .await;
        assert_eq!(
            peer.written().await,
            json!({"jsonrpc": "2.0", "id": "server-1", "result": {"a": 1}})
        );

        peer.send("{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":true}\n")
            .await;
        assert!(matches!(
            command.await,
            Ok(CallOutcome::Reply(Value::Bool(true)))
        ));
    }

    #[tokio::test(start_paused = true)]
    async fn a_full_event_stream_preserves_reply_evidence_and_reports_saturation() {
        let (mut peer, io) = crate::scripted::pipes();
        let generation = RuntimeGeneration(13);
        let (connection, mut events, _) = Connection::start(
            io,
            EchoPeer,
            generation,
            Options {
                harness: &ticketd_core::harnesses::CODEX,
                include_version: false,
                reply_timeout: EVENT_BUFFER_GRACE + Duration::from_secs(1),
            },
        );
        let call = |method| {
            let connection = Arc::clone(&connection);
            tokio::spawn(async move { connection.call(method, |_| Ok((json!({}), ()))).await })
        };
        let first = call("example/first");
        let first_id = peer.written().await["id"].clone();
        let second = call("example/second");
        let second_id = peer.written().await["id"].clone();

        for sequence in 0..EVENT_BUFFER {
            let frame = json!({"method": "example/progress", "params": sequence});
            peer.send(&format!("{frame}\n")).await;
        }
        peer.send("{\"id\":\"server-1\",\"method\":\"example/echo\",\"params\":true}\n")
            .await;
        assert_eq!(
            peer.written().await,
            json!({"id": "server-1", "result": true})
        );

        let first_reply = json!({"id": first_id, "result": "completed"});
        let second_reply = json!({"id": second_id, "result": true});
        peer.send(&format!("{first_reply}\n{second_reply}\n")).await;
        assert!(matches!(first.await, Ok(CallOutcome::Reply(result)) if result == "completed"));
        assert!(matches!(second.await, Ok(CallOutcome::Lost)));
        assert!(matches!(
            connection
                .call("example/third", |_| Ok((json!({}), ())))
                .await,
            CallOutcome::Refused(Refusal::RuntimeClosed)
        ));
        peer.exit(23);

        for sequence in 0..EVENT_BUFFER {
            assert!(matches!(
                events.recv().await,
                Some(RuntimeEvent { generation: observed, kind: EventKind::TextDelta { text, .. } })
                    if observed == generation && text == sequence.to_string()
            ));
        }
        assert_eq!(
            events.recv().await,
            Some(RuntimeEvent {
                generation,
                kind: EventKind::TurnEnded {
                    turn: crate::NativeTurnId::new("turn"),
                    outcome: crate::TurnOutcome::Completed,
                    submissions: vec![crate::SubmissionId::new("first")],
                },
            })
        );
        assert!(matches!(
            events.recv().await,
            Some(RuntimeEvent { generation: observed, kind: EventKind::RuntimeLost { exit_code: Some(23), diagnostics } })
                if observed == generation && diagnostics.contains("event buffer")
        ));
        assert_eq!(events.recv().await, None);
    }

    #[tokio::test]
    async fn classifies_replies_requests_and_notifications() {
        let input = concat!(
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{\"ok\":true}}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":2,\"error\":{\"code\":-32600,\"message\":\"no\"}}\n",
            "\n",
            "{\"jsonrpc\":\"2.0\",\"id\":\"srv-1\",\"method\":\"example/request\",\"params\":{}}\n",
            "{\"jsonrpc\":\"2.0\",\"method\":\"example/notification\",\"params\":{\"a\":1}}\n",
            "not json\n",
            "{\"id\":3}\n",
            "{\"id\":4,\"result\":{}",
        );

        let frames = frames(input.as_bytes(), 1024).await;

        assert_eq!(
            frames,
            vec![
                Frame::Reply {
                    id: json!(1),
                    reply: Ok(json!({"ok": true})),
                },
                Frame::Reply {
                    id: json!(2),
                    reply: Err(RpcError {
                        code: -32600,
                        message: "no".to_owned(),
                        data: Value::Null,
                    }),
                },
                Frame::Incoming(Incoming::Request {
                    id: json!("srv-1"),
                    method: "example/request".to_owned(),
                    params: json!({}),
                }),
                Frame::Incoming(Incoming::Notification {
                    method: "example/notification".to_owned(),
                    params: json!({"a": 1}),
                }),
                Frame::Incoming(Incoming::Malformed { bytes: 8 }),
                Frame::Incoming(Incoming::Malformed { bytes: 8 }),
            ]
        );
    }

    #[tokio::test]
    async fn skips_an_oversized_frame_and_keeps_reading() {
        let input = format!(
            "{{\"method\":\"big\",\"params\":\"{}\"}}\n{{\"method\":\"next\"}}\n",
            "x".repeat(100)
        );

        let frames = frames(input.as_bytes(), 64).await;

        assert_eq!(
            frames,
            vec![
                Frame::Incoming(Incoming::Oversized { bytes: 128 }),
                Frame::Incoming(Incoming::Notification {
                    method: "next".to_owned(),
                    params: Value::Null,
                }),
            ]
        );
    }
}
