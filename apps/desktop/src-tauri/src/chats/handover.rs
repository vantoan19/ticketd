//! What the screens of a handoff ask: who could take over, the review, and the steps
//! a person takes. The rules are core's and the host's; this words them for the window.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use ticketd_chat_host::{
    ChatHost, ChatLive, HarnessTarget, HarnessUsage, HostError, UsageScope, UsageState,
};
use ticketd_core::harnesses::{PermissionChoice, descriptor};
use ticketd_core::{
    AdviceState, Agent, BeginHandover, ChatAttachment, CodexAccount, ContinueHandover,
    HandoverBlocker, HandoverBlockerCode, HandoverDraft, HandoverPhase, HandoverReview,
    HandoverTiming, HandoverTo, PartVersion, Workspace,
};
use uuid::Uuid;

use super::{
    AttachmentInput, ChatFailure, Chats, HarnessStatus, Outcome, blocking,
    cached_local_codex_accounts, cached_local_codex_name, failed, recorded_start_settings,
    text_byte_limit,
};
use crate::chat_view;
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
    /// The other Harnesses this Chat can switch to, with whoever is responsible.
    pub harnesses: Vec<HandoverHarness>,
    /// Messages waiting in the Queue.
    pub queued: usize,
    /// A Turn, a sub-agent or a background task still works in the Chat.
    pub running: bool,
    /// When the handoff can take place, the default first: `now`, `after_turn`, `stop`.
    #[cfg_attr(test, ts(type = "Array<string>"))]
    pub timings: Vec<HandoverTiming>,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub restart_at: Option<String>,
    /// What stopping now would end, while something runs. Edits and changes in services
    /// that were already made remain whatever is chosen.
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub would_stop: Option<HandoverStopFacts>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub struct HandoverStopFacts {
    pub turn: bool,
    pub sub_agents: usize,
    pub background_tasks: usize,
    /// Questions asked of other Agents that are not answered yet.
    pub advice: usize,
    /// Of the sub-agents and background tasks, those this Harness cannot stop by
    /// themselves. Only stopping everything ends them.
    pub stay_running: usize,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub struct HandoverChoice {
    pub to: HandoverParty,
    /// Why this one cannot be chosen now.
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocker: Option<HandoverRefusal>,
    /// What keeps their Harness from being used on this computer, when it is not the
    /// Chat's own.
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub needs: Option<chat_view::Problem>,
    /// What the person should know before they choose it, in sentences.
    pub notes: Vec<String>,
}

/// A Harness to switch to, from what is already known of it: nothing is started to ask.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub struct HandoverHarness {
    pub to: HandoverParty,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocker: Option<HandoverRefusal>,
    /// What keeps it from being used on this computer, as New Chat words it.
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub needs: Option<chat_view::Problem>,
    /// Everything but the one `to` names must be chosen on purpose.
    pub permissions: &'static [PermissionChoice],
    /// Absent when there is room left.
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage: Option<HandoverUsage>,
    /// What the person should know before they choose it, in sentences.
    pub notes: Vec<String>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum HandoverUsage {
    LimitReached {
        /// Seconds since the Unix epoch.
        #[cfg_attr(test, ts(optional, type = "number"))]
        #[serde(skip_serializing_if = "Option::is_none")]
        resets_at: Option<u64>,
    },
    /// Nothing is known, which is no reason to refuse.
    Unknown,
}

/// What this computer already knows of one Harness, without starting its program.
struct Known {
    descriptor: ticketd_chat_host::Harness,
    /// `None` until it was looked at.
    status: Option<HarnessStatus>,
    usage: Option<HarnessUsage>,
}

impl Known {
    fn needs(&self) -> Option<chat_view::Problem> {
        self.status
            .as_ref()
            .filter(|status| !status.usable)
            .and_then(|status| status.problem.clone())
    }

    fn usage(&self) -> Option<HandoverUsage> {
        let reported = self
            .usage
            .as_ref()
            .filter(|usage| usage.state == UsageState::Reported && !usage.windows.is_empty());
        let Some(usage) = reported else {
            return Some(HandoverUsage::Unknown);
        };
        let now = u64::try_from(chrono::Utc::now().timestamp()).unwrap_or_default();
        usage
            .windows
            .iter()
            // A limit on one model leaves the others.
            .filter(|window| !matches!(window.scope, Some(UsageScope::Model(_))))
            .filter(|window| window.used_percent >= 100.0)
            .filter(|window| window.resets_at.is_none_or(|at| at > now))
            .map(|window| window.resets_at)
            .max()
            .map(|resets_at| HandoverUsage::LimitReached { resets_at })
    }
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub struct HandoverRefusal {
    #[cfg_attr(test, ts(type = "string"))]
    pub code: HandoverBlockerCode,
    pub sentence: String,
}

impl From<HandoverBlocker> for HandoverRefusal {
    fn from(blocker: HandoverBlocker) -> Self {
        Self {
            code: blocker.code,
            sentence: blocker.message,
        }
    }
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BeginHandoverInput {
    pub request_id: String,
    pub chat_id: String,
    pub to: HandoverToInput,
    /// `now`, `after_turn` or `stop`.
    #[cfg_attr(test, ts(type = "string"))]
    pub timing: HandoverTiming,
    /// The scheduled restart the person agreed to cancel: the time they were shown.
    #[cfg_attr(test, ts(optional))]
    #[serde(default)]
    pub cancel_restart: Option<String>,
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
    /// Why Continue would be refused as things stand.
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocker: Option<HandoverRefusal>,
    pub to: HandoverParty,
    pub draft: String,
    #[cfg_attr(test, ts(type = "number"))]
    pub draft_revision: i64,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub struct HandoverDraftView {
    pub text: String,
    pub files: Vec<ChatAttachment>,
    /// Raised by every save, also another window's.
    #[cfg_attr(test, ts(type = "number"))]
    pub revision: i64,
}

impl From<HandoverDraft> for HandoverDraftView {
    fn from(draft: HandoverDraft) -> Self {
        Self {
            text: draft.text,
            files: draft.files,
            revision: draft.revision,
        }
    }
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChangeHandoverInput {
    /// Repeating it changes nothing more.
    pub request_id: String,
    pub handover_id: String,
    pub to: HandoverToInput,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContinueHandoverInput {
    /// Repeating it never sends twice.
    pub request_id: String,
    pub handover_id: String,
    pub text: String,
    /// The draft revision this window has. Its saved files are sent.
    #[cfg_attr(test, ts(type = "number"))]
    pub draft_revision: i64,
    /// Sections of the review to leave out.
    pub left_out: Vec<String>,
    /// The review's `parts` as they were read.
    pub seen: Vec<PartVersion>,
    /// The `parts` of what the next Agent can open, as they were read.
    pub access: Vec<PartVersion>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum HandoverContinued {
    Sent,
    // Nothing was sent: these parts differ from what the person read.
    Changed { changed: Vec<String> },
}

// The receipt can have won; a handoff that only waits for the program to end shows in
// the Chat's state.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum HandoverSetAside {
    Accepted,
    SetAside,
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

fn first_permission(harness: &str) -> Option<String> {
    descriptor(harness)?.asking_permission().map(str::to_owned)
}

fn blocker(
    workspace: &Workspace,
    chat_id: &str,
    to: &HandoverTo,
    // Whether another destination of the pending handoff is asked about.
    changing: bool,
) -> Outcome<Option<HandoverRefusal>> {
    let blocked = if changing {
        workspace.chat_handover_change_blocker(chat_id, to)?
    } else {
        workspace.chat_handover_blocker(chat_id, to)?
    };
    Ok(blocked.map(HandoverRefusal::from))
}

fn model_and_permission(party: &mut HandoverParty, agent: &Agent) {
    let harness = party.harness.id.as_str();
    party.model = agent.model_on(harness);
    party.permission = first_permission(harness).map(|id| handover_view::permission(harness, id));
}

fn choices(
    workspace: &Workspace,
    chat_id: &str,
    live: &ChatLive,
    account_name: AccountName<'_>,
    known: &[Known],
) -> Outcome<HandoverChoices> {
    let chat = workspace.chat(chat_id)?;
    let responsible = workspace.chat_owner(chat_id)?;
    let owner = responsible.agent;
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
    from.for_this_chat_only = responsible.for_this_chat_only;
    handover_view::label(&mut from, &chat, live);
    let needs = |harness: &str| {
        known
            .iter()
            .filter(|_| harness != chat.harness)
            .find(|known| known.descriptor.key.as_str() == harness)
            .and_then(Known::needs)
    };

    // While one is pending, picking changes its destination.
    let pending = workspace
        .open_chat_handover(chat_id)?
        .is_some_and(|open| matches!(open.phase, HandoverPhase::Waiting | HandoverPhase::Review));
    let running = workspace.chat_running(chat_id)?;
    let listed = workspace.chat_agents(chat_id)?;
    let ids = listed
        .choices
        .iter()
        .map(|choice| &choice.id)
        .chain(listed.elsewhere.iter().map(|choice| &choice.id));
    let mut agents = Vec::new();
    for id in ids {
        let agent = workspace.agent(id)?;
        // Whoever is responsible is where the Chat is, not where their profile is.
        let responsible = owner.as_ref().is_some_and(|owner| owner.id == agent.id);
        let harness = if responsible {
            chat.harness.as_str()
        } else {
            agent.runs_with.harness.as_str()
        };
        let mut to = HandoverParty::named(Some((&agent.id, &agent.name)), harness);
        to.for_this_chat_only = responsible && from.for_this_chat_only;
        model_and_permission(&mut to, &agent);
        if harness == chat.harness {
            to.account.clone_from(&from.account);
        }
        handover_view::label(&mut to, &chat, live);
        let wanted = HandoverTo {
            agent_id: Some(agent.id.clone()),
            ..HandoverTo::default()
        };
        let blocker = blocker(workspace, chat_id, &wanted, pending)?;
        let needs = needs(harness);
        let notes = workspace.chat_handover_notes(chat_id, &wanted)?;
        agents.push(HandoverChoice {
            to,
            blocker,
            needs,
            notes,
        });
    }
    agents.sort_by_key(|choice| {
        choice
            .to
            .agent
            .as_ref()
            .map(|agent: &HandoverName| agent.name.to_lowercase())
    });
    // A Harness is switched with whoever is responsible, who keeps who they are.
    let profile = match &owner {
        Some(owner) => match workspace.agent(&owner.id) {
            Ok(agent) => Some(agent),
            Err(ticketd_core::Error::AutomationAgentNotFound(_)) => None,
            Err(error) => return Err(error.into()),
        },
        None => None,
    };
    let mut harnesses = Vec::new();
    for known in known {
        let harness = known.descriptor.key.as_str();
        if harness == chat.harness {
            continue;
        }
        let mut to = HandoverParty::named(
            owner
                .as_ref()
                .map(|agent| (agent.id.as_str(), agent.name.as_str())),
            harness,
        );
        if let Some(agent) = &profile {
            to.model = agent.model_on(harness);
            to.for_this_chat_only = agent.runs_with.harness.as_str() != harness;
        }
        to.permission = first_permission(harness).map(|id| handover_view::permission(harness, id));
        to.account = known.usage.as_ref().and_then(|usage| usage.account.clone());
        let wanted = HandoverTo {
            agent_id: owner.as_ref().map(|agent| agent.id.clone()),
            harness: Some(harness.to_owned()),
            ..HandoverTo::default()
        };
        harnesses.push(HandoverHarness {
            to,
            notes: workspace.chat_handover_notes(chat_id, &wanted)?,
            blocker: blocker(workspace, chat_id, &wanted, pending)?,
            needs: known.needs(),
            permissions: known.descriptor.permissions,
            usage: known.usage(),
        });
    }
    let would_stop = if running {
        Some(stop_facts(workspace, chat_id, &chat.harness)?)
    } else {
        None
    };
    Ok(HandoverChoices {
        from,
        agents,
        harnesses,
        queued: workspace.chat_queue(chat_id)?.len(),
        running,
        timings: if running {
            vec![HandoverTiming::AfterTurn, HandoverTiming::Stop]
        } else {
            vec![HandoverTiming::Now]
        },
        restart_at: chat.continue_at,
        would_stop,
    })
}

fn stop_facts(workspace: &Workspace, chat_id: &str, harness: &str) -> Outcome<HandoverStopFacts> {
    let records = workspace.chat_release_records(chat_id)?;
    let harness = descriptor(harness);
    let sub_agents = records.sub_agents.len();
    let background_tasks = records.background_tasks.len();
    let staying = |stops: bool, count: usize| if stops { 0 } else { count };
    let advice = workspace
        .advice_asked_in(chat_id)?
        .iter()
        .filter(|advice| matches!(advice.state, AdviceState::Waiting | AdviceState::Asking))
        .count();
    Ok(HandoverStopFacts {
        turn: records.active_turn.is_some(),
        sub_agents,
        background_tasks,
        advice,
        stay_running: staying(
            harness.is_some_and(|harness| harness.sub_agents.stop),
            sub_agents,
        ) + staying(
            harness.is_some_and(|harness| harness.background_tasks.stop),
            background_tasks,
        ),
    })
}

impl From<HandoverToInput> for HandoverTo {
    fn from(to: HandoverToInput) -> Self {
        Self {
            agent_id: to.agent_id,
            harness: to.harness,
            account_id: to.account_id,
            model: to.model,
            effort: to.effort,
            permission: to.permission,
        }
    }
}

/// A Harness this computer cannot use is refused before anything is written.
fn require_usable(
    workspace: &Workspace,
    chat_id: &str,
    to: &HandoverTo,
    known: &[Known],
) -> Outcome<()> {
    let harness = harness_of(workspace, chat_id, to)?;
    // What is known of the Chat's own Harness is about the program it runs already.
    if harness != workspace.chat(chat_id)?.harness
        && let Some(needs) = known
            .iter()
            .find(|known| known.descriptor.key.as_str() == harness)
            .and_then(Known::needs)
    {
        return Err(failed(needs.title));
    }
    Ok(())
}

/// The Harness the destination runs on: an Agent's own unless the person picked one.
fn harness_of(workspace: &Workspace, chat_id: &str, to: &HandoverTo) -> Outcome<String> {
    Ok(match (&to.harness, &to.agent_id) {
        (Some(harness), _) => harness.clone(),
        (None, Some(id)) => workspace.agent(id)?.runs_with.harness.as_str().to_owned(),
        (None, None) => workspace.chat(chat_id)?.harness,
    })
}

/// A permission is always written down: without a choice it is the mode of the
/// destination's Harness that asks first, never what an earlier one was given.
fn write_permission(workspace: &Workspace, chat_id: &str, to: &mut HandoverTo) -> Outcome<()> {
    if to.permission.is_none() {
        to.permission = first_permission(&harness_of(workspace, chat_id, to)?);
    }
    Ok(())
}

/// The new destination of a pending handoff, checked as when one begins.
fn changed_to(
    workspace: &Workspace,
    chat_id: &str,
    to: HandoverToInput,
    known: &[Known],
) -> Outcome<HandoverTo> {
    let mut to = HandoverTo::from(to);
    if let Some(blocker) = blocker(workspace, chat_id, &to, true)? {
        return Err(failed(blocker.sentence));
    }
    require_usable(workspace, chat_id, &to, known)?;
    write_permission(workspace, chat_id, &mut to)?;
    Ok(to)
}

/// What the host is asked to begin. A blocker is asked again here, because the window
/// may have read the choices a while ago, and so is what the destination's Harness
/// lacks. A permission is always written down: without a choice it is the mode of that
/// Harness that asks first.
fn begin_request(
    workspace: &Workspace,
    input: BeginHandoverInput,
    known: &[Known],
) -> Outcome<BeginHandover> {
    let BeginHandoverInput {
        request_id,
        chat_id,
        to,
        timing,
        cancel_restart,
    } = input;
    let mut to = HandoverTo::from(to);
    // Asking again for the handoff that is already open must answer with it.
    let repeated = workspace
        .open_chat_handover(&chat_id)?
        .is_some_and(|open| open.request_id == request_id);
    if !repeated && let Some(blocker) = blocker(workspace, &chat_id, &to, false)? {
        return Err(failed(blocker.sentence));
    }
    if !repeated {
        require_usable(workspace, &chat_id, &to, known)?;
    }
    write_permission(workspace, &chat_id, &mut to)?;
    Ok(BeginHandover {
        request_id,
        chat_id,
        to,
        timing,
        cancel_restart,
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
        blocker: review.blocker.clone().map(HandoverRefusal::from),
        review,
        to,
        draft: handover.draft,
        draft_revision: handover.draft_revision,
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

    /// Every Harness as this computer last saw it, under its own sign-in.
    fn known_harnesses(&self, host: &ChatHost) -> Vec<Known> {
        let monitor = host.monitor();
        self.catalog()
            .into_iter()
            .map(|descriptor| {
                let target = HarnessTarget::system(descriptor.key.as_str());
                let status = if monitor.adapter(target.harness_id).is_none() {
                    Some(self.unavailable_status(descriptor))
                } else {
                    monitor
                        .snapshot(target)
                        .and_then(|snapshot| self.status_from_snapshot(descriptor, &snapshot))
                };
                Known {
                    status,
                    usage: monitor.cached_usage(target),
                    descriptor,
                }
            })
            .collect()
    }

    pub(crate) async fn handover_choices(
        self: &Arc<Self>,
        chat_id: String,
    ) -> Outcome<HandoverChoices> {
        let host = self.host_async().await?;
        let live = host.live_for(&chat_id);
        let known = self.known_harnesses(&host);
        self.handover_work(move |workspace, names| {
            choices(workspace, &chat_id, &live, names, &known)
        })
        .await
    }

    pub(crate) async fn begin_handover(
        self: &Arc<Self>,
        input: BeginHandoverInput,
    ) -> Outcome<String> {
        let host = self.host_async().await?;
        let known = self.known_harnesses(&host);
        let request = self
            .handover_work(move |workspace, _| begin_request(workspace, input, &known))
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

    pub(crate) async fn set_aside_handover(
        self: &Arc<Self>,
        handover_id: &str,
    ) -> Outcome<HandoverSetAside> {
        let host = self.host_async().await?;
        let handover = host.set_aside_handover(handover_id).await?;
        host.notify_changed(&handover.chat_id).await?;
        Ok(match handover.phase {
            HandoverPhase::Accepted => HandoverSetAside::Accepted,
            _ => HandoverSetAside::SetAside,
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
    ) -> Outcome<i64> {
        text_byte_limit(&text, "The message")?;
        let chats = Arc::clone(self);
        let saved = blocking(move || {
            chats
                .workspace()?
                .save_chat_handover_draft(&handover_id, &text)
                .map_err(ChatFailure::from)
        })
        .await
        .map_err(|error| failed(error.to_string()))??;
        // Another window learns of it from the Chat's state.
        self.host_async()
            .await?
            .notify_changed(&saved.chat_id)
            .await?;
        Ok(saved.draft_revision)
    }

    pub(crate) async fn handover_draft(
        self: &Arc<Self>,
        handover_id: String,
    ) -> Outcome<HandoverDraftView> {
        self.handover_work(move |workspace, _| {
            Ok(workspace.chat_handover_draft(&handover_id)?.into())
        })
        .await
    }

    pub(crate) async fn add_handover_draft_files(
        self: &Arc<Self>,
        handover_id: String,
        attachments: Vec<AttachmentInput>,
    ) -> Outcome<HandoverDraftView> {
        self.write_draft_files(handover_id, move |workspace, id| {
            let limit = workspace.attachment_upload_limit()?;
            let files = Self::decode_message_attachments("", attachments, limit)?;
            Ok(workspace.add_chat_handover_draft_files(id, &files)?)
        })
        .await
    }

    pub(crate) async fn remove_handover_draft_file(
        self: &Arc<Self>,
        handover_id: String,
        file_id: String,
    ) -> Outcome<HandoverDraftView> {
        self.write_draft_files(handover_id, move |workspace, id| {
            Ok(workspace.remove_chat_handover_draft_file(id, &file_id)?)
        })
        .await
    }

    async fn write_draft_files(
        self: &Arc<Self>,
        handover_id: String,
        write: impl FnOnce(&mut Workspace, &str) -> Outcome<HandoverDraft> + Send + 'static,
    ) -> Outcome<HandoverDraftView> {
        let chats = Arc::clone(self);
        let (chat_id, draft) = blocking(move || -> Outcome<_> {
            let mut workspace = chats.workspace()?;
            let draft = write(&mut workspace, &handover_id)?;
            Ok((workspace.chat_handover(&handover_id)?.chat_id, draft))
        })
        .await
        .map_err(|error| failed(error.to_string()))??;
        self.host_async().await?.notify_changed(&chat_id).await?;
        Ok(draft.into())
    }

    pub(crate) async fn change_handover_destination(
        self: &Arc<Self>,
        input: ChangeHandoverInput,
    ) -> Outcome<()> {
        let ChangeHandoverInput {
            request_id,
            handover_id,
            to,
        } = input;
        let host = self.host_async().await?;
        let known = self.known_harnesses(&host);
        let id = handover_id.clone();
        let (chat_id, to) = self
            .handover_work(move |workspace, _| {
                let chat_id = workspace.chat_handover(&id)?.chat_id;
                let to = changed_to(workspace, &chat_id, to, &known)?;
                Ok((chat_id, to))
            })
            .await?;
        host.change_handover_destination(&handover_id, &request_id, to)
            .await?;
        host.notify_changed(&chat_id).await?;
        Ok(())
    }

    pub(crate) async fn stop_handover_work(
        self: &Arc<Self>,
        chat_id: &str,
        work_id: &str,
    ) -> Outcome<HandoverCheck> {
        let host = self.host_async().await?;
        let release = host.stop_handover_work(chat_id, work_id).await?;
        Ok(HandoverCheck {
            outstanding: release.outstanding.iter().map(Into::into).collect(),
            lost_turn: release.lost_turn,
        })
    }

    pub(crate) async fn continue_handover(
        self: &Arc<Self>,
        input: ContinueHandoverInput,
        access_now: Vec<PartVersion>,
    ) -> Outcome<HandoverContinued> {
        let host = self.host_async().await?;
        let chats = Arc::clone(self);
        let (request, chat_id, earlier, sends) = blocking(move || {
            let workspace = chats.workspace()?;
            let handover = workspace.chat_handover(&input.handover_id)?;
            let earlier = workspace.chat_latest_turn(&handover.chat_id)?;
            text_byte_limit(&input.text, "The message")?;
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
            let request = ContinueHandover {
                handover_id: input.handover_id,
                request_id: input.request_id,
                text: input.text,
                draft_revision: input.draft_revision,
                account,
                left_out: input.left_out,
                seen: input.seen,
                seen_elsewhere: input.access,
                found_elsewhere: access_now,
            };
            // Only a Continue in review sends; any other is answered again.
            let sends = handover.phase == HandoverPhase::Review;
            let earlier = earlier.map(|turn| turn.id);
            Ok::<_, ChatFailure>((request, handover.chat_id, earlier, sends))
        })
        .await
        .map_err(|error| failed(error.to_string()))??;
        let sent = host.continue_handover(request).await;
        // The opening of a planning Chat is a planning Turn, followed like any other.
        if sent.is_ok() && sends {
            self.follow_planning_opening(chat_id, earlier);
        }
        continued(sent)
    }
}
