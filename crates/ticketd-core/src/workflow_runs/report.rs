//! The Agent that writes the report of a Plan. Its start is a run of the Automation
//! engine that belongs to the Plan, so line, Stop, takeover and recovery are the
//! engine's. It works in a folder of the Plan that holds the work of every Done ticket,
//! may read and run checks, and ends with one report.

use std::path::PathBuf;

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::automation_advance::{AgentStart, RunAction, StartedBy};
use crate::automation_endings::{Cause, end};
use crate::automation_run_machine::{RunEnd, StepOutcome};
use crate::automation_runs::{DISMISSED, NOW};
use crate::chats::{ChatLink, ChatLinkKind, NewChat, create_chat_in};
use crate::events::WorkspaceEvent;
use crate::format::{ChangeToken::Moves, Table, named::Migration};
use crate::git::{Hooks, command};
use crate::managed_worktrees::WorktreeOwner;
use crate::plan_reviews::SeenTicket;
use crate::{
    AutomationAgent, ChangeBaseline, ChangeTarget, Error, NewManagedWorktree, PreparedWorktree,
    Status, StepAccess, Ticket, Workspace, read_ticket, write_scope,
};

use super::folder::project_folder;
use super::start::UNDO_SECONDS;
use super::step::{WORK, definition, for_step, runs_unattended, step_agent};

pub(crate) const MIGRATION: Migration = Migration {
    id: "plan-reviews.runs",
    requires: &["plan-reviews.facts", "workflows.agent-steps"],
    apply: migrate,
    tables: &[
        Table::omitted(
            "plan_report_runs",
            "the folder and Chat of a run that writes a Plan's report on this computer",
            Moves,
        ),
        Table::omitted(
            "plan_report_starts",
            "the Plans whose report starts by itself on this computer",
            Moves,
        ),
    ],
};

/// What the Agent's folder held when it was prepared: the report is about that, not
/// about what is linked by the time it is given.
pub(crate) const SAW: Migration = Migration {
    id: "plan-reviews.run-saw",
    requires: &["plan-reviews.runs"],
    apply: |transaction| {
        transaction.execute_batch(
            "ALTER TABLE plan_report_runs ADD COLUMN saw TEXT;
             ALTER TABLE plan_report_runs ADD COLUMN version TEXT;",
        )?;
        Ok(())
    },
    tables: &[],
};

fn migrate(transaction: &Transaction<'_>) -> Result<(), Error> {
    transaction.execute_batch(
        "CREATE TABLE plan_report_runs (
            run_id TEXT PRIMARY KEY REFERENCES automation_runs(id) ON DELETE CASCADE,
            plan_id TEXT NOT NULL,
            agent_id TEXT NOT NULL,
            list TEXT NOT NULL,
            chat_id TEXT,
            baseline TEXT
        );
        CREATE TABLE plan_report_starts (
            plan_id TEXT PRIMARY KEY,
            agent_id TEXT NOT NULL,
            after_event INTEGER NOT NULL
        );",
    )?;
    crate::change_token::track(transaction, "plan_report_runs")?;
    crate::change_token::track(transaction, "plan_report_starts")
}

/// A restored Workspace keeps this computer's switches and starts no report it had
/// queued.
pub(crate) fn retain(restored: &Connection, current: &Connection) -> Result<(), Error> {
    if !crate::backup::table_exists(restored, "plan_report_starts")? {
        return Ok(());
    }
    let head = crate::events::head(restored)?;
    restored.execute("DELETE FROM plan_report_starts", [])?;
    restored.execute(
        "UPDATE automation_runs SET status = 'needs_attention', attention_cleared = ?1
          WHERE plan_id IS NOT NULL AND status = 'queued'",
        [DISMISSED],
    )?;
    if !crate::backup::table_exists(current, "plan_report_starts")? {
        return Ok(());
    }
    let mut statement = current.prepare("SELECT plan_id, agent_id FROM plan_report_starts")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        restored.execute(
            "INSERT INTO plan_report_starts (plan_id, agent_id, after_event) VALUES (?1, ?2, ?3)",
            params![row.get::<_, String>(0)?, row.get::<_, String>(1)?, head],
        )?;
    }
    Ok(())
}

/// Whether the report of this Plan starts by itself here, for the Agent it names now.
pub(crate) fn starts_here(connection: &Connection, plan: &str) -> Result<bool, Error> {
    Ok(switched_on(connection, plan)?.is_some())
}

fn switched_on(connection: &Connection, plan: &str) -> Result<Option<(String, i64)>, Error> {
    let found: Option<(String, i64)> = connection
        .prepare_cached("SELECT agent_id, after_event FROM plan_report_starts WHERE plan_id = ?1")?
        .query_row([plan], |row| Ok((row.get(0)?, row.get(1)?)))
        .optional()?;
    Ok(match found {
        Some(found)
            if crate::plan_reviews::report_agent(connection, plan)? == Some(found.0.clone()) =>
        {
            Some(found)
        }
        _ => None,
    })
}

/// Follows your choice of how the Plan is reviewed: choosing who writes the report
/// switches its start on here, and reviewing ticket by ticket switches it off.
pub(crate) fn follow_review_choice(
    connection: &Connection,
    plan: &str,
    once: bool,
) -> Result<(), Error> {
    let agent = crate::plan_reviews::report_agent(connection, plan)?.filter(|_| once);
    let Some(agent) = agent else {
        connection.execute("DELETE FROM plan_report_starts WHERE plan_id = ?1", [plan])?;
        let queued = connection
            .prepare_cached(
                "SELECT id FROM automation_runs
                  WHERE plan_id = ?1 AND status = 'queued' AND by_hand = 0",
            )?
            .query_map([plan], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        for run in queued {
            end(connection, &run, Cause::TurnedOff)?;
        }
        return Ok(());
    };
    connection.execute(
        "INSERT INTO plan_report_starts (plan_id, agent_id, after_event) VALUES (?1, ?2, ?3)
         ON CONFLICT(plan_id) DO UPDATE SET agent_id = excluded.agent_id,
           after_event = excluded.after_event
         WHERE agent_id <> excluded.agent_id",
        params![plan, agent, crate::events::head(connection)?],
    )?;
    Ok(())
}

/// A ticket of a Plan moved on this computer.
pub(crate) fn arrive(connection: &Connection, event: &WorkspaceEvent) -> Result<bool, Error> {
    let plan: Option<String> = connection
        .prepare_cached("SELECT plan_id FROM tickets WHERE id = ?1 AND trashed = 0")?
        .query_row([&event.ticket_id], |row| row.get(0))
        .optional()?
        .flatten();
    match plan {
        Some(plan) => changed(connection, &plan, event.id, &event.at),
        None => Ok(false),
    }
}

/// A ticket went to the Trash on this computer, which the event log does not say.
pub(crate) fn trashed(connection: &Connection, ticket: &str) -> Result<(), Error> {
    use crate::events::Acting;
    match crate::events::actor(connection)? {
        None | Some(Acting::Sync) => {}
        Some(Acting::Automation | Acting::StatusSetup | Acting::Silent) => return Ok(()),
    }
    let plan: Option<String> = connection
        .prepare_cached("SELECT plan_id FROM tickets WHERE id = ?1")?
        .query_row([ticket], |row| row.get(0))
        .optional()?
        .flatten();
    if let Some(plan) = plan {
        // Every change before this one is older than it, so it counts as the next.
        let event = crate::events::head(connection)? + 1;
        changed(connection, &plan, event, "now")?;
    }
    Ok(())
}

/// A Plan's tickets changed on this computer: a move, the Trash, or one taken out. If
/// none is open now, the report starts, once for each such list.
pub(crate) fn changed(
    connection: &Connection,
    plan: &str,
    event: i64,
    at: &str,
) -> Result<bool, Error> {
    let Some((agent, after)) = switched_on(connection, plan)? else {
        return Ok(false);
    };
    if event <= after
        || crate::plans::ensure_active(connection, plan).is_err()
        || crate::plan_reviews::ensure_report_due(connection, plan).is_err()
    {
        return Ok(false);
    }
    let list = crate::plan_reviews::ticket_list(connection, plan)?;
    let started: bool = connection
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM plan_report_runs WHERE plan_id = ?1 AND list = ?2)",
        )?
        .query_row(params![plan, list], |row| row.get(0))?;
    if started || crate::plan_reviews::reported(connection, plan)? {
        return Ok(false);
    }
    let agent = match step_agent(connection, &agent) {
        Err(Error::AutomationAgentNotFound(_)) => return Ok(false),
        other => other?,
    };
    if !runs_unattended(&agent) {
        return Ok(false);
    }
    queue(connection, plan, &agent, &list, Some((event, at)))?;
    Ok(true)
}

/// Ends the runs that write about a list of tickets their Plan no longer holds,
/// whoever changed it: a move here, on another computer, or the Trash.
pub(crate) fn stop_stale(connection: &Connection) -> Result<(), Error> {
    for run in stale(connection)? {
        end(connection, &run, Cause::TurnedOff)?;
    }
    Ok(())
}

/// Those runs. Sync can bring a second visit of Done and no move to tell of it.
pub(crate) fn stale(connection: &Connection) -> Result<Vec<String>, Error> {
    let live = connection
        .prepare_cached(
            "SELECT r.id, p.plan_id, p.list
               FROM plan_report_runs p JOIN automation_runs r ON r.id = p.run_id
              WHERE r.outcome IS NULL AND r.status IN ('queued', 'running')",
        )?
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut stale = Vec::new();
    for (run, plan, list) in live {
        if crate::plan_reviews::ticket_list(connection, &plan)? != list {
            stale.push(run);
        }
    }
    Ok(stale)
}

/// Puts the report's run in line. One that starts by itself waits as long as Undo shows.
fn queue(
    connection: &Connection,
    plan: &str,
    agent: &AutomationAgent,
    list: &str,
    // The event and time of the change that started it.
    by_itself: Option<(i64, &str)>,
) -> Result<String, Error> {
    let run = Uuid::new_v4().to_string();
    connection.execute(
        &format!(
            "INSERT INTO automation_runs
               (id, plan_id, owner_name, event_id, event, definition, status, by_hand, not_before)
             VALUES (?1, ?2, ?3, ?4, 'null', ?5, 'queued', ?6,
               strftime('%Y-%m-%dT%H:%M:%fZ', ?7, '+{UNDO_SECONDS} seconds'))"
        ),
        params![
            run,
            plan,
            agent.settings.name,
            by_itself.map_or(crate::events::head(connection)?, |(event, _)| event),
            serde_json::to_string(&definition(&agent.settings.name, &agent.id, None))?,
            by_itself.is_none(),
            by_itself.map(|(_, at)| at),
        ],
    )?;
    connection.execute(
        "INSERT INTO plan_report_runs (run_id, plan_id, agent_id, list) VALUES (?1, ?2, ?3, ?4)",
        params![run, plan, agent.id, list],
    )?;
    Ok(run)
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// The report's Agent at work on this computer, or why it stopped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportWriting {
    // To stop it.
    pub run: String,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat_id: Option<String>,
    // Why it ended without a report.
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped: Option<String>,
    /// In line to start by itself, so Undo still keeps it from starting.
    pub starting: bool,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// A Plan whose report can start by itself, and whether it does on this computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportSwitch {
    pub plan_id: String,
    pub plan: String,
    pub agent: String,
    pub on: bool,
}

/// The name of an Agent whose app a person drives, which writes no report alone.
pub(crate) fn needs_driving(connection: &Connection, agent: &str) -> Result<Option<String>, Error> {
    let agent = step_agent(connection, agent)?;
    Ok((!runs_unattended(&agent)).then_some(agent.settings.name))
}

impl Workspace {
    /// The Plans reviewed once, by name, as Settings lists their switches.
    pub fn plan_report_switches(&self) -> Result<Vec<ReportSwitch>, Error> {
        self.read(|workspace| {
            let connection = &workspace.connection;
            let plans = connection
                .prepare_cached("SELECT id, name FROM plans WHERE archived = 0 ORDER BY name, id")?
                .query_map([], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            let mut switches = Vec::new();
            for (plan_id, plan) in plans {
                if !crate::plan_reviews::reviewed_once(connection, &plan_id)? {
                    continue;
                }
                let Some(agent) = crate::plan_reviews::report_agent(connection, &plan_id)? else {
                    continue;
                };
                let agent = match step_agent(connection, &agent) {
                    Err(Error::AutomationAgentNotFound(_)) => continue,
                    other => other?,
                };
                if !runs_unattended(&agent) {
                    continue;
                }
                let on = starts_here(connection, &plan_id)?;
                switches.push(ReportSwitch {
                    plan_id,
                    plan,
                    agent: agent.settings.name,
                    on,
                });
            }
            Ok(switches)
        })
    }

    /// Switches a Plan's report on or off on this computer. Only a person does.
    pub fn switch_plan_report(&mut self, plan: &str, on: bool) -> Result<(), Error> {
        write_scope::run(&self.connection, |scope| {
            if !crate::workflows::outcomes::person_decides(scope, None)? {
                return Err(Error::ProjectStatus(
                    "Only a person switches a Plan's report, in ticketd.".into(),
                ));
            }
            follow_review_choice(
                scope,
                plan,
                on && crate::plan_reviews::reviewed_once(scope, plan)?,
            )
        })
    }
}

/// The newest start of this Plan's report here, while it still has something to say.
pub(crate) fn writing(connection: &Connection, plan: &str) -> Result<Option<ReportWriting>, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT r.id, p.chat_id, r.status, COALESCE(r.reason, ''), r.attention_cleared,
                    r.outcome IS NOT NULL, r.by_hand
               FROM plan_report_runs p JOIN automation_runs r ON r.id = p.run_id
              WHERE p.plan_id = ?1 ORDER BY r.rowid DESC LIMIT 1",
        )?
        .query_row([plan], |row| {
            let status: String = row.get(2)?;
            let reported: bool = row.get(5)?;
            let going = matches!(status.as_str(), "queued" | "running" | "taken_over");
            let stopped = (status == "needs_attention" && !row.get::<_, bool>(4)?)
                .then(|| row.get::<_, String>(3))
                .transpose()?;
            Ok(
                (!reported && (going || stopped.is_some())).then_some(ReportWriting {
                    run: row.get(0)?,
                    chat_id: row.get(1)?,
                    stopped,
                    starting: status == "queued" && !row.get::<_, bool>(6)?,
                }),
            )
        })
        .optional()?
        .flatten())
}

/// A run that writes a report, as its row says.
pub(crate) struct ReportRun {
    pub(crate) run: String,
    pub(crate) agent_name: String,
    plan: String,
    agent: String,
    status: String,
    asked: bool,
    reported: bool,
    chat_id: Option<String>,
    baseline: Option<String>,
    /// The tickets and linked work the folder was prepared from.
    saw: Option<String>,
    version: Option<String>,
}

fn report_run(
    connection: &Connection,
    filter: &str,
    value: &str,
) -> Result<Option<ReportRun>, Error> {
    Ok(connection
        .prepare_cached(&format!(
            "SELECT r.id, COALESCE(r.owner_name, 'Agent'), p.plan_id, p.agent_id, r.status,
                    r.asked, r.outcome IS NOT NULL, p.chat_id, p.baseline, p.saw, p.version
               FROM plan_report_runs p JOIN automation_runs r ON r.id = p.run_id
              WHERE {filter} = ?1 ORDER BY r.rowid DESC LIMIT 1"
        ))?
        .query_row([value], |row| {
            Ok(ReportRun {
                run: row.get(0)?,
                agent_name: row.get(1)?,
                plan: row.get(2)?,
                agent: row.get(3)?,
                status: row.get(4)?,
                asked: row.get(5)?,
                reported: row.get(6)?,
                chat_id: row.get(7)?,
                baseline: row.get(8)?,
                saw: row.get(9)?,
                version: row.get(10)?,
            })
        })
        .optional()?)
}

/// The Plan's Done tickets, oldest first.
fn done_tickets(connection: &Connection, plan: &str) -> Result<Vec<Ticket>, Error> {
    connection
        .prepare_cached(
            "SELECT reference FROM tickets WHERE plan_id = ?1 AND trashed = 0 ORDER BY number",
        )?
        .query_map([plan], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?
        .iter()
        .map(|reference| read_ticket(connection, reference))
        .filter(|ticket| !matches!(ticket, Ok(ticket) if ticket.status != Status::Done))
        .collect()
}

fn command_line(plan: &str) -> String {
    format!(
        "  ticketd plan report {plan} --brief \"The result in one line, then what proves it\" \\\n    \
         --point \"met|What was asked|What shows it|T-1\" --not-tried \"What you did not try\"\n\
         Give one --point for each point of the spec, or of the Plan's purpose: met, failed or \
         not_tried. The last part is the proof: the ticket whose check or evidence shows it, or \
         file:ID for a File that does (`ticketd attachment list --ticket T-1`); leave it out when \
         there is none."
    )
}

fn first_message(
    connection: &Connection,
    plan: &str,
    done: &[Ticket],
    folder: &str,
    instructions: &str,
    name: &str,
) -> Result<String, Error> {
    let record = crate::plans::get(connection, plan)?;
    let mut message = format!("You report the result of the Plan \"{}\".", record.name);
    if let Some(request) = crate::plan_reviews::unanswered_request(connection, plan)? {
        message.push_str(&format!(
            "\n\nThe person asked for a change: {}\nIt was done in {}. Answer this first.",
            request.words, request.reference
        ));
    }
    let references: Vec<&str> = done
        .iter()
        .map(|ticket| ticket.reference.as_str())
        .collect();
    message.push_str(&format!(
        "\n\nRead the Plan with `ticketd plan context {plan}` and each ticket with `ticketd show \
         REF`. Run it as `ticketd`, by that name, one command per call, with nothing chained, \
         piped or redirected.\nDone tickets: {}.\nYour folder: {folder}. It holds the work of \
         those tickets.\nYou may read files and run checks. You may not change files. Don't push, \
         and leave other branches alone.\n\nSay which version you looked at, what failed or was \
         not tried, and who closed what. A failed, skipped or outdated check is never \"met\". \
         When you are done, give exactly one report:\n{}",
        references.join(", "),
        command_line(plan)
    ));
    message.push_str(&format!("\n\nYou are {name}."));
    if !instructions.trim().is_empty() {
        message.push_str(&format!(" {}", instructions.trim()));
    }
    Ok(message)
}

fn reason(words: impl Into<String>) -> Error {
    Error::AutomationRun(words.into())
}

/// The tickets of a Plan and the work linked on them.
pub(crate) type LookedAt = (Vec<SeenTicket>, Vec<String>);

impl ReportRun {
    /// The tickets and linked work this run's report is about.
    pub(crate) fn looked_at(&self) -> Result<Option<LookedAt>, Error> {
        let (Some(saw), Some(version)) = (&self.saw, &self.version) else {
            return Ok(None);
        };
        Ok(Some((
            serde_json::from_str(saw)?,
            serde_json::from_str(version)?,
        )))
    }
}

impl Workspace {
    /// The person starts the Agent that writes the report, which the Plan names. It
    /// never waits for a place, but takes one. Refused while it is already at work.
    pub fn start_plan_report(&mut self, request_id: &str, plan: &str) -> Result<String, Error> {
        if request_id.trim().is_empty() {
            return Err(Error::EmptyRequestId);
        }
        let canonical = serde_json::to_string(&("start_plan_report", plan))?;
        write_scope::run(&self.connection, |scope| {
            if let Some(done) = write_scope::replay_outcome(scope, request_id, &canonical)? {
                return Ok(done);
            }
            crate::upload_destination::reject_reserved_request(scope, request_id)?;
            if !crate::workflows::outcomes::person_decides(scope, None)? {
                return Err(Error::ProjectStatus(
                    "Only a person starts a Plan's report, in ticketd.".into(),
                ));
            }
            crate::plans::ensure_active(scope, plan)?;
            crate::plan_reviews::ensure_report_due(scope, plan)?;
            let Some(agent) = crate::plan_reviews::report_agent(scope, plan)? else {
                return Err(reason("choose who writes the report"));
            };
            let agent = match step_agent(scope, &agent) {
                Err(Error::AutomationAgentNotFound(_)) => {
                    return Err(reason("that Agent was deleted. Choose another Agent"));
                }
                other => other?,
            };
            if !runs_unattended(&agent) {
                return Err(reason(format!(
                    "{} runs with an app you drive, which can't write a report alone. Choose \
                     another Agent",
                    agent.settings.name
                )));
            }
            if writing(scope, plan)?.is_some_and(|writing| writing.stopped.is_none()) {
                return Err(reason("the report is already being written"));
            }
            scope.execute(
                "UPDATE automation_runs SET attention_cleared = 2
                  WHERE plan_id = ?1 AND status = 'needs_attention' AND attention_cleared = 0",
                [plan],
            )?;
            let list = crate::plan_reviews::ticket_list(scope, plan)?;
            let run = queue(scope, plan, &agent, &list, None)?;
            write_scope::save_outcome(scope, request_id, &canonical, &run)?;
            Ok(run)
        })
    }

    /// The run whose Chat writes now, if a Chat writes. A Chat that is not the report's
    /// own is refused, and so is a folder that no longer reads as it did.
    pub(crate) fn check_report_writer(&self, plan: &str) -> Result<Option<ReportRun>, Error> {
        let Some(chat) = crate::chats::writer_chat(&self.connection)? else {
            return Ok(None);
        };
        let run = report_run(&self.connection, "p.chat_id", &chat)?
            .filter(|run| run.plan == plan && run.status == "running" && !run.reported)
            .ok_or_else(|| {
                Error::ProjectStatus(
                    "Only the Agent that ticketd started for this Plan writes its report.".into(),
                )
            })?;
        if let Some(baseline) = &run.baseline {
            let baseline: ChangeBaseline = serde_json::from_str(baseline)?;
            if let Some(changed) = self.changed_project_files(&baseline)? {
                return Err(reason(format!(
                    "you may not change files, but {changed}. Put it back and give your report again"
                )));
            }
        }
        Ok(Some(run))
    }

    pub(crate) fn report_given(&self, run: &str) -> Result<(), Error> {
        self.connection.execute(
            "UPDATE automation_runs SET outcome = 'report' WHERE id = ?1",
            [run],
        )?;
        Ok(())
    }

    pub(super) fn is_report_run(&self, run: &str) -> Result<bool, Error> {
        Ok(report_run(&self.connection, "r.id", run)?.is_some())
    }

    pub(super) fn advance_report_run(
        &mut self,
        run_id: &str,
        outcome: Option<StepOutcome>,
    ) -> Result<RunAction, Error> {
        match outcome {
            None => self.begin_report_run(run_id),
            Some(outcome) => self.report_turn_ended(run_id, outcome),
        }
    }

    /// The folder of a Plan: one worktree with the work of every Done ticket. Without a
    /// Project, an empty one; without Git, the Project's.
    fn prepare_plan_folder(
        &mut self,
        plan: &str,
        done: &[Ticket],
    ) -> Result<Result<String, String>, Error> {
        let Some(first) = done.iter().find(|ticket| ticket.project_id.is_some()) else {
            let database = self
                .connection
                .path()
                .filter(|path| !path.is_empty())
                .ok_or_else(|| reason("the Workspace has no folder on this computer"))?;
            let folder = PathBuf::from(format!("{database}.steps")).join(plan);
            std::fs::create_dir_all(&folder)?;
            return Ok(Ok(folder.to_string_lossy().into_owned()));
        };
        let project = match project_folder(self, first)? {
            Ok(Some(project)) => project,
            Ok(None) => return Ok(Err("The Project of this Plan is gone.".to_owned())),
            Err(words) => return Ok(Err(words)),
        };
        let shared = project.to_string_lossy().into_owned();
        let checkout = command(&project, Hooks::Off)
            .ok()
            .and_then(|mut git| {
                git.args(["rev-parse", "--is-inside-work-tree"])
                    .output()
                    .ok()
            })
            .is_some_and(|output| output.status.success());
        if !checkout {
            return Ok(Ok(shared));
        }
        let Some(choices) = self.worktree_branch_choices(&project)? else {
            return Ok(Err(
                "This folder is not a registered checkout of the Project.".to_owned(),
            ));
        };
        let mut linked = Vec::new();
        for ticket in done
            .iter()
            .filter(|ticket| ticket.project_id == first.project_id)
        {
            linked.extend(self.linked_commits(ticket)?);
        }
        let id = Uuid::new_v5(
            &Uuid::NAMESPACE_OID,
            format!("plan-folder:{plan}").as_bytes(),
        );
        let existing = self
            .managed_worktrees()?
            .into_iter()
            .find(|worktree| worktree.id == id);
        let branch = match &existing {
            Some(worktree) => worktree.branch.clone(),
            None => {
                let name = format!("ticketd/plan-{}", plan.get(..8).unwrap_or(plan));
                let mut branch = name.clone();
                let mut number = 2;
                while choices.local_branches.contains(&branch) {
                    branch = format!("{name}-{number}");
                    number += 1;
                }
                branch
            }
        };
        let options = NewManagedWorktree {
            base_ref: choices.default_ref,
            branch,
        };
        let owner = WorktreeOwner::Plan(plan.to_owned());
        Ok(
            match self.prepare_worktree(&owner, id, &project, &options, &linked)? {
                PreparedWorktree::Ready(worktree) => {
                    Ok(worktree.path.to_string_lossy().into_owned())
                }
                PreparedWorktree::NotYet(_) => Err(
                    "ticketd could not bring the work of every Done ticket together. Check that \
                     their commits are on this computer and don't clash, then start again."
                        .to_owned(),
                ),
            },
        )
    }

    fn begin_report_run(&mut self, run_id: &str) -> Result<RunAction, Error> {
        let Some(run) = report_run(&self.connection, "r.id", run_id)? else {
            return Err(Error::AutomationRunNotFound(run_id.to_owned()));
        };
        if run.status != "running" {
            return Ok(RunAction::Ended);
        }
        // A ticket that opened stops the start without a word.
        if crate::plan_reviews::ensure_report_due(&self.connection, &run.plan).is_err() {
            write_scope::run(&self.connection, |scope| {
                end(scope, run_id, Cause::TurnedOff)
            })?;
            return Ok(RunAction::Ended);
        }
        // Read before the folder is made, so what is linked meanwhile counts as newer.
        let (saw, version) = crate::plan_reviews::looked_at(&self.connection, &run.plan)?;
        let done = done_tickets(&self.connection, &run.plan)?;
        // All of this runs Git, so never under the write lock.
        let folder = match self.prepare_plan_folder(&run.plan, &done) {
            Ok(Ok(folder)) => folder,
            Ok(Err(words)) => return self.stop_report_run(run_id, words),
            Err(error @ (Error::Database(_) | Error::Directory(_))) => return Err(error),
            Err(error) => {
                return self.stop_report_run(
                    run_id,
                    format!("ticketd could not prepare the folder. {error}"),
                );
            }
        };
        let baseline =
            serde_json::to_string(&self.capture_change_baseline(&ChangeTarget::Folder {
                path: PathBuf::from(&folder),
            })?)?;
        let agent = match step_agent(&self.connection, &run.agent) {
            Ok(agent) if runs_unattended(&agent) => for_step(agent, StepAccess::Check),
            Ok(_) | Err(Error::AutomationAgentNotFound(_)) => {
                return self.stop_report_run(
                    run_id,
                    "That Agent can't write the report any more. Choose another Agent.".to_owned(),
                );
            }
            Err(error) => return Err(error),
        };
        self.in_write_scope(|workspace| {
            let connection = &workspace.connection;
            if report_run(connection, "r.id", run_id)?.is_none_or(|run| run.status != "running") {
                return Ok(RunAction::Ended);
            }
            let message = first_message(
                connection,
                &run.plan,
                &done,
                &folder,
                &agent.settings.instructions,
                &agent.settings.name,
            )?;
            let name = crate::plans::get(connection, &run.plan)?.name;
            let chat = create_chat_in(
                connection,
                Some(&format!("{run_id}:chat")),
                NewChat {
                    title: Some(format!("Report: {name}")),
                    harness: agent.settings.harness.as_str().to_owned(),
                    execution_folder: folder.clone(),
                    folder_managed: false,
                    links: vec![ChatLink {
                        kind: ChatLinkKind::Plan,
                        id: run.plan.clone(),
                    }],
                },
            )?;
            connection.execute(
                "UPDATE chats SET automation_run_id = ?2 WHERE id = ?1",
                params![chat.id, run_id],
            )?;
            connection.execute(
                "UPDATE plan_report_runs SET chat_id = ?2, baseline = ?3, saw = ?4, version = ?5
                  WHERE run_id = ?1",
                params![
                    run_id,
                    chat.id,
                    baseline,
                    serde_json::to_string(&saw)?,
                    serde_json::to_string(&version)?
                ],
            )?;
            connection.execute(
                "UPDATE automation_runs SET definition = ?2 WHERE id = ?1",
                params![
                    run_id,
                    serde_json::to_string(&definition(
                        &agent.settings.name,
                        &agent.id,
                        Some(folder.clone())
                    ))?
                ],
            )?;
            connection.execute(
                "INSERT INTO automation_run_steps (run_id, position, step_id, status, chat_id)
                 VALUES (?1, 0, ?2, 'running', ?3)",
                params![run_id, WORK, chat.id],
            )?;
            crate::dispatch::before_authority_change(connection)?;
            Ok(RunAction::RunAgent(AgentStart {
                step_id: WORK.to_owned(),
                chat_id: chat.id,
                agent,
                started_by: StartedBy::Step { message },
                number: Some(1),
            }))
        })
    }

    fn stop_report_run(&mut self, run_id: &str, words: String) -> Result<RunAction, Error> {
        let ended = RunEnd::NeedsAttention { reason: words };
        write_scope::run(&self.connection, |scope| {
            end(scope, run_id, Cause::Path(&ended))
        })?;
        Ok(RunAction::End(ended))
    }

    fn report_turn_ended(
        &mut self,
        run_id: &str,
        outcome: StepOutcome,
    ) -> Result<RunAction, Error> {
        self.in_write_scope(|workspace| {
            let connection = &workspace.connection;
            let Some(run) = report_run(connection, "r.id", run_id)? else {
                return Err(Error::AutomationRunNotFound(run_id.to_owned()));
            };
            if run.status != "running" {
                return Ok(RunAction::Ended);
            }
            let ended = match outcome {
                StepOutcome::Failed { reason } => RunEnd::NeedsAttention { reason },
                StepOutcome::Completed | StepOutcome::Branched { .. } if run.reported => {
                    RunEnd::Completed
                }
                StepOutcome::Completed | StepOutcome::Branched { .. } => {
                    if !run.asked
                        && let Some(chat_id) = run.chat_id.clone()
                    {
                        let agent =
                            for_step(step_agent(connection, &run.agent)?, StepAccess::Check);
                        connection.execute(
                            "UPDATE automation_runs SET asked = 1 WHERE id = ?1",
                            [run_id],
                        )?;
                        return Ok(RunAction::RunAgent(AgentStart {
                            step_id: WORK.to_owned(),
                            chat_id,
                            agent,
                            started_by: StartedBy::Step {
                                message: format!(
                                    "You have not given a report yet. Give exactly one now:\n{}",
                                    command_line(&run.plan)
                                ),
                            },
                            number: Some(2),
                        }));
                    }
                    RunEnd::NeedsAttention {
                        reason: format!("{} stopped before a report.", run.agent_name),
                    }
                }
            };
            crate::dispatch::before_authority_change(connection)?;
            let (status, why) = match &ended {
                RunEnd::NeedsAttention { reason } if !run.reported => {
                    ("failed", Some(reason.as_str()))
                }
                RunEnd::NeedsAttention { .. } | RunEnd::Completed => ("completed", None),
            };
            connection.execute(
                &format!("UPDATE automation_run_steps SET status = ?2, reason = ?3, ended_at = {NOW} WHERE run_id = ?1 AND status = 'running'"),
                params![run_id, status, why],
            )?;
            end(connection, run_id, Cause::Path(&ended))?;
            Ok(RunAction::End(ended))
        })
    }
}
