//! Reviewed Jira and Confluence calls. All I/O and approvals belong to the broker.

mod blocks;
mod projection;
#[cfg(test)]
mod tests;

use serde_json::{Value, json};
use ticketd_core::{
    connector_calls::{ConnectorApprovalPreview, ConnectorChangePassage},
    connector_setup::{
        ATLASSIAN_TOOLS, ConnectorId, PluginConnectorId, ToolKind, accepts_requests, atlassian_tool,
    },
};

use super::{
    Atlassian, RESOURCES, administrator_denied, grant_expired, site_binding, site_origin, sites,
};
use crate::reads::{
    ComparisonSource, Input, ItemName, PreparedChange, PreparedRead, ReadAnswer, ReadError,
    ReadTool, named,
    remote::{RemoteConnector, SessionProbeError},
};

const JIRA_SEARCH: &str = "searchJiraIssuesUsingJql";
const JIRA_ISSUE: &str = "getJiraIssue";
const JIRA_COMMENTS: &str = "listJiraIssueComments";
const JIRA_STATUSES: &str = "listJiraIssueTransitions";
const JIRA_CREATE: &str = "createJiraIssue";
const JIRA_EDIT: &str = "editJiraIssue";
const JIRA_STATUS: &str = "transitionJiraIssue";
const JIRA_COMMENT: &str = "addOrEditJiraIssueComment";
const CONFLUENCE_SEARCH: &str = "searchConfluence";
const CONFLUENCE_PAGE: &str = "getConfluenceContent";
const CONFLUENCE_COMMENTS: &str = "listConfluenceComments";
const CONFLUENCE_CREATE: &str = "createConfluenceContent";
const CONFLUENCE_EDIT: &str = "updateConfluenceContent";
const CONFLUENCE_COMMENT: &str = "createConfluenceComment";
const MAX_BLOCKS: usize = 32;

impl RemoteConnector for Atlassian {
    fn id(&self) -> ConnectorId {
        PluginConnectorId::Atlassian.into()
    }

    fn address(&self) -> &str {
        Self::ADDRESS
    }

    fn service(&self) -> &'static str {
        "Jira and Confluence"
    }

    fn read_tools(&self) -> Vec<ReadTool> {
        visible_tools(|kind| kind == ToolKind::Read)
    }

    fn change_tools(&self) -> Vec<ReadTool> {
        visible_tools(|kind| kind != ToolKind::Read)
    }

    fn kind(&self, tool: &str) -> ToolKind {
        atlassian_tool(tool).map_or(ToolKind::Change, |tool| tool.kind)
    }

    fn can_read_back(&self, tool: &str) -> bool {
        comparison_read(tool).is_some()
    }

    fn required_comparison_read(&self, tool: &str) -> Option<&str> {
        comparison_read(tool).map(|(read, _)| read)
    }

    fn supports(&self, tool: &str, input_schema: &Value) -> bool {
        tool == RESOURCES || supports(tool, input_schema)
    }

    fn sent_requests(&self, wire_tool: &str, _: &Value) -> Option<Vec<Input>> {
        // The session probe always goes out with nothing in it.
        if wire_tool == RESOURCES {
            return Some(vec![Input::new()]);
        }
        atlassian_tool(wire_tool)?;
        sample_requests(wire_tool).ok()
    }

    fn session_probe(&self) -> Option<&'static str> {
        Some(RESOURCES)
    }

    fn check_session_probe(
        &self,
        result: &Value,
        input: Option<&Input>,
        saved_scope: Option<&str>,
    ) -> Result<(), SessionProbeError> {
        if administrator_denied(result) {
            return Err(SessionProbeError::Refused(ReadError {
                code: "atlassian_admin_approval",
                why: "Your Atlassian organization requires administrator approval for ticketd."
                    .into(),
                next: "Ask an Atlassian administrator to allow ticketd.",
            }));
        }
        if grant_expired(result) {
            return Err(SessionProbeError::Expired);
        }
        let sites = sites(result).ok_or_else(|| SessionProbeError::Refused(unexpected()))?;
        if sites.is_empty() {
            return Err(SessionProbeError::Expired);
        }
        if saved_scope != Some(site_binding(&sites).as_str()) {
            return Err(SessionProbeError::Reconnect);
        }
        if let Some(input) = input {
            let site = value_text(input.get("cloudId"))
                .ok_or_else(|| SessionProbeError::Refused(invalid()))?;
            if !sites.contains_key(site) {
                return Err(SessionProbeError::Refused(ReadError {
                    code: "blocked",
                    why: "That site is outside the Atlassian sign-in.".into(),
                    next: "Use a site selected in Atlassian when connecting Jira and Confluence.",
                }));
            }
        }
        Ok(())
    }

    fn prepare_read(&self, tool: &str, input: Input) -> Result<PreparedRead, ReadError> {
        let entry = reviewed(tool, ToolKind::Read)?;
        validate(entry.name, &input)?;
        let mut input = input;
        let site = canonical_site(&mut input)?;
        let page = || Ok::<_, ReadError>(page_link(&site, required_id(&input, "pageId")?));
        let (place, target) = match entry.name {
            JIRA_ISSUE => {
                let key = required_issue(&input)?;
                (issue_link(&site, key), key.to_owned())
            }
            JIRA_COMMENTS => {
                let key = required_issue(&input)?;
                (issue_link(&site, key), format!("comments on {key}"))
            }
            JIRA_STATUSES => {
                let key = required_issue(&input)?;
                (issue_link(&site, key), format!("next statuses of {key}"))
            }
            CONFLUENCE_PAGE => {
                let page = (page()?, "a page".to_owned());
                input.entry("format").or_insert_with(|| json!("markdown"));
                page
            }
            CONFLUENCE_COMMENTS => (page()?, "comments on a page".to_owned()),
            JIRA_SEARCH => (site, "issues".to_owned()),
            CONFLUENCE_SEARCH => (site, "pages".to_owned()),
            _ => return Err(invalid()),
        };
        Ok(PreparedRead {
            tool: entry.name.into(),
            place,
            target,
            input,
        })
    }

    fn read_arguments(&self, tool: &str, _: &Value, mut input: Input) -> Result<Input, ReadError> {
        match tool {
            // An edit is compared with these, so don't rely on the default view.
            JIRA_ISSUE => {
                input.insert("fields".into(), json!(["summary", "status", "description"]));
            }
            CONFLUENCE_PAGE => {
                for (field, wire) in [("pageId", "contentId"), ("format", "content_format")] {
                    let value = input.remove(field).ok_or_else(invalid)?;
                    input.insert(wire.into(), value);
                }
                input.insert("detail".into(), json!("full"));
            }
            CONFLUENCE_COMMENTS => {
                let page = input.remove("pageId").ok_or_else(invalid)?;
                input.insert("content-id".into(), page);
            }
            _ => {}
        }
        Ok(input)
    }

    fn prepare_change(&self, tool: &str, input: Input) -> Result<PreparedChange, ReadError> {
        if atlassian_tool(tool).is_none_or(|entry| entry.kind == ToolKind::Read) {
            return Err(invalid());
        }
        validate(tool, &input)?;
        let mut input = input;
        let site = canonical_site(&mut input)?;
        let related_read = comparison_read(tool);
        let title = |field| named(value_text(input.get(field)).unwrap_or_default());
        let (place, target) = match tool {
            JIRA_EDIT | JIRA_STATUS | JIRA_COMMENT => {
                let key = required_issue(&input)?;
                (issue_link(&site, key), key.to_owned())
            }
            CONFLUENCE_EDIT | CONFLUENCE_COMMENT => (
                page_link(&site, required_id(&input, "pageId")?),
                "a page".to_owned(),
            ),
            JIRA_CREATE => (
                format!("{site}/browse/{}", required_project(&input)?),
                title("summary"),
            ),
            CONFLUENCE_CREATE => (
                format!("{site}/wiki/spaces/{}", required_id(&input, "spaceId")?),
                title("title"),
            ),
            _ => return Err(invalid()),
        };
        let comparison = related_read
            .map(|(tool, key)| {
                let target = input.get(key).cloned().ok_or_else(invalid)?;
                let mut read = Input::from_iter([
                    ("cloudId".into(), Value::String(site.clone())),
                    (key.into(), target),
                ]);
                if tool == CONFLUENCE_PAGE {
                    read.insert("format".into(), json!("html"));
                }
                Ok::<_, ReadError>(ComparisonSource {
                    snapshot_fields: Vec::new(),
                    names_only: false,
                    tool: tool.into(),
                    input: read,
                })
            })
            .transpose()?;
        let preview = if comparison.is_none() {
            Some(change_preview(tool, &input)?)
        } else {
            None
        };
        let input = wire_change(tool, input)?;
        Ok(PreparedChange {
            action: match tool {
                JIRA_CREATE => "create an issue",
                JIRA_EDIT => "change an issue",
                JIRA_STATUS => "change an issue’s status",
                JIRA_COMMENT => "comment on an issue",
                CONFLUENCE_CREATE => "create a page",
                CONFLUENCE_EDIT => "change a page",
                _ => "comment on a page",
            }
            .into(),
            comparison,
            preview,
            link: (tool == CONFLUENCE_COMMENT).then(|| place.clone()),
            place,
            target,
            input,
        })
    }

    fn compared_item(&self, change: &PreparedChange, current: &ReadAnswer) -> Option<ItemName> {
        let item: Value = serde_json::from_str(&current.text).ok()?;
        if change.input.contains_key("edits") {
            ItemName::titled(value_text(item.get("title"))?)
        } else {
            ItemName::keyed(value_text(item.get("summary"))?)
        }
    }

    fn compare(
        &self,
        change: &PreparedChange,
        current: ReadAnswer,
    ) -> Result<Vec<ConnectorChangePassage>, ReadError> {
        if current.link.as_deref() != Some(change.place.as_str()) {
            return Err(incomplete());
        }
        let current: Value = serde_json::from_str(&current.text).map_err(|_| incomplete())?;
        if change.input.contains_key("edits") {
            compare_page(change, &current)
        } else {
            compare_issue(change, &current)
        }
    }

    fn project_read(&self, call: &PreparedRead, result: Value) -> Result<ReadAnswer, ReadError> {
        projection::read(call, result)
    }

    fn project_change(
        &self,
        call: &PreparedChange,
        _: &[ConnectorChangePassage],
        result: Value,
    ) -> Result<ReadAnswer, ReadError> {
        projection::change(call, result)
    }
}

fn reviewed(
    name: &str,
    kind: ToolKind,
) -> Result<&'static ticketd_core::connector_setup::AtlassianTool, ReadError> {
    atlassian_tool(name)
        .filter(|tool| tool.kind == kind)
        .ok_or_else(invalid)
}

fn visible_tools(include: impl Fn(ToolKind) -> bool) -> Vec<ReadTool> {
    ATLASSIAN_TOOLS
        .iter()
        .filter(|entry| include(entry.kind))
        .map(|entry| ReadTool {
            connector: "atlassian".into(),
            tool: entry.name.into(),
            description: entry.description.into(),
            input: schema(entry.name),
        })
        .collect()
}

fn text() -> Value {
    json!({"type":"string","minLength":1})
}

fn object(properties: Value, required: &[&str]) -> Value {
    json!({"type":"object","properties":properties,"required":required,"additionalProperties":false})
}

fn schema(tool: &str) -> Value {
    let mut fields = Input::new();
    fields.insert("cloudId".into(), json!({
        "type":"string","description":"The HTTPS address of a site selected when signing in to Atlassian."
    }));
    let required = match tool {
        JIRA_SEARCH => add(&mut fields, &["jql"]),
        CONFLUENCE_SEARCH => add(&mut fields, &["cql"]),
        JIRA_ISSUE | JIRA_COMMENTS | JIRA_STATUSES => add(&mut fields, &["issueIdOrKey"]),
        CONFLUENCE_PAGE => {
            fields.insert("format".into(), json!({
                "type":"string","enum":["markdown","html"],
                "description":"Use html before changing the page. It shows the ID of each block. Without it, the page comes as Markdown."
            }));
            add(&mut fields, &["pageId"])
        }
        CONFLUENCE_COMMENTS => add(&mut fields, &["pageId"]),
        JIRA_CREATE => {
            fields.insert("description".into(), text());
            add(&mut fields, &["projectKey", "issueType", "summary"])
        }
        JIRA_EDIT => {
            let mut issue_fields = object(json!({"summary":text(),"description":text()}), &[]);
            issue_fields["minProperties"] = json!(1);
            fields.insert("fields".into(), issue_fields);
            fields.insert("contentFormat".into(), json!({
                "type":"string","enum":["markdown","html"],
                "description":"The description's format. Use html when the issue's own description is HTML."
            }));
            let mut required = add(&mut fields, &["issueIdOrKey"]);
            required.push("fields");
            required
        }
        JIRA_STATUS => {
            let required = add(&mut fields, &["issueIdOrKey", "status"]);
            fields["status"]["description"] = json!(
                "The name of the status to move to. listJiraIssueTransitions gives the choices."
            );
            required
        }
        JIRA_COMMENT => add(&mut fields, &["issueIdOrKey", "commentBody"]),
        CONFLUENCE_CREATE => add(&mut fields, &["spaceId", "title", "body"]),
        CONFLUENCE_EDIT => {
            fields.insert(
                "blocks".into(),
                json!({
                    "type":"array","minItems":1,"maxItems":MAX_BLOCKS,"items":object(json!({
                        "id":{
                            "type":"string","pattern":"^[A-Za-z0-9-]{1,64}$",
                            "description":"The data-local-id of the block to change."
                        },
                        "html":{
                            "type":"string",
                            "description":"The whole block as it should be. Keep its data-local-id. Leave this empty to remove the block, or add a new block after it to insert one."
                        }
                    }), &["id","html"])
                }),
            );
            let mut required = add(&mut fields, &["pageId", "snapshot"]);
            fields["snapshot"]["description"] = json!(
                "The snapshot from reading the page as html. Another edit makes it out of date."
            );
            required.push("blocks");
            required
        }
        CONFLUENCE_COMMENT => add(&mut fields, &["pageId", "commentBody"]),
        _ => return Value::Null,
    };
    object(Value::Object(fields), &required)
}

fn add<'a>(fields: &mut Input, keys: &'a [&'a str]) -> Vec<&'a str> {
    for key in keys {
        fields.insert((*key).into(), text());
    }
    let mut required = vec!["cloudId"];
    required.extend(keys.iter().copied());
    required
}

fn comparison_read(tool: &str) -> Option<(&'static str, &'static str)> {
    match tool {
        JIRA_EDIT | JIRA_STATUS => Some((JIRA_ISSUE, "issueIdOrKey")),
        CONFLUENCE_EDIT => Some((CONFLUENCE_PAGE, "pageId")),
        _ => None,
    }
}

/// A live tool must take a full request exactly as ticketd would send it.
pub(super) fn supports(tool: &str, schema: &Value) -> bool {
    schema.get("type").and_then(Value::as_str) == Some("object")
        && sample_request(tool)
            .is_ok_and(|request| accepts_requests(schema, &[Value::Object(request)]))
}

/// A request with every field ticketd can fill in for this tool.
fn sample_request(tool: &str) -> Result<Input, ReadError> {
    prepared(tool, sample_fields(tool)?)
}

/// What an agent gives ticketd for one of each tool, with every optional input
/// that changes the request left out.
fn bare_fields(tool: &str) -> Result<Value, ReadError> {
    let mut fields = sample_fields(tool)?;
    match tool {
        JIRA_CREATE => {
            fields
                .as_object_mut()
                .ok_or_else(invalid)?
                .remove("description");
        }
        JIRA_EDIT => fields["fields"] = json!({"summary": "Title"}),
        _ => {}
    }
    Ok(fields)
}

/// What an agent gives ticketd to fill in every input of this tool.
fn sample_fields(tool: &str) -> Result<Value, ReadError> {
    let mut input = match tool {
        JIRA_SEARCH => json!({"jql": "project = TEAM"}),
        CONFLUENCE_SEARCH => json!({"cql": "type = page"}),
        JIRA_ISSUE | JIRA_COMMENTS | JIRA_STATUSES => json!({"issueIdOrKey": "TEAM-12"}),
        CONFLUENCE_PAGE | CONFLUENCE_COMMENTS => json!({"pageId": "718"}),
        JIRA_CREATE => json!({
            "projectKey": "TEAM", "issueType": "Task", "summary": "Title", "description": "Text"
        }),
        JIRA_EDIT => json!({
            "issueIdOrKey": "TEAM-12", "fields": {"summary": "Title", "description": "Text"}
        }),
        JIRA_STATUS => json!({"issueIdOrKey": "TEAM-12", "status": "Done"}),
        JIRA_COMMENT => json!({"issueIdOrKey": "TEAM-12", "commentBody": "Text"}),
        CONFLUENCE_CREATE => json!({"spaceId": "65", "title": "Title", "body": "Text"}),
        CONFLUENCE_EDIT => json!({
            "pageId": "718", "snapshot": "v:4", "blocks": [
                {"id": "839168a7-9cc1", "html": "<p>Text</p>"}, {"id": "a61945bc-d732", "html": ""}
            ]
        }),
        CONFLUENCE_COMMENT => json!({"pageId": "718", "commentBody": "Text"}),
        _ => return Err(invalid()),
    };
    input["cloudId"] = json!("https://sample.atlassian.net");
    Ok(input)
}

/// What ticketd sends for these fields, as the service sees it.
fn prepared(tool: &str, fields: Value) -> Result<Input, ReadError> {
    let Value::Object(input) = fields else {
        return Err(invalid());
    };
    if Atlassian.kind(tool) == ToolKind::Read {
        let read = Atlassian.prepare_read(tool, input)?;
        Atlassian.read_arguments(tool, &Value::Null, read.input)
    } else {
        Atlassian
            .prepare_change(tool, input)
            .map(|change| change.input)
    }
}

/// Requests that together show every input ticketd sends, and which of them
/// it sends every time.
fn sample_requests(tool: &str) -> Result<Vec<Input>, ReadError> {
    Ok(vec![
        prepared(tool, sample_fields(tool)?)?,
        prepared(tool, bare_fields(tool)?)?,
    ])
}

fn validate(tool: &str, input: &Input) -> Result<(), ReadError> {
    if jsonschema::validator_for(&schema(tool))
        .is_ok_and(|validator| validator.is_valid(&Value::Object(input.clone())))
    {
        Ok(())
    } else {
        Err(invalid())
    }
}

fn canonical_site(input: &mut Input) -> Result<String, ReadError> {
    let site = value_text(input.get("cloudId"))
        .and_then(site_origin)
        .ok_or_else(invalid)?;
    input.insert("cloudId".into(), Value::String(site.clone()));
    Ok(site)
}

fn required_id<'a>(input: &'a Input, key: &str) -> Result<&'a str, ReadError> {
    value_text(input.get(key))
        .filter(|value| numeric_id(value))
        .ok_or_else(invalid)
}

fn numeric_id(value: &str) -> bool {
    !value.is_empty() && value.len() <= 32 && value.bytes().all(|byte| byte.is_ascii_digit())
}

fn required_issue(input: &Input) -> Result<&str, ReadError> {
    value_text(input.get("issueIdOrKey"))
        .filter(|key| issue_key(key))
        .ok_or_else(invalid)
}

fn issue_key(key: &str) -> bool {
    key.split_once('-')
        .is_some_and(|(project, number)| project_key(project) && numeric_id(number))
}

fn project_key(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 32
        && value
            .bytes()
            .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_')
}

fn required_project(input: &Input) -> Result<&str, ReadError> {
    value_text(input.get("projectKey"))
        .filter(|key| project_key(key))
        .ok_or_else(invalid)
}

fn issue_link(site: &str, issue: &str) -> String {
    format!("{site}/browse/{issue}")
}

fn page_link(site: &str, page: &str) -> String {
    format!("{site}/wiki/pages/viewpage.action?pageId={page}")
}

fn value_text(value: Option<&Value>) -> Option<&str> {
    value.and_then(Value::as_str)
}

fn change_preview(tool: &str, input: &Input) -> Result<ConnectorApprovalPreview, ReadError> {
    let get = |field| {
        value_text(input.get(field))
            .ok_or_else(invalid)
            .map(str::to_owned)
    };
    match tool {
        JIRA_CREATE => {
            let kind = get("issueType")?;
            let description = value_text(input.get("description")).unwrap_or_default();
            Ok(ConnectorApprovalPreview::Page {
                title: get("summary")?,
                markdown: format!("Issue type: {kind}\n\n{description}"),
            })
        }
        CONFLUENCE_CREATE => Ok(ConnectorApprovalPreview::Page {
            title: get("title")?,
            markdown: get("body")?,
        }),
        JIRA_COMMENT | CONFLUENCE_COMMENT => Ok(ConnectorApprovalPreview::Comment {
            markdown: get("commentBody")?,
        }),
        _ => Err(invalid()),
    }
}

fn compare_page(
    change: &PreparedChange,
    current: &Value,
) -> Result<Vec<ConnectorChangePassage>, ReadError> {
    // Atlassian refuses an edit with an outdated token as well. Checking it here
    // keeps the person from approving one.
    if current.get("snapshot") != change.input.get("snapshotToken") {
        return Err(incomplete());
    }
    let html = value_text(current.get("html")).ok_or_else(incomplete)?;
    let page = blocks::Page::new(html).ok_or_else(incomplete)?;
    let edits = change
        .input
        .get("edits")
        .and_then(Value::as_array)
        .ok_or_else(incomplete)?;
    let mut touched: Vec<std::ops::Range<usize>> = Vec::new();
    edits
        .iter()
        .map(|edit| {
            let block = value_text(edit.get("localId"))
                .and_then(|id| page.block(id))
                .ok_or_else(incomplete)?;
            if touched
                .iter()
                .any(|other| block.start < other.end && other.start < block.end)
            {
                return Err(ReadError::invalid(
                    "Change each block once, and not together with a block inside it.",
                ));
            }
            touched.push(block.clone());
            let after = value_text(edit.get("value")).unwrap_or_default();
            let label = page.heading_above(block.start);
            let (before, after) = blocks::shown(&html[block], after);
            if before == after {
                return Err(ReadError::invalid("The block already reads that way."));
            }
            Ok(ConnectorChangePassage {
                label,
                before,
                after,
            })
        })
        .collect()
}

fn compare_issue(
    change: &PreparedChange,
    issue: &Value,
) -> Result<Vec<ConnectorChangePassage>, ReadError> {
    if let Some(status) = change.input.get("targetStatus") {
        let before = value_text(issue.get("status")).ok_or_else(incomplete)?;
        let after = value_text(status.get("name")).ok_or_else(invalid)?;
        if same_status(before, after) {
            return Err(ReadError::invalid("The issue already has that status."));
        }
        return Ok(vec![ConnectorChangePassage {
            label: Some("Status".into()),
            before: before.into(),
            after: after.into(),
        }]);
    }
    let fields = change
        .input
        .get("fields")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    fields
        .iter()
        .map(|field| {
            let name = value_text(field.get("id")).ok_or_else(invalid)?;
            let label = match name {
                "description" => {
                    // Markdown would silently drop what only HTML can hold.
                    if issue.get("contentFormat") == Some(&json!("html"))
                        && change.input.get("contentFormat") != Some(&json!("html"))
                    {
                        return Err(rich_description());
                    }
                    "Description"
                }
                "summary" => "Summary",
                _ => return Err(invalid()),
            };
            let before = match issue.get(name).ok_or_else(incomplete)? {
                Value::Null if name == "description" => "",
                Value::String(text) => text,
                _ => return Err(incomplete()),
            };
            Ok(ConnectorChangePassage {
                label: Some(label.into()),
                before: before.into(),
                after: value_text(field.get("value")).ok_or_else(invalid)?.into(),
            })
        })
        .collect()
}

/// Atlassian finds a status by its name in any case.
fn same_status(one: &str, other: &str) -> bool {
    one.to_lowercase() == other.to_lowercase()
}

/// The request Atlassian takes for a checked change.
fn wire_change(tool: &str, mut input: Input) -> Result<Input, ReadError> {
    match tool {
        JIRA_CREATE if input.contains_key("description") => {
            input.insert("contentFormat".into(), json!("markdown"));
        }
        JIRA_EDIT => {
            let Some(Value::Object(fields)) = input.remove("fields") else {
                return Err(invalid());
            };
            if fields.contains_key("description") {
                input
                    .entry("contentFormat")
                    .or_insert_with(|| json!("markdown"));
            } else {
                input.remove("contentFormat");
            }
            let fields: Vec<_> = fields
                .into_iter()
                .map(|(id, value)| json!({"id": id, "value": value}))
                .collect();
            input.insert("fields".into(), fields.into());
        }
        JIRA_STATUS => {
            let name = input.remove("status").ok_or_else(invalid)?;
            input.insert("targetStatus".into(), json!({"name": name}));
        }
        CONFLUENCE_CREATE => {
            let space = input.remove("spaceId").ok_or_else(invalid)?;
            let text = input.remove("body").ok_or_else(invalid)?;
            input.insert("parent".into(), json!({"spaceId": space}));
            input.insert("contentType".into(), json!("page"));
            input.insert("body".into(), json!({"format": "markdown", "value": text}));
        }
        CONFLUENCE_EDIT => {
            let Some(Value::Array(blocks)) = input.remove("blocks") else {
                return Err(invalid());
            };
            let edits: Vec<_> = blocks
                .iter()
                .map(|block| match value_text(block.get("html")) {
                    Some(html) if !html.trim().is_empty() => {
                        json!({"name": "replaceNode", "localId": block["id"], "value": html})
                    }
                    _ => json!({"name": "deleteNode", "localId": block["id"]}),
                })
                .collect();
            for (field, wire) in [("pageId", "contentId"), ("snapshot", "snapshotToken")] {
                let value = input.remove(field).ok_or_else(invalid)?;
                input.insert(wire.into(), value);
            }
            input.insert("edits".into(), edits.into());
        }
        CONFLUENCE_COMMENT => {
            let page = input.remove("pageId").ok_or_else(invalid)?;
            let text = input.remove("commentBody").ok_or_else(invalid)?;
            input.insert("contentId".into(), page);
            input.insert("commentType".into(), json!("footer"));
            input.insert("body".into(), json!({"format": "markdown", "value": text}));
        }
        _ => {}
    }
    Ok(input)
}

fn invalid() -> ReadError {
    ReadError::invalid(
        "Use the reviewed Atlassian fields, a selected site address and the item’s ID or Jira issue key.",
    )
}

fn incomplete() -> ReadError {
    ReadError {
        code: "atlassian_comparison_unavailable",
        why: "The current Jira or Confluence content does not match the proposed change.".into(),
        next: "Read the item again and prepare a fresh change.",
    }
}

fn rich_description() -> ReadError {
    ReadError {
        code: "atlassian_rich_description",
        why: "This description holds content that Markdown would drop, such as a panel. Nothing was sent."
            .into(),
        next: "Read the issue again and send its description as HTML, with contentFormat set to html.",
    }
}

fn unexpected() -> ReadError {
    ReadError {
        code: "atlassian_unexpected_reply",
        why: "Atlassian did not return the expected content.".into(),
        next: "Open the item in Atlassian to verify its current state.",
    }
}
