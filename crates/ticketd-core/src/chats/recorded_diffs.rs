//! Composes recorded edits in Turn order without opening any reported path.

use super::{
    ChatDiffHunk, ChatDiffLineKind, ChatFileDiff, ChatFileDiffKind, ChatPatch, DIFF_PATCH_BYTES,
    DIFF_RECORDS, build_unified_hunks, diff_line, diff_revision, myers_diff_ops,
    normalize_change_runs, read_patch,
};

#[derive(Debug)]
struct Fragment {
    old_start: usize,
    new_start: usize,
    before: Vec<String>,
    after: Vec<String>,
}

impl Fragment {
    fn from_hunk(hunk: &ChatDiffHunk) -> Option<Self> {
        let side = |exclude| {
            hunk.lines
                .iter()
                .filter(|line| line.kind != exclude)
                .map(|line| {
                    if line.no_newline {
                        line.text.clone()
                    } else {
                        format!("{}\n", line.text)
                    }
                })
                .collect::<Vec<_>>()
        };
        let before = side(ChatDiffLineKind::Add);
        let after = side(ChatDiffLineKind::Remove);
        if before.len() != hunk.old_count as usize || after.len() != hunk.new_count as usize {
            return None;
        }
        Some(Self {
            old_start: (hunk.old_start as usize).checked_sub(usize::from(!before.is_empty()))?,
            new_start: (hunk.new_start as usize).checked_sub(usize::from(!after.is_empty()))?,
            before,
            after,
        })
    }

    fn after_end(&self) -> usize {
        self.new_start + self.after.len()
    }

    fn delta(&self) -> isize {
        self.after.len() as isize - self.before.len() as isize
    }

    fn compose(self, known: &mut Vec<Self>) -> Option<()> {
        // A hunk's new coordinate already accounts for earlier hunks in this patch.
        let start = self.new_start;
        let end = start + self.before.len();
        let first = known.partition_point(|fragment| fragment.after_end() < start);
        let last = known.partition_point(|fragment| fragment.new_start <= end);
        let prior_delta: isize = known[..first].iter().map(Self::delta).sum();
        let overlap = &known[first..last];
        let union_start = overlap
            .first()
            .map_or(start, |item| start.min(item.new_start));
        let union_end = overlap.last().map_or(end, |item| end.max(item.after_end()));
        let union_len = union_end - union_start;
        if union_len > DIFF_RECORDS {
            return None;
        }
        let mut middle = vec![None; union_len];
        for (offset, line) in self.before.iter().enumerate() {
            middle[start - union_start + offset] = Some(line);
        }
        for item in overlap {
            for (offset, line) in item.after.iter().enumerate() {
                let slot = &mut middle[item.new_start - union_start + offset];
                if slot.is_some_and(|observed| observed != line) {
                    return None;
                }
                *slot = Some(line);
            }
        }
        let middle: Vec<_> = middle.into_iter().collect::<Option<_>>()?;
        let mut before: Vec<_> = middle.iter().map(|line| (*line).clone()).collect();
        for item in overlap.iter().rev() {
            let offset = item.new_start - union_start;
            before.splice(
                offset..offset + item.after.len(),
                item.before.iter().cloned(),
            );
        }
        let mut after: Vec<_> = middle.into_iter().cloned().collect();
        let delta = self.delta();
        after.splice(start - union_start..end - union_start, self.after);
        let old_start = union_start.checked_add_signed(-prior_delta)?;
        for item in &mut known[last..] {
            item.new_start = item.new_start.checked_add_signed(delta)?;
        }
        known.splice(
            first..last,
            [Self {
                old_start,
                new_start: union_start,
                before,
                after,
            }],
        );
        Some(())
    }

    fn to_hunks(&self) -> Option<Vec<ChatDiffHunk>> {
        let before: Vec<_> = self.before.iter().map(String::as_str).collect();
        let after: Vec<_> = self.after.iter().map(String::as_str).collect();
        let mut ops = myers_diff_ops(&before, &after, 0, 0)?;
        normalize_change_runs(&mut ops);
        // Keep the entire proven context so it can unfold in the reader.
        let mut hunks = build_unified_hunks(&ops, &before, &after, DIFF_RECORDS).ok()?;
        for hunk in &mut hunks {
            hunk.old_start = hunk
                .old_start
                .checked_add(self.old_start.try_into().ok()?)?;
            hunk.new_start = hunk
                .new_start
                .checked_add(self.new_start.try_into().ok()?)?;
        }
        Some(hunks)
    }
}

fn patch_view(path: &str, patch: &ChatPatch) -> Option<ChatFileDiff> {
    let content = match patch {
        ChatPatch::Renamed { diff: None, .. } => return None,
        ChatPatch::Unified(diff)
        | ChatPatch::Renamed {
            diff: Some(diff), ..
        } => {
            return read_patch(path, diff).ok().filter(|view| {
                view.binary
                    || !view.hunks.is_empty()
                    || (diff.is_empty() && matches!(patch, ChatPatch::Renamed { .. }))
            });
        }
        ChatPatch::Snapshot { before, after } => {
            if before.len() + after.len() > DIFF_PATCH_BYTES
                || before.lines().count() + after.lines().count() > DIFF_RECORDS
            {
                return None;
            }
            let binary = before.contains('\0') || after.contains('\0');
            let hunks = if binary {
                Vec::new()
            } else {
                Fragment {
                    old_start: 0,
                    new_start: 0,
                    before: before.split_inclusive('\n').map(str::to_owned).collect(),
                    after: after.split_inclusive('\n').map(str::to_owned).collect(),
                }
                .to_hunks()?
            };
            return Some(ChatFileDiff {
                path: path.to_owned(),
                binary,
                revision: Some(diff_revision(
                    b"contents",
                    [Some(before.as_bytes()), Some(after.as_bytes())],
                )),
                baseline_missing: false,
                change: None,
                hunks,
            });
        }
        ChatPatch::Added(text) | ChatPatch::Deleted(text) => text,
    };
    if content.len() > DIFF_PATCH_BYTES || content.lines().count() > DIFF_RECORDS {
        return None;
    }
    let added = matches!(patch, ChatPatch::Added(_));
    let kind = if added {
        ChatDiffLineKind::Add
    } else {
        ChatDiffLineKind::Remove
    };
    let binary = content.contains('\0');
    let lines: Vec<_> = if binary {
        Vec::new()
    } else {
        content
            .split_inclusive('\n')
            .map(|line| diff_line(kind, line))
            .collect()
    };
    let count = u32::try_from(lines.len()).ok()?;
    Some(ChatFileDiff {
        path: path.to_owned(),
        binary,
        revision: Some(diff_revision(
            b"contents",
            [
                (!added).then_some(content.as_bytes()),
                added.then_some(content.as_bytes()),
            ],
        )),
        baseline_missing: false,
        change: Some(if added {
            ChatFileDiffKind::Added
        } else {
            ChatFileDiffKind::Deleted
        }),
        hunks: if lines.is_empty() {
            Vec::new()
        } else {
            vec![ChatDiffHunk {
                old_start: u32::from(!added),
                old_count: if added { 0 } else { count },
                new_start: u32::from(added),
                new_count: if added { count } else { 0 },
                lines,
            }]
        },
    })
}

/// The net recorded change, or separate patches when the baseline cannot be proven.
pub fn recorded_diffs(path: &str, patches: &[ChatPatch]) -> (Vec<ChatFileDiff>, bool) {
    let separate: Vec<_> = patches
        .iter()
        .filter_map(|patch| patch_view(path, patch))
        .collect();
    let complete = separate.len() == patches.len()
        && !separate.is_empty()
        && separate.iter().all(|diff| {
            diff.hunks
                .iter()
                .all(|hunk| Fragment::from_hunk(hunk).is_some())
        });
    if !complete {
        return (separate, true);
    }
    if separate.len() == 1 {
        return (separate, false);
    }
    let records = separate
        .iter()
        .flat_map(|diff| &diff.hunks)
        .map(|hunk| hunk.lines.len())
        .sum::<usize>();
    let bytes = separate
        .iter()
        .flat_map(|diff| &diff.hunks)
        .flat_map(|hunk| &hunk.lines)
        .map(|line| line.text.len())
        .sum::<usize>();
    if records > DIFF_RECORDS || bytes > DIFF_PATCH_BYTES || separate.iter().any(|diff| diff.binary)
    {
        return (separate, true);
    }

    let compose = || {
        let mut known = Vec::new();
        for diff in &separate {
            let mut delta = 0;
            for hunk in &diff.hunks {
                let fragment = Fragment::from_hunk(hunk)?;
                if fragment.old_start.checked_add_signed(delta)? != fragment.new_start {
                    return None;
                }
                delta += fragment.delta();
                fragment.compose(&mut known)?;
            }
        }
        let mut hunks = Vec::new();
        for fragment in known {
            hunks.extend(fragment.to_hunks()?);
        }
        Some(hunks)
    };
    let Some(hunks) = compose() else {
        return (separate, true);
    };
    let change = match (
        separate.first().and_then(|diff| diff.change),
        separate.last().and_then(|diff| diff.change),
    ) {
        (Some(ChatFileDiffKind::Added), Some(ChatFileDiffKind::Deleted)) => None,
        (Some(ChatFileDiffKind::Added), _) => Some(ChatFileDiffKind::Added),
        (_, Some(ChatFileDiffKind::Deleted)) => Some(ChatFileDiffKind::Deleted),
        _ => None,
    };
    (
        vec![ChatFileDiff {
            path: path.to_owned(),
            binary: false,
            revision: Some(diff_revision(
                b"recorded edits",
                separate
                    .iter()
                    .map(|diff| diff.revision.as_deref().map(str::as_bytes)),
            )),
            baseline_missing: false,
            change,
            hunks,
        }],
        false,
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ChatDiffLineKind, ChatPatch};

    #[test]
    fn composes_three_edits_at_the_earliest_proven_baseline() {
        let edits = [
            ChatPatch::Unified("@@ -1,2 +1,3 @@\n keep\n-before\n+one\n+extra\n".into()),
            ChatPatch::Unified("@@ -2,2 +2,2 @@\n-one\n+two\n extra\n".into()),
            ChatPatch::Unified(
                "@@ -2,2 +2 @@\n-two\n-extra\n+after\n\\ No newline at end of file\n".into(),
            ),
        ];
        let (diffs, incomplete) = recorded_diffs("outside/file.txt", &edits);
        assert!(!incomplete);
        assert_eq!(diffs.len(), 1);
        let rows: Vec<_> = diffs[0].hunks[0]
            .lines
            .iter()
            .map(|line| (line.kind, line.text.as_str(), line.no_newline))
            .collect();
        assert_eq!(
            rows,
            [
                (ChatDiffLineKind::Context, "keep", false),
                (ChatDiffLineKind::Remove, "before", false),
                (ChatDiffLineKind::Add, "after", true),
            ]
        );
    }

    #[test]
    fn a_conflicting_observed_line_does_not_get_rebased() {
        let edits = [
            ChatPatch::Unified("@@ -9 +9 @@\n-A\n+B\n".into()),
            ChatPatch::Unified("@@ -9 +9 @@\n-C\n+D\n".into()),
        ];
        let (diffs, incomplete) = recorded_diffs("file.txt", &edits);
        assert!(incomplete);
        assert_eq!(diffs.len(), 2);
    }
}
