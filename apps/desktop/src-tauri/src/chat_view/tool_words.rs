use serde_json::Value;
use ticketd_core::ChatTool;

pub(super) struct ToolWords {
    pub name: String,
    pub label: String,
    pub answer: Option<String>,
}

pub(super) fn tool_words(tool: &ChatTool, harness: &str, state: &str) -> Option<ToolWords> {
    if (harness == "claude-code" && !tool.name.starts_with("mcp__"))
        || (harness == "codex" && !tool.name.contains('.'))
    {
        return None;
    }
    let saved = serde_json::from_str::<Value>(&tool.input).unwrap_or(Value::Null);
    let (native, args) = match harness {
        "claude-code" if tool.name.starts_with("mcp__") => (tool.name.as_str(), &saved),
        "codex" if saved["type"] == "mcpToolCall" => (tool.name.as_str(), &saved["arguments"]),
        "antigravity" => (saved["name"].as_str()?, &saved["rawInput"]),
        _ => return None,
    };
    let qualified = if harness == "codex" {
        native.split_once('.')
    } else {
        native
            .strip_prefix("mcp__")
            .and_then(|name| name.split_once("__"))
    }
    .filter(|(app, action)| identifier(app) && identifier(action));
    let (app, action) = qualified.unwrap_or((harness, native));
    let browser = ticketd_chat_host::browser_tool_action(native);
    if qualified.is_none() && browser.is_none() {
        return None;
    }
    let answer = tool.output.clone().or_else(|| {
        if harness != "codex" {
            return None;
        }
        let text = saved["result"]["content"]
            .as_array()?
            .iter()
            .filter_map(|item| item["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n\n");
        (!text.is_empty()).then_some(text)
    });
    let page = answer.as_deref().and_then(|output| {
        output.lines().find_map(|line| {
            line.trim_start_matches([' ', '-'])
                .strip_prefix("Page Title:")
                .and_then(|title| super::first_line_of(title.trim()))
        })
    });
    let arg = |keys: &[&str]| {
        keys.iter()
            .find_map(|key| args[*key].as_str().and_then(super::first_line_of))
    };
    let tense = |running, done, otherwise| match state {
        "running" => running,
        "done" => done,
        _ => otherwise,
    };
    let label = if let Some(action) = browser {
        match action {
            "browser_click" | "click" => {
                let verb = tense("Clicking", "Clicked", "Click");
                let element = arg(&["element", "label", "selector", "ref", "uid"]);
                element.map_or_else(
                    || format!("{verb} in the browser"),
                    |element| format!("{verb} {element}"),
                )
            }
            "browser_navigate" | "navigate_page" | "open_browser" => {
                let verb = tense("Opening", "Opened", "Open");
                let what = page.or_else(|| arg(&["url", "Url", "URL"]));
                what.map_or_else(|| format!("{verb} a page"), |what| format!("{verb} {what}"))
            }
            "browser_take_screenshot" | "take_screenshot" => {
                let verb = tense("Taking", "Took", "Take");
                format!(
                    "{verb} a screenshot of {}",
                    page.unwrap_or_else(|| "the browser".into())
                )
            }
            "browser_resize" | "resize_page" => {
                let verb = tense("Resizing", "Resized", "Resize");
                let size = args["width"].as_u64().zip(args["height"].as_u64());
                size.map_or_else(
                    || format!("{verb} the browser window"),
                    |(width, height)| format!("{verb} the browser window to {width} × {height}"),
                )
            }
            _ => format!(
                "{} the browser: {}",
                tense("Using", "Used", "Use"),
                readable(action.trim_start_matches("browser_"))
            ),
        }
    } else {
        let app = readable(app);
        let mut letters = app.chars();
        let first = letters.next()?;
        format!(
            "{} {}{}: {}",
            tense("Using", "Used", "Use"),
            first.to_uppercase(),
            letters.as_str(),
            readable(action)
        )
    };
    Some(ToolWords {
        name: native.to_owned(),
        label,
        answer,
    })
}

fn identifier(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

fn readable(name: &str) -> String {
    name.split(['_', '-'])
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use ticketd_core::{ChatOwner, ChatToolState};

    fn historical_tool(name: &str, input: &str, output: Option<&str>) -> ChatTool {
        ChatTool {
            id: "stored".into(),
            position: 1,
            turn_id: Some("turn".into()),
            owner: ChatOwner::Main,
            name: name.into(),
            input: input.into(),
            state: ChatToolState::Completed,
            output: output.map(str::to_owned),
            output_truncated: false,
            started_at: None,
        }
    }

    #[test]
    fn stored_browser_steps_keep_the_call_name_and_word_the_target_across_harnesses() {
        for (harness, name, input, exact_name) in [
            (
                "claude-code",
                "mcp__playwright__browser_click",
                r#"{"element":"Pay €98.00","ref":"e45","name":"mcp__figma__get_variables"}"#,
                "mcp__playwright__browser_click",
            ),
            (
                "codex",
                "playwright.browser_click",
                r#"{"type":"mcpToolCall","arguments":{"element":"Pay €98.00"},
                "result":{"content":[{"type":"text","text":"Payment accepted"}]}}"#,
                "playwright.browser_click",
            ),
            (
                "antigravity",
                "Click a button",
                r#"{"name":"mcp__playwright__browser_click","rawInput":{"element":"Pay €98.00"}}"#,
                "mcp__playwright__browser_click",
            ),
        ] {
            let output = (harness != "codex").then_some("Payment accepted");
            let tool = historical_tool(name, input, output);
            let live = tool_words(&tool, harness, "running").expect("live browser Step");
            assert_eq!(live.label, "Clicking Pay €98.00");
            let reopened = tool_words(&tool, harness, "done").expect("saved browser Step");
            assert_eq!(reopened.label, "Clicked Pay €98.00");
            assert_eq!(reopened.name, exact_name);
            assert_eq!(reopened.answer.as_deref(), Some("Payment accepted"));
        }
    }

    #[test]
    fn a_page_title_replaces_the_url_and_an_unknown_tool_names_its_app() {
        let url = "http://localhost:4000/invoices/1043";
        let mut page = historical_tool(
            "mcp__playwright__browser_navigate",
            &serde_json::json!({ "url": url }).to_string(),
            None,
        );
        assert_eq!(
            tool_words(&page, "claude-code", "running").map(|words| words.label),
            Some(format!("Opening {url}"))
        );
        page.output = Some("- Page Title: Invoice 1043\n\nPage snapshot".into());
        assert_eq!(
            tool_words(&page, "claude-code", "done")
                .map(|words| words.label)
                .as_deref(),
            Some("Opened Invoice 1043")
        );
        let figma = historical_tool(
            "figma.get_variables",
            r#"{"type":"mcpToolCall"}"#,
            Some("3 variables"),
        );
        assert_eq!(
            tool_words(&figma, "codex", "done")
                .map(|words| words.label)
                .as_deref(),
            Some("Used Figma: get variables")
        );
        let shell = historical_tool("build.cmd", r#"{"type":"commandExecution"}"#, None);
        assert!(tool_words(&shell, "codex", "done").is_none());
        let read = historical_tool("Read", r#"{"name":"mcp__figma__get_variables"}"#, None);
        assert!(tool_words(&read, "claude-code", "done").is_none());
    }
}
