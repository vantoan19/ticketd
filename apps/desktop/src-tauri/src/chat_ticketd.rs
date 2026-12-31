//! A ticketd CLI call as the sentence a person would say for it ("Set T-MP4 to In
//! progress"), for the step row and the approval card. Only calls whose meaning is
//! plain from their words are told; any other call says "run `ticketd …`" with its
//! words as they are, and the exact command is always one click away.
use std::collections::HashMap;

use serde::{Deserialize, Serialize};

#[cfg_attr(test, derive(ts_rs::TS))]
/// One ticketd call: a verb the view puts in the step's tense, and what follows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Call {
    /// `read`, `list`, `search`, `create`, `change`, `set`, `post`, `add`, `move`,
    /// `restore`, `tag`, `untag`, or `run` for a call whose meaning is not plain.
    pub verb: &'static str,
    pub words: Vec<Word>,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub connector: Option<String>,
    /// Tool identity saved by the broker for a connector change.
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub connector_tool: Option<String>,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recovery: Option<ConnectorRecovery>,
    /// The service's own limit, and when it ends if the service said so.
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<ticketd_core::connector_calls::CallLimit>,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub receipt: Option<ConnectorChangeReceiptView>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConnectorChangeReceiptView {
    summary: ticketd_core::connector_calls::ConnectorCallSummary,
    approved_input: Option<crate::chat_view::ConnectorApprovalView>,
    allowed_at: Option<String>,
}

impl From<ticketd_core::connector_calls::ConnectorChangeReceipt> for ConnectorChangeReceiptView {
    fn from(receipt: ticketd_core::connector_calls::ConnectorChangeReceipt) -> Self {
        Self {
            summary: receipt.summary,
            approved_input: receipt.approved_input.map(Into::into),
            allowed_at: receipt.allowed_at,
        }
    }
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectorRecovery {
    Connect,
    SignInAgain,
}

#[cfg_attr(test, derive(ts_rs::TS))]
/// A word of a call's sentence. A `code` word is a reference or a name in mono; a
/// `record` word names a Project, Document or Plan by id, which the view shows by its
/// title when it knows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Word {
    pub text: String,
    pub code: bool,
    pub record: Option<&'static str>,
}

fn text(words: &str) -> Word {
    Word {
        text: words.to_owned(),
        code: false,
        record: None,
    }
}

fn code(words: &str) -> Word {
    Word {
        text: words.to_owned(),
        code: true,
        record: None,
    }
}

fn quoted(words: &str) -> Word {
    text(&format!("“{words}”"))
}

fn record(kind: &'static str, id: &str) -> Word {
    Word {
        text: id.to_owned(),
        code: false,
        record: Some(kind),
    }
}

/// The value given to `--name`, as `--name value` or `--name=value`.
fn flag<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    let prefix = format!("{name}=");
    args.iter().enumerate().find_map(|(at, arg)| {
        if arg == name {
            args.get(at + 1).map(String::as_str)
        } else {
            arg.strip_prefix(&prefix)
        }
    })
}

fn call(verb: &'static str, words: Vec<Word>) -> Option<Call> {
    Some(Call {
        verb,
        words,
        connector: None,
        connector_tool: None,
        recovery: None,
        limit: None,
        receipt: None,
    })
}

/// This label comes from the broker's local record, independently of shell output.
pub fn connector_call(step: ticketd_core::connector_calls::CallStep, change: bool) -> Call {
    let name = match step.connector.as_str() {
        ticketd_core::connector_calls::DEVELOPMENT_CONNECTOR => "Development",
        "linear" => "Linear",
        "github" => "GitHub",
        "notion" => "Notion",
        "atlassian" => "Jira and Confluence",
        other => other,
    };
    let target = || text(&step.target);
    let within = |mut subject: Vec<Word>| {
        subject.extend([text("in"), text(name)]);
        subject
    };
    let (verb, words) = match step.tool.as_str() {
        // A plugin's tool can do anything, so only its name is told.
        tool if step.connector.starts_with("plugin:") => {
            ("run", within(vec![text(&tool.replace('_', " "))]))
        }
        "notion-create-pages"
        | "create_issue"
        | "CreateIssue"
        | "createJiraIssue"
        | "createConfluenceContent" => ("create", within(vec![target()])),
        "notion-create-comment"
        | "create_comment"
        | "PostComment"
        | "addOrEditJiraIssueComment"
        | "createConfluenceComment" => ("comment", within(vec![text("on"), target()])),
        "notion-search" | "search_notes" | "search_issues" if step.target.starts_with('“') => {
            ("search", vec![text(name), text("for"), target()])
        }
        "search_notes"
        | "list_issues"
        | "ListIssues"
        | "search_issues"
        | "searchJiraIssuesUsingJql"
        | "searchConfluence" => ("search", within(vec![target()])),
        _ if change => ("change", within(vec![target()])),
        _ => ("read", within(vec![target()])),
    };
    Call {
        verb,
        words,
        connector: Some(step.connector),
        connector_tool: change.then_some(step.tool),
        receipt: None,
        limit: step.limit,
        recovery: step.recovery.map(|recovery| match recovery {
            ticketd_core::connector_calls::ReadRecovery::Connect => ConnectorRecovery::Connect,
            ticketd_core::connector_calls::ReadRecovery::SignInAgain => {
                ConnectorRecovery::SignInAgain
            }
        }),
    }
}

/// The terminal ID in `ticketd terminal read [--offset N] [--limit N] <ID>`.
fn terminal_read_id(rest: &[String]) -> Option<&str> {
    let mut index = 0;
    while let Some(arg) = rest.get(index) {
        if arg == "--offset" || arg == "--limit" {
            index += 2;
            continue;
        }
        if arg.starts_with("--offset=") || arg.starts_with("--limit=") {
            index += 1;
            continue;
        }
        if arg == "--" {
            return rest.get(index + 1).map(String::as_str);
        }
        if !arg.starts_with('-') {
            return Some(arg.as_str());
        }
        return None;
    }
    None
}

#[derive(Deserialize)]
struct TerminalReadTitleHint {
    terminal_id: String,
    title: String,
}

/// Extracts `(terminal_id -> title)` hints from `ticketd terminal read` JSON output so a
/// completed Step reads ``Read the terminal `npm run dev` `` instead of a raw UUID.
fn terminal_titles_from_output(output: Option<&str>) -> HashMap<String, String> {
    fn record_hint(titles: &mut HashMap<String, String>, candidate: &str) {
        if let Ok(hint) = serde_json::from_str::<TerminalReadTitleHint>(candidate) {
            let title = hint.title.trim();
            if !hint.terminal_id.is_empty() && !title.is_empty() {
                titles.insert(hint.terminal_id, title.to_owned());
            }
        }
    }

    let mut titles = HashMap::new();
    let Some(raw) = output else {
        return titles;
    };
    let trimmed = raw.trim();
    if trimmed.starts_with('{') {
        record_hint(&mut titles, trimmed);
    }
    if titles.is_empty() {
        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with('{') && trimmed.ends_with('}') {
                record_hint(&mut titles, trimmed);
            }
        }
    }
    titles
}

/// The sentence for one call's arguments, or `None` when its meaning is not plain.
fn one(args: &[String], terminal_titles: &HashMap<String, String>) -> Option<Call> {
    // Positional words come before the first flag.
    let lead: Vec<&str> = args
        .iter()
        .take_while(|arg| !arg.starts_with('-'))
        .map(String::as_str)
        .collect();
    let rest = &args[lead.len()..];
    // A call aimed at a Plan itself reads as a sentence about that Plan.
    if let Some(id) = flag(rest, "--plan").filter(|id| !id.is_empty()) {
        let plan = match lead.as_slice() {
            ["activity", "add"] => Some(("post", "a Plan update on")),
            ["activity", "list"] => Some(("read", "the updates on Plan")),
            ["evidence", "add"] => Some(("add", "evidence to Plan")),
            ["evidence", "list"] => Some(("read", "the evidence on Plan")),
            ["attachment", "add" | "link", _] => Some(("add", "a file to Plan")),
            _ => None,
        };
        if let Some((verb, sentence)) = plan {
            return call(verb, vec![text(sentence), record("plan", id)]);
        }
    }
    match lead.as_slice() {
        ["show", reference] => call("read", vec![code(reference)]),
        ["context", reference] => call("read", vec![text("the context of"), code(reference)]),
        ["history", reference] => call("read", vec![text("the history of"), code(reference)]),
        ["backlinks", reference] => call("read", vec![text("what links to"), code(reference)]),
        ["list"] => {
            let mut words = vec![text("tickets")];
            if let Some(project) = flag(rest, "--project") {
                words.extend([text("in Project"), record("project", project)]);
            }
            call("list", words)
        }
        ["search", query] => call("search", vec![text("tickets for"), quoted(query)]),
        ["create", title] => call("create", vec![text("the ticket"), quoted(title)]),
        ["change", reference] => {
            let status = flag(rest, "--status");
            // `--agent` names who made the change; it changes nothing itself.
            let more = rest.iter().any(|arg| {
                arg.starts_with("--")
                    && !["--status", "--agent"]
                        .iter()
                        .any(|known| arg == known || arg.starts_with(&format!("{known}=")))
            });
            match (status, more) {
                (Some(status), false) => {
                    call("set", vec![code(reference), text(&format!("to {status}"))])
                }
                (Some(status), true) => call(
                    "change",
                    vec![code(reference), text(&format!("and set it to {status}"))],
                ),
                (None, _) => call("change", vec![code(reference)]),
            }
        }
        ["trash", reference] => call("move", vec![code(reference), text("to Trash")]),
        ["restore", reference] => call("restore", vec![code(reference)]),
        ["add-tag", reference, tag] => call("tag", vec![code(reference), quoted(tag)]),
        ["remove-tag", reference, tag] => {
            call("untag", vec![code(reference), text("from"), quoted(tag)])
        }
        ["activity", "add", reference] => call("post", vec![text("an update on"), code(reference)]),
        ["activity", "list", reference] => {
            call("read", vec![text("the updates on"), code(reference)])
        }
        ["evidence", "add", reference] => call("add", vec![text("evidence to"), code(reference)]),
        ["evidence", "list", reference] => {
            call("read", vec![text("the evidence on"), code(reference)])
        }
        ["project", "show", id] => call("read", vec![text("Project"), record("project", id)]),
        ["project", "list"] => call("list", vec![text("Projects")]),
        ["document", "show" | "read" | "open", id] => {
            call("read", vec![text("Document"), record("document", id)])
        }
        ["document", "create"] => match flag(rest, "--title") {
            Some(title) => call("create", vec![text("the Document"), quoted(title)]),
            None => call("create", vec![text("a Document")]),
        },
        ["document", "change", id] => {
            call("change", vec![text("Document"), record("document", id)])
        }
        ["document", "search", query] => call("search", vec![text("Documents for"), quoted(query)]),
        ["document", "recent"] => call("list", vec![text("recent Documents")]),
        ["plan", "show" | "context", id] => call("read", vec![text("Plan"), record("plan", id)]),
        ["plan", "list"] => call("list", vec![text("Plans")]),
        ["skills", "get"] => call("read", vec![text("the ticketd guide")]),
        ["skills", "get", name] => {
            call("read", vec![text("the ticketd"), code(name), text("guide")])
        }
        ["skills", "list"] => call("list", vec![text("ticketd guides")]),
        ["terminal", "list"] => call("list", vec![text("terminals")]),
        ["terminal", "read", id] => {
            let label = terminal_titles.get(*id).map(String::as_str).unwrap_or(id);
            call("read", vec![text("the terminal"), code(label)])
        }
        ["terminal", "read"] => {
            let id = terminal_read_id(rest)?;
            let label = terminal_titles.get(id).map(String::as_str).unwrap_or(id);
            call("read", vec![text("the terminal"), code(label)])
        }
        _ => None,
    }
}

/// `--help` on any call reads its help, which changes nothing.
fn help(args: &[String]) -> Option<Call> {
    if !args.iter().any(|arg| arg == "--help" || arg == "-h") {
        return None;
    }
    let lead: Vec<String> = args
        .iter()
        .take_while(|arg| !arg.starts_with('-'))
        .cloned()
        .collect();
    if lead.is_empty() {
        return call("read", vec![text("the ticketd help")]);
    }
    call(
        "read",
        vec![
            text("the help for"),
            code(&ticketd_chat_host::step_kind::ticketd_command(&lead)),
        ],
    )
}

/// Every call as a sentence: a plain one as what it does, any other as "run
/// `ticketd …`" with its words, so nothing that runs goes unsaid. `None` only when
/// there are no calls.
#[cfg(test)]
pub fn sentences(calls: &[Vec<String>]) -> Option<Vec<Call>> {
    sentences_with_output(calls, None)
}

/// Like [`sentences`], using captured JSON command output to label terminal reads by
/// title when available.
pub fn sentences_with_output(calls: &[Vec<String>], output: Option<&str>) -> Option<Vec<Call>> {
    let terminal_titles = terminal_titles_from_output(output);
    let said: Vec<Call> = calls
        .iter()
        .map(|args| {
            help(args)
                .or_else(|| one(args, &terminal_titles))
                .unwrap_or_else(|| Call {
                    verb: "run",
                    connector: None,
                    connector_tool: None,
                    recovery: None,
                    limit: None,
                    receipt: None,
                    words: vec![code(&ticketd_chat_host::step_kind::ticketd_command(args))],
                })
        })
        .collect();
    (!said.is_empty()).then_some(said)
}

#[cfg(test)]
mod tests {
    use super::{Call, connector_call, sentences, sentences_with_output};
    use ticketd_core::connector_calls::{CallLimit, CallStep};

    fn connector_step(connector: &str, tool: &str, target: &str) -> CallStep {
        CallStep {
            blocked: false,
            connector: connector.into(),
            tool: tool.into(),
            target: target.into(),
            why: None,
            recovery: None,
            limit: None,
        }
    }

    #[test]
    fn a_connector_step_reads_as_what_the_agent_did_in_the_service() {
        let cases = [
            (
                "linear",
                "get_issue",
                "MOR-128",
                false,
                "read MOR-128 in Linear",
            ),
            (
                "linear",
                "create_issue",
                "“Checkout brief”",
                true,
                "create “Checkout brief” in Linear",
            ),
            (
                "linear",
                "CreateIssue",
                "“Checkout brief”",
                true,
                "create “Checkout brief” in Linear",
            ),
            (
                "linear",
                "PostComment",
                "MOR-128",
                true,
                "comment on MOR-128 in Linear",
            ),
            (
                "linear",
                "ReadIssueComments",
                "comments on MOR-128",
                false,
                "read comments on MOR-128 in Linear",
            ),
            (
                "atlassian",
                "addOrEditJiraIssueComment",
                "MOR-1",
                true,
                "comment on MOR-1 in Jira and Confluence",
            ),
            (
                "notion",
                "notion-search",
                "“launch plan”",
                false,
                "search Notion for “launch plan”",
            ),
            (
                "linear",
                "search_issues",
                "issues",
                false,
                "search issues in Linear",
            ),
            (
                "linear",
                "save_issue",
                "MOR-121 to Done",
                true,
                "change MOR-121 to Done in Linear",
            ),
        ];
        for (connector, tool, target, change, expected) in cases {
            let call = connector_call(connector_step(connector, tool, target), change);
            let words: Vec<&str> = call.words.iter().map(|word| word.text.as_str()).collect();
            assert_eq!(format!("{} {}", call.verb, words.join(" ")), expected);
        }
    }

    #[test]
    fn a_plugin_tool_is_only_named_because_it_can_do_anything() {
        let call = connector_call(
            connector_step("plugin:acme:docs", "count_queue", "Everything in the queue"),
            false,
        );
        assert_eq!(call.verb, "run");
        assert_eq!(call.words[0].text, "count queue");
        assert!(
            call.words
                .iter()
                .all(|word| !word.text.contains("Everything"))
        );
    }

    #[test]
    fn a_limited_step_passes_the_reset_time_on() {
        let mut step = connector_step("linear", "get_issue", "MOR-128");
        assert!(connector_call(step.clone(), false).limit.is_none());
        step.limit = Some(CallLimit {
            retry_at: Some("2026-12-31T10:00:00Z".into()),
        });
        let call = connector_call(step, false);
        assert_eq!(
            call.limit.unwrap().retry_at.as_deref(),
            Some("2026-12-31T10:00:00Z")
        );
    }

    /// The words as the view joins them, with the verb in its plain form.
    fn said(command: &[&str]) -> Option<String> {
        let args: Vec<String> = command.iter().map(|arg| (*arg).to_owned()).collect();
        sentences(&[args]).map(|calls: Vec<Call>| {
            calls
                .iter()
                .map(|call| {
                    let words: Vec<&str> =
                        call.words.iter().map(|word| word.text.as_str()).collect();
                    format!("{} {}", call.verb, words.join(" "))
                })
                .collect::<Vec<_>>()
                .join("; ")
        })
    }

    /// LIVE-4: the common calls read as sentences; anything else is not guessed.
    #[test]
    fn common_ticketd_calls_read_as_sentences() {
        let cases: &[(&[&str], Option<&str>)] = &[
            (&["show", "T-MP4"], Some("read T-MP4")),
            (
                &[
                    "change",
                    "T-MP4",
                    "--status",
                    "In progress",
                    "--agent",
                    "claude-code",
                ],
                Some("set T-MP4 to In progress"),
            ),
            (
                &["change", "T-MP4", "--title", "New", "--status=Done"],
                Some("change T-MP4 and set it to Done"),
            ),
            (
                &["activity", "add", "T-MP4", "--brief", "Started"],
                Some("post an update on T-MP4"),
            ),
            (
                &["activity", "add", "--plan", "p1", "--brief", "Shipped"],
                Some("post a Plan update on p1"),
            ),
            (
                &["activity", "list", "--plan=p1"],
                Some("read the updates on Plan p1"),
            ),
            (
                &["evidence", "add", "--plan", "p1", "--kind", "commit"],
                Some("add evidence to Plan p1"),
            ),
            (
                &["evidence", "list", "--plan", "p1"],
                Some("read the evidence on Plan p1"),
            ),
            (
                &["attachment", "add", "a.png", "--plan", "p1"],
                Some("add a file to Plan p1"),
            ),
            (
                &["attachment", "link", "f1", "--plan", "p1"],
                Some("add a file to Plan p1"),
            ),
            (&["project", "show", "f33f"], Some("read Project f33f")),
            (&["document", "show", "d1"], Some("read Document d1")),
            (
                &["skills", "get", "chat"],
                Some("read the ticketd chat guide"),
            ),
            (
                &["list", "--project", "f33f"],
                Some("list tickets in Project f33f"),
            ),
            (
                &["skills", "install", "--harness", "codex"],
                Some("run ticketd skills install --harness codex"),
            ),
            (&["batch", "-"], Some("run ticketd batch -")),
            (&["show"], Some("run ticketd show")),
            (&["workspace"], Some("run ticketd workspace")),
            (
                &["change", "--help"],
                Some("read the help for ticketd change"),
            ),
            (&["--help"], Some("read the ticketd help")),
            (&["terminal", "list"], Some("list terminals")),
            (
                &[
                    "terminal", "read", "term-1", "--offset", "0", "--limit", "200",
                ],
                Some("read the terminal term-1"),
            ),
            (
                &[
                    "terminal", "read", "--offset", "50", "--limit", "100", "term-1",
                ],
                Some("read the terminal term-1"),
            ),
        ];
        for (command, expected) in cases {
            assert_eq!(said(command).as_deref(), *expected, "{command:?}");
        }
        let words =
            &sentences(&[vec!["project".into(), "show".into(), "f33f".into()]]).unwrap()[0].words;
        assert_eq!(words[1].record, Some("project"));

        // When JSON output includes the terminal's title, the read Step names that title.
        let read_output = r#"{"terminal_id":"term-1","title":"npm run dev","owner":{"kind":"chat","id":"c1"},"status":{"kind":"running"},"lines":["ready"],"offset":0,"next_offset":1,"total_lines":1,"truncated":false,"has_more":false}"#;
        let titled = sentences_with_output(
            &[vec![
                "terminal".into(),
                "read".into(),
                "term-1".into(),
                "--offset".into(),
                "0".into(),
            ]],
            Some(read_output),
        )
        .unwrap();
        assert_eq!(titled[0].verb, "read");
        assert_eq!(titled[0].words[0].text, "the terminal");
        assert!(!titled[0].words[0].code);
        assert_eq!(titled[0].words[1].text, "npm run dev");
        assert!(titled[0].words[1].code);
    }
}
