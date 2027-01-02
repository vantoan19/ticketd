//! Agents at steps: whether one starts and why not, what it is told, what its result
//! does. A start is a run of the Automation engine that belongs to a step, so line,
//! limit, Stop, takeover and recovery are the engine's.

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::automation_advance::{AgentStart, RunAction, StartedBy};
use crate::automation_agents::{AutomationAgent, AutomationAgentTools};
use crate::automation_endings::{Cause, end};
use crate::automation_run_machine::{RunEnd, StepOutcome};
use crate::automation_runs::{DISMISSED, NOW};
use crate::automations::{AutomationDefinition, Step, StepAction};
use crate::chats::{ChatLink, ChatLinkKind, NewChat, create_chat_in};
use crate::harnesses::{HARNESS_DESCRIPTORS, UnattendedSupport, find_descriptor};
use crate::ticket_change::{Mode, edit};
use crate::workflows::{OutcomeWay, TicketPlace, WorkflowWay, ticket_visit, ways_at};
use crate::{
    ChangeBaseline, DecisionKind, Error, EvidenceInput, StepAccess, StepWho, Ticket, TicketPatch,
    Workspace, read_ticket, write_scope,
};
use crate::{LatestUpdate, Project, TicketWithUpdate, TicketWorkAction};

use super::check;
use super::computers;
use super::folder::{Preparation, Prepared, project_folder};
use super::start::{self, UNDO_SECONDS};
use super::waiting;

/// The one step a run of a Workflow step has.
pub(super) const WORK: &str = "work";
/// An Agent that edits gets these where it has the usual limits of any Agent.
const EDIT_TURNS: (u32, u32) = (40, 200);
const EDIT_MINUTES: (u32, u32) = (20, 60);

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// What goes on at the step of a ticket, here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StepState {
    pub reference: String,
    // One stay of the ticket at the step. A start names it.
    pub visit: String,
    // The ID of the step's Agent, or of the one chosen for this start.
    pub agent: Option<String>,
    // The latest run of this visit, to stop it.
    pub run: Option<String>,
    // The Chat of this ticket and step, while there is one.
    pub chat_id: Option<String>,
    // The step may not change files, and this Project has no Git: nothing is compared.
    #[cfg_attr(feature = "desktop-bindings", ts(optional, as = "Option<bool>"))]
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub unchecked: bool,
    pub standing: Standing,
    // The step is a check by another Agent.
    pub check: bool,
    // Agents that can't check this ticket, having done work on it.
    pub own_work: Vec<String>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Standing {
    // Nothing to say: a step of yours, or one that is over.
    Open,
    Working {
        since: String,
        // The person wrote in its Chat, or started the Chat themselves.
        driven: bool,
    },
    // It starts as soon as this is over.
    InLine {
        behind: Behind,
        // By name: the Chats that hold the ticket's folder, or the Agents at work.
        #[cfg_attr(feature = "desktop-bindings", ts(optional, as = "Option<Vec<String>>"))]
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        holders: Vec<String>,
    },
    // Another computer says that its Agent works on it.
    WorkingElsewhere {
        computer: String,
        // When it last said so.
        since: String,
        // Nothing since for longer than the Agent may work: the person may start it here.
        #[cfg_attr(feature = "desktop-bindings", ts(optional, as = "Option<bool>"))]
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        no_news: bool,
    },
    // It won't start by itself. What helps is the app's to offer.
    Waits {
        reason: Reason,
    },
    // It ended without a result.
    Stopped {
        text: String,
        #[cfg_attr(feature = "desktop-bindings", ts(optional))]
        #[serde(skip_serializing_if = "Option::is_none")]
        reason: Option<Reason>,
    },
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Behind {
    // The five seconds in which Undo still keeps it from starting.
    Undo,
    // Two Agents work at once, and both places are taken.
    Places,
    // Open blockers.
    Blockers,
    // Another Agent works on this ticket, in a run or a Chat.
    AgentAtWork,
    // Something else holds the ticket's folder.
    Folder,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Reason {
    // The person starts it.
    YouStart,
    // The person stopped it while it worked.
    YouStopped,
    FolderMissing,
    WorkMissing {
        ticket: String,
        #[cfg_attr(feature = "desktop-bindings", ts(optional))]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        computer: Option<String>,
    },
    WorkClashes {
        tickets: Vec<String>,
    },
    // The step's Agent is deleted.
    AgentGone,
    // The step's Agent did the work it would check.
    OwnWork,
    // A newer version was linked since the check.
    Outdated,
    // The Agent's app isn't set up on this computer.
    AppMissing {
        app: String,
    },
    // It starts by itself, but not on this computer.
    OffHere,
    // Moved on two computers: the person chooses which move counts.
    MovedTwice,
    // Three starts at this step without the person in between.
    TooOften,
    // An Agent made the ticket, and what that Agent made waits.
    MadeByAgent,
    // The ticket is in the Trash.
    Trashed,
    ProjectArchived,
    // The Chats that hold the ticket's folder, by name.
    FolderHeld {
        chats: Vec<String>,
    },
    // A step of nobody: these blockers are Canceled or Duplicate, so they won't be Done.
    BlockerEnded {
        tickets: Vec<String>,
    },
    // A step of nobody, with nothing left to wait for.
    NothingBlocks,
    // A step of nobody that has no single outcome leading on.
    NoWayOn,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// The person's Start of the Agent at a ticket's step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StartStep {
    pub reference: String,
    // The visit the person saw. Refused once the ticket has moved on.
    pub visit: String,
    // Another Agent for this one time, instead of the step's.
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default)]
    pub agent: Option<String>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StepStarted {
    // The Agent works in its own Chat. `chat_id` is the Chat of an earlier start;
    // a first one appears in `StepState` when its turn comes.
    Runs {
        run: String,
        #[cfg_attr(feature = "desktop-bindings", ts(optional))]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        chat_id: Option<String>,
    },
    // An app that cannot work alone: the person drives a Chat with this Agent.
    YoursToDrive {
        agent: String,
        #[cfg_attr(feature = "desktop-bindings", ts(optional))]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        chat_id: Option<String>,
    },
}

/// What the Chat of a step that the person drives starts with.
#[derive(Debug, Clone)]
pub struct DrivenStep {
    pub folder: String,
    /// The ticket's own worktree, when the Chat works in one.
    pub worktree: Option<Uuid>,
    pub message: String,
    /// The permission mode of the app that the step's access names.
    pub mode: Option<&'static str>,
    access: StepAccess,
    head: Option<String>,
    baseline: Option<String>,
}

/// The modes of Antigravity, the one app a person drives at a step.
fn driven_mode(access: StepAccess, harness: &str) -> Option<&'static str> {
    (harness == "antigravity").then_some(match access {
        StepAccess::Read => "plan",
        StepAccess::Check => "default",
        StepAccess::Edit => "accept-edits",
    })
}

/// What one read of many tickets learns once.
struct Seen<'a> {
    projects: Vec<Project>,
    checkouts: std::cell::RefCell<std::collections::HashMap<String, bool>>,
    app_ready: &'a dyn Fn(&str) -> bool,
}

impl Seen<'_> {
    fn folder(&self, ticket: &Ticket) -> Option<&Project> {
        let id = ticket.project_id.as_ref()?;
        self.projects.iter().find(|project| &project.id == id)
    }

    fn folder_missing(&self, ticket: &Ticket) -> bool {
        ticket.project_id.is_some()
            && self
                .folder(ticket)
                .is_none_or(|project| !std::path::Path::new(&project.path).is_dir())
    }

    /// The Project's folder is here and holds no Git checkout.
    fn without_git(&self, ticket: &Ticket) -> bool {
        let Some(project) = self.folder(ticket) else {
            return false;
        };
        *self
            .checkouts
            .borrow_mut()
            .entry(project.path.clone())
            .or_insert_with(|| {
                let folder = std::path::Path::new(&project.path);
                folder.is_dir() && !folder.ancestors().any(|dir| dir.join(".git").exists())
            })
    }
}

/// A run that belongs to a step, as its row says.
pub(super) struct StepRun {
    pub(super) id: String,
    pub(super) ticket: String,
    step: String,
    pub(super) status: String,
    pub(super) visit: String,
    reason: Option<String>,
    attention_cleared: bool,
    outcome: Option<String>,
    asked: bool,
    pub(super) started_at: Option<String>,
    not_before: Option<String>,
    pub(super) by_hand: bool,
    agent: String,
    agent_name: String,
    access: StepAccess,
    worktree: Option<Uuid>,
    head: Option<String>,
    baseline: Option<String>,
    blocked: Option<Reason>,
}

const STEP_RUNS: &str = "SELECT r.id, r.ticket_id, r.step_id, r.status, r.visit, r.reason,
       r.attention_cleared, r.outcome, r.asked, r.started_at, s.agent_id,
       COALESCE(r.owner_name, 'Agent'), s.access, s.worktree_id, s.head, s.baseline,
       s.reason, r.not_before, r.by_hand
  FROM automation_runs r JOIN workflow_step_runs s ON s.run_id = r.id";

fn step_runs(connection: &Connection, filter: &str, value: &str) -> Result<Vec<StepRun>, Error> {
    let mut statement =
        connection.prepare_cached(&format!("{STEP_RUNS} WHERE {filter} ORDER BY r.rowid DESC"))?;
    let rows = statement
        .query_map([value], |row| {
            Ok((
                StepRun {
                    id: row.get(0)?,
                    ticket: row.get(1)?,
                    step: row.get(2)?,
                    status: row.get(3)?,
                    visit: row.get(4)?,
                    reason: row.get(5)?,
                    attention_cleared: row.get(6)?,
                    outcome: row.get(7)?,
                    asked: row.get(8)?,
                    started_at: row.get(9)?,
                    not_before: row.get(17)?,
                    by_hand: row.get(18)?,
                    agent: row.get(10)?,
                    agent_name: row.get(11)?,
                    access: StepAccess::Read,
                    worktree: row
                        .get::<_, Option<String>>(13)?
                        .and_then(|id| Uuid::parse_str(&id).ok()),
                    head: row.get(14)?,
                    baseline: row.get(15)?,
                    blocked: None,
                },
                row.get::<_, String>(12)?,
                row.get::<_, Option<String>>(16)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    rows.into_iter()
        .map(|(mut run, access, blocked)| {
            run.access = serde_json::from_str(&access)?;
            run.blocked = blocked.as_deref().map(serde_json::from_str).transpose()?;
            Ok(run)
        })
        .collect()
}

fn step_run(connection: &Connection, id: &str) -> Result<Option<StepRun>, Error> {
    Ok(step_runs(connection, "r.id = ?1", id)?.pop())
}

/// Whether this run belongs to a Workflow step.
pub(crate) fn is_step_run(connection: &Connection, run: &str) -> Result<bool, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM workflow_step_runs WHERE run_id = ?1)
                 OR EXISTS(SELECT 1 FROM plan_report_runs WHERE run_id = ?1)",
        )?
        .query_row([run], |row| row.get(0))?)
}

fn agent_of(place: &TicketPlace) -> Option<(&str, StepAccess)> {
    match &place.step.who {
        Some(StepWho::Agent { agent, access, .. }) => Some((agent, *access)),
        Some(StepWho::You | StepWho::Holder | StepWho::Nobody) | None => None,
    }
}

fn step_chat(
    connection: &Connection,
    ticket: &str,
    step: &str,
) -> Result<Option<(String, String)>, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT s.chat_id, s.agent_id FROM workflow_step_chats s
             JOIN chats c ON c.id = s.chat_id AND c.trashed = 0
             WHERE s.ticket_id = ?1 AND s.step_id = ?2",
        )?
        .query_row(params![ticket, step], |row| Ok((row.get(0)?, row.get(1)?)))
        .optional()?)
}

/// The Agent as a step runs it. One set to an app that cannot work alone keeps an
/// earlier app for its Automations; at a step it is the app the person chose.
pub(super) fn step_agent(connection: &Connection, id: &str) -> Result<AutomationAgent, Error> {
    let mut agent = crate::automation_agents::read_one(connection, id)?;
    let chosen = connection
        .prepare_cached("SELECT chat_harness, chat_model FROM automation_agents WHERE id = ?1")?
        .query_row([id], |row| {
            Ok((
                row.get::<_, Option<String>>(0)?,
                row.get::<_, Option<String>>(1)?,
            ))
        })?;
    if let (Some(app), model) = chosen {
        agent.settings.harness = app
            .parse()
            .map_err(|_| Error::InvalidAutomationAgent(format!("unknown harness '{app}'")))?;
        agent.settings.model = model;
    }
    Ok(agent)
}

pub(super) fn runs_unattended(agent: &AutomationAgent) -> bool {
    find_descriptor(HARNESS_DESCRIPTORS, agent.settings.harness.as_str())
        .is_some_and(|app| matches!(app.unattended, UnattendedSupport::Supported(_)))
}

/// What the access of a step means for the tools of each app.
fn tools(access: StepAccess, harness: &str, use_web: bool) -> AutomationAgentTools {
    // Codex reads through its shell, and tests write files, so there a check needs
    // a folder it can write to. Claude Code needs neither.
    let codex = harness == "codex";
    let (edit_files, run_commands) = match access {
        StepAccess::Read => (false, codex),
        StepAccess::Check => (codex, true),
        StepAccess::Edit => (true, true),
    };
    AutomationAgentTools {
        read_files: true,
        edit_files,
        run_commands,
        any_command: run_commands,
        allowed_commands: Vec::new(),
        use_web,
    }
}

/// The Agent as this step runs it: the step's access, and the longer limits of one
/// that edits.
pub(super) fn for_step(mut agent: AutomationAgent, access: StepAccess) -> AutomationAgent {
    let settings = &mut agent.settings;
    settings.tools = tools(access, settings.harness.as_str(), settings.tools.use_web);
    if access == StepAccess::Edit {
        if settings.turn_limit == EDIT_TURNS.0 {
            settings.turn_limit = EDIT_TURNS.1;
        }
        if settings.time_limit_minutes == EDIT_MINUTES.0 {
            settings.time_limit_minutes = EDIT_MINUTES.1;
        }
    }
    agent
}

fn result_command(reference: &str, ways: &[WorkflowWay]) -> String {
    let mut text =
        format!("  ticketd work finish {reference} --outcome \"RESULT\" --brief \"What you did\"");
    for way in ways {
        text.push_str(&format!("\n- {}: goes to {}", way.name, way.to.name));
    }
    text
}

/// The only way on from a step, when it leads to whoever has the ticket: ticketd takes
/// it when the Agent starts.
fn picked_up<'a>(
    connection: &Connection,
    ticket: &Ticket,
    ways: &'a [WorkflowWay],
) -> Result<Option<(&'a WorkflowWay, Vec<WorkflowWay>)>, Error> {
    let mut onward = ways.iter().filter(|way| way.way != OutcomeWay::Pause);
    let (Some(way), None) = (onward.next(), onward.next()) else {
        return Ok(None);
    };
    if way.way != OutcomeWay::On {
        return Ok(None);
    }
    let holder: bool = connection
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM workflow_steps WHERE status_id = ?1 AND who = ?2)",
        )?
        .query_row(
            params![way.to.id, serde_json::to_string(&StepWho::Holder)?],
            |row| row.get(0),
        )?;
    if !holder {
        return Ok(None);
    }
    Ok(Some((way, ways_at(connection, ticket, &way.to.id)?)))
}

/// The first message of a start. The ticket's own words are not in it: the Agent reads
/// them through ticketd, as data.
fn first_message(
    connection: &Connection,
    ticket: &Ticket,
    place: &TicketPlace,
    agent: &AutomationAgent,
    access: StepAccess,
    prepared: &Prepared,
    alone: bool,
) -> Result<String, Error> {
    let reference = &ticket.reference;
    let mut message = format!(
        "You work at \"{}\" in {}.",
        place.step.name, place.workflow.name
    );
    // The person's answer or their request for a change comes before the step.
    if let Some(decision) = &place.last_decision
        && matches!(
            decision.kind,
            Some(DecisionKind::ChangeRequested | DecisionKind::Answered)
        )
        && let Some(id) = &decision.activity_id
    {
        let words = crate::activities::get(connection, &ticket.id, id)?.brief;
        message.push_str(&format!("\n\nThe person wrote: {words}"));
    }
    let check = check::is_check(connection, ticket, &place.step.id, place.step.who.as_ref())?;
    if let Some(words) = waiting::gone_on_words(connection, ticket, check)? {
        message.push_str(&format!("\n\n{words}"));
    }
    if !place.step.says.is_empty() {
        message.push_str(&format!("\n\n{}", place.step.says));
    }
    // The type's instructions, or the words its Project has instead.
    if let Some(instructions) = &ticket.type_instructions
        && !instructions.trim().is_empty()
    {
        message.push_str(&format!("\n\n{}", instructions.trim()));
    }
    message.push_str(&format!(
        "\n\nRead the ticket with `ticketd show {reference}`. Run it as `ticketd`, by that name, \
         one command per call, with nothing chained, piped or redirected.\n"
    ));
    match (&prepared.branch, &prepared.head) {
        (Some(branch), Some(head)) => message.push_str(&format!(
            "Your folder: {}, branch {branch}, commit {}.\n",
            prepared.folder,
            head.get(..7).unwrap_or(head)
        )),
        _ => message.push_str(&format!("Your folder: {}.\n", prepared.folder)),
    }
    message.push_str(match access {
        StepAccess::Read => "You may read files. You may not change files.",
        StepAccess::Check => "You may read files and run checks. You may not change files.",
        StepAccess::Edit => "You may edit files and run commands in this folder.",
    });
    if prepared.unchecked {
        message.push_str(
            "\nThis folder has no Git, so ticketd cannot tell whether you changed something. \
             Leave every file as you found it.",
        );
    }
    message.push_str("\nDon't push, and leave other branches alone.");
    if access != StepAccess::Read && agent.settings.harness.as_str() == "claude-code" {
        message.push_str(
            "\nRun commands plainly: one with a variable set in front of it, or with a script \
             written inside it, can be refused.",
        );
    }
    // Only a run moves the ticket on as it starts.
    let picked = match alone {
        true => picked_up(connection, ticket, &place.ways)?,
        false => None,
    };
    let ways = match picked {
        Some((way, later)) => {
            message.push_str(&format!(
                "\nticketd moves the ticket to {} as you start.",
                way.to.name
            ));
            later
        }
        None => place.ways.clone(),
    };
    message.push_str(&format!(
        "\n\nWhen you are done, give exactly one result:\n{}\nIn the brief, say what you did and \
         what proves it, and start no line of it with `#`. For each thing you did not try, \
         add `--open-check \"…\"` to the command.",
        result_command(reference, &ways)
    ));
    let own = agent.settings.instructions.trim();
    message.push_str(&format!("\n\nYou are {}.", agent.settings.name));
    if !own.is_empty() {
        message.push_str(&format!(" {own}"));
    }
    Ok(message)
}

pub(super) fn definition(name: &str, agent: &str, folder: Option<String>) -> AutomationDefinition {
    AutomationDefinition {
        name: name.to_owned(),
        trigger: None,
        conditions: Vec::new(),
        steps: vec![Step {
            id: WORK.to_owned(),
            action: StepAction::RunAgent {
                agent_id: Some(agent.to_owned()),
                execution_folder: folder,
                on_failure: None,
            },
        }],
    }
}

/// The ticket a run acts on, and its place, while the run's visit still holds.
fn still_there(connection: &Connection, run: &StepRun) -> Result<Option<Ticket>, Error> {
    let reference: Option<String> = connection
        .prepare_cached(
            "SELECT t.reference FROM tickets t LEFT JOIN projects p ON p.id = t.project_id
             WHERE t.id = ?1 AND t.trashed = 0 AND COALESCE(p.archived, 0) = 0",
        )?
        .query_row([&run.ticket], |row| row.get(0))
        .optional()?;
    let Some(reference) = reference else {
        return Ok(None);
    };
    let ticket = read_ticket(connection, &reference)?;
    let holds = ticket
        .place
        .as_ref()
        .and_then(|place| place.visit.as_ref())
        .is_some_and(|visit| visit.id == run.visit);
    Ok(holds.then_some(ticket))
}

/// What becomes of a run whose ticket is no longer in the visit it works on.
enum Moved {
    Keep,
    /// The work goes on in this visit.
    Follow(String),
    End,
}

fn moved(connection: &Connection, run: &StepRun, now: Option<&str>) -> Result<Moved, Error> {
    let reference: Option<String> = connection
        .prepare_cached(
            "SELECT t.reference FROM tickets t LEFT JOIN projects p ON p.id = t.project_id
             WHERE t.id = ?1 AND t.trashed = 0 AND COALESCE(p.archived, 0) = 0",
        )?
        .query_row([&run.ticket], |row| row.get(0))
        .optional()?;
    let Some(reference) = reference else {
        return Ok(Moved::End);
    };
    let ticket = read_ticket(connection, &reference)?;
    // A status nobody set up has no place, yet the ticket still went there at a time.
    let place = ticket.place.as_ref();
    let visit = match place.and_then(|place| place.visit.clone()) {
        Some(visit) => visit,
        None => ticket_visit(connection, &ticket)?,
    };
    if visit.id == run.visit {
        let gives_way =
            run.status == "running" && computers::gives_way(connection, run, &visit.since)?;
        return Ok(if gives_way { Moved::End } else { Moved::Keep });
    }
    if let Some(place) = place {
        // Undo: back at the step before the five seconds were over.
        if place.step.id == run.step && back_in_time(connection, run, &visit.since)? {
            return Ok(Moved::Follow(visit.id));
        }
        // At work, it goes on where the step belongs to whoever has the ticket, and
        // where another type or Project left it at the same step.
        if run.status == "running"
            && (matches!(place.step.who, Some(StepWho::Holder))
                || (place.step.id == run.step && visit.came_with.is_some()))
        {
            return Ok(Moved::Follow(visit.id));
        }
    }
    let due: bool = connection
        .prepare_cached(&format!(
            "SELECT COALESCE(julianday(COALESCE(?1, {NOW})) - julianday(?2) >= ?3 / 86400.0, 1)"
        ))?
        .query_row(params![now, visit.since, UNDO_SECONDS], |row| row.get(0))?;
    Ok(if due { Moved::End } else { Moved::Keep })
}

/// Whether the ticket was back at `since` within five seconds of leaving the visit the
/// run works on.
fn back_in_time(connection: &Connection, run: &StepRun, since: &str) -> Result<bool, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT julianday(?3) - julianday(COALESCE(o.created_at, h.timestamp))
                      <= ?4 / 86400.0
               FROM ticket_history h
               LEFT JOIN record_origins o ON o.id = h.origin_id
              WHERE h.ticket_id = ?1 AND h.kind = 'status'
                -- A move that sync brought is another computer's, never this one's Undo.
                AND COALESCE(h.sync_snapshot, 0) = 0 AND h.number > COALESCE((
                    SELECT MAX(a.number) FROM ticket_history a
                      LEFT JOIN workflow_visit_details v ON v.number = a.number
                     WHERE a.ticket_id = ?1 AND a.kind = 'status'
                       AND COALESCE(v.visit_id, a.origin_id) = ?2), 0)
              ORDER BY h.number LIMIT 1",
        )?
        .query_row(params![run.ticket, run.visit, since, UNDO_SECONDS], |row| {
            row.get::<_, Option<bool>>(0)
        })
        .optional()?
        .flatten()
        .unwrap_or(false))
}

/// Moves the ticket on as its Agent starts, and assigns the Agent, in one write.
fn pick_up(connection: &Connection, run_id: &str) -> Result<(), Error> {
    write_scope::run(connection, |scope| {
        let Some(run) = step_run(scope, run_id)? else {
            return Ok(());
        };
        if run.status != "running" && run.status != "taken_over" {
            return Ok(());
        }
        let Some(ticket) = still_there(scope, &run)? else {
            return Ok(());
        };
        let Some(place) = ticket
            .place
            .as_ref()
            .filter(|place| place.step.id == run.step)
        else {
            return Ok(());
        };
        let Some((way, _)) = picked_up(scope, &ticket, &place.ways)? else {
            return Ok(());
        };
        // Taking it is not moving further: a blocker that opens still brings it back.
        let waited = waiting::waited(scope, &ticket.id)?;
        edit(
            scope,
            &ticket.reference,
            &TicketPatch {
                editing_agent: Some(run.agent_name.clone()),
                assigned_agent: Some(Some(run.agent.clone())),
                outcome: Some(crate::TakeWorkflowOutcome {
                    visit: Some(run.visit.clone()),
                    outcome: Some(way.outcome.clone()),
                    words: None,
                    basis: None,
                }),
                ..Default::default()
            },
            Mode::FinishWorkflowWork { check_counts: None },
        )?;
        if let Some(waited) = waited {
            waiting::mark(scope, &ticket.id, &waited)?;
        }
        let after = read_ticket(scope, &ticket.reference)?;
        if let Some(visit) = after.place.and_then(|place| place.visit) {
            follow(scope, run_id, &visit.id)?;
        }
        Ok(())
    })
}

fn follow(connection: &Connection, run: &str, visit: &str) -> Result<(), Error> {
    connection.execute(
        "UPDATE automation_runs SET visit = ?2 WHERE id = ?1",
        params![run, visit],
    )?;
    connection.execute(
        "UPDATE workflow_chat_work SET visit = ?2 WHERE run_id = ?1",
        params![run, visit],
    )?;
    Ok(())
}

/// What finishing work in a run's Chat has to do outside the write lock: look at the
/// folder, or commit what was left in it.
pub(crate) struct Checked {
    pub(crate) evidence: Vec<EvidenceInput>,
}

/// One ticket as its page opens it. What goes on at its step comes in the same read, so
/// the step's card is there when the page first shows.
pub struct OpenedTicket {
    pub ticket: Ticket,
    pub latest_update: Option<LatestUpdate>,
    /// Only for a step that an Agent works or that only waits.
    pub step_state: Option<StepState>,
}

impl Workspace {
    pub fn open_ticket(
        &self,
        reference: &str,
        app_ready: &dyn Fn(&str) -> bool,
    ) -> Result<OpenedTicket, Error> {
        self.read(|_| {
            let TicketWithUpdate {
                ticket,
                latest_update,
            } = self.show_ticket_with_update(reference)?;
            // A ticket without a step reads nothing more.
            let speaks = !ticket.trashed
                && ticket.place.as_ref().is_some_and(|place| {
                    place.visit.is_some()
                        && matches!(
                            place.step.who,
                            Some(StepWho::Agent { .. } | StepWho::Holder | StepWho::Nobody)
                        )
                });
            let step_state = if speaks {
                self.step_state(&ticket, &self.seen(app_ready)?)?
            } else {
                None
            };
            Ok(OpenedTicket {
                ticket,
                latest_update,
                step_state,
            })
        })
    }

    fn seen<'a>(&self, app_ready: &'a dyn Fn(&str) -> bool) -> Result<Seen<'a>, Error> {
        Ok(Seen {
            projects: self.list_projects()?,
            checkouts: Default::default(),
            app_ready,
        })
    }

    /// What goes on at the step of each of these tickets, here.
    pub fn step_states(&self, references: &[String]) -> Result<Vec<StepState>, Error> {
        self.step_states_with(references, &|_| true)
    }

    /// The same, for a caller that knows which apps can run on this computer.
    /// `app_ready` is asked about an Agent's app by its key. A Board asks about
    /// hundreds of tickets: Projects are listed and their folders looked at once.
    pub fn step_states_with(
        &self,
        references: &[String],
        app_ready: &dyn Fn(&str) -> bool,
    ) -> Result<Vec<StepState>, Error> {
        self.read(|_| {
            let seen = self.seen(app_ready)?;
            let mut states = Vec::with_capacity(references.len());
            for reference in references {
                let ticket = read_ticket(&self.connection, reference)?;
                if let Some(state) = self.step_state(&ticket, &seen)? {
                    states.push(state);
                }
            }
            Ok(states)
        })
    }

    fn step_state(&self, ticket: &Ticket, seen: &Seen<'_>) -> Result<Option<StepState>, Error> {
        let Some((place, visit)) = ticket
            .place
            .as_ref()
            .and_then(|place| Some((place, place.visit.as_ref()?)))
        else {
            return Ok(None);
        };
        let configured = agent_of(place).map(|(agent, _)| agent.to_owned());
        let is_check = check::is_check(
            &self.connection,
            ticket,
            &place.step.id,
            place.step.who.as_ref(),
        )?;
        let run = step_runs(&self.connection, "r.ticket_id = ?1", &ticket.id)?
            .into_iter()
            .find(|run| run.visit == visit.id);
        let mut chat = step_chat(&self.connection, &ticket.id, &place.step.id)?;
        // Work that was picked up has moved the ticket on; its Chat stays with the
        // step it began at.
        if chat.is_none()
            && let Some(run) = &run
        {
            chat = step_chat(&self.connection, &ticket.id, &run.step)?;
        }
        let chat = chat.map(|(chat, _)| chat);
        let own_work = if is_check {
            check::authors(&self.connection, &ticket.id)?
        } else {
            Vec::new()
        };
        // A check that passed an older version waits at its step to be made again.
        let outdated = place
            .check
            .as_ref()
            .is_some_and(|check| check.passed && check.outdated && check.step == place.step.id);
        // The Agent of the run, if there is one, else the step's own.
        let agent = run
            .as_ref()
            .map(|run| run.agent.clone())
            .or_else(|| configured.clone());
        let archived = ticket.project_id.as_ref().is_some_and(|id| {
            seen.projects
                .iter()
                .any(|project| &project.id == id && project.archived)
        });
        let contested = computers::contested(&self.connection, &ticket.id)?;
        let away = computers::elsewhere(&self.connection, &ticket.id, &visit.since)?;
        // A run that is still to be taken up, or at work here, speaks for itself.
        let here = run
            .as_ref()
            .is_some_and(|run| matches!(run.status.as_str(), "running" | "taken_over"));
        let queued = run.as_ref().is_some_and(|run| run.status == "queued");
        let standing = match &run {
            _ if agent.is_some() && ticket.trashed => Standing::Waits {
                reason: Reason::Trashed,
            },
            _ if agent.is_some() && archived => Standing::Waits {
                reason: Reason::ProjectArchived,
            },
            _ if agent.is_some() && !here && contested => Standing::Waits {
                reason: Reason::MovedTwice,
            },
            _ if agent.is_some() && !here && !queued && away.is_some() => match (away, &agent) {
                (Some((computer, since)), Some(agent)) => {
                    let minutes = self.time_limit(agent, agent_of(place))?;
                    let no_news = match minutes {
                        Some(minutes) => computers::silent(&self.connection, &since, minutes)?,
                        None => false,
                    };
                    Standing::WorkingElsewhere {
                        computer,
                        since,
                        no_news,
                    }
                }
                _ => Standing::Open,
            },
            Some(run) => match run.status.as_str() {
                "queued" => self.in_line(run)?,
                "running" | "taken_over" if run.outcome.is_none() => Standing::Working {
                    since: run.started_at.clone().unwrap_or_default(),
                    driven: run.status == "taken_over",
                },
                // It was never started: this is why.
                "needs_attention" if run.started_at.is_none() && run.blocked.is_some() => {
                    match &run.blocked {
                        Some(reason) => Standing::Waits {
                            reason: reason.clone(),
                        },
                        None => Standing::Open,
                    }
                }
                // The person stopped it: there is nothing to report.
                "needs_attention" if run.attention_cleared && run.blocked.is_none() => {
                    let reason = match &agent {
                        Some(agent) => self.why(ticket, &place.step.id, agent, &own_work, seen)?,
                        None => Reason::YouStart,
                    };
                    let stopped_at_work = run.started_at.is_some()
                        && run.reason.as_deref() == Some(crate::automation_endings::STOPPED);
                    Standing::Waits {
                        reason: match reason {
                            Reason::YouStart | Reason::OffHere if stopped_at_work => {
                                Reason::YouStopped
                            }
                            other => other,
                        },
                    }
                }
                "needs_attention" => Standing::Stopped {
                    text: run.reason.clone().unwrap_or_default(),
                    reason: match (&run.blocked, &agent) {
                        (None, Some(agent)) => self.app_missing(agent, seen)?,
                        (blocked, _) => blocked.clone(),
                    },
                },
                _ if outdated => Standing::Waits {
                    reason: Reason::Outdated,
                },
                _ => Standing::Open,
            },
            None => match &configured {
                Some(_) if outdated => Standing::Waits {
                    reason: Reason::Outdated,
                },
                Some(_) if start::arriving(&self.connection, &ticket.id, &place.step.id)? => {
                    Standing::Open
                }
                Some(agent) => Standing::Waits {
                    reason: self.why(ticket, &place.step.id, agent, &own_work, seen)?,
                },
                None => match waiting::why_held(ticket) {
                    Some(reason) => Standing::Waits { reason },
                    None => Standing::Open,
                },
            },
        };
        let run = run.map(|run| run.id);
        let checks = agent_of(place).is_some_and(|(_, access)| access == StepAccess::Check);
        let unchecked = checks && seen.without_git(ticket);
        Ok(Some(StepState {
            reference: ticket.reference.clone(),
            visit: visit.id.clone(),
            agent,
            run,
            chat_id: chat,
            unchecked,
            standing,
            check: is_check,
            own_work,
        }))
    }

    /// What a queued run waits behind.
    fn in_line(&self, run: &StepRun) -> Result<Standing, Error> {
        let early: bool = self
            .connection
            .prepare_cached(&format!("SELECT COALESCE(?1 > {NOW}, 0)"))?
            .query_row([&run.not_before], |row| row.get(0))?;
        let mut holders = Vec::new();
        // What keeps it from starting counts at once: Undo is only shown for a start
        // that would happen.
        let behind = match (&run.blocked, start::waits_for(&self.connection, &run.id)?) {
            (Some(Reason::FolderHeld { chats }), _) => {
                holders.clone_from(chats);
                Behind::Folder
            }
            (_, (true, _)) => Behind::Blockers,
            (_, (_, true)) => {
                holders = start::at_work_on(&self.connection, &run.id)?;
                Behind::AgentAtWork
            }
            // Once the five seconds are over, the runner takes it at its next look.
            _ if early || run.by_hand => Behind::Undo,
            _ => {
                holders = start::at_work_here(&self.connection)?;
                Behind::Places
            }
        };
        Ok(Standing::InLine { behind, holders })
    }

    /// How long the Agent may work at this step, in minutes. `None` for a deleted one.
    fn time_limit(
        &self,
        agent: &str,
        step: Option<(&str, StepAccess)>,
    ) -> Result<Option<u32>, Error> {
        let agent = match step_agent(&self.connection, agent) {
            Ok(agent) => agent,
            Err(Error::AutomationAgentNotFound(_)) => return Ok(None),
            Err(error) => return Err(error),
        };
        let access = step.map_or(StepAccess::Read, |(_, access)| access);
        Ok(Some(for_step(agent, access).settings.time_limit_minutes))
    }

    fn app_missing(&self, agent: &str, seen: &Seen<'_>) -> Result<Option<Reason>, Error> {
        let app = match step_agent(&self.connection, agent) {
            Ok(agent) => agent.settings.harness,
            Err(Error::AutomationAgentNotFound(_)) => return Ok(None),
            Err(error) => return Err(error),
        };
        Ok(
            (!(seen.app_ready)(app.as_str())).then(|| Reason::AppMissing {
                app: app.as_str().to_owned(),
            }),
        )
    }

    /// Why the Agent of a step hasn't started.
    fn why(
        &self,
        ticket: &Ticket,
        step: &str,
        agent: &str,
        own_work: &[String],
        seen: &Seen<'_>,
    ) -> Result<Reason, Error> {
        let agent_now = match step_agent(&self.connection, agent) {
            Err(Error::AutomationAgentNotFound(_)) => return Ok(Reason::AgentGone),
            Err(error) => return Err(error),
            Ok(agent) => agent,
        };
        if own_work.iter().any(|author| author == agent) {
            return Ok(Reason::OwnWork);
        }
        if let Some(reason) = self.app_missing(agent, seen)? {
            return Ok(reason);
        }
        if seen.folder_missing(ticket) {
            return Ok(Reason::FolderMissing);
        }
        let automatic: bool = self
            .connection
            .prepare_cached(
                "SELECT EXISTS(SELECT 1 FROM workflow_steps WHERE status_id = ?1
                    AND json_extract(who, '$.starts') = 'by_itself')",
            )?
            .query_row([step], |row| row.get(0))?;
        Ok(
            if automatic && runs_unattended(&agent_now) && !start::on_here(&self.connection, step)?
            {
                Reason::OffHere
            } else {
                Reason::YouStart
            },
        )
    }

    /// The person starts the Agent of a ticket's step. It begins after five seconds,
    /// never waits for a place but takes one, and may start a ticket with open
    /// blockers, also one whose Agent is in line to start by itself. Refused while an Agent works on the ticket here, or once the ticket
    /// has moved on.
    pub fn start_step(
        &mut self,
        request_id: &str,
        start: &StartStep,
    ) -> Result<StepStarted, Error> {
        if request_id.trim().is_empty() {
            return Err(Error::EmptyRequestId);
        }
        let canonical = serde_json::to_string(&("start_step", start))?;
        if let Some(done) = write_scope::run(&self.connection, |scope| {
            write_scope::replay_outcome(scope, request_id, &canonical)
        })? {
            return Ok(done);
        }
        let ticket = read_ticket(&self.connection, &start.reference)?;
        let missing = project_folder(self, &ticket)?.err();
        write_scope::run(&self.connection, |scope| {
            if let Some(done) = write_scope::replay_outcome(scope, request_id, &canonical)? {
                return Ok(done);
            }
            crate::upload_destination::reject_reserved_request(scope, request_id)?;
            // Refused for a ticket in Trash; the place and visit come with a full read.
            scope.editable_ticket(&start.reference)?;
            let ticket = read_ticket(scope, &start.reference)?;
            let (place, visit) = ticket
                .place
                .as_ref()
                .and_then(|place| Some((place, place.visit.as_ref()?)))
                .filter(|(_, visit)| visit.id == start.visit)
                .ok_or_else(|| Error::TicketChanged(ticket.reference.clone()))?;
            let Some((configured, access)) = agent_of(place) else {
                return Err(Error::AutomationRun(format!(
                    "{} is not at a step of an Agent",
                    ticket.reference
                )));
            };
            let agent_id = start.agent.as_deref().unwrap_or(configured);
            let agent = match step_agent(scope, agent_id) {
                Err(Error::AutomationAgentNotFound(_)) => {
                    return Err(Error::AutomationRun(
                        "the Agent of this step was deleted. Choose another Agent".into(),
                    ));
                }
                other => other?,
            };
            if check::is_check(scope, &ticket, &place.step.id, place.step.who.as_ref())?
                && check::authors(scope, &ticket.id)?.contains(&agent.id)
            {
                return Err(check::own_work(&agent.settings.name, &ticket.reference));
            }
            if !runs_unattended(&agent) {
                return Ok(StepStarted::YoursToDrive {
                    agent: agent.id,
                    chat_id: None,
                });
            }
            if let Some(words) = &missing {
                return Err(Error::AutomationRun(words.clone()));
            }
            if computers::contested(scope, &ticket.id)? {
                return Err(Error::AutomationRun(format!(
                    "{} was moved on two computers. Choose which move counts first, in Needs review",
                    ticket.reference
                )));
            }
            // One the person starts never waits: it takes over from the one in line.
            start::leave_line(scope, &ticket.id, &visit.id)?;
            let busy: bool = scope.query_row(
                "SELECT EXISTS(SELECT 1 FROM automation_runs
                        WHERE ticket_id = ?1 AND status IN ('queued', 'running'))
                     OR EXISTS(SELECT 1 FROM ticket_work_attempts w
                        JOIN chat_turns turn ON turn.id = w.turn_id AND turn.state = 'active'
                        WHERE w.ticket_id = ?1 AND w.state = 'working')",
                [&ticket.id],
                |row| row.get(0),
            )?;
            if busy {
                return Err(Error::AutomationRun(format!(
                    "an Agent already works on {}",
                    ticket.reference
                )));
            }
            // An earlier start that stopped no longer needs the person.
            for earlier in step_runs(scope, "r.ticket_id = ?1", &ticket.id)? {
                if earlier.status == "needs_attention" && !earlier.attention_cleared {
                    answer(scope, &earlier.id)?;
                }
            }
            let run = Uuid::new_v4().to_string();
            scope.execute(
                &format!(
                    "INSERT INTO automation_runs
                       (id, step_id, owner_name, event_id, event, ticket_id, definition, status,
                        by_hand, began_visit, visit, not_before)
                     VALUES (?1, ?2, ?3, ?4, 'null', ?5, ?6, 'queued', 1, ?7, ?7,
                       strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '+{UNDO_SECONDS} seconds'))"
                ),
                params![
                    run,
                    place.step.id,
                    agent.settings.name,
                    crate::events::head(scope)?,
                    ticket.id,
                    serde_json::to_string(&definition(&agent.settings.name, &agent.id, None))?,
                    visit.id,
                ],
            )?;
            scope.execute(
                "INSERT INTO workflow_step_runs (run_id, agent_id, access) VALUES (?1, ?2, ?3)",
                params![run, agent.id, serde_json::to_string(&access)?],
            )?;
            let chat_id = step_chat(scope, &ticket.id, &place.step.id)?
                .filter(|(_, used)| used == &agent.id)
                .map(|(chat, _)| chat);
            let started = StepStarted::Runs { run, chat_id };
            write_scope::save_outcome(scope, request_id, &canonical, &started)?;
            Ok(started)
        })
    }

    /// The person asks for a check of the newer version. The ticket goes back to its
    /// check step if it left it, and the Agent that checked starts again, unless
    /// `agent` names another.
    pub fn check_again(
        &mut self,
        request_id: &str,
        start: &StartStep,
    ) -> Result<StepStarted, Error> {
        if request_id.trim().is_empty() {
            return Err(Error::EmptyRequestId);
        }
        let canonical = serde_json::to_string(&("check_again", start))?;
        self.in_write_scope(|workspace| {
            if let Some(done) = write_scope::run(&workspace.connection, |scope| {
                write_scope::replay_outcome(scope, request_id, &canonical)
            })? {
                return Ok(done);
            }
            let reference = &start.reference;
            let (visit, checked_by) = write_scope::run(&workspace.connection, |scope| {
                if !crate::workflows::outcomes::person_decides(scope, None)? {
                    return Err(Error::ProjectStatus(
                        "A person asks for a check again, in ticketd.".into(),
                    ));
                }
                scope.editable_ticket(reference)?;
                let ticket = read_ticket(scope, reference)?;
                let (check, step) = ticket
                    .place
                    .as_ref()
                    .filter(|place| {
                        place
                            .visit
                            .as_ref()
                            .is_some_and(|now| now.id == start.visit)
                    })
                    .and_then(|place| Some((place.check.clone()?, place.step.id.clone())))
                    .filter(|(check, _)| check.passed && check.outdated)
                    .ok_or_else(|| Error::TicketChanged(ticket.reference.clone()))?;
                if step != check.step {
                    edit(
                        scope,
                        reference,
                        &TicketPatch {
                            project_status: Some(check.step.clone()),
                            ..Default::default()
                        },
                        Mode::CheckAgain,
                    )?;
                }
                let visit = read_ticket(scope, reference)?
                    .place
                    .and_then(|place| place.visit)
                    .ok_or_else(|| Error::TicketChanged(ticket.reference.clone()))?;
                Ok((visit.id, check.agent_id))
            })?;
            let started = workspace.start_step(
                &format!("{request_id}:start"),
                &StartStep {
                    reference: reference.clone(),
                    visit,
                    agent: start.agent.clone().or(checked_by),
                },
            )?;
            write_scope::run(&workspace.connection, |scope| {
                write_scope::save_outcome(scope, request_id, &canonical, &started)
            })?;
            Ok(started)
        })
    }

    /// The folder, message and mode of a step's Chat that the person drives: the same
    /// words and the same folder as an Agent that works alone gets.
    pub fn prepare_driven_step(
        &mut self,
        reference: &str,
        agent_id: &str,
    ) -> Result<Option<DrivenStep>, Error> {
        let ticket = read_ticket(&self.connection, reference)?;
        let Some(place) = ticket.place.clone() else {
            return Ok(None);
        };
        let Some((_, access)) = agent_of(&place) else {
            return Ok(None);
        };
        let agent = step_agent(&self.connection, agent_id)?;
        let prepared = match self.prepare_step_folder(&ticket, access)? {
            Preparation::Ready(prepared) => prepared,
            Preparation::Blocked(_, words) => return Err(Error::AutomationRun(words)),
            Preparation::Held(chats) => {
                return Err(Error::AutomationRun(format!(
                    "{} is working in the ticket's folder. Start again when it is done.",
                    chats.join(" and ")
                )));
            }
        };
        let agent = for_step(agent, access);
        Ok(Some(DrivenStep {
            message: first_message(
                &self.connection,
                &ticket,
                &place,
                &agent,
                access,
                &prepared,
                false,
            )?,
            mode: driven_mode(access, agent.settings.harness.as_str()),
            folder: prepared.folder,
            worktree: prepared.worktree,
            access,
            head: prepared.head,
            baseline: prepared.baseline,
        }))
    }

    /// Records where the Chat of a driven step works, so that its result looks at the
    /// folder and saves what was left there.
    pub fn record_driven_step(&mut self, chat_id: &str, step: &DrivenStep) -> Result<(), Error> {
        self.connection.execute(
            "INSERT OR IGNORE INTO workflow_driven_steps (chat_id, access, worktree_id, head, baseline)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                chat_id,
                serde_json::to_string(&step.access)?,
                step.worktree.map(|id| id.to_string()),
                step.head,
                step.baseline
            ],
        )?;
        Ok(())
    }

    /// Looks at the folder of a driven step's Chat that is about to give its result.
    pub(crate) fn check_driven_folder(
        &mut self,
        chat_id: &str,
        reference: &str,
        agent: &str,
    ) -> Result<Checked, Error> {
        let found = self
            .connection
            .query_row(
                "SELECT access, worktree_id, head, baseline FROM workflow_driven_steps
                  WHERE chat_id = ?1",
                [chat_id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, Option<String>>(1)?,
                        row.get::<_, Option<String>>(2)?,
                        row.get::<_, Option<String>>(3)?,
                    ))
                },
            )
            .optional()?;
        let Some((access, worktree, head, baseline)) = found else {
            return Ok(Checked {
                evidence: Vec::new(),
            });
        };
        self.check_folder(
            serde_json::from_str(&access)?,
            worktree.and_then(|id| Uuid::parse_str(&id).ok()),
            head.as_deref(),
            baseline.as_deref(),
            reference,
            agent,
        )
    }

    /// Refuses a result while a step that may not change files reads differently than
    /// at the start; saves what an editing Agent left.
    fn check_folder(
        &mut self,
        access: StepAccess,
        worktree: Option<Uuid>,
        head: Option<&str>,
        baseline: Option<&str>,
        reference: &str,
        agent: &str,
    ) -> Result<Checked, Error> {
        if let Some(baseline) = baseline {
            let baseline: ChangeBaseline = serde_json::from_str(baseline)?;
            if let Some(changed) = self.changed_project_files(&baseline)? {
                return Err(Error::AutomationRun(format!(
                    "you may not change files at this step, but {changed}. Put it back and give \
                     your result again"
                )));
            }
        }
        let evidence = match worktree {
            Some(worktree) if access == StepAccess::Edit => {
                self.save_step_folder(worktree, head, reference, agent)?
            }
            _ => Vec::new(),
        };
        Ok(Checked { evidence })
    }

    /// Ends the runs of steps whose ticket moved on five seconds ago, and clears what a
    /// stopped one asked once the ticket left. Returns the Chats of the agents that
    /// were working, for the host to interrupt. `now` is the database clock when
    /// omitted.
    pub fn settle_step_runs(&mut self, now: Option<&str>) -> Result<Vec<String>, Error> {
        // Asked for by rowid, so that both halves use their index of open runs: the
        // runner asks every few seconds, and most runs are long over.
        const OPEN: &str = "?1 = '' AND r.rowid IN (
               SELECT rowid FROM automation_runs WHERE status IN ('queued', 'running')
               UNION ALL
               SELECT rowid FROM automation_runs WHERE step_id IS NOT NULL
                  AND status = 'needs_attention' AND attention_cleared = 0)
             AND r.outcome IS NULL";
        let open = step_runs(&self.connection, OPEN, "")?;
        let mut changed = false;
        for run in &open {
            changed |= !matches!(moved(&self.connection, run, now)?, Moved::Keep);
        }
        if !changed {
            return Ok(Vec::new());
        }
        write_scope::run(&self.connection, |scope| {
            let mut chats = Vec::new();
            for run in step_runs(scope, OPEN, "")? {
                match moved(scope, &run, now)? {
                    Moved::Keep => {}
                    Moved::Follow(visit) => follow(scope, &run.id, &visit)?,
                    Moved::End if run.status == "needs_attention" => answer(scope, &run.id)?,
                    Moved::End => {
                        if let Some(ended) = end(scope, &run.id, Cause::MovedOn)? {
                            chats.extend(ended.chats);
                        }
                    }
                }
            }
            Ok(chats)
        })
    }

    /// The Agent's app is open and its first turn has begun: "Picked up". Does nothing
    /// for a run of an Automation, and once done.
    pub fn automation_agent_began(&mut self, run_id: &str) -> Result<(), Error> {
        pick_up(&self.connection, run_id)
    }

    /// Commits and links what an editing Agent left when its run ended without a
    /// result. Does nothing for any other run, nor for one the person took over: its
    /// folder is theirs to work in.
    pub fn save_step_work(&mut self, run_id: &str) -> Result<(), Error> {
        let Some(run) = step_run(&self.connection, run_id)? else {
            return Ok(());
        };
        if matches!(run.status.as_str(), "queued" | "running" | "taken_over") {
            return Ok(());
        }
        self.keep_work(&run)
    }

    /// Saves what a run the person took over left in the ticket's folder, before the
    /// next Agent starts there. A later run in the folder has seen to it already.
    pub(super) fn save_taken_over_work(&mut self, ticket: &str) -> Result<(), Error> {
        let latest = step_runs(
            &self.connection,
            "s.worktree_id IS NOT NULL AND r.ticket_id = ?1",
            ticket,
        )?
        .into_iter()
        .next();
        match latest {
            Some(run) if run.status == "taken_over" => self.keep_work(&run),
            _ => Ok(()),
        }
    }

    fn keep_work(&mut self, run: &StepRun) -> Result<(), Error> {
        if run.outcome.is_some() || run.access != StepAccess::Edit {
            return Ok(());
        }
        let Some(worktree) = run.worktree else {
            return Ok(());
        };
        let reference: String = self.connection.query_row(
            "SELECT reference FROM tickets WHERE id = ?1",
            [&run.ticket],
            |row| row.get(0),
        )?;
        let evidence =
            self.save_step_folder(worktree, run.head.as_deref(), &reference, &run.agent_name)?;
        write_scope::run(&self.connection, |scope| {
            for input in &evidence {
                crate::evidence::record_in(scope, &reference, input, false)?;
            }
            Ok(())
        })
    }

    /// Looks at the folder of a run that is about to give its result.
    pub(crate) fn check_step_folder(
        &mut self,
        run_id: &str,
        reference: &str,
    ) -> Result<Checked, Error> {
        pick_up(&self.connection, run_id)?;
        let Some(run) = step_run(&self.connection, run_id)? else {
            return Ok(Checked {
                evidence: Vec::new(),
            });
        };
        self.check_folder(
            run.access,
            run.worktree,
            run.head.as_deref(),
            run.baseline.as_deref(),
            reference,
            &run.agent_name,
        )
    }

    /// Moves a run of a step along: begins it, asks once for its result, or ends it.
    pub(crate) fn advance_step_run(
        &mut self,
        run_id: &str,
        outcome: Option<StepOutcome>,
    ) -> Result<RunAction, Error> {
        if self.is_report_run(run_id)? {
            return self.advance_report_run(run_id, outcome);
        }
        match outcome {
            None => self.begin_step_run(run_id),
            Some(outcome) => self.step_turn_ended(run_id, outcome),
        }
    }

    fn begin_step_run(&mut self, run_id: &str) -> Result<RunAction, Error> {
        let Some(run) = step_run(&self.connection, run_id)? else {
            return Err(Error::AutomationRunNotFound(run_id.to_owned()));
        };
        if run.status != "running" {
            return Ok(RunAction::Ended);
        }
        // Asked again before the folder is made: the ticket may have moved meanwhile.
        let Some(ticket) = still_there(&self.connection, &run)? else {
            write_scope::run(&self.connection, |scope| end(scope, run_id, Cause::MovedOn))?;
            return Ok(RunAction::Ended);
        };
        if !run.by_hand && !self.still_allowed(&run, &ticket)? {
            return Ok(RunAction::Ended);
        }
        let Some(run) = step_run(&self.connection, run_id)? else {
            return Err(Error::AutomationRunNotFound(run_id.to_owned()));
        };
        // Taken before the folder is filled: what the Agent sees is at least this.
        let seen = check::items(&self.connection, &ticket.id)?;
        let preparation = match step_agent(&self.connection, &run.agent) {
            Err(Error::AutomationAgentNotFound(_)) => Preparation::Blocked(
                Some(Reason::AgentGone),
                "The Agent of this step was deleted. Choose another Agent.".to_owned(),
            ),
            Err(error) => return Err(error),
            // Its app was changed since the start.
            Ok(agent) if !runs_unattended(&agent) => Preparation::Blocked(
                None,
                "This Agent now runs with an app you drive. Start it to open its Chat.".to_owned(),
            ),
            // What kept the folder from being made is what the ticket says.
            Ok(_) => match self.prepare_step_folder(&ticket, run.access) {
                Ok(preparation) => preparation,
                Err(error @ (Error::Database(_) | Error::Directory(_))) => return Err(error),
                Err(error) => Preparation::Blocked(
                    None,
                    format!("ticketd could not prepare the folder. {error}"),
                ),
            },
        };
        self.in_write_scope(|workspace| workspace.begin_inside(run_id, preparation, &seen))
    }

    fn begin_inside(
        &mut self,
        run_id: &str,
        preparation: Preparation,
        seen: &[String],
    ) -> Result<RunAction, Error> {
        let Some(run) = step_run(&self.connection, run_id)? else {
            return Err(Error::AutomationRunNotFound(run_id.to_owned()));
        };
        if run.status != "running" {
            return Ok(RunAction::Ended);
        }
        let Some(ticket) = still_there(&self.connection, &run)? else {
            end(&self.connection, run_id, Cause::MovedOn)?;
            return Ok(RunAction::Ended);
        };
        let Some(place) = ticket.place.clone() else {
            end(&self.connection, run_id, Cause::MovedOn)?;
            return Ok(RunAction::Ended);
        };
        let is_check = check::is_check(
            &self.connection,
            &ticket,
            &place.step.id,
            place.step.who.as_ref(),
        )?;
        if is_check && check::authors(&self.connection, &ticket.id)?.contains(&run.agent) {
            let words = check::own_work(&run.agent_name, &ticket.reference).to_string();
            return self.block(run_id, Some(Reason::OwnWork), words);
        }
        let prepared = match preparation {
            Preparation::Blocked(reason, words) => return self.block(run_id, reason, words),
            Preparation::Held(chats) => return self.back_in_line(run_id, chats),
            Preparation::Ready(prepared) => prepared,
        };
        // Without Git there is one folder for everybody: one Agent edits at a time.
        if run.access == StepAccess::Edit && prepared.worktree.is_none() {
            let taken: bool = self.connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM automation_runs r
                   JOIN workflow_step_runs s ON s.run_id = r.id
                  WHERE r.status IN ('queued', 'running') AND r.status = 'running'
                   AND r.id <> ?1 AND s.folder = ?2
                    AND s.access = ?3)",
                params![
                    run_id,
                    prepared.folder,
                    serde_json::to_string(&StepAccess::Edit)?
                ],
                |row| row.get(0),
            )?;
            if taken {
                return self.block(
                    run_id,
                    None,
                    "Another Agent changes files in this folder, which has no Git. Start again when \
                     it is done."
                        .to_owned(),
                );
            }
        }
        let agent = for_step(step_agent(&self.connection, &run.agent)?, run.access);
        let harness = agent.settings.harness.as_str();
        let message = first_message(
            &self.connection,
            &ticket,
            &place,
            &agent,
            run.access,
            &prepared,
            true,
        )?;
        let earlier = step_chat(&self.connection, &ticket.id, &run.step)?
            .filter(|(_, used)| used == &run.agent)
            .map(|(chat, _)| self.chat(&chat))
            .transpose()?
            .filter(|chat| {
                chat.harness == harness
                    && chat.execution_folder == prepared.folder
                    && !chat.archived
                    && chat.active_turn.is_none()
            });
        let chat_id = match earlier {
            Some(chat)
                if crate::automation_runs::chat_owner(&self.connection, &chat.id)?.is_none() =>
            {
                chat.id
            }
            _ => {
                let chat = create_chat_in(
                    &self.connection,
                    Some(&format!("{run_id}:chat")),
                    NewChat {
                        title: Some(format!(
                            "{}: {} {}",
                            place.step.name, ticket.reference, ticket.title
                        )),
                        harness: harness.to_owned(),
                        execution_folder: prepared.folder.clone(),
                        folder_managed: false,
                        links: vec![ChatLink {
                            kind: ChatLinkKind::Ticket,
                            id: ticket.id.clone(),
                        }],
                    },
                )?;
                if let Some(worktree) = prepared.worktree {
                    crate::managed_worktrees::attach_chat(&self.connection, &chat, worktree)?;
                }
                chat.id
            }
        };
        self.connection.execute(
            "UPDATE chats SET automation_run_id = ?2 WHERE id = ?1",
            params![chat_id, run_id],
        )?;
        self.connection.execute(
            "INSERT INTO workflow_step_chats (ticket_id, step_id, agent_id, chat_id)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(ticket_id, step_id)
             DO UPDATE SET agent_id = excluded.agent_id, chat_id = excluded.chat_id",
            params![ticket.id, run.step, run.agent, chat_id],
        )?;
        self.connection.execute(
            "INSERT INTO workflow_chat_work
               (chat_id, ticket_id, visit, run_id, agent_id, agent_name, looked_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(chat_id) DO UPDATE SET ticket_id = excluded.ticket_id,
               visit = excluded.visit, run_id = excluded.run_id, agent_id = excluded.agent_id,
               agent_name = excluded.agent_name, looked_at = excluded.looked_at,
               result_input = NULL, result_receipt = NULL",
            params![
                chat_id,
                ticket.id,
                run.visit,
                run_id,
                run.agent,
                agent.settings.name,
                is_check.then(|| serde_json::to_string(seen)).transpose()?
            ],
        )?;
        self.connection.execute(
            "UPDATE workflow_step_runs SET folder = ?2, worktree_id = ?3, head = ?4, baseline = ?5
             WHERE run_id = ?1",
            params![
                run_id,
                prepared.folder,
                prepared.worktree.map(|id| id.to_string()),
                prepared.head,
                prepared.baseline
            ],
        )?;
        self.connection.execute(
            "UPDATE automation_runs SET definition = ?2 WHERE id = ?1",
            params![
                run_id,
                serde_json::to_string(&definition(
                    &agent.settings.name,
                    &agent.id,
                    Some(prepared.folder.clone())
                ))?
            ],
        )?;
        self.connection.execute(
            "INSERT INTO automation_run_steps (run_id, position, step_id, status, chat_id)
             VALUES (?1, 0, ?2, 'running', ?3)",
            params![run_id, WORK, chat_id],
        )?;
        self.connection.execute(
            "UPDATE workflow_step_runs SET reason = NULL WHERE run_id = ?1",
            [run_id],
        )?;
        start::note_work(
            &self.connection,
            &ticket.id,
            (Some(&agent.id), &agent.settings.name),
            TicketWorkAction::Start,
            &computers::start_words(
                &self.connection,
                &ticket.id,
                place
                    .visit
                    .as_ref()
                    .map_or("", |visit| visit.since.as_str()),
                &place.step.name,
                run.by_hand,
            )?,
        )?;
        crate::dispatch::before_authority_change(&self.connection)?;
        Ok(RunAction::RunAgent(AgentStart {
            step_id: WORK.to_owned(),
            chat_id,
            agent,
            started_by: StartedBy::Step { message },
            number: Some(1),
        }))
    }

    /// The last look at a start that nobody pressed: the step is taken as it is now,
    /// and it must still be switched on here. `false` once the run has ended.
    fn still_allowed(&mut self, run: &StepRun, ticket: &Ticket) -> Result<bool, Error> {
        let Some(place) = ticket.place.clone() else {
            return Ok(true);
        };
        // The news of a start on another computer can arrive while this one waits.
        if let Some(visit) = &place.visit
            && computers::started_elsewhere(&self.connection, &ticket.id, &visit.since)?
        {
            write_scope::run(&self.connection, |scope| {
                end(scope, &run.id, Cause::MovedOn)
            })?;
            return Ok(false);
        }
        // Work that came back to whoever has the ticket needs the switch that began it.
        if matches!(place.step.who, Some(StepWho::Holder)) {
            let allowed =
                start::return_allowed(&self.connection, &ticket.id, &run.agent, run.access)?;
            if !allowed {
                write_scope::run(&self.connection, |scope| {
                    end(scope, &run.id, Cause::TurnedOff)
                })?;
            }
            return Ok(allowed);
        }
        let automatic = matches!(
            place.step.who,
            Some(StepWho::Agent {
                starts: crate::StepStarts::ByItself,
                ..
            })
        );
        let Some((agent, access)) = agent_of(&place).filter(|_| automatic) else {
            write_scope::run(&self.connection, |scope| {
                end(scope, &run.id, Cause::TurnedOff)
            })?;
            return Ok(false);
        };
        if !start::on_here(&self.connection, &place.step.id)? {
            let words = "This step was changed and is switched off on this computer.".to_owned();
            self.in_write_scope(|workspace| {
                workspace.block(&run.id, Some(Reason::OffHere), words)
            })?;
            return Ok(false);
        }
        self.connection.execute(
            "UPDATE workflow_step_runs SET agent_id = ?2, access = ?3 WHERE run_id = ?1",
            params![run.id, agent, serde_json::to_string(&access)?],
        )?;
        self.connection.execute(
            "UPDATE automation_runs SET owner_name =
               COALESCE((SELECT name FROM automation_agents WHERE id = ?2), owner_name)
             WHERE id = ?1",
            params![run.id, agent],
        )?;
        Ok(true)
    }

    /// Something else holds the folder: the start waits for it, in line.
    fn back_in_line(&mut self, run_id: &str, chats: Vec<String>) -> Result<RunAction, Error> {
        self.connection.execute(
            &format!(
                "UPDATE automation_runs SET status = 'queued', started_at = NULL,
                   not_before = strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '+{UNDO_SECONDS} seconds')
                 WHERE id = ?1"
            ),
            [run_id],
        )?;
        self.connection.execute(
            "UPDATE workflow_step_runs SET reason = ?2 WHERE run_id = ?1",
            params![
                run_id,
                serde_json::to_string(&Reason::FolderHeld { chats })?
            ],
        )?;
        Ok(RunAction::Ended)
    }

    /// The Agent can't start: the run ends saying why.
    fn block(
        &mut self,
        run_id: &str,
        reason: Option<Reason>,
        words: String,
    ) -> Result<RunAction, Error> {
        if let Some(reason) = reason {
            self.connection.execute(
                "UPDATE workflow_step_runs SET reason = ?2 WHERE run_id = ?1",
                params![run_id, serde_json::to_string(&reason)?],
            )?;
        }
        let ended = RunEnd::NeedsAttention { reason: words };
        end(&self.connection, run_id, Cause::Path(&ended))?;
        Ok(RunAction::End(ended))
    }

    fn step_turn_ended(&mut self, run_id: &str, outcome: StepOutcome) -> Result<RunAction, Error> {
        self.in_write_scope(|workspace| {
            let connection = &workspace.connection;
            let Some(run) = step_run(connection, run_id)? else {
                return Err(Error::AutomationRunNotFound(run_id.to_owned()));
            };
            if run.status != "running" {
                return Ok(RunAction::Ended);
            }
            let ended = match outcome {
                StepOutcome::Failed { reason } => RunEnd::NeedsAttention { reason },
                StepOutcome::Completed | StepOutcome::Branched { .. } if run.outcome.is_some() => {
                    RunEnd::Completed
                }
                StepOutcome::Completed | StepOutcome::Branched { .. } => {
                    if !run.asked
                        && let Some(reminder) = workspace.ask_for_result(&run)?
                    {
                        return Ok(reminder);
                    }
                    RunEnd::NeedsAttention {
                        reason: format!("{} stopped before a result.", run.agent_name),
                    }
                }
            };
            let connection = &workspace.connection;
            crate::dispatch::before_authority_change(connection)?;
            // A run that gave its result completed, however its turn ended.
            let (status, reason) = match &ended {
                RunEnd::NeedsAttention { reason } if run.outcome.is_none() => {
                    ("failed", Some(reason.as_str()))
                }
                RunEnd::NeedsAttention { .. } | RunEnd::Completed => ("completed", None),
            };
            connection.execute(
                &format!("UPDATE automation_run_steps SET status = ?2, reason = ?3, ended_at = {NOW} WHERE run_id = ?1 AND status = 'running'"),
                params![run_id, status, reason],
            )?;
            end(connection, run_id, Cause::Path(&ended))?;
            Ok(RunAction::End(ended))
        })
    }

    /// The one reminder in the same Chat. `None` once the ticket has moved on.
    fn ask_for_result(&mut self, run: &StepRun) -> Result<Option<RunAction>, Error> {
        let Some(ticket) = still_there(&self.connection, run)? else {
            return Ok(None);
        };
        let Some(place) = &ticket.place else {
            return Ok(None);
        };
        let chat_id: String = self.connection.query_row(
            "SELECT chat_id FROM automation_run_steps WHERE run_id = ?1 AND status = 'running'",
            [&run.id],
            |row| row.get(0),
        )?;
        let agent = for_step(step_agent(&self.connection, &run.agent)?, run.access);
        self.connection.execute(
            "UPDATE automation_runs SET asked = 1 WHERE id = ?1",
            [&run.id],
        )?;
        Ok(Some(RunAction::RunAgent(AgentStart {
            step_id: WORK.to_owned(),
            chat_id,
            agent,
            started_by: StartedBy::Step {
                message: format!(
                    "You have not given a result yet. Give exactly one now:\n{}",
                    result_command(&ticket.reference, &place.ways)
                ),
            },
            number: Some(2),
        })))
    }
}

/// A stopped run no longer needs the person.
fn answer(connection: &Connection, run: &str) -> Result<(), Error> {
    connection.execute(
        "UPDATE automation_runs SET attention_cleared = ?2 WHERE id = ?1",
        params![run, DISMISSED],
    )?;
    connection.execute(
        "UPDATE inbox_entries SET read = 1 WHERE kind = 'automation_run' AND from_value = ?1 AND read = 0",
        [run],
    )?;
    Ok(())
}
