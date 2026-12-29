use super::*;
use crate::atlassian::mcp_payload;

pub(super) fn read(call: &PreparedRead, result: Value) -> Result<ReadAnswer, ReadError> {
    let payload = mcp_payload(&result).ok_or_else(unexpected)?;
    let site = value_text(call.input.get("cloudId")).ok_or_else(unexpected)?;
    let (value, target) = match call.tool.as_ref() {
        JIRA_SEARCH => (
            search(&payload, "issues", |item| jira_summary(site, item))?,
            None,
        ),
        CONFLUENCE_SEARCH => (
            search(&payload, "results", |item| confluence_summary(site, item))?,
            None,
        ),
        JIRA_ISSUE => {
            let key = required_issue(&call.input)?;
            let issue = jira_issue(&payload, key)?;
            let target = value_text(issue.get("summary")).map(str::to_owned);
            (issue, target)
        }
        CONFLUENCE_PAGE => {
            let page = page(&payload, required_id(&call.input, "pageId")?)?;
            let target = value_text(page.get("title")).map(str::to_owned);
            (page, target)
        }
        JIRA_COMMENTS => (
            comments(&payload, "comments", |item| {
                jira_comment(item, &call.target)
            })?,
            None,
        ),
        CONFLUENCE_COMMENTS => (
            comments(&payload, "results", |item| {
                confluence_comment(item, &call.target)
            })?,
            None,
        ),
        _ => return Err(unexpected()),
    };
    let link = match call.tool.as_ref() {
        JIRA_SEARCH | CONFLUENCE_SEARCH => None,
        _ => Some(call.target.clone()),
    };
    Ok(ReadAnswer {
        text: serde_json::to_string_pretty(&value).map_err(|_| unexpected())?,
        link,
        target,
    })
}

pub(super) fn change(
    call: &PreparedChange,
    approved: &[ConnectorChangePassage],
    result: Value,
) -> Result<ReadAnswer, ReadError> {
    let payload = mcp_payload(&result).ok_or_else(unexpected)?;
    let site = value_text(call.input.get("cloudId")).ok_or_else(unexpected)?;
    if crate::reads::remote::mcp::contradictory_change(&payload) {
        return Err(unexpected());
    }
    let (value, link) = if let Some(edits) =
        call.input.get("contentUpdates").and_then(Value::as_array)
    {
        let id = required_id(&call.input, "pageId")?;
        let next_version = call
            .input
            .get("version")
            .and_then(Value::as_u64)
            .and_then(|version| version.checked_add(1))
            .ok_or_else(unexpected)?;
        if payload.pointer("/version/number").and_then(Value::as_u64) != Some(next_version)
            || payload.get("appliedPassages").and_then(Value::as_u64) != Some(edits.len() as u64)
            || value_text(payload.get("id")) != Some(id)
        {
            return Err(unexpected());
        }
        (
            json!({"id":id,"version":next_version,"passagesChanged":edits.len()}),
            call.target.clone(),
        )
    } else if let Some(fields) = call.input.get("fields").and_then(Value::as_object) {
        let key = required_issue(&call.input)?;
        let result = jira_issue(&payload, key)?;
        if fields
            .iter()
            .any(|(field, value)| result.get(field) != Some(value))
        {
            return Err(unexpected());
        }
        (result, call.target.clone())
    } else if let Some(status) = call.input.get("transition") {
        let key = required_issue(&call.input)?;
        let result = jira_issue(&payload, key)?;
        let [passage] = approved else {
            return Err(unexpected());
        };
        if payload.get("transition") != Some(status)
            || value_text(result.get("status")) != Some(&passage.after)
        {
            return Err(unexpected());
        }
        (result, call.target.clone())
    } else if call.input.contains_key("commentBody") {
        let result = if let Some(page) = call.input.get("pageId") {
            require_matching_value(&payload, "/pageId", page)?;
            confluence_comment(&payload, &call.target)?
        } else {
            let issue = call.input.get("issueIdOrKey").ok_or_else(unexpected)?;
            require_matching_value(&payload, "/issueKey", issue)?;
            jira_comment(&payload, &call.target)?
        };
        if value_text(result.get("body")) != value_text(call.input.get("commentBody")) {
            return Err(unexpected());
        }
        let link = value_text(result.get("url"))
            .ok_or_else(unexpected)?
            .to_owned();
        (result, link)
    } else if call.input.contains_key("summary") {
        let key = text_at(&payload, "/key")?;
        if !issue_key(key)
            || key.split_once('-').map(|(project, _)| project)
                != Some(required_project(&call.input)?)
        {
            return Err(unexpected());
        }
        for (field, path) in [
            ("summary", "/fields/summary"),
            ("description", "/fields/description"),
            ("issueTypeName", "/fields/issuetype/name"),
        ] {
            if let Some(expected) = call.input.get(field) {
                require_matching_value(&payload, path, expected)?;
            }
        }
        (json!({"key":key}), issue_link(site, key))
    } else {
        let id = text_at(&payload, "/id")?;
        if !numeric_id(id)
            || value_text(payload.get("spaceId")) != Some(required_id(&call.input, "spaceId")?)
        {
            return Err(unexpected());
        }
        if let Some(expected) = call.input.get("title") {
            require_matching_value(&payload, "/title", expected)?;
        }
        if let Some(expected) = call.input.get("body") {
            require_matching_value(&payload, "/body/markdown/value", expected)?;
        }
        (json!({"id":id}), page_link(site, id))
    };
    Ok(ReadAnswer {
        text: serde_json::to_string_pretty(&value).map_err(|_| unexpected())?,
        link: Some(link),
        target: None,
    })
}

fn require_matching_value(payload: &Value, path: &str, expected: &Value) -> Result<(), ReadError> {
    if payload
        .pointer(path)
        .is_some_and(|actual| actual != expected)
    {
        return Err(unexpected());
    }
    Ok(())
}

fn jira_issue(source: &Value, issue: &str) -> Result<Value, ReadError> {
    if value_text(source.get("key")) != Some(issue) {
        return Err(unexpected());
    }
    let summary = text_at(source, "/fields/summary")?;
    let status = text_at(source, "/fields/status/name")?;
    let mut projected = json!({"key":issue,"summary":summary,"status":status});
    if let Some(description) = source.pointer("/fields/description") {
        if !description.is_string() && !description.is_null() {
            return Err(unexpected());
        }
        projected["description"] = description.clone();
    }
    if let Some(transitions) = source.get("transitions") {
        let transitions = transitions.as_array().ok_or_else(unexpected)?;
        let mut choices = Input::new();
        for transition in transitions {
            let id = text_at(transition, "/id")?;
            let next = text_at(transition, "/to/name")?;
            if !numeric_id(id) || choices.insert(id.into(), json!(next)).is_some() {
                return Err(unexpected());
            }
        }
        projected["transitions"] = Value::Object(choices);
    }
    Ok(projected)
}

fn page(source: &Value, id: &str) -> Result<Value, ReadError> {
    if value_text(source.get("id")) != Some(id) {
        return Err(unexpected());
    }
    let markdown = text_at(source, "/body/markdown/value")?;
    let title = text_at(source, "/title")?;
    let version = source
        .pointer("/version/number")
        .and_then(Value::as_u64)
        .filter(|version| *version > 0)
        .ok_or_else(unexpected)?;
    Ok(json!({"id":id,"title":title,"markdown":markdown,"version":version}))
}

fn jira_summary(site: &str, item: &Value) -> Result<Value, ReadError> {
    let key = text_at(item, "/key")?;
    if !issue_key(key) {
        return Err(unexpected());
    }
    Ok(json!({"key":key, "summary":text_at(item, "/fields/summary")?,"url":issue_link(site,key)}))
}

fn confluence_summary(site: &str, item: &Value) -> Result<Value, ReadError> {
    if text_at(item, "/content/type")? != "page" {
        return Err(unexpected());
    }
    let id = text_at(item, "/content/id")?;
    if !numeric_id(id) {
        return Err(unexpected());
    }
    Ok(json!({"id":id, "title":text_at(item, "/title")?, "url":page_link(site,id)}))
}

fn jira_comment(item: &Value, issue: &str) -> Result<Value, ReadError> {
    let id = comment_id(item)?;
    Ok(
        json!({"id":id,"body":text_at(item, "/body")?,"url":format!("{issue}?focusedCommentId={id}")}),
    )
}

fn confluence_comment(item: &Value, page: &str) -> Result<Value, ReadError> {
    let id = comment_id(item)?;
    Ok(
        json!({"id":id,"body":text_at(item, "/body/markdown/value")?,"url":format!("{page}&focusedCommentId={id}")}),
    )
}

fn comment_id(item: &Value) -> Result<&str, ReadError> {
    let id = text_at(item, "/id")?;
    numeric_id(id).then_some(id).ok_or_else(unexpected)
}

fn search(
    payload: &Value,
    field: &str,
    project: impl FnMut(&Value) -> Result<Value, ReadError>,
) -> Result<Value, ReadError> {
    let rows = project_rows(payload, field, project)?;
    Ok(json!({
        "results": rows,
        "nextPageToken": value_text(payload.get("nextPageToken")),
        "hasMore": payload.pointer("/_links/next").is_some()
            || payload.get("isLast").and_then(Value::as_bool) == Some(false)
    }))
}

fn comments(
    payload: &Value,
    field: &str,
    project: impl FnMut(&Value) -> Result<Value, ReadError>,
) -> Result<Value, ReadError> {
    let rows = project_rows(payload, field, project)?;
    let result_end = payload
        .get("startAt")
        .and_then(Value::as_u64)
        .unwrap_or(0)
        .saturating_add(rows.len() as u64);
    Ok(json!({
        "comments": rows,
        "hasMore": payload.pointer("/_links/next").is_some()
            || payload.get("total").and_then(Value::as_u64).is_some_and(|total| total > result_end)
    }))
}

fn project_rows(
    payload: &Value,
    field: &str,
    project: impl FnMut(&Value) -> Result<Value, ReadError>,
) -> Result<Vec<Value>, ReadError> {
    payload
        .get(field)
        .and_then(Value::as_array)
        .ok_or_else(unexpected)?
        .iter()
        .map(project)
        .collect()
}

fn text_at<'a>(value: &'a Value, pointer: &str) -> Result<&'a str, ReadError> {
    value_text(value.pointer(pointer)).ok_or_else(unexpected)
}
