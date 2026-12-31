//! Reviewed Jira and Confluence calls. All I/O and approvals belong to the broker.

mod projection;
#[cfg(test)]
mod tests;

use serde_json::{Value, json};
use ticketd_core::{
    connector_calls::{ConnectorApprovalPreview, ConnectorChangePassage},
    connector_setup::{ATLASSIAN_TOOLS, ConnectorId, PluginConnectorId, ToolKind, atlassian_tool},
};

use super::{
    Atlassian, RESOURCES, administrator_denied, grant_expired, site_binding, site_origin, sites,
};
use crate::reads::{
    ComparisonSource, Input, ItemName, PreparedChange, PreparedRead, ReadAnswer, ReadError,
    ReadTool, heading_above, named,
    remote::{RemoteConnector, SessionProbeError},
};

const JIRA_SEARCH: &str = "searchJiraIssuesUsingJql";
const JIRA_ISSUE: &str = "getJiraIssue";
const JIRA_COMMENTS: &str = "listJiraIssueComments";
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
const MAX_PASSAGES: usize = 32;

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
            CONFLUENCE_PAGE => (page()?, "a page".to_owned()),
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
                Ok::<_, ReadError>(ComparisonSource {
                    snapshot_fields: Vec::new(),
                    names_only: false,
                    tool: tool.into(),
                    input: Input::from_iter([
                        ("cloudId".into(), Value::String(site.clone())),
                        (key.into(), target),
                    ]),
                })
            })
            .transpose()?;
        if tool == CONFLUENCE_EDIT {
            let edits = input.remove("passages").ok_or_else(invalid)?;
            unique_passage_edits(&edits)?;
            input.insert("contentUpdates".into(), edits);
        }
        let preview = if comparison.is_none() {
            Some(change_preview(tool, &input)?)
        } else {
            None
        };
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
        if change.input.contains_key("contentUpdates") {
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
        if change.input.contains_key("contentUpdates") {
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
        approved: &[ConnectorChangePassage],
        result: Value,
    ) -> Result<ReadAnswer, ReadError> {
        projection::change(call, approved, result)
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
        JIRA_ISSUE | JIRA_COMMENTS => add(&mut fields, &["issueIdOrKey"]),
        CONFLUENCE_PAGE | CONFLUENCE_COMMENTS => add(&mut fields, &["pageId"]),
        JIRA_CREATE => {
            fields.insert("description".into(), text());
            add(&mut fields, &["projectKey", "issueTypeName", "summary"])
        }
        JIRA_EDIT => {
            let mut issue_fields = object(json!({"summary":text(),"description":text()}), &[]);
            issue_fields["minProperties"] = json!(1);
            fields.insert("fields".into(), issue_fields);
            let mut required = add(&mut fields, &["issueIdOrKey"]);
            required.push("fields");
            required
        }
        JIRA_STATUS => {
            fields.insert("transition".into(), object(json!({"id":text()}), &["id"]));
            let mut required = add(&mut fields, &["issueIdOrKey"]);
            required.push("transition");
            required
        }
        JIRA_COMMENT => add(&mut fields, &["issueIdOrKey", "commentBody"]),
        CONFLUENCE_CREATE => add(&mut fields, &["spaceId", "title", "body"]),
        CONFLUENCE_EDIT => {
            fields.insert("version".into(), json!({"type":"integer","minimum":1}));
            fields.insert(
                "passages".into(),
                json!({
                    "type":"array","minItems":1,"maxItems":MAX_PASSAGES,"items":object(
                        json!({"old":text(),"new":{"type":"string"}}), &["old","new"]
                    )
                }),
            );
            let mut required = add(&mut fields, &["pageId"]);
            required.extend(["version", "passages"]);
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

pub(super) fn supports(tool: &str, schema: &Value) -> bool {
    let visible = self::schema(tool);
    let Some(fields) = visible.get("properties").and_then(Value::as_object) else {
        return false;
    };
    let Some(properties) = schema.get("properties").and_then(Value::as_object) else {
        return false;
    };
    schema.get("type").and_then(Value::as_str) == Some("object")
        && fields.keys().all(|field| {
            let wire = if field == "passages" {
                "contentUpdates"
            } else {
                field
            };
            let expected = fields[field].get("type");
            properties.get(wire).and_then(|actual| actual.get("type")) == expected
        })
        && (tool != CONFLUENCE_EDIT
            || ["old", "new"].into_iter().all(|key| {
                properties["contentUpdates"]
                    .pointer(&format!("/items/properties/{key}/type"))
                    .and_then(Value::as_str)
                    == Some("string")
            }))
        && comparison_input_supported(tool, schema)
}

fn comparison_input_supported(tool: &str, schema: &Value) -> bool {
    let (key, target) = match tool {
        JIRA_ISSUE => ("issueIdOrKey", "TEAM-12"),
        CONFLUENCE_PAGE => ("pageId", "718"),
        _ => return true,
    };
    let input = Input::from_iter([
        ("cloudId".into(), json!("https://sample.atlassian.net")),
        (key.into(), json!(target)),
    ]);
    Atlassian.prepare_read(tool, input).is_ok_and(|prepared| {
        jsonschema::validator_for(schema)
            .is_ok_and(|validator| validator.is_valid(&Value::Object(prepared.input)))
    })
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
            let kind = get("issueTypeName")?;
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

fn unique_passage_edits(edits: &Value) -> Result<(), ReadError> {
    let edits = edits.as_array().ok_or_else(invalid)?;
    let mut anchors = std::collections::HashSet::new();
    for edit in edits {
        let old = value_text(edit.get("old")).ok_or_else(invalid)?;
        let new = value_text(edit.get("new")).ok_or_else(invalid)?;
        if old.trim().is_empty() || old == new || !anchors.insert(old) {
            return Err(invalid());
        }
    }
    Ok(())
}

fn compare_page(
    change: &PreparedChange,
    current: &Value,
) -> Result<Vec<ConnectorChangePassage>, ReadError> {
    if current.get("version") != change.input.get("version") {
        return Err(incomplete());
    }
    let markdown = value_text(current.get("markdown")).ok_or_else(incomplete)?;
    let edits = change
        .input
        .get("contentUpdates")
        .and_then(Value::as_array)
        .ok_or_else(incomplete)?;
    let mut touched = Vec::new();
    edits
        .iter()
        .map(|edit| {
            let old = value_text(edit.get("old")).ok_or_else(incomplete)?;
            let new = value_text(edit.get("new")).ok_or_else(incomplete)?;
            let start = markdown.find(old).ok_or_else(incomplete)?;
            let end = start + old.len();
            // An overlapping second match still makes this anchor ambiguous.
            let next = start + old.chars().next().ok_or_else(incomplete)?.len_utf8();
            if markdown[next..].contains(old)
                || touched.iter().any(|(from, to)| start < *to && *from < end)
            {
                return Err(incomplete());
            }
            touched.push((start, end));
            Ok(ConnectorChangePassage {
                label: heading_above(markdown, start),
                before: old.into(),
                after: new.into(),
            })
        })
        .collect()
}

fn compare_issue(
    change: &PreparedChange,
    issue: &Value,
) -> Result<Vec<ConnectorChangePassage>, ReadError> {
    if let Some(fields) = change.input.get("fields").and_then(Value::as_object) {
        return fields
            .iter()
            .map(|(field, proposed)| {
                let old = issue.get(field).ok_or_else(incomplete)?;
                let display = |value: &Value| -> Result<String, ReadError> {
                    match value {
                        Value::Null if field == "description" => Ok(String::new()),
                        Value::String(text) => Ok(text.clone()),
                        _ => Err(incomplete()),
                    }
                };
                Ok(ConnectorChangePassage {
                    label: Some(
                        if field == "description" {
                            "Description"
                        } else {
                            "Summary"
                        }
                        .into(),
                    ),
                    before: display(old)?,
                    after: display(proposed)?,
                })
            })
            .collect();
    }
    let after = change
        .input
        .get("transition")
        .and_then(|value| value_text(value.get("id")))
        .filter(|id| numeric_id(id))
        .ok_or_else(invalid)?;
    let current = issue
        .get("status")
        .ok_or_else(incomplete)?
        .as_str()
        .ok_or_else(incomplete)?;
    // A transition ID alone does not identify its resulting status. Require the
    // issue snapshot to establish the exact available transition and new value.
    let label = issue
        .get("transitions")
        .and_then(|transitions| value_text(transitions.get(after)))
        .ok_or_else(incomplete)?;
    Ok(vec![ConnectorChangePassage {
        label: Some("Status".into()),
        before: current.into(),
        after: label.into(),
    }])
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

fn unexpected() -> ReadError {
    ReadError {
        code: "atlassian_unexpected_reply",
        why: "Atlassian did not return the expected content.".into(),
        next: "Open the item in Atlassian to verify its current state.",
    }
}
