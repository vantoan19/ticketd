//! Invitations from a discussion: the desktop's part. The core owns requests,
//! the discussion's Chat and publication; this only runs what the person asked for.

use std::sync::Arc;

use ticketd_chat_host::{SendMode, StartSettings};
use ticketd_core::{
    AgentRequest, AgentRequestState, ChangeTarget, DiscussionSource, DiscussionSourceKind,
    FileLocator, NewAgentRequest, NewChat, NewSelection,
};

use super::{Chats, Outcome, blocking, failed, managed_chat_folders};

/// The location in a File a first question is about.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct FileAsk {
    pub attachment_id: String,
    /// The earlier revision on screen; asking about one is refused.
    pub revision_id: Option<String>,
    pub locator: FileLocator,
    /// The stored bytes on screen, so a replacement is never pinned unseen.
    pub expected_locator: Option<String>,
}

/// What the discussion composer sends.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct AgentSend {
    pub request_id: String,
    /// `None` starts a new discussion with the question: on `file`, on `source`, or on
    /// `selection` or the whole of `document_id`.
    pub discussion_id: Option<String>,
    pub document_id: Option<String>,
    /// A Ticket, one of its updates or a Plan, for a new discussion there.
    #[serde(default)]
    pub source: Option<DiscussionSource>,
    pub selection: Option<NewSelection>,
    #[serde(default)]
    pub file: Option<FileAsk>,
    pub agent_id: String,
    pub question: String,
    pub excluded: Vec<String>,
    /// Present when the send asks for a change: what its result is read from.
    #[serde(default)]
    pub change: Option<ChangeTarget>,
}

/// The record a new discussion is on.
pub fn asked_on(document_id: Option<&str>, source: Option<&DiscussionSource>) -> DiscussionSource {
    source
        .cloned()
        .unwrap_or_else(|| DiscussionSource::document(document_id.unwrap_or_default()))
}

impl Chats {
    /// The person's explicit send to a saved Agent. Records the request with the
    /// discussion's Chat, then gives the Chat the question like any other input.
    /// Repeating `request_id` cannot send it twice.
    pub async fn request_agent(self: &Arc<Self>, send: AgentSend) -> Outcome<AgentRequest> {
        let host = self.host()?;
        // An earlier Stop is saved first, so that it cannot take this request with it.
        self.advice(host.clone()).save_stops().await?;
        let chats = Arc::clone(self);
        let question = send.question.clone();
        let request_id = send.request_id.clone();
        let (request, model, fresh) = blocking(move || -> Outcome<_> {
            let mut workspace = chats.workspace()?;
            let agent = workspace.agent(&send.agent_id)?;
            let harness = agent.runs_with.harness.as_str().to_owned();
            if !chats
                .adapters
                .iter()
                .any(|adapter| adapter.harness().key.as_str() == harness)
            {
                return Err(failed(chats.unavailable(&harness)));
            }
            let folder = managed_chat_folders(&workspace)?.join(&send.request_id);
            let source = match (&send.discussion_id, &send.file) {
                (Some(id), _) => workspace.discussion(id, 1, 0)?.discussion.source,
                (None, Some(file)) => DiscussionSource::attachment(&file.attachment_id),
                (None, None) => asked_on(send.document_id.as_deref(), send.source.as_ref()),
            };
            let ticket = workspace
                .discussion_ticket_reference(&source)?
                .unwrap_or_default();
            let subject = match source.kind {
                DiscussionSourceKind::Document => {
                    let document = workspace.show_document(&source.id)?;
                    document.title.unwrap_or(document.heading)
                }
                DiscussionSourceKind::Ticket => ticket,
                DiscussionSourceKind::TicketUpdate => format!("an update on {ticket}"),
                DiscussionSourceKind::Attachment => workspace.attachment(&source.id)?.display_name,
                DiscussionSourceKind::Plan => workspace.show_plan(&source.id)?.plan.name,
            };
            let title = format!("{} on {subject}", agent.name);
            let draft = NewAgentRequest {
                request_id: send.request_id,
                discussion_id: send.discussion_id.clone().unwrap_or_default(),
                agent_id: send.agent_id,
                question: send.question,
                excluded: send.excluded,
                chat: NewChat {
                    title: Some(title),
                    harness,
                    execution_folder: folder.to_string_lossy().into_owned(),
                    folder_managed: true,
                    links: Vec::new(),
                },
            };
            let request = match (&send.change, &send.discussion_id, &send.file) {
                (Some(change), Some(_), _) => workspace.request_change(draft, change)?,
                (Some(_), None, _) => {
                    return Err(failed("add the comment before asking for a change"));
                }
                (None, Some(_), _) => workspace.request_agent(draft)?,
                (None, None, Some(file)) => workspace.request_agent_in_new_file_discussion(
                    &file.attachment_id,
                    file.revision_id.as_deref(),
                    &file.locator,
                    file.expected_locator.as_deref(),
                    draft,
                )?,
                (None, None, None) => workspace.request_agent_in_new_discussion(
                    &source,
                    send.selection.as_ref(),
                    draft,
                )?,
            };
            let chat = workspace.chat(&request.chat_id)?;
            if chat.folder_managed {
                std::fs::create_dir_all(&chat.execution_folder).map_err(|error| {
                    failed(format!("could not create the Chat's folder: {error}"))
                })?;
            }
            Ok((
                request,
                agent.runs_with.model,
                chat.native_session_id.is_none(),
            ))
        })
        .await
        .map_err(|error| failed(error.to_string()))??;
        if fresh && let Some(model) = model {
            host.start_with(
                &request.chat_id,
                StartSettings {
                    model: Some(model),
                    ..StartSettings::default()
                },
            )
            .await?;
        }
        host.send(
            &request.chat_id,
            Some(&request_id),
            &question,
            SendMode::Auto,
        )
        .await?;
        let chats = Arc::clone(self);
        blocking(move || chats.agent_request(&request.discussion_id, &request_id))
            .await
            .map_err(|error| failed(error.to_string()))?
    }

    fn agent_request(&self, discussion_id: &str, request_id: &str) -> Outcome<AgentRequest> {
        self.workspace()?
            .agent_requests(discussion_id)?
            .into_iter()
            .find(|request| request.id == request_id)
            .ok_or_else(|| failed("this request is unknown"))
    }

    /// Stop one request: publication is revoked before anything is cancelled.
    pub async fn stop_agent_request(&self, request_id: &str) -> Outcome<AgentRequest> {
        let request = self.workspace()?.stop_agent_request(request_id)?;
        if request.state != AgentRequestState::Stopped {
            return Ok(request);
        }
        if let Some(message) = &request.message_id {
            let withdrawn = self
                .workspace()?
                .withdraw_chat_input(&request.chat_id, message)
                .is_ok();
            let host = self.host()?;
            if withdrawn {
                host.notify_changed(&request.chat_id).await?;
            } else {
                host.stop(&request.chat_id).await?;
            }
            self.advice(host).stop_abandoned(&request.chat_id).await?;
        }
        Ok(request)
    }

    /// Mark read the Chats whose latest outcome these discussions show.
    pub async fn discussions_seen(self: &Arc<Self>, discussion_ids: Vec<String>) -> Outcome<()> {
        let chats = Arc::clone(self);
        let shown = blocking(move || -> Outcome<Vec<String>> {
            let workspace = chats.workspace()?;
            let mut shown = Vec::new();
            for id in &discussion_ids {
                shown.extend(workspace.chat_shown_by_discussion(id)?);
            }
            Ok(shown)
        })
        .await
        .map_err(|error| failed(error.to_string()))??;
        for chat_id in shown {
            self.mark_read(&chat_id).await?;
        }
        Ok(())
    }

    /// Write settled answers to their discussions. Cheap when nothing is waiting.
    pub fn publish_agent_answers(&self) {
        // A Stop that is not saved yet may cover one of them.
        if self.started_host().is_some_and(|host| host.stops_unsaved()) {
            return;
        }
        let published = self
            .workspace()
            .and_then(|mut workspace| Ok(workspace.publish_agent_answers()?));
        if let Err(error) = published {
            tracing::warn!(error_code = error.code, "could not publish Agent answers");
        }
    }
}
