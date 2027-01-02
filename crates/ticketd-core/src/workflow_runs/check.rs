//! A check is an Agent's look at work it did not do. It names what was linked on the
//! ticket when it looked, and counts for that and nothing newer.

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::workflows::{OutcomeWay, WorkflowResultOrigin, WorkflowWay, name_key, ways_at};
use crate::{DecisionKind, Error, GithubPullRequest, Status, StepWho, Ticket, read_ticket};

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
// What a result given at a check step carries, on its update and on its move.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckRecord {
    // The check step.
    pub step: String,
    // The outcome leads on, not back.
    pub passed: bool,
    // The check passed and nothing newer was linked while it ran.
    pub counts: bool,
    // What was linked on the ticket when the Agent looked.
    pub looked_at: Vec<String>,
    // The commit a person reads.
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
// The check that brought a ticket to where it is, or that it still waits on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaceCheck {
    pub step: String,
    // The name of the outcome, such as "Passed".
    pub outcome: String,
    pub passed: bool,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
    // The update with the result.
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity_id: Option<String>,
    // A newer version was linked since the Agent looked.
    pub outdated: bool,
    // The newest commit it didn't look at.
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub newer_revision: Option<String>,
    // The Agent that linked that commit, where one did.
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub newer_by: Option<String>,
}

/// One version linked on a ticket, and the Agent that linked it, where one did.
pub(crate) struct Linked {
    item: String,
    by: Option<String>,
}

/// Every version a check looks at: linked commits, pull requests and their latest
/// known change, files and Artifact versions.
pub(crate) fn linked(connection: &Connection, ticket: &str) -> Result<Vec<Linked>, Error> {
    let mut statement = connection.prepare_cached(
        "WITH by_record(kind, record_id, agent_id) AS (
             SELECT kind, record_id, agent_id FROM record_origins
              WHERE ticket_id = ?1 AND agent_id IS NOT NULL
                AND kind IN ('evidence', 'attachment_link'))
         SELECT CASE e.kind WHEN 'commit' THEN 'commit:' ELSE 'pr:' END || trim(e.value),
                (SELECT agent_id FROM by_record b
                  WHERE b.kind = 'evidence' AND b.record_id = e.id)
           FROM evidence e
          WHERE e.ticket_id = ?1 AND e.kind IN ('commit', 'pull_request')
         UNION ALL
         SELECT 'file:' || t.attachment_id,
                (SELECT agent_id FROM by_record b
                  WHERE b.kind = 'attachment_link' AND b.record_id = t.attachment_id)
           FROM ticket_attachments t WHERE t.ticket_id = ?1
         UNION ALL
         SELECT 'file:' || r.attachment_id || ':' || r.id,
                (SELECT agent_id FROM by_record b
                  WHERE b.kind = 'attachment_link' AND b.record_id = r.attachment_id)
           FROM attachment_revisions r
           JOIN ticket_attachments t ON t.attachment_id = r.attachment_id
          WHERE t.ticket_id = ?1
         UNION ALL
         SELECT 'artifact:' || a.artifact_id || ':' || v.id, json_extract(v.origin, '$.agent_id')
           FROM artifact_references a
           LEFT JOIN artifacts current ON current.id = a.artifact_id
           JOIN artifact_versions v ON v.id =
                CASE a.version_id WHEN '' THEN current.current_version_id ELSE a.version_id END
          WHERE (a.owner_kind = 'ticket' AND a.owner_id = ?1)
             OR (a.owner_kind = 'evidence'
                 AND a.owner_id IN (SELECT id FROM evidence WHERE ticket_id = ?1))",
    )?;
    let mut items = statement
        .query_map([ticket], |row| {
            Ok(Linked {
                item: row.get(0)?,
                by: row.get(1)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    // A push to a linked pull request links nothing new, so its head counts too, as far
    // as this computer has read it.
    let mut heads = Vec::new();
    for linked in &items {
        if let Some(url) = linked.item.strip_prefix("pr:")
            && let Some(key) = GithubPullRequest::from_url(url)
            && let Some(head) = crate::pull_requests::known_head(connection, &key)?
        {
            heads.push(Linked {
                item: format!("{}#{head}", linked.item),
                by: linked.by.clone(),
            });
        }
    }
    items.extend(heads);
    Ok(items)
}

pub(crate) fn is_newer(looked_at: &[String], item: &str) -> bool {
    if looked_at.iter().any(|seen| seen == item) {
        return false;
    }
    // A head seen for the first time is not a newer one.
    match item.strip_prefix("pr:").and_then(|pr| pr.split_once('#')) {
        Some((url, _)) => {
            let head = format!("pr:{url}#");
            looked_at.iter().any(|seen| seen.starts_with(&head))
        }
        None => true,
    }
}

/// What a check that started with `seen` may say it looked at: what was there, and what
/// the checking Agent linked itself, such as its proof. `true` when nothing else came.
pub(crate) fn looked_at(
    connection: &Connection,
    ticket: &str,
    seen: Vec<String>,
    agent: &str,
) -> Result<(Vec<String>, bool), Error> {
    let mut all = seen;
    let mut complete = true;
    for linked in linked(connection, ticket)? {
        if !is_newer(&all, &linked.item) {
            continue;
        }
        if linked.by.as_deref() == Some(agent) {
            all.push(linked.item);
        } else {
            complete = false;
        }
    }
    Ok((all, complete))
}

pub(crate) fn items(connection: &Connection, ticket: &str) -> Result<Vec<String>, Error> {
    Ok(linked(connection, ticket)?
        .into_iter()
        .map(|linked| linked.item)
        .collect())
}

/// The commit a person reads: the last one linked.
pub(crate) fn revision(looked_at: &[String]) -> Option<String> {
    looked_at
        .iter()
        .rev()
        .find_map(|item| item.strip_prefix("commit:"))
        .map(|sha| sha.get(..7).unwrap_or(sha).to_owned())
}

/// A check is an Agent's step with one outcome to a person's review or the end, and one
/// back. Outcomes to Needs info and Duplicate don't count.
pub(crate) fn is_check(
    connection: &Connection,
    ticket: &Ticket,
    step: &str,
    who: Option<&StepWho>,
) -> Result<bool, Error> {
    if !matches!(who, Some(StepWho::Agent { .. })) {
        return Ok(false);
    }
    let ways = ways_at(connection, ticket, step)?;
    let mut ways = ways
        .iter()
        .filter(|way| way.way != OutcomeWay::Pause && way.to.kind != Status::Duplicate);
    let (Some(first), Some(second), None) = (ways.next(), ways.next(), ways.next()) else {
        return Ok(false);
    };
    let forward = match (
        first.way == OutcomeWay::Back,
        second.way == OutcomeWay::Back,
    ) {
        (true, false) => second,
        (false, true) => first,
        _ => return Ok(false),
    };
    Ok(forward.way == OutcomeWay::End || leads_to_review(connection, forward)?)
}

fn leads_to_review(connection: &Connection, way: &WorkflowWay) -> Result<bool, Error> {
    if way.to.kind != Status::InReview {
        return Ok(false);
    }
    Ok(connection
        .prepare_cached(
            "SELECT NOT EXISTS(SELECT 1 FROM workflow_steps WHERE status_id = ?1
                AND json_extract(who, '$.kind') IN ('holder', 'agent', 'nobody'))",
        )?
        .query_row([&way.to.id], |row| row.get(0))?)
}

struct Given {
    result: WorkflowResultOrigin,
    agent_id: Option<String>,
    agent: Option<String>,
}

/// The results given on a ticket, newest first, as every computer has them.
fn results(connection: &Connection, ticket: &str) -> Result<Vec<Given>, Error> {
    let mut statement = connection.prepare_cached(
        "SELECT workflow_outcome, agent_id, actor FROM record_origins
          WHERE ticket_id = ?1 AND workflow_outcome IS NOT NULL
          ORDER BY created_at DESC, rowid DESC",
    )?;
    let rows = statement
        .query_map([ticket], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, Option<String>>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    rows.into_iter()
        .map(|(json, agent_id, agent)| {
            Ok(Given {
                result: serde_json::from_str(&json)?,
                agent_id,
                agent,
            })
        })
        .collect()
}

/// Whether the latest check of the ticket still stands: it passed and nothing newer is
/// linked. `None` when no Agent checked it.
pub(crate) fn stands(connection: &Connection, ticket: &str) -> Result<Option<bool>, Error> {
    let Some(check) = results(connection, ticket)?
        .into_iter()
        .find_map(|given| given.result.check)
    else {
        return Ok(None);
    };
    Ok(Some(
        check.passed
            && !items(connection, ticket)?
                .iter()
                .any(|item| is_newer(&check.looked_at, item)),
    ))
}

/// The Agents that did work on the ticket since the last check that counted. None of
/// them may check it: their outcomes at steps that are no check.
pub(crate) fn authors(connection: &Connection, ticket: &str) -> Result<Vec<String>, Error> {
    let mut authors: Vec<String> = Vec::new();
    for given in results(connection, ticket)? {
        match given.result.check {
            Some(check) if check.counts => break,
            Some(_) => {}
            None => {
                if let Some(agent) = given.agent_id
                    && !authors.contains(&agent)
                {
                    authors.push(agent);
                }
            }
        }
    }
    Ok(authors)
}

pub(crate) fn own_work(agent: &str, reference: &str) -> Error {
    Error::AutomationRun(format!(
        "{agent} did work on {reference}, so it can't check it. Choose another Agent"
    ))
}

/// The latest check of this visit: the one that moved the ticket here, or one that was
/// given here and did not move it.
pub(crate) fn of_visit(
    connection: &Connection,
    ticket: &str,
    visit: &str,
) -> Result<Option<PlaceCheck>, Error> {
    // Most tickets never had one.
    let any: bool = connection
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM record_origins
              WHERE ticket_id = ?1 AND json_type(workflow_outcome, '$.check') IS NOT NULL)",
        )?
        .query_row([ticket], |row| row.get(0))?;
    if !any {
        return Ok(None);
    }
    let Some((given, check)) = results(connection, ticket)?
        .into_iter()
        .find_map(|mut given| given.result.check.take().map(|check| (given, check)))
    else {
        return Ok(None);
    };
    if given.result.visit.as_deref() != Some(visit)
        && given.result.source_visit.as_deref() != Some(visit)
    {
        return Ok(None);
    }
    let newer: Vec<String> = items(connection, ticket)?
        .into_iter()
        .filter(|item| is_newer(&check.looked_at, item))
        .collect();
    let newer_revision = revision(&newer);
    let newer_by = match newer
        .iter()
        .rev()
        .find_map(|item| item.strip_prefix("commit:"))
    {
        Some(sha) => connection
            .prepare_cached(
                "SELECT o.actor FROM evidence e
                   JOIN record_origins o ON o.kind = 'evidence' AND o.record_id = e.id
                  WHERE e.ticket_id = ?1 AND trim(e.value) = ?2 AND o.agent_id IS NOT NULL",
            )?
            .query_row(params![ticket, sha], |row| row.get(0))
            .optional()?,
        None => None,
    };
    Ok(Some(PlaceCheck {
        step: check.step,
        outcome: given.result.name,
        passed: check.passed,
        agent_id: given.agent_id,
        agent: given.agent,
        revision: check.revision,
        activity_id: given.result.activity_id,
        outdated: !newer.is_empty(),
        newer_revision,
        newer_by,
    }))
}

pub(crate) fn seen_by(connection: &Connection, chat: &str) -> Result<Option<Vec<String>>, Error> {
    let seen: Option<String> = connection
        .prepare_cached("SELECT looked_at FROM workflow_chat_work WHERE chat_id = ?1")?
        .query_row([chat], |row| row.get(0))
        .optional()?
        .flatten();
    seen.map(|seen| serde_json::from_str(&seen).map_err(Error::from))
        .transpose()
}

/// A result about to be given at a check step.
pub(crate) struct Weighed {
    record: CheckRecord,
    way: WorkflowWay,
    visit: String,
    /// It passed, but newer work was linked and no person looks at it next: the ticket
    /// waits where it is, to be checked again.
    pub(crate) stays: bool,
}

/// What the result an Agent names means, if its ticket is at a check. Refused when it
/// would pass the Agent's own work.
pub(crate) fn weigh(
    connection: &Connection,
    reference: &str,
    chat: &str,
    visit: &str,
    (agent, name): (&str, &str),
    outcome: &str,
) -> Result<Option<Weighed>, Error> {
    let ticket = read_ticket(connection, reference)?;
    let Some(place) = ticket.place.as_ref() else {
        return Ok(None);
    };
    // A visit that is over, or a name the step lacks, is refused where the ticket moves.
    if place.visit.as_ref().is_none_or(|now| now.id != visit)
        || !is_check(connection, &ticket, &place.step.id, place.step.who.as_ref())?
    {
        return Ok(None);
    }
    let key = name_key(outcome);
    let Some(way) = place
        .ways
        .iter()
        .find(|way| way.outcome == outcome || name_key(&way.name) == key)
    else {
        return Ok(None);
    };
    let passed =
        matches!(way.way, OutcomeWay::On | OutcomeWay::End) && way.to.kind != Status::Duplicate;
    if passed
        && authors(connection, &ticket.id)?
            .iter()
            .any(|id| id == agent)
    {
        return Err(own_work(name, reference));
    }
    let seen = match seen_by(connection, chat)? {
        Some(seen) => seen,
        None => items(connection, &ticket.id)?,
    };
    let (looked_at, complete) = looked_at(connection, &ticket.id, seen, agent)?;
    Ok(Some(Weighed {
        stays: passed && !complete && way.way == OutcomeWay::End,
        record: CheckRecord {
            step: place.step.id.clone(),
            passed,
            counts: passed && complete,
            revision: revision(&looked_at),
            looked_at,
        },
        way: way.clone(),
        visit: visit.to_owned(),
    }))
}

impl Weighed {
    pub(crate) fn counts(&self) -> bool {
        self.record.counts
    }

    /// Puts the check on the update and the move that gave the result.
    pub(crate) fn record_on_move(
        &self,
        connection: &Connection,
        ticket: &str,
        activity: &str,
    ) -> Result<(), Error> {
        connection.execute(
            "UPDATE record_origins SET workflow_outcome =
                    json_set(workflow_outcome, '$.check', json(?3))
              WHERE ticket_id = ?1 AND workflow_outcome IS NOT NULL
                AND ((kind = 'activity' AND record_id = ?2)
                     OR id = (SELECT origin_id FROM ticket_history
                               WHERE ticket_id = ?1 AND kind = 'status'
                               ORDER BY number DESC LIMIT 1))",
            params![ticket, activity, serde_json::to_string(&self.record)?],
        )?;
        Ok(())
    }

    /// Records a check that leaves the ticket where it is: on its update alone.
    pub(crate) fn record_here(
        &self,
        connection: &Connection,
        ticket: &str,
        activity: &str,
    ) -> Result<(), Error> {
        let result = WorkflowResultOrigin {
            waited: None,
            id: self.way.outcome.clone(),
            name: self.way.name.clone(),
            kind: Some(DecisionKind::Outcome),
            visit: Some(self.visit.clone()),
            activity_id: Some(activity.to_owned()),
            source_visit: Some(self.visit.clone()),
            check: Some(self.record.clone()),
        };
        connection.execute(
            "UPDATE record_origins SET workflow_outcome = ?3
              WHERE kind = 'activity' AND ticket_id = ?1 AND record_id = ?2",
            params![ticket, activity, serde_json::to_string(&result)?],
        )?;
        Ok(())
    }
}
