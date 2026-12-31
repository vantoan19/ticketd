//! Local development Connector. All records are synthetic and require no sign-in.

use std::{future::Future, pin::Pin, sync::Mutex, time::Duration};

use serde::Deserialize;
use serde_json::json;
use ticketd_core::connector_calls::{
    ConnectorApprovalPreview, ConnectorChangePassage, DEVELOPMENT_CONNECTOR,
};

use super::{
    ChangeReply, ComparisonSource, DevelopmentChanges, Input, ItemName, PreparedChange,
    PreparedRead, ReadAnswer, ReadError, ReadPermit, ReadServer, ReadTool, named,
};

#[derive(Debug, Default)]
pub struct Development {
    replacement: Mutex<Option<String>>,
}

const TITLE: &str = "Launch checklist";
const MAX_SERVER_ANSWER_BYTES: usize = 16 * 1024 * 1024;
const NOTE_ID: &str = "launch";
const NOTE: &str = "Launch checklist\n\nConfirm support coverage, review the release notes, and verify the rollback procedure.\n";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadNote {
    id: String,
    #[serde(default)]
    delay_ms: u64,
    #[serde(default = "once")]
    repeat: usize,
}

fn once() -> usize {
    1
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SearchNotes {
    query: String,
}

impl ReadServer for Development {
    fn tools(&self) -> Vec<ReadTool> {
        vec![
            ReadTool {
                connector: DEVELOPMENT_CONNECTOR.into(),
                tool: "search_notes".into(),
                description: "Search the development connector's synthetic notes.".into(),
                input: json!({
                    "type": "object", "additionalProperties": false,
                    "properties": {"query": {"type": "string", "minLength": 1, "maxLength": 1000}},
                    "required": ["query"]
                }),
            },
            ReadTool {
                connector: DEVELOPMENT_CONNECTOR.into(),
                tool: "read_note".into(),
                description: "Read a synthetic note by id. Use delay_ms or repeat to exercise result pickup and paging.".into(),
                input: json!({
                    "type": "object", "additionalProperties": false,
                    "properties": {
                        "id": {"type": "string", "minLength": 1, "maxLength": 128},
                        "delay_ms": {"type": "integer", "minimum": 0, "maximum": 295000, "default": 0},
                        "repeat": {"type": "integer", "minimum": 1, "maximum": 30000, "default": 1}
                    },
                    "required": ["id"]
                }),
            },
        ]
    }

    fn prepare(&self, tool: &str, input: Input) -> Result<PreparedRead, ReadError> {
        let bad = || ReadError::invalid("The input does not match this read tool's schema.");
        match tool {
            "read_note" => {
                let note: ReadNote = serde_json::from_value(json!(input)).map_err(|_| bad())?;
                if note.id.is_empty()
                    || note.id.len() > 128
                    || note.delay_ms > 295_000
                    || !(1..=30_000).contains(&note.repeat)
                {
                    return Err(bad());
                }
                if note.id != NOTE_ID {
                    return Err(ReadError {
                        code: "note_not_found",
                        why: "The development note was not found.".into(),
                        next: "Use development search_notes to find its ID.",
                    });
                }
                Ok(PreparedRead {
                    tool: "read_note".into(),
                    place: NOTE_ID.into(),
                    target: named(TITLE),
                    input: Input::from_iter([
                        ("id".into(), json!(NOTE_ID)),
                        ("delay_ms".into(), json!(note.delay_ms)),
                        ("repeat".into(), json!(note.repeat)),
                    ]),
                })
            }
            "search_notes" => {
                let search: SearchNotes =
                    serde_json::from_value(json!(input)).map_err(|_| bad())?;
                let query = search.query.trim();
                if query.is_empty() || query.len() > 1000 {
                    return Err(bad());
                }
                Ok(PreparedRead {
                    tool: "search_notes".into(),
                    place: query.into(),
                    target: named(query),
                    input: Input::from_iter([("query".into(), json!(query.to_ascii_lowercase()))]),
                })
            }
            _ => Err(bad()),
        }
    }

    fn read<'a>(
        &'a self,
        call: &'a PreparedRead,
        permit: &'a ReadPermit,
    ) -> Pin<Box<dyn Future<Output = Result<ReadAnswer, ReadError>> + Send + 'a>> {
        Box::pin(async move {
            permit.check()?;
            let text = if call.tool == "search_notes" {
                let search: SearchNotes = serde_json::from_value(json!(call.input))
                    .map_err(|_| ReadError::invalid("Give a search query."))?;
                if permit
                    .while_current(|| self.note())??
                    .to_ascii_lowercase()
                    .contains(&search.query)
                {
                    json!([{"id": NOTE_ID, "title": TITLE}]).to_string()
                } else {
                    "[]".into()
                }
            } else {
                let read: ReadNote = serde_json::from_value(json!(call.input))
                    .map_err(|_| ReadError::invalid("Give a note ID."))?;
                tokio::time::sleep(Duration::from_millis(read.delay_ms)).await;
                permit.check()?;
                let note = self.note()?;
                let Some(whole_limit) = MAX_SERVER_ANSWER_BYTES.checked_div(note.len()) else {
                    return Ok(ReadAnswer {
                        text: note,
                        link: None,
                        target: None,
                    });
                };
                let whole = read.repeat.min(whole_limit);
                let tail = if whole < read.repeat {
                    note.floor_char_boundary(MAX_SERVER_ANSWER_BYTES % note.len())
                } else {
                    0
                };
                let mut text = String::with_capacity(whole * note.len() + tail);
                for _ in 0..whole {
                    text.push_str(&note);
                }
                text.push_str(&note[..tail]);
                text
            };
            Ok(ReadAnswer {
                text,
                link: None,
                target: None,
            })
        })
    }
}

const CHANGE_TOOL: &str = "update_note";

impl Development {
    fn note(&self) -> Result<String, ReadError> {
        let text = self.replacement.lock().map_err(|_| unavailable())?;
        Ok(text.as_deref().unwrap_or(NOTE).to_owned())
    }
}

fn unavailable() -> ReadError {
    ReadError {
        code: "development_note_unavailable",
        why: "The synthetic note is busy.".into(),
        next: "Try a new call.",
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UpdateNote {
    id: String,
    text: String,
}

impl DevelopmentChanges for Development {
    fn tools(&self) -> Vec<ReadTool> {
        vec![ReadTool {
            connector: DEVELOPMENT_CONNECTOR.into(),
            tool: CHANGE_TOOL.into(),
            description: "Replace the contents of a synthetic note in this development app.".into(),
            input: json!({
                "type": "object", "additionalProperties": false,
                "properties": {
                    "id": {"type": "string", "const": NOTE_ID},
                    "text": {"type": "string", "minLength": 1, "maxLength": 4096}
                },
                "required": ["id", "text"]
            }),
        }]
    }

    fn can_read_back(&self, tool: &str) -> bool {
        tool == CHANGE_TOOL
    }

    fn prepare(&self, tool: &str, input: Input) -> Result<PreparedChange, ReadError> {
        let bad =
            || ReadError::invalid("Give the synthetic note ID and 1 to 4096 characters of text.");
        let update: UpdateNote = serde_json::from_value(json!(input)).map_err(|_| bad())?;
        if tool != CHANGE_TOOL
            || update.id != NOTE_ID
            || !(1..=4096).contains(&update.text.chars().count())
        {
            return Err(bad());
        }
        Ok(PreparedChange {
            action: "update a note".into(),
            comparison: Some(ComparisonSource {
                tool: "read_note".into(),
                input: Input::from_iter([("id".into(), json!(NOTE_ID))]),
                snapshot_fields: Vec::new(),
                names_only: false,
            }),
            preview: Some(ConnectorApprovalPreview::Change {
                replacement: update.text,
            }),
            place: NOTE_ID.into(),
            link: None,
            target: named(TITLE),
            input,
        })
    }

    fn compare(
        &self,
        change: &PreparedChange,
        current: ReadAnswer,
    ) -> Result<Vec<ConnectorChangePassage>, ReadError> {
        let after = change.input["text"]
            .as_str()
            .ok_or_else(|| ReadError::invalid("The synthetic note needs replacement text."))?;
        Ok(vec![ConnectorChangePassage {
            label: None,
            before: current.text,
            after: after.to_owned(),
        }])
    }

    fn compared_item(&self, _: &PreparedChange, _: &ReadAnswer) -> Option<ItemName> {
        ItemName::titled(TITLE)
    }

    fn send_once(&self, mut call: PreparedChange) -> Result<ChangeReply, ReadError> {
        let Some(serde_json::Value::String(text)) = call.input.remove("text") else {
            return Err(ReadError::invalid(
                "The synthetic note needs replacement text.",
            ));
        };
        let mut note = self.replacement.try_lock().map_err(|_| unavailable())?;
        *note = Some(text);
        Ok(Box::pin(async {
            Ok(ReadAnswer {
                text: "Updated the synthetic launch note.".into(),
                link: None,
                target: None,
            })
        }))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[tokio::test]
    async fn repeated_development_text_stops_at_the_server_limit_on_a_character_boundary() {
        use crate::reads::{ReadAdmission, ReadCaller};
        use std::sync::Arc;
        use tokio::sync::watch;

        let admission = ReadAdmission {
            caller: ReadCaller {
                chat_id: "development-fixture".into(),
                participant_id: None,
                run_id: None,
                agent_id: None,
                turn_id: None,
                advice_lead_chat_id: None,
            },
            while_current: Arc::new(|effect| {
                effect();
                true
            }),
            change_approval: None,
            unattended_refusal: None,
        };
        let permit = ReadPermit {
            admission,
            shutdown: watch::channel(false).0,
            policy: None,
        };
        let server = Development::default();
        let input = json!({"id": NOTE_ID, "text": "€".repeat(4096)});
        let note =
            DevelopmentChanges::prepare(&server, CHANGE_TOOL, input.as_object().unwrap().clone())
                .unwrap();
        server.send_once(note).unwrap().await.unwrap();

        let input = json!({"id": NOTE_ID, "repeat": 1400});
        let read =
            ReadServer::prepare(&server, "read_note", input.as_object().unwrap().clone()).unwrap();
        let answer = server.read(&read, &permit).await.unwrap();
        assert_eq!(answer.text.len(), 16 * 1024 * 1024 - 1);
        assert!(answer.text.chars().all(|c| c == '€'));
    }
}
