//! What the screens of a handoff ask: who could take over, the review, and the steps
//! a person takes. The rules are core's and the host's; this words them for the window.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use ticketd_chat_host::{ChatLive, HostError};
use ticketd_core::{
    Agent, BeginHandover, ChatAttachmentContent, CodexAccount, ContinueHandover,
    HandoverBlockerCode, HandoverReview, HandoverTiming, HandoverTo, PartVersion, Workspace,
};
use uuid::Uuid;

use super::{
    AttachmentInput, ChatFailure, Chats, Outcome, asking_permission, blocking,
    cached_local_codex_accounts, cached_local_codex_name, failed, recorded_start_settings,
    text_byte_limit,
};
use crate::handover_view::{self, HandoverName, HandoverOutstanding, HandoverParty};

#[cfg(test)]
#[path = "handover_tests.rs"]
mod tests;

type AccountName<'a> = &'a dyn Fn(Uuid) -> Option<String>;

/// Who the Chat is with now and who could take over.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub struct HandoverChoices {
    pub from: HandoverParty,
    pub agents: Vec<HandoverChoice>,
    /// Messages waiting in the Queue.
    pub queued: usize,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub restart_at: Option<String>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub struct HandoverChoice {
    pub to: HandoverParty,
    /// Why this one cannot be chosen now.
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocker: Option<HandoverRefusal>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub struct HandoverRefusal {
    #[cfg_attr(test, ts(type = "string"))]
    pub code: HandoverBlockerCode,
    pub sentence: String,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BeginHandoverInput {
    pub request_id: String,
    pub chat_id: String,
    pub to: HandoverToInput,
    /// `now`, `after_turn` or `stop`.
    #[cfg_attr(test, ts(type = "string"))]
    pub timing: HandoverTiming,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HandoverToInput {
    #[cfg_attr(test, ts(optional))]
    pub agent_id: Option<String>,
    #[cfg_attr(test, ts(optional))]
    pub harness: Option<String>,
    #[cfg_attr(test, ts(optional))]
    pub account_id: Option<String>,
    #[cfg_attr(test, ts(optional))]
    pub model: Option<String>,
    #[cfg_attr(test, ts(optional))]
    pub effort: Option<String>,
    #[cfg_attr(test, ts(optional))]
    pub permission: Option<String>,
}

/// The review as core builds it, with who gets it in words and what is written so far.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub struct HandoverReviewView {
    #[serde(flatten)]
    pub review: HandoverReview,
    pub to: HandoverParty,
    pub draft: String,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContinueHandoverInput {
    /// Repeating it never sends twice.
    pub request_id: String,
    pub handover_id: String,
    pub text: String,
    #[cfg_attr(test, ts(optional))]
    pub attachments: Option<Vec<AttachmentInput>>,
    /// Sections of the review to leave out.
    pub left_out: Vec<String>,
    /// The review's `parts` as they were read.
    pub seen: Vec<PartVersion>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum HandoverContinued {
    Sent,
    // Nothing was sent: these parts differ from what the person read.
    Changed { changed: Vec<String> },
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub struct HandoverCheck {
    /// Empty once the outgoing side has ended.
    pub outstanding: Vec<HandoverOutstanding>,
    /// A Turn that ended without a recorded result.
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lost_turn: Option<String>,
}

fn model_and_permission(party: &mut HandoverParty, agent: &Agent) {
    let harness = agent.runs_with.harness.as_str();
    party.model = agent.runs_with.model.clone();
    party.permission = asking_permission(harness).map(|id| handover_view::permission(harness, id));
}

fn choices(
    workspace: &Workspace,
    chat_id: &str,
    live: &ChatLive,
    account_name: AccountName<'_>,
) -> Outcome<HandoverChoices> {
    let chat = workspace.chat(chat_id)?;
    let owner = workspace.chat_owner(chat_id)?.agent;
    let mut from = HandoverParty::named(
        owner
            .as_ref()
            .map(|agent| (agent.id.as_str(), agent.name.as_str())),
        &chat.harness,
    );
    let settings = recorded_start_settings(chat.effective_settings.as_deref());
    from.model = settings.model;
    from.effort = settings.effort;
    from.permission = settings
        .permission
        .map(|id| handover_view::permission(&chat.harness, id));
    from.account = chat
        .codex_account
        .as_ref()
        .map(|account| account_name(account.id).unwrap_or_else(|| account.name.clone()));
    handover_view::label(&mut from, &chat, live);

    let listed = workspace.chat_agents(chat_id)?;
    let ids = listed
        .choices
        .iter()
        .map(|choice| &choice.id)
        .chain(listed.elsewhere.iter().map(|choice| &choice.id));
    let mut agents = Vec::new();
    for id in ids {
        let agent = workspace.agent(id)?;
        let harness = agent.runs_with.harness.as_str();
        let mut to = HandoverParty::named(Some((&agent.id, &agent.name)), harness);
        model_and_permission(&mut to, &agent);
        if harness == chat.harness {
            to.account.clone_from(&from.account);
        }
        handover_view::label(&mut to, &chat, live);
        let wanted = HandoverTo {
            agent_id: Some(agent.id.clone()),
            ..HandoverTo::default()
        };
        let blocker = workspace
            .chat_handover_blocker(chat_id, &wanted)?
            .map(|blocker| HandoverRefusal {
                code: blocker.code,
                sentence: blocker.message,
            });
        agents.push(HandoverChoice { to, blocker });
    }
    agents.sort_by_key(|choice| {
        choice
            .to
            .agent
            .as_ref()
            .map(|agent: &HandoverName| agent.name.to_lowercase())
    });
    Ok(HandoverChoices {
        from,
        agents,
        queued: workspace.chat_queue(chat_id)?.len(),
        restart_at: chat.continue_at,
    })
}

/// What the host is asked to begin. A blocker is asked again here, because the window
/// may have read the choices a while ago. A permission is always written down: without
/// a choice it is the mode of that Harness that asks first.
fn begin_request(workspace: &Workspace, input: BeginHandoverInput) -> Outcome<BeginHandover> {
    let BeginHandoverInput {
        request_id,
        chat_id,
        to,
        timing,
    } = input;
    let mut to = HandoverTo {
        agent_id: to.agent_id,
        harness: to.harness,
        account_id: to.account_id,
        model: to.model,
        effort: to.effort,
        permission: to.permission,
    };
    // Asking again for the handoff that is already open must answer with it.
    let repeated = workspace
        .open_chat_handover(&chat_id)?
        .is_some_and(|open| open.request_id == request_id);
    if !repeated && let Some(blocker) = workspace.chat_handover_blocker(&chat_id, &to)? {
        return Err(failed(blocker.message));
    }
    if to.permission.is_none() {
        let harness = match (&to.harness, &to.agent_id) {
            (Some(harness), _) => harness.clone(),
            (None, Some(id)) => workspace.agent(id)?.runs_with.harness.as_str().to_owned(),
            (None, None) => workspace.chat(&chat_id)?.harness,
        };
        to.permission = asking_permission(&harness);
    }
    Ok(BeginHandover {
        request_id,
        chat_id,
        to,
        timing,
    })
}

fn review(
    workspace: &Workspace,
    handover_id: &str,
    live: impl FnOnce(&str) -> ChatLive,
    account_name: AccountName<'_>,
) -> Outcome<HandoverReviewView> {
    let review = workspace.chat_handover_review(handover_id)?;
    let handover = workspace.chat_handover(handover_id)?;
    let chat = workspace.chat(&review.chat_id)?;
    let (_, mut to) = handover_view::parties(workspace, &chat, &handover, account_name)?;
    handover_view::label(&mut to, &chat, &live(&chat.id));
    Ok(HandoverReviewView {
        review,
        to,
        draft: handover.draft,
    })
}

/// A review that changed under the person is an answer, not a failure: the window
/// names what changed and nothing was sent.
fn continued<T>(result: Result<T, HostError>) -> Outcome<HandoverContinued> {
    match result {
        Ok(_) => Ok(HandoverContinued::Sent),
        Err(HostError::Core(ticketd_core::Error::HandoverChanged { changed })) => {
            Ok(HandoverContinued::Changed { changed })
        }
        Err(error) => Err(ChatFailure::from(error)),
    }
}

impl Chats {
    /// Reads the Workspace off the async threads, with this computer's sign-in names.
    async fn handover_work<T: Send + 'static>(
        self: &Arc<Self>,
        work: impl FnOnce(&Workspace, AccountName<'_>) -> Outcome<T> + Send + 'static,
    ) -> Outcome<T> {
        let chats = Arc::clone(self);
        blocking(move || {
            let workspace = chats.workspace()?;
            work(&workspace, &|id| {
                cached_local_codex_name(&chats.codex_accounts, id)
            })
        })
        .await
        .map_err(|error| failed(error.to_string()))?
    }

    pub(crate) async fn handover_choices(
        self: &Arc<Self>,
        chat_id: String,
    ) -> Outcome<HandoverChoices> {
        let live = self.host_async().await?.live_for(&chat_id);
        self.handover_work(move |workspace, names| choices(workspace, &chat_id, &live, names))
            .await
    }

    pub(crate) async fn begin_handover(
        self: &Arc<Self>,
        input: BeginHandoverInput,
    ) -> Outcome<String> {
        let host = self.host_async().await?;
        let request = self
            .handover_work(move |workspace, _| begin_request(workspace, input))
            .await?;
        let chat_id = request.chat_id.clone();
        let handover = host.begin_handover(request).await?;
        host.notify_changed(&chat_id).await?;
        Ok(handover.id)
    }

    pub(crate) async fn check_handover(self: &Arc<Self>, chat_id: &str) -> Outcome<HandoverCheck> {
        let release = self.host_async().await?.check_handover(chat_id).await?;
        Ok(HandoverCheck {
            outstanding: release.outstanding.iter().map(Into::into).collect(),
            lost_turn: release.lost_turn,
        })
    }

    pub(crate) async fn cancel_handover(self: &Arc<Self>, handover_id: &str) -> Outcome<()> {
        let host = self.host_async().await?;
        let cancelled = host.cancel_handover(handover_id).await?;
        host.notify_changed(&cancelled.chat_id).await?;
        Ok(())
    }

    pub(crate) async fn handover_review(
        self: &Arc<Self>,
        handover_id: String,
    ) -> Outcome<HandoverReviewView> {
        let host = self.host_async().await?;
        self.handover_work(move |workspace, names| {
            review(workspace, &handover_id, |chat| host.live_for(chat), names)
        })
        .await
    }

    pub(crate) async fn save_handover_draft(
        self: &Arc<Self>,
        handover_id: String,
        text: String,
    ) -> Outcome<()> {
        text_byte_limit(&text, "The message")?;
        let chats = Arc::clone(self);
        blocking(move || {
            chats
                .workspace()?
                .save_chat_handover_draft(&handover_id, &text)?;
            Ok(())
        })
        .await
        .map_err(|error| failed(error.to_string()))?
    }

    pub(crate) async fn continue_handover(
        self: &Arc<Self>,
        input: ContinueHandoverInput,
    ) -> Outcome<HandoverContinued> {
        let host = self.host_async().await?;
        let chats = Arc::clone(self);
        let request = blocking(move || -> Outcome<ContinueHandover> {
            let workspace = chats.workspace()?;
            let handover = workspace.chat_handover(&input.handover_id)?;
            let attachments = input.attachments.unwrap_or_default();
            let files: Vec<ChatAttachmentContent> = if attachments.is_empty() {
                text_byte_limit(&input.text, "The message")?;
                Vec::new()
            } else {
                let limit = workspace.attachment_upload_limit()?;
                Self::decode_message_attachments(&input.text, attachments, limit)?
            };
            // Core takes the Chat's own sign-in by itself; another one it needs named.
            let account: Option<CodexAccount> = handover
                .to
                .account_id
                .as_deref()
                .and_then(|id| id.parse().ok())
                .and_then(|id| {
                    cached_local_codex_accounts(&chats.codex_accounts)
                        .and_then(|accounts| accounts.binding(id).ok().flatten())
                });
            Ok(ContinueHandover {
                handover_id: input.handover_id,
                request_id: input.request_id,
                text: input.text,
                files,
                account,
                left_out: input.left_out,
                seen: input.seen,
            })
        })
        .await
        .map_err(|error| failed(error.to_string()))??;
        continued(host.continue_handover(request).await)
    }
}
