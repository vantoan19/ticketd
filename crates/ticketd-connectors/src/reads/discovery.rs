use serde_json::{Map, Value};
use ticketd_core::{
    app_channel::{AppReply, encode_frame},
    terminal_ipc::MAX_RESPONSE_BYTES,
};

use super::ReadTool;

pub(super) fn tools_reply(tools: impl IntoIterator<Item = ReadTool>, names_only: bool) -> AppReply {
    let empty = AppReply::Success {
        output: Value::Array(Vec::new()),
    };
    let Ok(frame) = encode_frame(&empty, MAX_RESPONSE_BYTES) else {
        return AppReply::error("internal_error", "Could not encode the connector response.");
    };
    let mut remaining = MAX_RESPONSE_BYTES - frame.len();
    let mut names = Vec::new();
    let mut details = Vec::new();
    for tool in tools {
        let row = Map::from_iter([
            (
                "connector".into(),
                Value::String(tool.connector.into_owned()),
            ),
            ("tool".into(), Value::String(tool.tool.into_owned())),
        ]);
        // The empty reply already accounts for the envelope, brackets and newline.
        // Charge each row for its JSON and for any preceding comma.
        let comma = usize::from(!names.is_empty());
        let Ok(encoded) = encode_frame(&row, remaining.saturating_sub(comma) + 1) else {
            return AppReply::error(
                "discovery_too_large",
                "Too many connector tool names to list. Run ticketd connector tools with a connector or tool name.",
            );
        };
        let row_bytes = encoded.len() - 1;
        remaining -= row_bytes + comma;
        names.push(row);
        if !names_only {
            details.push((row_bytes, tool.description, tool.input));
        }
    }
    // Reserve space for every matched tool name before adding details in rank order.
    for (row, (mut row_bytes, description, input)) in names.iter_mut().zip(details) {
        add_detail(
            row,
            "description",
            Value::String(description.into_owned()),
            &mut row_bytes,
            &mut remaining,
        );
        if !input.is_null() {
            add_detail(row, "input", input, &mut row_bytes, &mut remaining);
        }
    }
    AppReply::Success {
        output: Value::Array(names.into_iter().map(Value::Object).collect()),
    }
}

fn add_detail(
    row: &mut Map<String, Value>,
    field: &str,
    value: Value,
    row_bytes: &mut usize,
    remaining: &mut usize,
) {
    row.insert(field.into(), value);
    if let Ok(encoded) = encode_frame(row, *remaining + *row_bytes + 1) {
        let bytes = encoded.len() - 1;
        *remaining -= bytes - *row_bytes;
        *row_bytes = bytes;
    } else {
        row.remove(field);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reads::{
        Input, PreparedRead, ReadAdmission, ReadAnswer, ReadBroker, ReadCaller, ReadError,
        ReadPermit, ReadServer,
    };
    use serde_json::json;
    use std::{future::Future, pin::Pin, sync::Arc};
    use ticketd_core::connector_calls::ConnectorAction;

    struct Inventory(ReadTool);

    impl ReadServer for Inventory {
        fn tools(&self) -> Vec<ReadTool> {
            vec![self.0.clone()]
        }

        fn prepare(&self, _: &str, _: Input) -> Result<PreparedRead, ReadError> {
            panic!("discovery must not prepare a read");
        }

        fn read<'a>(
            &'a self,
            _: &'a PreparedRead,
            _: &'a ReadPermit,
        ) -> Pin<Box<dyn Future<Output = Result<ReadAnswer, ReadError>> + Send + 'a>> {
            panic!("discovery must not call a tool");
        }
    }

    #[tokio::test]
    #[allow(clippy::unwrap_used)]
    async fn discovery_reserves_room_for_names_and_only_includes_schemas_that_fit() {
        let inventory = |connector: &'static str, tool: &'static str| -> Arc<dyn ReadServer> {
            Arc::new(Inventory(ReadTool {
                connector: connector.into(),
                tool: tool.into(),
                description: "Find a note".into(),
                input: json!({"description": "\\".repeat(600 * 1024)}),
            }))
        };
        let broker = Arc::new(ReadBroker::new(
            Arc::new(|| panic!("discovery must not need a workspace for these connectors")),
            [
                ("a", inventory("a", "find")),
                ("b", inventory("b", "find_note")),
            ]
            .into_iter()
            .collect(),
        ));
        let admission = ReadAdmission {
            caller: ReadCaller {
                chat_id: "fixture-chat".into(),
                participant_id: None,
                run_id: None,
                agent_id: None,
                advice_lead_chat_id: None,
            },
            while_current: Arc::new(|effect| {
                effect();
                true
            }),
            change_approval: None,
            unattended_refusal: None,
        };
        let search = |words: &str| {
            broker.clone().answers(
                admission.clone(),
                ConnectorAction::Tools {
                    words: words.into(),
                }
                .command()
                .unwrap(),
            )
        };

        let listing = search("").await;
        assert_eq!(
            listing,
            AppReply::Success {
                output: json!([{"connector":"a","tool":"find"}, {"connector":"b","tool":"find_note"}]),
            },
        );

        let ranked = search("find").await;
        assert!(encode_frame(&ranked, MAX_RESPONSE_BYTES).is_ok());
        let AppReply::Success { output } = ranked else {
            panic!("expected ranked tools");
        };
        assert_eq!(output[0]["tool"], "find");
        assert!(output[0]["input"].is_object());
        assert_eq!(output[1]["tool"], "find_note");
        assert_eq!(output[1]["description"], "Find a note");
        assert!(output[1].get("input").is_none());
    }
}
