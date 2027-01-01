//! What the window is told about a handoff: the line in the history where the work
//! changed hands, and the two sides of it.

use std::collections::HashMap;

use serde::Serialize;
use ticketd_chat_host::{ChatLive, OutstandingKind, OutstandingWork};
use ticketd_core::{
    Chat, ChatAttachment, ChatHandover, ChatItem, ChatMessage, CodexAccount, Error,
    HandoverDivider, HandoverOutcome, HandoverPhase, HandoverSide, HandoverTarget, HandoverTiming,
    HandoverWait, OutgoingEnd, Workspace, harnesses::descriptor,
};
use uuid::Uuid;

use crate::chat_view::{Item, harness_name, model_label};
use crate::chats::{HandoverStopFacts, WaitingReplyView, recorded_start_settings, stop_facts};

/// An Agent or a Harness under its name.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HandoverName {
    pub id: String,
    pub name: String,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HandoverPermission {
    pub id: String,
    pub label: String,
}

/// One side of a handoff, in the words the composer and the header use. What a side
/// does not say is absent.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HandoverParty {
    /// Absent for the Chat's ordinary Agent.
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<HandoverName>,
    pub harness: HandoverName,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub permission: Option<HandoverPermission>,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    #[cfg_attr(test, ts(as = "Option<_>", optional))]
    /// The Agent is on another Harness than their profile names, in this Chat only.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub for_this_chat_only: bool,
}

impl HandoverParty {
    /// Who it is, without what it runs with.
    pub fn named(agent: Option<(&str, &str)>, harness: &str) -> Self {
        Self {
            agent: agent.map(|(id, name)| HandoverName {
                id: id.to_owned(),
                name: name.to_owned(),
            }),
            harness: HandoverName {
                id: harness.to_owned(),
                name: harness_name(harness).to_owned(),
            },
            model: None,
            effort: None,
            permission: None,
            account: None,
            for_this_chat_only: false,
        }
    }

    pub(crate) fn of_side(side: &HandoverSide) -> Self {
        Self::named(
            side.agent_id.as_deref().zip(side.agent_name.as_deref()),
            &side.harness,
        )
    }
}

/// Why a sent message waits for the person.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HandoverWaits {
    pub why: HandoverWait,
    /// The revision that a Start from this waiting message may confirm.
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
    /// The words for `changed`, `gone`, `refused` and a sign-in; otherwise the window's.
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sentence: Option<String>,
}

/// Who holds the Chat while a handoff is open, what it still waits for, and the words
/// of the person that are on their way.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HandoverState {
    pub id: String,
    #[cfg_attr(
        test,
        ts(type = "\"waiting\" | \"review\" | \"starting\" | \"sending\" | \"unknown\"")
    )]
    pub phase: HandoverPhase,
    #[cfg_attr(test, ts(type = "\"now\" | \"after_turn\" | \"stop\""))]
    pub timing: HandoverTiming,
    pub from: HandoverParty,
    pub to: HandoverParty,
    /// A Turn of the outgoing side still runs.
    pub running: bool,
    /// How its newest Turn ended; `lost` means no result was recorded. Absent while it
    /// runs and where there was none.
    #[cfg_attr(
        test,
        ts(
            optional,
            type = "\"finished\" | \"stopped\" | \"failed\" | \"limit\" | \"lost\""
        )
    )]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ended: Option<OutgoingEnd>,
    pub outstanding: Vec<HandoverOutstanding>,
    /// Absent while the message goes on by itself, and while something still runs.
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub waits: Option<HandoverWaits>,
    /// What the person sent, until the destination has it.
    pub message: String,
    pub files: Vec<ChatAttachment>,
    /// The queued messages written after it, which wait behind it.
    pub behind: Vec<String>,
    /// What taking over now would end, while something runs.
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub would_stop: Option<HandoverStopFacts>,
    /// The usage-limit restart the hold keeps.
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub restart_at: Option<String>,
    pub since: String,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sent_at: Option<String>,
    /// The person set it aside, and the destination's program has yet to end.
    #[cfg_attr(test, ts(as = "Option<_>", optional))]
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub set_aside: bool,
    #[cfg_attr(test, ts(as = "Option<_>", optional))]
    /// Private replies that wait for the handoff to settle.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub replies: Vec<WaitingReplyView>,
    /// Who works in the Chat while the message is on its way.
    #[cfg_attr(test, ts(skip))]
    #[serde(skip)]
    pub working: Option<Box<Working>>,
}

/// The source, as the Chat shows it while its message is on the way: the binding names
/// the destination by then, which has nothing yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Working {
    pub harness: String,
    /// Under this computer's name for it.
    pub account: Option<CodexAccount>,
    pub settings: Option<String>,
    pub model: Option<String>,
}

/// On a message a handoff sent, when nobody knows whether it arrived.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HandoverUnconfirmed {
    /// Whom it was meant for.
    pub to: HandoverParty,
    /// The person set it aside; otherwise the Trash or a restore ended the handoff.
    pub set_aside: bool,
}

/// Something the outgoing side has not finished.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HandoverOutstanding {
    pub id: String,
    /// `turn`, `sub_agent`, `background_task`, `message`, `service_change`, `saving`
    /// or `program`.
    pub kind: &'static str,
    pub title: String,
    pub stoppable: bool,
    pub stopping: bool,
}

impl From<&OutstandingWork> for HandoverOutstanding {
    fn from(work: &OutstandingWork) -> Self {
        Self {
            id: work.id.clone(),
            kind: match work.kind {
                OutstandingKind::Turn => "turn",
                OutstandingKind::SubAgent => "sub_agent",
                OutstandingKind::BackgroundTask => "background_task",
                OutstandingKind::Message => "message",
                OutstandingKind::ServiceChange => "service_change",
                OutstandingKind::Saving => "saving",
                OutstandingKind::Program => "program",
            },
            title: work.title.clone(),
            stoppable: work.stoppable,
            stopping: work.stopping,
        }
    }
}

/// What the saved Chat and handoff say about its two sides. `account_name` is this
/// computer's name for a sign-in.
pub fn parties(
    workspace: &Workspace,
    chat: &Chat,
    handover: &ChatHandover,
    account_name: &dyn Fn(Uuid) -> Option<String>,
) -> Result<(HandoverParty, HandoverParty), Error> {
    // Until the message is claimed the Chat still is the source, and its settings can
    // have changed since the handoff began. After that the record has them.
    let held = matches!(
        handover.phase,
        HandoverPhase::Waiting | HandoverPhase::Review
    );
    let (settings, account) = if held {
        (chat.effective_settings.clone(), chat.codex_account.clone())
    } else {
        (
            handover.from.settings.clone(),
            handover
                .from
                .account
                .as_deref()
                .and_then(|saved| serde_json::from_str::<CodexAccount>(saved).ok()),
        )
    };
    let name_of =
        |account: &CodexAccount| account_name(account.id).unwrap_or_else(|| account.name.clone());

    let source = &handover.from;
    let choices = recorded_start_settings(settings.as_deref());
    let mut from = HandoverParty::named(
        source.agent_id.as_deref().zip(source.agent_name.as_deref()),
        &source.harness,
    );
    from.model = choices.model;
    from.effort = choices.effort;
    from.permission = choices.permission.map(|id| permission(&source.harness, id));
    from.account = account.as_ref().map(name_of);

    from.for_this_chat_only = workspace
        .chat_handed_to(&chat.id)?
        .is_some_and(|owner| owner.for_this_chat_only);
    let to = destination(
        workspace,
        &handover.to,
        &source.harness,
        account.as_ref(),
        account_name,
    )?;
    Ok((from, to))
}

/// Who would take over: `source_harness` and `account` are the Chat's, whose sign-in
/// goes with a destination on the same Harness.
pub fn destination(
    workspace: &Workspace,
    target: &HandoverTarget,
    source_harness: &str,
    account: Option<&CodexAccount>,
    account_name: &dyn Fn(Uuid) -> Option<String>,
) -> Result<HandoverParty, Error> {
    let name_of =
        |account: &CodexAccount| account_name(account.id).unwrap_or_else(|| account.name.clone());
    let mut to = HandoverParty::named(
        target.agent_id.as_deref().zip(target.agent_name.as_deref()),
        &target.harness,
    );
    let profile = match &target.agent_id {
        Some(id) => match workspace.agent(id) {
            Ok(agent) => Some(agent),
            Err(Error::AutomationAgentNotFound(_)) => None,
            Err(error) => return Err(error),
        },
        None => None,
    };
    to.model = target.model.clone().or_else(|| {
        profile
            .as_ref()
            .and_then(|agent| agent.model_on(&target.harness))
    });
    to.for_this_chat_only =
        profile.is_some_and(|agent| agent.runs_with.harness.as_str() != target.harness);
    to.effort = target.effort.clone();
    to.permission = target
        .permission
        .clone()
        .map(|id| permission(&target.harness, id));
    to.account = match &target.account_id {
        Some(wanted) => match account.filter(|own| own.id.to_string() == *wanted) {
            Some(own) => Some(name_of(own)),
            None => wanted.parse().ok().and_then(account_name),
        },
        None if target.harness == source_harness => account.map(name_of),
        None => None,
    };
    Ok(to)
}

/// Gives a party's model the name the live session of this Harness gives it.
pub fn label(party: &mut HandoverParty, chat: &Chat, live: &ChatLive) {
    if party.harness.id == chat.harness
        && let Some(model) = party.model.as_deref()
    {
        party.model = model_label(Some(model), None, live);
    }
}

/// The permission mode under the name the composer gives it.
pub fn permission(harness: &str, id: String) -> HandoverPermission {
    let label = descriptor(harness)
        .and_then(|descriptor| descriptor.permissions.iter().find(|choice| choice.id == id))
        .map_or_else(|| id.clone(), |choice| choice.label.to_owned());
    HandoverPermission { id, label }
}

/// The Chat's open handoff as saved. What runs right now is added by [`now`].
pub fn pending(
    workspace: &Workspace,
    chat: &Chat,
    account_name: &dyn Fn(Uuid) -> Option<String>,
) -> Result<Option<Box<HandoverState>>, Error> {
    let Some(handover) = workspace.open_chat_handover(&chat.id)? else {
        return Ok(None);
    };
    let (from, to) = parties(workspace, chat, &handover, account_name)?;
    let claimed = match handover.phase {
        HandoverPhase::Waiting | HandoverPhase::Review => false,
        HandoverPhase::Starting | HandoverPhase::Sending | HandoverPhase::Unknown => true,
        HandoverPhase::Accepted | HandoverPhase::Cancelled | HandoverPhase::SetAside => {
            return Ok(None);
        }
    };
    let working = claimed.then(|| {
        let account = handover
            .from
            .account
            .as_deref()
            .and_then(|saved| serde_json::from_str::<CodexAccount>(saved).ok())
            .map(|account| CodexAccount {
                name: account_name(account.id).unwrap_or_else(|| account.name.clone()),
                ..account
            });
        Box::new(Working {
            harness: handover.from.harness.clone(),
            account,
            settings: handover.from.settings.clone(),
            model: from.model.clone(),
        })
    });
    let sent_at = if claimed {
        workspace
            .chat_handover_message(&handover.id)?
            .map(|message| message.created_at)
    } else {
        None
    };
    let id = handover.id.as_str();
    let would_stop = if workspace.chat_running(&chat.id)? {
        Some(stop_facts(workspace, &chat.id, &chat.harness)?)
    } else {
        None
    };
    Ok(Some(Box::new(HandoverState {
        phase: handover.phase,
        timing: handover.timing,
        from,
        to,
        running: false,
        ended: workspace.chat_outgoing_end(&chat.id)?,
        outstanding: Vec::new(),
        waits: handover.waits.map(|why| HandoverWaits {
            why,
            revision: handover.wait_revision,
            sentence: handover.refusal,
        }),
        message: handover.draft,
        files: workspace.chat_handover_files(id)?,
        behind: workspace.chat_handover_behind(id)?,
        would_stop,
        restart_at: handover.continue_at,
        since: handover.started_at,
        sent_at,
        set_aside: handover.set_aside_at.is_some(),
        replies: Vec::new(),
        working,
        id: handover.id,
    })))
}

/// The open handoff with what the Chat does now, in the names its live session gives.
pub fn now(saved: &HandoverState, chat: &Chat, live: &ChatLive) -> Box<HandoverState> {
    let mut state = Box::new(saved.clone());
    state.running = chat.active_turn.is_some();
    state.outstanding = live.outstanding.iter().map(Into::into).collect();
    // What still runs comes first; the reason it waits shows once nothing does.
    if state.running || !state.outstanding.is_empty() {
        state.waits = None;
    }
    label(&mut state.from, chat, live);
    label(&mut state.to, chat, live);
    state
}

const DIVIDER: &str = "handover:";

/// The transcript item that stands right before the message of an accepted handoff.
pub fn divider(message: &ChatMessage, divider: &HandoverDivider) -> Option<Item> {
    (divider.outcome == HandoverOutcome::Accepted).then(|| Item::Handover {
        id: format!("{DIVIDER}{}", message.id),
        at: divider.at.clone(),
        handover_id: divider.handover_id.clone(),
        from: Box::new(HandoverParty::of_side(&divider.from)),
        to: Box::new(HandoverParty::of_side(&divider.to)),
        parts: divider.sections,
    })
}

/// What a message says of the handoff that sent it without being accepted.
pub fn unconfirmed(message: &ChatMessage) -> Option<Box<HandoverUnconfirmed>> {
    let divider = message.handover.as_deref()?;
    (divider.outcome != HandoverOutcome::Accepted).then(|| {
        Box::new(HandoverUnconfirmed {
            to: HandoverParty::of_side(&divider.to),
            set_aside: divider.outcome == HandoverOutcome::SetAside,
        })
    })
}

/// The stored record a transcript item was read from: a divider belongs to its message.
pub fn record_of(item_id: &str) -> &str {
    item_id.strip_prefix(DIVIDER).unwrap_or(item_id)
}

/// A handoff's message joins a running view only once it is accepted, when the history
/// behind it already holds what its destination did. This names the first row on show
/// that stands later, for the new rows to go before it.
pub fn place_before<V>(
    item: &Item,
    records: &HashMap<String, ChatItem>,
    on_show: &HashMap<String, V>,
    mut rows: impl FnMut(&ChatItem) -> Vec<Item>,
) -> Option<String> {
    if on_show.contains_key(item.id()) {
        return None;
    }
    let ChatItem::Message(message) = records.get(record_of(item.id()))? else {
        return None;
    };
    message.handover.as_ref()?;
    let mut later: Vec<_> = records
        .values()
        .filter(|record| record.position() > message.position)
        .collect();
    later.sort_unstable_by_key(|record| (record.position(), record.id()));
    later
        .into_iter()
        .flat_map(&mut rows)
        .map(|row| row.id().to_owned())
        .find(|id| on_show.contains_key(id))
}

#[cfg(test)]
#[path = "handover_view_tests.rs"]
mod tests;
