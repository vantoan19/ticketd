//! Authorization for publication requested through the command line.

use rusqlite::{OpenFlags, TransactionBehavior};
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

const LINEAR: &str = "linear";
pub const PART: &str = "source-publication";
const USE_WINDOW: &str = "Publish from ticketd’s window, or run this command from an active ticketd Chat with permission to create Linear issues.";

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
    tool: LinearPublicationTool,
    request: PublishRequest,
    approval: Option<ConnectorApproval>,
}

type WhileCurrent = dyn Fn(&mut dyn FnMut()) -> bool + Send + Sync;

pub(super) enum Access {
    Window,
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
    Ok(is_bundled_linear(engine, provider)? && linear_publication_enabled(db)?)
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
        let tool = self.linear_publication_tool(registry, &command.connection)?;
        if tool.setting.review.is_some() || tool.setting.choice == ToolChoice::Block {
            return Err(not_sent(
                "Creating issues is blocked for Linear. Review the tool in Settings → Plugins.",
            )
            .into());
        }
        let preview = self.preview_publication(
            engine,
            &command.reference,
            &command.connection,
            command.destination.as_deref(),
        )?;
        if let Eligibility::Ineligible { reason, message } = preview.eligibility {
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
            .ok_or_else(|| not_sent("Choose a Linear team before publishing."))?;
        let team = Uuid::parse_str(&destination)
            .ok()
            .filter(|id| !id.is_nil())
            .ok_or_else(|| not_sent("Choose a saved Linear team before publishing."))?;
        let request = PublishRequest {
            title: preview.title,
            body: preview.body,
            destination,
        };
        let approval = if let Some(run) = &caller.run_id {
            if !caller
                .agent_id
                .as_deref()
                .map(|agent| {
                    self.automation_connector_allowed(
                        &caller.chat_id,
                        run,
                        agent,
                        &tool.setting.key,
                    )
                })
                .transpose()?
                .unwrap_or(false)
            {
                return Err(not_sent("Creating issues is not allowed for this Automation agent. Review its connector choices.").into());
            }
            None
        } else if tool.setting.choice == ToolChoice::Ask {
            let asker = caller
                .agent_id
                .as_deref()
                .and_then(|id| self.agent(id).ok())
                .map_or_else(|| "An agent in this Chat".into(), |agent| agent.name);
            let team_label = preview.destination_labels.get(&request.destination);
            Some(ConnectorApproval {
                call_id: Uuid::new_v4(),
                asker,
                service: "Linear".into(),
                action: format!("publish {} as an issue", preview.reference),
                place: match team_label {
                    Some(label) => format!("{label} ({team}) · Workspace {}", tool.workspace_id),
                    None => format!("{team} · Workspace {}", tool.workspace_id),
                },
                before: None,
                preview: Some(ConnectorApprovalPreview::Page {
                    title: request.title.clone(),
                    markdown: request.body.clone(),
                }),
                exact: serde_json::to_string_pretty(&serde_json::json!({
                    "teamId": team,
                    "title": request.title,
                    "description": request.body,
                }))?,
                prior_uncertain: false,
                prior_uncertain_call: None,
                tool_review: Some(tool.setting.key.clone()),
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
        let current = linear_publication_tool_on(db, source_id)?;
        if current.source_revision != self.tool.source_revision
            || current.connector_revision != self.tool.connector_revision
            || current.key_reference != self.tool.key_reference
            || current.workspace_id != self.tool.workspace_id
            || current.account_id != self.tool.account_id
            || current.setting.review.is_some()
            || current.setting.key != self.tool.setting.key
            || self.generation != crate::chats::journal::workspace_generation(db)?
        {
            return Err(not_sent(
                "The Linear sign-in, source or reviewed tool changed. Run the publication again.",
            )
            .into());
        }
        let permitted = match &self.caller.run_id {
            Some(run) => self
                .caller
                .agent_id
                .as_deref()
                .map(|agent| {
                    automation_call_allowed(
                        db,
                        &self.caller.chat_id,
                        run,
                        agent,
                        &current.setting.key,
                    )
                })
                .transpose()?
                .unwrap_or(false),
            None => connector_call_allowed(
                db,
                &current.setting.key,
                &self.caller.chat_id,
                self.approval.as_ref(),
            )?,
        };
        if permitted {
            Ok(())
        } else {
            Err(not_sent("The Chat approval or Automation permission to create Linear issues is no longer current.").into())
        }
    }
}

impl Access {
    pub(super) fn check(
        &self,
        db: &Connection,
        engine: &Engine,
        source: &ConfiguredSource,
        request: &PublishRequest,
    ) -> Result<(), Error> {
        match self {
            Self::Window => Ok(()),
            Self::Shell if requires_app(db, engine, &source.saved.provider)? => {
                Err(not_sent(USE_WINDOW).into())
            }
            Self::Shell => Ok(()),
            Self::Command { publication, .. } => {
                if publication.command.connection != source.saved.id
                    || publication.authority.request != *request
                    || !is_bundled_linear(engine, &source.saved.provider)?
                {
                    return Err(not_sent(
                        "The ticket or Linear team changed. Run the publication again.",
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
    ) -> Result<Option<PublicationFence>, Error> {
        let source = &started.source;
        if matches!(self, Self::Window) || !is_bundled_linear(engine, &source.saved.provider)? {
            return Ok(None);
        }
        let path = db
            .path()
            .filter(|path| !path.is_empty())
            .ok_or_else(|| not_sent("Could not recheck publication permissions."))?
            .to_owned();
        let id = source.saved.id.clone();
        let attempt_id = started.attempt_id.clone();
        let reference = started.reference.clone();
        let command = match self {
            Self::Command {
                publication,
                while_current,
            } => Some((publication.authority.clone(), while_current.clone())),
            _ => None,
        };
        Ok(Some(Arc::new(move |write| {
            let mut locked = || -> Result<(), Error> {
                let mut db = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
                db.busy_timeout(std::time::Duration::from_millis(100))?;
                let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
                match &command {
                    Some((authorized, while_current)) => {
                        authorized.check(&tx, &id)?;
                        let current = subject(&tx, &reference)?;
                        let exact: bool = tx.query_row(
                            "SELECT EXISTS(SELECT 1 FROM publication_attempts
                              WHERE id = ?1 AND ticket_id = ?2 AND status = 'in_flight'
                              AND destination = ?3 AND title = ?4 AND body = ?5)",
                            params![
                                attempt_id,
                                current.id,
                                authorized.request.destination,
                                authorized.request.title,
                                authorized.request.body
                            ],
                            |row| row.get(0),
                        )?;
                        if !exact
                            || current.title != authorized.request.title
                            || current.body != authorized.request.body
                        {
                            return Err(not_sent(
                                "The ticket changed before publication. Run the publication again.",
                            )
                            .into());
                        }
                        if !while_current(write) {
                            return Err(
                                not_sent("The calling Chat or Automation has stopped.").into()
                            );
                        }
                    }
                    None => {
                        if linear_publication_enabled(&tx)? {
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
