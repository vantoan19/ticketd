//! What a shell Step's `ticketd` calls would write, told to the core so a write made while
//! the Step runs can be credited to the agent that ran it (`ChatWriteCredit`).
//!
//! The host never changes a command and never matches what a command printed. It only
//! reads the command the harness reported, to tell the core which Steps are shell Steps
//! and what the plain `ticketd` calls among them could write.

use std::borrow::Cow;

use serde::Deserialize;
use ticketd_core::{ChatPlannedWrite, ChatPlannedWriteKind, ChatToolState};

use crate::step_kind::{Kind, analyze_shell};
use crate::tool_steps::{StepAction, ToolEvidence, read_tool_steps};

/// The longest word of a call kept as something that could name a ticket.
const REFERENCE_WORD_LIMIT: usize = 64;

/// `None` when the Step is not a shell Step; otherwise what its plain `ticketd` calls could
/// write (empty when it names none, or is not only `ticketd` calls).
pub(crate) fn shell_step_writes(
    harness: &str,
    name: &str,
    input: &str,
    state: ChatToolState,
) -> Option<Vec<ChatPlannedWrite>> {
    let command = match harness {
        "claude-code" => extract_claude_shell_command(name, input)?,
        "codex" => crate::codex::steps::extract_shell_command(name, input)?,
        "antigravity" => extract_antigravity_shell_command(input)?,
        _ => {
            let evidence = ToolEvidence {
                name,
                input,
                output: None,
                state,
                working_directory: "",
            };
            let command =
                read_tool_steps(harness, evidence)
                    .into_iter()
                    .find_map(|step| match step.action {
                        StepAction::Run(_) => step.command,
                        _ => None,
                    })?;
            return Some(
                command
                    .ticketd_calls
                    .iter()
                    .flatten()
                    .filter_map(|call| planned_write(call))
                    .collect(),
            );
        }
    };
    let analysis = analyze_shell(&command);
    if analysis.ticketd_calls.is_none() && analysis.shell.kind != Kind::Run {
        return None;
    }
    Some(
        analysis
            .ticketd_calls
            .iter()
            .flatten()
            .filter_map(|call| planned_write(call))
            .collect(),
    )
}

pub(crate) struct OptCowStrSeed;

impl<'de> serde::de::DeserializeSeed<'de> for OptCowStrSeed {
    type Value = Option<Cow<'de, str>>;

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        deserialize_opt_cow_str(deserializer)
    }
}

pub(crate) fn deserialize_opt_cow_str<'de, D>(
    deserializer: D,
) -> Result<Option<Cow<'de, str>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct OptStrVisitor;

    impl<'de> serde::de::Visitor<'de> for OptStrVisitor {
        type Value = Option<Cow<'de, str>>;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("any JSON value")
        }

        fn visit_borrowed_str<E>(self, v: &'de str) -> Result<Self::Value, E> {
            Ok(Some(Cow::Borrowed(v)))
        }

        fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
            Ok(Some(Cow::Owned(v.to_owned())))
        }

        fn visit_string<E>(self, v: String) -> Result<Self::Value, E> {
            Ok(Some(Cow::Owned(v)))
        }

        fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_none<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
        where
            A: serde::de::SeqAccess<'de>,
        {
            while seq.next_element::<serde::de::IgnoredAny>()?.is_some() {}
            Ok(None)
        }

        fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
        where
            A: serde::de::MapAccess<'de>,
        {
            while map
                .next_entry::<serde::de::IgnoredAny, serde::de::IgnoredAny>()?
                .is_some()
            {}
            Ok(None)
        }
    }

    deserializer.deserialize_any(OptStrVisitor)
}

#[derive(Deserialize)]
struct ClaudeShellProbe<'a> {
    #[serde(default, borrow, deserialize_with = "deserialize_opt_cow_str")]
    command: Option<Cow<'a, str>>,
}

fn extract_claude_shell_command<'a>(name: &str, input: &'a str) -> Option<Cow<'a, str>> {
    if !matches!(name, "Bash" | "PowerShell") {
        return None;
    }
    serde_json::from_str::<ClaudeShellProbe<'a>>(input)
        .ok()?
        .command
}

#[derive(Deserialize)]
#[serde(untagged)]
enum CompactExecuteProbe {
    Command(String),
    WithFacts(
        Option<String>,
        // Trailing tuple slots validate the 3-element compact execute payload shape during
        // untagged serde deserialization; only the leading command slot is inspected.
        #[allow(dead_code)] Option<String>,
        // Validates the third slot type (`Option<i64>`) of the compact execute tuple payload.
        #[allow(dead_code)] Option<i64>,
    ),
}

struct RawCommandProbe<'a> {
    command_line: Option<Cow<'a, str>>,
    command: Option<Cow<'a, str>>,
}

fn deserialize_opt_raw_command<'de, D>(
    deserializer: D,
) -> Result<Option<RawCommandProbe<'de>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct RawCommandVisitor;

    impl<'de> serde::de::Visitor<'de> for RawCommandVisitor {
        type Value = Option<RawCommandProbe<'de>>;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("any JSON value")
        }

        fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
        where
            A: serde::de::MapAccess<'de>,
        {
            let mut command_line = None;
            let mut command = None;
            while let Some(key) = map.next_key::<Cow<'de, str>>()? {
                match key.as_ref() {
                    "CommandLine" => {
                        command_line = map.next_value_seed(OptCowStrSeed)?;
                    }
                    "command" => {
                        command = map.next_value_seed(OptCowStrSeed)?;
                    }
                    _ => {
                        let _ = map.next_value::<serde::de::IgnoredAny>()?;
                    }
                }
            }
            Ok(Some(RawCommandProbe {
                command_line,
                command,
            }))
        }

        fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_none<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_str<E>(self, _: &str) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
        where
            A: serde::de::SeqAccess<'de>,
        {
            while seq.next_element::<serde::de::IgnoredAny>()?.is_some() {}
            Ok(None)
        }
    }

    deserializer.deserialize_any(RawCommandVisitor)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AntigravityExecuteProbe<'a> {
    #[serde(borrow)]
    tool_call_id: Cow<'a, str>,
    // Required by serde deserialization to enforce that the payload object carries a `title`
    // key (matching the Antigravity execute schema) without allocating its value.
    #[allow(dead_code)]
    title: serde::de::IgnoredAny,
    #[serde(default, borrow, deserialize_with = "deserialize_opt_cow_str")]
    name: Option<Cow<'a, str>>,
    #[serde(default, borrow, deserialize_with = "deserialize_opt_cow_str")]
    kind: Option<Cow<'a, str>>,
    #[serde(default, borrow, deserialize_with = "deserialize_opt_raw_command")]
    raw_input: Option<RawCommandProbe<'a>>,
}

fn extract_antigravity_shell_command<'a>(input: &'a str) -> Option<Cow<'a, str>> {
    if input.trim_start().starts_with(['"', '['])
        && let Ok(compact) = serde_json::from_str::<CompactExecuteProbe>(input)
    {
        return match compact {
            CompactExecuteProbe::Command(cmd) => Some(Cow::Owned(cmd)),
            CompactExecuteProbe::WithFacts(Some(cmd), _, _) => Some(Cow::Owned(cmd)),
            CompactExecuteProbe::WithFacts(None, _, _) => None,
        };
    }
    let probe = serde_json::from_str::<AntigravityExecuteProbe<'a>>(input).ok()?;
    let is_child = probe
        .tool_call_id
        .split_once(':')
        .is_some_and(|(child, call)| !child.is_empty() && !call.is_empty());
    if !is_child && probe.name.as_deref() == Some("ask_question") {
        return None;
    }
    if probe.kind.as_deref() != Some("execute") {
        return None;
    }
    let raw = probe.raw_input?;
    raw.command_line.or(raw.command)
}

/// An `activity add|edit` or `evidence add|edit` aimed at a Plan with `--plan X` or `--plan=X`.
fn plan_record_write(arguments: &[String]) -> Option<ChatPlannedWrite> {
    if !matches!(arguments.first()?.as_str(), "activity" | "evidence")
        || !matches!(arguments.get(1)?.as_str(), "add" | "edit")
    {
        return None;
    }
    let mut words = arguments[2..].iter();
    while let Some(word) = words.next() {
        let plan = match word.strip_prefix("--plan=") {
            Some(plan) => Some(plan),
            None if word == "--plan" => words.next().map(String::as_str),
            None => {
                // The value of another option (`--brief "--plan=x"`) is not a flag.
                if word.starts_with("--")
                    && !word.contains('=')
                    && words
                        .as_slice()
                        .first()
                        .is_some_and(|next| next != "--plan")
                {
                    words.next();
                }
                None
            }
        };
        if let Some(plan) = plan.filter(|plan| !plan.is_empty()) {
            return Some(ChatPlannedWrite {
                kind: ChatPlannedWriteKind::Plan,
                references: vec![plan.to_owned()],
            });
        }
    }
    None
}

/// What one `ticketd` call (its arguments after the program) could write.
fn planned_write(arguments: &[String]) -> Option<ChatPlannedWrite> {
    if let Some(plan) = plan_record_write(arguments) {
        return Some(plan);
    }
    match arguments.first()?.as_str() {
        "change" => {
            if arguments
                .iter()
                .any(|word| word == "--status" || word.starts_with("--status="))
            {
                return Some(ChatPlannedWrite {
                    kind: ChatPlannedWriteKind::Status,
                    references: non_flag_words(&arguments[1..]),
                });
            }
            if has_qualifying_change_flag(&arguments[1..]) {
                return Some(ChatPlannedWrite {
                    kind: ChatPlannedWriteKind::TicketChange,
                    references: non_flag_words(&arguments[1..]),
                });
            }
            None
        }
        "activity"
            if arguments
                .get(1)
                .is_some_and(|word| matches!(word.as_str(), "add" | "edit")) =>
        {
            Some(ChatPlannedWrite {
                kind: ChatPlannedWriteKind::Activity,
                references: non_flag_words(&arguments[2..]),
            })
        }
        "evidence"
            if arguments
                .get(1)
                .is_some_and(|word| matches!(word.as_str(), "add" | "edit")) =>
        {
            Some(ChatPlannedWrite {
                kind: ChatPlannedWriteKind::Evidence,
                references: non_flag_words(&arguments[2..]),
            })
        }
        "plan" => match arguments.get(1).map(String::as_str) {
            Some("create") => Some(ChatPlannedWrite {
                kind: ChatPlannedWriteKind::Plan,
                references: Vec::new(),
            }),
            Some("rename" | "purpose" | "spec" | "add") => Some(ChatPlannedWrite {
                kind: ChatPlannedWriteKind::Plan,
                references: non_flag_words(&arguments[2..]),
            }),
            Some("document") if !arguments.iter().any(|word| word == "--remove") => {
                Some(ChatPlannedWrite {
                    kind: ChatPlannedWriteKind::Plan,
                    references: non_flag_words(&arguments[2..]),
                })
            }
            _ => None,
        },
        "work"
            if arguments
                .get(1)
                .is_some_and(|word| matches!(word.as_str(), "start" | "progress" | "finish")) =>
        {
            Some(ChatPlannedWrite {
                kind: ChatPlannedWriteKind::Work,
                references: work_reference(arguments)
                    .filter(|reference| reference.len() <= REFERENCE_WORD_LIMIT)
                    .cloned()
                    .into_iter()
                    .collect(),
            })
        }
        // These may create or update Tickets or Plans across multiple arguments or files.
        "create" | "batch" | "write" => Some(ChatPlannedWrite {
            kind: ChatPlannedWriteKind::Other,
            references: Vec::new(),
        }),
        "chat" => match arguments.get(1).map(String::as_str) {
            Some("link") => Some(ChatPlannedWrite {
                kind: ChatPlannedWriteKind::ChatLink,
                references: chat_link_references(&arguments[2..]),
            }),
            Some("unlink") => Some(ChatPlannedWrite {
                kind: ChatPlannedWriteKind::ChatUnlink,
                references: chat_link_references(&arguments[2..]),
            }),
            Some("links") => Some(ChatPlannedWrite {
                kind: ChatPlannedWriteKind::ChatLinks,
                references: Vec::new(),
            }),
            _ => None,
        },
        _ => None,
    }
}

fn has_qualifying_change_flag(arguments: &[String]) -> bool {
    arguments.iter().any(|word| {
        let Some(flag) = word.strip_prefix("--") else {
            return false;
        };
        let name = flag.split('=').next().unwrap_or(flag);
        !matches!(
            name,
            "tag"
                | "remove-tag"
                | "depends-on"
                | "blocks"
                | "related"
                | "discovered"
                | "remind"
                | "clear-reminder"
                | "agent"
        )
    })
}

fn push_reference_word(out: &mut Vec<String>, word: &str) {
    if !word.is_empty() && word.len() <= REFERENCE_WORD_LIMIT && !word.contains(char::is_whitespace)
    {
        out.push(word.to_owned());
    }
}

fn is_boolean_write_flag(name: &str) -> bool {
    matches!(
        name,
        "clear-project"
            | "clear-title"
            | "clear-reminder"
            | "remove"
            | "all"
            | "unlinked"
            | "preview"
            | "no-remote"
            | "clear-remote"
            | "bodies"
            | "untagged"
            | "attach"
            | "not-created"
            | "no-search"
            | "accept-different"
            | "include-support"
    )
}

fn non_flag_words(arguments: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut words = arguments.iter();
    while let Some(word) = words.next() {
        if word == "--" {
            for rest in words {
                push_reference_word(&mut out, rest);
            }
            break;
        }
        if let Some(long) = word.strip_prefix("--") {
            if !long.contains('=') && !is_boolean_write_flag(long) {
                let _ = words.next();
            }
            continue;
        }
        if word.starts_with('-') {
            continue;
        }
        push_reference_word(&mut out, word);
    }
    out
}

fn chat_link_references(arguments: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for word in arguments {
        if let Some(value) = word
            .strip_prefix("--plan=")
            .or_else(|| word.strip_prefix("--document="))
            .or_else(|| word.strip_prefix("--project="))
        {
            push_reference_word(&mut out, value);
        } else if !word.starts_with('-') {
            push_reference_word(&mut out, word);
        }
    }
    out
}

fn work_reference(arguments: &[String]) -> Option<&String> {
    let mut words = arguments.iter().skip(2);
    while let Some(word) = words.next() {
        match word.as_str() {
            "--task" | "--brief" | "--request-id" => {
                words.next()?;
            }
            "--" => return words.next(),
            option if option.starts_with('-') => {}
            _ => return Some(word),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bash(command: &str) -> String {
        serde_json::json!({ "command": command }).to_string()
    }

    fn writes(command: &str) -> Option<Vec<ChatPlannedWrite>> {
        shell_step_writes(
            "claude-code",
            "Bash",
            &bash(command),
            ChatToolState::Running,
        )
    }

    #[test]
    fn a_plain_activity_call_names_an_activity_and_its_ticket() {
        let found =
            writes(r#"ticketd activity add T-UB237 --brief "Added a test" --agent claude-code"#)
                .unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].kind, ChatPlannedWriteKind::Activity);
        assert!(found[0].references.contains(&"T-UB237".to_owned()));
    }

    #[test]
    fn a_plan_record_write_names_the_plan() {
        for command in [
            r#"ticketd activity add --plan P-1 --brief "Shipped""#,
            r#"ticketd activity add --plan=P-1 --brief "Shipped""#,
            "ticketd activity edit --plan P-1 U-9 --brief Fixed",
            "ticketd evidence add --plan P-1 --kind commit --name c --value abc",
            "ticketd evidence edit --plan=P-1 E-2 --kind commit --name c --value abc",
        ] {
            let found = writes(command).unwrap();
            assert_eq!(found.len(), 1, "{command}");
            assert_eq!(found[0].kind, ChatPlannedWriteKind::Plan, "{command}");
            assert_eq!(found[0].references, vec!["P-1".to_owned()], "{command}");
        }
        // Reads and file writes are not planned writes; a ticket write stays a ticket write.
        assert!(writes("ticketd activity list --plan P-1").is_none_or(|found| found.is_empty()));
        assert!(
            writes("ticketd attachment add f.png --plan P-1").is_none_or(|found| found.is_empty())
        );
        let ticket = writes("ticketd activity add T-UB237 --brief x").unwrap();
        assert_eq!(ticket[0].kind, ChatPlannedWriteKind::Activity);
        // Another option's value that merely looks like `--plan=` does not aim at a Plan.
        let valued = writes(r#"ticketd activity add T-UB237 --brief "--plan=P-1""#).unwrap();
        assert_eq!(valued[0].kind, ChatPlannedWriteKind::Activity);
        let later = writes(r#"ticketd activity add --brief "--plan=P-9" --plan P-1"#).unwrap();
        assert_eq!(later[0].references, vec!["P-1".to_owned()]);
    }

    #[test]
    fn a_change_with_a_status_names_a_status_move() {
        let found = writes("ticketd change T-UB237 --status Done").unwrap();
        assert_eq!(found[0].kind, ChatPlannedWriteKind::Status);
        assert!(found[0].references.contains(&"T-UB237".to_owned()));

        let status_eq = writes("ticketd change T-UB237 --status=Done").unwrap();
        assert_eq!(status_eq[0].kind, ChatPlannedWriteKind::Status);
        assert!(status_eq[0].references.contains(&"T-UB237".to_owned()));

        // Option values (such as --title T-KQ2) must not be extracted as target references,
        // while boolean flags (such as --clear-project) do not swallow positional arguments.
        let titled = writes("ticketd change T-KQ1 --title T-KQ2").unwrap();
        assert_eq!(titled[0].kind, ChatPlannedWriteKind::TicketChange);
        assert_eq!(titled[0].references, ["T-KQ1"]);

        let cleared = writes("ticketd change --clear-project T-KQ1 --status Done").unwrap();
        assert_eq!(cleared[0].kind, ChatPlannedWriteKind::Status);
        assert_eq!(cleared[0].references, ["T-KQ1"]);

        let evidenced =
            writes("ticketd evidence add T-KQ1 --kind verification --name T-KQ2 --value pass")
                .unwrap();
        assert_eq!(evidenced[0].kind, ChatPlannedWriteKind::Evidence);
        assert_eq!(evidenced[0].references, ["T-KQ1"]);

        // A change with qualifying non-status edits classifies as TicketChange.
        let edited = writes("ticketd change T-UB237 --title Renamed").unwrap();
        assert_eq!(edited.len(), 1);
        assert_eq!(edited[0].kind, ChatPlannedWriteKind::TicketChange);
        assert!(edited[0].references.contains(&"T-UB237".to_owned()));

        // Tag, dependency, relationship, and reminder-only changes stay ignored.
        for ignored in [
            "ticketd change T-UB237 --tag triage",
            "ticketd change T-UB237 --remove-tag triage",
            "ticketd change T-UB237 --depends-on T-KQ1",
            "ticketd change T-UB237 --blocks T-KQ1",
            "ticketd change T-UB237 --related T-KQ1",
            "ticketd change T-UB237 --discovered T-KQ1",
            "ticketd change T-UB237 --remind 2030-01-01T00:00:00Z",
            "ticketd change T-UB237 --clear-reminder",
        ] {
            assert_eq!(writes(ignored).unwrap(), [], "{ignored}");
        }
    }

    #[test]
    fn activity_edit_and_evidence_calls_classify_with_their_ticket() {
        let act_edit = writes(r#"ticketd activity edit T-UB237 act-1 --brief "Revised""#).unwrap();
        assert_eq!(act_edit.len(), 1);
        assert_eq!(act_edit[0].kind, ChatPlannedWriteKind::Activity);
        assert!(act_edit[0].references.contains(&"T-UB237".to_owned()));

        let ev_add =
            writes("ticketd evidence add T-UB237 --kind branch --name branch --value feat/x")
                .unwrap();
        assert_eq!(ev_add.len(), 1);
        assert_eq!(ev_add[0].kind, ChatPlannedWriteKind::Evidence);
        assert!(ev_add[0].references.contains(&"T-UB237".to_owned()));

        let ev_edit = writes(
            "ticketd evidence edit T-UB237 ev-1 --kind verification --name unit --value pass",
        )
        .unwrap();
        assert_eq!(ev_edit.len(), 1);
        assert_eq!(ev_edit[0].kind, ChatPlannedWriteKind::Evidence);
        assert!(ev_edit[0].references.contains(&"T-UB237".to_owned()));
    }

    #[test]
    fn plan_and_create_writes_classify_and_plan_remove_is_ignored() {
        let created_plan = writes(r#"ticketd plan create "Roadmap""#).unwrap();
        assert_eq!(created_plan.len(), 1);
        assert_eq!(created_plan[0].kind, ChatPlannedWriteKind::Plan);
        assert!(created_plan[0].references.is_empty());

        for cmd in [
            "ticketd plan rename plan-1 Renamed",
            r#"ticketd plan purpose plan-1 "Goal""#,
            "ticketd plan spec plan-1 doc-1",
            "ticketd plan document plan-1 doc-1",
            "ticketd plan add plan-1 T-UB237",
        ] {
            let found = writes(cmd).unwrap();
            assert_eq!(found.len(), 1, "{cmd}");
            assert_eq!(found[0].kind, ChatPlannedWriteKind::Plan, "{cmd}");
            assert!(
                found[0].references.contains(&"plan-1".to_owned()),
                "{cmd}: {:?}",
                found[0].references
            );
        }

        assert_eq!(writes("ticketd plan remove T-UB237").unwrap(), []);
        assert_eq!(writes("ticketd plan show plan-1").unwrap(), []);

        let created_ticket = writes("ticketd create Standalone").unwrap();
        assert_eq!(created_ticket.len(), 1);
        assert_eq!(created_ticket[0].kind, ChatPlannedWriteKind::Other);
        assert!(created_ticket[0].references.is_empty());
    }

    #[test]
    fn chat_link_unlink_and_links_extract_targets() {
        let link_ticket = writes("ticketd chat link T-UB237").unwrap();
        assert_eq!(link_ticket.len(), 1);
        assert_eq!(link_ticket[0].kind, ChatPlannedWriteKind::ChatLink);
        assert_eq!(link_ticket[0].references, ["T-UB237"]);

        for (flag, id) in [
            ("--plan", "plan-1"),
            ("--document", "doc-1"),
            ("--project", "proj-1"),
        ] {
            let found = writes(&format!("ticketd chat link {flag} {id}")).unwrap();
            assert_eq!(found.len(), 1);
            assert_eq!(found[0].kind, ChatPlannedWriteKind::ChatLink);
            assert_eq!(found[0].references, [id]);

            let found_eq = writes(&format!("ticketd chat unlink {flag}={id}")).unwrap();
            assert_eq!(found_eq.len(), 1);
            assert_eq!(found_eq[0].kind, ChatPlannedWriteKind::ChatUnlink);
            assert_eq!(found_eq[0].references, [id]);
        }

        let links = writes("ticketd chat links").unwrap();
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].kind, ChatPlannedWriteKind::ChatLinks);
        assert!(links[0].references.is_empty());

        assert_eq!(writes(r#"ticketd chat rename "Title""#).unwrap(), []);
    }

    #[test]
    fn reads_and_other_commands_name_no_write_but_are_still_shell_steps() {
        assert_eq!(writes("ticketd show T-UB237").unwrap(), []);
        assert_eq!(writes("npm test -- rate-limit").unwrap(), []);
    }

    #[test]
    fn a_batch_may_write_either() {
        let found = writes("ticketd batch --file plan.json").unwrap();
        assert_eq!(found[0].kind, ChatPlannedWriteKind::Other);
    }

    #[test]
    fn planned_work_names_its_ticket_without_matching_the_task_or_update() {
        for command in [
            "ticketd work start T-UB237 --task T-KQ1",
            "ticketd work progress --brief=T-KQ1 T-UB237",
            "ticketd work finish --request-id T-KQ1 --brief T-QX2 T-UB237",
        ] {
            let found = writes(command).unwrap();
            assert_eq!(found.len(), 1);
            assert_eq!(found[0].kind, ChatPlannedWriteKind::Work);
            assert_eq!(found[0].references, ["T-UB237"]);
        }
    }

    #[test]
    fn a_step_that_is_not_a_shell_command_is_not_a_window() {
        let read = serde_json::json!({ "file_path": "/work/app/README.md" }).to_string();
        assert_eq!(
            shell_step_writes("claude-code", "Read", &read, ChatToolState::Running),
            None
        );
    }
}
