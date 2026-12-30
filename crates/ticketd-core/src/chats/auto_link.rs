//! Autonomous Chat and sub-agent linking engine and deterministic observation
//! materialization (format 126).

use std::collections::{BTreeSet, HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, params};

use super::credit::{ChatPlannedWrite, ChatPlannedWriteKind};
use super::sub_agents;
use super::{
    Chat, ChatLink, ChatLinkKind, invalid, log, name, named, owned, record_silent_link_change_seq,
    trim,
};
use crate::Error;

/// Who ran the CLI write or explicit link command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Caller {
    MainAgent,
    SubAgent(String),
    Ambiguous,
}

/// An input event to [`AutoLinkEngine`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AutoLinkEvent {
    AutoWrite {
        kind: ChatLinkKind,
        target_id: String,
        in_plan_batch: bool,
        plan_id: Option<String>,
    },
    ExplicitLink {
        kind: ChatLinkKind,
        target_id: String,
    },
    ExplicitUnlink {
        kind: ChatLinkKind,
        target_id: String,
    },
}

/// Pure in-memory state for a single Chat's autonomous and explicit links.
#[derive(Debug, Default, Clone)]
pub(crate) struct AutoLinkState {
    pub(crate) chat_links: Vec<ChatLink>,
    pub(crate) chat_suppressions: HashSet<(ChatLinkKind, String)>,
    pub(crate) sub_agent_links: Vec<(String, String)>,
    pub(crate) sub_agent_suppressions: HashSet<(String, String)>,
}

/// What a single [`AutoLinkEngine::transition`] changed.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct AutoLinkOutcome {
    pub(crate) chat_link_added: Option<ChatLink>,
    pub(crate) chat_link_removed: Option<ChatLink>,
    pub(crate) sub_agent_link_added: Option<(String, String)>,
    pub(crate) sub_agent_link_removed: Option<(String, String)>,
}

/// Pure domain state-transition rules for autonomous and explicit Chat/sub-agent links.
pub(crate) struct AutoLinkEngine;

impl AutoLinkEngine {
    pub(crate) fn transition(
        state: &mut AutoLinkState,
        caller: &Caller,
        event: AutoLinkEvent,
    ) -> AutoLinkOutcome {
        let mut outcome = AutoLinkOutcome::default();
        match event {
            AutoLinkEvent::AutoWrite {
                kind,
                target_id,
                in_plan_batch,
                plan_id,
            } => match caller {
                Caller::Ambiguous => {}
                Caller::MainAgent => {
                    let candidate = match kind {
                        ChatLinkKind::Plan => Some(ChatLink {
                            kind: ChatLinkKind::Plan,
                            id: target_id,
                        }),
                        ChatLinkKind::Ticket if in_plan_batch => plan_id.map(|pid| ChatLink {
                            kind: ChatLinkKind::Plan,
                            id: pid,
                        }),
                        ChatLinkKind::Ticket => Some(ChatLink {
                            kind: ChatLinkKind::Ticket,
                            id: target_id,
                        }),
                        ChatLinkKind::Document | ChatLinkKind::Project => None,
                    };
                    if let Some(link) = candidate
                        && !state
                            .chat_suppressions
                            .contains(&(link.kind, link.id.clone()))
                        && !state.chat_links.iter().any(|existing| existing == &link)
                    {
                        state.chat_links.push(link.clone());
                        outcome.chat_link_added = Some(link);
                    }
                }
                Caller::SubAgent(native_id) => {
                    if kind == ChatLinkKind::Ticket {
                        let pair = (native_id.clone(), target_id);
                        if !state.sub_agent_suppressions.contains(&pair)
                            && !state
                                .sub_agent_links
                                .iter()
                                .any(|existing| existing == &pair)
                        {
                            state.sub_agent_links.push(pair.clone());
                            outcome.sub_agent_link_added = Some(pair);
                        }
                    }
                }
            },
            AutoLinkEvent::ExplicitLink { kind, target_id } => match caller {
                Caller::MainAgent => {
                    state.chat_suppressions.remove(&(kind, target_id.clone()));
                    let link = ChatLink {
                        kind,
                        id: target_id,
                    };
                    if !state.chat_links.iter().any(|existing| existing == &link) {
                        state.chat_links.push(link.clone());
                        outcome.chat_link_added = Some(link);
                    }
                }
                Caller::SubAgent(native_id) => {
                    if kind == ChatLinkKind::Ticket {
                        let pair = (native_id.clone(), target_id);
                        state.sub_agent_suppressions.remove(&pair);
                        if !state
                            .sub_agent_links
                            .iter()
                            .any(|existing| existing == &pair)
                        {
                            state.sub_agent_links.push(pair.clone());
                            outcome.sub_agent_link_added = Some(pair);
                        }
                    }
                }
                Caller::Ambiguous => {}
            },
            AutoLinkEvent::ExplicitUnlink { kind, target_id } => match caller {
                Caller::MainAgent => {
                    state.chat_suppressions.insert((kind, target_id.clone()));
                    let before = state.chat_links.len();
                    state
                        .chat_links
                        .retain(|existing| !(existing.kind == kind && existing.id == target_id));
                    if state.chat_links.len() != before {
                        outcome.chat_link_removed = Some(ChatLink {
                            kind,
                            id: target_id,
                        });
                    }
                }
                Caller::SubAgent(native_id) => {
                    if kind == ChatLinkKind::Ticket {
                        let pair = (native_id.clone(), target_id);
                        state.sub_agent_suppressions.insert(pair.clone());
                        let before = state.sub_agent_links.len();
                        state.sub_agent_links.retain(|existing| existing != &pair);
                        if state.sub_agent_links.len() != before {
                            outcome.sub_agent_link_removed = Some(pair);
                        }
                    }
                }
                Caller::Ambiguous => {}
            },
        }
        outcome
    }
}

struct Observation {
    seq: i64,
    call_id: Option<String>,
    action: String,
    kind: ChatLinkKind,
    target_id: String,
    target_reference: Option<String>,
    in_plan_batch: bool,
    plan_id: Option<String>,
}

struct LinkWindow {
    owner: Option<String>,
    link_obs: (i64, Option<i64>),
    open: bool,
    writes: Vec<ChatPlannedWrite>,
}

impl LinkWindow {
    fn holds(&self, seq: i64) -> bool {
        let (start, end) = self.link_obs;
        seq > start && end.map_or(self.open, |end| seq <= end)
    }

    fn could_write(&self, action: &str, kind: ChatLinkKind, refs: &[&str]) -> bool {
        self.writes.iter().any(|plan| {
            let kind_matches = match action {
                "explicit_link" => {
                    matches!(
                        plan.kind,
                        ChatPlannedWriteKind::ChatLink | ChatPlannedWriteKind::Other
                    )
                }
                "explicit_unlink" => {
                    matches!(
                        plan.kind,
                        ChatPlannedWriteKind::ChatUnlink | ChatPlannedWriteKind::Other
                    )
                }
                "auto_write:status" => matches!(
                    plan.kind,
                    ChatPlannedWriteKind::Status
                        | ChatPlannedWriteKind::Work
                        | ChatPlannedWriteKind::Other
                ),
                "auto_write:activity" => matches!(
                    plan.kind,
                    ChatPlannedWriteKind::Activity
                        | ChatPlannedWriteKind::Work
                        | ChatPlannedWriteKind::Other
                ),
                "auto_write:ticket_change" => matches!(
                    plan.kind,
                    ChatPlannedWriteKind::TicketChange | ChatPlannedWriteKind::Other
                ),
                "auto_write:evidence" => matches!(
                    plan.kind,
                    ChatPlannedWriteKind::Evidence | ChatPlannedWriteKind::Other
                ),
                "auto_write:plan" => matches!(
                    plan.kind,
                    ChatPlannedWriteKind::Plan | ChatPlannedWriteKind::Other
                ),
                "auto_write" => matches!(
                    (kind, plan.kind),
                    (_, ChatPlannedWriteKind::Other)
                        | (
                            ChatLinkKind::Ticket,
                            ChatPlannedWriteKind::Status
                                | ChatPlannedWriteKind::Activity
                                | ChatPlannedWriteKind::Work
                                | ChatPlannedWriteKind::TicketChange
                                | ChatPlannedWriteKind::Evidence
                        )
                        | (ChatLinkKind::Plan, ChatPlannedWriteKind::Plan)
                ),
                _ => false,
            };
            kind_matches && refs.iter().any(|reference| plan.names(reference))
        })
    }

    fn could_run_cli_link(&self, command: CliLinkCommand<'_>) -> bool {
        self.writes.iter().any(|plan| match command {
            CliLinkCommand::Link { refs } => {
                matches!(
                    plan.kind,
                    ChatPlannedWriteKind::ChatLink | ChatPlannedWriteKind::Other
                ) && (plan.references.is_empty() || refs.iter().any(|r| plan.names(r)))
            }
            CliLinkCommand::Unlink { refs } => {
                matches!(
                    plan.kind,
                    ChatPlannedWriteKind::ChatUnlink | ChatPlannedWriteKind::Other
                ) && (plan.references.is_empty() || refs.iter().any(|r| plan.names(r)))
            }
            CliLinkCommand::Links => {
                matches!(
                    plan.kind,
                    ChatPlannedWriteKind::ChatLinks | ChatPlannedWriteKind::Other
                )
            }
        })
    }
}

/// Which explicit `ticketd chat` link command is requesting caller attribution.
#[derive(Clone, Copy)]
pub(crate) enum CliLinkCommand<'a> {
    Link { refs: &'a [&'a str] },
    Unlink { refs: &'a [&'a str] },
    Links,
}

/// Attribute an explicit `ticketd chat link`, `unlink`, or `links` command via exact
/// `call_id` lookup or currently open shell Step windows.
pub(crate) fn resolve_cli_caller(
    connection: &Connection,
    chat_id: &str,
    call_id: Option<&str>,
    command: CliLinkCommand<'_>,
) -> Result<Caller, Error> {
    let call_id = call_id.map(str::trim).filter(|id| !id.is_empty());
    if let Some(key) = call_id {
        let found: Option<(Option<String>, bool)> = connection
            .query_row(
                "SELECT sub_agent_id, state = 'running' FROM chat_tools
                 WHERE chat_id = ?1 AND (id = ?2 OR substr(id, -length(?2) - 1) = ':' || ?2)
                 ORDER BY position DESC LIMIT 1",
                params![chat_id, key],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        return match found {
            Some((owner, true)) => Ok(caller_from_owner(owner.as_deref())),
            Some((_, false)) => Err(invalid("the calling command has already ended")),
            None => Ok(Caller::Ambiguous),
        };
    }

    let mut statement = connection.prepare(
        "SELECT t.sub_agent_id, w.writes
         FROM chat_step_windows w JOIN chat_tools t ON t.id = w.tool_id
         WHERE w.chat_id = ?1 AND t.state = 'running' AND w.link_obs_end IS NULL",
    )?;
    let open = statement
        .query_map([chat_id], |row| {
            let writes: String = row.get(1)?;
            Ok(LinkWindow {
                owner: row.get(0)?,
                link_obs: (0, None),
                open: true,
                writes: serde_json::from_str(&writes).unwrap_or_default(),
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;

    let sub_agent_active = has_running_sub_agent(connection, chat_id)?;
    let window_refs: Vec<&LinkWindow> = open.iter().collect();
    if window_refs.is_empty() {
        return Ok(caller_from_windows(&window_refs, sub_agent_active, |_| {
            false
        }));
    }
    Ok(caller_from_windows(
        &window_refs,
        sub_agent_active,
        |window| window.could_run_cli_link(command),
    ))
}

fn has_running_sub_agent(connection: &Connection, chat_id: &str) -> Result<bool, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM chat_sub_agent_runs WHERE chat_id = ?1 AND state = 'running' AND terminal_only = 0)",
        )?
        .query_row([chat_id], |row| row.get(0))?)
}

fn running_sub_agents(connection: &Connection, chat_id: &str) -> Result<HashSet<String>, Error> {
    let mut statement = connection.prepare_cached(
        "SELECT DISTINCT a.native_id
         FROM chat_sub_agent_runs r
         JOIN chat_sub_agents a ON a.id = r.sub_agent_id
         WHERE r.chat_id = ?1 AND r.state = 'running' AND r.terminal_only = 0",
    )?;
    let rows = statement
        .query_map([chat_id], |row| row.get::<_, String>(0))?
        .collect::<Result<HashSet<_>, _>>()?;
    Ok(rows)
}

fn has_pending_observations(connection: &Connection, chat_id: &str) -> Result<bool, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM chat_link_observations WHERE chat_id = ?1 AND resolved = 0)",
        )?
        .query_row([chat_id], |row| row.get(0))?)
}

#[derive(Default)]
struct AttributionContext {
    windows: Vec<LinkWindow>,
    steps: HashMap<String, Option<String>>,
    running_sub_agents: HashSet<String>,
}

impl AttributionContext {
    fn load(
        connection: &Connection,
        chat_id: &str,
        observations: &[Observation],
    ) -> Result<Self, Error> {
        let min_seq = observations
            .iter()
            .filter(|obs| obs.call_id.is_none())
            .map(|obs| obs.seq)
            .min();
        let (windows, running_sub_agents) = if let Some(min_seq) = min_seq {
            let mut statement = connection.prepare_cached(
                "SELECT t.sub_agent_id, w.link_obs_start, w.link_obs_end, t.state = 'running', w.writes
                 FROM chat_step_windows w
                 CROSS JOIN chat_tools t ON t.chat_id = w.chat_id AND t.id = w.tool_id
                 WHERE w.chat_id = ?1 AND (w.link_obs_end IS NULL OR w.link_obs_end >= ?2)",
            )?;
            let windows = statement
                .query_map(params![chat_id, min_seq], |row| {
                    let writes: String = row.get(4)?;
                    Ok(LinkWindow {
                        owner: row.get(0)?,
                        link_obs: (row.get(1)?, row.get(2)?),
                        open: row.get(3)?,
                        writes: serde_json::from_str(&writes).unwrap_or_default(),
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?;
            let running_sub_agents = running_sub_agents(connection, chat_id)?;
            (windows, running_sub_agents)
        } else {
            (Vec::new(), HashSet::new())
        };
        let mut pending: HashSet<&str> = observations
            .iter()
            .filter_map(|obs| obs.call_id.as_deref())
            .collect();
        let mut steps = HashMap::new();
        if !pending.is_empty() {
            let lengths: BTreeSet<_> = pending.iter().map(|key| key.len()).collect();
            let longest = lengths.last().copied().unwrap_or(0);
            let mut statement = connection.prepare_cached(
                "SELECT id, sub_agent_id FROM chat_tools WHERE chat_id = ?1 ORDER BY position",
            )?;
            let mut rows = statement.query([chat_id])?;
            while let Some(row) = rows.next()? {
                let id: String = row.get(0)?;
                let owner: Option<String> = row.get(1)?;
                let suffixes = id
                    .rmatch_indices(':')
                    .map(|(colon, _)| &id[colon + 1..])
                    .take_while(|key| key.len() <= longest);
                for key in std::iter::once(id.as_str()).chain(suffixes) {
                    if !lengths.contains(&key.len()) || !pending.remove(key) {
                        continue;
                    }
                    steps.insert(key.to_owned(), owner.clone());
                    if pending.is_empty() {
                        break;
                    }
                }
                if pending.is_empty() {
                    break;
                }
            }
        }
        Ok(Self {
            windows,
            steps,
            running_sub_agents,
        })
    }

    fn by_key(&self, key: &str) -> Option<&Option<String>> {
        self.steps.get(key)
    }
}

enum Attribution {
    Settled(Caller),
    Pending,
}

fn caller_from_owner(owner: Option<&str>) -> Caller {
    match owner {
        Some(native_id) => Caller::SubAgent(native_id.to_owned()),
        None => Caller::MainAgent,
    }
}

fn consensus_owner<'a>(
    mut windows: impl Iterator<Item = &'a LinkWindow>,
) -> Option<Option<&'a str>> {
    let first = windows.next()?;
    windows
        .all(|other| other.owner == first.owner)
        .then_some(first.owner.as_deref())
}

fn caller_from_windows(
    windows: &[&LinkWindow],
    sub_agent_active: bool,
    matches: impl Fn(&LinkWindow) -> bool,
) -> Caller {
    if windows.is_empty() {
        return if sub_agent_active {
            Caller::Ambiguous
        } else {
            Caller::MainAgent
        };
    }
    if let Some(owner) = consensus_owner(windows.iter().copied()) {
        let matched = windows.iter().any(|w| matches(w));
        if !matched && (owner.is_some() || sub_agent_active) {
            return Caller::Ambiguous;
        }
        return caller_from_owner(owner);
    }
    if let Some(owner) = consensus_owner(windows.iter().copied().filter(|w| matches(w))) {
        return caller_from_owner(owner);
    }
    Caller::Ambiguous
}

fn attribute_observation(
    ctx: &AttributionContext,
    obs: &Observation,
    force_settle: bool,
) -> Attribution {
    if let Some(key) = &obs.call_id {
        return match ctx.by_key(key) {
            Some(owner) => Attribution::Settled(caller_from_owner(owner.as_deref())),
            None if force_settle => Attribution::Settled(Caller::Ambiguous),
            None => Attribution::Pending,
        };
    }
    let inside: Vec<&LinkWindow> = ctx
        .windows
        .iter()
        .filter(|window| window.holds(obs.seq))
        .collect();
    let target_id = obs.target_id.as_str();
    let ref_pair: [&str; 2];
    let refs: &[&str] = match (obs.kind, obs.target_reference.as_deref()) {
        (ChatLinkKind::Ticket, Some(reference)) => {
            ref_pair = [target_id, reference];
            &ref_pair
        }
        _ => {
            ref_pair = [target_id, target_id];
            &ref_pair[..1]
        }
    };
    let matches_obs = |window: &LinkWindow| window.could_write(&obs.action, obs.kind, refs);
    let caller = caller_from_windows(&inside, !ctx.running_sub_agents.is_empty(), matches_obs);
    let expected_owner = match &caller {
        Caller::MainAgent => Some(None),
        Caller::SubAgent(native_id) => Some(Some(native_id.as_str())),
        Caller::Ambiguous => None,
    };
    if let Some(expected_owner) = expected_owner {
        // A competing agent's shell Step can commit its CLI write before the host ingests
        // that Step (giving its window a start >= obs.seq). Guard against settling an unkeyed
        // write while another active sub-agent could still supply competing evidence, or once
        // a competing matching window is observed.
        let competing_window = ctx.windows.iter().any(|window| {
            window.owner.as_deref() != expected_owner
                && window.link_obs.1.is_none_or(|end| end >= obs.seq)
                && matches_obs(window)
        });
        if competing_window {
            return Attribution::Settled(Caller::Ambiguous);
        }
        let other_sub_agent_active = ctx
            .running_sub_agents
            .iter()
            .any(|id| Some(id.as_str()) != expected_owner);
        if other_sub_agent_active {
            return if force_settle {
                Attribution::Settled(Caller::Ambiguous)
            } else {
                Attribution::Pending
            };
        }
    }
    Attribution::Settled(caller)
}

fn load_unresolved_observations(
    connection: &Connection,
    chat_id: &str,
) -> Result<Vec<Observation>, Error> {
    let mut statement = connection.prepare_cached(
        "SELECT seq, call_id, action, kind, target_id, target_reference, in_plan_batch, plan_id
         FROM chat_link_observations
         WHERE chat_id = ?1 AND resolved = 0
         ORDER BY seq",
    )?;
    let rows = statement
        .query_map([chat_id], |row| {
            Ok(Observation {
                seq: row.get(0)?,
                call_id: row.get(1)?,
                action: row.get(2)?,
                kind: named(row, 3)?,
                target_id: row.get(4)?,
                target_reference: row.get(5)?,
                in_plan_batch: row.get(6)?,
                plan_id: row.get(7)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

fn load_chat_suppressions(
    connection: &Connection,
    chat_id: &str,
) -> Result<HashSet<(ChatLinkKind, String)>, Error> {
    let mut statement = connection
        .prepare_cached("SELECT kind, target_id FROM chat_link_suppressions WHERE chat_id = ?1")?;
    let rows = statement
        .query_map([chat_id], |row| {
            Ok((named(row, 0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<HashSet<_>, _>>()?;
    Ok(rows)
}

fn load_sub_agent_suppressions(
    connection: &Connection,
    chat_id: &str,
) -> Result<HashSet<(String, String)>, Error> {
    let mut statement = connection.prepare_cached(
        "SELECT sub_agent_id, ticket_id FROM chat_sub_agent_link_suppressions WHERE chat_id = ?1",
    )?;
    let rows = statement
        .query_map([chat_id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<HashSet<_>, _>>()?;
    Ok(rows)
}

/// Emit the appropriate `chat_changes` entry for a sub-agent link mutation.
pub(crate) fn log_sub_agent_change(
    connection: &Connection,
    chat_id: &str,
    native_id: &str,
) -> Result<bool, Error> {
    let record_id = sub_agents::record_id(chat_id, native_id);
    if owned(connection, "chat_sub_agents", chat_id, &record_id)? {
        log(connection, chat_id, "sub_agent", &record_id)?;
        Ok(false)
    } else {
        log(connection, chat_id, "chat", chat_id)?;
        Ok(true)
    }
}

fn target_exists(
    connection: &Connection,
    kind: ChatLinkKind,
    target_id: &str,
) -> Result<bool, Error> {
    let sql = match kind {
        ChatLinkKind::Ticket => "SELECT EXISTS(SELECT 1 FROM tickets WHERE id = ?1)",
        ChatLinkKind::Plan => "SELECT EXISTS(SELECT 1 FROM plans WHERE id = ?1)",
        ChatLinkKind::Document => "SELECT EXISTS(SELECT 1 FROM documents WHERE id = ?1)",
        ChatLinkKind::Project => "SELECT EXISTS(SELECT 1 FROM projects WHERE id = ?1)",
    };
    Ok(connection.query_row(sql, [target_id], |row| row.get(0))?)
}

/// Operation subtype stored in `chat_link_observations.action` so unkeyed writes match
/// planned writes with the same specificity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AutoWriteOp {
    Any,
    Status,
    Activity,
    TicketChange,
    Evidence,
    Plan,
}

impl AutoWriteOp {
    fn action_name(self) -> &'static str {
        match self {
            Self::Any => "auto_write",
            Self::Status => "auto_write:status",
            Self::Activity => "auto_write:activity",
            Self::TicketChange => "auto_write:ticket_change",
            Self::Evidence => "auto_write:evidence",
            Self::Plan => "auto_write:plan",
        }
    }
}

fn observation_to_event(obs: Observation) -> Option<AutoLinkEvent> {
    match obs.action.as_str() {
        "auto_write"
        | "auto_write:status"
        | "auto_write:activity"
        | "auto_write:ticket_change"
        | "auto_write:evidence"
        | "auto_write:plan" => Some(AutoLinkEvent::AutoWrite {
            kind: obs.kind,
            target_id: obs.target_id,
            in_plan_batch: obs.in_plan_batch,
            plan_id: obs.plan_id,
        }),
        "explicit_link" => Some(AutoLinkEvent::ExplicitLink {
            kind: obs.kind,
            target_id: obs.target_id,
        }),
        "explicit_unlink" => Some(AutoLinkEvent::ExplicitUnlink {
            kind: obs.kind,
            target_id: obs.target_id,
        }),
        _ => None,
    }
}

/// Record a qualifying CLI write observation when the connection acts for a Chat, and
/// materialize any unambiguous observations in the same transaction.
///
/// Missing or unknown `chat_id`s are ignored cleanly so a stale `TICKETD_CHAT_ID` never
/// fails a CLI write with a foreign-key error.
pub(crate) fn record_write(
    connection: &Connection,
    kind: ChatLinkKind,
    target_id: &str,
    target_reference: Option<&str>,
    op: AutoWriteOp,
    in_plan_batch: bool,
    plan_id: Option<&str>,
) -> Result<(), Error> {
    let Some((chat_id, call_id)) = super::receipt::writer(connection)? else {
        return Ok(());
    };
    let inserted = connection.execute(
        "INSERT INTO chat_link_observations
             (chat_id, call_id, action, kind, target_id, target_reference, in_plan_batch, plan_id, source, resolved)
         SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'cli', 0
         WHERE EXISTS(SELECT 1 FROM chats WHERE id = ?1)",
        params![
            chat_id,
            call_id,
            op.action_name(),
            name(kind)?,
            target_id,
            target_reference,
            in_plan_batch,
            plan_id,
        ],
    )?;
    if inserted == 0 {
        return Ok(());
    }
    materialize_chat(connection, &chat_id, false)
}

/// Record a qualifying Ticket write observation, looking up the Ticket's reference only when
/// the connection is acting for a Chat.
pub(crate) fn record_ticket_write(
    connection: &Connection,
    ticket_id: &str,
    op: AutoWriteOp,
    in_plan_batch: bool,
    plan_id: Option<&str>,
) -> Result<(), Error> {
    if super::receipt::writer(connection)?.is_none() {
        return Ok(());
    }
    let reference: Option<String> = connection
        .query_row(
            "SELECT reference FROM tickets WHERE id = ?1",
            [ticket_id],
            |row| row.get(0),
        )
        .optional()?;
    record_write(
        connection,
        ChatLinkKind::Ticket,
        ticket_id,
        reference.as_deref(),
        op,
        in_plan_batch,
        plan_id,
    )
}

/// Resolve and durably materialize pending `chat_link_observations` for `chat_id`.
pub(crate) fn materialize_chat(
    connection: &Connection,
    chat_id: &str,
    force_settle: bool,
) -> Result<(), Error> {
    if !has_pending_observations(connection, chat_id)? {
        return Ok(());
    }

    let observations = load_unresolved_observations(connection, chat_id)?;
    if observations.is_empty() {
        return Ok(());
    }

    let chat_links = {
        let mut statement = connection.prepare_cached(
            "SELECT kind, target_id FROM chat_links WHERE chat_id = ?1 ORDER BY rowid",
        )?;
        statement
            .query_map([chat_id], |row| {
                Ok(ChatLink {
                    kind: named(row, 0)?,
                    id: row.get(1)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?
    };
    let chat_suppressions = load_chat_suppressions(connection, chat_id)?;
    let sub_agent_links = {
        let mut statement = connection.prepare_cached(
            "SELECT sub_agent_id, ticket_id FROM chat_sub_agent_links WHERE chat_id = ?1 ORDER BY rowid",
        )?;
        statement
            .query_map([chat_id], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?
    };
    let sub_agent_suppressions = load_sub_agent_suppressions(connection, chat_id)?;

    let mut state = AutoLinkState {
        chat_links,
        chat_suppressions,
        sub_agent_links,
        sub_agent_suppressions,
    };
    let ctx = AttributionContext::load(connection, chat_id, &observations)?;

    let mut resolved_seqs: Vec<i64> = Vec::new();
    let mut outcomes: Vec<AutoLinkOutcome> = Vec::new();
    let mut candidates_by_kind: HashMap<ChatLinkKind, HashSet<String>> = HashMap::new();

    for obs in observations {
        let seq = obs.seq;
        let Attribution::Settled(caller) = attribute_observation(&ctx, &obs, force_settle) else {
            continue;
        };
        if let Some(event) = observation_to_event(obs) {
            let outcome = AutoLinkEngine::transition(&mut state, &caller, event);
            if let Some(link) = &outcome.chat_link_added {
                candidates_by_kind
                    .entry(link.kind)
                    .or_default()
                    .insert(link.id.clone());
            }
            if let Some((_, ticket_id)) = &outcome.sub_agent_link_added {
                candidates_by_kind
                    .entry(ChatLinkKind::Ticket)
                    .or_default()
                    .insert(ticket_id.clone());
            }
            if outcome.chat_link_added.is_some()
                || outcome.chat_link_removed.is_some()
                || outcome.sub_agent_link_added.is_some()
                || outcome.sub_agent_link_removed.is_some()
            {
                outcomes.push(outcome);
            }
        }
        resolved_seqs.push(seq);
    }

    let existing_targets = if candidates_by_kind.is_empty() {
        HashSet::new()
    } else {
        let lookup: HashMap<ChatLinkKind, Vec<String>> = candidates_by_kind
            .into_iter()
            .map(|(kind, ids)| (kind, ids.into_iter().collect()))
            .collect();
        existing_targets_by_kind(connection, &lookup)?
    };

    let mut chat_links_changed = false;
    let mut changed_sub_agents: Vec<String> = Vec::new();

    for outcome in outcomes {
        if let Some(link) = outcome.chat_link_added
            && existing_targets.contains(&(link.kind, link.id.clone()))
        {
            let inserted = connection
                .prepare_cached(
                    "INSERT OR IGNORE INTO chat_links (chat_id, kind, target_id) VALUES (?1, ?2, ?3)",
                )?
                .execute(params![chat_id, name(link.kind)?, link.id])?;
            if inserted > 0 {
                chat_links_changed = true;
            }
        }
        if let Some(link) = outcome.chat_link_removed {
            let deleted = connection
                .prepare_cached(
                    "DELETE FROM chat_links WHERE chat_id = ?1 AND kind = ?2 AND target_id = ?3",
                )?
                .execute(params![chat_id, name(link.kind)?, link.id])?;
            if deleted > 0 {
                chat_links_changed = true;
            }
        }
        if let Some((native_id, ticket_id)) = outcome.sub_agent_link_added
            && existing_targets.contains(&(ChatLinkKind::Ticket, ticket_id.clone()))
        {
            let inserted = connection
                .prepare_cached(
                    "INSERT OR IGNORE INTO chat_sub_agent_links (chat_id, sub_agent_id, ticket_id) VALUES (?1, ?2, ?3)",
                )?
                .execute(params![chat_id, native_id, ticket_id])?;
            if inserted > 0 && !changed_sub_agents.contains(&native_id) {
                changed_sub_agents.push(native_id);
            }
        }
        if let Some((native_id, ticket_id)) = outcome.sub_agent_link_removed {
            let deleted = connection
                .prepare_cached(
                    "DELETE FROM chat_sub_agent_links WHERE chat_id = ?1 AND sub_agent_id = ?2 AND ticket_id = ?3",
                )?
                .execute(params![chat_id, native_id, ticket_id])?;
            if deleted > 0 && !changed_sub_agents.contains(&native_id) {
                changed_sub_agents.push(native_id);
            }
        }
    }

    if !resolved_seqs.is_empty() {
        let seqs_json = serde_json::to_string(&resolved_seqs)?;
        connection
            .prepare_cached(
                "UPDATE chat_link_observations SET resolved = 1
                 WHERE seq IN (SELECT value FROM json_each(?1))",
            )?
            .execute([&seqs_json])?;
    }

    if chat_links_changed {
        let seq = log(connection, chat_id, "chat", chat_id)?;
        record_silent_link_change_seq(connection, chat_id, seq)?;
    }
    let mut logged_fallback_chat = chat_links_changed;
    for native_id in &changed_sub_agents {
        let record_id = sub_agents::record_id(chat_id, native_id);
        if owned(connection, "chat_sub_agents", chat_id, &record_id)? {
            log(connection, chat_id, "sub_agent", &record_id)?;
        } else if !logged_fallback_chat {
            log(connection, chat_id, "chat", chat_id)?;
            logged_fallback_chat = true;
        }
    }
    if logged_fallback_chat || !changed_sub_agents.is_empty() {
        trim(connection, chat_id)?;
    }
    Ok(())
}

fn resolve_state_in_memory(
    connection: &Connection,
    chat_id: &str,
    state: &mut AutoLinkState,
) -> Result<bool, Error> {
    if !has_pending_observations(connection, chat_id)? {
        return Ok(false);
    }
    let observations = load_unresolved_observations(connection, chat_id)?;
    if observations.is_empty() {
        return Ok(false);
    }
    let ctx = AttributionContext::load(connection, chat_id, &observations)?;
    for obs in observations {
        let caller = match attribute_observation(&ctx, &obs, true) {
            Attribution::Settled(caller) => caller,
            Attribution::Pending => Caller::Ambiguous,
        };
        if let Some(event) = observation_to_event(obs) {
            let outcome = AutoLinkEngine::transition(state, &caller, event);
            if let Some(added) = &outcome.chat_link_added
                && !target_exists(connection, added.kind, &added.id)?
            {
                state.chat_links.retain(|existing| existing != added);
            }
            if let Some((native_id, ticket_id)) = &outcome.sub_agent_link_added
                && !target_exists(connection, ChatLinkKind::Ticket, ticket_id)?
            {
                state
                    .sub_agent_links
                    .retain(|(agent, ticket)| !(agent == native_id && ticket == ticket_id));
            }
        }
    }
    Ok(true)
}

/// Overlay any unresolved observations onto `links` in memory without writing to SQLite.
/// Used by `&self` read methods so reads stay consistent with writes even if the desktop
/// was closed during a CLI write.
pub(crate) fn resolve_chat_links_in_memory(
    connection: &Connection,
    chat_id: &str,
    links: &mut Vec<ChatLink>,
) -> Result<(), Error> {
    if !has_pending_observations(connection, chat_id)? {
        return Ok(());
    }
    let mut state = AutoLinkState {
        chat_links: std::mem::take(links),
        chat_suppressions: load_chat_suppressions(connection, chat_id)?,
        sub_agent_links: Vec::new(),
        sub_agent_suppressions: HashSet::new(),
    };
    resolve_state_in_memory(connection, chat_id, &mut state)?;
    *links = state.chat_links;
    Ok(())
}

/// Overlay any unresolved observations onto a Chat's `(sub_agent_id, ticket_id)` links in
/// memory without writing to SQLite.
pub(crate) fn resolve_sub_agent_links_in_memory(
    connection: &Connection,
    chat_id: &str,
    links: &mut Vec<(String, String)>,
) -> Result<(), Error> {
    if !has_pending_observations(connection, chat_id)? {
        return Ok(());
    }
    let mut state = AutoLinkState {
        chat_links: Vec::new(),
        chat_suppressions: HashSet::new(),
        sub_agent_links: std::mem::take(links),
        sub_agent_suppressions: load_sub_agent_suppressions(connection, chat_id)?,
    };
    resolve_state_in_memory(connection, chat_id, &mut state)?;
    *links = state.sub_agent_links;
    Ok(())
}

fn existing_targets_by_kind(
    connection: &Connection,
    candidates: &HashMap<ChatLinkKind, Vec<String>>,
) -> Result<HashSet<(ChatLinkKind, String)>, Error> {
    let mut existing = HashSet::new();
    for (kind, ids) in candidates {
        if ids.is_empty() {
            continue;
        }
        let sql = match kind {
            ChatLinkKind::Ticket => {
                "SELECT id FROM tickets WHERE id IN (SELECT value FROM json_each(?1))"
            }
            ChatLinkKind::Plan => {
                "SELECT id FROM plans WHERE id IN (SELECT value FROM json_each(?1))"
            }
            ChatLinkKind::Document => {
                "SELECT id FROM documents WHERE id IN (SELECT value FROM json_each(?1))"
            }
            ChatLinkKind::Project => {
                "SELECT id FROM projects WHERE id IN (SELECT value FROM json_each(?1))"
            }
        };
        let ids_json = serde_json::to_string(ids)?;
        let mut statement = connection.prepare_cached(sql)?;
        for found in statement.query_map([&ids_json], |row| row.get::<_, String>(0))? {
            existing.insert((*kind, found?));
        }
    }
    Ok(existing)
}

struct BatchedPendingObservations {
    pending_json: String,
    observations_by_chat: HashMap<String, Vec<Observation>>,
    contexts_by_chat: HashMap<String, AttributionContext>,
}

impl BatchedPendingObservations {
    fn load(connection: &Connection, chat_ids: &[&str]) -> Result<Option<Self>, Error> {
        if chat_ids.is_empty() {
            return Ok(None);
        }
        let ids = serde_json::to_string(chat_ids)?;
        let mut statement = connection.prepare_cached(
            "SELECT DISTINCT chat_id FROM chat_link_observations
             WHERE resolved = 0 AND chat_id IN (SELECT value FROM json_each(?1))",
        )?;
        let pending: Vec<String> = statement
            .query_map([&ids], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        if pending.is_empty() {
            return Ok(None);
        }
        let pending_json = serde_json::to_string(&pending)?;

        let mut observations_by_chat: HashMap<String, Vec<Observation>> = HashMap::new();
        {
            let mut statement = connection.prepare_cached(
                "SELECT chat_id, seq, call_id, action, kind, target_id, target_reference, in_plan_batch, plan_id
                 FROM chat_link_observations
                 WHERE resolved = 0 AND chat_id IN (SELECT value FROM json_each(?1))
                 ORDER BY chat_id, seq",
            )?;
            for row in statement.query_map([&pending_json], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    Observation {
                        seq: row.get(1)?,
                        call_id: row.get(2)?,
                        action: row.get(3)?,
                        kind: named(row, 4)?,
                        target_id: row.get(5)?,
                        target_reference: row.get(6)?,
                        in_plan_batch: row.get(7)?,
                        plan_id: row.get(8)?,
                    },
                ))
            })? {
                let (chat_id, obs) = row?;
                observations_by_chat.entry(chat_id).or_default().push(obs);
            }
        }

        let mut windows_by_chat: HashMap<String, Vec<LinkWindow>> = HashMap::new();
        let mut running_sub_agents_by_chat: HashMap<String, HashSet<String>> = HashMap::new();
        let mut steps_by_chat: HashMap<String, HashMap<String, Option<String>>> = HashMap::new();
        {
            let mut needed_keys_by_chat: HashMap<&str, HashSet<&str>> = HashMap::new();
            let mut min_seq_by_chat: HashMap<&str, i64> = HashMap::new();
            for (chat_id, observations) in &observations_by_chat {
                for obs in observations {
                    if let Some(key) = obs.call_id.as_deref() {
                        needed_keys_by_chat
                            .entry(chat_id.as_str())
                            .or_default()
                            .insert(key);
                    } else {
                        min_seq_by_chat
                            .entry(chat_id.as_str())
                            .and_modify(|min| *min = (*min).min(obs.seq))
                            .or_insert(obs.seq);
                    }
                }
            }

            if !min_seq_by_chat.is_empty() {
                let global_min = min_seq_by_chat.values().copied().min().unwrap_or(0);
                let unkeyed_ids: Vec<&str> = min_seq_by_chat.keys().copied().collect();
                let unkeyed_json = serde_json::to_string(&unkeyed_ids)?;
                {
                    let mut statement = connection.prepare_cached(
                        "SELECT w.chat_id, t.sub_agent_id, w.link_obs_start, w.link_obs_end, t.state = 'running', w.writes
                         FROM chat_step_windows w
                         CROSS JOIN chat_tools t ON t.chat_id = w.chat_id AND t.id = w.tool_id
                         WHERE w.chat_id IN (SELECT value FROM json_each(?1))
                           AND (w.link_obs_end IS NULL OR w.link_obs_end >= ?2)",
                    )?;
                    for row in statement.query_map(params![&unkeyed_json, global_min], |row| {
                        let writes: String = row.get(5)?;
                        Ok((
                            row.get::<_, String>(0)?,
                            LinkWindow {
                                owner: row.get(1)?,
                                link_obs: (row.get(2)?, row.get(3)?),
                                open: row.get(4)?,
                                writes: serde_json::from_str(&writes).unwrap_or_default(),
                            },
                        ))
                    })? {
                        let (chat_id, window) = row?;
                        if let Some(&min_seq) = min_seq_by_chat.get(chat_id.as_str())
                            && window.link_obs.1.is_none_or(|end| end >= min_seq)
                        {
                            windows_by_chat.entry(chat_id).or_default().push(window);
                        }
                    }
                }
                {
                    let mut statement = connection.prepare_cached(
                        "SELECT DISTINCT r.chat_id, a.native_id
                         FROM chat_sub_agent_runs r
                         JOIN chat_sub_agents a ON a.id = r.sub_agent_id
                         WHERE r.state = 'running' AND r.terminal_only = 0
                           AND r.chat_id IN (SELECT value FROM json_each(?1))",
                    )?;
                    for row in statement.query_map([&unkeyed_json], |row| {
                        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                    })? {
                        let (chat_id, native_id) = row?;
                        running_sub_agents_by_chat
                            .entry(chat_id)
                            .or_default()
                            .insert(native_id);
                    }
                }
            }

            if !needed_keys_by_chat.is_empty() {
                let keyed_ids: Vec<&str> = needed_keys_by_chat.keys().copied().collect();
                let keyed_json = serde_json::to_string(&keyed_ids)?;
                let lengths_by_chat: HashMap<&str, (BTreeSet<usize>, usize)> = needed_keys_by_chat
                    .iter()
                    .map(|(chat_id, keys)| {
                        let lengths: BTreeSet<usize> = keys.iter().map(|key| key.len()).collect();
                        let longest = lengths.last().copied().unwrap_or(0);
                        (*chat_id, (lengths, longest))
                    })
                    .collect();
                let mut statement = connection.prepare_cached(
                    "SELECT chat_id, id, sub_agent_id FROM chat_tools
                     WHERE chat_id IN (SELECT value FROM json_each(?1))
                     ORDER BY chat_id, position",
                )?;
                let mut rows = statement.query([&keyed_json])?;
                while let Some(row) = rows.next()? {
                    let chat_id: String = row.get(0)?;
                    let Some(pending_keys) = needed_keys_by_chat.get_mut(chat_id.as_str()) else {
                        continue;
                    };
                    if pending_keys.is_empty() {
                        continue;
                    }
                    let Some((lengths, longest)) = lengths_by_chat.get(chat_id.as_str()) else {
                        continue;
                    };
                    let id: String = row.get(1)?;
                    let owner: Option<String> = row.get(2)?;
                    let suffixes = id
                        .rmatch_indices(':')
                        .map(|(colon, _)| &id[colon + 1..])
                        .take_while(|key| key.len() <= *longest);
                    for key in std::iter::once(id.as_str()).chain(suffixes) {
                        if !lengths.contains(&key.len()) || !pending_keys.remove(key) {
                            continue;
                        }
                        steps_by_chat
                            .entry(chat_id.clone())
                            .or_default()
                            .insert(key.to_owned(), owner.clone());
                        if pending_keys.is_empty() {
                            break;
                        }
                    }
                }
            }
        }

        let mut contexts_by_chat = HashMap::with_capacity(pending.len());
        for chat_id in pending {
            let windows = windows_by_chat.remove(&chat_id).unwrap_or_default();
            let steps = steps_by_chat.remove(&chat_id).unwrap_or_default();
            let running_sub_agents = running_sub_agents_by_chat
                .remove(&chat_id)
                .unwrap_or_default();
            contexts_by_chat.insert(
                chat_id,
                AttributionContext {
                    windows,
                    steps,
                    running_sub_agents,
                },
            );
        }

        Ok(Some(Self {
            pending_json,
            observations_by_chat,
            contexts_by_chat,
        }))
    }
}

/// Overlay unresolved observations onto a batch of Chats for `chat_summaries` without
/// executing any SQLite writes, keeping query count fixed regardless of Chat count.
pub(crate) fn resolve_summaries_links_in_memory(
    connection: &Connection,
    chats: &mut [Chat],
) -> Result<(), Error> {
    if chats.is_empty() {
        return Ok(());
    }
    let chat_ids: Vec<&str> = chats.iter().map(|chat| chat.id.as_str()).collect();
    let Some(mut batch) = BatchedPendingObservations::load(connection, &chat_ids)? else {
        return Ok(());
    };

    let mut suppressions_by_chat: HashMap<String, HashSet<(ChatLinkKind, String)>> = HashMap::new();
    {
        let mut statement = connection.prepare_cached(
            "SELECT chat_id, kind, target_id FROM chat_link_suppressions
             WHERE chat_id IN (SELECT value FROM json_each(?1))",
        )?;
        for row in statement.query_map([&batch.pending_json], |row| {
            Ok((
                row.get::<_, String>(0)?,
                named(row, 1)?,
                row.get::<_, String>(2)?,
            ))
        })? {
            let (chat_id, kind, target_id) = row?;
            suppressions_by_chat
                .entry(chat_id)
                .or_default()
                .insert((kind, target_id));
        }
    }

    let mut added_by_chat: Vec<(usize, Vec<ChatLink>)> = Vec::new();
    let mut candidates_by_kind: HashMap<ChatLinkKind, HashSet<String>> = HashMap::new();

    for (index, chat) in chats.iter_mut().enumerate() {
        let Some(observations) = batch.observations_by_chat.remove(&chat.id) else {
            continue;
        };
        let mut state = AutoLinkState {
            chat_links: std::mem::take(&mut chat.links),
            chat_suppressions: suppressions_by_chat.remove(&chat.id).unwrap_or_default(),
            sub_agent_links: Vec::new(),
            sub_agent_suppressions: HashSet::new(),
        };
        let ctx = batch.contexts_by_chat.remove(&chat.id).unwrap_or_default();
        let mut added = Vec::new();
        for obs in observations {
            let caller = match attribute_observation(&ctx, &obs, true) {
                Attribution::Settled(caller) => caller,
                Attribution::Pending => Caller::Ambiguous,
            };
            if let Some(event) = observation_to_event(obs) {
                let outcome = AutoLinkEngine::transition(&mut state, &caller, event);
                if let Some(link) = outcome.chat_link_added {
                    candidates_by_kind
                        .entry(link.kind)
                        .or_default()
                        .insert(link.id.clone());
                    added.push(link);
                }
            }
        }
        chat.links = state.chat_links;
        if !added.is_empty() {
            added_by_chat.push((index, added));
        }
    }

    if !added_by_chat.is_empty() {
        let lookup: HashMap<ChatLinkKind, Vec<String>> = candidates_by_kind
            .into_iter()
            .map(|(k, v)| (k, v.into_iter().collect()))
            .collect();
        let existing = existing_targets_by_kind(connection, &lookup)?;
        for (index, added) in added_by_chat {
            let missing: Vec<ChatLink> = added
                .into_iter()
                .filter(|link| !existing.contains(&(link.kind, link.id.clone())))
                .collect();
            if !missing.is_empty() {
                chats[index].links.retain(|link| !missing.contains(link));
            }
        }
    }
    Ok(())
}

/// Overlay unresolved observations onto a batch of Chats' `(sub_agent_id, ticket_id)`
/// links in memory without executing any SQLite writes, keeping query count fixed
/// regardless of Chat count.
pub(crate) fn resolve_sub_agent_links_in_memory_batch(
    connection: &Connection,
    chat_ids: &[&str],
    by_chat: &mut HashMap<String, Vec<(String, String)>>,
) -> Result<(), Error> {
    let Some(mut batch) = BatchedPendingObservations::load(connection, chat_ids)? else {
        return Ok(());
    };

    let mut suppressions_by_chat: HashMap<String, HashSet<(String, String)>> = HashMap::new();
    {
        let mut statement = connection.prepare_cached(
            "SELECT chat_id, sub_agent_id, ticket_id FROM chat_sub_agent_link_suppressions
             WHERE chat_id IN (SELECT value FROM json_each(?1))",
        )?;
        for row in statement.query_map([&batch.pending_json], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })? {
            let (chat_id, sub_agent_id, ticket_id) = row?;
            suppressions_by_chat
                .entry(chat_id)
                .or_default()
                .insert((sub_agent_id, ticket_id));
        }
    }

    let mut added_by_chat: Vec<(String, Vec<(String, String)>)> = Vec::new();
    let mut candidate_tickets: HashSet<String> = HashSet::new();

    for (chat_id, observations) in batch.observations_by_chat {
        let mut state = AutoLinkState {
            chat_links: Vec::new(),
            chat_suppressions: HashSet::new(),
            sub_agent_links: by_chat.remove(&chat_id).unwrap_or_default(),
            sub_agent_suppressions: suppressions_by_chat.remove(&chat_id).unwrap_or_default(),
        };
        let ctx = batch.contexts_by_chat.remove(&chat_id).unwrap_or_default();
        let mut added = Vec::new();
        for obs in observations {
            let caller = match attribute_observation(&ctx, &obs, true) {
                Attribution::Settled(caller) => caller,
                Attribution::Pending => Caller::Ambiguous,
            };
            if let Some(event) = observation_to_event(obs) {
                let outcome = AutoLinkEngine::transition(&mut state, &caller, event);
                if let Some(pair) = outcome.sub_agent_link_added {
                    candidate_tickets.insert(pair.1.clone());
                    added.push(pair);
                }
            }
        }
        if !state.sub_agent_links.is_empty() {
            by_chat.insert(chat_id.clone(), state.sub_agent_links);
        }
        if !added.is_empty() {
            added_by_chat.push((chat_id, added));
        }
    }

    if !added_by_chat.is_empty() {
        let mut lookup = HashMap::new();
        lookup.insert(
            ChatLinkKind::Ticket,
            candidate_tickets.into_iter().collect::<Vec<_>>(),
        );
        let existing = existing_targets_by_kind(connection, &lookup)?;
        for (chat_id, added) in added_by_chat {
            let missing: HashSet<(String, String)> = added
                .into_iter()
                .filter(|(_, ticket_id)| {
                    !existing.contains(&(ChatLinkKind::Ticket, ticket_id.clone()))
                })
                .collect();
            if !missing.is_empty()
                && let Some(pairs) = by_chat.get_mut(&chat_id)
            {
                pairs.retain(|pair| !missing.contains(pair));
            }
        }
    }
    Ok(())
}

/// Record or clear a Chat link suppression in `chat_link_suppressions`.
pub(crate) fn set_chat_suppression(
    connection: &Connection,
    chat_id: &str,
    link: &ChatLink,
    suppressed: bool,
) -> Result<(), Error> {
    let kind = name(link.kind)?;
    if suppressed {
        connection.execute(
            "INSERT OR IGNORE INTO chat_link_suppressions (chat_id, kind, target_id) VALUES (?1, ?2, ?3)",
            params![chat_id, kind, link.id],
        )?;
    } else {
        connection.execute(
            "DELETE FROM chat_link_suppressions WHERE chat_id = ?1 AND kind = ?2 AND target_id = ?3",
            params![chat_id, kind, link.id],
        )?;
    }
    Ok(())
}

/// Record or clear a sub-agent Ticket link suppression in `chat_sub_agent_link_suppressions`.
pub(crate) fn set_sub_agent_suppression(
    connection: &Connection,
    chat_id: &str,
    sub_agent_id: &str,
    ticket_id: &str,
    suppressed: bool,
) -> Result<(), Error> {
    if suppressed {
        connection.execute(
            "INSERT OR IGNORE INTO chat_sub_agent_link_suppressions (chat_id, sub_agent_id, ticket_id) VALUES (?1, ?2, ?3)",
            params![chat_id, sub_agent_id, ticket_id],
        )?;
    } else {
        connection.execute(
            "DELETE FROM chat_sub_agent_link_suppressions WHERE chat_id = ?1 AND sub_agent_id = ?2 AND ticket_id = ?3",
            params![chat_id, sub_agent_id, ticket_id],
        )?;
    }
    Ok(())
}

/// Materialize after a `close_window` update by finding the window's Chat.
pub(crate) fn materialize_window(connection: &Connection, tool_id: &str) -> Result<(), Error> {
    let chat_id: Option<String> = connection
        .query_row(
            "SELECT chat_id FROM chat_step_windows WHERE tool_id = ?1",
            [tool_id],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(chat_id) = chat_id {
        materialize_chat(connection, &chat_id, false)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(kind: ChatLinkKind, id: &str) -> ChatLink {
        ChatLink {
            kind,
            id: id.into(),
        }
    }

    #[test]
    fn pure_auto_write_rules_respect_caller_plan_batch_and_suppressions() {
        let mut state = AutoLinkState::default();

        // Ambiguous caller is always a no-op.
        let outcome = AutoLinkEngine::transition(
            &mut state,
            &Caller::Ambiguous,
            AutoLinkEvent::AutoWrite {
                kind: ChatLinkKind::Ticket,
                target_id: "t-1".into(),
                in_plan_batch: false,
                plan_id: None,
            },
        );
        assert_eq!(outcome, AutoLinkOutcome::default());
        assert!(state.chat_links.is_empty());
        assert!(state.sub_agent_links.is_empty());

        // MainAgent: Document and Project writes are no-ops.
        for kind in [ChatLinkKind::Document, ChatLinkKind::Project] {
            let outcome = AutoLinkEngine::transition(
                &mut state,
                &Caller::MainAgent,
                AutoLinkEvent::AutoWrite {
                    kind,
                    target_id: "x-1".into(),
                    in_plan_batch: false,
                    plan_id: None,
                },
            );
            assert_eq!(outcome, AutoLinkOutcome::default());
        }
        assert!(state.chat_links.is_empty());

        // MainAgent: Ticket in Plan batch links Plan only, not the member Ticket.
        let outcome = AutoLinkEngine::transition(
            &mut state,
            &Caller::MainAgent,
            AutoLinkEvent::AutoWrite {
                kind: ChatLinkKind::Ticket,
                target_id: "t-member".into(),
                in_plan_batch: true,
                plan_id: Some("plan-1".into()),
            },
        );
        assert_eq!(
            outcome.chat_link_added,
            Some(link(ChatLinkKind::Plan, "plan-1"))
        );
        assert_eq!(state.chat_links, vec![link(ChatLinkKind::Plan, "plan-1")]);

        // MainAgent: standalone Ticket links Ticket.
        let outcome = AutoLinkEngine::transition(
            &mut state,
            &Caller::MainAgent,
            AutoLinkEvent::AutoWrite {
                kind: ChatLinkKind::Ticket,
                target_id: "t-solo".into(),
                in_plan_batch: false,
                plan_id: None,
            },
        );
        assert_eq!(
            outcome.chat_link_added,
            Some(link(ChatLinkKind::Ticket, "t-solo"))
        );
        assert_eq!(
            state.chat_links,
            vec![
                link(ChatLinkKind::Plan, "plan-1"),
                link(ChatLinkKind::Ticket, "t-solo"),
            ]
        );

        // Unlink suppresses future auto-relinking until manually re-linked.
        let outcome = AutoLinkEngine::transition(
            &mut state,
            &Caller::MainAgent,
            AutoLinkEvent::ExplicitUnlink {
                kind: ChatLinkKind::Ticket,
                target_id: "t-solo".into(),
            },
        );
        assert_eq!(
            outcome.chat_link_removed,
            Some(link(ChatLinkKind::Ticket, "t-solo"))
        );
        let outcome = AutoLinkEngine::transition(
            &mut state,
            &Caller::MainAgent,
            AutoLinkEvent::AutoWrite {
                kind: ChatLinkKind::Ticket,
                target_id: "t-solo".into(),
                in_plan_batch: false,
                plan_id: None,
            },
        );
        assert_eq!(outcome, AutoLinkOutcome::default());

        // Manual re-link clears suppression.
        let outcome = AutoLinkEngine::transition(
            &mut state,
            &Caller::MainAgent,
            AutoLinkEvent::ExplicitLink {
                kind: ChatLinkKind::Ticket,
                target_id: "t-solo".into(),
            },
        );
        assert_eq!(
            outcome.chat_link_added,
            Some(link(ChatLinkKind::Ticket, "t-solo"))
        );
        assert!(
            !state
                .chat_suppressions
                .contains(&(ChatLinkKind::Ticket, "t-solo".into()))
        );

        // SubAgent: Ticket (even with in_plan_batch = true) links to sub_agent_links only.
        let outcome = AutoLinkEngine::transition(
            &mut state,
            &Caller::SubAgent("sa-1".into()),
            AutoLinkEvent::AutoWrite {
                kind: ChatLinkKind::Ticket,
                target_id: "t-member".into(),
                in_plan_batch: true,
                plan_id: Some("plan-1".into()),
            },
        );
        assert_eq!(
            outcome.sub_agent_link_added,
            Some(("sa-1".into(), "t-member".into()))
        );
        assert!(
            !state
                .chat_links
                .iter()
                .any(|l| l.kind == ChatLinkKind::Ticket && l.id == "t-member")
        );

        // SubAgent: non-Ticket write is a no-op.
        let outcome = AutoLinkEngine::transition(
            &mut state,
            &Caller::SubAgent("sa-1".into()),
            AutoLinkEvent::AutoWrite {
                kind: ChatLinkKind::Plan,
                target_id: "plan-2".into(),
                in_plan_batch: false,
                plan_id: None,
            },
        );
        assert_eq!(outcome, AutoLinkOutcome::default());
    }
}
