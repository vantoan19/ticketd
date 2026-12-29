//! Authenticated Connector discovery, read dispatch, and result pickup.

#[cfg(debug_assertions)]
pub mod development;

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{Map, Value};
use ticketd_core::WorkspaceGuard;
use ticketd_core::app_channel::{AppCommand, AppReply};
pub use ticketd_core::connector_calls::CallState;
use ticketd_core::connector_calls::{
    CallPage, CallStep, ConnectorAction, FinishedRead, MAX_INPUT_BYTES,
};
use tokio::sync::{Semaphore, watch};
use uuid::Uuid;

pub const READ_PAGE_CHARS: usize = 25_000;
const MAX_ANSWER_BYTES: usize = 2 * 1024 * 1024;
const MAX_ANSWER_MEMORY: usize = 64 * 1024 * 1024;
const MAX_ENTRIES: usize = 2048;
const RESULT_TTL: Duration = Duration::from_secs(300);
const READ_DEADLINE: Duration = Duration::from_secs(300);
const WAIT_FOR_RESULT: Duration = Duration::from_secs(95);

type Input = Map<String, Value>;
type OpenWorkspace = dyn Fn() -> Result<WorkspaceGuard, ticketd_core::Error> + Send + Sync;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadCaller {
    pub chat_id: String,
    pub participant_id: Option<String>,
    pub run_id: Option<String>,
    pub agent_id: Option<String>,
}

/// Identity comes from the authenticated AppPart. This callback retains its original Stop marks.
#[derive(Clone)]
pub struct ReadAdmission {
    pub caller: ReadCaller,
    pub current: Arc<dyn Fn() -> bool + Send + Sync>,
}

#[derive(Clone, PartialEq, Eq, Serialize)]
pub struct ReadTool {
    pub connector: &'static str,
    pub tool: &'static str,
    pub description: &'static str,
    pub input: Value,
}

/// A reviewed read adapter supplies its visible tools and chooses safe display metadata.
/// The adapter validates and canonicalizes the input before the broker admits it.
pub trait ReadServer: Send + Sync {
    fn tools(&self) -> Vec<ReadTool>;

    fn prepare(&self, tool: &str, input: Input) -> Result<PreparedRead, ReadError>;

    fn read<'a>(
        &'a self,
        call: &'a PreparedRead,
        permit: &'a (dyn Fn() -> bool + Send + Sync),
    ) -> Pin<Box<dyn Future<Output = Result<ReadAnswer, ReadError>> + Send + 'a>>;
}

pub struct PreparedRead {
    pub tool: &'static str,
    pub target: String,
    pub input: Input,
}

pub struct ReadAnswer {
    pub text: String,
    pub link: Option<String>,
}

#[derive(Debug, thiserror::Error)]
#[error("{why}")]
pub struct ReadError {
    pub code: &'static str,
    pub why: &'static str,
    pub next: &'static str,
}

impl ReadError {
    fn stopped() -> Self {
        Self {
            code: "inactive_session",
            why: "The Chat stopped serving this call.",
            next: "Start a new turn before making another call.",
        }
    }

    fn invalid(why: &'static str) -> Self {
        Self {
            code: "invalid_input",
            why,
            next: "Run ticketd connector tools with the tool name to see its inputs.",
        }
    }
}

pub(crate) struct CallOutcome {
    id: Uuid,
    state: CallState,
    answer: Option<String>,
    link: Option<String>,
    truncated: bool,
    error: Option<ReadError>,
}

impl CallOutcome {
    pub(crate) fn made(id: Uuid, mut answer: String, link: Option<String>) -> Self {
        let truncated = answer.len() > MAX_ANSWER_BYTES;
        if truncated {
            answer.truncate(answer.floor_char_boundary(MAX_ANSWER_BYTES));
            answer.shrink_to_fit();
        }
        Self {
            id,
            state: CallState::Made,
            answer: Some(answer),
            link,
            truncated,
            error: None,
        }
    }

    fn failed(id: Uuid, error: ReadError) -> Self {
        Self {
            id,
            state: if error.code == "blocked" {
                CallState::Blocked
            } else {
                CallState::NotMade
            },
            answer: None,
            link: None,
            truncated: false,
            error: Some(error),
        }
    }

    pub(crate) fn page(&self, from: usize) -> CallPage {
        let (answer, more) = self.answer.as_deref().map_or((None, None), |answer| {
            let end = from.saturating_add(READ_PAGE_CHARS);
            let start_byte = answer
                .char_indices()
                .nth(from)
                .map_or(answer.len(), |(offset, _)| offset);
            let end_byte = answer[start_byte..].char_indices().nth(READ_PAGE_CHARS);
            match end_byte {
                Some((offset, _)) => (
                    Some(answer[start_byte..start_byte + offset].into()),
                    Some(end),
                ),
                None => (Some(answer[start_byte..].into()), None),
            }
        });
        CallPage {
            id: self.id,
            state: self.state,
            link: self.link.clone(),
            more,
            truncated: self.truncated.then_some(true),
            why: self.error.as_ref().map(|error| error.why.into()),
            next: self
                .error
                .as_ref()
                .map(|error| error.next.into())
                .or_else(|| {
                    more.map(|offset| {
                        format!("ticketd connector result {} --from {offset}", self.id)
                    })
                }),
            answer,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Owner {
    chat: String,
    run: Option<String>,
}

impl From<&ReadCaller> for Owner {
    fn from(caller: &ReadCaller) -> Self {
        Self {
            chat: caller.chat_id.clone(),
            run: caller.run_id.clone(),
        }
    }
}

struct Entry {
    owner: Owner,
    turn: String,
    fingerprint: [u8; 32],
    answer: watch::Sender<Option<Arc<CallOutcome>>>,
    started: Instant,
    finished: Option<Instant>,
}

#[derive(Default)]
struct Calls {
    entries: HashMap<Uuid, Entry>,
    aliases: HashMap<Uuid, Uuid>,
}

impl Calls {
    fn prune(&mut self) {
        self.entries.retain(|_, entry| {
            entry
                .finished
                .is_none_or(|time| time.elapsed() < RESULT_TTL)
        });
        self.aliases
            .retain(|_, original| self.entries.contains_key(original));
        let mut completed = Vec::new();
        let mut total = 0;
        for (id, entry) in &self.entries {
            if let Some(finished) = entry.finished {
                let bytes = entry
                    .answer
                    .borrow()
                    .as_ref()
                    .and_then(|result| result.answer.as_ref())
                    .map_or(0, String::len);
                total += bytes;
                completed.push((finished, *id, bytes));
            }
        }
        completed.sort_unstable();
        for (_, id, bytes) in completed {
            if total <= MAX_ANSWER_MEMORY {
                break;
            }
            self.entries.remove(&id);
            total -= bytes;
        }
        self.aliases
            .retain(|_, original| self.entries.contains_key(original));
    }

    fn canonical(&self, id: Uuid) -> Uuid {
        self.aliases.get(&id).copied().unwrap_or(id)
    }
}

pub struct ReadBroker {
    open_workspace: Arc<OpenWorkspace>,
    servers: HashMap<&'static str, Arc<dyn ReadServer>>,
    calls: Mutex<Calls>,
    lanes: HashMap<&'static str, Arc<Semaphore>>,
    shutdown: watch::Sender<bool>,
}

impl ReadBroker {
    pub fn new(
        open_workspace: Arc<OpenWorkspace>,
        servers: HashMap<&'static str, Arc<dyn ReadServer>>,
    ) -> Self {
        let lanes = servers
            .keys()
            .map(|id| (*id, Arc::new(Semaphore::new(4))))
            .collect();
        Self {
            open_workspace,
            servers,
            calls: Mutex::default(),
            lanes,
            shutdown: watch::channel(false).0,
        }
    }

    pub fn shutdown(&self) {
        self.shutdown.send_replace(true);
    }

    pub async fn answers(
        self: Arc<Self>,
        admission: ReadAdmission,
        command: AppCommand,
    ) -> AppReply {
        if !(admission.current)() || *self.shutdown.borrow() {
            return app_error(ReadError::stopped());
        }
        match ConnectorAction::from_command(&command) {
            Some(ConnectorAction::Tools { words }) => {
                if admission.caller.run_id.is_some() {
                    return reply(Vec::<ReadTool>::new());
                }
                reply(self.find_tools(&words))
            }
            Some(ConnectorAction::Call {
                connector,
                tool,
                input,
                set,
                again,
            }) => {
                let request = ReadRequest {
                    connector,
                    tool,
                    input,
                    set,
                    again,
                    id: command.id,
                };
                self.call(admission, request).await
            }
            Some(ConnectorAction::Result { id, from }) => self.result(&admission, id, from).await,
            None => app_error(ReadError::invalid(
                "Expected connector tools, call or result.",
            )),
        }
    }

    fn find_tools(&self, words: &str) -> Vec<ReadTool> {
        let query = words.trim().to_ascii_lowercase();
        let mut matches: Vec<_> = self
            .servers
            .values()
            .flat_map(|server| server.tools())
            .filter_map(|tool| {
                let description = tool.description.to_ascii_lowercase();
                let name = format!("{} {}", tool.connector, tool.tool);
                let score: usize = query
                    .split_whitespace()
                    .map(|word| {
                        if name.contains(word) {
                            3
                        } else {
                            usize::from(description.contains(word))
                        }
                    })
                    .sum();
                let score = score + 100 * usize::from(tool.tool == query || name == query);
                (score > 0 || query.is_empty()).then_some((score, tool))
            })
            .collect();
        matches.sort_by(|(left, a), (right, b)| {
            right
                .cmp(left)
                .then_with(|| (a.connector, a.tool).cmp(&(b.connector, b.tool)))
        });
        if !query.is_empty() {
            matches.truncate(10);
        }
        matches.into_iter().map(|(_, tool)| tool).collect()
    }

    async fn call(self: Arc<Self>, admission: ReadAdmission, request: ReadRequest) -> AppReply {
        let ReadRequest {
            connector,
            tool,
            input,
            set,
            again,
            id,
        } = request;
        if admission.caller.run_id.is_some() {
            return reply(
                CallOutcome::failed(
                    id,
                    ReadError {
                        code: "blocked",
                        why: "This Automation cannot use the connector.",
                        next: "Use a person-driven Chat.",
                    },
                )
                .page(0),
            );
        }
        let canonical = connector.trim().to_ascii_lowercase();
        let Some((&connector, server)) = self.servers.get_key_value(canonical.as_str()) else {
            return AppReply::error(
                "unknown_connector",
                "This connector is unavailable. Run ticketd connector tools to find an available tool.",
            );
        };
        let tool = tool.trim();
        let Some(shape) = server
            .tools()
            .into_iter()
            .find(|entry| entry.connector == connector && entry.tool == tool)
        else {
            return reply(
                CallOutcome::failed(
                    id,
                    ReadError {
                        code: "blocked",
                        why: "This connector has no reviewed read tool with that name.",
                        next: "Run ticketd connector tools to find its available reads.",
                    },
                )
                .page(0),
            );
        };
        let mut input = input;
        for value in set {
            let Some((name, value)) = value.split_once('=') else {
                return app_error(ReadError::invalid("Pass each input as --set=NAME=VALUE."));
            };
            if name.is_empty() || input.contains_key(name) {
                return app_error(ReadError::invalid("Give each named input only once."));
            }
            let value = if shape
                .input
                .get("properties")
                .and_then(|properties| properties.get(name))
                .and_then(|property| property.get("type"))
                .and_then(Value::as_str)
                == Some("string")
            {
                Value::String(value.into())
            } else {
                serde_json::from_str(value).unwrap_or_else(|_| Value::String(value.into()))
            };
            input.insert(name.into(), value);
        }
        let count = serde_json::to_vec(&input).map_or(usize::MAX, |bytes| bytes.len());
        if count > MAX_INPUT_BYTES {
            return app_error(ReadError::invalid("Connector input exceeds 128 KiB."));
        }
        let prepared = match server.prepare(tool, input) {
            Ok(prepared) if prepared.tool == tool => prepared,
            Ok(_) => {
                return AppReply::error(
                    "invalid_tool",
                    "The connector returned a different tool. Check the tool list and try again.",
                );
            }
            Err(error) => return app_error(error),
        };
        let store = self.open_workspace.clone();
        let caller = admission.caller.clone();
        let context = tokio::task::spawn_blocking(move || {
            let workspace = store().ok()?;
            let chat = workspace.chat(&caller.chat_id).ok()?;
            let turn = chat.active_turn?.id;
            let recorded = workspace.connector_call_exists(id).ok()?;
            (!chat.trashed).then_some((turn, recorded))
        })
        .await;
        let Ok(Some((turn, recorded))) = context else {
            return AppReply::error(
                "no_active_chat",
                "Open the Workspace and run this command in an active Chat turn.",
            );
        };
        if !(admission.current)() || *self.shutdown.borrow() {
            return app_error(ReadError::stopped());
        }
        let fingerprint = fingerprint(connector, &prepared);
        let owner = Owner::from(&admission.caller);
        let (result, worker) = {
            let mut calls = self.calls.lock().unwrap_or_else(PoisonError::into_inner);
            calls.prune();
            if let Some(entry) = calls.entries.get(&calls.canonical(id)) {
                if entry.owner != owner || entry.fingerprint != fingerprint {
                    return unavailable();
                }
                (entry.answer.subscribe(), None)
            } else if recorded {
                return expired();
            } else if calls.entries.len() + calls.aliases.len() >= MAX_ENTRIES {
                return AppReply::error(
                    "busy",
                    "Too many connector calls. Wait a few minutes and try again.",
                );
            } else if let Some((original, result)) = (!again)
                .then(|| {
                    calls
                        .entries
                        .iter()
                        .filter(|(_, entry)| {
                            entry.owner == owner
                                && entry.turn == turn
                                && entry.fingerprint == fingerprint
                        })
                        .max_by_key(|(_, entry)| entry.started)
                        .map(|(id, entry)| (*id, entry.answer.subscribe()))
                })
                .flatten()
            {
                // The CLI printed this command's id before hearing from the app.
                calls.aliases.insert(id, original);
                (result, None)
            } else {
                let Some(lane) = self
                    .lanes
                    .get(connector)
                    .and_then(|lane| lane.clone().try_acquire_owned().ok())
                else {
                    return AppReply::error(
                        "busy",
                        "This connector has four active reads. Wait for a result and try again.",
                    );
                };
                let (answer, result) = watch::channel(None);
                calls.entries.insert(
                    id,
                    Entry {
                        owner,
                        turn: turn.clone(),
                        fingerprint,
                        answer,
                        started: Instant::now(),
                        finished: None,
                    },
                );
                (result, Some(lane))
            }
        };
        if let Some(lane) = worker {
            let broker = self.clone();
            let server = server.clone();
            let worker_admission = admission.clone();
            tokio::spawn(async move {
                let lane = lane;
                broker
                    .run_read(worker_admission, id, turn, prepared, server, shape)
                    .await;
                drop(lane);
                let broker = Arc::downgrade(&broker);
                tokio::time::sleep(RESULT_TTL).await;
                if let Some(broker) = broker.upgrade() {
                    broker
                        .calls
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .prune();
                }
            });
        }
        self.wait(result, id, 0, &admission).await
    }

    async fn run_read(
        &self,
        admission: ReadAdmission,
        id: Uuid,
        turn: String,
        prepared: PreparedRead,
        server: Arc<dyn ReadServer>,
        shape: ReadTool,
    ) {
        let started_at = chrono::Utc::now().to_rfc3339();
        let mut shutdown = self.shutdown.subscribe();
        let permit = || (admission.current)() && !*self.shutdown.borrow();
        let result = if !server.tools().contains(&shape) {
            Err(ReadError {
                code: "blocked",
                why: "The connector's reviewed tool changed before dispatch.",
                next: "Review the connector's tool settings before calling it again.",
            })
        } else if permit() {
            let read = server.read(&prepared, &permit);
            tokio::select! {
                biased;
                _ = shutdown.wait_for(|ended| *ended) => Err(ReadError::stopped()),
                result = tokio::time::timeout(READ_DEADLINE, read) => result.unwrap_or_else(|_| Err(ReadError {
                    code: "timeout",
                    why: "The connector did not answer within five minutes.",
                    next: "Check the service and use --again to request another read.",
                })),
            }
        } else {
            Err(ReadError::stopped())
        };
        let outcome = match result {
            Ok(answer) => CallOutcome::made(id, answer.text, answer.link),
            Err(error) => CallOutcome::failed(id, error),
        };
        let store = self.open_workspace.clone();
        let caller = admission.caller;
        let finished = FinishedRead {
            id,
            chat_id: caller.chat_id,
            turn_id: turn,
            participant_id: caller.participant_id,
            run_id: caller.run_id,
            agent_id: caller.agent_id,
            state: outcome.state,
            started_at,
            step: CallStep {
                connector: shape.connector.into(),
                tool: prepared.tool.into(),
                target: prepared.target,
                why: outcome.error.as_ref().map(|error| error.why.into()),
            },
        };
        let saved =
            tokio::task::spawn_blocking(move || store()?.finish_connector_read(finished)).await;
        let outcome = if matches!(saved, Ok(Ok(()))) {
            outcome
        } else {
            CallOutcome::failed(
                id,
                ReadError {
                    code: "workspace_error",
                    why: "Could not save the connector read in its Chat.",
                    next: "Check that the Workspace is available before trying again.",
                },
            )
        };
        let mut calls = self.calls.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(entry) = calls.entries.get_mut(&id) {
            entry.finished = Some(Instant::now());
            entry.answer.send_replace(Some(Arc::new(outcome)));
        }
        calls.prune();
    }

    async fn result(&self, admission: &ReadAdmission, id: Uuid, from: usize) -> AppReply {
        let owner = Owner::from(&admission.caller);
        let result = {
            let mut calls = self.calls.lock().unwrap_or_else(PoisonError::into_inner);
            calls.prune();
            calls
                .entries
                .get(&calls.canonical(id))
                .filter(|entry| entry.owner == owner)
                .map(|entry| entry.answer.subscribe())
        };
        if let Some(result) = result {
            return self.wait(result, id, from, admission).await;
        }
        let store = self.open_workspace.clone();
        let recorded = tokio::task::spawn_blocking(move || {
            store().and_then(|workspace| {
                workspace.has_connector_call(&owner.chat, owner.run.as_deref(), id)
            })
        })
        .await;
        if !(admission.current)() || *self.shutdown.borrow() {
            return app_error(ReadError::stopped());
        }
        if matches!(recorded, Ok(Ok(true))) {
            expired()
        } else {
            unavailable()
        }
    }

    async fn wait(
        &self,
        mut result: watch::Receiver<Option<Arc<CallOutcome>>>,
        requested: Uuid,
        from: usize,
        admission: &ReadAdmission,
    ) -> AppReply {
        let mut shutdown = self.shutdown.subscribe();
        let page = tokio::select! {
            biased;
            _ = shutdown.wait_for(|ended| *ended) => return app_error(ReadError::stopped()),
            result = tokio::time::timeout(WAIT_FOR_RESULT, result.wait_for(Option::is_some)) => match result {
                Ok(Ok(outcome)) => outcome.as_ref().map(|outcome| outcome.page(from)),
                _ => None,
            },
        };
        if !(admission.current)() {
            return app_error(ReadError::stopped());
        }
        reply(page.unwrap_or_else(|| CallPage::waiting(requested)))
    }
}

struct ReadRequest {
    connector: String,
    tool: String,
    input: Input,
    set: Vec<String>,
    again: bool,
    id: Uuid,
}

fn fingerprint(connector: &str, call: &PreparedRead) -> [u8; 32] {
    use sha2::{Digest, Sha256};

    fn sort(value: &mut Value) {
        match value {
            Value::Object(fields) => {
                fields.sort_keys();
                fields.values_mut().for_each(sort);
            }
            Value::Array(items) => items.iter_mut().for_each(sort),
            _ => (),
        }
    }
    let mut key = serde_json::json!([connector, call.tool, call.input]);
    sort(&mut key);
    Sha256::digest(key.to_string().as_bytes()).into()
}

fn reply(output: impl Serialize) -> AppReply {
    // CallPage's field order matters, so preserve it on CLI decoding when
    // converting this serializable projection to the app-channel JSON value.
    serde_json::to_value(output).map_or_else(
        |_| AppReply::error("internal_error", "Could not encode the connector response."),
        |output| AppReply::Success { output },
    )
}

fn app_error(error: ReadError) -> AppReply {
    AppReply::error(error.code, format!("{} {}", error.why, error.next))
}

fn expired() -> AppReply {
    AppReply::error(
        "result_expired",
        "This read's result expired or the app reopened. Make another read with --again if needed.",
    )
}

fn unavailable() -> AppReply {
    AppReply::error(
        "result_unavailable",
        "No connector result with that ID is available in this Chat. Check the ID printed by the original call.",
    )
}
