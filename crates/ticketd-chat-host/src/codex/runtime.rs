//! Codex commands and observations for one `codex app-server` process.
//!
//! The shared runtime coordinates the active turn and live requests. Codex handles
//! the app-server handshake, thread settings, and command and observation mapping.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use ticketd_core::ChatAttachmentContent;
use tokio::sync::{Notify, mpsc};
use tokio::time::{sleep_until, timeout};

use crate::{
    ADAPTER_CLOSE_TIMEOUT, Capabilities, CloseOutcome, DispatchOutcome, EventKind, EventStream,
    HarnessOptions, HarnessRuntime, HarnessUsage, InteractionResponse, InterruptOutcome,
    InterruptRequest, LoginState, NativeSubAgentId, OpenRequest, OpenedRuntime, Problem,
    ProblemKind, PromptAdmission, ProviderDetail, Refusal, RespondOutcome, RuntimeEvent,
    RuntimeGeneration, SendSubAgentRequest, SessionStart, SettingChange, SettingOutcome,
    StopBackgroundTaskOutcome, StopBackgroundTaskRequest, StopSubAgentOutcome, StopSubAgentRequest,
    Submission, SubmissionKind, UsageState,
};

use crate::attachment_input::AttachmentFiles;
use crate::connection::MAX_FRAME_BYTES;
use crate::handover::account::{ACCOUNT_CHANGED, OPENING_ACCOUNT, OpeningAccount};
use crate::json_rpc::{self, CallOutcome, Connection, Incoming, Peer, Reply, Response, RpcError};
use crate::stdio::Io;

use super::discovery;
use super::mapping::{
    Call, Session, acknowledged_turn, child_input_acknowledged, rejection_reason, unknown,
};
use super::report::{self, Overrides};
use super::ticket_tool::{self, Scope, TicketTool};

#[derive(Clone)]
pub(super) struct Options {
    pub client_version: String,
    /// How long a command waits for its RPC reply before reporting it as written.
    pub rpc_timeout: Duration,
    /// How long `close` waits for the process to exit after its input closes.
    pub close_timeout: Duration,
    /// Ask for the models and permission profiles once the thread is open.
    pub list_settings: bool,
    /// Ask `thread/backgroundTerminals/list` to reconcile background tasks (see
    /// `mapping::background`).
    pub reconcile_terminals: bool,
    pub profile: Option<ProfileBinding>,
    pub pictures: crate::step_pictures::Pictures,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            client_version: env!("CARGO_PKG_VERSION").to_owned(),
            rpc_timeout: Duration::from_secs(30),
            close_timeout: ADAPTER_CLOSE_TIMEOUT,
            list_settings: true,
            reconcile_terminals: true,
            profile: None,
            pictures: crate::step_pictures::Pictures::default(),
        }
    }
}

#[derive(Clone)]
pub(super) struct ProfileBinding {
    pub accounts: super::CodexAccounts,
    pub id: uuid::Uuid,
    pub expected: String,
    pub revision: Arc<tokio::sync::RwLock<u64>>,
    pub opened: u64,
}

#[derive(Default)]
struct CodexPeer {
    session: Session,
    account_updates: u64,
    login_completions: Option<mpsc::Sender<(String, bool)>>,
    /// Set for a thread that can call the ticketd CLI as its own tool.
    ticket_tool: Option<Arc<TicketTool>>,
    attachment_files: Vec<AttachmentFiles>,
    tool_flush_wake: Arc<Notify>,
}

impl Peer for CodexPeer {
    type Call = Call;

    fn replied(&mut self, call: Call, reply: &Reply, late: bool) -> Vec<EventKind> {
        self.session.reply(&call, reply, late)
    }

    fn follow_ups(&mut self) -> Vec<(String, Value, Call)> {
        self.session.take_follow_ups()
    }

    fn received(&mut self, incoming: Incoming) -> (Vec<EventKind>, Option<Response>) {
        let events = match incoming {
            Incoming::Request {
                id,
                method,
                mut params,
            } => {
                if method == ticket_tool::CALL_METHOD
                    && let Some(tool) = &self.ticket_tool
                {
                    let ours = self.session.thread().is_some_and(|thread| {
                        !thread.trim().is_empty() && params["threadId"].as_str() == Some(thread)
                    });
                    let called = params["tool"].as_str() == Some(tool.name())
                        && params["namespace"].is_null();
                    let response = if ours && called {
                        let input = params.get_mut("arguments").map_or(Value::Null, Value::take);
                        tool.answer(id, input)
                    } else {
                        Response::Immediate(json!({"id": id, "error": {
                            "code": -32601,
                            "message": format!(
                                "ticketd offers only its own `{}` tool on this thread",
                                tool.name()
                            ),
                        }}))
                    };
                    return (Vec::new(), Some(response));
                }
                let (events, response) = self.session.server_request(&id, &method, &params);
                return (events, response.map(Response::Immediate));
            }
            Incoming::Notification { method, params } => {
                if method == "account/updated" {
                    self.account_updates += 1;
                }
                if method == "account/login/completed"
                    && let Some(completions) = &self.login_completions
                    && let Some(id) = params["loginId"].as_str()
                    && let Some(success) = params["success"].as_bool()
                {
                    let _ = completions.try_send((id.to_owned(), success));
                }
                let check_flush = method == "item/commandExecution/outputDelta";
                let prev_due = check_flush
                    .then(|| self.session.next_coalesced_flush())
                    .flatten();
                let events = self.session.notification(&method, &params);
                if check_flush
                    && let Some(next_due) = self.session.next_coalesced_flush()
                    && prev_due.is_none_or(|prev| next_due < prev)
                {
                    self.tool_flush_wake.notify_one();
                }
                events
            }
            Incoming::UnknownReply { id } => {
                vec![unknown("reply to an unknown request", &json!({"id": id}))]
            }
            Incoming::Malformed { bytes } => {
                vec![unknown(
                    "a line that is not JSON-RPC",
                    &json!({"bytes": bytes}),
                )]
            }
            Incoming::Oversized { bytes } => {
                let payload = json!({"bytes": bytes, "limit": MAX_FRAME_BYTES});
                vec![unknown("a frame over the size limit", &payload)]
            }
        };
        (events, None)
    }

    fn retain_on_loss(&mut self, events: &mut Vec<EventKind>) {
        events.extend(self.session.flush_coalesced_tools(true));
    }

    fn disconnected(&mut self) {
        if let Some(tool) = self.ticket_tool.take() {
            tool.close();
        }
        self.attachment_files.clear();
        self.login_completions = None;
        self.session.disconnected();
        self.tool_flush_wake.notify_one();
    }
}

pub(super) struct AppServer {
    rpc: Arc<Connection<CodexPeer>>,
    options: Options,
}

#[derive(Debug, Clone, Default)]
pub(super) struct InitializeInfo {
    pub platform: Option<String>,
    pub user_agent: Option<String>,
}

/// Parses Codex's version from `initialize.userAgent` (first `<name>/<semver>` token only).
/// Never matches OS or client versions later in the string.
pub(super) fn version_from_user_agent(user_agent: &str) -> Option<String> {
    let first = user_agent.split_whitespace().next()?;
    let (name, raw) = first.split_once('/')?;
    if name.is_empty() {
        return None;
    }
    discovery::parse_version(raw)?;
    Some(raw.to_owned())
}

pub(super) enum ListError {
    App(String),
    TransportLost(String),
}

impl ListError {
    #[cfg(test)]
    pub(super) fn into_message(self) -> String {
        match self {
            Self::App(msg) | Self::TransportLost(msg) => msg,
        }
    }
}

enum SystemAccountCheck {
    Opening,
    BeforePrompt,
}

impl AppServer {
    pub(super) fn is_alive(&self) -> bool {
        !self.rpc.state().is_closed()
    }

    pub(super) fn close_on_drop(&self) {
        self.rpc.close_on_drop();
    }

    pub(super) fn login_completions(&self) -> mpsc::Receiver<(String, bool)> {
        let (send, receive) = mpsc::channel(4);
        self.rpc.state().peer.login_completions = Some(send);
        receive
    }

    pub(super) fn start(
        io: Io,
        generation: RuntimeGeneration,
        options: Options,
    ) -> (Arc<Self>, EventStream) {
        let tool_flush_wake = Arc::new(Notify::new());
        let (rpc, events, sender) = Connection::start(
            io,
            CodexPeer {
                tool_flush_wake: Arc::clone(&tool_flush_wake),
                ..Default::default()
            },
            generation,
            json_rpc::Options {
                harness: &ticketd_core::harnesses::CODEX,
                include_version: false,
                reply_timeout: options.rpc_timeout,
            },
        );
        let this = Arc::new(Self { rpc, options });
        this.rpc.state().peer.session.background.reconcile = this.options.reconcile_terminals;
        tokio::spawn(flush_coalesced_tools_loop(
            Arc::clone(&this.rpc),
            sender,
            tool_flush_wake,
        ));
        (this, events)
    }

    async fn call(
        &self,
        method: &str,
        prepare: impl FnOnce(&mut Session) -> Result<(Value, Call), Refusal>,
    ) -> CallOutcome {
        self.rpc
            .call(method, |peer| prepare(&mut peer.session))
            .await
    }

    pub(super) async fn request(&self, method: &str, params: Value) -> CallOutcome {
        self.call(method, |_| Ok((params, Call::Plain))).await
    }

    /// `initialize`, then the `initialized` notification the protocol requires.
    /// Returns the platform Codex reports it runs on. `experimental` opts into the
    /// experimental API, which declaring a tool on the thread needs and which ending a
    /// sub-agent's commands needs (`thread/backgroundTerminals/clean`); the probes do not
    /// use it.
    pub(super) async fn initialize(&self, experimental: bool) -> Result<InitializeInfo, Problem> {
        let client = json!({
            "name": "ticketd",
            "title": "ticketd",
            "version": self.options.client_version,
        });
        let mut params = json!({"clientInfo": client});
        if experimental {
            params["capabilities"] = json!({"experimentalApi": true});
        }
        match self.request("initialize", params).await {
            CallOutcome::Reply(reply) => {
                let info = InitializeInfo {
                    platform: reply["platformOs"].as_str().map(str::to_owned),
                    user_agent: reply["userAgent"].as_str().map(str::to_owned),
                };
                self.rpc
                    .write(|_| Ok(json!({"method": "initialized"})))
                    .await
                    .map_err(|_| self.startup_problem("initialized", CallOutcome::Lost))?;
                Ok(info)
            }
            failure => Err(self.startup_problem("initialize", failure)),
        }
    }

    pub(super) async fn read_account(&self) -> Option<Value> {
        match self
            .request("account/read", json!({"refreshToken": false}))
            .await
        {
            CallOutcome::Reply(account) => Some(account),
            _ => None,
        }
    }

    /// Whether Codex's Windows sandbox can start, asked before an unattended run's
    /// first turn so the run fails at once instead of on its first command. A Codex
    /// that does not know the question, or cannot answer it, is not blocked: the
    /// run goes on as it would have.
    async fn windows_sandbox_problem(&self) -> Option<Problem> {
        let CallOutcome::Reply(reply) = self.request("windowsSandbox/readiness", json!(null)).await
        else {
            return None;
        };
        let status = reply["status"]
            .as_str()
            .filter(|status| *status != "ready")?;
        Some(Problem {
            kind: ProblemKind::Other,
            message: "Codex could not start its sandbox on this computer. Update Codex \
                      (`codex update`) and try again."
                .to_owned(),
            detail: Some(ProviderDetail::new("windowsSandbox/readiness", status)),
            resets_at: None,
        })
    }

    async fn profile_verified(&self) -> bool {
        let Some(profile) = &self.options.profile else {
            return false;
        };
        if !profile
            .accounts
            .get(profile.id)
            .is_ok_and(|account| account.is_some())
            || !profile
                .accounts
                .identity(profile.id)
                .is_ok_and(|identity| identity == profile.expected)
        {
            return false;
        }
        timeout(crate::CHECK_TIMEOUT, self.read_account())
            .await
            .ok()
            .flatten()
            .is_some_and(|reply| profile_login(&reply, &profile.expected) == LoginState::SignedIn)
    }

    async fn system_account_matches(&self, expected: &str) -> bool {
        self.read_account().await.is_some_and(|reply| {
            login_state(&reply) == LoginState::SignedIn
                && super::usage::handover_identity(&reply).as_deref() == Some(expected)
        })
    }

    async fn verify_system_account(
        &self,
        expected: &str,
        check: SystemAccountCheck,
    ) -> Option<u64> {
        timeout(crate::CHECK_TIMEOUT, async {
            let before = self.rpc.state().peer.account_updates;
            if !self.system_account_matches(expected).await {
                return None;
            }
            let after = self.rpc.state().peer.account_updates;
            if before == after {
                return Some(after);
            }
            // Codex 0.177.4 can announce its existing login during startup. A
            // single update can be checked again on this process, only after a
            // matching answer and within the original deadline.
            if !matches!(check, SystemAccountCheck::Opening)
                || after.checked_sub(before) != Some(1)
                || !self.system_account_matches(expected).await
            {
                return None;
            }
            (self.rpc.state().peer.account_updates == after).then_some(after)
        })
        .await
        .ok()
        .flatten()
    }

    async fn open_thread(
        &self,
        request: &OpenRequest,
        expected_account: Option<&str>,
    ) -> Result<Capabilities, Problem> {
        let init = self.initialize(true).await?;
        if let Some(account) = &request.codex_account
            && !self.profile_verified().await
        {
            return Err(super::account_unavailable(&account.name));
        }
        if let Some(expected) = expected_account
            && self
                .verify_system_account(expected, SystemAccountCheck::Opening)
                .await
                .is_none()
        {
            return Err(Problem {
                kind: ProblemKind::Other,
                message: ACCOUNT_CHANGED.to_owned(),
                detail: None,
                resets_at: None,
            });
        }
        if request.unattended.is_some()
            && init.platform.as_deref() == Some("windows")
            && let Some(problem) = self.windows_sandbox_problem().await
        {
            return Err(problem);
        }
        // For a person's Chat only the working directory is passed: model, approval
        // policy, sandbox and instructions stay whatever their Codex configuration
        // says. An unattended session is told what it may do, again with every turn.
        let cwd = request.working_directory.to_string_lossy();
        let (method, mut params) = match &request.session {
            SessionStart::New => ("thread/start", json!({"cwd": cwd})),
            SessionStart::Resume(thread) => (
                "thread/resume",
                json!({"threadId": thread.0, "cwd": cwd, "excludeTurns": true}),
            ),
            SessionStart::Branch { session, up_to } => {
                let mut params = json!({
                    "threadId": session.0,
                    "lastTurnId": up_to,
                    "cwd": cwd,
                    "excludeTurns": true,
                });
                if let Some(model) = &request.settings.model {
                    params["model"] = json!(model);
                }
                ("thread/fork", params)
            }
        };
        // A template builder's Chat runs in the same sandbox, with the person there:
        // no shell, read-only, approvals declined, and ticketd's tool (ADR 0119).
        let limits = request
            .unattended
            .clone()
            .or_else(|| request.draft_only.then(crate::contract::draft_only_tools));
        if let Some(unattended) = &limits {
            let (thread, turn) = super::unattended_params(
                unattended,
                &request.working_directory,
                request.scratchpad.as_deref(),
                super::step_temporary(request).as_deref(),
            );
            merge(&mut params, thread);
            let config = self.effective_config(&cwd).await;
            let mut overrides = super::personal_tools_off(config.as_ref());
            merge(&mut overrides, super::switch_overrides(&unattended.tools));
            params["config"] = overrides;
            // A resumed thread keeps its environments: the request has no field for them.
            if matches!(request.session, SessionStart::New)
                && super::has_no_environment(&unattended.tools)
            {
                params["environments"] = json!([]);
            }
            self.rpc.state().peer.session.turn_overrides = Some(turn);
            if request.ticketd_cli.is_some() {
                // ticketd's own tool is how the agent reaches its tickets: Codex's
                // shell may be off and its sandbox read-only.
                // A resumed thread keeps the tool it was started with.
                if matches!(request.session, SessionStart::New) {
                    params["dynamicTools"] = json!([ticket_tool::spec(Scope::Everything)]);
                }
                params["developerInstructions"] = json!(ticket_tool::INSTRUCTIONS);
            }
        } else if request.taken_over {
            let config = self.effective_config(&cwd).await;
            merge(&mut params, super::own_approvals(config.as_ref()));
        }
        if request.isolate_memory {
            merge(
                &mut params,
                json!({"config": {
                    "memories.use_memories": false,
                    "memories.generate_memories": false,
                }}),
            );
        }
        // A Chat taken over from a run resumes a thread that was started with the
        // tool, which Codex may still offer its model: answer it, as the person's
        // own Chat (no run). A person's own Chat has the Design tool. Codex takes a
        // tool only with `thread/start`, but a resumed or branched thread may have
        // been started with it, so it is answered there too.
        let scope = if limits.is_some() || request.taken_over {
            Some(Scope::Everything)
        } else {
            request.design_tool.then_some(Scope::Design)
        };
        if let Some(tool) = scope.and_then(|scope| TicketTool::of(scope, request)) {
            if tool.name() == ticketd_core::DESIGN_TOOL
                && matches!(request.session, SessionStart::New)
            {
                params["dynamicTools"] = json!([ticket_tool::spec(Scope::Design)]);
            }
            self.rpc.state().peer.ticket_tool = Some(Arc::new(tool));
        }
        let result = match self.call(method, |_| Ok((params, Call::OpenThread))).await {
            CallOutcome::Reply(result) => result,
            CallOutcome::Error(error) if method == "thread/resume" => {
                return Err(resume_problem(&error));
            }
            CallOutcome::Error(error) if method == "thread/fork" => {
                return Err(fork_problem(&error));
            }
            failure => return Err(self.startup_problem(method, failure)),
        };
        let opened = result.pointer("/thread/id").and_then(Value::as_str);
        match (&request.session, opened) {
            (SessionStart::New, Some(_)) => {}
            (SessionStart::Resume(wanted), Some(opened)) if wanted.0 == opened => {}
            (SessionStart::Branch { session, .. }, Some(opened)) if session.0 != opened => {}
            _ => {
                return Err(Problem {
                    kind: ProblemKind::Other,
                    message: format!("Codex answered {method} without the expected thread"),
                    detail: None,
                    resets_at: None,
                });
            }
        }
        let version = result.pointer("/thread/cliVersion").and_then(Value::as_str);
        Ok(discovery::capabilities(version))
    }

    /// The person's Codex configuration as it applies in `cwd`, or `None` when Codex
    /// would not say.
    async fn effective_config(&self, cwd: &str) -> Option<Value> {
        match self.request("config/read", json!({"cwd": cwd})).await {
            CallOutcome::Reply(mut result) => Some(result["config"].take()),
            _ => None,
        }
    }

    fn startup_problem(&self, step: &str, outcome: CallOutcome) -> Problem {
        let (message, detail) = match outcome {
            CallOutcome::Error(error) => (
                format!("Codex refused {step}: {}", rejection_reason(&error)),
                Some(ProviderDetail::new(step, &error.data.to_string())),
            ),
            CallOutcome::TimedOut => (
                format!(
                    "Codex app-server did not answer {step} within {} seconds",
                    self.options.rpc_timeout.as_secs()
                ),
                Some(ProviderDetail::new("stderr", &self.rpc.stderr())),
            ),
            CallOutcome::Lost | CallOutcome::Refused(_) | CallOutcome::Reply(_) => (
                format!("Codex app-server stopped during {step}"),
                Some(ProviderDetail::new("stderr", &self.rpc.stderr())),
            ),
        };
        Problem {
            kind: ProblemKind::Other,
            message,
            detail,
            resets_at: None,
        }
    }

    pub(super) async fn close(&self) -> CloseOutcome {
        // Closing app-server's input makes it end the session and exit.
        self.rpc
            .close(
                self.options.close_timeout,
                "Codex app-server",
                "tools it started may still be running",
            )
            .await
    }
}

fn resume_problem(error: &RpcError) -> Problem {
    // ponytail: recognized by wording because the protocol documents no error code
    // for a missing thread. On codex-cli 0.172.0, `thread/resume` of an unknown id fails
    // with -32600 "no rollout found for thread id ...", which the wording below matches.
    let message = error.message.to_lowercase();
    let missing = ["not found", "no rollout", "does not exist", "no such"]
        .iter()
        .any(|wording| message.contains(wording));
    Problem {
        kind: if missing {
            ProblemKind::NativeHistoryUnavailable
        } else {
            ProblemKind::Other
        },
        message: format!(
            "Codex could not resume the session: {}",
            rejection_reason(error)
        ),
        detail: Some(ProviderDetail::new(
            "thread/resume",
            &error.data.to_string(),
        )),
        resets_at: None,
    }
}

fn fork_problem(error: &RpcError) -> Problem {
    let message = error.message.to_lowercase();
    let missing = ["not found", "no rollout", "does not exist", "no such"]
        .iter()
        .any(|wording| message.contains(wording));
    Problem {
        kind: if missing {
            ProblemKind::NativeHistoryUnavailable
        } else {
            ProblemKind::Other
        },
        message: format!(
            "Codex could not branch the session: {}",
            rejection_reason(error)
        ),
        detail: Some(ProviderDetail::new("thread/fork", &error.data.to_string())),
        resets_at: None,
    }
}

/// The permission choice a person's Chat runs with when opened again, from its record:
/// the one recorded (`reopen_with`), else how its thread last opened (Full access when
/// that never asked and had no sandbox). `None` without a record.
pub(super) fn recorded_permission(recorded: Option<&str>) -> Option<String> {
    let recorded: Value = serde_json::from_str(recorded?).ok()?;
    if let Some(choice) = recorded[super::report::REOPEN_WITH]["permission"]
        .as_str()
        .filter(|choice| [super::report::OWN_SETTINGS, super::report::FULL_ACCESS].contains(choice))
    {
        return Some(choice.to_owned());
    }
    let opened = recorded.get("approvalPolicy").is_some() || recorded.get("sandbox").is_some();
    let full =
        recorded["approvalPolicy"] == "never" && recorded["sandbox"]["type"] == "dangerFullAccess";
    opened.then(|| {
        if full {
            super::report::FULL_ACCESS
        } else {
            super::report::OWN_SETTINGS
        }
        .to_owned()
    })
}

/// `recorded` with `choice` as the one a session opened for the Chat again applies;
/// the person's own approval policy and sandbox (`own`) stay as recorded.
pub(super) fn record_choice(recorded: Option<&str>, choice: &str) -> Option<String> {
    let mut recorded: Value = serde_json::from_str(recorded?).ok()?;
    let reopen = recorded
        .as_object_mut()?
        .entry(super::report::REOPEN_WITH)
        .or_insert_with(|| json!({}));
    if !reopen.is_object() {
        *reopen = json!({});
    }
    reopen["permission"] = json!(choice);
    Some(recorded.to_string())
}

/// The person's own approval policy and sandbox, as the Chat's last session recorded
/// them with its settings (`own`).
fn recorded_own(recorded: Option<&str>) -> Option<Value> {
    let recorded: Value = serde_json::from_str(recorded?).ok()?;
    let own = recorded.get("own")?;
    (own.get("approvalPolicy")
        .is_some_and(|policy| !policy.is_null())
        && own.get("sandboxPolicy").is_some_and(Value::is_object))
    .then(|| own.clone())
}

/// Adds the fields of `extra` to `params`; both are JSON objects.
fn merge(params: &mut Value, extra: Value) {
    if let (Some(params), Value::Object(extra)) = (params.as_object_mut(), extra) {
        params.extend(extra);
    }
}

/// Starts the handshake and a new or resumed thread over an already spawned process.
pub(super) async fn open_over(
    io: Io,
    request: &OpenRequest,
    options: Options,
) -> Result<OpenedRuntime, Problem> {
    let (connection, events) = AppServer::start(io, request.generation, options);
    {
        let mut state = connection.rpc.state();
        let session = &mut state.peer.session;
        if request.unattended.is_none() {
            session.pictures = Some(
                connection
                    .options
                    .pictures
                    .session(request.chat_id.clone())
                    .in_folder(request.working_directory.clone()),
            );
        }
        let reports = &mut session.reports;
        // New Chat's picks go out with the first turn, as a later change would.
        reports.overrides = Overrides {
            model: request.settings.model.clone(),
            effort: request.settings.effort.clone(),
            permission: request
                .settings
                .permission
                .clone()
                .filter(|_| !request.draft_only),
        };
        // A person's own settings: what the Chat's last session recorded when its
        // thread is resumed, since that thread may still have Full access, or else
        // the thread's reply. A new thread's reply is always theirs. A Chat taken
        // over from a run has its approvals set back to the person's at this resume,
        // and its record is the agent's.
        reports.persons = request.unattended.is_none() && !request.draft_only;
        reports.builder = request.draft_only;
        if reports.persons && !request.taken_over {
            if matches!(
                request.session,
                SessionStart::Resume(_) | SessionStart::Branch { .. }
            ) {
                reports.own = recorded_own(request.recorded_settings.as_deref());
            }
            // The choice the Chat ran with applies again, as it was shown.
            if reports.overrides.permission.is_none() {
                reports.overrides.permission =
                    recorded_permission(request.recorded_settings.as_deref());
            }
        }
    }
    let expected_account = match OPENING_ACCOUNT.try_with(Clone::clone) {
        Ok(Some(OpeningAccount::SystemCodex(identity))) => Some(identity),
        _ => None,
    };
    match connection
        .open_thread(request, expected_account.as_deref())
        .await
    {
        Ok(capabilities) => {
            if connection.options.list_settings {
                // The lists may take Codex a network round trip: the session opens
                // without waiting, and their replies become settings as they arrive.
                let cwd = request.working_directory.to_string_lossy().into_owned();
                let lists = Arc::clone(&connection);
                tokio::spawn(async move {
                    let models = lists.call("model/list", |_| Ok((json!({}), Call::ListModels)));
                    let _ = models.await;
                    let params = json!({"cwd": cwd});
                    let profiles = lists.call("permissionProfile/list", |_| {
                        Ok((params, Call::ListPermissionProfiles))
                    });
                    let _ = profiles.await;
                });
            }
            Ok(OpenedRuntime {
                runtime: Arc::new(CodexRuntime {
                    steering: capabilities.steering.behavior().is_some(),
                    connection,
                    expected_account: Mutex::new(expected_account),
                }),
                events,
                capabilities,
            })
        }
        Err(problem) => {
            connection.close().await;
            Err(problem)
        }
    }
}

/// Asks app-server which account it would use. Reads no credential and starts no
/// thread; the process is closed afterwards.
#[cfg(test)]
pub(super) async fn probe_login(io: Io, options: Options) -> LoginState {
    probe_account(io, options, false, None)
        .await
        .ok()
        .flatten()
        .as_ref()
        .map_or(LoginState::Unknown, login_state)
}

pub(super) async fn probe_account(
    io: Io,
    options: Options,
    named: bool,
    mut cancel: Option<&mut tokio::sync::oneshot::Receiver<()>>,
) -> Result<Option<Value>, super::CodexSignIn> {
    let (connection, _events) = AppServer::start(io, RuntimeGeneration(0), options);
    let read = async {
        // Named account/read must include the same workspace routing as Chat startup.
        match connection.initialize(named).await {
            Ok(_) => connection.read_account().await,
            Err(_) => None,
        }
    };
    // A Codex that is slow to start (its MCP servers, say) is "not checked", not a
    // check that never ends.
    let read = timeout(crate::CHECK_TIMEOUT, read);
    // Keep ownership through close even when verification is canceled.
    let result = if let Some(cancel) = cancel.as_deref_mut() {
        tokio::select! {
            biased;
            _ = cancel => Err(super::CodexSignIn::Canceled),
            reply = read => Ok(reply.ok().flatten()),
        }
    } else {
        Ok(read.await.ok().flatten())
    };
    connection.close().await;
    if result.is_ok() && cancel.is_some_and(|cancel| cancel.try_recv().is_ok()) {
        return Err(super::CodexSignIn::Canceled);
    }
    result
}

/// Only Codex can clear its own login. Recheck the identity before signing it out.
pub(super) async fn discard_rejected_login(io: Io, options: Options, rejected: &str) -> bool {
    let (connection, _events) = AppServer::start(io, RuntimeGeneration(0), options);
    let cleared = timeout(crate::CHECK_TIMEOUT, async {
        connection.initialize(true).await.ok()?;
        if account_identity(&connection.read_account().await?).as_deref() != Some(rejected) {
            return None;
        }
        let CallOutcome::Reply(_) = connection.request("account/logout", Value::Null).await else {
            return None;
        };
        (login_state(&connection.read_account().await?) == LoginState::SignedOut).then_some(())
    })
    .await;
    connection.close().await;
    matches!(cleared, Ok(Some(())))
}

pub(super) fn account_identity(reply: &Value) -> Option<String> {
    if login_state(reply) != LoginState::SignedIn {
        return None;
    }
    let identifier = reply["userId"]
        .as_str()
        .filter(|value| !value.trim().is_empty())?;
    let encoded = json!([identifier, account_workspace(reply)]).to_string();
    Some(format!("v1:{:x}", Sha256::digest(encoded)))
}

pub(super) fn account_workspace(reply: &Value) -> Option<&str> {
    reply
        .pointer("/workspaceRouting/chatgptAccountId")
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
}

pub(super) fn profile_login(reply: &Value, expected: &str) -> LoginState {
    match login_state(reply) {
        LoginState::SignedIn => match account_identity(reply) {
            Some(actual) if actual == expected => LoginState::SignedIn,
            Some(_) => LoginState::SignedOut,
            None => LoginState::Unknown,
        },
        login => login,
    }
}

/// Reads account sign-in and rate limits on an already-initialized [`AppServer`].
/// Returns `None` if the connection was lost or did not answer `account/read`.
pub(super) async fn read_login_and_usage(
    connection: &AppServer,
    expected: Option<&str>,
) -> Option<(LoginState, HarnessUsage)> {
    let profile_problem = |reply: &Value| {
        let expected = expected?;
        match profile_login(reply, expected) {
            LoginState::SignedIn => None,
            LoginState::SignedOut => Some((LoginState::SignedOut, UsageState::SignedOut)),
            LoginState::NonSubscription => {
                Some((LoginState::NonSubscription, UsageState::NotReported))
            }
            LoginState::Unknown => Some((LoginState::Unknown, UsageState::IdentityUnknown)),
        }
    };
    let mut before = connection.read_account().await?;
    if let Some((login, state)) = profile_problem(&before) {
        return Some((login, HarnessUsage::empty(state)));
    }
    let before_login = login_state(&before);
    if before_login != LoginState::SignedIn {
        return Some((before_login, super::usage::account_usage(&before)));
    }
    // Codex 0.177.4 emits an asynchronous startup `account/updated` notification
    // right after `initialize`; retry once on the same connection when the account
    // stays signed in so valid limits are not discarded by that startup race.
    for attempt in 0..2 {
        let updates = connection.rpc.state().peer.account_updates;
        let limits = connection
            .request("account/rateLimits/read", Value::Null)
            .await;
        let after = connection.read_account().await?;
        if let Some((login, state)) = profile_problem(&after) {
            return Some((login, HarnessUsage::empty(state)));
        }
        let after_login = login_state(&after);
        if updates != connection.rpc.state().peer.account_updates {
            if attempt == 0 && after_login == LoginState::SignedIn {
                before = after;
                continue;
            }
            return Some((after_login, HarnessUsage::empty(UsageState::Unavailable)));
        }
        let mut usage = super::usage::account_usage(&after);
        if let CallOutcome::Reply(limits) = limits
            && super::usage::same_account(&before, &after)
            && super::usage::limits_for_account(&limits, &after)
        {
            super::usage::apply_limits(&mut usage, &limits);
        }
        return Some((after_login, usage));
    }
    None
}

/// No session or turn is needed to read an account's usage. Check the account
/// again after the rate-limit request, which takes a network round trip.
#[cfg(test)]
pub(super) async fn probe_usage(io: Io, options: Options) -> HarnessUsage {
    read_usage(io, options, None).await
}

#[cfg(test)]
pub(super) async fn probe_profile_usage(io: Io, options: Options, expected: &str) -> HarnessUsage {
    read_usage(io, options, Some(expected)).await
}

#[cfg(test)]
async fn read_usage(io: Io, options: Options, expected: Option<&str>) -> HarnessUsage {
    let (connection, _events) = AppServer::start(io, RuntimeGeneration(0), options);
    let read = async {
        connection.initialize(expected.is_some()).await.ok()?;
        read_login_and_usage(&connection, expected)
            .await
            .map(|(_, usage)| usage)
    };
    let usage = timeout(crate::CHECK_TIMEOUT, read).await.ok().flatten();
    connection.close().await;
    usage.unwrap_or_else(|| HarnessUsage::empty(UsageState::Unavailable))
}

/// Asks app-server for its models, each with its efforts, and its permission
/// profiles. Starts no thread and sends nothing to a model; the process is closed
/// afterwards. `Err` says why Codex did not list its models.
#[cfg(test)]
pub(super) async fn probe_options(io: Io, options: Options) -> Result<HarnessOptions, String> {
    let (connection, _events) = AppServer::start(io, RuntimeGeneration(0), options);
    let listed = timeout(crate::CHECK_TIMEOUT, async {
        connection
            .initialize(false)
            .await
            .map_err(|problem| problem.message)?;
        list_options_initialized(&connection)
            .await
            .map_err(ListError::into_message)
    })
    .await
    .unwrap_or_else(|_| Err("Codex took too long to list its models".to_owned()));
    connection.close().await;
    listed
}

/// Lists models and optional permission profiles on an already-initialized [`AppServer`].
pub(super) async fn list_options_initialized(
    connection: &AppServer,
) -> Result<HarnessOptions, ListError> {
    let models = list_all(connection, "model/list", json!({})).await?;
    // Profiles are optional: an older Codex has no such list, unless transport died.
    let profiles = match list_all(connection, "permissionProfile/list", json!({})).await {
        Ok(profiles) => Some(profiles),
        Err(ListError::App(_)) => None,
        Err(err @ ListError::TransportLost(_)) => return Err(err),
    };
    Ok(report::listed_options(&models, profiles.as_deref()))
}

/// Lists enabled skills for `folder` on an already-initialized [`AppServer`].
pub(super) async fn list_skills_initialized(
    connection: &AppServer,
    folder: &std::path::Path,
) -> Result<Vec<crate::HarnessSkill>, ListError> {
    let entries = list_all(
        connection,
        "skills/list",
        json!({"cwds": [folder.to_string_lossy()]}),
    )
    .await?;
    let skills = entries
        .first()
        .and_then(|entry| entry["skills"].as_array())
        .ok_or_else(|| {
            ListError::App("Codex answered skills/list without skills for the folder".to_owned())
        })?;
    let mut names = std::collections::HashSet::new();
    Ok(skills
        .iter()
        .filter_map(|skill| {
            let name = skill["name"].as_str()?;
            if skill["enabled"].as_bool() != Some(true) || name.is_empty() || !names.insert(name) {
                return None;
            }
            Some(crate::HarnessSkill {
                name: name.to_owned(),
                description: skill["shortDescription"]
                    .as_str()
                    .or_else(|| skill["description"].as_str())
                    .unwrap_or_default()
                    .to_owned(),
            })
        })
        .collect())
}

/// Probes the installed Codex's skill catalog without opening a thread.
#[cfg(test)]
pub(super) async fn probe_skills(
    io: Io,
    options: Options,
    folder: &std::path::Path,
) -> Result<Vec<crate::HarnessSkill>, String> {
    let (connection, _events) = AppServer::start(io, RuntimeGeneration(0), options);
    let listed = timeout(crate::CHECK_TIMEOUT, async {
        connection
            .initialize(false)
            .await
            .map_err(|problem| problem.message)?;
        list_skills_initialized(&connection, folder)
            .await
            .map_err(ListError::into_message)
    })
    .await
    .unwrap_or_else(|_| Err("Codex took too long to list its skills".to_owned()));
    connection.close().await;
    listed
}

pub(super) const MAX_LIST_PAGES: usize = 64;

/// Every page of a `*/list` request, following `nextCursor` with full cycle detection.
async fn list_all(
    connection: &AppServer,
    method: &str,
    mut params: Value,
) -> Result<Vec<Value>, ListError> {
    let mut all = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for _ in 0..MAX_LIST_PAGES {
        let reply = match connection.request(method, params.clone()).await {
            CallOutcome::Reply(reply) => reply,
            CallOutcome::Error(error) => return Err(ListError::App(rejection_reason(&error))),
            CallOutcome::TimedOut => {
                return Err(ListError::TransportLost(format!(
                    "Codex did not answer {method}"
                )));
            }
            CallOutcome::Lost | CallOutcome::Refused(_) => {
                return Err(ListError::TransportLost(format!(
                    "Codex app-server stopped during {method}"
                )));
            }
        };
        let page = reply
            .get("data")
            .and_then(Value::as_array)
            .ok_or_else(|| ListError::App(format!("Codex answered {method} without a list")))?;
        all.extend(page.iter().cloned());
        match reply.get("nextCursor").and_then(Value::as_str) {
            Some(next) if !next.is_empty() && seen.insert(next.to_owned()) => {
                params["cursor"] = json!(next);
            }
            _ => return Ok(all),
        }
    }
    Err(ListError::App(format!(
        "Codex returned too many pages for {method}"
    )))
}

pub(super) fn login_state(account: &Value) -> LoginState {
    let kind = account.pointer("/account/type").and_then(Value::as_str);
    let requires_openai_auth = account.get("requiresOpenaiAuth").and_then(Value::as_bool);
    match (kind, requires_openai_auth) {
        (Some("chatgpt"), _) => LoginState::SignedIn,
        (Some(_), _) => LoginState::NonSubscription,
        (None, Some(true)) => LoginState::SignedOut,
        (None, _) => LoginState::Unknown,
    }
}

struct CodexRuntime {
    connection: Arc<AppServer>,
    /// The approved system login applies to the handoff's first prompt only.
    expected_account: Mutex<Option<String>>,
    /// Whether the effective capabilities include steering.
    steering: bool,
}

/// Flushes coalesced live command output once its throttle interval elapses.
/// Sleeps on `wake` with no timer armed whenever no tool has dirty coalesced output,
/// so idle Codex sessions perform zero wakeups.
async fn flush_coalesced_tools_loop(
    rpc: Arc<Connection<CodexPeer>>,
    events: mpsc::Sender<RuntimeEvent>,
    wake: Arc<Notify>,
) {
    let generation = rpc.generation();
    loop {
        let mut channel_full = false;
        let next_due = {
            let mut state = rpc.state();
            if state.is_closed() {
                break;
            }
            // Reserve permits and enqueue while holding `rpc.state()` so
            // `ToolUpdated { Running }` can never overtake a subsequent
            // `item/completed`, `turn/completed`, or disconnect emitted under
            // the same lock.
            while state.peer.session.has_due_coalesced_tool(false) {
                match events.try_reserve() {
                    Ok(permit) => {
                        if let Some(kind) = state.peer.session.take_next_due_coalesced_tool(false) {
                            permit.send(RuntimeEvent { generation, kind });
                        }
                    }
                    Err(mpsc::error::TrySendError::Closed(())) => return,
                    Err(mpsc::error::TrySendError::Full(())) => {
                        channel_full = true;
                        break;
                    }
                }
            }
            state.peer.session.next_coalesced_flush()
        };
        if channel_full {
            loop {
                tokio::select! {
                    biased;
                    _ = wake.notified() => {
                        if rpc.state().is_closed() {
                            return;
                        }
                    }
                    result = events.reserve() => {
                        let Ok(permit) = result else {
                            return;
                        };
                        let mut state = rpc.state();
                        if state.is_closed() {
                            return;
                        }
                        if let Some(kind) = state.peer.session.take_next_due_coalesced_tool(false) {
                            permit.send(RuntimeEvent { generation, kind });
                        }
                        break;
                    }
                }
            }
            continue;
        }
        match next_due {
            Some(due) => {
                tokio::select! {
                    _ = sleep_until(due) => {}
                    _ = wake.notified() => {}
                    _ = events.closed() => break,
                }
            }
            None => {
                tokio::select! {
                    _ = wake.notified() => {}
                    _ = events.closed() => break,
                }
            }
        }
    }
}

fn text_input(text: &str) -> Value {
    json!({"type": "text", "text": text, "text_elements": []})
}

fn attachment_input(
    text: String,
    attachments: Vec<ChatAttachmentContent>,
) -> std::io::Result<(Vec<Value>, Option<AttachmentFiles>)> {
    let mut input = Vec::new();
    let mut files = None;
    if !text.is_empty() || attachments.is_empty() {
        input.push(text_input(&text));
    }
    for attachment in attachments {
        if let Some(url) = attachment.image_data_url() {
            input.push(json!({"type": "image", "url": url}));
        } else {
            let files = match &files {
                Some(files) => files,
                None => files.insert(AttachmentFiles::new()?),
            };
            let path = files.materialize(&attachment)?;
            let path = path.to_str().ok_or(std::io::ErrorKind::InvalidData)?;
            let reference = json!({"name": attachment.name(), "path": path});
            input.push(text_input(&format!(
                "Read this Chat attachment snapshot: {reference}"
            )));
        }
    }
    Ok((input, files))
}

impl std::fmt::Debug for CodexRuntime {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CodexRuntime")
            .field("generation", &self.connection.rpc.generation())
            .finish_non_exhaustive()
    }
}

impl Drop for CodexRuntime {
    /// A runtime dropped without `close` still lets go of the process: closing its
    /// input ends app-server, which ends the reader.
    fn drop(&mut self) {
        self.connection.rpc.close_on_drop();
    }
}

impl CodexRuntime {
    async fn dispatch_profile(
        &self,
    ) -> Result<Option<tokio::sync::OwnedRwLockReadGuard<u64>>, Refusal> {
        let Some(profile) = &self.connection.options.profile else {
            return Ok(None);
        };
        let guard = Arc::clone(&profile.revision)
            .try_read_owned()
            .map_err(|_| Refusal::CodexAccountUnavailable)?;
        if *guard != profile.opened || !self.connection.profile_verified().await {
            return Err(Refusal::CodexAccountUnavailable);
        }
        Ok(Some(guard))
    }

    /// Interrupts the turn a child runs, then ends the commands the child left running.
    /// Codex leaves a child's command running when its turn is interrupted (an interrupted
    /// turn's commands are not reported ended either); cleaning the child's background
    /// terminals is what ends them. That request is answered only on the experimental API,
    /// which every Chat opens with. The second value says the cleaning was asked for and
    /// not confirmed, so commands may still run.
    async fn interrupt_child(
        &self,
        generation: RuntimeGeneration,
        thread: &str,
        turn: &str,
    ) -> (InterruptOutcome, bool) {
        let params = json!({"threadId": thread, "turnId": turn});
        let outcome = self
            .connection
            .rpc
            .interrupt(generation, "turn/interrupt", |peer| {
                peer.session.child_interrupt_asked(thread, turn)?;
                Ok((params, Call::Plain))
            })
            .await;
        if matches!(outcome, InterruptOutcome::NotSent(_)) {
            return (outcome, false);
        }
        let params = json!({"threadId": thread});
        let cleaned = self
            .connection
            .rpc
            .interrupt(generation, "thread/backgroundTerminals/clean", |peer| {
                peer.session.child_cleanup_asked(thread, turn)?;
                Ok((
                    params,
                    Call::Clean {
                        thread: thread.to_owned(),
                    },
                ))
            })
            .await;
        // Cleaning ended the processes: a round settles what Codex still lists.
        self.connection.rpc.flush_follow_ups().await;
        // Skipped because the child began another turn: cleaning the thread would end the
        // new turn's commands, which the person did not stop.
        let skipped = matches!(
            cleaned,
            InterruptOutcome::NotSent(Refusal::TurnMismatch { .. })
        );
        (
            outcome,
            !skipped && cleaned != InterruptOutcome::Acknowledged,
        )
    }
}

#[async_trait]
impl HarnessRuntime for CodexRuntime {
    fn supports_image_input(&self) -> Option<bool> {
        self.connection
            .rpc
            .state()
            .peer
            .session
            .reports
            .supports_image_input(false)
    }

    fn supports_steer_image_input(&self) -> Option<bool> {
        self.connection
            .rpc
            .state()
            .peer
            .session
            .reports
            .supports_image_input(true)
    }

    async fn submit(&self, submission: Submission) -> DispatchOutcome {
        self.submit_with_admission(submission, None).await
    }

    async fn submit_with_admission(
        &self,
        submission: Submission,
        admission: Option<PromptAdmission>,
    ) -> DispatchOutcome {
        let Submission {
            submission: id,
            generation,
            kind,
            text,
            context,
            attachments,
        } = submission;
        let method = match kind {
            SubmissionKind::StartTurn => "turn/start",
            SubmissionKind::Steer { .. } => "turn/steer",
        };
        let has_images = attachments.iter().any(ChatAttachmentContent::is_image);
        let prepared = if attachments.is_empty() {
            attachment_input(text, attachments).ok()
        } else {
            tokio::task::spawn_blocking(move || {
                attachment_input(text, attachments).inspect_err(|error| {
                    tracing::warn!(error_kind = %error.kind(), "chat attachment handoff failed");
                })
            })
            .await
            .ok()
            .and_then(Result::ok)
        };
        let Some((mut input, files)) = prepared else {
            return DispatchOutcome::NotSent(Refusal::AttachmentUnavailable);
        };
        input.splice(0..0, context.iter().map(|part| text_input(part)));
        let _profile = match self.dispatch_profile().await {
            Ok(profile) => profile,
            Err(reason) => return DispatchOutcome::NotSent(reason),
        };
        let expected_account = self
            .expected_account
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let account_updates = if let Some(expected) = &expected_account {
            let Some(updates) = self
                .connection
                .verify_system_account(expected, SystemAccountCheck::BeforePrompt)
                .await
            else {
                return DispatchOutcome::NotSent(Refusal::SystemCodexAccountChanged);
            };
            Some(updates)
        } else {
            None
        };
        let prepare = move |peer: &mut CodexPeer| {
            if account_updates.is_some_and(|updates| updates != peer.account_updates) {
                return Err(Refusal::SystemCodexAccountChanged);
            }
            let session = &mut peer.session;
            let thread = session.thread().ok_or(Refusal::RuntimeClosed)?.to_owned();
            session.runtime.check_submission(&kind, self.steering)?;
            if has_images
                && session
                    .reports
                    .supports_image_input(kind != SubmissionKind::StartTurn)
                    == Some(false)
            {
                return Err(Refusal::ImageInputUnsupported);
            }
            let prepared = match kind {
                SubmissionKind::StartTurn => {
                    let mut params =
                        json!({"threadId": thread, "clientUserMessageId": id.0, "input": input});
                    // The person's choices, for this turn and the ones after it.
                    let overrides = &session.reports.overrides;
                    if let Some(model) = &overrides.model {
                        params["model"] = json!(model);
                    }
                    if let Some(effort) = &overrides.effort {
                        params["effort"] = json!(effort);
                    }
                    if let Some(permissions) = session.reports.permission_params() {
                        merge(&mut params, permissions);
                    }
                    // An unattended session's approvals and sandbox, again every turn.
                    if let Some(unattended) = session.turn_overrides.clone() {
                        merge(&mut params, unattended);
                    }
                    session.reports.turn_start_written();
                    session.runtime.start_written(&id);
                    (params, Call::StartTurn(id))
                }
                SubmissionKind::Steer { expected_turn } => {
                    session.runtime.submission_written(&id);
                    (
                        json!({
                            "threadId": thread,
                            "expectedTurnId": expected_turn.0,
                            "clientUserMessageId": id.0,
                            "input": input,
                        }),
                        Call::Steer(id),
                    )
                }
            };
            if let Some(files) = files {
                peer.attachment_files.push(files);
            }
            Ok(prepared)
        };
        let outcome = self
            .connection
            .rpc
            .submit(
                generation,
                method,
                prepare,
                acknowledged_turn,
                rejection_reason,
                admission,
            )
            .await;
        if expected_account.is_some() && !matches!(outcome, DispatchOutcome::NotSent(_)) {
            self.expected_account
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take();
        }
        outcome
    }

    async fn refresh_sub_agent_direct_input(&self, sub_agent: NativeSubAgentId) {
        let thread = sub_agent.0;
        let _ = self
            .connection
            .call("thread/read", |session| {
                let revision = session.prepare_child_read(&thread)?;
                Ok((
                    json!({"threadId": thread, "includeTurns": false}),
                    Call::SubAgentRead { thread, revision },
                ))
            })
            .await;
    }

    async fn send_sub_agent_with_admission(
        &self,
        request: SendSubAgentRequest,
        admission: Option<PromptAdmission>,
    ) -> DispatchOutcome {
        let _profile = match self.dispatch_profile().await {
            Ok(profile) => profile,
            Err(reason) => return DispatchOutcome::NotSent(reason),
        };
        let kind = request.kind.clone();
        let method = match kind {
            SubmissionKind::StartTurn => "turn/start",
            SubmissionKind::Steer { .. } => "turn/steer",
        };
        self.connection
            .rpc
            .submit(
                request.generation,
                method,
                |peer| {
                    peer.session.prepare_child_input(&request)?;
                    let mut params = json!({
                        "threadId": request.sub_agent.0,
                        "clientUserMessageId": request.submission.0,
                        "input": [text_input(&request.text)],
                    });
                    if let SubmissionKind::Steer { expected_turn } = &request.kind {
                        params["expectedTurnId"] = json!(expected_turn.0);
                    }
                    Ok((
                        params,
                        Call::SubAgentInput {
                            sub_agent: request.sub_agent,
                            submission: request.submission,
                            kind: request.kind,
                        },
                    ))
                },
                |reply| child_input_acknowledged(&kind, reply),
                rejection_reason,
                admission,
            )
            .await
    }

    async fn respond(&self, response: InteractionResponse) -> RespondOutcome {
        self.connection
            .rpc
            .respond(response.generation, |peer| {
                peer.session.answer(&response.request, &response.answer)
            })
            .await
    }

    async fn interrupt(&self, request: InterruptRequest) -> InterruptOutcome {
        self.connection
            .rpc
            .interrupt(request.generation, "turn/interrupt", |peer| {
                let session = &mut peer.session;
                let thread = session.thread().ok_or(Refusal::RuntimeClosed)?;
                let params = json!({"threadId": thread, "turnId": request.expected_turn.0});
                session.runtime.mark_interrupt(&request.expected_turn)?;
                Ok((params, Call::Plain))
            })
            .await
    }

    /// Interrupting the Chat's turn leaves Codex's sub-agents running (their threads are
    /// their own), so each child that runs a turn gets its own interrupt: also when the
    /// Chat's turn is over.
    async fn interrupt_sub_agents(&self, generation: RuntimeGeneration) {
        let turns = self.connection.rpc.state().peer.session.live_child_turns();
        for (thread, turn) in turns {
            let _ = self.interrupt_child(generation, &thread, &turn).await;
        }
    }

    /// Stops one child and the children it started: each gets its own turn interrupted and
    /// its commands ended. Codex reports each turn ended as interrupted, which is the
    /// person's doing because ticketd asked.
    async fn stop_sub_agent(&self, request: StopSubAgentRequest) -> StopSubAgentOutcome {
        let thread = request.sub_agent.0;
        let turns = self
            .connection
            .rpc
            .state()
            .peer
            .session
            .live_child_turns_under(&thread);
        let mut outcome = StopSubAgentOutcome::NotRunning;
        let mut left_running = false;
        for (member, turn) in turns {
            let (asked, uncleaned) = self
                .interrupt_child(request.generation, &member, &turn)
                .await;
            // A sub-agent it started that did not confirm its interrupt may go on, as may
            // any command left uncleaned.
            left_running |=
                uncleaned || (member != thread && matches!(asked, InterruptOutcome::Unconfirmed));
            if member == thread {
                outcome = match asked {
                    InterruptOutcome::Acknowledged => StopSubAgentOutcome::Asked,
                    InterruptOutcome::NotSent(_) => StopSubAgentOutcome::NotRunning,
                    InterruptOutcome::Unconfirmed => StopSubAgentOutcome::Unconfirmed,
                };
            }
        }
        // The turn was asked to stop, but something it started may still run. Nothing here
        // can be retried once its turn is over, so the person is told, not asked to retry.
        if left_running && outcome == StopSubAgentOutcome::Asked {
            return StopSubAgentOutcome::Refused {
                reason: "Codex stopped it, but could not confirm that the sub-agents it started stopped or that its commands ended. They may still be running".to_owned(),
            };
        }
        outcome
    }

    /// Ends one background terminal: `thread/backgroundTerminals/terminate` on the thread it
    /// runs on (the Chat's, or the owning sub-agent's).
    async fn stop_background_task(
        &self,
        request: StopBackgroundTaskRequest,
    ) -> StopBackgroundTaskOutcome {
        let current = self.connection.rpc.generation();
        if request.generation != current {
            return StopBackgroundTaskOutcome::NotSent(Refusal::StaleGeneration { current });
        }
        let task = request.task.0;
        let outcome = self
            .connection
            .call("thread/backgroundTerminals/terminate", |session| {
                let thread = session.terminal_thread(request.owner.as_ref())?;
                let process = session.terminal_process(&task)?;
                Ok((
                    json!({"threadId": thread, "processId": process}),
                    Call::Terminate { task },
                ))
            })
            .await;
        match outcome {
            CallOutcome::Refused(Refusal::UnknownBackgroundTask) => {
                StopBackgroundTaskOutcome::NotRunning
            }
            CallOutcome::Refused(refusal) => StopBackgroundTaskOutcome::NotSent(refusal),
            CallOutcome::Reply(result) => match result["terminated"].as_bool() {
                Some(true) => StopBackgroundTaskOutcome::Asked,
                Some(false) => StopBackgroundTaskOutcome::NotRunning,
                None => StopBackgroundTaskOutcome::Unconfirmed,
            },
            CallOutcome::Error(error) => StopBackgroundTaskOutcome::Refused {
                reason: rejection_reason(&error),
            },
            CallOutcome::TimedOut | CallOutcome::Lost => StopBackgroundTaskOutcome::Unconfirmed,
        }
    }

    /// Codex takes model and effort as overrides on `turn/start`, so a change is kept
    /// and goes out with the next turn; the thread keeps it for the turns after.
    async fn change_setting(&self, change: SettingChange) -> SettingOutcome {
        if self
            .connection
            .rpc
            .check_generation(change.generation)
            .is_err()
        {
            return SettingOutcome::Refused {
                reason: "the session it was meant for has ended".to_owned(),
            };
        }
        let mut state = self.connection.rpc.state();
        if state.is_closed() {
            return SettingOutcome::Refused {
                reason: "the session has ended".to_owned(),
            };
        }
        if state
            .peer
            .session
            .reports
            .override_setting(change.setting, &change.value)
        {
            SettingOutcome::Applied
        } else {
            SettingOutcome::Unsupported
        }
    }

    async fn close(&self) -> CloseOutcome {
        self.connection.close().await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn an_admitted_ticketd_call_cannot_start_after_the_runtime_closes() {
        let directory = tempfile::tempdir().unwrap();
        for explicit_close in [true, false] {
            let (mut app_server, io) = crate::scripted::pipes();
            let (connection, _events) =
                AppServer::start(io, RuntimeGeneration(1), Options::default());
            let answer = {
                let mut state = connection.rpc.state();
                let peer = &mut state.peer;
                let request = OpenRequest {
                    generation: RuntimeGeneration(1),
                    chat_id: "chat-1".into(),
                    secret: None,
                    codex_account: None,
                    working_directory: directory.path().to_owned(),
                    session: SessionStart::New,
                    unattended: None,
                    settings: Default::default(),
                    recorded_settings: None,
                    ticketd_cli: Some(std::env::current_exe().unwrap()),
                    taken_over: false,
                    isolate_memory: false,
                    scratchpad: None,
                    design_tool: false,
                    draft_only: false,
                };
                peer.ticket_tool = TicketTool::of(Scope::Everything, &request).map(Arc::new);
                peer.replied(
                    Call::OpenThread,
                    &Ok(json!({"thread": {"id": "thr_1"}})),
                    false,
                );
                let (_, response) = peer.received(Incoming::Request {
                    id: json!("call-1"),
                    method: ticket_tool::CALL_METHOD.to_owned(),
                    params: json!({"threadId": "thr_1", "tool": "ticketd",
                        "arguments": {"arguments": ["--list"]}}),
                });
                let Some(Response::Deferred(answer)) = response else {
                    panic!("the open runtime should admit the call");
                };
                answer
            };
            let runtime = CodexRuntime {
                connection,
                expected_account: Mutex::default(),
                steering: false,
            };
            if explicit_close {
                let (outcome, ()) = tokio::join!(runtime.close(), async {
                    assert!(app_server.stdin_closed().await);
                    app_server.exit(0);
                });
                assert_eq!(outcome, CloseOutcome::Confirmed { exit_code: Some(0) });
            } else {
                drop(runtime);
                assert!(app_server.stdin_closed().await);
            }
            // The deferred work was admitted before shutdown, but its first poll
            // happens after shutdown. Running the CLI would list this test binary's tests.
            let reply = answer.await;
            assert_eq!(reply["id"], "call-1");
            assert_eq!(reply["result"]["success"], false);
            assert!(
                reply["result"]["contentItems"][0]["text"]
                    .as_str()
                    .unwrap()
                    .contains("closed")
            );
            if !explicit_close {
                app_server.exit(0);
            }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn coalesced_live_tool_output_flushes_after_interval_when_output_pauses() {
        let (mut app_server, io) = crate::scripted::pipes();
        let (connection, mut events) =
            AppServer::start(io, RuntimeGeneration(1), Options::default());
        app_server
            .send(
                "{\"method\":\"item/started\",\"params\":{\"turnId\":\"turn-1\",\"item\":{\"id\":\"cmd-1\",\"type\":\"commandExecution\",\"command\":\"echo hi\",\"status\":\"inProgress\"}}}\n",
            )
            .await;
        let started = events.recv().await.expect("started event");
        assert!(matches!(started.kind, EventKind::ToolUpdated { .. }));

        let first_chunk = "a".repeat(9 * 1024);
        let first_frame = json!({
            "method": "item/commandExecution/outputDelta",
            "params": {"turnId": "turn-1", "itemId": "cmd-1", "delta": first_chunk},
        });
        app_server.send(&format!("{first_frame}\n")).await;
        let emitted = events.recv().await.expect("first output snapshot");
        assert!(matches!(
            emitted.kind,
            EventKind::ToolUpdated {
                output: Some(ref text),
                ..
            } if text == &first_chunk
        ));

        let second_frame = json!({
            "method": "item/commandExecution/outputDelta",
            "params": {"turnId": "turn-1", "itemId": "cmd-1", "delta": "TAIL"},
        });
        app_server.send(&format!("{second_frame}\n")).await;
        for _ in 0..32 {
            if connection
                .rpc
                .state()
                .peer
                .session
                .next_coalesced_flush()
                .is_some()
            {
                break;
            }
            tokio::task::yield_now().await;
        }
        assert!(
            connection
                .rpc
                .state()
                .peer
                .session
                .next_coalesced_flush()
                .is_some(),
            "second chunk should be marked dirty for coalesced flush"
        );
        assert!(events.try_recv().is_err(), "second chunk should coalesce");

        tokio::time::advance(Duration::from_millis(100)).await;
        let flushed = timeout(Duration::from_secs(1), events.recv())
            .await
            .expect("coalesced output should flush without further deltas")
            .expect("flushed event");
        assert!(matches!(
            flushed.kind,
            EventKind::ToolUpdated {
                output: Some(ref text),
                ..
            } if text.ends_with("TAIL")
        ));
        assert!(
            connection
                .rpc
                .state()
                .peer
                .session
                .next_coalesced_flush()
                .is_none(),
            "dirty state should clear after flush"
        );

        let close = connection.close();
        let (_, ()) = tokio::join!(close, async {
            assert!(app_server.stdin_closed().await);
            app_server.exit(0);
        });
    }
}
