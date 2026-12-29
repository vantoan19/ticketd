//! Plan work, derived from complete membership and prerequisites.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use chrono::DateTime;
use serde::{Deserialize, Serialize};

use crate::device::reference_order;
use crate::readiness::Readiness;
use crate::relationships::Prerequisite;
use crate::{LatestUpdate, Status, Ticket, search::TicketMetadata};

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlanWorkGroup {
    #[serde(rename = "In review")]
    InReview,
    #[serde(rename = "In progress")]
    InProgress,
    Ready,
    Blocked,
    #[serde(rename = "Held by source")]
    HeldBySource,
    Done,
    #[serde(rename = "Not counted")]
    NotCounted,
}

impl PlanWorkGroup {
    pub(crate) fn of(status: Status, readiness: Readiness) -> Self {
        match status {
            Status::InReview => Self::InReview,
            Status::InProgress => Self::InProgress,
            Status::Todo => match readiness {
                Readiness::Ready => Self::Ready,
                Readiness::Blocked => Self::Blocked,
                Readiness::NoReadyState => Self::HeldBySource,
            },
            Status::Done => Self::Done,
            Status::Canceled | Status::Duplicate => Self::NotCounted,
        }
    }

    fn section(self) -> usize {
        match self {
            Self::InReview => 0,
            Self::InProgress => 1,
            Self::Ready => 2,
            Self::Blocked => 3,
            Self::HeldBySource => 4,
            Self::Done => 5,
            Self::NotCounted => 6,
        }
    }

    fn flow_rank(self) -> u8 {
        match self {
            Self::InProgress => 0,
            Self::InReview => 1,
            Self::Ready => 2,
            Self::Blocked | Self::HeldBySource | Self::Done | Self::NotCounted => 3,
        }
    }

    pub(crate) fn can_move(self, only_outside_blockers: bool) -> bool {
        // Blocked readiness guarantees at least one unresolved prerequisite.
        self == Self::Blocked && only_outside_blockers
    }
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanWorkBlocker {
    #[serde(flatten)]
    pub ticket: Prerequisite,
    pub inside_plan: bool,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanWorkMember {
    pub group: PlanWorkGroup,
    pub unblocks: usize,
    pub waits_on: Vec<PlanWorkBlocker>,
    pub section_order: usize,
    pub strip_order: Option<usize>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanWork {
    pub members: BTreeMap<String, PlanWorkMember>,
    /// None when unavailable, or the references of any remaining tickets to move.
    pub wrap_up: Option<Vec<String>>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanWorkSummary {
    pub ready: u64,
    pub blocked: u64,
    pub wrap_up: bool,
    pub updated_at: Option<String>,
    pub latest_activity_at: Option<String>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub struct PlanFlowMember {
    pub reference: String,
    pub title: String,
    pub status: Status,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_status: Option<crate::ProjectStatusRef>,
    pub availability: Option<String>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub struct PlanFlowTicket {
    pub waits_on: Vec<PlanWorkBlocker>,
    pub blocks: Vec<String>,
    pub cycle: bool,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub struct PlanFlowEdge {
    pub blocker: String,
    pub dependent: String,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub struct PlanFlowWork {
    pub lanes: [Vec<String>; 3],
    pub edges: Vec<PlanFlowEdge>,
    pub undrawn: usize,
    pub tickets: BTreeMap<String, PlanFlowTicket>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub struct PlanFlow {
    pub members: Vec<PlanFlowMember>,
    pub work: Option<PlanFlowWork>,
    pub omitted: bool,
}

impl PlanFlow {
    pub(crate) fn omitted() -> Self {
        Self {
            members: Vec::new(),
            work: None,
            omitted: true,
        }
    }
}

struct Member<'a> {
    reference: &'a str,
    status: Status,
    group: PlanWorkGroup,
    blockers: &'a [Prerequisite],
}

impl<'a> Member<'a> {
    fn new(
        reference: &'a str,
        status: Status,
        readiness: Option<&str>,
        blockers: &'a [Prerequisite],
    ) -> Self {
        Self {
            reference,
            status,
            group: PlanWorkGroup::of(status, Readiness::from_indicator(readiness)),
            blockers,
        }
    }

    fn unresolved(&self) -> impl Iterator<Item = &'a Prerequisite> {
        self.blockers.iter().filter(|blocker| blocker.unresolved)
    }
}

struct WorkGraph<'a> {
    members: Vec<Member<'a>>,
    by_reference: HashMap<&'a str, usize>,
    open: Vec<usize>,
    dependents: HashMap<&'a str, Vec<usize>>,
}

impl<'a> WorkGraph<'a> {
    fn new(members: Vec<Member<'a>>) -> Self {
        let by_reference = members
            .iter()
            .enumerate()
            .map(|(idx, item)| (item.reference, idx))
            .collect();
        let mut open = Vec::new();
        let mut dependents: HashMap<&str, Vec<usize>> = HashMap::new();
        for (idx, member) in members
            .iter()
            .enumerate()
            .filter(|(_, item)| item.status.is_local_progress())
        {
            open.push(idx);
            for blocker in member.unresolved() {
                dependents.entry(&blocker.reference).or_default().push(idx);
            }
        }
        Self {
            members,
            by_reference,
            open,
            dependents,
        }
    }

    fn open_blocker(&self, reference: &str) -> Option<usize> {
        self.by_reference
            .get(reference)
            .copied()
            .filter(|&idx| self.members[idx].status.is_local_progress())
    }

    fn waiting_on(&self, reference: &str) -> &[usize] {
        self.dependents.get(reference).map_or(&[], Vec::as_slice)
    }

    fn blockers(&self, idx: usize) -> Vec<PlanWorkBlocker> {
        self.members[idx]
            .unresolved()
            .map(|blocker| PlanWorkBlocker {
                inside_plan: self.by_reference.contains_key(blocker.reference.as_str()),
                ticket: blocker.clone(),
            })
            .collect()
    }

    fn reachable(&self, start: usize) -> (usize, bool) {
        if self.waiting_on(self.members[start].reference).is_empty() {
            return (0, false);
        }
        let mut seen = HashSet::from([start]);
        let mut pending = vec![start];
        let mut cycle = false;
        while let Some(idx) = pending.pop() {
            for &dependent in self.waiting_on(self.members[idx].reference) {
                cycle |= dependent == start;
                if seen.insert(dependent) {
                    pending.push(dependent);
                }
            }
        }
        (seen.len() - 1, cycle)
    }

    // Walk from roots first. Unvisited tickets sit in a cycle or behind one,
    // so they belong in Later just like chains of two or more steps.
    fn flow_lanes(&self) -> ([Vec<usize>; 3], Vec<usize>) {
        let mut depth = vec![0; self.members.len()];
        let mut unresolved_inside = vec![0; self.members.len()];
        let mut roots = VecDeque::new();
        for &idx in &self.open {
            for blocker in self.members[idx].unresolved() {
                if self.open_blocker(&blocker.reference).is_some() {
                    unresolved_inside[idx] += 1;
                } else {
                    depth[idx] = 1;
                }
            }
            if unresolved_inside[idx] == 0 {
                roots.push_back(idx);
            }
        }
        while let Some(idx) = roots.pop_front() {
            for &dependent in self.waiting_on(self.members[idx].reference) {
                depth[dependent] = depth[dependent].max((depth[idx] + 1).min(2));
                unresolved_inside[dependent] -= 1;
                if unresolved_inside[dependent] == 0 {
                    roots.push_back(dependent);
                }
            }
        }
        let mut lanes: [Vec<usize>; 3] = Default::default();
        for &idx in &self.open {
            if unresolved_inside[idx] > 0 {
                depth[idx] = 2;
            }
            lanes[depth[idx]].push(idx);
        }
        for lane in &mut lanes {
            lane.sort_by(|&left, &right| {
                let a = &self.members[left];
                let b = &self.members[right];
                a.group
                    .flow_rank()
                    .cmp(&b.group.flow_rank())
                    .then_with(|| {
                        self.waiting_on(b.reference)
                            .len()
                            .cmp(&self.waiting_on(a.reference).len())
                    })
                    .then_with(|| reference_order(b.reference).cmp(&reference_order(a.reference)))
            });
        }
        (lanes, depth)
    }

    fn wrap_up(&self, archived: bool) -> Option<Vec<String>> {
        if archived || self.members.is_empty() {
            return None;
        }
        self.open
            .iter()
            .map(|&idx| {
                let member = &self.members[idx];
                // A blocker in the Trash still holds up work. Leave it for the person to resolve.
                let outside_only = member.unresolved().all(|blocker| {
                    !blocker.trashed && !self.by_reference.contains_key(blocker.reference.as_str())
                });
                member
                    .group
                    .can_move(outside_only)
                    .then(|| member.reference.to_owned())
            })
            .collect()
    }
}

pub(crate) fn overview(
    archived: bool,
    tickets: &[Ticket],
    status_since: &BTreeMap<String, String>,
    latest_updates: &BTreeMap<String, LatestUpdate>,
) -> PlanWork {
    let graph = WorkGraph::new(
        tickets
            .iter()
            .map(|ticket| {
                Member::new(
                    &ticket.reference,
                    ticket.status,
                    ticket.availability.as_deref(),
                    &ticket.prerequisites,
                )
            })
            .collect(),
    );
    let mut section: [Vec<usize>; 7] = Default::default();
    let mut members: Vec<_> = graph
        .members
        .iter()
        .enumerate()
        .map(|(idx, member)| {
            section[member.group.section()].push(idx);
            PlanWorkMember {
                group: member.group,
                unblocks: graph.reachable(idx).0,
                waits_on: graph.blockers(idx),
                section_order: 0,
                strip_order: None,
            }
        })
        .collect();
    let by_unblocks = |a: usize, b: usize| members[b].unblocks.cmp(&members[a].unblocks);
    let by_ref = |a: usize, b: usize| {
        reference_order(&tickets[a].reference).cmp(&reference_order(&tickets[b].reference))
    };
    let time = |timestamp: Option<&str>| {
        timestamp.and_then(|value| DateTime::parse_from_rfc3339(value).ok())
    };
    let entered: Vec<_> = tickets
        .iter()
        .map(|ticket| time(status_since.get(&ticket.reference).map(String::as_str)))
        .collect();
    let newest: Vec<_> = tickets
        .iter()
        .map(|ticket| {
            time(
                latest_updates
                    .get(&ticket.reference)
                    .map(|update| update.reported_at.as_str())
                    .or_else(|| {
                        ticket
                            .latest_update
                            .as_ref()
                            .map(|update| update.reported_at.as_str())
                    }),
            )
        })
        .collect();
    let [review, progress, ready, blocked, held, done, _] = &mut section;
    review.sort_by(|&a, &b| {
        by_unblocks(a, b)
            .then_with(|| entered[a].is_none().cmp(&entered[b].is_none()))
            .then_with(|| entered[a].cmp(&entered[b]))
            .then_with(|| by_ref(a, b))
    });
    progress.sort_by(|&a, &b| newest[b].cmp(&newest[a]).then_with(|| by_ref(a, b)));
    ready.sort_by(|&a, &b| by_unblocks(a, b).then_with(|| by_ref(a, b)));
    if !blocked.is_empty() {
        *blocked = graph
            .flow_lanes()
            .0
            .into_iter()
            .flatten()
            .filter(|&idx| members[idx].group == PlanWorkGroup::Blocked)
            .collect();
    }
    held.sort_by(|&a, &b| by_ref(a, b));
    done.sort_by(|&a, &b| entered[b].cmp(&entered[a]).then_with(|| by_ref(a, b)));

    let mut oldest_done = done.clone();
    oldest_done.sort_by(|&a, &b| {
        entered[a]
            .is_none()
            .cmp(&entered[b].is_none())
            .then_with(|| entered[a].cmp(&entered[b]))
            .then_with(|| by_ref(a, b))
    });
    let by_impact = |items: &[usize]| {
        let mut sorted = items.to_vec();
        sorted.sort_by(|&a, &b| by_unblocks(a, b));
        sorted
    };
    let strip = [
        oldest_done,
        review.clone(),
        by_impact(progress),
        ready.clone(),
        by_impact(blocked),
        by_impact(held),
    ];
    for (order, idx) in strip.into_iter().flatten().enumerate() {
        members[idx].strip_order = Some(order);
    }
    for ordered in section {
        for (order, idx) in ordered.into_iter().enumerate() {
            members[idx].section_order = order;
        }
    }
    PlanWork {
        wrap_up: graph.wrap_up(archived),
        members: graph
            .members
            .into_iter()
            .zip(members)
            .map(|(member, work)| (member.reference.to_owned(), work))
            .collect(),
    }
}

pub(crate) fn flow(tickets: Vec<TicketMetadata>) -> PlanFlow {
    let graph = WorkGraph::new(
        tickets
            .iter()
            .map(|ticket| {
                Member::new(
                    &ticket.reference,
                    ticket.status,
                    ticket.availability.as_deref(),
                    ticket.prerequisites.as_deref().unwrap_or_default(),
                )
            })
            .collect(),
    );
    let (lanes, lane_of) = graph.flow_lanes();
    let mut edges = Vec::new();
    let mut undrawn = 0;
    let mut work = BTreeMap::new();
    for &idx in &graph.open {
        let member = &graph.members[idx];
        for blocker in member.unresolved() {
            if let Some(blocker_idx) = graph.open_blocker(&blocker.reference) {
                undrawn += usize::from(lane_of[blocker_idx] >= lane_of[idx]);
                edges.push(PlanFlowEdge {
                    blocker: blocker.reference.clone(),
                    dependent: member.reference.to_owned(),
                });
            }
        }
        work.insert(
            member.reference.to_owned(),
            PlanFlowTicket {
                waits_on: graph.blockers(idx),
                blocks: graph
                    .waiting_on(member.reference)
                    .iter()
                    .map(|&item| graph.members[item].reference.to_owned())
                    .collect(),
                cycle: lane_of[idx] == 2 && graph.reachable(idx).1,
            },
        );
    }
    let lanes = lanes.map(|items| {
        items
            .into_iter()
            .map(|idx| graph.members[idx].reference.to_owned())
            .collect()
    });
    PlanFlow {
        members: tickets
            .into_iter()
            .map(|ticket| PlanFlowMember {
                reference: ticket.reference,
                title: ticket.title,
                status: ticket.status,
                project_status: ticket.project_status,
                availability: ticket.availability,
            })
            .collect(),
        work: Some(PlanFlowWork {
            lanes,
            edges,
            undrawn,
            tickets: work,
        }),
        omitted: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ticket(reference: &str, status: Status, blockers: &[(&str, Status)]) -> TicketMetadata {
        let readiness = crate::readiness::judge(
            status,
            false,
            false,
            blockers.iter().map(|&(_, status)| status),
        );
        TicketMetadata {
            id: reference.into(),
            reference: reference.into(),
            title: reference.into(),
            status,
            project_status: None,
            trashed: false,
            project_id: None,
            plan_id: None,
            availability: readiness.indicator(),
            updated_at: None,
            source: None,
            prerequisites: Some(
                blockers
                    .iter()
                    .map(|&(reference, status)| Prerequisite {
                        reference: reference.into(),
                        title: reference.into(),
                        status,
                        project_status: None,
                        trashed: false,
                        unresolved: crate::readiness::unresolved(status),
                    })
                    .collect(),
            ),
        }
    }

    #[test]
    fn overview_uses_review_age_latest_progress_and_done_order() {
        let dir = tempfile::tempdir().unwrap();
        let mut workspace = crate::Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
        let mut member = |status| {
            let mut ticket = workspace.create_ticket("Ticket").unwrap();
            ticket.status = status;
            ticket.availability = None;
            ticket
        };
        let recent_review = member(Status::InReview);
        let older_review = member(Status::InReview);
        let mut older_progress = member(Status::InProgress);
        let mut recent_progress = member(Status::InProgress);
        let recent_done = member(Status::Done);
        let older_done = member(Status::Done);
        let older = "2026-11-01T10:00:00Z";
        let recent = "2026-11-02T10:00:00Z";
        for (ticket, reported_at) in [(&mut older_progress, older), (&mut recent_progress, recent)]
        {
            ticket.latest_update = Some(crate::ReportedUpdate {
                activity_id: ticket.id.clone(),
                reported_at: reported_at.into(),
                editing_agent: None,
            });
        }
        let status_since = [
            (&recent_review, recent),
            (&older_review, older),
            (&recent_done, recent),
            (&older_done, older),
        ]
        .into_iter()
        .map(|(ticket, time)| (ticket.reference.clone(), time.into()))
        .collect();
        let references = [
            recent_review,
            older_review,
            older_progress,
            recent_progress,
            recent_done,
            older_done,
        ];
        let work = overview(false, &references, &status_since, &BTreeMap::new());
        let ranked = references
            .each_ref()
            .map(|ticket| &work.members[&ticket.reference]);
        assert_eq!(
            ranked.map(|item| (item.section_order, item.strip_order)),
            [
                (1, Some(3)),
                (0, Some(2)),
                (1, Some(5)),
                (0, Some(4)),
                (0, Some(1)),
                (1, Some(0)),
            ]
        );
    }

    #[test]
    fn flow_keeps_legacy_cycles_and_downstream_tickets_later() {
        // New writes refuse cycles. Older or externally merged data may still
        // contain overlapping cycles, whose participants deserve their own note.
        let work = flow(vec![
            ticket(
                "T-KQ1",
                Status::Todo,
                &[("T-KQ2", Status::Todo), ("T-KQ3", Status::Todo)],
            ),
            ticket("T-KQ2", Status::Todo, &[("T-KQ1", Status::Todo)]),
            ticket("T-KQ3", Status::Todo, &[("T-KQ2", Status::Todo)]),
            ticket("T-KQ4", Status::Todo, &[("T-KQ3", Status::Todo)]),
            ticket("T-KQ5", Status::Canceled, &[]),
            ticket(
                "T-KQ6",
                Status::InProgress,
                &[("T-KQ5", Status::Canceled), ("T-KQ99", Status::Done)],
            ),
            ticket("T-KQ7", Status::Todo, &[("T-FV99", Status::Todo)]),
            ticket("T-KQ9", Status::Todo, &[]),
            ticket("T-KQ10", Status::Todo, &[]),
            ticket("T-KQ8", Status::InReview, &[]),
        ])
        .work
        .unwrap();
        assert_eq!(work.lanes[0], ["T-KQ8", "T-KQ10", "T-KQ9"]);
        assert_eq!(work.lanes[1], ["T-KQ6", "T-KQ7"]);
        assert_eq!(work.lanes[2], ["T-KQ3", "T-KQ2", "T-KQ1", "T-KQ4"]);
        assert!(
            ["T-KQ1", "T-KQ2", "T-KQ3"]
                .into_iter()
                .all(|reference| work.tickets[reference].cycle)
        );
        assert!(!work.tickets["T-KQ4"].cycle);
        assert_eq!(work.edges.len(), 5);
        assert_eq!(work.undrawn, 5);
        let [blocker] = &work.tickets["T-KQ6"].waits_on[..] else {
            panic!("expected only the canceled blocker");
        };
        assert!(blocker.inside_plan);
        assert_eq!(blocker.ticket.status, Status::Canceled);
        assert!(!work.tickets["T-KQ7"].waits_on[0].inside_plan);
    }
}
