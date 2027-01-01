//! Reviewed Notion requests and result projections. This adapter does no I/O.

use std::time::Duration;

use serde_json::{Value, json};
use ticketd_core::{
    connector_calls::{ConnectorApprovalPreview, ConnectorChangePassage},
    connector_setup::{ConnectorId, PluginConnectorId, ToolKind, notion_tool},
};
use url::Url;
use uuid::Uuid;

use super::Notion;
use crate::reads::{
    ComparisonSource, Input, ItemName, PreparedChange, PreparedRead, ReadAnswer, ReadError,
    ReadTool, Reason, heading_above, named,
    remote::{ChangePoll, RemoteConnector},
};

const SEARCH: &str = "notion-search";
const FETCH: &str = "notion-fetch";
const DATABASE: &str = "notion-query-data-sources";
const COMMENTS: &str = "notion-get-comments";
const CREATE: &str = "notion-create-pages";
const UPDATE: &str = "notion-update-page";
const COMMENT: &str = "notion-create-comment";
const CREATE_ACTION: &str = "create a page";
const UPDATE_ACTION: &str = "change a page";
const COMMENT_ACTION: &str = "comment on a page";
const MAX_PASSAGES: usize = 32;
const SAMPLE_PAGE: &str = "c3667537-ef48-490f-9e0a-2765ccd6f796";

impl RemoteConnector for Notion {
    fn id(&self) -> ConnectorId {
        PluginConnectorId::Notion.into()
    }

    fn address(&self) -> &str {
        Self::ADDRESS
    }

    fn service(&self) -> &'static str {
        "Notion"
    }

    fn read_tools(&self) -> Vec<ReadTool> {
        [
            (SEARCH, schema(json!({"query":{"type":"string"}}), &["query"])),
            (FETCH, schema(json!({"id": page_input()}), &["id"])),
            (DATABASE, schema(json!({
                "data_source":{"type":"string","description":"A Notion collection:// link for rows."},
                "view":{"type":"string","description":"A Notion view:// link for a saved view."}
            }), &[])),
            (COMMENTS, schema(json!({"page_id": page_input()}), &["page_id"])),
        ]
        .into_iter()
        .filter_map(tool)
        .collect()
    }

    fn change_tools(&self) -> Vec<ReadTool> {
        [
            (CREATE, schema(json!({
                "title":{"type":"string"},
                "markdown":{"type":"string"},
                "parent_page":page_input(),
                "data_source":{"type":"string","description":"A Notion collection:// link to create a row."},
                "title_property":{"type":"string","description":"Name of the data source's title property."}
            }), &["title", "markdown"])),
            (UPDATE, schema(json!({
                "page_id":page_input(),
                "passages":{"type":"array","minItems":1,"maxItems":MAX_PASSAGES,"items":schema(json!({
                    "old":{"type":"string","description":"Exact lines copied from the current page."},
                    "new":{"type":"string","description":"The replacement passage."}
                }), &["old", "new"])}
            }), &["page_id", "passages"])),
            (COMMENT, schema(json!({
                "page_id":page_input(), "markdown":{"type":"string","description":"The new page comment."}
            }), &["page_id", "markdown"])),
        ]
        .into_iter()
        .filter_map(tool)
        .collect()
    }

    fn kind(&self, tool: &str) -> ToolKind {
        notion_tool(tool).map_or(ToolKind::Change, |tool| tool.kind)
    }

    fn can_read_back(&self, tool: &str) -> bool {
        comparison_tool(tool).is_some()
    }

    fn required_comparison_read(&self, tool: &str) -> Option<&str> {
        comparison_tool(tool)
    }

    fn sent_requests(&self, wire_tool: &str, input_schema: &Value) -> Option<Vec<Input>> {
        let page = SAMPLE_PAGE;
        let source = format!("collection://{page}");
        let reads = |inputs: Vec<Value>| {
            inputs
                .into_iter()
                .map(|input| {
                    let call = self.prepare_read(wire_tool, object(input))?;
                    self.read_arguments(wire_tool, input_schema, call.input)
                })
                .collect::<Result<Vec<_>, _>>()
                .ok()
        };
        let changes = |inputs: Vec<Value>| {
            inputs
                .into_iter()
                .map(|input| Ok(self.prepare_change(wire_tool, object(input))?.input))
                .collect::<Result<Vec<_>, ReadError>>()
                .ok()
        };
        match wire_tool {
            SEARCH => reads(vec![json!({"query": "Quarterly plan"})]),
            FETCH => reads(vec![json!({"id": page})]),
            COMMENTS => reads(vec![json!({"page_id": page})]),
            // The request takes the shape its schema asks for, so samples are
            // written for the schema they come with.
            DATABASE => reads(vec![
                json!({"data_source": source}),
                json!({"view": format!("view://{page}")}),
            ]),
            // A change's status check carries only the task the change returned.
            Self::ASYNC_TASK_TOOL => Some(vec![object(json!({"task_id": "synthetic-task"}))]),
            CREATE => changes(vec![
                json!({"title": "Quarterly plan", "markdown": "Planning notes"}),
                json!({"title": "Quarterly plan", "markdown": "Planning notes", "parent_page": page}),
                json!({"title": "Quarterly plan", "markdown": "Planning notes", "data_source": source, "title_property": "Name"}),
            ]),
            UPDATE => changes(vec![json!({"page_id": page, "passages": [
                {"old": "Previous plan", "new": "Updated plan"}
            ]})]),
            COMMENT => changes(vec![json!({"page_id": page, "markdown": "Planning notes"})]),
            _ => None,
        }
    }

    fn no_public_tools_message(&self) -> Option<&'static str> {
        Some(
            "Notion has no usable reviewed tools. Reconnect in Settings → Plugins to review the available tools.",
        )
    }

    fn supports(&self, tool: &str, input_schema: &Value) -> bool {
        // A permissive schema accepting unknown keys does not establish that Notion
        // implements them. Require explicit support, especially for privacy and deletion.
        let fields: &[(&str, &str)] = match tool {
            SEARCH => &[("query", "string"), ("query_type", "string")],
            FETCH => &[("id", "string")],
            DATABASE if requires_field(input_schema, "data") => {
                return supports_database_data(input_schema)
                    && self.accepts_normalized_arguments(tool, input_schema);
            }
            DATABASE => &[
                ("mode", "string"),
                ("data_source_url", "string"),
                ("view_url", "string"),
            ],
            COMMENTS => &[("page_id", "string")],
            CREATE => &[
                ("pages", "array"),
                ("parent", "object"),
                ("creation_mode", "string"),
            ],
            UPDATE => &[
                ("page_id", "string"),
                ("command", "string"),
                ("content_updates", "array"),
                ("allow_deleting_content", "boolean"),
            ],
            COMMENT => &[("page_id", "string"), ("markdown", "string")],
            Self::ASYNC_TASK_TOOL => &[("task_id", "string")],
            _ => return false,
        };
        supports_fields(input_schema, fields)
            && (tool != UPDATE
                || input_schema
                    .pointer("/properties/allow_deleting_content/type")
                    .and_then(Value::as_str)
                    == Some("boolean"))
            && self.accepts_normalized_arguments(tool, input_schema)
    }

    fn prepare_read(&self, tool: &str, input: Input) -> Result<PreparedRead, ReadError> {
        match tool {
            SEARCH => {
                only(&input, &["query"])?;
                let query = required(&input, "query")?;
                Ok(PreparedRead {
                    tool: SEARCH.into(),
                    place: query.into(),
                    target: named(query),
                    input: object(json!({
                        "query": query,
                        "query_type": "internal"
                    })),
                })
            }
            FETCH | COMMENTS => {
                let (tool, field, target) = if tool == FETCH {
                    (FETCH, "id", "a page")
                } else {
                    (COMMENTS, "page_id", "comments on a page")
                };
                only(&input, &[field])?;
                let id = required_page(&input, field)?;
                Ok(PreparedRead {
                    tool: tool.into(),
                    place: page_link(id),
                    target: target.into(),
                    input: object(json!({(field): id})),
                })
            }
            DATABASE => database(input),
            _ => Err(unknown_tool()),
        }
    }

    fn read_arguments(
        &self,
        tool: &str,
        input_schema: &Value,
        input: Input,
    ) -> Result<Input, ReadError> {
        if tool != DATABASE || !requires_field(input_schema, "data") {
            return Ok(input);
        }
        if !supports_database_data(input_schema) {
            return Err(crate::reads::changed_tool());
        }
        let url_field = match input.get("mode").and_then(Value::as_str) {
            Some("rows") => "data_source_url",
            Some("view") => "view_url",
            _ => return Err(invalid_database()),
        };
        if input.len() != 2 || !input.get(url_field).is_some_and(Value::is_string) {
            return Err(invalid_database());
        }
        Ok(object(json!({"data":input})))
    }

    fn prepare_change(&self, tool: &str, input: Input) -> Result<PreparedChange, ReadError> {
        match tool {
            CREATE => create(input),
            UPDATE => update(input),
            COMMENT => comment(input),
            _ => Err(unknown_tool()),
        }
    }

    fn compared_item(&self, _: &PreparedChange, current: &ReadAnswer) -> Option<ItemName> {
        let page: Value = serde_json::from_str(&current.text).ok()?;
        ItemName::titled(page.get("title")?.as_str()?)
    }

    fn compare(
        &self,
        change: &PreparedChange,
        current: ReadAnswer,
    ) -> Result<Vec<ConnectorChangePassage>, ReadError> {
        let current_page: Value =
            serde_json::from_str(&current.text).map_err(|_| comparison_missing())?;
        let target = change
            .input
            .get("page_id")
            .and_then(Value::as_str)
            .and_then(parse_id)
            .map(page_link)
            .ok_or_else(comparison_missing)?;
        if current.link.as_deref() != Some(target.as_str())
            || current_page.get("truncated") != Some(&json!(false))
        {
            return Err(comparison_missing());
        }
        let markdown = current_page
            .get("markdown")
            .and_then(Value::as_str)
            .ok_or_else(comparison_missing)?;
        let edits = change
            .input
            .get("content_updates")
            .and_then(Value::as_array)
            .filter(|edits| !edits.is_empty())
            .ok_or_else(comparison_missing)?;
        let mut affected = Vec::with_capacity(edits.len());
        let passages = edits
            .iter()
            .map(|edit| {
                let before = edit
                    .get("old_str")
                    .and_then(Value::as_str)
                    .ok_or_else(comparison_missing)?;
                let after = edit
                    .get("new_str")
                    .and_then(Value::as_str)
                    .ok_or_else(comparison_missing)?;
                let start = one_whole_passage(markdown, before).ok_or_else(comparison_missing)?;
                affected.push(start..start + before.len());
                Ok(ConnectorChangePassage {
                    label: heading_above(markdown, start),
                    before: before.into(),
                    after: after.into(),
                })
            })
            .collect::<Result<Vec<_>, _>>()?;

        affected.sort_unstable_by_key(|range| range.start);
        let mut remaining = markdown;
        let mut offset = 0;
        let mut preserved = false;
        for range in affected {
            if range.start < offset {
                return Err(comparison_missing());
            }
            preserved |= !remaining[..range.start - offset].trim().is_empty();
            remaining = &markdown[range.end..];
            offset = range.end;
        }
        if !preserved && remaining.trim().is_empty() {
            return Err(comparison_missing());
        }
        Ok(passages)
    }

    fn poll_change(&self, call: &PreparedChange, result: &Value) -> Option<ChangePoll> {
        if reports_change_failure(result) || wrong_update_page(call, result) {
            return None;
        }
        let body = payload(result)?;
        let task = async_task(&body)?;
        if !matches!(
            task.get("status")?.as_str()?,
            "queued" | "running" | "retrying"
        ) {
            return None;
        }
        let id = async_id(task)?;
        let seconds = task
            .get("poll_after_seconds")
            .and_then(Value::as_u64)
            .unwrap_or(2);
        // A service can require a longer delay than fits within this operation.
        if seconds > 60 {
            return None;
        }
        Some(ChangePoll {
            tool: Self::ASYNC_TASK_TOOL,
            input: object(json!({"task_id": id})),
            delay: Duration::from_secs(seconds.max(1)),
        })
    }

    fn change_status_matches(
        &self,
        call: &PreparedChange,
        original: &Input,
        response: &Value,
    ) -> bool {
        let Some(expected) = original.get("task_id").and_then(Value::as_str) else {
            return false;
        };
        !reports_change_failure(response)
            && !wrong_update_page(call, response)
            && payload(response)
                .as_ref()
                .and_then(async_task)
                .and_then(async_id)
                == Some(expected)
    }

    fn project_read(&self, call: &PreparedRead, result: Value) -> Result<ReadAnswer, ReadError> {
        if let Some(error) = self.read_error(&result) {
            return Err(error);
        }
        let body = payload(&result).ok_or_else(unexpected_read)?;
        match call.tool.as_ref() {
            SEARCH => project_search(&body),
            FETCH => project_page(call, &body),
            DATABASE => project_rows(&body),
            COMMENTS => project_comments(call, &body),
            _ => Err(unknown_tool()),
        }
    }

    fn project_change(
        &self,
        call: &PreparedChange,
        _: &[ConnectorChangePassage],
        result: Value,
    ) -> Result<ReadAnswer, ReadError> {
        if reports_change_failure(&result) || wrong_update_page(call, &result) {
            return Err(uncertain());
        }
        if call.action == COMMENT_ACTION {
            let page = call
                .input
                .get("page_id")
                .and_then(Value::as_str)
                .and_then(parse_id)
                .ok_or_else(uncertain)?;
            if crate::reads::remote::mcp::result_payloads(&result).any(|payload| {
                wrong_comment_page(&payload, page)
                    || async_task(&payload)
                        .and_then(|task| task.get("result"))
                        .is_some_and(|body| wrong_comment_page(body, page))
            }) {
                return Err(uncertain());
            }
        }
        let result = payload(&result).ok_or_else(uncertain)?;
        let body = if let Some(task) = async_task(&result) {
            if async_id(task).is_none()
                || task.get("status").and_then(Value::as_str) != Some("succeeded")
            {
                return Err(uncertain());
            }
            task.get("result").ok_or_else(uncertain)?
        } else {
            &result
        };
        if body.get("error").is_some()
            || body
                .get("warnings")
                .is_some_and(|warnings| warnings.as_array().is_none_or(|items| !items.is_empty()))
        {
            return Err(uncertain());
        }
        match call.action.as_str() {
            CREATE_ACTION => {
                let [page] = result_array(body, "pages").ok_or_else(uncertain)? else {
                    return Err(uncertain());
                };
                let id = returned_id(page, "id").ok_or_else(uncertain)?;
                let link = page_link(id);
                if returned_page(page, "url") != Some(id) {
                    return Err(uncertain());
                }
                Ok(answer(json!({"page_id":id,"url":link}), Some(link), None))
            }
            UPDATE_ACTION => {
                let id = returned_id(body, "page_id").ok_or_else(uncertain)?;
                if call
                    .input
                    .get("page_id")
                    .and_then(Value::as_str)
                    .and_then(parse_id)
                    != Some(id)
                {
                    return Err(uncertain());
                }
                let link = page_link(id);
                Ok(answer(json!({"page_id":id,"url":link}), Some(link), None))
            }
            COMMENT_ACTION => {
                let id = comment_id(body).ok_or_else(uncertain)?;
                let link = call.place.clone();
                Ok(answer(
                    json!({"comment_id":id,"url":link}),
                    Some(link),
                    None,
                ))
            }
            _ => Err(uncertain()),
        }
    }

    fn read_error(&self, result: &Value) -> Option<ReadError> {
        let body = payload(result)?;
        let error = body.get("error").unwrap_or(&body);
        if error.get("code")?.as_str()? != "usage_limit_reached" {
            return None;
        }
        let why = error.get("retry_after_seconds").and_then(Value::as_u64).map_or_else(
            || "Your Notion workspace has used up its shared database searches for this hour. Notion didn’t say when it will reset.".into(),
            |seconds| Reason::wait("Your Notion workspace has used up its shared database searches for this hour.", seconds),
        );
        Some(ReadError {
            code: "notion_database_limit",
            why,
            next: "Wait until Notion's allowance resets, or query a saved view.",
        })
    }
}

impl Notion {
    fn accepts_normalized_arguments(&self, tool: &str, schema: &Value) -> bool {
        let Ok(validator) = jsonschema::validator_for(schema) else {
            return false;
        };
        // Use the same builders that normalize actual calls. Validating a whole
        // request catches constraints on the combination of fields, too.
        const PAGE: &str = SAMPLE_PAGE;
        let collection = format!("collection://{PAGE}");
        let read = |input| {
            self.prepare_read(tool, object(input))
                .and_then(|call| self.read_arguments(tool, schema, call.input))
                .is_ok_and(|input| validator.is_valid(&Value::Object(input)))
        };
        let change = |input| {
            self.prepare_change(tool, object(input))
                .is_ok_and(|call| validator.is_valid(&Value::Object(call.input)))
        };
        match tool {
            SEARCH => read(json!({"query":"Quarterly plan"})),
            FETCH => read(json!({"id":PAGE})),
            COMMENTS => read(json!({"page_id":PAGE})),
            DATABASE => {
                let rows = read(json!({"data_source":collection}));
                let view = read(json!({"view":format!("view://{PAGE}")}));
                if requires_field(schema, "data") {
                    rows && view
                } else {
                    rows || view
                }
            }
            CREATE => [
                json!({"title":"Quarterly plan","markdown":"Planning notes"}),
                json!({"title":"Quarterly plan","markdown":"Planning notes","parent_page":PAGE}),
                json!({"title":"Quarterly plan","markdown":"Planning notes","data_source":collection,"title_property":"Name"}),
            ].into_iter().any(change),
            UPDATE => change(json!({"page_id":PAGE, "passages":[{
                "old":"Previous plan", "new":"Updated plan"
            }]})),
            COMMENT => change(json!({"page_id":PAGE,"markdown":"Planning notes"})),
            Self::ASYNC_TASK_TOOL => validator.is_valid(&json!({"task_id":"task_example"})),
            _ => false,
        }
    }
}

fn comparison_tool(tool: &str) -> Option<&'static str> {
    (tool == UPDATE).then_some(FETCH)
}

fn page_input() -> Value {
    json!({"type":"string","description":"A Notion page link or page ID."})
}

fn schema(properties: Value, required: &[&str]) -> Value {
    json!({"type":"object", "properties":properties, "required":required, "additionalProperties":false})
}

fn tool((name, input): (&str, Value)) -> Option<ReadTool> {
    let info = notion_tool(name)?;
    Some(ReadTool {
        connector: PluginConnectorId::Notion.as_str().into(),
        tool: info.name.into(),
        description: info.description.into(),
        input,
    })
}

fn object(value: Value) -> Input {
    match value {
        Value::Object(fields) => fields,
        _ => Input::new(),
    }
}

fn only(input: &Input, fields: &[&str]) -> Result<(), ReadError> {
    if input.keys().any(|key| !fields.contains(&key.as_str())) {
        return Err(ReadError::invalid(
            "The request contains an unsupported Notion input.",
        ));
    }
    Ok(())
}

fn required<'a>(input: &'a Input, name: &str) -> Result<&'a str, ReadError> {
    optional(input, name)?.ok_or_else(|| ReadError::invalid("A required Notion input is missing."))
}

fn optional<'a>(input: &'a Input, name: &str) -> Result<Option<&'a str>, ReadError> {
    input
        .get(name)
        .map(|value| {
            value
                .as_str()
                .filter(|text| !text.trim().is_empty())
                .ok_or_else(|| ReadError::invalid("Notion inputs must be non-empty text."))
        })
        .transpose()
}

fn parse_id(raw: &str) -> Option<Uuid> {
    if !matches!(raw.len(), 32 | 36) {
        return None;
    }
    Uuid::parse_str(raw).ok()
}

fn page_uuid(source: &str) -> Option<Uuid> {
    if let Some(id) = parse_id(source) {
        return Some(id);
    }
    let url = Url::parse(source).ok()?;
    let host = url.host_str()?;
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || (host != "notion.so" && host != "www.notion.so" && !host.ends_with(".notion.site"))
    {
        return None;
    }
    let segment = url.path_segments()?.rfind(|segment| !segment.is_empty())?;
    parse_id(segment).or_else(|| {
        for width in [36, 32] {
            if let Some((title, id)) = segment
                .len()
                .checked_sub(width)
                .and_then(|offset| segment.split_at_checked(offset))
                && title.ends_with('-')
                && let Some(id) = parse_id(id)
            {
                return Some(id);
            }
        }
        None
    })
}

fn required_page(input: &Input, field: &str) -> Result<Uuid, ReadError> {
    page_uuid(required(input, field)?.trim()).ok_or_else(invalid_page)
}

fn invalid_page() -> ReadError {
    ReadError {
        code: "invalid_notion_page",
        why: "This tool accepts Notion page links and page IDs. Links to other services and special Notion IDs are unavailable.".into(),
        next: "Copy the page link from Notion, or use a page from Notion search.",
    }
}

fn page_link(id: Uuid) -> String {
    format!("https://www.notion.so/{}", id.simple())
}

fn scoped_id(input: &str, scheme: &str) -> Option<Uuid> {
    let (prefix, id) = input.split_once("://")?;
    (scheme == prefix).then(|| parse_id(id)).flatten()
}

// A string or boolean can still exclude the exact value ticketd always sends.
fn accepts_literal(schema: &Value, field: &str, value: Value) -> bool {
    jsonschema::validator_for(&schema["properties"][field])
        .is_ok_and(|validator| validator.is_valid(&value))
}

fn supports_fields(schema: &Value, fields: &[(&str, &str)]) -> bool {
    allows_type(schema, "object")
        && schema.get("required").is_none_or(|required| {
            required.as_array().is_some_and(|required| {
                required
                    .iter()
                    .all(|name| fields.iter().any(|(field, _)| name == *field))
            })
        })
        && fields.iter().all(|(field, kind)| {
            schema
                .get("properties")
                .and_then(|properties| properties.get(*field))
                .is_some_and(|property| property.is_object() && allows_type(property, kind))
        })
}

fn allows_type(schema: &Value, expected: &str) -> bool {
    schema.get("type").is_none_or(|kind| {
        kind == expected
            || kind
                .as_array()
                .is_some_and(|kinds| kinds.iter().any(|kind| kind == expected))
    })
}

fn supports_database_data(input_schema: &Value) -> bool {
    if !supports_fields(input_schema, &[("data", "object")]) {
        return false;
    }
    let Some(variants) = input_schema
        .pointer("/properties/data/anyOf")
        .and_then(Value::as_array)
    else {
        return false;
    };
    [("rows", "data_source_url"), ("view", "view_url")]
        .into_iter()
        .all(|(mode, url)| {
            variants.iter().any(|variant| {
                variant["type"] == "object"
                    && variant["properties"]["mode"]["type"] == "string"
                    && variant["properties"][url]["type"] == "string"
                    && supports_fields(variant, &[("mode", "string"), (url, "string")])
                    && accepts_literal(variant, "mode", json!(mode))
                    && requires_field(variant, "mode")
                    && requires_field(variant, url)
                    && matches!(
                        variant["properties"]["mode"]["enum"].as_array().map(Vec::as_slice),
                        Some([value]) if value == mode
                    )
            })
        })
}

fn requires_field(schema: &Value, field: &str) -> bool {
    schema
        .get("required")
        .and_then(Value::as_array)
        .is_some_and(|fields| fields.iter().any(|value| value.as_str() == Some(field)))
}

fn invalid_database() -> ReadError {
    ReadError::invalid(
        "Use one Notion collection:// link for rows or one view:// link for a saved view.",
    )
}

fn database(input: Input) -> Result<PreparedRead, ReadError> {
    only(&input, &["data_source", "view"])?;
    let (field, mode, scheme, raw) =
        match (optional(&input, "data_source")?, optional(&input, "view")?) {
            (Some(value), None) => ("data_source_url", "rows", "collection", value),
            (None, Some(value)) => ("view_url", "view", "view", value),
            _ => return Err(invalid_database()),
        };
    let id = scoped_id(raw.trim(), scheme).ok_or_else(invalid_database)?;
    Ok(PreparedRead {
        tool: DATABASE.into(),
        place: format!("{scheme}://{id}"),
        target: "a database".into(),
        input: object(json!({"mode":mode, (field):format!("{scheme}://{id}")})),
    })
}

fn create(input: Input) -> Result<PreparedChange, ReadError> {
    only(
        &input,
        &[
            "title",
            "markdown",
            "parent_page",
            "data_source",
            "title_property",
        ],
    )?;
    let title = required(&input, "title")?;
    let markdown = required(&input, "markdown")?;
    let data_source = optional(&input, "data_source")?;
    let title_property = optional(&input, "title_property")?;
    let mut properties = Input::new();
    let (place, link, mut wire) = match (optional(&input, "parent_page")?, data_source) {
        (None, None) => (
            "Private in Notion".into(),
            None,
            object(json!({"creation_mode":"draft"})),
        ),
        (Some(page), None) => {
            let id = page_uuid(page.trim()).ok_or_else(invalid_page)?;
            (
                format!("Under Notion page {}", page_link(id)),
                Some(page_link(id)),
                object(json!({"parent":{"page_id":id}})),
            )
        }
        (None, Some(source)) => {
            let id = scoped_id(source.trim(), "collection").ok_or_else(|| {
                ReadError::invalid("Use the Notion collection:// link for the parent data source.")
            })?;
            (
                format!("In Notion data source {id}"),
                None,
                object(json!({"parent":{"data_source_id":id}})),
            )
        }
        (Some(_), Some(_)) => {
            return Err(ReadError::invalid(
                "Choose one Notion destination for the new page.",
            ));
        }
    };
    if title_property.is_some() != data_source.is_some() {
        return Err(ReadError::invalid(
            "Include the title property name when creating in a Notion data source.",
        ));
    }
    let name = title_property.unwrap_or("title");
    if matches!(name, "id" | "url") {
        return Err(ReadError::invalid("Use the data source's title property."));
    }
    properties.insert(name.into(), json!(title));
    wire.insert(
        "pages".into(),
        json!([{"properties":properties,"content":markdown}]),
    );
    Ok(PreparedChange {
        action: CREATE_ACTION.into(),
        comparison: None,
        preview: Some(ConnectorApprovalPreview::Page {
            title: title.into(),
            markdown: markdown.into(),
        }),
        place,
        link,
        target: named(title),
        input: wire,
    })
}

fn update(input: Input) -> Result<PreparedChange, ReadError> {
    only(&input, &["page_id", "passages"])?;
    let id = required_page(&input, "page_id")?;
    let invalid = || {
        ReadError::invalid(
            "Provide distinct, non-empty Notion passages and their replacements. Copy the existing lines exactly and preserve surrounding page content.",
        )
    };
    let passages = input
        .get("passages")
        .and_then(Value::as_array)
        .filter(|passages| (1..=MAX_PASSAGES).contains(&passages.len()))
        .ok_or_else(invalid)?;
    let passages = passages
        .iter()
        .map(|passage| {
            let passage = passage.as_object().ok_or_else(invalid)?;
            only(passage, &["old", "new"])?;
            let old = required(passage, "old")?;
            let new = required(passage, "new")?;
            if old == new || !editable_passage(old) || !editable_passage(new) {
                return Err(invalid());
            }
            Ok((old, new))
        })
        .collect::<Result<Vec<_>, _>>()?;
    for (index, (old, new)) in passages.iter().enumerate() {
        if passages
            .iter()
            .enumerate()
            .any(|(other_index, (other, _))| {
                index != other_index && (old.contains(*other) || new.contains(*other))
            })
        {
            return Err(invalid());
        }
    }

    let place = page_link(id);
    let updates: Vec<_> = passages
        .into_iter()
        .map(|(old, new)| json!({"old_str":old,"new_str":new}))
        .collect();
    Ok(PreparedChange {
        action: UPDATE_ACTION.into(),
        comparison: Some(ComparisonSource {
            snapshot_fields: Vec::new(),
            names_only: false,
            tool: comparison_tool(UPDATE)
                .ok_or_else(comparison_missing)?
                .into(),
            input: object(json!({"id":id})),
        }),
        preview: None,
        link: Some(place.clone()),
        place,
        target: "a page".into(),
        input: object(json!({
            "page_id":id,
            "command":"update_content",
            "allow_deleting_content":false,
            "content_updates":updates
        })),
    })
}

fn editable_passage(text: &str) -> bool {
    text == text.trim()
        && !text.contains(['<', '>', '\\', '`'])
        && !text
            .chars()
            .any(|character| character.is_control() && character != '\n')
}

fn one_whole_passage(markdown: &str, passage: &str) -> Option<usize> {
    let start = markdown.find(passage)?;
    let end = start + passage.len();
    let after_first_character = start + passage.chars().next()?.len_utf8();
    (markdown[..start].ends_with('\n') || start == 0).then_some(())?;
    (markdown[end..].starts_with('\n') || end == markdown.len()).then_some(())?;
    (!markdown[after_first_character..].contains(passage)).then_some(start)
}

fn comment(input: Input) -> Result<PreparedChange, ReadError> {
    only(&input, &["page_id", "markdown"])?;
    let id = required_page(&input, "page_id")?;
    let markdown = required(&input, "markdown")?;
    let place = page_link(id);
    Ok(PreparedChange {
        action: COMMENT_ACTION.into(),
        comparison: None,
        preview: Some(ConnectorApprovalPreview::Comment {
            markdown: markdown.into(),
        }),
        link: Some(place.clone()),
        place,
        target: "a page".into(),
        input: object(json!({"page_id":id,"markdown":markdown})),
    })
}

fn payload(result: &Value) -> Option<Value> {
    if let Some(body) = result
        .get("structuredContent")
        .filter(|body| body.is_object())
    {
        return Some(body.clone());
    }
    let [block] = result_array(result, "content")? else {
        return None;
    };
    if block.get("type")?.as_str()? != "text" {
        return None;
    }
    serde_json::from_str(block.get("text")?.as_str()?).ok()
}

fn reports_change_failure(result: &Value) -> bool {
    use crate::reads::remote::mcp::{contradictory_change, result_payloads};

    let failed = |value: &Value| {
        contradictory_change(value) || value.get("comment").is_some_and(contradictory_change)
    };
    contradictory_change(result)
        || result_payloads(result).any(|body| {
            failed(&body)
                || async_task(&body).is_some_and(|task| {
                    contradictory_change(task) || task.get("result").is_some_and(failed)
                })
        })
}

fn wrong_update_page(call: &PreparedChange, result: &Value) -> bool {
    if call.action != UPDATE_ACTION {
        return false;
    }
    let Some(expected) = call
        .input
        .get("page_id")
        .and_then(Value::as_str)
        .and_then(parse_id)
    else {
        return true;
    };
    let mismatched_id = |body: &Value| {
        body.get("page_id")
            .is_some_and(|id| id.as_str().and_then(parse_id) != Some(expected))
    };
    let wrong_page = |body: &Value| {
        mismatched_id(body)
            || (body.get("object").and_then(Value::as_str) == Some("page")
                && body.get("id").is_some()
                && returned_id(body, "id") != Some(expected))
            || body
                .get("url")
                .is_some_and(|_| returned_page(body, "url") != Some(expected))
    };
    crate::reads::remote::mcp::result_payloads(result).any(|body| {
        if let Some(task) = async_task(&body) {
            mismatched_id(&body)
                || mismatched_id(task)
                || task.get("result").is_some_and(wrong_page)
        } else {
            wrong_page(&body)
        }
    })
}

fn wrong_comment_page(body: &Value, expected: Uuid) -> bool {
    [Some(body), body.get("comment")]
        .into_iter()
        .flatten()
        .any(|body| {
            [body.get("page_id"), body.pointer("/parent/page_id")]
                .into_iter()
                .flatten()
                .any(|value| value.as_str().and_then(parse_id) != Some(expected))
        })
}

fn async_task(body: &Value) -> Option<&Value> {
    body.get("async_task").or_else(|| {
        let is_task = body.get("object").and_then(Value::as_str) == Some("async_task")
            || (body.get("status").is_some() && async_id(body).is_some());
        is_task.then_some(body)
    })
}

fn async_id(task: &Value) -> Option<&str> {
    let id = task.get("id").or_else(|| task.get("task_id"))?.as_str()?;
    let suffix = id.strip_prefix("task_")?;
    (!suffix.is_empty()
        && suffix.len() <= 128
        && suffix
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_')))
    .then_some(id)
}

fn result_array<'a>(body: &'a Value, name: &str) -> Option<&'a [Value]> {
    body.get(name)?.as_array().map(Vec::as_slice)
}

fn returned_id(body: &Value, name: &str) -> Option<Uuid> {
    parse_id(body.get(name)?.as_str()?)
}

fn returned_page(body: &Value, name: &str) -> Option<Uuid> {
    let link = body.get(name)?.as_str()?;
    link.starts_with("https://")
        .then(|| page_uuid(link))
        .flatten()
}

fn comment_id(body: &Value) -> Option<Uuid> {
    if let Some(comment) = body.get("comment") {
        return returned_id(comment, "id");
    }
    if body.get("object").and_then(Value::as_str) == Some("comment") {
        return returned_id(body, "id");
    }
    returned_id(body, "comment_id")
}

fn answer(body: Value, link: Option<String>, target: Option<String>) -> ReadAnswer {
    ReadAnswer {
        text: body.to_string(),
        link,
        target,
    }
}

fn project_search(body: &Value) -> Result<ReadAnswer, ReadError> {
    if body.get("type").and_then(Value::as_str) != Some("workspace_search") {
        return Err(unexpected_read());
    }
    let results: Vec<_> = result_array(body, "results")
        .ok_or_else(unexpected_read)?
        .iter()
        .filter_map(|item| {
            if item.get("type")?.as_str()? != "page" {
                return None;
            }
            let id = returned_page(item, "url")?;
            let title = item.get("title")?.as_str()?;
            Some(json!({"id":id, "title":title, "url":page_link(id)}))
        })
        .collect();
    Ok(answer(json!({"results":results}), None, None))
}

fn project_page(call: &PreparedRead, body: &Value) -> Result<ReadAnswer, ReadError> {
    if body.pointer("/metadata/type").and_then(Value::as_str) != Some("page") {
        return Err(invalid_page());
    }
    let id = returned_page(body, "url").ok_or_else(unexpected_read)?;
    let link = page_link(id);
    if link != call.place {
        return Err(unexpected_read());
    }
    let markdown = body
        .get("text")
        .and_then(Value::as_str)
        .ok_or_else(unexpected_read)?;
    let title = body
        .get("title")
        .and_then(Value::as_str)
        .ok_or_else(unexpected_read)?;
    let markdown = page_markdown(markdown);
    let truncated = body
        .get("truncated")
        .is_some_and(|value| value.as_bool() != Some(false));
    Ok(answer(
        json!({"title": title, "url": link, "markdown":markdown, "truncated":truncated}),
        Some(link),
        (!title.trim().is_empty()).then(|| named(title)),
    ))
}

fn page_markdown(text: &str) -> &str {
    // Notion's normal page answer wraps enhanced Markdown in a content element.
    // Keep a bare Markdown answer intact since line endings affect comparisons.
    text.split_once("\n<content>\n")
        .and_then(|(_, content)| content.rsplit_once("\n</content>"))
        .map_or(text, |(markdown, _)| markdown)
}

fn project_rows(body: &Value) -> Result<ReadAnswer, ReadError> {
    let results = result_array(body, "results").ok_or_else(unexpected_read)?;
    let more = body
        .get("has_more")
        .and_then(Value::as_bool)
        .ok_or_else(unexpected_read)?;
    Ok(answer(
        json!({"results":results, "has_more":more}),
        None,
        None,
    ))
}

fn project_comments(call: &PreparedRead, body: &Value) -> Result<ReadAnswer, ReadError> {
    let comments = result_array(body, "results")
        .or_else(|| result_array(body, "comments"))
        .ok_or_else(unexpected_read)?;
    let comments: Vec<String> = comments
        .iter()
        .map(|comment| {
            if let Some(markdown) = comment.get("markdown").and_then(Value::as_str) {
                return Ok(markdown.to_owned());
            }
            let rich_text = result_array(comment, "rich_text").ok_or_else(unexpected_read)?;
            rich_text
                .iter()
                .map(|item| {
                    item.get("plain_text")
                        .or_else(|| item.pointer("/text/content"))
                        .and_then(Value::as_str)
                        .ok_or_else(unexpected_read)
                })
                .collect()
        })
        .collect::<Result<_, _>>()?;
    let link = call.place.clone();
    Ok(answer(
        json!({"comments":comments, "url":link}),
        Some(link),
        None,
    ))
}

fn unknown_tool() -> ReadError {
    ReadError {
        code: "unknown_notion_tool",
        why: "This Notion tool is unavailable in ticketd.".into(),
        next: "Use ticketd connector tools notion to see the tools on this connection.",
    }
}

fn comparison_missing() -> ReadError {
    ReadError {
        code:"comparison_missing",
        why:"The complete Notion page no longer contains one matching passage that can be changed on its own.".into(),
        next:"Read the Notion page again and propose a fresh passage change.",
    }
}

fn unexpected_read() -> ReadError {
    ReadError {
        code: "unexpected_notion_reply",
        why: "Notion returned a response ticketd could not verify.".into(),
        next: "Check the item in Notion before relying on this answer.",
    }
}

fn uncertain() -> ReadError {
    ReadError {
        code: "notion_change_uncertain",
        why: "Notion did not confirm the complete change. It may have applied some or all of it."
            .into(),
        next: "Inspect the item in Notion before proposing another change.",
    }
}

#[cfg(test)]
mod tests;
