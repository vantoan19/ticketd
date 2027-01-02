//! What the screens of a handoff ask: who could take over, what they would get, and the
//! steps a person takes. The rules are core's and the host's; this words them for the window.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use ticketd_chat_host::{
    ChatHost, ChatLive, HandoverAccountReview, HarnessTarget, HarnessUsage, UsageScope, UsageState,
};
use ticketd_core::harnesses::{PermissionChoice, descriptor};
use ticketd_core::{
    AdviceState, Agent, BeginHandover, BriefEdit, BriefOmission, BriefRoom, BriefSection,
    BriefSource, CodexAccount, HandoverBlocker, HandoverBlockerCode, HandoverDesktopAccess,
    HandoverGroup, HandoverPhase, HandoverSection, HandoverSent, HandoverTiming, HandoverTo,
    SendHandover, TakenBack, Workspace,
};
use uuid::Uuid;

use super::{
    AttachmentInput, Chats, HarnessStatus, LinkRef, Outcome, blocking, cached_local_codex_accounts,
    cached_local_codex_name, failed, log_failure, recorded_start_settings,
};
use crate::chat_view;
use crate::handover_access::{self, HandoverAccessView};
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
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

/// What a handoff is held with.
pub struct BeginHandoverInput {
    pub request_id: String,
    pub chat_id: String,
    pub to: HandoverToInput,
    pub timing: HandoverTiming,
    /// The scheduled restart the person agreed to cancel: the time they were shown.
    pub cancel_restart: Option<String>,
}

/// Who the person picked. An absent part is the destination's own default.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct HandoverToInput {
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub harness: Option<String>,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub permission: Option<String>,
}

/// The person's message with the handoff it starts: sending is the approval.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SendHandoverInput {
    /// Made once per try, and repeated only when the very same try is.
    pub request_id: String,
    pub chat_id: String,
    pub to: HandoverToInput,
    #[cfg_attr(test, ts(type = "\"now\" | \"after_turn\" | \"stop\""))]
    pub timing: HandoverTiming,
    /// The scheduled restart that sending cancels: the time the person was shown.
    #[cfg_attr(test, ts(optional))]
    #[serde(default)]
    pub cancel_restart: Option<String>,
    pub text: String,
    pub attachments: Vec<AttachmentInput>,
    #[serde(default)]
    #[cfg_attr(test, ts(optional = nullable))]
    pub links: Vec<LinkRef>,
    /// Records and memory left out, by section ID.
    pub left_out: Vec<String>,
    pub edits: Vec<BriefEdit>,
    /// The system account shown in the preview, used only to check Send.
    #[cfg_attr(test, ts(optional))]
    pub account_review: Option<HandoverAccountReview>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreviewHandoverInput {
    pub chat_id: String,
    pub to: HandoverToInput,
    pub edits: Vec<BriefEdit>,
    /// Saved facts are picked by these words, as when the message is sent.
    pub text: String,
    #[serde(default)]
    #[cfg_attr(test, ts(optional = nullable))]
    pub links: Vec<LinkRef>,
}

/// One part of what would be sent.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub struct HandoverPreviewSection {
    /// An excerpt's ID goes into `edits`; the others' into `left_out`.
    pub id: String,
    pub group: HandoverGroup,
    pub kind: String,
    pub title: String,
    pub body: String,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub original: Option<String>,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<BriefSource>,
    /// To check before relying on it.
    pub caution: bool,
    /// The person rewrote it.
    pub changed: bool,
    pub removable: bool,
    pub editable: bool,
}

impl HandoverPreviewSection {
    fn excerpt(found: &BriefSection) -> Self {
        Self {
            id: found.id.clone(),
            group: HandoverGroup::Chat,
            kind: word(&found.kind),
            title: found.title.clone(),
            body: found.body.clone(),
            original: found.original.clone(),
            author: found.author.clone(),
            at: Some(found.at.clone()).filter(|at| !at.is_empty()),
            source: found.source.clone(),
            caution: found.caution,
            changed: found.original.is_some(),
            removable: true,
            editable: true,
        }
    }

    fn fixed(section: &HandoverSection) -> Self {
        Self {
            id: section.id.clone(),
            group: if section.removable {
                HandoverGroup::Record
            } else {
                HandoverGroup::Always
            },
            kind: word(&section.kind),
            title: section.title.clone(),
            body: section.body.clone(),
            original: None,
            author: None,
            at: None,
            source: None,
            caution: false,
            changed: false,
            removable: section.removable,
            editable: false,
        }
    }
}

/// A kind under the word it is saved with.
fn word(kind: &impl Serialize) -> String {
    match serde_json::to_value(kind) {
        Ok(serde_json::Value::String(word)) => word,
        _ => String::new(),
    }
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub struct HandoverPreviewLeftOut {
    pub section: HandoverPreviewSection,
    pub why: BriefOmission,
}

/// What the destination would get. Reading it saves nothing.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub struct HandoverPreviewView {
    pub to: HandoverParty,
    /// A process-local marker from the same observation as the displayed account.
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account_review: Option<HandoverAccountReview>,
    /// In the order they are sent.
    pub sections: Vec<HandoverPreviewSection>,
    /// Excerpts that are not sent.
    pub left_out: Vec<HandoverPreviewLeftOut>,
    pub more_left_out: bool,
    pub room: BriefRoom,
    /// Characters the excerpts are over what one message can carry.
    pub over: usize,
    /// The destination worked here before and starts fresh all the same.
    pub returning: bool,
    pub notes: Vec<String>,
    /// Why sending would be refused as things stand.
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocker: Option<HandoverRefusal>,
    /// What keeps the destination's Harness from being used on this computer.
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub needs: Option<chat_view::Problem>,
    /// What the destination can still open, sent or not.
    pub access: HandoverAccessView,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub struct HandoverSentView {
    pub sections: Vec<HandoverSent>,
    pub access: Option<HandoverAccessView>,
}

/// A sent message brought back for Edit.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Serialize)]
pub struct HandoverTakenBack {
    pub to: HandoverToInput,
    pub text: String,
    pub attachments: Vec<AttachmentInput>,
    pub left_out: Vec<String>,
    pub edits: Vec<BriefEdit>,
}

impl From<TakenBack> for HandoverTakenBack {
    fn from(taken: TakenBack) -> Self {
        let to = taken.to;
        Self {
            to: HandoverToInput {
                agent_id: to.agent_id,
                harness: to.harness,
                account_id: to.account_id,
                model: to.model,
                effort: to.effort,
                permission: to.permission,
            },
            text: taken.text,
            attachments: taken
                .files
                .into_iter()
                .map(AttachmentInput::from_content)
                .collect(),
            left_out: taken.left_out,
            edits: taken.edits,
        }
    }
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

pub(crate) fn stop_facts(
    workspace: &Workspace,
    chat_id: &str,
    harness: &str,
) -> Result<HandoverStopFacts, ticketd_core::Error> {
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

/// What a handoff is held with. A blocker is asked again here, because the window may
/// have read the choices a while ago, and so is what the destination's Harness lacks. A
/// permission is always written down: without a choice it is the mode of that Harness
/// that asks first.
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
    // Asking again for a handoff that was saved must answer with it, also when it has
    // gone on since: an error would have the person send the message a second time.
    let repeated = workspace.chat_handover_requested(&request_id)?;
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

/// This computer's sign-in by its ID.
type SignIn<'a> = &'a dyn Fn(Uuid) -> Option<CodexAccount>;

/// The sign-in picked for the destination, from this computer's list. The Chat's own
/// needs none.
fn picked_account(
    workspace: &Workspace,
    chat_id: &str,
    to: &HandoverTo,
    sign_in: SignIn<'_>,
) -> Outcome<Option<CodexAccount>> {
    let Some(wanted) = &to.account_id else {
        return Ok(None);
    };
    if let Some(account) = wanted.parse().ok().and_then(sign_in) {
        return Ok(Some(account));
    }
    let own = workspace.chat(chat_id)?.codex_account;
    if own.is_some_and(|own| own.id.to_string() == *wanted) {
        return Ok(None);
    }
    Err(failed(
        "This Codex account is unavailable. Check Accounts in Settings.",
    ))
}

/// The message and its choices as core saves them.
fn send_request(
    workspace: &Workspace,
    input: SendHandoverInput,
    known: &[Known],
    sign_in: SignIn<'_>,
) -> Outcome<SendHandover> {
    let SendHandoverInput {
        request_id,
        chat_id,
        to,
        timing,
        cancel_restart,
        text,
        attachments,
        links,
        left_out,
        edits,
        account_review: _,
    } = input;
    let held = BeginHandoverInput {
        request_id,
        chat_id,
        to,
        timing,
        cancel_restart,
    };
    let begin = begin_request(workspace, held, known)?;
    let account = picked_account(workspace, &begin.chat_id, &begin.to, sign_in)?;
    let limit = if attachments.is_empty() {
        0
    } else {
        workspace.attachment_upload_limit()?
    };
    let files = Chats::decode_message_attachments(&text, attachments, limit)?;
    Ok(SendHandover {
        begin,
        text,
        files,
        links: links.into_iter().map(Into::into).collect(),
        left_out,
        edits,
        account,
        desktop_access: HandoverDesktopAccess::default(),
    })
}

/// What the destination would get, without what the desktop reads besides core.
fn preview(
    workspace: &mut Workspace,
    input: PreviewHandoverInput,
    known: &[Known],
    account_name: AccountName<'_>,
    desktop_access: HandoverDesktopAccess,
) -> Outcome<HandoverPreviewView> {
    let chat_id = input.chat_id;
    let mut to = HandoverTo::from(input.to);
    write_permission(workspace, &chat_id, &mut to)?;
    let links: Vec<_> = input.links.into_iter().map(Into::into).collect();
    let read = workspace.preview_chat_handover(&chat_id, &to, &input.edits, &input.text, &links)?;
    let desktop_access = desktop_access.for_chat(&chat_id, &read.access.records);
    let chat = workspace.chat(&chat_id)?;
    let review = read.review;
    let mut destination = handover_view::destination(
        workspace,
        &review.destination,
        &chat.harness,
        chat.codex_account.as_ref(),
        account_name,
    )?;
    // The sign-in that Harness is used with, where nobody picked one.
    let account_review = if destination.account.is_none()
        && review.destination.account_id.is_none()
        && destination.harness.id != chat.harness
        && let Some(usage) = known
            .iter()
            .find(|known| known.descriptor.key.as_str() == destination.harness.id)
            .and_then(|known| known.usage.as_ref())
    {
        destination.account.clone_from(&usage.account);
        usage
            .account
            .as_ref()
            .and(usage.identity.as_ref())
            .map(|identity| HandoverAccountReview {
                harness: destination.harness.id.clone(),
                identity: identity.clone(),
            })
    } else {
        None
    };
    let needs = known
        .iter()
        .filter(|_| destination.harness.id != chat.harness)
        .find(|known| known.descriptor.key.as_str() == destination.harness.id)
        .and_then(Known::needs);
    // An excerpt's section in the review frames its words; the brief has them plain.
    let excerpt = format!("handover:{}:", review.handover_id);
    let sections = review
        .sections
        .iter()
        .map(|section| {
            section
                .id
                .strip_prefix(&excerpt)
                .and_then(|id| read.brief.sections.iter().find(|found| found.id == id))
                .map_or_else(
                    || HandoverPreviewSection::fixed(section),
                    HandoverPreviewSection::excerpt,
                )
        })
        .collect();
    Ok(HandoverPreviewView {
        to: destination,
        account_review,
        sections,
        left_out: read
            .brief
            .left_out
            .iter()
            .map(|left| HandoverPreviewLeftOut {
                section: HandoverPreviewSection::excerpt(&left.section),
                why: left.why,
            })
            .collect(),
        more_left_out: read.brief.more_left_out,
        room: read.brief.room,
        over: review.over,
        returning: review.returning,
        notes: review.notes,
        blocker: review.blocker.map(HandoverRefusal::from),
        needs,
        access: handover_access::view(
            Some(read.access),
            desktop_access.terminals,
            desktop_access.services,
        ),
    })
}

impl Chats {
    /// Reads the Workspace off the async threads, with this computer's sign-in names.
    async fn handover_work<T: Send + 'static>(
        self: &Arc<Self>,
        work: impl FnOnce(&mut Workspace, AccountName<'_>) -> Outcome<T> + Send + 'static,
    ) -> Outcome<T> {
        let chats = Arc::clone(self);
        blocking(move || {
            let mut workspace = chats.workspace()?;
            work(&mut workspace, &|id| {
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

    pub(crate) async fn preview_handover(
        self: &Arc<Self>,
        input: PreviewHandoverInput,
        desktop_access: HandoverDesktopAccess,
    ) -> Outcome<HandoverPreviewView> {
        let host = self.host_async().await?;
        let known = self.known_harnesses(&host);
        self.handover_work(move |workspace, names| {
            preview(workspace, input, &known, names, desktop_access)
        })
        .await
    }

    /// Tells the Chat's views after a step that is already saved. A failure here must
    /// not read as a failed step: the person would send the message again.
    async fn told(chat_id: &str, host: &ChatHost) {
        log_failure(
            Some(chat_id),
            "show the handoff",
            host.notify_changed(chat_id).await.map_err(Into::into),
        );
    }

    /// Saves the message with its handoff and answers with the handoff's ID. The Chat
    /// host takes every step after that.
    pub(crate) async fn send_handover(
        self: &Arc<Self>,
        mut input: SendHandoverInput,
        desktop_access: HandoverDesktopAccess,
    ) -> Outcome<String> {
        let account_review = input.account_review.take();
        let host = self.host_async().await?;
        let known = self.known_harnesses(&host);
        let chats = Arc::clone(self);
        let mut request = self
            .handover_work(move |workspace, _| {
                send_request(workspace, input, &known, &|id| {
                    cached_local_codex_accounts(&chats.codex_accounts)
                        .and_then(|accounts| accounts.binding(id).ok().flatten())
                })
            })
            .await?;
        request.desktop_access = desktop_access;
        let chat_id = request.begin.chat_id.clone();
        let sent = host
            .send_handover_with_account_review(request, account_review)
            .await?;
        Self::told(&chat_id, &host).await;
        Ok(sent.id)
    }

    pub(crate) async fn take_over_now(self: &Arc<Self>, handover_id: &str) -> Outcome<()> {
        let host = self.host_async().await?;
        let taken = host.take_over_now(handover_id).await?;
        Self::told(&taken.chat_id, &host).await;
        Ok(())
    }

    pub(crate) async fn start_handover(
        self: &Arc<Self>,
        handover_id: &str,
        expected_revision: Option<String>,
        desktop_access: HandoverDesktopAccess,
    ) -> Outcome<()> {
        let host = self.host_async().await?;
        let started = host
            .start_handover_with_access(handover_id, expected_revision, desktop_access)
            .await?;
        Self::told(&started.chat_id, &host).await;
        Ok(())
    }

    pub(crate) async fn take_back_handover(
        self: &Arc<Self>,
        handover_id: &str,
    ) -> Outcome<HandoverTakenBack> {
        let host = self.host_async().await?;
        let taken = host.take_back_handover(handover_id).await?;
        Self::told(&taken.chat_id, &host).await;
        Ok(taken.into())
    }

    pub(crate) async fn handover_sent(
        self: &Arc<Self>,
        handover_id: String,
    ) -> Outcome<HandoverSentView> {
        self.handover_work(move |workspace, _| {
            let (sections, access) = workspace.chat_handover_sent_details(&handover_id)?;
            Ok(HandoverSentView {
                sections,
                access: access.map(handover_access::snapshot_view),
            })
        })
        .await
    }

    /// A handoff sent with its message, as the window sends one.
    #[cfg(test)]
    pub(crate) async fn send_handoff(
        self: &Arc<Self>,
        input: BeginHandoverInput,
        text: &str,
    ) -> Outcome<String> {
        let BeginHandoverInput {
            request_id,
            chat_id,
            to,
            timing,
            cancel_restart,
        } = input;
        self.send_handover(
            SendHandoverInput {
                request_id,
                chat_id,
                to,
                timing,
                cancel_restart,
                text: text.into(),
                attachments: Vec::new(),
                links: Vec::new(),
                left_out: Vec::new(),
                edits: Vec::new(),
                account_review: None,
            },
            HandoverDesktopAccess::default(),
        )
        .await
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
}
