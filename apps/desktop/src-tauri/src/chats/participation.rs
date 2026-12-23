//! Invitations from a Document discussion: the desktop's part. The core owns requests,
//! the discussion's Chat and publication; this only runs what the person asked for.

use std::sync::Arc;

use ticketd_chat_host::{SendMode, StartSettings};
use ticketd_core::{
    AgentRequest, AgentRequestState, DiscussionSource, DiscussionSourceKind, NewAgentRequest,
    NewChat, NewSelection,
};

use super::{Chats, Outcome, blocking, failed, managed_chat_folders};

/// What the discussion composer sends.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct AgentSend {
    pub request_id: String,
    /// `None` starts a new discussion with the question, on the Plan, or on `selection`
    /// or the whole of the Document.
    pub discussion_id: Option<String>,
    #[serde(default)]
    pub document_id: Option<String>,
    #[serde(default)]
    pub plan_id: Option<String>,
    pub selection: Option<NewSelection>,
    pub agent_id: String,
    pub question: String,
    pub excluded: Vec<String>,
}

impl Chats {
    /// The person's explicit send to a saved Agent. Records the request with the
    /// discussion's Chat, then gives the Chat the question like any other input.
    /// Repeating `request_id` cannot send it twice.
    pub async fn request_agent(self: &Arc<Self>, send: AgentSend) -> Outcome<AgentRequest> {
        let host = self.host()?;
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
            let source = match &send.discussion_id {
                Some(id) => workspace.discussion(id, 1, 0)?.discussion.source,
                None => match send.plan_id {
                    Some(id) => DiscussionSource::plan(id),
                    None => DiscussionSource::document(send.document_id.unwrap_or_default()),
                },
            };
            let subject = match source.kind {
                DiscussionSourceKind::Document => {
                    let document = workspace.show_document(&source.id)?;
                    document.title.unwrap_or(document.heading)
                }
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
            let request = if send.discussion_id.is_some() {
                workspace.request_agent(draft)?
            } else if source.kind == DiscussionSourceKind::Plan {
                workspace.request_agent_in_new_plan_discussion(&source.id, draft)?
            } else {
                workspace.request_agent_in_new_discussion(
                    &source.id,
                    send.selection.as_ref(),
                    draft,
                )?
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
        }
        Ok(request)
    }

    /// Write settled answers to their discussions. Cheap when nothing is waiting.
    pub fn publish_agent_answers(&self) {
        let published = self
            .workspace()
            .and_then(|mut workspace| Ok(workspace.publish_agent_answers()?));
        if let Err(error) = published {
            tracing::warn!(error_code = error.code, "could not publish Agent answers");
        }
    }
}
