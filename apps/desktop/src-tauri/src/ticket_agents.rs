//! The agents at work on a ticket, for the ticket's label "{model} is working on this
//! ticket" (spec #609, decisions 16 and 17; `docs/internals/chats-automations.md`).
//!
//! Who counts: the main agent of a Chat linked to the ticket while its turn runs (waiting
//! for its sub-agents or for the person is still running), and any agent, main or
//! sub-agent, with a credited write on the ticket while it runs, even from a Chat the
//! ticket is not linked to. Finished, stopped and lost sub-agents never count, nor does a
//! Chat at rest. Credit is device-local, so on another computer the label has only the
//! linked Chats.
//!
//! The list is sent in the order the label reads it: an agent waiting for approval first,
//! then Chat by Chat (the most recently active first), each Chat's main agent before its
//! sub-agents, the oldest start first.

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use serde::Serialize;
use ticketd_chat_host::{Activity, ChatLive};
use ticketd_core::{
    Chat, ChatInteractionKind, ChatInteractionState, ChatItem, ChatLinkKind, ChatOwner,
    ChatSnapshot, ChatSubAgent, ChatSubAgentState, ChatToolState, TicketWorkAttempt,
    TicketWorkState, TicketWorkWorker, TicketWritingAgent, TurnHarnesses, Workspace,
};

use crate::chat_view::{
    Item, Summary, Tracker, harness_name, items, main_agent_model, retention, running_words,
    sub_agent_harness, sub_agent_model,
};
use crate::chats::{Outcome, SUMMARY_ITEMS, live_requests_outside};

#[cfg_attr(test, derive(ts_rs::TS))]
/// A pending request and its summary in compact views.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RequestView {
    pub id: String,
    pub summary: String,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WorkView {
    pub id: String,
    pub task: String,
    pub state: TicketWorkState,
    pub unidentified_sub_agent: bool,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin: Option<ticketd_core::RecordOrigin>,
}

#[derive(Default)]
struct PendingRequests {
    approval: Option<RequestView>,
    question: Option<RequestView>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
/// One agent at work on a ticket. The field meanings are in the run contract
/// (`TicketAgent` in `ticket-agents.ts`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TicketAgentView {
    /// The Chat's id, or `{chat id}:{sub-agent id}`.
    pub id: String,
    pub chat_id: String,
    /// The Agent this Chat was started for on this ticket, on its main agent's row.
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_agent_id: Option<String>,
    /// The Agent a handed over Chat belongs to, on its main agent's row while they are
    /// the one at work.
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    /// Their name.
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_name: Option<String>,
    #[cfg_attr(test, ts(as = "Option<_>", optional))]
    /// They are on another Harness than their profile names, in this Chat only.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub for_this_chat_only: bool,
    #[cfg_attr(test, ts(type = "\"active\" | \"archived\" | \"trashed\""))]
    pub retention: &'static str,
    pub chat_title: String,
    /// The sub-agent's ID in its Chat; absent for the main agent.
    pub sub_agent: Option<String>,
    pub harness_id: String,
    pub harness_name: String,
    /// As the harness names it; absent when it said none.
    pub model: Option<String>,
    /// A sub-agent's title, or the Chat's title for the main agent.
    pub title: String,
    pub started_at: String,
    /// The main agent's current step in words.
    pub doing: Option<String>,
    pub approval: Option<RequestView>,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub question: Option<RequestView>,
    #[cfg_attr(test, ts(as = "Option<_>", optional))]
    /// The live request still belongs to the ticket of a completed attempt.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub request_after_finish: bool,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub work: Option<WorkView>,
}

/// What one Chat says, read once for however many tickets ask.
type Owner = (String, Option<String>);

struct Facts {
    snapshot: Arc<ChatSnapshot>,
    live: ChatLive,
    summary: Summary,
    /// The pending requests by the sub-agent that asked (`None` is the main agent).
    requests: HashMap<Option<String>, PendingRequests>,
}

impl Facts {
    fn main_runs(&self) -> bool {
        self.snapshot.chat.active_turn.is_some() && self.live.activity != Activity::Idle
    }

    fn running_sub_agents(&self) -> usize {
        self.snapshot
            .sub_agents
            .iter()
            .filter(|record| {
                record
                    .latest()
                    .is_some_and(|run| run.state == ChatSubAgentState::Running)
            })
            .count()
    }

    /// The Harness of each Turn, with those the snapshot's items brought since.
    fn harnesses(&self) -> TurnHarnesses {
        let mut harnesses = self.snapshot.turn_harnesses.clone();
        for item in &self.snapshot.items {
            if let ChatItem::Turn(turn) = item {
                harnesses.note(turn);
            }
        }
        if let Some(turn) = &self.snapshot.chat.active_turn {
            harnesses.note(turn);
        }
        harnesses
    }

    fn view(&self, sub_agent: Option<&ChatSubAgent>) -> Option<TicketAgentView> {
        let chat = &self.snapshot.chat;
        let harnesses = self.harnesses();
        let harness = match sub_agent {
            Some(record) => sub_agent_harness(&harnesses, record, chat),
            None => chat
                .active_turn
                .as_ref()
                .map_or(chat.harness.as_str(), |turn| {
                    harnesses.of(Some(&turn.id), turn.position, &chat.harness)
                }),
        };
        let (started_at, model, title, doing) = match sub_agent {
            None => (
                chat.active_turn.as_ref()?.started_at.clone(),
                main_agent_model(&self.live),
                self.summary.title.clone(),
                self.doing(),
            ),
            Some(record) => {
                let run = record
                    .latest()
                    .filter(|run| run.state == ChatSubAgentState::Running)?;
                (
                    run.started_at.clone(),
                    sub_agent_model(record, harness, &self.live),
                    record.title(),
                    None,
                )
            }
        };
        let native = sub_agent.map(|record| record.native_id.clone());
        Some(TicketAgentView {
            id: match &native {
                Some(native) => format!("{}:{native}", chat.id),
                None => chat.id.clone(),
            },
            chat_id: chat.id.clone(),
            started_agent_id: None,
            agent_id: None,
            agent_name: None,
            for_this_chat_only: false,
            retention: retention(chat),
            chat_title: self.summary.title.clone(),
            harness_id: harness.to_owned(),
            harness_name: harness_name(harness).to_owned(),
            approval: self
                .requests
                .get(&native)
                .and_then(|asks| asks.approval.clone()),
            question: self
                .requests
                .get(&native)
                .and_then(|asks| asks.question.clone()),
            request_after_finish: false,
            work: None,
            sub_agent: native,
            model,
            title,
            started_at,
            doing,
        })
    }

    fn work_view(&self, work: &TicketWorkAttempt) -> Option<TicketAgentView> {
        let native = work.worker.sub_agent();
        let sub_agent = native.and_then(|id| {
            self.snapshot
                .sub_agents
                .iter()
                .find(|record| record.native_id == id)
        });
        if work.state == TicketWorkState::Finished {
            let owner = match native {
                Some(_) => Some(sub_agent?),
                None => None,
            };
            let mut view = self.view(owner)?;
            view.request_after_finish = true;
            return (view.approval.is_some() || view.question.is_some()).then_some(view);
        }
        let unidentified = work.worker == TicketWorkWorker::UnidentifiedSubAgent;
        let working = work.state == TicketWorkState::Working;
        if working && native.is_none() && !self.main_runs() {
            return None;
        }
        let asks = (working && !unidentified)
            .then(|| self.requests.get(&native.map(str::to_owned)))
            .flatten();
        let harness = work
            .harness
            .as_deref()
            .unwrap_or(&self.snapshot.chat.harness);
        Some(TicketAgentView {
            id: work.id.clone(),
            chat_id: work.chat_id.clone(),
            started_agent_id: None,
            agent_id: None,
            agent_name: None,
            for_this_chat_only: false,
            retention: retention(&self.snapshot.chat),
            chat_title: self.summary.title.clone(),
            sub_agent: native.map(str::to_owned),
            harness_id: harness.to_owned(),
            harness_name: harness_name(harness).to_owned(),
            model: if unidentified {
                None
            } else if let Some(sub_agent) = sub_agent {
                sub_agent_model(sub_agent, harness, &self.live)
            } else {
                main_agent_model(&self.live)
            },
            title: work.task.clone(),
            started_at: work.started_at.clone(),
            doing: None,
            approval: asks.and_then(|asks| asks.approval.clone()),
            question: asks.and_then(|asks| asks.question.clone()),
            request_after_finish: false,
            work: Some(WorkView {
                id: work.id.clone(),
                task: work.task.clone(),
                state: work.state,
                unidentified_sub_agent: unidentified,
                origin: work.origin.clone(),
            }),
        })
    }

    /// What the main agent does now: its running Step, else that it waits for its
    /// sub-agents.
    fn doing(&self) -> Option<String> {
        let turn = self.snapshot.chat.active_turn.as_ref()?;
        let harnesses = self.harnesses();
        let harness = harnesses.of(Some(&turn.id), turn.position, &self.snapshot.chat.harness);
        let step = self
            .snapshot
            .items
            .iter()
            .rev()
            .find_map(|item| match item {
                ChatItem::Tool(tool)
                    if tool.state == ChatToolState::Running
                        && tool.owner == ChatOwner::Main
                        && tool.turn_id.as_deref() == Some(turn.id.as_str()) =>
                {
                    running_words(tool, harness, &self.snapshot.chat)
                }
                _ => None,
            });
        step.or_else(|| match self.running_sub_agents() {
            0 => None,
            1 => Some("Waiting for 1 sub-agent".to_owned()),
            count => Some(format!("Waiting for {count} sub-agents")),
        })
    }
}

type Summarize<'a> = dyn Fn(&Chat, &ChatLive) -> Outcome<Summary> + 'a;
type SnapshotLoader<'a> = dyn Fn(&str) -> Outcome<Arc<ChatSnapshot>> + 'a;

fn in_read_scope<T>(workspace: &Workspace, read: impl FnOnce() -> Outcome<T>) -> Outcome<T> {
    let mut outcome = None;
    workspace.read(|_| {
        outcome = Some(read());
        Ok(())
    })?;
    outcome.unwrap_or_else(|| {
        Err(crate::chats::ChatFailure {
            code: "failed",
            message: "read scope did not run".to_owned(),
            prepared_worktree: None,
            restart_at: None,
        })
    })
}

/// Reads the agents of tickets from the Chats on this computer.
pub struct Reader<'a> {
    workspace: &'a Workspace,
    /// The Chats outside the trash.
    chats: &'a [Chat],
    chats_by_id: HashMap<&'a str, &'a Chat>,
    chats_by_ticket: HashMap<&'a str, Vec<&'a str>>,
    live: &'a HashMap<String, ChatLive>,
    summarize: &'a Summarize<'a>,
    snapshot_loader: Option<&'a SnapshotLoader<'a>>,
    ticket_references: HashMap<String, String>,
    missing_ticket_references: HashSet<String>,
    facts: HashMap<String, Rc<Facts>>,
    work: Vec<TicketWorkAttempt>,
    work_by_ticket: HashMap<String, Vec<usize>>,
    owners: HashSet<Owner>,
    /// The writers of the tickets [`Reader::all`] is about to ask for, read together.
    writers: HashMap<String, Vec<TicketWritingAgent>>,
    /// Tickets known by [`Reader::all`] to have running linked sub-agents, so
    /// [`Reader::agents`] can skip `ticket_linked_sub_agents` for other tickets.
    has_running_linked_sub_agents: Option<HashSet<String>>,
    /// Memoized `ticket_linked_sub_agents` per ticket ID.
    linked_sub_agents: HashMap<String, Vec<(String, String)>>,
    /// Memoized `ticket_start_agent` per `(chat_id, ticket_id)`.
    started_agents: HashMap<(String, String), Option<String>>,
}

impl<'a> Reader<'a> {
    pub fn new(
        workspace: &'a Workspace,
        chats: &'a [Chat],
        live: &'a HashMap<String, ChatLive>,
        summarize: &'a Summarize<'a>,
    ) -> Outcome<Self> {
        let (focus, mut work) = workspace.read(|workspace| {
            Ok((
                workspace.active_ticket_work_focus()?,
                workspace.visible_ticket_work()?,
            ))
        })?;
        let owners = focus
            .iter()
            .map(|work| {
                (
                    work.chat_id.clone(),
                    work.worker.sub_agent().map(str::to_owned),
                )
            })
            .collect();
        work.extend(focus.into_iter().filter(|attempt| {
            attempt.state == TicketWorkState::Finished
                && live
                    .get(&attempt.chat_id)
                    .is_some_and(|chat| !chat.interactions.is_empty())
        }));
        let mut work_by_ticket: HashMap<String, Vec<usize>> = HashMap::new();
        for (index, attempt) in work.iter().enumerate() {
            work_by_ticket
                .entry(attempt.ticket_id.clone())
                .or_default()
                .push(index);
        }
        let mut chats_by_id = HashMap::with_capacity(chats.len());
        let mut chats_by_ticket: HashMap<&'a str, Vec<&'a str>> = HashMap::new();
        for chat in chats {
            chats_by_id.insert(chat.id.as_str(), chat);
            for link in &chat.links {
                if link.kind == ChatLinkKind::Ticket {
                    let entry = chats_by_ticket.entry(link.id.as_str()).or_default();
                    if entry.last().copied() != Some(chat.id.as_str()) {
                        entry.push(chat.id.as_str());
                    }
                }
            }
        }
        Ok(Self {
            workspace,
            chats,
            chats_by_id,
            chats_by_ticket,
            live,
            summarize,
            snapshot_loader: None,
            ticket_references: HashMap::new(),
            missing_ticket_references: HashSet::new(),
            facts: HashMap::new(),
            work,
            work_by_ticket,
            owners,
            writers: HashMap::new(),
            has_running_linked_sub_agents: None,
            linked_sub_agents: HashMap::new(),
            started_agents: HashMap::new(),
        })
    }

    pub fn with_snapshot_loader(mut self, loader: &'a SnapshotLoader<'a>) -> Self {
        self.snapshot_loader = Some(loader);
        self
    }

    pub fn with_ticket_references(mut self, references: HashMap<String, String>) -> Self {
        self.ticket_references = references;
        self
    }

    fn facts(&mut self, chat: &Chat) -> Outcome<Rc<Facts>> {
        if let Some(facts) = self.facts.get(&chat.id) {
            return Ok(facts.clone());
        }
        let live = self
            .live
            .get(&chat.id)
            .cloned()
            .unwrap_or_else(ChatLive::idle);
        let snapshot = match self.snapshot_loader {
            Some(loader) => loader(&chat.id)?,
            None => Arc::new(self.workspace.chat_snapshot(&chat.id, SUMMARY_ITEMS)?),
        };
        let pending = if live.interactions.is_empty() {
            HashMap::new()
        } else {
            let mut tracker = Tracker::from_snapshot(&snapshot.items, &snapshot.sub_agents);
            // A request still waiting keeps its asker, however much history came after it.
            let outside = live_requests_outside(self.workspace, &chat.id, &live, &snapshot.items)?;
            for request in &outside {
                tracker.note(request);
            }
            requests(
                &snapshot.chat,
                &live,
                snapshot.items.iter().chain(&outside),
                &tracker,
            )
        };
        let facts = Rc::new(Facts {
            requests: pending,
            summary: (self.summarize)(chat, &live)?,
            snapshot,
            live,
        });
        self.facts.insert(chat.id.clone(), facts.clone());
        Ok(facts)
    }

    /// The agents at work on one ticket, in display order.
    pub fn agents(&mut self, ticket_id: &str, reference: &str) -> Outcome<Vec<TicketAgentView>> {
        in_read_scope(self.workspace, || self.agents_in(ticket_id, reference))
    }

    fn agents_in(&mut self, ticket_id: &str, reference: &str) -> Outcome<Vec<TicketAgentView>> {
        let linked: Vec<&'a str> = self
            .chats_by_ticket
            .get(ticket_id)
            .cloned()
            .unwrap_or_default();
        let mut wanted: Vec<(String, Option<String>)> =
            linked.iter().map(|&id| (id.to_owned(), None)).collect();
        // A sub-agent that asks for input is at work on the ticket its Chat is linked
        // to, before it has written anything: the label names it, not the main agent. A
        // Chat that only a writer's credit brings in is not linked, and its other
        // sub-agents' requests say nothing about this ticket.
        let writers = match self.writers.get(ticket_id) {
            Some(writers) => writers.clone(),
            None => {
                let ticket = BTreeMap::from([(ticket_id.to_owned(), reference.to_owned())]);
                let mut writers = self.workspace.writing_agents_at_work(&ticket)?;
                let found = writers.remove(ticket_id).unwrap_or_default();
                self.writers.insert(ticket_id.to_owned(), found.clone());
                found
            }
        };
        for agent in writers {
            wanted.push((agent.chat_id, agent.sub_agent));
        }
        if self
            .has_running_linked_sub_agents
            .as_ref()
            .is_none_or(|tickets| tickets.contains(ticket_id))
        {
            if let Some(cached) = self.linked_sub_agents.get(ticket_id) {
                for (chat_id, sub_agent_id) in cached {
                    wanted.push((chat_id.clone(), Some(sub_agent_id.clone())));
                }
            } else {
                let found: Vec<(String, String)> = self
                    .workspace
                    .ticket_linked_sub_agents(ticket_id)?
                    .into_iter()
                    .map(|linked_sub| (linked_sub.chat_id, linked_sub.sub_agent_id))
                    .collect();
                for (chat_id, sub_agent_id) in &found {
                    wanted.push((chat_id.clone(), Some(sub_agent_id.clone())));
                }
                self.linked_sub_agents.insert(ticket_id.to_owned(), found);
            }
        }
        for chat_id in linked {
            if self
                .live
                .get(chat_id)
                .is_none_or(|live| live.interactions.is_empty())
            {
                continue;
            }
            let Some(chat) = self.chats_by_id.get(chat_id).copied() else {
                continue;
            };
            let facts = self.facts(chat)?;
            wanted.extend(
                facts
                    .requests
                    .iter()
                    .filter(|(_, requests)| {
                        requests.approval.is_some() || requests.question.is_some()
                    })
                    .filter_map(|(native, _)| {
                        native.clone().map(|id| (chat_id.to_owned(), Some(id)))
                    }),
            );
        }
        wanted.sort();
        wanted.dedup();
        let mut rows = Vec::new();
        for (chat_id, native) in wanted
            .into_iter()
            .filter(|owner| !self.owners.contains(owner))
            .collect::<Vec<_>>()
        {
            if native.is_none()
                && self
                    .live
                    .get(chat_id.as_str())
                    .is_none_or(|live| live.activity == Activity::Idle)
            {
                continue;
            }
            let Some(chat) = self.chats_by_id.get(chat_id.as_str()).copied() else {
                continue;
            };
            let facts = self.facts(chat)?;
            let view = match &native {
                None => facts.main_runs().then(|| facts.view(None)).flatten(),
                Some(native) => facts
                    .snapshot
                    .sub_agents
                    .iter()
                    .find(|record| &record.native_id == native)
                    .and_then(|record| facts.view(Some(record))),
            };
            if let Some(view) = view {
                rows.push((view, facts.summary.updated_at.clone()));
            }
        }
        let work_indices = self
            .work_by_ticket
            .get(ticket_id)
            .cloned()
            .unwrap_or_default();
        for index in work_indices {
            let attempt = self.work[index].clone();
            if let Some(chat) = self.chats_by_id.get(attempt.chat_id.as_str()).copied() {
                let facts = self.facts(chat)?;
                if let Some(view) = facts.work_view(&attempt) {
                    rows.push((view, facts.summary.updated_at.clone()));
                }
            }
        }
        order(&mut rows);
        let mut agents: Vec<TicketAgentView> = rows.into_iter().map(|(view, _)| view).collect();
        for view in agents.iter_mut().filter(|view| view.sub_agent.is_none()) {
            if let Some(owner) = self.workspace.chat_handed_to_at_work(&view.chat_id)? {
                view.for_this_chat_only = owner.for_this_chat_only;
                (view.agent_id, view.agent_name) =
                    owner.agent.map(|agent| (agent.id, agent.name)).unzip();
            }
            let key = (view.chat_id.clone(), ticket_id.to_owned());
            if let Some(started) = self.started_agents.get(&key) {
                view.started_agent_id = started.clone();
            } else {
                let started = self
                    .workspace
                    .ticket_start_agent(&view.chat_id, ticket_id)?;
                self.started_agents.insert(key, started.clone());
                view.started_agent_id = started;
            }
        }
        Ok(agents)
    }

    /// Every ticket that has agents at work now, with them: what a change of the label
    /// anywhere is read from.
    pub fn all(&mut self) -> Outcome<Vec<(String, Vec<TicketAgentView>)>> {
        in_read_scope(self.workspace, || self.all_in())
    }

    fn all_in(&mut self) -> Outcome<Vec<(String, Vec<TicketAgentView>)>> {
        let mut tickets: BTreeMap<String, String> = BTreeMap::new();
        // A Chat whose main turn ended can still hold a sub-agent's request: its tickets
        // are candidates too, and `agents` leaves out the ones with no one at work.
        let asked = |chat: &Chat| {
            self.live
                .get(&chat.id)
                .is_some_and(|live| !live.interactions.is_empty())
        };
        let mut uncached_chats: Vec<Chat> = Vec::new();
        for chat in self
            .chats
            .iter()
            .filter(|chat| chat.active_turn.is_some() || asked(chat))
        {
            let mut chat_has_uncached_ticket = false;
            for link in &chat.links {
                if link.kind != ChatLinkKind::Ticket || tickets.contains_key(&link.id) {
                    continue;
                }
                if let Some(reference) = self.ticket_references.get(&link.id) {
                    tickets.insert(link.id.clone(), reference.clone());
                } else {
                    chat_has_uncached_ticket = true;
                }
            }
            if chat_has_uncached_ticket {
                uncached_chats.push(chat.clone());
            }
        }
        if !uncached_chats.is_empty() {
            for chat_tickets in self.workspace.chat_list_tickets(&uncached_chats)? {
                for ticket in chat_tickets {
                    self.ticket_references
                        .entry(ticket.id.clone())
                        .or_insert_with(|| ticket.reference.clone());
                    tickets.entry(ticket.id).or_insert(ticket.reference);
                }
            }
        }
        let mut running_writers = BTreeMap::new();
        for (id, reference) in self.workspace.tickets_with_running_writers()? {
            self.ticket_references
                .entry(id.clone())
                .or_insert_with(|| reference.clone());
            running_writers.insert(id.clone(), reference.clone());
            tickets.insert(id, reference);
        }
        let running_linked_sub_agents = self.workspace.tickets_with_running_linked_sub_agents()?;
        let mut has_running_linked = HashSet::with_capacity(running_linked_sub_agents.len());
        for (id, reference) in running_linked_sub_agents {
            self.ticket_references
                .entry(id.clone())
                .or_insert_with(|| reference.clone());
            has_running_linked.insert(id.clone());
            tickets.insert(id, reference);
        }
        self.has_running_linked_sub_agents = Some(has_running_linked);
        for attempt in &self.work {
            if !tickets.contains_key(&attempt.ticket_id)
                && !self.missing_ticket_references.contains(&attempt.ticket_id)
            {
                if let Some(reference) = self.ticket_references.get(&attempt.ticket_id) {
                    tickets.insert(attempt.ticket_id.clone(), reference.clone());
                } else if let Some(reference) =
                    self.workspace.ticket_reference_of(&attempt.ticket_id)?
                {
                    self.ticket_references
                        .insert(attempt.ticket_id.clone(), reference.clone());
                    tickets.insert(attempt.ticket_id.clone(), reference);
                } else {
                    self.missing_ticket_references
                        .insert(attempt.ticket_id.clone());
                }
            }
        }
        let mut writers = if running_writers.is_empty() {
            HashMap::with_capacity(tickets.len())
        } else {
            self.workspace.writing_agents_at_work(&running_writers)?
        };
        for id in tickets.keys() {
            writers.entry(id.clone()).or_default();
        }
        self.writers = writers;
        let mut all = Vec::new();
        for (id, reference) in tickets {
            let agents = self.agents_in(&id, &reference)?;
            if !agents.is_empty() {
                all.push((id, agents));
            }
        }
        Ok(all)
    }
}

/// The label's order: approval first, then the most recently active Chat first, its main
/// agent before its sub-agents, the oldest start first. Each row carries its Chat's latest
/// activity.
pub fn order(rows: &mut [(TicketAgentView, String)]) {
    rows.sort_by(|(a, a_active), (b, b_active)| -> Ordering {
        a.approval
            .is_none()
            .cmp(&b.approval.is_none())
            .then_with(|| a.question.is_none().cmp(&b.question.is_none()))
            .then_with(|| {
                a.work
                    .as_ref()
                    .is_none_or(|work| work.state == TicketWorkState::Working)
                    .cmp(
                        &b.work
                            .as_ref()
                            .is_none_or(|work| work.state == TicketWorkState::Working),
                    )
                    .reverse()
            })
            .then_with(|| b_active.cmp(a_active))
            .then_with(|| a.chat_id.cmp(&b.chat_id))
            .then_with(|| a.sub_agent.is_some().cmp(&b.sub_agent.is_some()))
            .then_with(|| a.started_at.cmp(&b.started_at))
    });
}

/// Only requests the host still holds can be answered.
fn requests<'a>(
    chat: &Chat,
    live: &ChatLive,
    records: impl IntoIterator<Item = &'a ChatItem>,
    tracker: &Tracker,
) -> HashMap<Option<String>, PendingRequests> {
    let mut found = HashMap::<_, PendingRequests>::new();
    for record in records {
        let ChatItem::Interaction(interaction) = record else {
            continue;
        };
        if interaction.state != ChatInteractionState::Pending
            || !live
                .interactions
                .iter()
                .any(|asked| asked.interaction_id == interaction.id)
        {
            continue;
        }
        let summary = items(record, chat, live, None, tracker)
            .into_iter()
            .find_map(|item| match item {
                Item::Request {
                    state: "pending",
                    command,
                    subject,
                    title,
                    ..
                } => Some(command.or(subject).unwrap_or(title)),
                _ => None,
            });
        let owner = match &interaction.owner {
            ChatOwner::Main => None,
            ChatOwner::SubAgent { native_id } => Some(native_id.clone()),
        };
        let pending = found.entry(owner).or_default();
        let slot = match interaction.kind {
            ChatInteractionKind::Approval => &mut pending.approval,
            ChatInteractionKind::Question => &mut pending.question,
            // The Chat displays the exact input and warnings before the decision.
            ChatInteractionKind::ConnectorApproval => continue,
        };
        slot.get_or_insert_with(|| RequestView {
            id: interaction.id.clone(),
            summary: summary.unwrap_or_else(|| interaction.prompt.clone()),
        });
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use ticketd_chat_host::{ApprovalDecision, InteractionKind, LiveInteraction};
    use ticketd_core::{ChatInteraction, ChatTurn, ChatTurnState};

    fn chat() -> Chat {
        Chat {
            id: "c-limiter".to_owned(),
            title: None,
            title_is_custom: false,
            harness: "claude-code".to_owned(),
            execution_folder: "/work/limiter".to_owned(),
            folder_managed: false,
            archived: false,
            trashed: false,
            queue_paused: false,
            codex_account: None,
            effective_settings: None,
            native_session_id: None,
            links: Vec::new(),
            active_turn: Some(ChatTurn {
                model: None,
                harness: String::new(),
                id: "turn".to_owned(),
                position: 0,
                native_turn_id: None,
                state: ChatTurnState::Active,
                detail: None,
                problem: None,
                problem_resets_at: None,
                ending: None,
                origin: None,
                started_at: String::new(),
                ended_at: None,
                branch_point_id: None,
            }),
            seen_through: 0,
            attention_dismissed_through: 0,
            read_through: None,
            marked_unread: false,
            muted: false,
            pinned: false,
            restart_notice: Vec::new(),
            continue_at: None,
            continued_from_chat_id: None,
            continued_from_message_id: None,
            created_at: String::new(),
        }
    }

    fn ask(id: &str, owner: ChatOwner, state: ChatInteractionState) -> ChatItem {
        ChatItem::Interaction(ChatInteraction {
            id: id.to_owned(),
            position: 1,
            turn_id: None,
            owner,
            kind: ChatInteractionKind::Approval,
            native_request_id: None,
            prompt: "npm test -- rate-limit".to_owned(),
            reason: None,
            state,
            response: None,
            tool_id: None,
            asked_at: None,
            resolved_at: None,
        })
    }

    fn live_asking(ids: &[&str]) -> ChatLive {
        let mut live = ChatLive::idle();
        for id in ids {
            live.interactions.push(LiveInteraction {
                interaction_id: (*id).to_owned(),
                kind: InteractionKind::approval(
                    None,
                    None,
                    "npm test -- rate-limit",
                    vec![ApprovalDecision::Allow, ApprovalDecision::Deny],
                ),
            });
        }
        live
    }

    #[test]
    fn a_waiting_request_belongs_to_the_agent_that_asked() {
        let sub = ChatOwner::SubAgent {
            native_id: "sa-tests".to_owned(),
        };
        let records = vec![
            ask("asked-by-sub", sub, ChatInteractionState::Pending),
            ask("answered", ChatOwner::Main, ChatInteractionState::Answered),
        ];
        let live = live_asking(&["asked-by-sub"]);
        let tracker = Tracker::from_items(&records);

        let found = requests(&chat(), &live, &records, &tracker);

        assert_eq!(found.len(), 1);
        assert_eq!(
            found
                .get(&Some("sa-tests".to_owned()))
                .and_then(|asks| asks.approval.as_ref())
                .map(|request| request.summary.as_str()),
            Some("npm test -- rate-limit")
        );
    }

    #[test]
    fn a_request_the_host_no_longer_holds_cannot_be_answered_so_is_not_waiting() {
        let records = vec![ask("gone", ChatOwner::Main, ChatInteractionState::Pending)];
        let tracker = Tracker::from_items(&records);

        assert!(requests(&chat(), &ChatLive::idle(), &records, &tracker).is_empty());
    }

    #[test]
    fn reader_all_batches_writing_agents_and_matches_per_ticket_agents() {
        use ticketd_core::{ChatListFilter, ChatObservation, NewChat};

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let mut host = Workspace::open(&path).unwrap();

        let t1 = host.create_ticket("First ticket").unwrap();
        let t2 = host.create_ticket("Second ticket").unwrap();
        let t3 = host.create_ticket("Third ticket").unwrap();

        let active = host
            .create_chat(
                None,
                NewChat {
                    title: Some("Active chat".into()),
                    harness: "claude-code".into(),
                    execution_folder: "/work/app".into(),
                    folder_managed: false,
                    links: Vec::new(),
                },
            )
            .unwrap();
        let idle = host
            .create_chat(
                None,
                NewChat {
                    title: Some("Idle chat".into()),
                    harness: "claude-code".into(),
                    execution_folder: "/work/app".into(),
                    folder_managed: false,
                    links: Vec::new(),
                },
            )
            .unwrap();

        host.record_chat_observations(
            &active.id,
            vec![
                ChatObservation::TurnStarted {
                    turn_id: "turn-a".into(),
                    native_turn_id: None,
                    origin: None,
                    harness: None,
                    native_session_id: None,
                },
                ChatObservation::SubAgentStarted {
                    native_id: "sa-run".into(),
                    parent: None,
                    tool_id: None,
                    turn_id: Some("turn-a".into()),
                    native_run_id: None,
                    background: true,
                    payload: r#"{"description":"Running sub-agent"}"#.into(),
                },
                ChatObservation::Tool {
                    tool_id: "tool-main".into(),
                    turn_id: Some("turn-a".into()),
                    owner: ChatOwner::Main,
                    name: "Bash".into(),
                    input: String::new(),
                    state: ChatToolState::Running,
                    output: None,
                },
                ChatObservation::Tool {
                    tool_id: "tool-sub".into(),
                    turn_id: Some("turn-a".into()),
                    owner: ChatOwner::SubAgent {
                        native_id: "sa-run".into(),
                    },
                    name: "Bash".into(),
                    input: String::new(),
                    state: ChatToolState::Running,
                    output: None,
                },
            ],
        )
        .unwrap();

        let mut cli_main = Workspace::open(&path).unwrap();
        cli_main
            .act_for_chat_call(&active.id, Some("tool-main"))
            .unwrap();
        cli_main
            .add_activity(&t1.reference, "Main wrote on t1", None)
            .unwrap();
        cli_main
            .add_activity(&t2.reference, "Main wrote on t2", None)
            .unwrap();
        drop(cli_main);

        let mut cli_sub = Workspace::open(&path).unwrap();
        cli_sub
            .act_for_chat_call(&active.id, Some("tool-sub"))
            .unwrap();
        cli_sub
            .add_activity(&t2.reference, "Sub wrote on t2", None)
            .unwrap();
        cli_sub
            .add_activity(&t3.reference, "Sub wrote on t3", None)
            .unwrap();
        drop(cli_sub);

        let mut cli_idle = Workspace::open(&path).unwrap();
        cli_idle.act_for_chat_call(&idle.id, None).unwrap();
        cli_idle
            .add_activity(&t1.reference, "Idle wrote on t1", None)
            .unwrap();
        drop(cli_idle);

        let chats = host.list_chats(ChatListFilter::Active).unwrap();
        let mut active_live = ChatLive::idle();
        active_live.activity = Activity::Working;
        let live = HashMap::from([(active.id.clone(), active_live)]);
        let summarize = |chat: &Chat, chat_live: &ChatLive| {
            Ok(crate::chat_view::summary(
                chat,
                chat_live,
                &Tracker::from_items(&[]),
                &crate::chat_view::Surroundings::default(),
            ))
        };

        let mut batched_reader = Reader::new(&host, &chats, &live, &summarize).unwrap();
        let all = batched_reader.all().unwrap();
        let by_ticket: HashMap<String, Vec<TicketAgentView>> = all.into_iter().collect();

        for ticket in [&t1, &t2, &t3] {
            let mut single_reader = Reader::new(&host, &chats, &live, &summarize).unwrap();
            let expected = single_reader.agents(&ticket.id, &ticket.reference).unwrap();
            assert!(
                !expected.is_empty(),
                "expected working agent on {}",
                ticket.reference
            );
            assert_eq!(
                by_ticket.get(&ticket.id),
                Some(&expected),
                "batched Reader::all must match Reader::agents for {}",
                ticket.reference
            );
        }
    }
}
