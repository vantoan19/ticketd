use crate::format::{ChangeToken::Moves, Storage, Table, named::Migration};

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[Table::exported(
        "evidence",
        "number, id, ticket_id, kind, name, value, created_at, updated_at, editing_agent, versions",
        Moves,
    )
    .legacy_export_order(32)],
    migrations: &[Migration {
        id: "evidence.index-ticket-kind",
        requires: &[],
        apply: |transaction| {
            transaction.execute_batch(
                "CREATE INDEX IF NOT EXISTS evidence_ticket_kind ON evidence(ticket_id, kind);",
            )?;
            Ok(())
        },
        tables: &[],
    }],
};

use crate::{
    Error, GithubPullRequest, LinkedPullRequest, Workspace, history,
    provenance::{self, Kind},
    pull_requests::group_linked_evidence,
    relationships, write_scope,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;
use uuid::Uuid;

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceKind {
    /// Written `pull_request`; the command line's `pull-request` is accepted on input too.
    #[serde(alias = "pull-request")]
    PullRequest,
    Commit,
    Branch,
    Worktree,
    Verification,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvidenceInput {
    pub kind: EvidenceKind,
    pub name: String,
    pub value: String,
    pub editing_agent: Option<String>,
}
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Evidence {
    pub id: String,
    pub kind: EvidenceKind,
    pub name: String,
    pub value: String,
    pub created_at: String,
    pub updated_at: String,
    pub editing_agent: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(as = "Option<_>", optional))]
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub versions: Vec<EvidenceVersion>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<crate::RecordOrigin>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// An earlier state of an evidence item, with the attribution of that save.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvidenceVersion {
    pub id: String,
    pub kind: EvidenceKind,
    pub name: String,
    pub value: String,
    pub updated_at: String,
    pub editing_agent: Option<String>,
}

impl EvidenceVersion {
    pub(crate) fn capture(
        evidence_id: &str,
        input: EvidenceInput,
        updated_at: String,
    ) -> Result<Self, Error> {
        let mut version = Self {
            id: String::new(),
            kind: input.kind,
            name: input.name,
            value: input.value,
            updated_at,
            editing_agent: input.editing_agent,
        };
        // Both desktops can replace the same synced state independently.
        // Give their shared predecessor the same identity.
        let public_value = if version.kind == EvidenceKind::Worktree {
            worktree_label(&version.value)
        } else {
            version.value.clone()
        };
        let state = serde_json::to_vec(&(
            evidence_id,
            version.kind,
            &version.name,
            public_value,
            &version.updated_at,
            &version.editing_agent,
        ))?;
        version.id = Uuid::new_v5(&Uuid::NAMESPACE_OID, &state).to_string();
        Ok(version)
    }
}

#[derive(Debug, Serialize)]
pub struct EvidencePage {
    pub items: Vec<Evidence>,
    pub total: u32,
    pub proof: Vec<Evidence>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// The desktop lists watched pull requests above the paged ordinary evidence.
#[derive(Debug, Serialize)]
pub struct EvidenceViewPage {
    pub items: Vec<Evidence>,
    pub total: u32,
    pub ordinary_total: u32,
    pub proof: Vec<Evidence>,
    pub pull_requests: Vec<LinkedPullRequest>,
}

pub(crate) fn validate(input: &EvidenceInput) -> Result<(), Error> {
    if input.name.trim().is_empty() || input.value.trim().is_empty() {
        return Err(Error::InvalidEvidence(
            "name and value must not be empty".into(),
        ));
    }
    if input.kind == EvidenceKind::PullRequest {
        let authority = input
            .value
            .strip_prefix("https://")
            .or_else(|| input.value.strip_prefix("http://"));
        if authority.is_none_or(|value| {
            value
                .split(['/', '?', '#'])
                .next()
                .is_none_or(str::is_empty)
        }) || input.value.chars().any(char::is_whitespace)
        {
            return Err(Error::InvalidEvidence(
                "Pull request link must start with http:// or https:// and include a host".into(),
            ));
        }
    }
    Ok(())
}
pub(crate) fn kind_string(kind: EvidenceKind) -> &'static str {
    match kind {
        EvidenceKind::PullRequest => "pull_request",
        EvidenceKind::Commit => "commit",
        EvidenceKind::Branch => "branch",
        EvidenceKind::Worktree => "worktree",
        EvidenceKind::Verification => "verification",
    }
}
pub(crate) fn row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Evidence> {
    let kind: String = row.get(1)?;
    let kind = parse_kind(&kind).ok_or(rusqlite::Error::InvalidQuery)?;
    Ok(Evidence {
        id: row.get(0)?,
        kind,
        name: row.get(2)?,
        value: row.get(3)?,
        created_at: row.get(4)?,
        updated_at: row.get(5)?,
        editing_agent: row.get(6)?,
        origin: provenance::projected(row, 7)?,
        versions: serde_json::from_str(&row.get::<_, String>(8)?).map_err(|error| {
            rusqlite::Error::FromSqlConversionFailure(
                8,
                rusqlite::types::Type::Text,
                Box::new(error),
            )
        })?,
    })
}

pub(crate) fn parse_kind(kind: &str) -> Option<EvidenceKind> {
    match kind {
        "pull_request" => Some(EvidenceKind::PullRequest),
        "commit" => Some(EvidenceKind::Commit),
        "branch" => Some(EvidenceKind::Branch),
        "worktree" => Some(EvidenceKind::Worktree),
        "verification" => Some(EvidenceKind::Verification),
        _ => None,
    }
}
pub(crate) fn source(input: &EvidenceInput) -> Option<String> {
    match input.kind {
        EvidenceKind::PullRequest => {
            let url = url::Url::parse(&input.value).ok()?;
            match url.host_str()? {
                "github.com" => Some("GitHub".into()),
                host => provenance::label(host),
            }
        }
        EvidenceKind::Worktree => Some(worktree_label(&input.value)),
        EvidenceKind::Branch | EvidenceKind::Commit | EvidenceKind::Verification => None,
    }
}

// Only a single display label travels. Older evidence can contain paths from
// another platform or any text that would have passed the editable field.
pub(crate) fn worktree_label(value: &str) -> String {
    let value = value.trim();
    let file_uri = value
        .get(..7)
        .filter(|scheme| scheme.eq_ignore_ascii_case("file://"))
        .and_then(|_| value.get(7..));
    let path = file_uri.unwrap_or(value);
    let drive = path.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
        && path.as_bytes().get(1) == Some(&b':');
    let leaf = if drive { &path[2..] } else { path };
    let leaf = if file_uri.is_some() && !leaf.starts_with(['/', '\\']) && !drive {
        leaf.split_once(['/', '\\']).map_or("", |(_, path)| path)
    } else {
        leaf
    };
    let leaf = leaf
        .trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next();
    leaf.and_then(provenance::label)
        .filter(|label| label != "." && label != "..")
        .unwrap_or_else(|| "Worktree".into())
}

pub(crate) fn proof_rank(kind: EvidenceKind) -> Option<u8> {
    match kind {
        EvidenceKind::PullRequest => Some(0),
        EvidenceKind::Verification => Some(1),
        EvidenceKind::Branch => Some(2),
        EvidenceKind::Commit | EvidenceKind::Worktree => None,
    }
}

/// Top 2 proof items from a newest-first (`created_at DESC, number DESC`) evidence stream,
/// ranked by `pull_request (0) < verification (1) < branch (2)` with newest-first tie-breaking.
#[derive(Default)]
pub(crate) struct ProofTop2 {
    slots: [Option<(u8, Evidence)>; 2],
}

impl ProofTop2 {
    pub(crate) fn would_accept(&self, rank: u8) -> bool {
        match &self.slots {
            [None, _] | [_, None] => true,
            [_, Some((second_rank, _))] => rank < *second_rank,
        }
    }

    pub(crate) fn push(&mut self, rank: u8, item: Evidence) {
        match &self.slots {
            [None, _] => self.slots[0] = Some((rank, item)),
            [Some((first_rank, _)), _] if rank < *first_rank => {
                self.slots[1] = self.slots[0].take();
                self.slots[0] = Some((rank, item));
            }
            [_, None] => self.slots[1] = Some((rank, item)),
            [_, Some((second_rank, _))] if rank < *second_rank => {
                self.slots[1] = Some((rank, item));
            }
            _ => {}
        }
    }

    pub(crate) fn into_vec(self) -> Vec<Evidence> {
        self.slots
            .into_iter()
            .flatten()
            .map(|(_, item)| item)
            .collect()
    }
}

fn columns() -> &'static str {
    static SQL: OnceLock<String> = OnceLock::new();
    SQL.get_or_init(|| {
        let origin = provenance::projection(Kind::Evidence, "e.id", "e.ticket_id");
        format!("id, kind, name, value, created_at, updated_at, editing_agent, {origin}, versions")
    })
}

pub(crate) fn migrate(conn: &Connection) -> Result<(), Error> {
    conn.execute_batch(
        "ALTER TABLE evidence ADD COLUMN versions TEXT NOT NULL DEFAULT '[]';
         ALTER TABLE plan_evidence ADD COLUMN versions TEXT NOT NULL DEFAULT '[]';",
    )?;
    Ok(())
}

#[derive(Clone, Copy)]
pub(crate) enum Owner<'a> {
    Ticket(&'a str),
    Plan(&'a str),
}

impl Owner<'_> {
    fn table(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Ticket(_) => ("evidence", "ticket_id", columns()),
            Self::Plan(_) => (
                "plan_evidence",
                "plan_id",
                crate::plan_records::EVIDENCE_COLUMNS,
            ),
        }
    }

    fn id(&self) -> &str {
        match self {
            Self::Ticket(id) | Self::Plan(id) => id,
        }
    }

    pub(crate) fn oldest(
        self,
        conn: &Connection,
        input: &EvidenceInput,
    ) -> Result<Option<Evidence>, Error> {
        let (table, owner, columns) = self.table();
        Ok(conn
            .prepare_cached(&format!(
                "SELECT {columns} FROM {table} e WHERE {owner}=?1 AND kind=?2 AND name=?3 ORDER BY created_at, number LIMIT 1"
            ))?
            .query_row(params![self.id(), kind_string(input.kind), input.name], row)
            .optional()?)
    }

    pub(crate) fn update(
        self,
        conn: &Connection,
        old: Evidence,
        input: &EvidenceInput,
    ) -> Result<bool, Error> {
        let (table, owner, _) = self.table();
        let agent = history::clean_agent(input.editing_agent.as_deref());
        if old.kind == input.kind && old.name == input.name && old.value == input.value {
            if old.editing_agent.as_deref() != agent {
                conn.execute(
                    &format!("UPDATE {table} SET editing_agent=?1 WHERE {owner}=?2 AND id=?3"),
                    params![agent, self.id(), old.id],
                )?;
            }
            return Ok(false);
        }
        let previous = EvidenceVersion::capture(
            &old.id,
            EvidenceInput {
                kind: old.kind,
                name: old.name,
                value: old.value,
                editing_agent: old.editing_agent,
            },
            old.updated_at,
        )?;
        let mut versions = old.versions;
        versions.insert(0, previous);
        let versions = serde_json::to_string(&versions)?;
        conn.execute(
            &format!(
                "UPDATE {table} SET kind=?1, name=?2, value=?3, editing_agent=?4,
                      updated_at=MAX(strftime('%Y-%m-%dT%H:%M:%fZ','now'),
                                    COALESCE(strftime('%Y-%m-%dT%H:%M:%fZ',updated_at,'+0.001 seconds'), '')),
                      versions=?5
                      WHERE {owner}=?6 AND id=?7"
            ),
            params![
                kind_string(input.kind),
                input.name,
                input.value,
                agent,
                versions,
                self.id(),
                old.id
            ],
        )?;
        Ok(true)
    }

    pub(crate) fn restore(self, conn: &Connection, item: &Evidence) -> Result<bool, Error> {
        let (table, owner, _) = self.table();
        let inserted = conn.execute(
            &format!("INSERT INTO {table} (id, {owner}, kind, name, value, created_at, updated_at, editing_agent, versions)
                      VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) ON CONFLICT(id) DO NOTHING"),
            params![item.id, self.id(), kind_string(item.kind), item.name, item.value,
                item.created_at, item.updated_at, item.editing_agent, serde_json::to_string(&item.versions)?],
        )?;
        Ok(inserted != 0)
    }
}

fn get(conn: &Connection, ticket: &str, id: &str) -> Result<Evidence, Error> {
    conn.prepare_cached(&format!(
        "SELECT {} FROM evidence e WHERE ticket_id=?1 AND id=?2",
        columns()
    ))?
    .query_row(params![ticket, id], row)
    .optional()?
    .ok_or_else(|| Error::EvidenceNotFound(id.into()))
}
fn proof(connection: &Connection, ticket: &str) -> Result<Vec<Evidence>, Error> {
    let mut stmt = connection.prepare_cached(&format!(
        "SELECT {}
         FROM evidence e WHERE ticket_id=?1
           AND kind IN ('pull_request', 'verification', 'branch')
         ORDER BY CASE kind
           WHEN 'pull_request' THEN 0
           WHEN 'verification' THEN 1
           ELSE 2
         END, created_at DESC, number DESC LIMIT 2",
        columns()
    ))?;
    Ok(stmt.query_map([ticket], row)?.collect::<Result<_, _>>()?)
}

impl Workspace {
    pub fn add_evidence(
        &mut self,
        reference: &str,
        input: EvidenceInput,
    ) -> Result<Evidence, Error> {
        self.record_evidence(reference, input, false)
    }

    pub fn record_evidence(
        &mut self,
        reference: &str,
        input: EvidenceInput,
        force_new: bool,
    ) -> Result<Evidence, Error> {
        validate(&input)?;
        write_scope::run(&self.connection, |tx| {
            let ticket = tx.editable(reference)?;
            if !force_new && let Some(old) = Owner::Ticket(&ticket).oldest(tx, &input)? {
                return edit(tx, &ticket, old, &input);
            }
            let id = Uuid::new_v4().to_string();
            let created_at = tx.query_row(
                "INSERT INTO evidence (id,ticket_id,kind,name,value,editing_agent)
                 VALUES (?1,?2,?3,?4,?5,?6) RETURNING created_at",
                params![
                    id,
                    ticket,
                    kind_string(input.kind),
                    input.name,
                    input.value,
                    crate::history::clean_agent(input.editing_agent.as_deref())
                ],
                |row| row.get(0),
            )?;
            let origin = crate::RecordOrigin::capture(
                tx,
                created_at,
                input.editing_agent.as_deref(),
                source(&input).as_deref(),
            )?;
            provenance::save(tx, Kind::Evidence, &id, Some(&ticket), &origin, None)?;
            history::record(
                tx,
                &ticket,
                "evidence",
                "",
                &input.name,
                input.editing_agent.as_deref(),
            )?;
            crate::chats::auto_link::record_ticket_write(
                tx,
                &ticket,
                crate::chats::auto_link::AutoWriteOp::Evidence,
                false,
                None,
            )?;
            get(tx, &ticket, &id)
        })
    }
    pub fn edit_evidence(
        &mut self,
        reference: &str,
        id: &str,
        input: EvidenceInput,
    ) -> Result<Evidence, Error> {
        validate(&input)?;
        write_scope::run(&self.connection, |tx| {
            let ticket = tx.editable(reference)?;
            edit(tx, &ticket, get(tx, &ticket, id)?, &input)
        })
    }
    pub fn delete_evidence(&mut self, reference: &str, id: &str) -> Result<(), Error> {
        self.remove_evidence(reference, id).map(|_| ())
    }

    pub(crate) fn remove_evidence(&mut self, reference: &str, id: &str) -> Result<Evidence, Error> {
        write_scope::run(&self.connection, |tx| {
            let ticket = tx.editable(reference)?;
            let old = get(tx, &ticket, id)?;
            tx.execute(
                "DELETE FROM evidence WHERE ticket_id=?1 AND id=?2",
                params![ticket, id],
            )?;
            history::record(tx, &ticket, "evidence", &old.name, "", None)?;
            Ok(old)
        })
    }
    pub fn evidence(
        &self,
        reference: &str,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<Evidence>, Error> {
        self.read(|_| {
            let ticket = relationships::id(&self.connection, reference)?;
            let mut stmt = self.connection.prepare_cached(&format!(
                "SELECT {} FROM evidence e WHERE ticket_id=?1 ORDER BY number LIMIT ?2 OFFSET ?3",
                columns()
            ))?;
            Ok(stmt
                .query_map(params![ticket, limit.clamp(1, 100), offset], row)?
                .collect::<Result<Vec<_>, _>>()?)
        })
    }

    /// One evidence item, bounded to the Ticket that owns it.
    pub fn ticket_evidence(&self, reference: &str, id: &str) -> Result<Option<Evidence>, Error> {
        self.read(|_| {
            let ticket = relationships::id(&self.connection, reference)?;
            self.connection
                .query_row(
                    &format!(
                        "SELECT {} FROM evidence e WHERE ticket_id=?1 AND id=?2",
                        columns()
                    ),
                    params![ticket, id],
                    row,
                )
                .optional()
                .map_err(Into::into)
        })
    }

    fn evidence_page_for_ticket(
        &self,
        ticket: &str,
        limit: u32,
        offset: u32,
    ) -> Result<EvidencePage, Error> {
        let total: u32 = self
            .connection
            .prepare_cached("SELECT COUNT(*) FROM evidence WHERE ticket_id=?1")?
            .query_row([ticket], |row| row.get(0))?;
        let mut stmt = self.connection.prepare_cached(&format!(
            "SELECT {} FROM evidence e WHERE ticket_id=?1
             ORDER BY created_at DESC, number DESC LIMIT ?2 OFFSET ?3",
            columns()
        ))?;
        let items = stmt
            .query_map(params![ticket, limit.clamp(1, 100), offset], row)?
            .collect::<Result<Vec<_>, _>>()?;
        // The review card shares the evidence read. Rank over every record
        // on the first page, since the newest PR may be behind older-page controls.
        let proof = if offset == 0 && total > 0 {
            if items.len() == total as usize {
                let mut top2 = ProofTop2::default();
                for item in &items {
                    if let Some(rank) = proof_rank(item.kind)
                        && top2.would_accept(rank)
                    {
                        top2.push(rank, item.clone());
                    }
                }
                top2.into_vec()
            } else {
                proof(&self.connection, ticket)?
            }
        } else {
            Vec::new()
        };
        Ok(EvidencePage {
            items,
            total,
            proof,
        })
    }

    /// The newest evidence first, with a total from the same read snapshot.
    pub fn evidence_page(
        &self,
        reference: &str,
        limit: u32,
        offset: u32,
    ) -> Result<EvidencePage, Error> {
        self.read(|_| {
            let ticket = relationships::id(&self.connection, reference)?;
            self.evidence_page_for_ticket(&ticket, limit, offset)
        })
    }

    pub fn evidence_view_page(
        &self,
        reference: &str,
        limit: u32,
        offset: u32,
    ) -> Result<EvidenceViewPage, Error> {
        self.read(|_| {
            let ticket = relationships::id(&self.connection, reference)?;
            let pull_requests = self.linked_pull_request_evidence(&ticket)?;
            let linked_ids: std::collections::HashSet<&str> = pull_requests
                .iter()
                .flat_map(|group| &group.evidence)
                .map(|item| item.id.as_str())
                .collect();
            if linked_ids.is_empty() {
                let page = self.evidence_page_for_ticket(&ticket, limit, offset)?;
                return Ok(EvidenceViewPage {
                    items: page.items,
                    total: page.total,
                    ordinary_total: page.total,
                    proof: page.proof,
                    pull_requests,
                });
            }
            let mut stmt = self.connection.prepare_cached(&format!(
                "SELECT {}
                   FROM evidence e WHERE ticket_id = ?1
                  ORDER BY created_at DESC, number DESC",
                columns()
            ))?;
            let until = offset.saturating_add(limit.clamp(1, 100));
            let mut items = Vec::new();
            let mut ordinary_total = 0;
            let mut proof_top2 = ProofTop2::default();
            let mut rows = stmt.query([&ticket])?;
            while let Some(next) = rows.next()? {
                let is_linked = linked_ids.contains(
                    next.get_ref(0)?
                        .as_str()
                        .map_err(|_| rusqlite::Error::InvalidQuery)?,
                );
                let want_item = !is_linked && (offset..until).contains(&ordinary_total);
                let accepted_rank = if offset == 0 {
                    let kind_str = next
                        .get_ref(1)?
                        .as_str()
                        .map_err(|_| rusqlite::Error::InvalidQuery)?;
                    parse_kind(kind_str)
                        .and_then(proof_rank)
                        .filter(|&rank| proof_top2.would_accept(rank))
                } else {
                    None
                };
                match (want_item, accepted_rank) {
                    (true, Some(rank)) => {
                        let item = row(next)?;
                        proof_top2.push(rank, item.clone());
                        items.push(item);
                    }
                    (true, None) => items.push(row(next)?),
                    (false, Some(rank)) => proof_top2.push(rank, row(next)?),
                    (false, None) => {}
                }
                if !is_linked {
                    ordinary_total += 1;
                }
            }
            Ok(EvidenceViewPage {
                items,
                total: ordinary_total + linked_ids.len() as u32,
                ordinary_total,
                proof: proof_top2.into_vec(),
                pull_requests,
            })
        })
    }

    pub(crate) fn linked_pull_request_evidence(
        &self,
        ticket_id: &str,
    ) -> Result<Vec<LinkedPullRequest>, Error> {
        let mut stmt = self.connection.prepare_cached(&format!(
            "SELECT {}
               FROM evidence e WHERE ticket_id = ?1 AND kind = 'pull_request'
              ORDER BY created_at DESC, number DESC",
            columns()
        ))?;
        let mut rows = stmt.query([ticket_id])?;
        let mut items = Vec::new();
        while let Some(next) = rows.next()? {
            let value: String = next.get(3)?;
            if let Some(key) = GithubPullRequest::from_url(&value) {
                items.push((key, row(next)?));
            }
        }
        Ok(group_linked_evidence(items))
    }
}

fn edit(
    conn: &Connection,
    ticket: &str,
    old: Evidence,
    input: &EvidenceInput,
) -> Result<Evidence, Error> {
    let (id, name) = (old.id.clone(), old.name.clone());
    if Owner::Ticket(ticket).update(conn, old, input)? {
        history::record(
            conn,
            ticket,
            "evidence",
            &name,
            &input.name,
            input.editing_agent.as_deref(),
        )?;
        crate::chats::auto_link::record_ticket_write(
            conn,
            ticket,
            crate::chats::auto_link::AutoWriteOp::Evidence,
            false,
            None,
        )?;
    }
    get(conn, ticket, &id)
}
