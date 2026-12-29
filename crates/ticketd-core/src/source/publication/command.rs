//! Authorization for publication requested through the command line.

use rusqlite::OpenFlags;
use serde::{Deserialize, Serialize};

use crate::{
    app_channel::AppCommand,
    connector_calls::{
        ConnectorApproval, ConnectorApprovalPreview, ToolChoice, automation_call_allowed,
        connector_call_allowed,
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

/// Values supplied by the host after authenticating the Harness session.
pub struct PublicationCaller {
    pub chat_id: String,
    pub run_id: Option<String>,
    pub agent_id: Option<String>,
}

pub struct PublicationStart {
    pub publication: CommandPublication,
    pub approval: Option<ConnectorApproval>,
}

/// A prepared command, bound to one sender, one source revision and one exact issue.
pub struct CommandPublication {
    command: PublicationCommand,
    authority: Arc<Authority>,
}

struct Authority {
    caller: PublicationCaller,
    generation: String,
    tool: Authorization,
    attempt_id: String,
    repeat: bool,
    request: PublishRequest,
    approval: Option<ConnectorApproval>,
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
    source_revision: String,
    provider: String,
    approval: Uuid,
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
            provider: provider.into(),
            source_revision: source.revision,
            approval: program.generation,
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
        &self,
        engine: &Engine,
        registry: &super::super::ExtensionRegistry,
        command: PublicationCommand,
        caller: PublicationCaller,
    ) -> Result<PublicationStart, Error> {
        if !self.command_publication_requires_app(engine, &command.connection)? {
            return Err(not_sent(USE_WINDOW).into());
        }
        let chat = self.chat(&caller.chat_id)?;
        if chat.trashed || chat.active_turn.is_none() {
            return Err(not_sent(USE_WINDOW).into());
        }
        let generation = self.chat_change_cursor()?.0;
        let preview = self.preview_publication(
            engine,
            &command.reference,
            &command.connection,
            command.destination.as_deref(),
        )?;
        let tool = self.publication_authorization(engine, registry, &command, &preview.provider)?;
        let setting = tool.setting();
        if setting.review.is_some() || setting.choice == ToolChoice::Block {
            return Err(not_sent(
                "Creating issues is blocked. Review the tool in Settings → Plugins.",
            )
            .into());
        }
        let repeat = preview.attempt.is_some() && matches!(&tool, Authorization::Program(_));
        let attempt_id = preview
            .attempt
            .as_ref()
            .map_or_else(|| Uuid::new_v4().to_string(), |a| a.id.clone());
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
        let (place, exact) = match &tool {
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
                    serde_json::json!({"teamId":team, "title": request.title, "description":request.body}),
                )
            }
            Authorization::Program(_) => {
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
                    serde_json::Value::Object(creation_input(&request, &attempt_id)),
                )
            }
        };
        let approval = if let Some(run) = &caller.run_id {
            if !caller
                .agent_id
                .as_deref()
                .map(|agent| {
                    self.automation_connector_allowed(&caller.chat_id, run, agent, &setting.key)
                })
                .transpose()?
                .unwrap_or(false)
            {
                return Err(not_sent("Creating issues is not allowed for this Automation agent. Review its connector choices.").into());
            }
            None
        } else if setting.choice == ToolChoice::Ask || repeat {
            let asker = caller
                .agent_id
                .as_deref()
                .and_then(|id| self.agent(id).ok())
                .map_or_else(|| "An agent in this Chat".into(), |agent| agent.name);

            Some(ConnectorApproval {
                call_id: Uuid::new_v4(),
                asker,
                service: preview.provider_name,
                action: format!("publish {} as an issue", preview.reference),
                place,
                before: None,
                preview: Some(ConnectorApprovalPreview::Page {
                    title: request.title.clone(),
                    markdown: request.body.clone(),
                }),
                exact: serde_json::to_string_pretty(&exact)?,
                prior_uncertain: repeat,
                prior_uncertain_call: None,
                tool_review: Some(setting.key.clone()),
                always_allow: false,
            })
        } else {
            None
        };
        Ok(PublicationStart {
            approval: approval.clone(),
            publication: CommandPublication {
                command,
                authority: Arc::new(Authority {
                    caller,
                    generation,
                    tool,
                    attempt_id,
                    repeat,
                    request,
                    approval,
                }),
            },
        })
    }

    pub fn publish_admitted_command(
        &mut self,
        engine: &Engine,
        publication: CommandPublication,
        while_current: impl Fn(&mut dyn FnMut()) -> bool + Send + Sync + 'static,
    ) -> Result<PublishOutcome, Error> {
        let reference = publication.command.reference.clone();
        let options = publication
            .command
            .options(publication.authority.caller.agent_id.clone());
        self.publish_ticket_with_access(
            engine,
            &reference,
            &options,
            Access::Command {
                publication,
                while_current: Arc::new(while_current),
            },
        )
    }
}

impl CommandPublication {
    pub fn approval_required(&self) -> bool {
        self.authority.approval.is_some()
    }
}

impl Authority {
    fn check(&self, db: &Connection, source_id: &str) -> Result<(), Error> {
        self.tool.check(db, source_id)?;
        let current = self.tool.setting();
        if self.generation != crate::chats::journal::workspace_generation(db)? {
            return Err(not_sent("The Workspace changed. Run the publication again.").into());
        }
        let permitted = match &self.caller.run_id {
            Some(run) => self
                .caller
                .agent_id
                .as_deref()
                .map(|agent| {
                    automation_call_allowed(db, &self.caller.chat_id, run, agent, &current.key)
                })
                .transpose()?
                .unwrap_or(false),
            None => connector_call_allowed(
                db,
                &current.key,
                &self.caller.chat_id,
                self.approval.as_ref(),
            )?,
        };
        if permitted {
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
            _ => None,
        }
    }

    pub(super) fn origin(&self) -> Result<String, Error> {
        match self {
            Self::Command { publication, .. } => command_origin(
                &publication.authority.caller,
                publication.authority.tool.setting(),
            ),
            _ => Ok("window".into()),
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
                pinned.credential_binding = None;
                std::borrow::Cow::Owned(pinned)
            }
            _ => std::borrow::Cow::Borrowed(source),
        }
    }

    pub(super) fn fence(
        &self,
        db: &Connection,
        engine: &Engine,
        started: &Started,
        expected: Option<rmcp::model::Tool>,
    ) -> Result<Option<PublicationFence>, Error> {
        let source = &started.source;
        if expected.is_none()
            && (matches!(self, Self::Window) || !is_bundled_linear(engine, &source.saved.provider)?)
        {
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
            _ => None,
        };
        Ok(Some(Arc::new(move |live, write| {
            if live != expected.as_ref().map(|tool| (tool, account.as_str())) {
                return Err(not_sent(
                    "The issue creation tool changed before publication.",
                ));
            }
            let mut locked = || -> Result<(), Error> {
                let db = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
                db.busy_timeout(std::time::Duration::from_millis(100))?;
                let tx = crate::write_scope::begin_immediate(&db)?;
                if live.is_some() || command.is_some() {
                    let current = subject(&tx, &reference)?;
                    let exact: bool = tx.query_row(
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
                        return Err(
                            not_sent("The ticket or sign-in changed before publication.").into(),
                        );
                    }
                }
                match &command {
                    Some((authorized, while_current)) => {
                        authorized.check(&tx, &id)?;
                        if let Authorization::Program(tool) = &authorized.tool
                            && live.is_none_or(|(live, _)| {
                                live.name != CREATE
                                    || tool.shape.input.as_object()
                                        != Some(live.input_schema.as_ref())
                                    || tool.shape.output.as_ref()
                                        != live
                                            .output_schema
                                            .as_deref()
                                            .map(|output| serde_json::Value::Object(output.clone()))
                                            .as_ref()
                            })
                        {
                            return Err(
                                not_sent("The reviewed issue creation tool changed.").into()
                            );
                        }
                        if !while_current(write) {
                            return Err(
                                not_sent("The calling Chat or Automation has stopped.").into()
                            );
                        }
                    }
                    None => {
                        if live.is_none() && linear_publication_enabled(&tx)? {
                            return Err(not_sent(USE_WINDOW).into());
                        }
                        write();
                    }
                }
                Ok(())
            };
            locked().map_err(|error| match error {
                Error::Source(error) => error,
                _ => not_sent("Could not recheck publication permissions."),
            })
        })))
    }
}
