//! Ready and Blocked: the one place that decides whether a ticket can be picked up.
//!
//! A ticket is Ready when it is Todo, not in the trash, not held by its source, and every
//! blocking dependency is Done. It is Blocked under the same conditions except that some
//! blocker is not Done. Every other ticket (started, finished, trashed, or held) has
//! neither indicator. A ticket is held when its source closed the issue for a reason
//! ticketd does not recognize, so it awaits a local decision.
//!
//! Two shapes share the rule, and tests drive both through the workspace:
//!
//! - [`judge`] judges facts already in memory
//!   (the duplicate review evaluates hypothetical statuses);
//! - [`ready_sql`], [`blocked_sql_with`] and [`indicator_sql`] build SQL for set queries
//!   (filters, counts, graph nodes) so they need no per-row query.
//!
//! The external text of the indicator, "Ready" or "Blocked", is written only here.

use serde::{Deserialize, Serialize};

use crate::{Status, statuses::NEEDS_INFO_STATUS_ID};

const READY: &str = "Ready";
const BLOCKED: &str = "Blocked";

/// Whether a ticket can be picked up now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Readiness {
    /// Todo with every blocker Done.
    Ready,
    /// Todo with an unresolved blocker.
    Blocked,
    /// Started, finished, in the trash, or held by its source: no Ready or Blocked
    /// indicator, matching the Ready list.
    NoReadyState,
}

impl Readiness {
    /// The indicator shown to people and sent over the bridge: "Ready", "Blocked" or none.
    pub(crate) fn indicator(self) -> Option<String> {
        match self {
            Self::Ready => Some(READY.into()),
            Self::Blocked => Some(BLOCKED.into()),
            Self::NoReadyState => None,
        }
    }

    pub(crate) fn from_indicator(indicator: Option<&str>) -> Self {
        match indicator {
            Some(READY) => Self::Ready,
            Some(BLOCKED) => Self::Blocked,
            _ => Self::NoReadyState,
        }
    }
}

/// Whether a blocker with this status is still unresolved. Only Done resolves one; In review,
/// Canceled and Duplicate blockers stay unresolved until the relationship is removed.
pub(crate) fn unresolved(blocker: Status) -> bool {
    !blocker.satisfies_dependency()
}

/// The blockers, by reference, that are unresolved.
pub(crate) fn unresolved_blockers(
    blockers: impl IntoIterator<Item = (String, Status)>,
) -> Vec<String> {
    blockers
        .into_iter()
        .filter(|(_, status)| unresolved(*status))
        .map(|(reference, _)| reference)
        .collect()
}

/// The rule, given a ticket's facts and the statuses of its blockers.
pub(crate) fn accepts_work_sql(alias: &str) -> String {
    format!("{alias}.project_status_id IS NOT '{NEEDS_INFO_STATUS_ID}'")
}

pub(crate) fn judge(
    status: Status,
    trashed: bool,
    held: bool,
    blockers: impl IntoIterator<Item = Status>,
) -> Readiness {
    if trashed || held || status != Status::Todo {
        Readiness::NoReadyState
    } else if blockers.into_iter().any(unresolved) {
        Readiness::Blocked
    } else {
        Readiness::Ready
    }
}

/// SQL that is true for a ticket, named by its table `alias`, that is Todo, not in the
/// trash and not held: the tickets that have a Ready or Blocked indicator at all.
fn has_indicator_sql_with(alias: &str, has_external_ownership: bool) -> String {
    if has_external_ownership {
        format!(
            "({alias}.status = '{}' AND {alias}.trashed = 0 AND {} AND NOT {})",
            Status::Todo,
            accepts_work_sql(alias),
            crate::source::held_sql(&format!("{alias}.id"))
        )
    } else {
        format!(
            "({alias}.status = '{}' AND {alias}.trashed = 0 AND {})",
            Status::Todo,
            accepts_work_sql(alias)
        )
    }
}

/// SQL that is true when a prerequisite with the given status column is unresolved.
pub(crate) fn unresolved_sql(status: &str) -> String {
    let resolving: Vec<String> = Status::ALL
        .into_iter()
        .filter(|status| !unresolved(*status))
        .map(|status| format!("'{status}'"))
        .collect();
    format!("{status} NOT IN ({})", resolving.join(", "))
}

/// SQL that is true when the ticket named by `alias` has a blocker that is unresolved.
fn has_unresolved_blocker_sql(alias: &str) -> String {
    format!(
        "EXISTS (SELECT 1 FROM dependencies rd JOIN tickets rb ON rb.id = rd.blocker_id \
         WHERE rd.dependent_id = {alias}.id AND {})",
        unresolved_sql("rb.status"),
    )
}

/// SQL that is true for a Ready ticket named by its table `alias`, omitting empty-table
/// subqueries when the caller already proved `external_ownership` or `dependencies` has no rows.
pub(crate) fn ready_sql_with(
    alias: &str,
    has_external_ownership: bool,
    has_dependencies: bool,
) -> String {
    let has_indicator = has_indicator_sql_with(alias, has_external_ownership);
    if has_dependencies {
        format!(
            "({has_indicator} AND NOT {})",
            has_unresolved_blocker_sql(alias)
        )
    } else {
        has_indicator
    }
}

/// SQL that is true for a Blocked ticket named by its table `alias`, emitting `0` when
/// `dependencies` is known empty.
pub(crate) fn blocked_sql_with(
    alias: &str,
    has_external_ownership: bool,
    has_dependencies: bool,
) -> String {
    if has_dependencies {
        format!(
            "({} AND {})",
            has_indicator_sql_with(alias, has_external_ownership),
            has_unresolved_blocker_sql(alias)
        )
    } else {
        "0".to_owned()
    }
}

/// SQL for the indicator text of the ticket named by `alias`: 'Ready', 'Blocked' or NULL.
pub(crate) fn indicator_sql(alias: &str) -> String {
    indicator_sql_with(alias, true, true)
}

/// Like [`indicator_sql`], omitting empty-table subqueries when the caller already proved
/// `external_ownership` or `dependencies` has no rows.
pub(crate) fn indicator_sql_with(
    alias: &str,
    has_external_ownership: bool,
    has_dependencies: bool,
) -> String {
    let has_indicator = has_indicator_sql_with(alias, has_external_ownership);
    if has_dependencies {
        format!(
            "CASE WHEN {has_indicator} THEN CASE WHEN {} THEN '{BLOCKED}' ELSE '{READY}' END END",
            has_unresolved_blocker_sql(alias),
        )
    } else {
        format!("CASE WHEN {has_indicator} THEN '{READY}' END")
    }
}
