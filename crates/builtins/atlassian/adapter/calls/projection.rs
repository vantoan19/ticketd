use super::super::reply_data;
use super::*;

pub(super) fn read(call: &PreparedRead, result: Value) -> Result<ReadAnswer, ReadError> {
    let payload = reply_data(&result).ok_or_else(unexpected)?;
    let site = value_text(call.input.get("cloudId")).ok_or_else(unexpected)?;
    let (value, target) = match call.tool.as_ref() {
        JIRA_SEARCH => (
            search(&payload, "issues", |item| jira_summary(site, item))?,
            None,
        ),
        CONFLUENCE_SEARCH => {
            // Other results, such as attachments, have no page to read.
            let mut payload = payload;
            if let Some(Value::Array(items)) = payload.get_mut("results") {
                items.retain(|item| {
                    matches!(
                        value_text(item.get("type")),
                        Some("page" | "live_doc" | "blogpost")
                    )
                });
            }
            let pages = search(&payload, "results", |item| confluence_summary(site, item))?;
            (pages, None)
        }
        JIRA_ISSUE => {
            let key = required_issue(&call.input)?;
            let issue = jira_issue(&payload, key)?;
            (issue, None)
        }
        CONFLUENCE_PAGE => {
            let page = page(&payload, call)?;
            let target = value_text(page.get("title")).map(named);
            (page, target)
        }
        JIRA_COMMENTS => (
            comments(&payload, "comments", |item| {
                jira_comment(text_at(item, "/id")?, item, &call.place)
            })?,
            None,
        ),
        JIRA_STATUSES => {
            let rows = project_rows(&payload, "transitions", |item| {
                text_at(item, "/to/name").map(Value::from)
            })?;
            (json!({"statuses": rows}), None)
        }
        CONFLUENCE_COMMENTS => (
            comments(&payload, "comments", |item| {
                let mut comment = page_comment(item, call.input.get("pageId"), &call.place)?;
                comment["body"] = json!(text_at(item, "/body/value")?);
                Ok(comment)
            })?,
            None,
        ),
        _ => return Err(unexpected()),
    };
    let link = match call.tool.as_ref() {
        JIRA_SEARCH | CONFLUENCE_SEARCH => None,
        _ => Some(call.place.clone()),
    };
    Ok(ReadAnswer {
        text: serde_json::to_string_pretty(&value).map_err(|_| unexpected())?,
        link,
        target,
    })
}

pub(super) fn change(call: &PreparedChange, result: Value) -> Result<ReadAnswer, ReadError> {
    let payload = reply_data(&result).ok_or_else(unexpected)?;
    let site = value_text(call.input.get("cloudId")).ok_or_else(unexpected)?;
    let (value, link) = if let Some(edits) = call.input.get("edits").and_then(Value::as_array) {
        let id = required_id(&call.input, "contentId")?;
        if text_at(&payload, "/content/id")? != id || !published(&payload) {
            return Err(unexpected());
        }
        let snapshot = text_at(&payload, "/snapshot/token")?;
        (
            json!({"id":id,"snapshot":snapshot,"blocksChanged":edits.len()}),
            call.place.clone(),
        )
    } else if let Some(fields) = call.input.get("fields").and_then(Value::as_array) {
        let result = jira_issue(&payload, required_issue(&call.input)?)?;
        // Jira rewrites Markdown its own way, so only the summary can match exactly.
        if fields.iter().any(|field| {
            field.get("id") == Some(&json!("summary"))
                && field.get("value") != result.get("summary")
        }) {
            return Err(unexpected());
        }
        (result, call.place.clone())
    } else if let Some(target) = call.input.get("targetStatus") {
        let status = text_at(&payload, "/statusName")?;
        if !value_text(target.get("name")).is_some_and(|name| same_status(name, status)) {
            return Err(unexpected());
        }
        (
            json!({"key": required_issue(&call.input)?, "status": status}),
            call.place.clone(),
        )
    } else if call.input.contains_key("commentBody") {
        // Jira names the new comment, but gives its issue only in a sentence.
        let comment = jira_comment(text_at(&payload, "/commentId")?, &payload, &call.place)?;
        let link = text_at(&comment, "/url")?.to_owned();
        (comment, link)
    } else if call.input.contains_key("commentType") {
        let comment = payload.get("comment").ok_or_else(unexpected)?;
        let comment = page_comment(comment, call.input.get("contentId"), &call.place)?;
        let link = text_at(&comment, "/url")?.to_owned();
        (comment, link)
    } else if call.input.contains_key("summary") {
        let key = text_at(&payload, "/key")?;
        if !issue_key(key)
            || key.split_once('-').map(|(project, _)| project)
                != Some(required_project(&call.input)?)
        {
            return Err(unexpected());
        }
        (json!({"key":key}), issue_link(site, key))
    } else {
        let id = text_at(&payload, "/content/id")?;
        let title = text_at(&payload, "/content/title")?;
        let wanted = value_text(call.input.get("title")).ok_or_else(unexpected)?;
        // Confluence numbers a page whose title is taken, such as "Plan (2)".
        let numbered = title
            .strip_prefix(wanted)
            .and_then(|rest| rest.strip_prefix(" (")?.strip_suffix(')'))
            .is_some_and(numeric_id);
        if !numeric_id(id)
            || payload.pointer("/content/spaceId") != call.input["parent"].get("spaceId")
            || !(title == wanted || numbered)
            || !published(&payload)
        {
            return Err(unexpected());
        }
        (json!({"id":id,"title":title}), page_link(site, id))
    };
    Ok(ReadAnswer {
        text: serde_json::to_string_pretty(&value).map_err(|_| unexpected())?,
        link: Some(link),
        target: None,
    })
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
        if source.get("appliedContentFormat") == Some(&json!("html")) {
            projected["contentFormat"] = json!("html");
        }
    }
    Ok(projected)
}

/// A page change saved as a draft is not the change a person approved.
/// A live doc is never published, so its status always says draft.
fn published(payload: &Value) -> bool {
    payload.pointer("/content/type") == Some(&json!("live_doc"))
        || payload
            .pointer("/content/status")
            .is_none_or(|status| status == "current")
}

fn page(source: &Value, call: &PreparedRead) -> Result<Value, ReadError> {
    let id = required_id(&call.input, "pageId")?;
    let format = value_text(call.input.get("format")).ok_or_else(unexpected)?;
    if value_text(source.get("id")) != Some(id) || text_at(source, "/body/format")? != format {
        return Err(unexpected());
    }
    let mut page = json!({
        "id": id,
        "title": text_at(source, "/title")?,
        "spaceId": text_at(source, "/spaceId")?,
    });
    page[format] = json!(text_at(source, "/body/value")?);
    if format == "html" {
        page["snapshot"] = json!(text_at(source, "/snapshotToken")?);
    }
    Ok(page)
}

fn jira_summary(site: &str, item: &Value) -> Result<Value, ReadError> {
    let key = text_at(item, "/key")?;
    if !issue_key(key) {
        return Err(unexpected());
    }
    Ok(json!({"key":key, "summary":text_at(item, "/fields/summary")?,"url":issue_link(site,key)}))
}

fn confluence_summary(site: &str, item: &Value) -> Result<Value, ReadError> {
    let id = text_at(item, "/id")?;
    if !numeric_id(id) {
        return Err(unexpected());
    }
    Ok(json!({"id":id, "title":text_at(item, "/title")?, "url":page_link(site,id)}))
}

fn jira_comment(id: &str, item: &Value, issue: &str) -> Result<Value, ReadError> {
    if !numeric_id(id) {
        return Err(unexpected());
    }
    Ok(
        json!({"id":id,"body":text_at(item, "/body")?,"url":format!("{issue}?focusedCommentId={id}")}),
    )
}

/// A comment that says it belongs to this page.
fn page_comment(item: &Value, page: Option<&Value>, place: &str) -> Result<Value, ReadError> {
    let id = text_at(item, "/id")?;
    if !numeric_id(id) || item.get("parentContentId") != page {
        return Err(unexpected());
    }
    Ok(json!({"id":id,"url":format!("{place}&focusedCommentId={id}")}))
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
        "hasMore": payload.get("hasMore").and_then(Value::as_bool) == Some(true)
            || payload.get("isLast").and_then(Value::as_bool) == Some(false)
    }))
}

fn comments(
    payload: &Value,
    field: &str,
    project: impl FnMut(&Value) -> Result<Value, ReadError>,
) -> Result<Value, ReadError> {
    let rows = project_rows(payload, field, project)?;
    Ok(json!({
        "comments": rows,
        "hasMore": payload.get("nextCursor").is_some_and(|cursor| !cursor.is_null())
            || payload.get("isLast").and_then(Value::as_bool) == Some(false)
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
