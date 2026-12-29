//! Local development Connector. All records are synthetic and require no sign-in.

use std::{future::Future, pin::Pin, time::Duration};

use serde::Deserialize;
use serde_json::json;
use ticketd_core::connector_calls::DEVELOPMENT_CONNECTOR;

use super::{Input, PreparedRead, ReadAnswer, ReadError, ReadServer, ReadTool};

#[derive(Debug, Default)]
pub struct Development;

const TITLE: &str = "Launch checklist";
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
                connector: DEVELOPMENT_CONNECTOR,
                tool: "search_notes",
                description: "Search the development connector's synthetic notes.",
                input: json!({
                    "type": "object", "additionalProperties": false,
                    "properties": {"query": {"type": "string", "minLength": 1, "maxLength": 1000}},
                    "required": ["query"]
                }),
            },
            ReadTool {
                connector: DEVELOPMENT_CONNECTOR,
                tool: "read_note",
                description: "Read a synthetic note by id. Use delay_ms or repeat to exercise result pickup and paging.",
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
                        why: "The development note was not found.",
                        next: "Use development search_notes to find its ID.",
                    });
                }
                Ok(PreparedRead {
                    tool: "read_note",
                    target: TITLE.into(),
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
                    tool: "search_notes",
                    target: "notes".into(),
                    input: Input::from_iter([("query".into(), json!(query.to_ascii_lowercase()))]),
                })
            }
            _ => Err(bad()),
        }
    }

    fn read<'a>(
        &'a self,
        call: &'a PreparedRead,
        permit: &'a (dyn Fn() -> bool + Send + Sync),
    ) -> Pin<Box<dyn Future<Output = Result<ReadAnswer, ReadError>> + Send + 'a>> {
        Box::pin(async move {
            if !permit() {
                return Err(ReadError::stopped());
            }
            let text = if call.tool == "search_notes" {
                let search: SearchNotes = serde_json::from_value(json!(call.input))
                    .map_err(|_| ReadError::invalid("Give a search query."))?;
                if NOTE.to_ascii_lowercase().contains(&search.query) {
                    json!([{"id": NOTE_ID, "title": TITLE}]).to_string()
                } else {
                    "[]".into()
                }
            } else {
                let read: ReadNote = serde_json::from_value(json!(call.input))
                    .map_err(|_| ReadError::invalid("Give a note ID."))?;
                tokio::time::sleep(Duration::from_millis(read.delay_ms)).await;
                if !permit() {
                    return Err(ReadError::stopped());
                }
                NOTE.repeat(read.repeat)
            };
            Ok(ReadAnswer { text, link: None })
        })
    }
}
