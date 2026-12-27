//! Which version of an Artifact is current, and what waits for a person when offline
//! saves compete (ADR 0058).
//!
//! Nothing here is synced as a verdict. Every desktop derives it from the versions, the
//! kept-aside stale saves and the recorded choices it holds, so desktops with the same
//! facts agree whatever order they learned them in. Timestamps and version numbers never
//! decide.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use rusqlite::{Connection, params};
use uuid::Uuid;

use crate::{
    Artifact, Error, RecordOrigin, Workspace, artifacts,
    format::{
        ChangeToken::{Moves, Unchanged},
        Storage, Table,
        named::Migration,
    },
    provenance,
    sync::{RecordKind, capture},
    write_scope,
};

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[],
    migrations: &[
        Migration {
            id: "artifacts.awaited_payloads",
            requires: &["artifacts.sync"],
            apply: |tx| {
                tx.execute_batch(
                    "-- Member contents that sync named and this desktop has not stored yet. A
                -- backup does without them; contents that were here and are gone still fail it.
                CREATE TABLE artifact_awaited_payloads (
                    payload_id TEXT NOT NULL PRIMARY KEY,
                    attachment_id TEXT NOT NULL,
                    filename TEXT NOT NULL
                );",
                )?;
                Ok(())
            },
            tables: &[Table::omitted(
                "artifact_awaited_payloads",
                "which synced contents this desktop has not downloaded",
                Unchanged,
            )],
        },
        Migration {
            id: "artifacts.acceptance_sync",
            requires: &["artifacts.sync", "artifacts.acceptances"],
            apply: |tx| capture::capture_artifact_acceptances(tx),
            tables: &[],
        },
        Migration {
            id: "artifacts.sync",
            requires: &[
                "artifacts.versions",
                "artifacts.revisions",
                "artifacts.references",
            ],
            apply: |tx| {
                tx.execute_batch(
                    "-- A save whose starting version was no longer current. It is history,
                -- never a contender for current.
                CREATE TABLE artifact_kept_aside (
                    version_id TEXT NOT NULL PRIMARY KEY
                        REFERENCES artifact_versions(id) ON DELETE CASCADE,
                    artifact_id TEXT NOT NULL REFERENCES artifacts(id) ON DELETE CASCADE
                );
                -- `contenders` and `seen` are JSON arrays: the versions the person was
                -- shown, and the earlier choices they knew of.
                CREATE TABLE artifact_choices (
                    id TEXT NOT NULL PRIMARY KEY,
                    artifact_id TEXT NOT NULL REFERENCES artifacts(id) ON DELETE CASCADE,
                    chosen_id TEXT NOT NULL,
                    contenders TEXT NOT NULL,
                    seen TEXT NOT NULL,
                    origin TEXT NOT NULL
                );",
                )?;
                capture::capture_table(tx, "artifacts", RecordKind::Artifact, "id")?;
                for table in [
                    "artifact_versions",
                    "artifact_tags",
                    "artifact_references",
                    "artifact_kept_aside",
                    "artifact_choices",
                ] {
                    capture::capture_table(tx, table, RecordKind::Artifact, "artifact_id")?;
                }
                Ok(())
            },
            tables: &[
                Table::exported("artifact_kept_aside", "version_id, artifact_id", Moves),
                Table::exported(
                    "artifact_choices",
                    "id, artifact_id, chosen_id, contenders, seen, origin",
                    Moves,
                ),
            ],
        },
    ],
};

/// One person's choice between competing versions.
pub(crate) struct Choice {
    pub(crate) id: String,
    pub(crate) chosen: String,
    pub(crate) contenders: BTreeSet<String>,
    pub(crate) seen: BTreeSet<String>,
}

pub(crate) struct Heads {
    /// Where current rests: the one head, or the shared base of the contenders.
    pub(crate) resting: String,
    /// The versions waiting for a choice, in a stable order; empty when current is clear.
    pub(crate) contenders: Vec<String>,
}

/// The heads that no choice sets aside.
///
/// A choice speaks about the contenders it was shown until a later choice, made knowing
/// of it, speaks about the same version. A version is set aside only when every choice
/// still speaking about it picked another, so disagreeing choices leave it contending.
fn live(leaves: &[String], choices: &[Choice]) -> Vec<String> {
    let set_aside = |version: &String| {
        let about: Vec<_> = choices
            .iter()
            .filter(|choice| choice.contenders.contains(version))
            .collect();
        let speaking: Vec<_> = about
            .iter()
            .filter(|choice| !about.iter().any(|later| later.seen.contains(&choice.id)))
            .collect();
        !speaking.is_empty() && speaking.iter().all(|choice| choice.chosen != *version)
    };
    let live: Vec<_> = leaves
        .iter()
        .filter(|leaf| !set_aside(leaf))
        .cloned()
        .collect();
    if live.is_empty() {
        leaves.to_vec()
    } else {
        live
    }
}

pub(crate) fn choices(connection: &Connection, artifact_id: &str) -> Result<Vec<Choice>, Error> {
    let mut statement = connection.prepare_cached(
        "SELECT id, chosen_id, contenders, seen FROM artifact_choices
         WHERE artifact_id = ?1 ORDER BY id",
    )?;
    let rows = statement
        .query_map([artifact_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    rows.into_iter()
        .map(|(id, chosen, contenders, seen)| {
            Ok(Choice {
                id,
                chosen,
                contenders: serde_json::from_str(&contenders)?,
                seen: serde_json::from_str(&seen)?,
            })
        })
        .collect()
}

pub(crate) fn heads(connection: &Connection, artifact_id: &str) -> Result<Heads, Error> {
    let mut statement = connection.prepare_cached(
        "SELECT v.id, v.predecessor_id,
                EXISTS(SELECT 1 FROM artifact_kept_aside k WHERE k.version_id = v.id)
         FROM artifact_versions v WHERE v.artifact_id = ?1",
    )?;
    let versions = statement
        .query_map([artifact_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                (row.get::<_, Option<String>>(1)?, row.get::<_, bool>(2)?),
            ))
        })?
        .collect::<Result<BTreeMap<_, _>, _>>()?;
    let followed: HashSet<&String> = versions
        .values()
        .filter(|(_, aside)| !aside)
        .filter_map(|(predecessor, _)| predecessor.as_ref())
        .collect();
    let leaves: Vec<String> = versions
        .iter()
        .filter(|(id, (_, aside))| !aside && !followed.contains(id))
        .map(|(id, _)| id.clone())
        .collect();
    let mut heads = live(&leaves, &choices(connection, artifact_id)?);
    let ancestry = |from: &String| {
        let mut line = vec![from.clone()];
        while let Some((Some(predecessor), _)) = line.last().and_then(|id| versions.get(id)) {
            if line.contains(predecessor) {
                break;
            }
            line.push(predecessor.clone());
        }
        line
    };
    let Some(first) = heads.first() else {
        return Err(Error::Artifact(format!(
            "Artifact {artifact_id} has no version that can be current"
        )));
    };
    let others: Vec<_> = heads.iter().skip(1).map(ancestry).collect();
    let resting = ancestry(first)
        .into_iter()
        .find(|id| others.iter().all(|line| line.contains(id)))
        .unwrap_or_else(|| first.clone());
    if heads.len() == 1 {
        heads.clear();
    }
    Ok(Heads {
        resting,
        contenders: heads,
    })
}

/// Move current to where the facts now held put it, and record what waits for a choice.
pub(crate) fn settle(connection: &Connection, artifact_id: &str) -> Result<(), Error> {
    let heads = heads(connection, artifact_id)?;
    connection.execute(
        "UPDATE artifacts SET current_version_id = ?2
         WHERE id = ?1 AND current_version_id <> ?2",
        params![artifact_id, heads.resting],
    )?;
    // Current links read this table; it is derived here and never synced.
    connection.execute(
        "DELETE FROM artifact_contenders WHERE artifact_id = ?1",
        [artifact_id],
    )?;
    for version in &heads.contenders {
        connection.execute(
            "INSERT INTO artifact_contenders(artifact_id, version_id) VALUES (?1, ?2)",
            params![artifact_id, version],
        )?;
    }
    Ok(())
}

impl Workspace {
    /// Choose one of the competing versions as current. `seen` names the exact contenders
    /// the person was shown, so one that arrived since needs a new choice. No version is
    /// added and every contender stays in history.
    pub fn choose_artifact_version(
        &mut self,
        request_id: &str,
        artifact_id: &str,
        version_id: &str,
        seen: &[String],
        agent: Option<&str>,
    ) -> Result<Artifact, Error> {
        if request_id.trim().is_empty() {
            return Err(Error::EmptyRequestId);
        }
        let seen: BTreeSet<&str> = seen.iter().map(String::as_str).collect();
        let request = serde_json::to_string(&(
            "choose_artifact_version",
            artifact_id,
            version_id,
            &seen,
            agent,
        ))?;
        write_scope::run(&self.connection, |tx| {
            if let Some(outcome) = write_scope::replay_outcome(tx, request_id, &request)? {
                return Ok(outcome);
            }
            crate::upload_destination::reject_reserved_request(tx, request_id)?;
            let artifact = artifacts::read_artifact(tx, artifact_id, None)?;
            let waiting = heads(tx, artifact_id)?.contenders;
            let refuse = |reason: String| Err(Error::Artifact(reason));
            let outcome = if waiting.is_empty() {
                if artifact.current_version_id != version_id {
                    return refuse(format!(
                        "nothing is waiting for a choice; current is version {}",
                        artifact.current_version_id
                    ));
                }
                artifact
            } else {
                if seen != waiting.iter().map(String::as_str).collect() {
                    return refuse(format!(
                        "conflict: the versions waiting for a choice are {}; review them and choose again",
                        waiting.join(", ")
                    ));
                }
                if !seen.contains(version_id) {
                    return refuse(format!("version {version_id} is not one of the contenders"));
                }
                let known: Vec<_> = choices(tx, artifact_id)?
                    .into_iter()
                    .map(|choice| choice.id)
                    .collect();
                let time = provenance::now(tx)?;
                let origin = RecordOrigin::capture(tx, time, agent, Some("Artifact"))?;
                tx.execute(
                    "INSERT INTO artifact_choices(id, artifact_id, chosen_id, contenders, seen, origin)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        Uuid::new_v4().to_string(),
                        artifact_id,
                        version_id,
                        serde_json::to_string(&seen)?,
                        serde_json::to_string(&known)?,
                        serde_json::to_string(&origin)?
                    ],
                )?;
                settle(tx, artifact_id)?;
                artifacts::read_artifact(tx, artifact_id, None)?
            };
            write_scope::save_outcome(tx, request_id, &request, &outcome)?;
            Ok(outcome)
        })
    }
}
