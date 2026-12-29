//! Codec and bounded byte tailer for Antigravity local `brain/` files.

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use serde_json::{Map, Value};

use super::paths::{CanonicalRoot, is_valid_conversation_id, open_safe_regular_file};

/// Read buffer size per `read(2)` call while tailing a transcript.
pub(crate) const CHUNK_BYTES: usize = 512 * 1024;
/// Maximum bytes read from any single transcript file in one observer poll.
pub(crate) const MAX_TICK_READ_BYTES: usize = 2 * 1024 * 1024;
/// Maximum buffered bytes for a single incomplete line before dropping to the next newline.
pub(crate) const MAX_REMAINDER_BYTES: usize = 2 * 1024 * 1024;

const SPAWN_MARKER: &str = "Created the following subagent:";
const SYSTEM_MESSAGE_OPEN: &str = "<SYSTEM_MESSAGE>";
const SYSTEM_MESSAGE_CLOSE: &str = "</SYSTEM_MESSAGE>";

/// Result of one bounded tail read against a `transcript.jsonl` file.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct TailRead {
    pub lines: Vec<String>,
    /// True when unread bytes remained after hitting [`MAX_TICK_READ_BYTES`].
    pub hit_tick_cap: bool,
    /// True when the file shrunk or rotated and reading restarted from offset 0.
    pub reset: bool,
    /// True when the file does not exist or failed path safety checks.
    pub file_missing: bool,
}

/// Stateful incremental JSONL reader with raw-byte line framing and bounded memory.
#[derive(Debug, Default)]
pub(crate) struct ByteTailer {
    offset: u64,
    remainder: Vec<u8>,
    dropping_oversized_line: bool,
}

impl ByteTailer {
    #[cfg(test)]
    pub(crate) fn new() -> Self {
        Self::default()
    }

    #[cfg(test)]
    pub(crate) fn offset(&self) -> u64 {
        self.offset
    }

    /// Positions the tailer at the current end of `path` without reading historical lines.
    pub(crate) fn seed_eof(&mut self, root: &CanonicalRoot, path: &Path) {
        self.remainder.clear();
        self.dropping_oversized_line = false;
        if let Some(file) = open_safe_regular_file(root, path)
            && let Ok(meta) = file.metadata()
        {
            self.offset = meta.len();
        } else {
            self.offset = 0;
        }
    }

    /// Reads newly appended newline-delimited lines from `path`, up to [`MAX_TICK_READ_BYTES`].
    #[cfg(test)]
    pub(crate) fn read_lines(&mut self, root: &Path, path: &Path) -> TailRead {
        let Some(canonical) = CanonicalRoot::resolve(root) else {
            return TailRead {
                file_missing: true,
                ..TailRead::default()
            };
        };
        self.read_lines_budgeted(&canonical, path, MAX_TICK_READ_BYTES)
            .0
    }

    /// Reads newly appended newline-delimited lines from `path`, up to `max_bytes`, using a
    /// single verified file handle for both size checks and reads.
    ///
    /// Returns `(tail_read, bytes_read)`.
    pub(crate) fn read_lines_budgeted(
        &mut self,
        root: &CanonicalRoot,
        path: &Path,
        max_bytes: usize,
    ) -> (TailRead, usize) {
        let mut result = TailRead::default();
        let Some(mut file) = open_safe_regular_file(root, path) else {
            result.file_missing = true;
            return (result, 0);
        };
        let Ok(meta) = file.metadata() else {
            result.file_missing = true;
            return (result, 0);
        };
        let file_len = meta.len();
        if file_len < self.offset {
            self.offset = 0;
            self.remainder.clear();
            self.dropping_oversized_line = false;
            result.reset = true;
        }
        if file_len == self.offset {
            return (result, 0);
        }
        if max_bytes == 0 {
            result.hit_tick_cap = true;
            return (result, 0);
        }
        if file.seek(SeekFrom::Start(self.offset)).is_err() {
            return (result, 0);
        }

        let mut total_read = 0usize;
        let remaining = usize::try_from(file_len.saturating_sub(self.offset)).unwrap_or(usize::MAX);
        let mut chunk = vec![0u8; remaining.min(CHUNK_BYTES).min(max_bytes).max(1)];
        while total_read < max_bytes {
            let budget = max_bytes.saturating_sub(total_read);
            let want = chunk.len().min(budget);
            let Ok(bytes_read) = file.read(&mut chunk[..want]) else {
                break;
            };
            if bytes_read == 0 {
                break;
            }
            self.offset = self.offset.saturating_add(bytes_read as u64);
            total_read = total_read.saturating_add(bytes_read);
            self.consume_bytes(&chunk[..bytes_read], &mut result.lines);
        }

        let latest_len = file
            .metadata()
            .map(|latest| latest.len())
            .unwrap_or(file_len);
        result.hit_tick_cap = total_read >= max_bytes && self.offset < latest_len;
        (result, total_read)
    }

    fn consume_bytes(&mut self, mut bytes: &[u8], lines: &mut Vec<String>) {
        // Split raw bytes on 0x0a before decoding UTF-8 so multi-byte characters split across
        // read chunks never produce replacement characters.
        while !bytes.is_empty() {
            if self.dropping_oversized_line {
                match bytes.iter().position(|&b| b == b'\n') {
                    Some(newline) => {
                        bytes = &bytes[newline + 1..];
                        self.dropping_oversized_line = false;
                    }
                    None => break,
                }
                continue;
            }

            if let Some(newline) = bytes.iter().position(|&b| b == b'\n') {
                let piece = &bytes[..newline];
                if self.remainder.len().saturating_add(piece.len()) > MAX_REMAINDER_BYTES {
                    self.remainder.clear();
                } else {
                    self.remainder.extend_from_slice(piece);
                    if self.remainder.last() == Some(&b'\r') {
                        self.remainder.pop();
                    }
                    lines.push(String::from_utf8_lossy(&self.remainder).into_owned());
                    self.remainder.clear();
                }
                bytes = &bytes[newline + 1..];
            } else {
                if self.remainder.len().saturating_add(bytes.len()) > MAX_REMAINDER_BYTES {
                    self.remainder.clear();
                    self.dropping_oversized_line = true;
                } else {
                    self.remainder.extend_from_slice(bytes);
                }
                break;
            }
        }
    }
}

/// One tool invocation recorded inside an Antigravity `PLANNER_RESPONSE` transcript line.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RawToolCall {
    pub name: String,
    pub args: Value,
}

/// Decoded subset of a line in `<conversationId>/.system_generated/logs/transcript.jsonl`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum TranscriptEntry {
    PlannerResponse {
        step_index: u64,
        status: Option<String>,
        model: Option<String>,
        thinking: Option<String>,
        content: Option<String>,
        tool_calls: Vec<RawToolCall>,
    },
    Generic {
        step_index: Option<u64>,
        status: Option<String>,
        content: String,
    },
    SystemMessage {
        step_index: Option<u64>,
        sender: Option<String>,
        content: String,
    },
}

/// Metadata state reported in `<parentId>/.system_generated/subagents/<childId>.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MetadataState {
    Alive,
    Completed,
    Failed,
    Stopped,
    Unknown,
}

/// Decoded metadata for one spawned child sub-agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SubAgentMetadata {
    pub conversation_id: String,
    pub role: Option<String>,
    pub type_name: Option<String>,
    pub state: MetadataState,
    pub spawn_step_index: Option<u64>,
}

/// Coarse swarm sub-agent execution phase derived from `swarm/members.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SwarmMemberState {
    Working,
    Idle,
    Stopped,
}

/// One swarm member entry decoded from `<rootId>/.system_generated/swarm/members.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SwarmMember {
    pub name: String,
    pub conversation_id: String,
    pub role: String,
    pub model: Option<String>,
    pub state: SwarmMemberState,
}

/// Unquotes JSON-encoded string values embedded inside `PLANNER_RESPONSE.tool_calls[].args`.
pub(crate) fn unquote_transcript_arg(value: &Value) -> Value {
    match value {
        Value::String(text) => {
            if text.len() >= 2
                && text.starts_with('"')
                && text.ends_with('"')
                && let Ok(unquoted) = serde_json::from_str::<String>(text)
            {
                Value::String(unquoted)
            } else {
                Value::String(text.clone())
            }
        }
        Value::Array(items) => Value::Array(items.iter().map(unquote_transcript_arg).collect()),
        Value::Object(map) => {
            let unquoted = map
                .iter()
                .map(|(key, item)| (key.clone(), unquote_transcript_arg(item)))
                .collect();
            Value::Object(unquoted)
        }
        other => other.clone(),
    }
}

fn non_empty_str<'a>(map: &'a Map<String, Value>, keys: &[&str]) -> Option<&'a str> {
    keys.iter()
        .find_map(|key| map.get(*key).and_then(Value::as_str))
        .filter(|value| !value.is_empty())
}

fn trimmed_non_empty<'a>(map: &'a Map<String, Value>, keys: &[&str]) -> Option<&'a str> {
    keys.iter()
        .find_map(|key| map.get(*key).and_then(Value::as_str))
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

fn u64_field(map: &Map<String, Value>, keys: &[&str]) -> Option<u64> {
    keys.iter()
        .find_map(|key| map.get(*key).and_then(Value::as_u64))
}

fn parse_tool_calls(map: &Map<String, Value>) -> Vec<RawToolCall> {
    let Some(calls) = map
        .get("tool_calls")
        .or_else(|| map.get("toolCalls"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    calls
        .iter()
        .filter_map(|call| {
            let obj = call.as_object()?;
            let name = trimmed_non_empty(obj, &["name"])?.to_owned();
            let args = obj
                .get("args")
                .map(unquote_transcript_arg)
                .unwrap_or(Value::Null);
            Some(RawToolCall { name, args })
        })
        .collect()
}

/// Parses one JSONL line from `transcript.jsonl`, returning `None` for unrecognized or malformed lines.
pub(crate) fn parse_transcript_line(line: &str) -> Option<TranscriptEntry> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    let Value::Object(map) = serde_json::from_str::<Value>(trimmed).ok()? else {
        return None;
    };
    let kind = map.get("type").and_then(Value::as_str)?;
    match kind {
        "PLANNER_RESPONSE" => Some(TranscriptEntry::PlannerResponse {
            step_index: u64_field(&map, &["step_index", "stepIndex"])?,
            status: trimmed_non_empty(&map, &["status"]).map(str::to_owned),
            model: trimmed_non_empty(&map, &["model"]).map(str::to_owned),
            thinking: non_empty_str(&map, &["thinking"]).map(str::to_owned),
            content: non_empty_str(&map, &["content"]).map(str::to_owned),
            tool_calls: parse_tool_calls(&map),
        }),
        "GENERIC" => Some(TranscriptEntry::Generic {
            step_index: u64_field(&map, &["step_index", "stepIndex"]),
            status: trimmed_non_empty(&map, &["status"]).map(str::to_owned),
            content: map
                .get("content")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
        }),
        "SYSTEM_MESSAGE" => Some(TranscriptEntry::SystemMessage {
            step_index: u64_field(&map, &["step_index", "stepIndex"]),
            sender: trimmed_non_empty(&map, &["sender"])
                .filter(|sender| is_valid_conversation_id(sender))
                .map(str::to_owned),
            content: map
                .get("content")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
        }),
        _ => None,
    }
}

/// Extracts the child conversation ID from a parent `GENERIC` sub-agent creation output.
pub(crate) fn parse_spawn_conversation_id(content: &str) -> Option<String> {
    let (_, after_marker) = content.split_once(SPAWN_MARKER)?;
    let brace = after_marker.find('{')?;
    let json_slice = &after_marker[brace..];
    let Value::Object(obj) = serde_json::Deserializer::from_str(json_slice)
        .into_iter::<Value>()
        .next()?
        .ok()?
    else {
        return None;
    };
    let id = trimmed_non_empty(&obj, &["conversationId", "conversation_id"])?;
    is_valid_conversation_id(id).then(|| id.to_owned())
}

fn unwrap_system_message(content: &str) -> &str {
    let trimmed = content.trim();
    let after_open = if let Some(after) = trimmed.strip_prefix(SYSTEM_MESSAGE_OPEN) {
        Some(after)
    } else if let Some((_, after)) = trimmed.split_once("\n<SYSTEM_MESSAGE>") {
        Some(after)
    } else {
        None
    };
    if let Some(after_open) = after_open {
        let inner = after_open
            .rsplit_once(SYSTEM_MESSAGE_CLOSE)
            .map_or(after_open, |(head, _)| head);
        inner.trim()
    } else {
        trimmed
    }
}

/// Extracts `<childId>` from `"Subagent <id> has gone idle."` (wrapped or unwrapped).
pub(crate) fn parse_idle_notice(content: &str) -> Option<String> {
    let inner = unwrap_system_message(content);
    let after_prefix = inner.strip_prefix("Subagent ")?;
    let (id, _) = after_prefix.split_once(" has gone idle")?;
    let id = id.trim();
    is_valid_conversation_id(id).then(|| id.to_owned())
}

fn parse_message_envelope(inner: &str) -> (Option<String>, Option<String>) {
    let Some(after_tag) = inner.strip_prefix("[Message]") else {
        return (None, None);
    };
    if !after_tag.starts_with(char::is_whitespace) {
        return (None, None);
    }
    let mut sender: Option<String> = None;
    let mut body: Option<String> = None;
    let mut rest = after_tag.trim_start();
    while !rest.is_empty() {
        if let Some(after_content) = rest.strip_prefix("content=") {
            let trimmed = after_content.trim();
            if !trimmed.is_empty() {
                body = Some(trimmed.to_owned());
            }
            break;
        }
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let token = &rest[..end];
        if let Some(raw_sender) = token.strip_prefix("sender=")
            && is_valid_conversation_id(raw_sender)
        {
            sender = Some(raw_sender.to_owned());
        }
        rest = rest[end..].trim_start();
    }
    (sender, body)
}

/// Extracts `(sender, body)` from a `SYSTEM_MESSAGE` entry, unwrapping `[Message]` headers when present.
pub(crate) fn parse_message_sender_and_body(
    explicit_sender: Option<&str>,
    content: &str,
) -> (Option<String>, Option<String>) {
    let inner = unwrap_system_message(content);
    let (envelope_sender, envelope_body) = parse_message_envelope(inner);
    if let Some(sender) = explicit_sender.filter(|id| is_valid_conversation_id(id)) {
        let body = envelope_body.or_else(|| {
            let trimmed = inner.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        });
        return (Some(sender.to_owned()), body);
    }
    (envelope_sender, envelope_body)
}

/// Extracts a validated sender conversation ID from an explicit field or `[Message] ... sender=<id>`.
#[cfg(test)]
pub(crate) fn parse_message_sender(explicit_sender: Option<&str>, content: &str) -> Option<String> {
    parse_message_sender_and_body(explicit_sender, content).0
}

fn metadata_state_from_str(state: &str) -> MetadataState {
    let upper = state.trim().to_ascii_uppercase();
    if upper.contains("KILLED")
        || upper.contains("STOPPED")
        || upper.contains("CANCELLED")
        || upper.contains("CANCELED")
    {
        MetadataState::Stopped
    } else if upper.contains("FAILED") || upper.contains("ERROR") {
        MetadataState::Failed
    } else if upper.contains("IDLE")
        || upper.contains("COMPLETED")
        || upper.contains("FINISHED")
        || upper.contains("DONE")
    {
        MetadataState::Completed
    } else if upper.contains("ALIVE") || upper.contains("RUNNING") {
        MetadataState::Alive
    } else {
        MetadataState::Unknown
    }
}

/// Parses `<parentId>/.system_generated/subagents/<childId>.json`.
pub(crate) fn parse_subagent_metadata(raw: &str) -> Option<SubAgentMetadata> {
    let Value::Object(map) = serde_json::from_str::<Value>(raw).ok()? else {
        return None;
    };
    let conversation_id = trimmed_non_empty(&map, &["conversationId", "conversation_id"])
        .filter(|id| is_valid_conversation_id(id))?
        .to_owned();
    let descriptor = map
        .get("subagentDescriptor")
        .or_else(|| map.get("subagent_descriptor"))
        .and_then(Value::as_object);
    let role = descriptor
        .and_then(|desc| trimmed_non_empty(desc, &["role"]))
        .map(str::to_owned);
    let type_name = descriptor
        .and_then(|desc| trimmed_non_empty(desc, &["typeName", "type_name"]))
        .map(str::to_owned);
    let state =
        trimmed_non_empty(&map, &["state"]).map_or(MetadataState::Unknown, metadata_state_from_str);
    let spawn_step_index = u64_field(&map, &["spawnStepIndex", "spawn_step_index"]);
    Some(SubAgentMetadata {
        conversation_id,
        role,
        type_name,
        state,
        spawn_step_index,
    })
}

fn swarm_state_from_entry(entry: &Map<String, Value>) -> SwarmMemberState {
    if entry.get("killed").and_then(Value::as_bool) == Some(true) {
        return SwarmMemberState::Stopped;
    }
    let phase = trimmed_non_empty(entry, &["phase"])
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let desired = trimmed_non_empty(entry, &["desired_state", "desiredState"])
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let wake_mode = trimmed_non_empty(entry, &["wake_mode", "wakeMode"])
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();

    if matches!(phase.as_str(), "killed" | "stopped" | "terminated")
        || matches!(desired.as_str(), "killed" | "stopped")
    {
        SwarmMemberState::Stopped
    } else if matches!(wake_mode.as_str(), "mentions" | "all" | "any")
        || matches!(phase.as_str(), "waiting" | "idle" | "sleeping" | "asleep")
        || matches!(desired.as_str(), "idle" | "sleeping")
    {
        SwarmMemberState::Idle
    } else {
        SwarmMemberState::Working
    }
}

/// Parses `<rootId>/.system_generated/swarm/members.json`.
///
/// Returns `None` if the JSON is malformed or does not contain a `members` object.
pub(crate) fn parse_swarm_members(raw: &str) -> Option<Vec<SwarmMember>> {
    let Value::Object(root) = serde_json::from_str::<Value>(raw).ok()? else {
        return None;
    };
    let members_obj = root.get("members")?.as_object()?;
    let mut members: Vec<SwarmMember> = members_obj
        .iter()
        .filter_map(|(name, value)| {
            let entry = value.as_object()?;
            if name.trim().eq_ignore_ascii_case("coordinator")
                || trimmed_non_empty(entry, &["role"])
                    .is_some_and(|role| role.eq_ignore_ascii_case("coordinator"))
            {
                return None;
            }
            let conversation_id = trimmed_non_empty(entry, &["conversation_id", "conversationId"])
                .filter(|id| is_valid_conversation_id(id))?
                .to_owned();
            let role = {
                let trimmed = name.trim();
                (!trimmed.is_empty())
                    .then_some(trimmed)
                    .or_else(|| trimmed_non_empty(entry, &["role"]))?
                    .to_owned()
            };
            let model = trimmed_non_empty(
                entry,
                &[
                    "applied_model",
                    "appliedModel",
                    "model",
                    "desired_model",
                    "desiredModel",
                ],
            )
            .map(str::to_owned);
            let state = swarm_state_from_entry(entry);
            Some(SwarmMember {
                name: name.clone(),
                conversation_id,
                role,
                model,
                state,
            })
        })
        .collect();
    members.sort_by(|left, right| left.name.cmp(&right.name));
    Some(members)
}
