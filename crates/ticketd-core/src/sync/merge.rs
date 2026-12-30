//! Merge rules for a record seen on two devices.

use std::collections::{BTreeMap, BTreeSet};

use crate::{SyncPart, SyncValue};

/// A record as field name to value. A missing name means the field is unset,
/// which for a set is the same as empty.
pub type Fields = BTreeMap<String, SyncValue>;

/// A field whose two values need review after merging concurrent changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    pub field: String,
    pub base: Option<SyncValue>,
    pub local: Option<SyncValue>,
    pub remote: Option<SyncValue>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Merged {
    /// The record to keep locally. A conflicting field holds the local value.
    pub fields: Fields,
    /// In field-name order.
    pub conflicts: Vec<Conflict>,
}

/// The members when every side that has the field holds a set.
fn sets(sides: [Option<&SyncValue>; 3]) -> Option<[BTreeSet<&String>; 3]> {
    if sides.iter().all(Option::is_none) {
        return None;
    }
    let mut members = [BTreeSet::new(), BTreeSet::new(), BTreeSet::new()];
    for (side, members) in sides.into_iter().zip(&mut members) {
        match side {
            Some(SyncValue::Set(set)) => members.extend(set),
            Some(_) => return None,
            None => {}
        }
    }
    Some(members)
}

/// Three-way merge of `local` and `remote` against `base`, the last-synced copy.
///
/// A field only one side changed takes that side's value. Sets combine each
/// side's additions and removals, and an addition wins over a removal. Anything
/// else both sides changed differently keeps the local value and is reported.
pub fn merge(base: &Fields, local: &Fields, remote: &Fields) -> Merged {
    let names: BTreeSet<&String> = base
        .keys()
        .chain(local.keys())
        .chain(remote.keys())
        .collect();
    let mut fields = Fields::new();
    let mut conflicts = Vec::new();
    for name in names {
        let (b, l, r) = (base.get(name), local.get(name), remote.get(name));
        let merged = if let Some([b, l, r]) = sets([b, l, r]) {
            // Kept by both, or added by either: an addition is never undone by the other side.
            let members: BTreeSet<String> = l
                .union(&r)
                .filter(|item| !b.contains(*item) || (l.contains(*item) && r.contains(*item)))
                .map(|item| (*item).clone())
                .collect();
            (!members.is_empty()).then_some(SyncValue::Set(members))
        } else if l == r || r == b {
            l.cloned()
        } else if l == b {
            r.cloned()
        } else {
            conflicts.push(Conflict {
                field: name.clone(),
                base: b.cloned(),
                local: l.cloned(),
                remote: r.cloned(),
            });
            l.cloned()
        };
        if let Some(field) = merged {
            fields.insert(name.clone(), field);
        }
    }
    Merged { fields, conflicts }
}

/// Merge a record section. The later edit time describes changes from both sides.
pub(crate) fn merge_part(
    base: Option<&SyncPart>,
    local: &SyncPart,
    remote: &SyncPart,
) -> (SyncPart, Vec<Conflict>) {
    let empty = Fields::new();
    let Merged {
        mut fields,
        mut conflicts,
    } = merge(
        base.map_or(&empty, |base| &base.fields),
        &local.fields,
        &remote.fields,
    );
    conflicts.retain_mut(|conflict| {
        if conflict.field != "updated_at" {
            return true;
        }
        if conflict.remote > conflict.local
            && let Some(later) = conflict.remote.take()
        {
            fields.insert("updated_at".into(), later);
        }
        false
    });
    (
        SyncPart {
            fields,
            id: local.id.clone(),
            kind: local.kind,
        },
        conflicts,
    )
}

/// One `blocked_by` relationship. `order` is the key every device computes
/// identically for the edge (for example its creation time); ties fall back to
/// the two GUIDs, so the order is total.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct BlockedBy {
    pub order: String,
    pub blocked: String,
    pub blocker: String,
}

/// The edges to drop so that no ticket blocks itself through a loop.
///
/// Edges are taken earliest first and one that would close a loop is dropped,
/// so the result depends only on the set of edges: every device holding the
/// same edges drops the same later ones, whatever order it learned them in.
pub fn loop_edges(edges: &[BlockedBy]) -> Vec<BlockedBy> {
    if edges.is_empty() {
        return Vec::new();
    }
    let ordered: BTreeSet<&BlockedBy> = edges.iter().collect();
    let mut node_ids: std::collections::HashMap<&str, u32> =
        std::collections::HashMap::with_capacity(ordered.len().min(64));
    let mut indexed: Vec<(u32, u32, &BlockedBy)> = Vec::with_capacity(ordered.len());
    let mut has_self_loop = false;
    for edge in ordered {
        let next = node_ids.len() as u32;
        let blocked = *node_ids.entry(edge.blocked.as_str()).or_insert(next);
        let next = node_ids.len() as u32;
        let blocker = *node_ids.entry(edge.blocker.as_str()).or_insert(next);
        if blocked == blocker {
            has_self_loop = true;
        }
        indexed.push((blocked, blocker, edge));
    }
    let n = node_ids.len();
    // O(V + E) Kahn's DAG fast-path: common case has zero loops.
    if !has_self_loop {
        let mut out_edges: Vec<Vec<u32>> = vec![Vec::new(); n];
        let mut in_degree: Vec<u32> = vec![0; n];
        for &(blocked, blocker, _) in &indexed {
            out_edges[blocked as usize].push(blocker);
            in_degree[blocker as usize] += 1;
        }
        let mut queue: std::collections::VecDeque<u32> = (0..n as u32)
            .filter(|&id| in_degree[id as usize] == 0)
            .collect();
        let mut visited = 0usize;
        while let Some(node) = queue.pop_front() {
            visited += 1;
            for &next in &out_edges[node as usize] {
                let deg = &mut in_degree[next as usize];
                *deg -= 1;
                if *deg == 0 {
                    queue.push_back(next);
                }
            }
        }
        if visited == n {
            return Vec::new();
        }
    }
    // Cyclic fallback preserves exact earliest-edge-wins semantics using dense adjacency
    // and generation-stamped reachability checks (zero per-edge heap set allocations).
    let mut blockers: Vec<Vec<u32>> = vec![Vec::new(); n];
    let mut seen: Vec<u32> = vec![0; n];
    let mut generation = 0u32;
    let mut pending: Vec<u32> = Vec::new();
    let mut dropped = Vec::new();
    for (blocked, blocker, edge) in indexed {
        generation = generation.wrapping_add(1);
        if generation == 0 {
            seen.fill(0);
            generation = 1;
        }
        pending.clear();
        pending.push(blocker);
        let mut closes_loop = false;
        while let Some(ticket) = pending.pop() {
            if ticket == blocked {
                closes_loop = true;
                break;
            }
            let slot = &mut seen[ticket as usize];
            if *slot != generation {
                *slot = generation;
                pending.extend_from_slice(&blockers[ticket as usize]);
            }
        }
        if closes_loop {
            dropped.push(edge.clone());
        } else {
            blockers[blocked as usize].push(blocker);
        }
    }
    dropped
}
