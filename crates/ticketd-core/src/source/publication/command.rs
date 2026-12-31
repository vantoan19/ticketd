//! Authorization for publication requested through the command line.

use std::path::Path;

use rusqlite::OpenFlags;
use serde::{Deserialize, Serialize};

use crate::{
    app_channel::AppCommand,
    connector_calls::{
        CallState, ChangeEnd, ChangeOwner, ChangeStart, ConnectorApproval,
        ConnectorApprovalPreview, NewChange, ToolChoice, changes::dispatch_allowed,
    },
    connector_setup::{
        LinearPublicationTool, linear_publication_enabled, linear_publication_tool_on,
    },
};

use super::*;
use crate::{
    connector_calls::{ConnectorToolSetting, ReviewedConnectorTool, policy},
    connector_setup::{ConnectorId, SharedProgramOrigin, ToolKind, ToolShape},
    source::plugin_tickets::{CREATE, creation_input},
};

const LINEAR: &str = "linear";
pub const PART: &str = "source-publication";
const USE_WINDOW: &str = "Publish from ticketd’s window, or run this command from an active ticketd Chat with permission to create issues.";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PublicationCommand {
    pub reference: String,
    pub connection: String,
    pub destination: Option<String>,
    pub expected_fingerprint: Option<String>,
}

impl PublicationCommand {
    pub const PART: &str = PART;

    pub fn command(&self) -> Result<AppCommand, serde_json::Error> {
        Ok(AppCommand::new(PART, vec![serde_json::to_string(self)?]))
    }

    pub fn from_command(command: &AppCommand) -> Option<Self> {
        let [input] = command.words.as_slice() else {
            return None;
        };
        (command.part == PART)
            .then(|| serde_json::from_str(input).ok())
            .flatten()
    }

    pub fn window_guidance() -> &'static str {
        USE_WINDOW
    }

    fn options(&self, agent: Option<String>) -> PublishOptions {
        PublishOptions {
            connection: Some(self.connection.clone()),
            destination: self.destination.clone(),
            expected_fingerprint: self.expected_fingerprint.clone(),
            agent,
            now: None,
        }
    }
}

pub use crate::app_channel::AppCaller as PublicationCaller;

pub struct PublicationStart {
    pub publication: CommandPublication,
    pub approval: Option<ConnectorApproval>,
}

/// Why a requested publication approval could not authorize sending.
#[derive(Clone, Copy)]
pub enum PublicationApprovalFailure {
    DeclinedOrExpired,
    QuestionQueueFull,
    PromptNotSaved,
    PluginApprovalUnavailable,
    HostUnavailable,
    Closing,
}

impl PublicationApprovalFailure {
    pub fn code(self) -> &'static str {
        match self {
            Self::DeclinedOrExpired => "publication_declined",
            Self::QuestionQueueFull => "question_queue_full",
            Self::PromptNotSaved => "publication_approval_not_saved",
            Self::PluginApprovalUnavailable => "plugin_approval_unavailable",
            Self::HostUnavailable => "publication_approval_unavailable",
            Self::Closing => "publication_interrupted",
        }
    }

    pub fn message(self) -> &'static str {
        match self {
            Self::DeclinedOrExpired => "Publication was declined or its approval expired.",
            Self::QuestionQueueFull => "This Chat already has eight open questions.",
            Self::PromptNotSaved => "Could not save the approval prompt in the Workspace.",
            Self::PluginApprovalUnavailable => "Could not read the saved plugin approval.",
            Self::HostUnavailable => "The Chat could not request publication approval.",
            Self::Closing => "ticketd is closing.",
        }
    }

    fn next(self) -> &'static str {
        match self {
            Self::QuestionQueueFull => {
                "Wait for an open question to be answered before asking again."
            }
            Self::PromptNotSaved => "Check the Workspace before asking again.",
            Self::PluginApprovalUnavailable => {
                "Check the installed plugin in Settings → Plugins before publishing again."
            }
            Self::HostUnavailable => "Resume the Chat in ticketd before asking again.",
            Self::DeclinedOrExpired | Self::Closing => "Review the ticket before publishing again.",
        }
    }
}

/// A prepared command, bound to one sender, one source revision and one exact issue.
pub struct CommandPublication {
    command: PublicationCommand,
    authority: Arc<Authority>,
    joined: bool,
}

struct Authority {
    caller: PublicationCaller,
    call: NewChange,
    tool: Authorization,
    attempt_id: String,
    repeat: bool,
    request: PublishRequest,
    approval: ConnectorApproval,
    asked: bool,
    sent: std::sync::atomic::AtomicBool,
}

type WhileCurrent = dyn Fn(&mut dyn FnMut()) -> bool + Send + Sync;

pub(super) enum Access {
    Window,
    Repeat(String),
    Shell,
    Command {
        publication: CommandPublication,
        while_current: Arc<WhileCurrent>,
    },
}

fn not_sent(reason: impl Into<String>) -> SourceError {
    SourceError::NotSent(reason.into())
}

fn is_bundled_linear(engine: &Engine, provider: &str) -> Result<bool, Error> {
    Ok(provider == LINEAR
        && engine
            .extension_state(LINEAR)?
            .is_some_and(|state| state.bundled))
}

fn requires_app(db: &Connection, engine: &Engine, provider: &str) -> Result<bool, Error> {
    Ok(engine.plugin_source(provider).is_some()
        || (is_bundled_linear(engine, provider)? && linear_publication_enabled(db)?))
}

enum Authorization {
    Linear(Box<LinearPublicationTool>),
    Program(Box<ProgramAuthorization>),
}

struct ProgramAuthorization {
    origin: SharedProgramOrigin,
    setting: ConnectorToolSetting,
    shape: ToolShape,
    description: String,
    place: String,
    source_revision: String,
    provider: String,
    approval: Uuid,
    plugin: crate::plugins::ApprovedPlugin,
}

impl Authorization {
    fn setting(&self) -> &ConnectorToolSetting {
        match self {
            Self::Linear(tool) => &tool.setting,
            Self::Program(tool) => &tool.setting,
        }
    }

    fn check(&self, db: &Connection, source_id: &str) -> Result<(), Error> {
        let changed =
            || not_sent("The sign-in, source or reviewed tool changed. Run the publication again.");
        match self {
            Self::Linear(tool) => {
                let current = linear_publication_tool_on(db, source_id)?;
                if current.source_revision != tool.source_revision
                    || current.connector_revision != tool.connector_revision
                    || current.key_reference != tool.key_reference
                    || current.workspace_id != tool.workspace_id
                    || current.account_id != tool.account_id
                    || current.setting.review.is_some()
                    || current.setting.key != tool.setting.key
                {
                    return Err(changed().into());
                }
            }
            Self::Program(tool) => {
                tool.origin.recheck(db)?;
                let source = super::super::configured_source(db, source_id)?.ok_or_else(changed)?;
                if tool.source_revision != source.revision
                    || source.saved.provider != tool.provider
                    || tool.origin.references() != &source.credentials
                    || tool
                        .origin
                        .account()
                        .is_none_or(|account| account.id != source.account_key)
                {
                    return Err(changed().into());
                }
            }
        }
        Ok(())
    }
}

impl Workspace {
    fn publication_authorization(
        &self,
        engine: &Engine,
        registry: &super::super::ExtensionRegistry,
        command: &PublicationCommand,
        provider: &str,
    ) -> Result<Authorization, Error> {
        let Some(program) = engine.plugin_source(provider) else {
            return self
                .linear_publication_tool(registry, &command.connection)
                .map(Box::new)
                .map(Authorization::Linear);
        };
        let plugin = super::super::plugin_sign_in::approved(registry, engine, provider)?;
        let changed = || {
            not_sent(
                "Connect this plugin with the same ticket source sign-in and review its issue creation tool in Settings → Plugins.",
            )
        };
        let source = super::super::configured_source(&self.connection, &command.connection)?
            .ok_or_else(changed)?;
        let origin = self
            .shared_program_origin(&plugin, &program.server)
            .map_err(|_| changed())?;
        if origin.settings() != Some(&program.plain(&source.saved.config))
            || origin.references() != &source.credentials
            || origin
                .account()
                .is_none_or(|account| account.id != source.account_key)
        {
            return Err(changed().into());
        }
        let id =
            ConnectorId::from_plugin(&plugin.folder, &program.server.name).ok_or_else(changed)?;
        let tool = self
            .folder_connector_tools(&id, &program.revision)?
            .into_iter()
            .find(|tool| tool.shape.name == CREATE && tool.shape.kind == ToolKind::Change)
            .ok_or_else(changed)?;
        let reviewed = ReviewedConnectorTool::new(
            id.as_str(),
            CREATE,
            &tool.description,
            tool.shape.kind,
            &serde_json::json!({"input": tool.shape.input, "output": tool.shape.output}),
        );
        let setting =
            policy::setting_for_review(&self.connection, &reviewed)?.ok_or_else(changed)?;
        Ok(Authorization::Program(Box::new(ProgramAuthorization {
            origin,
            setting,
            shape: tool.shape,
            description: tool.description,
            place: plugin.folder.change_place(&program.server),
            provider: provider.into(),
            source_revision: source.revision,
            approval: program.generation,
            plugin,
        })))
    }
}

impl Workspace {
    pub fn command_publication_requires_app(
        &self,
        engine: &Engine,
        connection: &str,
    ) -> Result<bool, Error> {
        let provider = super::super::configured_source(&self.connection, connection)?
            .map_or_else(|| connection.to_owned(), |source| source.saved.provider);
        requires_app(&self.connection, engine, &provider)
    }

    pub fn publish_ticket_from_shell(
        &mut self,
        engine: &Engine,
        reference: &str,
        options: &PublishOptions,
    ) -> Result<PublishOutcome, Error> {
        self.publish_ticket_with_access(engine, reference, options, Access::Shell)
    }

    pub fn prepare_command_publication(
        &mut self,
        engine: &Engine,
        registry: &super::super::ExtensionRegistry,
        command: PublicationCommand,
        caller: PublicationCaller,
    ) -> Result<PublicationStart, Error> {
        if !self.command_publication_requires_app(engine, &command.connection)? {
            return Err(not_sent(USE_WINDOW).into());
        }
        let chat = self.chat(&caller.chat_id)?;
        let Some(turn) = chat
            .active_turn
            .filter(|turn| !chat.trashed && caller.turn_id.as_deref() == Some(turn.id.as_str()))
        else {
            return Err(not_sent(USE_WINDOW).into());
        };
        let generation = self.chat_change_cursor()?.0;
        let preview = self.preview_publication(
            engine,
            &command.reference,
            &command.connection,
            command.destination.as_deref(),
        )?;
        let tool = self.publication_authorization(engine, registry, &command, &preview.provider)?;
        let setting = tool.setting();
        let repeat = preview.attempt.is_some() && matches!(&tool, Authorization::Program(_));
        let call_id = Uuid::new_v4();
        let attempt_id = preview
            .attempt
            .as_ref()
            .map_or_else(|| call_id.to_string(), |a| a.id.clone());
        if let Eligibility::Ineligible { reason, message } = preview.eligibility
            && (!repeat || reason != IneligibleReason::AttemptOpen)
        {
            return Err(PublicationError::Ineligible {
                reference: preview.reference,
                reason,
                message,
            }
            .into());
        }
        if command
            .expected_fingerprint
            .as_ref()
            .is_some_and(|expected| *expected != preview.fingerprint)
        {
            return Err(PublicationError::ChangedSincePreview {
                reference: preview.reference,
            }
            .into());
        }
        let destination = preview
            .destination
            .ok_or_else(|| not_sent("Choose a destination before publishing."))?;
        let request = PublishRequest {
            title: preview.title,
            body: preview.body,
            destination,
        };
        let (target, place, exact) = match &tool {
            Authorization::Linear(linear) => {
                let team = Uuid::parse_str(&request.destination)
                    .ok()
                    .filter(|id| !id.is_nil())
                    .ok_or_else(|| not_sent("Choose a saved Linear team before publishing."))?;
                let target = match preview.destination_labels.get(&request.destination) {
                    Some(label) => format!("{label} ({team}) · Workspace {}", linear.workspace_id),
                    None => format!("{team} · Workspace {}", linear.workspace_id),
                };
                (
                    target,
                    team.to_string(),
                    serde_json::json!({"teamId":team, "title": request.title, "description":request.body}),
                )
            }
            Authorization::Program(program) => {
                let source =
                    super::super::configured_source(&self.connection, &command.connection)?
                        .ok_or_else(|| not_sent(USE_WINDOW))?;
                if let Some(original) = &preview.attempt
                    && !plugin::may_repeat(
                        &self.connection,
                        engine,
                        &source,
                        original,
                        &request,
                        &command_origin(&caller, setting)?,
                    )?
                {
                    return Err(not_sent("The first publication is still uncertain. Check the tracker and attach the issue if it exists.").into());
                }
                let destination = preview
                    .destination_labels
                    .get(&request.destination)
                    .unwrap_or(&request.destination);
                (
                    format!(
                        "{} · {} ({})",
                        source.saved.account, destination, request.destination
                    ),
                    program.place.clone(),
                    serde_json::Value::Object(creation_input(&request, &attempt_id)),
                )
            }
        };
        let call = NewChange {
            id: call_id,
            owner: ChangeOwner {
                chat_id: caller.chat_id.clone(),
                run_id: caller.run_id.clone(),
                generation,
            },
            turn_id: turn.id,
            participant_id: caller.participant_id.clone(),
            agent_id: caller.agent_id.clone(),
            advice_lead_chat_id: caller.advice_lead_chat_id.clone(),
            connector: setting.key.connector.clone(),
            tool: setting.key.tool.clone(),
            review: setting.key.clone(),
            fingerprint: Sha256::digest(serde_json::to_vec(&(
                "publication",
                &command.connection,
                &preview.reference,
                &request,
                &setting.key,
            ))?)
            .into(),
            place,
            target: target.clone(),
            again: repeat,
        };
        let exact = serde_json::to_string_pretty(&exact)?;
        let (prior, choice, joined) =
            match self.open_connector_change(&call, setting.review.is_some(), || true)? {
                ChangeStart::Opened {
                    prior_uncertain,
                    choice,
                } => (prior_uncertain, choice, false),
                ChangeStart::Blocked { why } => return Err(not_sent(why).into()),
                ChangeStart::Reused => (None, ToolChoice::Allow, true),
                ChangeStart::Unavailable | ChangeStart::Refused => {
                    return Err(not_sent(
                        "The calling Chat has ended. Review the ticket before publishing again.",
                    )
                    .into());
                }
            };
        if !joined && repeat && caller.run_id.is_some() {
            let why = "A person must review an uncertain publication before trying again.";
            self.finish_connector_change(
                call.id,
                &call.owner,
                ChangeEnd::Blocked {
                    why: why.into(),
                    next: "Review the ticket in ticketd.",
                },
            )?;
            return Err(not_sent(why).into());
        }
        let asked = !joined && (choice == ToolChoice::Ask || repeat || prior.is_some());
        let asker = caller
            .agent_id
            .as_deref()
            .and_then(|id| self.agent(id).ok())
            .map_or_else(|| "An agent in this Chat".into(), |agent| agent.name);
        let approval = ConnectorApproval {
            call_id: call.id,
            asker,
            service: preview.provider_name,
            action: format!("publish {} as an issue", preview.reference),
            tool_label: None,
            account: None,
            place_title: None,
            place: target,
            before: None,
            preview: Some(ConnectorApprovalPreview::Page {
                title: request.title.clone(),
                markdown: request.body.clone(),
            }),
            exact,
            prior_uncertain: repeat || prior.is_some(),
            prior_uncertain_call: prior,
            tool_review: Some(setting.key.clone()),
            always_allow: false,
        };
        Ok(PublicationStart {
            approval: asked.then(|| approval.clone()),
            publication: CommandPublication {
                command,
                joined,
                authority: Arc::new(Authority {
                    caller,
                    call,
                    tool,
                    attempt_id,
                    repeat,
                    request,
                    approval,
                    asked,
                    sent: Default::default(),
                }),
            },
        })
    }
}

impl CommandPublication {
    pub fn finish_without_approval<W: std::borrow::BorrowMut<Workspace>>(
        self,
        open: impl FnMut() -> Result<W, Error>,
        stopping: impl Fn() -> bool,
        failure: PublicationApprovalFailure,
    ) -> Result<(), Error> {
        if self.joined {
            return Ok(());
        }
        let call = &self.authority.call;
        crate::connector_calls::save_change_outcome(
            open,
            stopping,
            call.id,
            &call.owner,
            ChangeEnd::NotMade {
                why: failure.message().into(),
                next: failure.next(),
            },
        )
    }

    pub fn publish<W: std::borrow::BorrowMut<Workspace>>(
        self,
        open: impl FnMut() -> Result<W, Error>,
        engine: &Engine,
        stopping: impl Fn() -> bool,
        while_current: impl Fn(&mut dyn FnMut()) -> bool + Send + Sync + 'static,
    ) -> Result<PublishOutcome, Error> {
        self.publish_with_completion_grace(open, engine, &stopping, &stopping, while_current)
    }

    /// Stop joining or admitting publications immediately. An already received
    /// outcome can retry a busy terminal save throughout the desktop's grace.
    pub fn publish_with_completion_grace<W: std::borrow::BorrowMut<Workspace>>(
        self,
        mut open: impl FnMut() -> Result<W, Error>,
        engine: &Engine,
        stopping: impl Fn() -> bool,
        completion_grace_expired: impl Fn() -> bool,
        while_current: impl Fn(&mut dyn FnMut()) -> bool + Send + Sync + 'static,
    ) -> Result<PublishOutcome, Error> {
        if self.joined {
            return self.join_result(open, stopping);
        }
        let authority = self.authority.clone();
        let call = &authority.call;
        let reference = self.command.reference.clone();
        let options = self.command.options(authority.caller.agent_id.clone());
        // Drop the dispatch guard before saving the receipt. The claim still
        // serializes all changes to this connector while the receipt is pending.
        let result = open().and_then(|mut guard| {
            let workspace = guard.borrow_mut();
            if !workspace.claim_connector_change(call, &authority.approval, authority.asked, || !stopping())? {
                return Err(not_sent(
                    "Publication permission or an earlier outcome changed. Review the ticket again.",
                ).into());
            }
            workspace.publish_ticket_with_access(
                engine,
                &reference,
                &options,
                Access::Command {
                    publication: self,
                    while_current: Arc::new(while_current),
                },
            )
        });
        let end = match &result {
            Ok(published) if !published.replayed => ChangeEnd::Made {
                link: published.attempt.issue.as_ref().map(|issue| issue.url.clone()),
            },
            Err(Error::Publication(PublicationError::Unresolved { message, confirmation: Some(confirmation), .. })) => {
                ChangeEnd::MadeUnattached {
                    link: match confirmation {
                        PublicationConfirmation::Known { link } => Some(link.clone()),
                        PublicationConfirmation::Withheld => None,
                    },
                    why: message.clone().into(),
                    next: "Review the publication and attach the issue in ticketd.",
                }
            }
            Err(Error::Publication(PublicationError::Unresolved { confirmation: None, .. })) => ChangeEnd::NotConfirmed {
                why: "The tracker did not confirm publication. Check the ticket before creating another issue.".into(),
            },
            Err(Error::Publication(PublicationError::Failed { source: source @ SourceError::PublicationNotSent(_), .. })) => ChangeEnd::NotMade {
                why: source.to_string().into(),
                next: "Review the ticket in ticketd.",
            },
            Err(Error::Publication(PublicationError::Failed { .. })) | Ok(_) => ChangeEnd::NotMade {
                why: "No new issue was created by this command.".into(),
                next: "Review the ticket in ticketd.",
            },
            Err(_) if authority.sent.load(std::sync::atomic::Ordering::Acquire) => ChangeEnd::NotConfirmed {
                why: "Publication was interrupted before the issue could be confirmed.".into(),
            },
            Err(_) => ChangeEnd::NotMade {
                why: "The ticket, sign-in or permission changed before sending.".into(),
                next: "Review the ticket in ticketd.",
            },
        };
        let receipt = crate::connector_calls::save_change_outcome(
            open,
            completion_grace_expired,
            call.id,
            &call.owner,
            end,
        );
        match (result, receipt) {
            (
                Err(Error::Publication(PublicationError::Unresolved {
                    reference,
                    attempt_id,
                    message,
                    confirmation: Some(confirmation),
                })),
                Err(error),
            ) => Err(PublicationError::Unresolved {
                reference,
                attempt_id,
                message: format!(
                    "{message} The Workspace could not save the command receipt: {error}"
                ),
                confirmation: Some(confirmation),
            }
            .into()),
            (result, receipt) => {
                receipt?;
                result
            }
        }
    }

    fn join_result<W: std::borrow::BorrowMut<Workspace>>(
        &self,
        mut open: impl FnMut() -> Result<W, Error>,
        stopping: impl Fn() -> bool,
    ) -> Result<PublishOutcome, Error> {
        use std::time::{Duration, Instant};

        let call = &self.authority.call;
        let reference = &self.command.reference;
        let deadline = Instant::now() + Duration::from_secs(95);
        loop {
            {
                let mut guard = open()?;
                let workspace = guard.borrow_mut();
                let result = workspace
                    .connector_change_result(&call.owner, call.id)?
                    .ok_or_else(|| not_sent("The pending publication is no longer available."))?;
                match result.state {
                    CallState::Waiting => {}
                    CallState::Made | CallState::NotConfirmed => {
                        let call_id = result.id.to_string();
                        let attempt_id = if self.authority.repeat {
                            &self.authority.attempt_id
                        } else {
                            &call_id
                        };
                        let attempt = workspace
                            .publication_attempts(reference)?
                            .into_iter()
                            .find(|attempt| &attempt.id == attempt_id);
                        if result.state == CallState::Made
                            && let Some(attempt) = &attempt
                            && attempt.state == AttemptState::Succeeded
                        {
                            return Ok(PublishOutcome {
                                ticket: workspace.show_ticket(reference)?,
                                attempt: attempt.clone(),
                                replayed: true,
                            });
                        }

                        let confirmation =
                            (result.state == CallState::Made).then_some(match result.link {
                                Some(link) => PublicationConfirmation::Known { link },
                                None => PublicationConfirmation::Withheld,
                            });
                        let message = attempt
                            .and_then(|attempt| attempt.failure)
                            .map(|failure| failure.message)
                            .or(result.why)
                            .unwrap_or_else(|| "Review the issue in ticketd.".into());
                        return Err(PublicationError::Unresolved {
                            reference: reference.clone(),
                            attempt_id: attempt_id.clone(),
                            message,
                            confirmation,
                        }
                        .into());
                    }
                    CallState::Blocked | CallState::NotMade => {
                        return Err(not_sent(result.why.unwrap_or_else(|| {
                            "The publication finished without creating an issue.".into()
                        }))
                        .into());
                    }
                }
            }
            if stopping() || Instant::now() >= deadline {
                return Err(Error::Chat(
                    "Publication is still pending. Review the ticket in ticketd.".into(),
                ));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// The exact plugin approval verified when preparing this publication.
    pub fn plugin_approval(&self) -> Option<&crate::plugins::ApprovedPlugin> {
        match &self.authority.tool {
            Authorization::Linear(_) => None,
            Authorization::Program(tool) => Some(&tool.plugin),
        }
    }

    pub fn approval_required(&self) -> bool {
        self.authority.asked
    }
}

impl Authority {
    fn check(&self, db: &Connection, source_id: &str) -> Result<(), Error> {
        self.tool.check(db, source_id)?;
        if dispatch_allowed(db, &self.call, self.asked.then_some(&self.approval))? {
            Ok(())
        } else {
            Err(not_sent(
                "The Chat approval or Automation permission to create issues is no longer current.",
            )
            .into())
        }
    }
}

fn command_origin(
    caller: &PublicationCaller,
    setting: &ConnectorToolSetting,
) -> Result<String, Error> {
    Ok(serde_json::to_string(&(
        &caller.chat_id,
        &caller.run_id,
        &caller.agent_id,
        &caller.participant_id,
        &caller.advice_lead_chat_id,
        &setting.key,
    ))?)
}

impl Access {
    pub(super) fn attempt_id(&self) -> String {
        match self {
            Self::Repeat(id) => id.clone(),
            Self::Command { publication, .. } => publication.authority.attempt_id.clone(),
            Self::Window | Self::Shell => Uuid::new_v4().to_string(),
        }
    }

    pub(super) fn repeat_id(&self) -> Option<&str> {
        match self {
            Self::Repeat(id) => Some(id),
            Self::Command { publication, .. } if publication.authority.repeat => {
                Some(&publication.authority.attempt_id)
            }
            Self::Command { .. } | Self::Window | Self::Shell => None,
        }
    }

    pub(super) fn origin(&self) -> Result<String, Error> {
        match self {
            Self::Command { publication, .. } => command_origin(
                &publication.authority.caller,
                publication.authority.tool.setting(),
            ),
            Self::Window | Self::Shell | Self::Repeat(_) => Ok("window".into()),
        }
    }

    pub(super) fn check(
        &self,
        db: &Connection,
        engine: &Engine,
        source: &ConfiguredSource,
        request: &PublishRequest,
    ) -> Result<(), Error> {
        match self {
            Self::Window | Self::Repeat(_) => Ok(()),
            Self::Shell if requires_app(db, engine, &source.saved.provider)? => {
                Err(not_sent(USE_WINDOW).into())
            }
            Self::Shell => Ok(()),
            Self::Command { publication, .. } => {
                if publication.command.connection != source.saved.id
                    || publication.authority.request != *request
                    || match &publication.authority.tool {
                        Authorization::Linear(_) => {
                            !is_bundled_linear(engine, &source.saved.provider)?
                        }
                        Authorization::Program(tool) => engine
                            .plugin_source(&source.saved.provider)
                            .is_none_or(|plugin| plugin.generation != tool.approval),
                    }
                {
                    return Err(not_sent(
                        "The ticket or destination changed. Run the publication again.",
                    )
                    .into());
                }
                publication.authority.check(db, &source.saved.id)
            }
        }
    }

    pub(super) fn source_for_send<'a>(
        &self,
        source: &'a ConfiguredSource,
    ) -> std::borrow::Cow<'a, ConfiguredSource> {
        match self {
            Self::Command { .. } => {
                let mut pinned = source.clone();
                pinned.permitted_env = Default::default();
                // Keep the source check at process startup even though this
                // command cannot adopt replacement credentials.
                if let Some(binding) = &mut pinned.credential_binding {
                    binding.pinned_revision = Some(source.revision.clone());
                }
                std::borrow::Cow::Owned(pinned)
            }
            Self::Window | Self::Shell | Self::Repeat(_) => std::borrow::Cow::Borrowed(source),
        }
    }

    pub(super) fn preflight(
        &self,
        db: &Connection,
        engine: &Engine,
        started: &Started,
    ) -> Result<Option<PublicationSend>, Error> {
        if !matches!(self, Self::Command { .. }) {
            return Ok(None);
        }
        Ok(Some(PublicationSend {
            fence: self.fence(db, engine, started, None, true)?,
            deadline: Some(
                std::time::Instant::now() + std::time::Duration::from_secs(DISPATCH_SECONDS),
            ),
        }))
    }

    pub(super) fn fence(
        &self,
        db: &Connection,
        engine: &Engine,
        started: &Started,
        expected: Option<rmcp::model::Tool>,
        preflight: bool,
    ) -> Result<Option<PublicationFence>, Error> {
        let source = &started.source;
        if !preflight && expected.is_none() && !is_bundled_linear(engine, &source.saved.provider)? {
            return Ok(None);
        }
        let path = db
            .path()
            .filter(|path| !path.is_empty())
            .ok_or_else(|| not_sent("Could not recheck publication permissions."))?
            .to_owned();
        let id = source.saved.id.clone();
        let revision = source.revision.clone();
        let account = source.account_key.clone();
        let request = started.request.clone();
        let attempt_id = started.attempt_id.clone();
        let reference = started.reference.clone();
        let command = match self {
            Self::Command {
                publication,
                while_current,
            } => Some((publication.authority.clone(), while_current.clone())),
            Self::Window | Self::Shell | Self::Repeat(_) => None,
        };
        let window = matches!(self, Self::Window);
        Ok(Some(Arc::new(move |live, write| {
            if !preflight && live != expected.as_ref().map(|tool| (tool, account.as_str())) {
                return Err(not_sent(
                    "The issue creation tool changed before publication.",
                ));
            }
            let mut locked = || -> Result<(), Error> {
                let current = crate::workspace_storage::try_open_current(
                    Path::new(&path),
                    OpenFlags::SQLITE_OPEN_READ_WRITE,
                    std::time::Duration::from_millis(100),
                )?;
                crate::dispatch::with_current(
                    current.connection(),
                    |db| {
                        let current = subject(db, &reference)?;
                        let exact: bool = db.query_row(
                            "SELECT EXISTS(SELECT 1 FROM publication_attempts a
                            JOIN publication_connections p ON a.id = p.attempt_id
                            JOIN source_connections c ON c.id = p.connection_id
                            WHERE a.id = ?1 AND a.ticket_id = ?2 AND a.status = 'in_flight'
                            AND a.destination = ?3 AND a.title = ?4 AND a.body = ?5
                            AND c.id = ?6 AND c.revision = ?7)",
                            params![
                                attempt_id,
                                current.id,
                                request.destination,
                                request.title,
                                request.body,
                                id,
                                revision
                            ],
                            |row| row.get(0),
                        )?;
                        if !exact
                            || current.trashed
                            || !current.status.is_local_progress()
                            || current.title != request.title
                            || current.body != request.body
                        {
                            return Err(not_sent(
                                "The ticket or sign-in changed before publication.",
                            )
                            .into());
                        }
                        if let Some((authorized, _)) = &command {
                            authorized.check(db, &id)?;
                            if !preflight
                                && let Authorization::Program(tool) = &authorized.tool
                                && live.is_none_or(|(live, _)| {
                                    live.name != CREATE
                                        || live.description.as_deref().unwrap_or_default()
                                            != tool.description
                                        || tool.shape.input.as_object()
                                            != Some(live.input_schema.as_ref())
                                        || tool.shape.output.as_ref()
                                            != live
                                                .output_schema
                                                .as_deref()
                                                .map(|output| {
                                                    serde_json::Value::Object(output.clone())
                                                })
                                                .as_ref()
                                })
                            {
                                return Err(
                                    not_sent("The reviewed issue creation tool changed.").into()
                                );
                            }
                        } else if !window && live.is_none() && linear_publication_enabled(db)? {
                            return Err(not_sent(USE_WINDOW).into());
                        }
                        Ok(true)
                    },
                    || {
                        if let Some((authorized, while_current)) = &command {
                            let mut accepted = false;
                            let current = while_current(&mut || {
                                if write() {
                                    accepted = true;
                                    if !preflight {
                                        authorized
                                            .sent
                                            .store(true, std::sync::atomic::Ordering::Release);
                                    }
                                }
                            });
                            if !current && !accepted {
                                return Err(not_sent(
                                    "The calling Chat or Automation has stopped.",
                                ));
                            }
                        } else {
                            write();
                        }
                        Ok(())
                    },
                )?
                .ok_or_else(|| not_sent("The ticket or sign-in changed before publication."))??;
                Ok(())
            };
            locked().map_err(|error| match error {
                Error::Source(error) => error,
                error if error.kind() == crate::FailureKind::WorkspaceLocked => {
                    not_sent("The Workspace is busy. Run the publication again.")
                }
                _ => not_sent("Could not recheck publication permissions."),
            })
        })))
    }
}
