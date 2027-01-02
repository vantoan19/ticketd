use std::collections::HashMap;
use std::path::Path;

use serde::Deserialize;

use crate::{
    ChatDiffLineKind, ChatFileDiff, ChatFilePreviewReceipt, Error, chat_changes::TurnChangesView,
};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LineComment {
    line_text: String,
    location: Option<LineCommentLocation>,
    #[serde(default, deserialize_with = "present_recipient")]
    recipient: Option<Option<String>>,
}

fn present_recipient<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Option<String>>, D::Error> {
    Option::deserialize(deserializer).map(Some)
}

#[derive(Debug, Deserialize)]
struct LineCommentLocation {
    source: LineCommentSource,
    path: String,
    revision: String,
    line: u32,
    side: LineCommentSide,
    hunk: Option<usize>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum LineCommentSide {
    Old,
    New,
}

#[derive(Debug, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
enum LineCommentSource {
    File {
        path: String,
    },
    Diff {
        path: String,
        tool_id: Option<String>,
    },
    Comparison {
        tool_id: Option<String>,
        scope: Option<String>,
        file: String,
        patch: usize,
    },
}

#[derive(PartialEq, Eq, Hash)]
pub enum LineCommentRead<'a> {
    File {
        path: &'a str,
        revision: &'a str,
    },
    Diff {
        path: &'a str,
        tool_id: Option<&'a str>,
    },
    Comparison {
        tool_id: Option<&'a str>,
        scope: Option<&'a str>,
    },
}

pub enum LineCommentContent {
    File { revision: String, text: String },
    Diff(ChatFileDiff),
    Comparison(TurnChangesView),
}

impl LineCommentContent {
    /// Read a scoped file directly, or recheck a receipt the adapter already matched to the request.
    pub fn file(
        folder: &Path,
        path: &Path,
        receipt: Option<&ChatFilePreviewReceipt>,
    ) -> Result<Option<Self>, Error> {
        super::files::read_line_comment_file(folder, path, receipt)
            .map(|read| read.map(|(revision, text)| Self::File { revision, text }))
    }
}

impl LineCommentLocation {
    fn label(&self) -> String {
        let side = match self.side {
            LineCommentSide::Old => " (before)",
            LineCommentSide::New => "",
        };
        format!("{}:{}{side}", self.path, self.line)
    }

    fn changed(&self) -> String {
        format!(
            "The source for the comment on {} changed. Reopen it and add the comment again, or remove the comment.",
            self.label()
        )
    }

    fn read(&self) -> Option<LineCommentRead<'_>> {
        if self.line == 0 || self.revision.is_empty() {
            return None;
        }
        match &self.source {
            LineCommentSource::File { path } => (self.path == *path
                && self.hunk.is_none()
                && matches!(self.side, LineCommentSide::New))
            .then_some(LineCommentRead::File {
                path,
                revision: &self.revision,
            }),
            LineCommentSource::Diff { path, tool_id } => self.hunk.map(|_| LineCommentRead::Diff {
                path,
                tool_id: tool_id.as_deref(),
            }),
            LineCommentSource::Comparison { tool_id, scope, .. } => {
                self.hunk.map(|_| LineCommentRead::Comparison {
                    tool_id: tool_id.as_deref(),
                    scope: scope.as_deref(),
                })
            }
        }
    }

    fn text<'a>(&self, source: &'a LineCommentContent) -> Option<&'a str> {
        match (&self.source, source) {
            (LineCommentSource::File { .. }, LineCommentContent::File { revision, text }) => {
                if revision != &self.revision {
                    return None;
                }
                // The viewer treats CRLF as one break, lone CR as a break, and omits a final empty row.
                let mut rest = text.as_str();
                for line in 1..=self.line {
                    if rest.is_empty() {
                        break;
                    }
                    let end = rest.find(['\r', '\n']).unwrap_or(rest.len());
                    if line == self.line {
                        return Some(&rest[..end]);
                    }
                    let ending = &rest[end..];
                    rest = ending
                        .strip_prefix("\r\n")
                        .unwrap_or_else(|| ending.get(1..).unwrap_or_default());
                }
                None
            }
            (LineCommentSource::Diff { .. }, LineCommentContent::Diff(diff)) => {
                self.diff_text(diff)
            }
            (
                LineCommentSource::Comparison {
                    scope, file, patch, ..
                },
                LineCommentContent::Comparison(comparison),
            ) => self.diff_text(comparison.comment_patch(scope.as_deref(), file, *patch)?),
            _ => None,
        }
    }

    fn diff_text<'a>(&self, diff: &'a ChatFileDiff) -> Option<&'a str> {
        if diff.revision.as_deref() != Some(self.revision.as_str()) || diff.path != self.path {
            return None;
        }
        let hunk = diff.hunks.get(self.hunk?)?;
        let (start, ignored) = match self.side {
            LineCommentSide::Old => (hunk.old_start, ChatDiffLineKind::Add),
            LineCommentSide::New => (hunk.new_start, ChatDiffLineKind::Remove),
        };
        let offset = self.line.checked_sub(start)? as usize;
        hunk.lines
            .iter()
            .filter(|line| line.kind != ignored)
            .nth(offset)
            .map(|line| line.text.as_str())
    }
}

/// Verify saved anchors against their authorized sources before forwarding a message.
pub fn validate<E>(
    comments: &[LineComment],
    recipient: Option<&str>,
    mut read: impl FnMut(&LineCommentRead<'_>) -> Result<Option<LineCommentContent>, E>,
) -> Result<(), String> {
    let mut locations = Vec::with_capacity(comments.len());
    for comment in comments {
        let location = comment.location.as_ref().ok_or_else(|| "A saved comment has no verifiable source. Reopen its source and add it again, or remove the comment.".to_owned())?;
        if comment.recipient.as_ref().map(|id| id.as_deref()) != Some(recipient) {
            return Err(format!(
                "The comment on {} is for a different recipient. Switch back to that recipient or remove the comment.",
                location.label()
            ));
        }
        let source = location.read().ok_or_else(|| location.changed())?;
        locations.push((location, source, &comment.line_text));
    }
    let mut sources = HashMap::new();
    for (location, source, line_text) in locations {
        let read = sources.entry(source).or_insert_with_key(&mut read);
        let content = read.as_ref().map_err(|_| format!("The source for the comment on {} is no longer available. Reopen it to verify the line or remove the comment.", location.label()))?;
        if content.as_ref().and_then(|content| location.text(content)) != Some(line_text.as_str()) {
            return Err(location.changed());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ChatDiffHunk, ChatDiffLine};
    use serde_json::json;

    #[test]
    fn validates_the_selected_diff_side_before_sending() {
        let comment = |side, text| -> LineComment {
            serde_json::from_value(json!({
                "lineText": text,
                "recipient": "reviewer",
                "location": {
                    "source": { "kind": "diff", "path": "src/main.rs", "toolId": "applied" },
                    "path": "src/main.rs",
                    "revision": "exact patch",
                    "line": 2,
                    "side": side,
                    "hunk": 0,
                }
            }))
            .unwrap()
        };
        let mut reads = 0;
        let mut read = |_: &LineCommentRead<'_>| -> Result<_, Error> {
            reads += 1;
            let line = |kind, text: &str| ChatDiffLine {
                kind,
                text: text.into(),
                no_newline: false,
            };
            Ok(Some(LineCommentContent::Diff(ChatFileDiff {
                path: "src/main.rs".into(),
                revision: Some("exact patch".into()),
                binary: false,
                baseline_missing: false,
                change: None,
                hunks: vec![ChatDiffHunk {
                    old_start: 2,
                    new_start: 1,
                    old_count: 2,
                    new_count: 3,
                    lines: vec![
                        line(ChatDiffLineKind::Add, "new first line"),
                        line(ChatDiffLineKind::Remove, "before"),
                        line(ChatDiffLineKind::Add, "after"),
                        line(ChatDiffLineKind::Context, "after this edit"),
                    ],
                }],
            })))
        };
        assert!(
            validate(
                &[comment("old", "before"), comment("new", "after")],
                Some("reviewer"),
                &mut read
            )
            .is_ok()
        );
        assert!(
            validate(&[comment("old", "after")], Some("reviewer"), &mut read)
                .unwrap_err()
                .contains("changed")
        );
        assert!(
            validate(&[comment("new", "after")], Some("different"), &mut read)
                .unwrap_err()
                .contains("different recipient")
        );
        assert_eq!(reads, 2);
    }
}
