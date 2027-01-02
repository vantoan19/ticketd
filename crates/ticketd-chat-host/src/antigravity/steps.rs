//! Keep the ACP facts needed to report a Step across partial tool updates.
use agent_client_protocol_schema::v1 as acp;
use serde_json::{Value, json};
use ticketd_core::{
    CHAT_TOOL_OUTPUT_LIMIT, ChatFileDiff, ChatFilePatch, ChatPatch, ChatToolState, recorded_diffs,
};

use crate::step_pictures::{DETAIL_FIELD, SessionPictures, StepPicture, StepPictureKind};
use crate::tool_steps::{CommandFacts, shell_step};
use crate::{
    EventKind, FileChange, FileChangeKind, FileTargets, LineCounts, MAX_PROVIDER_DETAIL_BYTES,
    NativeItemId, NativeTurnId, ProviderDetail, ReadAction, ReadTarget, RunAction, SearchScope,
    SearchTarget, StepAction, ToolEvidence, ToolStatus, ToolStep, WebAction,
};

const COMMAND: &[&str] = &["CommandLine", "command"];
const WORKING_DIRECTORY: &[&str] = &["Cwd", "cwd", "WorkingDirectory"];
const FILE_PATH: &[&str] = &[
    "AbsolutePath",
    "Path",
    "TargetFile",
    "SourcePath",
    "DestinationPath",
    "DirectoryPath",
    "path",
];
const QUERY: &[&str] = &["Query", "Pattern", "query"];
const SEARCH_PATH: &[&str] = &["SearchPath", "DirectoryPath", "path"];
const URL: &[&str] = &["Url", "URL", "url"];
const BROWSER_LABELS: &[&str] = &["element", "label", "selector", "ref", "uid"];
const BROWSER_DIMENSIONS: &[&str] = &["width", "height"];
const MAX_BROWSER_LABEL_BYTES: usize = 256;
const LAUNCH_ROLE: &[&str] = &["Role", "role"];
const LAUNCH_TYPE: &[&str] = &["TypeName", "typeName", "type_name"];
const LAUNCH_PROMPT: &[&str] = &["Prompt", "prompt"];
const MAX_LAUNCH_PROMPT_BYTES: usize = 2048;

/// Whether what Antigravity asks to do stays in the Agent's scratchpad: a file
/// action on paths inside it, or a command that only removes files there. ticketd
/// answers such a request itself. Anything else is the person's to answer.
pub(super) fn stays_in(folder: &std::path::Path, tool: &acp::ToolCallUpdate) -> bool {
    let input = tool.fields.raw_input.as_ref().unwrap_or(&Value::Null);
    match tool.fields.kind {
        Some(acp::ToolKind::Execute) => input_text(input, COMMAND)
            .is_some_and(|command| crate::scratchpad::only_removes_inside(folder, command)),
        Some(
            acp::ToolKind::Read | acp::ToolKind::Edit | acp::ToolKind::Delete | acp::ToolKind::Move,
        ) => {
            let named = FILE_PATH
                .iter()
                .filter_map(|key| input[*key].as_str().map(std::path::Path::new));
            let located = tool
                .fields
                .locations
                .iter()
                .flatten()
                .map(|location| location.path.as_path());
            let mut paths = named.chain(located).peekable();
            paths.peek().is_some() && paths.all(|path| crate::scratchpad::contains(folder, path))
        }
        _ => false,
    }
}
const ALL_FILES_ADDED: &str = "_ticketdAllFilesAdded";
const ADDED_LINES: &str = "_ticketdAddedLines";
const INPUT_FIELDS: &[&[&str]] = &[
    COMMAND,
    WORKING_DIRECTORY,
    FILE_PATH,
    QUERY,
    SEARCH_PATH,
    URL,
    LAUNCH_ROLE,
    LAUNCH_TYPE,
    LAUNCH_PROMPT,
];

pub(crate) fn read_steps(evidence: ToolEvidence<'_>) -> Vec<ToolStep> {
    // The ACP schema can also deserialize positional arrays as structs.
    // Recognize our compact sequence before trying the native object reader.
    if evidence.input.trim_start().starts_with(['"', '['])
        && let Some(step) = read_compact_execute(evidence)
    {
        return vec![step];
    }
    let Ok(tool) = serde_json::from_str::<acp::ToolCall>(evidence.input) else {
        return vec![
            StepAction::Other {
                name: evidence.name.to_owned(),
            }
            .into(),
        ];
    };
    if super::runtime::child_of(&tool.tool_call_id).is_none()
        && tool.name.as_deref() == Some(super::QUESTION_TOOL)
    {
        return Vec::new();
    }
    let input = tool.raw_input.as_ref().unwrap_or(&Value::Null);
    let text = |keys: &[&str]| input_text(input, keys);
    let locations = || {
        if tool.locations.is_empty() {
            FILE_PATH
                .iter()
                .filter_map(|key| input[*key].as_str().map(str::to_owned))
                .collect::<Vec<_>>()
        } else {
            tool.locations
                .iter()
                .map(|item| item.path.to_string_lossy().into_owned())
                .collect()
        }
    };
    let action = match tool.kind {
        acp::ToolKind::Execute => {
            if let Some(command) = text(COMMAND) {
                return vec![shell_step(
                    evidence,
                    command,
                    CommandFacts {
                        working_directory: text(WORKING_DIRECTORY),
                        exit_code: exit_code(&tool),
                        ..CommandFacts::default()
                    },
                )];
            }
            StepAction::Run(RunAction::Command)
        }
        acp::ToolKind::Read => {
            let program = tool.name.as_deref().unwrap_or("");
            if program == "list_dir" || program == "list_directory" {
                StepAction::Read(ReadAction::List(locations()))
            } else {
                StepAction::Read(ReadAction::Files(
                    locations()
                        .into_iter()
                        .map(|path| {
                            let lines = tool
                                .locations
                                .iter()
                                .find(|location| location.path == std::path::Path::new(&path))
                                .and_then(|location| location.line.map(|line| (line, line)));
                            ReadTarget { path, lines }
                        })
                        .collect(),
                ))
            }
        }
        acp::ToolKind::Search => StepAction::Search {
            targets: text(QUERY)
                .map(|query| SearchTarget {
                    query: query.to_owned(),
                    scope: text(SEARCH_PATH).map(|path| SearchScope::Path(path.to_owned())),
                })
                .into_iter()
                .collect(),
            no_matches: evidence.state == ChatToolState::Completed
                && evidence
                    .output
                    .is_none_or(|output| output.trim().is_empty()),
        },
        acp::ToolKind::Move => {
            // ACP can report one location even when the input names both ends.
            let mut targets = Vec::new();
            for path in ["SourcePath", "DestinationPath"]
                .into_iter()
                .filter_map(|key| input[key].as_str().map(str::to_owned))
                .chain(locations())
            {
                if !path.is_empty() && !targets.contains(&path) {
                    targets.push(path);
                }
            }
            StepAction::Edit {
                targets: FileTargets::Paths(targets),
                counts: LineCounts::default(),
            }
        }
        acp::ToolKind::Edit => {
            let diff_paths = || {
                diffs(&tool)
                    .map(|diff| diff.path.to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
            };
            let all_files_added = input[ALL_FILES_ADDED].as_bool().unwrap_or_else(|| {
                let mut diffs = diffs(&tool).peekable();
                diffs.peek().is_some() && diffs.all(|diff| diff.old_text.is_none())
            });
            if all_files_added {
                let targets = diff_paths();
                StepAction::Create {
                    targets: FileTargets::Paths(if targets.is_empty() {
                        locations()
                    } else {
                        targets
                    }),
                    counts: LineCounts {
                        added: input[ADDED_LINES]
                            .as_u64()
                            .and_then(|lines| u32::try_from(lines).ok()),
                        removed: None,
                    },
                }
            } else {
                let targets = locations();
                StepAction::Edit {
                    targets: FileTargets::Paths(if targets.is_empty() {
                        diff_paths()
                    } else {
                        targets
                    }),
                    counts: LineCounts::default(),
                }
            }
        }
        acp::ToolKind::Delete => StepAction::Delete {
            paths: locations(),
            counts: LineCounts::default(),
        },
        acp::ToolKind::Fetch => match text(URL) {
            Some(url) => StepAction::Web(WebAction::Fetch {
                url: url.to_owned(),
            }),
            None => StepAction::Other {
                name: evidence.name.to_owned(),
            },
        },
        acp::ToolKind::Think => return Vec::new(),
        _ if tool.name.as_deref() == Some(super::runtime::LAUNCH_TOOL) => {
            let role = text(LAUNCH_ROLE).map(str::trim).filter(|s| !s.is_empty());
            let kind = text(LAUNCH_TYPE).map(str::trim).filter(|s| !s.is_empty());
            let name = match (role, kind) {
                (Some(role), Some(kind)) => format!("Sub-agent: {role} ({kind})"),
                (Some(role), None) => format!("Sub-agent: {role}"),
                _ => evidence.name.to_owned(),
            };
            StepAction::Other { name }
        }
        _ => StepAction::Other {
            name: evidence.name.to_owned(),
        },
    };
    vec![action.into()]
}

fn input_text<'a>(input: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter().find_map(|key| input[*key].as_str())
}

fn exit_code(tool: &acp::ToolCall) -> Option<i64> {
    tool.raw_output.as_ref()?.get("exit_code")?.as_i64()
}

// An oversized native ToolCall can keep execution evidence in either of these
// shapes. A bare string leaves the most space for exact command text.
#[derive(serde::Deserialize)]
#[serde(untagged)]
enum CompactExecute {
    Command(String),
    WithFacts(Option<String>, Option<String>, Option<i64>),
}

fn read_compact_execute(evidence: ToolEvidence<'_>) -> Option<ToolStep> {
    let (command, working_directory, exit_code) = match serde_json::from_str(evidence.input).ok()? {
        CompactExecute::Command(command) => (Some(command), None, None),
        CompactExecute::WithFacts(command, working_directory, exit_code) => {
            (command, working_directory, exit_code)
        }
    };
    Some(match command {
        Some(command) => shell_step(
            evidence,
            &command,
            CommandFacts {
                working_directory: working_directory.as_deref(),
                exit_code,
                ..CommandFacts::default()
            },
        ),
        None => StepAction::Run(RunAction::CommandUnavailable {
            working_directory,
            exit_code,
        })
        .into(),
    })
}

fn bounded_json(value: &(impl serde::Serialize + ?Sized)) -> Option<String> {
    serde_json::to_string(value)
        .ok()
        .filter(|json| json.len() <= MAX_PROVIDER_DETAIL_BYTES)
}

fn compact_execute(
    command: Option<&str>,
    working_directory: Option<&str>,
    exit_code: Option<i64>,
) -> (String, bool) {
    let exact = command.and_then(bounded_json);
    let retained_command = exact.as_ref().and(command);
    let detail = [
        (working_directory, exit_code),
        (None, exit_code),
        (working_directory, None),
    ]
    .into_iter()
    .filter(|(directory, code)| directory.is_some() || code.is_some())
    .find_map(|(directory, code)| bounded_json(&(retained_command, directory, code)));
    let command_unavailable = exact.is_none();
    (
        detail
            .or(exact)
            .unwrap_or_else(|| "[null,null,null]".to_owned()),
        command_unavailable,
    )
}

pub(super) struct Tool {
    native: acp::ToolCall,
    raw_output: Option<String>,
    content_output: Option<String>,
    files: Vec<FileChange>,
    applied_diffs: Vec<acp::ToolCallContent>,
    pictures: Vec<StepPicture>,
    last_emitted: Option<std::time::Instant>,
    coalesced_output: bool,
}

impl Tool {
    pub(super) fn new(id: acp::ToolCallId) -> Self {
        Self {
            native: acp::ToolCall::new(id, "Tool"),
            raw_output: None,
            content_output: None,
            files: Vec::new(),
            applied_diffs: Vec::new(),
            pictures: Vec::new(),
            last_emitted: None,
            coalesced_output: false,
        }
    }

    #[cfg(test)]
    pub(super) fn from_call(call: acp::ToolCall) -> Self {
        Self::from_call_with_raw_output(call, None, None)
    }

    pub(super) fn from_call_with_raw_output(
        call: acp::ToolCall,
        raw_output: Option<&Value>,
        pictures: Option<&SessionPictures>,
    ) -> Self {
        let update = acp::ToolCallUpdate::from(call);
        let mut tool = Self::new(update.tool_call_id);
        tool.record_pictures(&update.fields, pictures);
        tool.merge(update.fields, raw_output);
        tool
    }

    pub(super) fn record_pictures(
        &mut self,
        update: &acp::ToolCallUpdateFields,
        cache: Option<&SessionPictures>,
    ) {
        let Some(cache) = cache else { return };
        if update.status.unwrap_or(self.native.status) != acp::ToolCallStatus::Completed
            || self.has_verified_picture()
        {
            return;
        }
        let name = update
            .name
            .as_deref()
            .or(self.native.name.as_deref())
            .unwrap_or_default();
        let action = crate::browser_tool_action(name).unwrap_or(name);
        let kind = if matches!(
            action,
            "take_screenshot" | "browser_take_screenshot" | "screenshot"
        ) {
            StepPictureKind::Screenshot
        } else if update.kind.unwrap_or(self.native.kind) == acp::ToolKind::Read {
            StepPictureKind::OpenedImage
        } else {
            StepPictureKind::ToolImage
        };
        let images = update
            .content
            .as_deref()
            .unwrap_or_default()
            .iter()
            .filter_map(|part| match part {
                acp::ToolCallContent::Content(content)
                    if let acp::ContentBlock::Image(image) = &content.content =>
                {
                    Some((image.mime_type == "image/png").then_some(image.data.as_str()))
                }
                _ => None,
            });
        let pictures = cache.record(kind, images);
        if self.pictures.is_empty() || pictures.iter().any(|picture| picture.width.is_some()) {
            self.pictures = pictures;
        }
        if self.pictures.is_empty() && kind == StepPictureKind::Screenshot {
            self.pictures.push(StepPicture::unverified_file(kind));
        }
    }

    fn has_verified_picture(&self) -> bool {
        self.pictures.iter().any(|picture| picture.width.is_some())
    }

    pub(super) fn title(&self) -> &str {
        &self.native.title
    }

    pub(super) fn status(&self) -> acp::ToolCallStatus {
        self.native.status
    }

    pub(super) fn is_execute(&self) -> bool {
        self.native.kind == acp::ToolKind::Execute
    }

    pub(super) fn is_edit(&self) -> bool {
        self.native.kind == acp::ToolKind::Edit
    }

    /// The command line, when it was small enough to keep.
    pub(super) fn command(&self) -> Option<String> {
        input_text(self.native.raw_input.as_ref()?, COMMAND).map(str::to_owned)
    }

    /// The tail of the output the call has reported so far.
    pub(super) fn output(&self) -> Option<&str> {
        self.raw_output
            .as_deref()
            .or(self.content_output.as_deref())
    }

    /// The text the call reported as ACP `content`, when it reported no `rawOutput`.
    pub(super) fn content_output(&self) -> Option<&str> {
        self.raw_output
            .is_none()
            .then_some(self.content_output.as_deref())
            .flatten()
    }

    /// Merges `update` (and an optional pre-taken `raw_output`) into this tool.
    /// Returns `true` when only live output changed while remaining `InProgress`.
    pub(super) fn merge(
        &mut self,
        mut update: acp::ToolCallUpdateFields,
        raw_output: Option<&Value>,
    ) -> bool {
        let status = update.status.unwrap_or(self.native.status);
        let completed = status == acp::ToolCallStatus::Completed;
        let edit = update.kind.unwrap_or(self.native.kind) == acp::ToolKind::Edit;
        let mut non_output_changed = self.native.status != acp::ToolCallStatus::InProgress
            || update
                .status
                .is_some_and(|status| status != self.native.status)
            || update.kind.is_some_and(|kind| kind != self.native.kind)
            || update
                .title
                .as_deref()
                .is_some_and(|title| title != self.native.title)
            || update
                .name
                .as_deref()
                .is_some_and(|name| self.native.name.as_deref() != Some(name));

        if let Some(locations) = &mut update.locations {
            // Location metadata is opaque. The reader only uses the path and line.
            for location in locations.iter_mut() {
                location.meta = None;
                if edit {
                    location.path = edit_path(&location.path.to_string_lossy()).into();
                }
            }
            if *locations != self.native.locations {
                non_output_changed = true;
            }
        }
        if let Some(input) = update.raw_input.take() {
            let before = self.native.raw_input.clone();
            let browser = update
                .name
                .as_deref()
                .or(self.native.name.as_deref())
                .and_then(crate::browser_tool_action)
                .is_some();
            self.merge_input(input, browser, edit);
            if self.native.raw_input != before {
                non_output_changed = true;
            }
        }
        let owned_raw = update.raw_output.take();
        if let Some(output) = raw_output.or(owned_raw.as_ref()) {
            // An update with no output string says nothing about the output so far.
            if let Some(text) = raw_output_str(output) {
                self.raw_output = Some(output_tail(safe_output(text)));
            }
            let next_exit = raw_exit_code(output).map(|code| json!({"exit_code": code}));
            if next_exit != self.native.raw_output {
                non_output_changed = true;
            }
            self.native.raw_output = next_exit;
        }
        if let Some(content) = update.content.take() {
            self.content_output = content_text(&content).map(|text| output_tail(&text));
            let reported: Vec<_> = content
                .into_iter()
                .filter_map(|part| match part {
                    acp::ToolCallContent::Diff(mut diff) => {
                        diff.meta = None;
                        diff.path = edit_path(&diff.path.to_string_lossy()).into();
                        Some(acp::ToolCallContent::Diff(diff))
                    }
                    _ => None,
                })
                .collect();
            let next_files: Vec<_> = reported
                .iter()
                .filter_map(|part| match part {
                    acp::ToolCallContent::Diff(diff) => {
                        Some(file_change(diff, status != acp::ToolCallStatus::Pending))
                    }
                    _ => None,
                })
                .collect();
            if !next_files.is_empty() && next_files != self.files {
                self.files = next_files;
                non_output_changed = true;
            }
            // A completion can omit content altogether. Its earlier proposal is not a receipt.
            if completed && !reported.is_empty() {
                self.applied_diffs = if serde_json::to_vec(&reported)
                    .is_ok_and(|bytes| bytes.len() <= crate::contract::MAX_APPLIED_EDIT_BYTES)
                {
                    reported
                } else {
                    Vec::new()
                };
            }
        }
        self.native.update(update);
        !non_output_changed && self.native.status == acp::ToolCallStatus::InProgress
    }

    pub(super) fn should_coalesce_live_output(&self, now: std::time::Instant) -> bool {
        const LIVE_TOOL_OUTPUT_COALESCE_AFTER_BYTES: usize = 8 * 1024;
        const LIVE_TOOL_OUTPUT_COALESCE_INTERVAL: std::time::Duration =
            std::time::Duration::from_millis(100);
        self.output()
            .is_some_and(|text| text.len() > LIVE_TOOL_OUTPUT_COALESCE_AFTER_BYTES)
            && self.last_emitted.is_some_and(|last| {
                now.saturating_duration_since(last) < LIVE_TOOL_OUTPUT_COALESCE_INTERVAL
            })
    }

    pub(super) fn note_emitted(&mut self, now: std::time::Instant) {
        self.last_emitted = Some(now);
        self.coalesced_output = false;
    }

    pub(super) fn mark_coalesced(&mut self) {
        self.coalesced_output = true;
    }

    pub(super) fn has_coalesced_output(&self) -> bool {
        self.coalesced_output
    }

    pub(super) fn from_brain_call(item_id: String, name: &str, args: &Value) -> Self {
        let lower = name.trim().to_ascii_lowercase();
        let kind = classify_brain_tool(&lower);
        let mut native = acp::ToolCall::new(acp::ToolCallId::new(item_id), name.to_owned())
            .kind(kind)
            .status(acp::ToolCallStatus::InProgress);
        native.name = Some(name.to_owned());

        let mut files = Vec::new();
        if let Some(path) = input_text(args, FILE_PATH).filter(|path| !path.trim().is_empty()) {
            let trimmed = path.trim();
            native.locations = vec![acp::ToolCallLocation::new(trimmed)];
            if kind == acp::ToolKind::Edit {
                let is_write = matches!(lower.as_str(), "write_file" | "write_to_file");
                let overwrite = args.get("Overwrite").and_then(Value::as_bool) == Some(true);
                let change_kind = if is_write && !overwrite {
                    FileChangeKind::Added
                } else {
                    FileChangeKind::Modified
                };
                let removed_lines = (change_kind == FileChangeKind::Added).then_some(0);
                files.push(FileChange {
                    path: trimmed.to_owned(),
                    kind: change_kind,
                    added_lines: None,
                    removed_lines,
                    confirmed: false,
                });
            } else if kind == acp::ToolKind::Delete {
                files.push(FileChange {
                    path: trimmed.to_owned(),
                    kind: FileChangeKind::Deleted,
                    added_lines: None,
                    removed_lines: None,
                    confirmed: false,
                });
            }
        } else if let Some(path) =
            input_text(args, SEARCH_PATH).filter(|path| !path.trim().is_empty())
        {
            native.locations = vec![acp::ToolCallLocation::new(path.trim())];
        }

        let mut tool = Self {
            native,
            raw_output: None,
            content_output: None,
            files,
            applied_diffs: Vec::new(),
            pictures: Vec::new(),
            last_emitted: None,
            coalesced_output: false,
        };
        if !args.is_null() {
            tool.merge_input(
                args.clone(),
                crate::browser_tool_action(name).is_some(),
                false,
            );
        }
        tool
    }

    pub(super) fn complete_from_brain(&mut self, output: &str, failed: bool) {
        self.native.status = if failed {
            acp::ToolCallStatus::Failed
        } else {
            acp::ToolCallStatus::Completed
        };
        if !output.is_empty() {
            self.raw_output = Some(output_tail(output));
        }
    }

    pub(super) fn acp_fingerprint(&self) -> Option<(String, String)> {
        let name = self.native.name.as_deref()?;
        let args = self.native.raw_input.as_ref().unwrap_or(&Value::Null);
        Some(Self::dedup_fingerprint(name, args))
    }

    pub(super) fn dedup_fingerprint(name: &str, args: &Value) -> (String, String) {
        let lower = name.trim().to_ascii_lowercase();
        let kind = classify_brain_tool(&lower);
        let arg_fp = match kind {
            acp::ToolKind::Execute => first_trimmed(args, COMMAND).unwrap_or_default().to_owned(),
            acp::ToolKind::Read | acp::ToolKind::Edit | acp::ToolKind::Delete => {
                first_trimmed(args, FILE_PATH)
                    .or_else(|| first_trimmed(args, SEARCH_PATH))
                    .unwrap_or_default()
                    .to_owned()
            }
            acp::ToolKind::Search => {
                match (first_trimmed(args, QUERY), first_trimmed(args, SEARCH_PATH)) {
                    (Some(query), Some(path)) => format!("{query}\0{path}"),
                    (Some(query), None) => query.to_owned(),
                    (None, Some(path)) => path.to_owned(),
                    (None, None) => String::new(),
                }
            }
            acp::ToolKind::Fetch => first_trimmed(args, URL).unwrap_or_default().to_owned(),
            acp::ToolKind::Move => match (
                first_trimmed(args, &["SourcePath"]),
                first_trimmed(args, &["DestinationPath"]),
            ) {
                (Some(src), Some(dst)) => format!("{src}\0{dst}"),
                (Some(src), None) | (None, Some(src)) => src.to_owned(),
                (None, None) => String::new(),
            },
            _ => canonical_args_fingerprint(args),
        };
        (lower, arg_fp)
    }

    fn merge_input(&mut self, input: Value, browser: bool, edit: bool) {
        let Value::Object(fields) = input else {
            self.native.raw_input = None;
            return;
        };
        let known = self.native.raw_input.get_or_insert_with(|| json!({}));
        if let Value::Object(known) = known {
            for (key, value) in fields.into_iter().filter(|(key, _)| {
                INPUT_FIELDS.iter().any(|keys| keys.contains(&key.as_str()))
                    || (browser
                        && (BROWSER_LABELS.contains(&key.as_str())
                            || BROWSER_DIMENSIONS.contains(&key.as_str())))
            }) {
                match value {
                    Value::String(text) if BROWSER_LABELS.contains(&key.as_str()) => {
                        let label = text.lines().next().unwrap_or_default().trim();
                        known.insert(
                            key,
                            Value::String(truncate_utf8(label, MAX_BROWSER_LABEL_BYTES).to_owned()),
                        );
                    }
                    Value::Number(number)
                        if BROWSER_DIMENSIONS.contains(&key.as_str()) && number.is_u64() =>
                    {
                        known.insert(key, Value::Number(number));
                    }
                    Value::String(text) if LAUNCH_PROMPT.contains(&key.as_str()) => {
                        known.insert(
                            key,
                            Value::String(truncate_utf8(&text, MAX_LAUNCH_PROMPT_BYTES).to_owned()),
                        );
                    }
                    Value::String(text)
                        if text.len() <= MAX_PROVIDER_DETAIL_BYTES
                            && !BROWSER_DIMENSIONS.contains(&key.as_str()) =>
                    {
                        let text = if edit && FILE_PATH.contains(&key.as_str()) {
                            edit_path(&text)
                        } else {
                            text
                        };
                        known.insert(key, Value::String(text));
                    }
                    Value::String(text) if COMMAND.contains(&key.as_str()) => {
                        // Track that the command was supplied even when the text
                        // is too large to keep between partial tool updates.
                        known.insert(key, json!(text.len()));
                    }
                    _ => {
                        known.remove(&key);
                    }
                }
            }
        }
    }

    pub(super) fn changes(&self) -> impl Iterator<Item = FileChange> + '_ {
        self.files.iter().cloned().map(|mut file| {
            file.confirmed = self.status() == acp::ToolCallStatus::Completed;
            file
        })
    }

    pub(super) fn observed(
        &self,
        turn: NativeTurnId,
        declined: bool,
        approval_cancelled: bool,
    ) -> (EventKind, bool) {
        let status = match self.status() {
            _ if declined => ToolStatus::Declined,
            acp::ToolCallStatus::Completed => ToolStatus::Succeeded,
            acp::ToolCallStatus::Failed if approval_cancelled => ToolStatus::FailedAfterInterrupt,
            acp::ToolCallStatus::Failed => ToolStatus::Failed,
            _ => ToolStatus::Running,
        };
        let (detail, command_unavailable) =
            self.detail(status == ToolStatus::Succeeded && !approval_cancelled);
        (
            EventKind::ToolUpdated {
                turn,
                item: NativeItemId::new(self.native.tool_call_id.0.as_ref()),
                title: self.title().to_owned(),
                status,
                output: self
                    .raw_output
                    .iter()
                    .chain(self.content_output.iter())
                    .find(|output| {
                        output.as_str() != UNVERIFIED_IMAGE || !self.has_verified_picture()
                    })
                    .cloned(),
                detail: Some(detail),
            },
            command_unavailable,
        )
    }

    fn detail(&self, applied: bool) -> (ProviderDetail, bool) {
        let mut native = self.native.clone();
        native.content = self
            .files
            .iter()
            .take(32)
            .map(|file| {
                let mut diff = acp::Diff::new(&file.path, "");
                diff.old_text = (file.kind != FileChangeKind::Added).then(String::new);
                acp::ToolCallContent::Diff(diff)
            })
            .collect();

        // The diff preview can omit modifications or be cleared to fit the budget.
        let all_files_added = native.kind == acp::ToolKind::Edit
            && !self.files.is_empty()
            && self
                .files
                .iter()
                .all(|file| file.kind == FileChangeKind::Added);
        if native.kind == acp::ToolKind::Edit {
            let input = native.raw_input.get_or_insert_with(|| json!({}));
            input[ALL_FILES_ADDED] = json!(all_files_added);
            if all_files_added
                && let Some(added) = self.files.iter().try_fold(0u32, |total, file| {
                    file.added_lines.map(|count| total.saturating_add(count))
                })
            {
                input[ADDED_LINES] = json!(added);
            }
        }

        let input = native.raw_input.as_ref().unwrap_or(&Value::Null);
        let command = (native.kind == acp::ToolKind::Execute)
            .then(|| COMMAND.iter().find_map(|key| input.get(*key)))
            .flatten();
        let oversized_command_bytes = command
            .and_then(Value::as_u64)
            .and_then(|bytes| usize::try_from(bytes).ok());
        let mut detail = serde_json::to_string(&native).unwrap_or_default();
        let mut size = detail
            .len()
            .max(oversized_command_bytes.unwrap_or_default());
        if detail.len() > MAX_PROVIDER_DETAIL_BYTES {
            // The event has the title already. Give the reader's evidence this space.
            native.title.clear();
            native.name = native
                .name
                .filter(|name| name.len() <= MAX_PROVIDER_DETAIL_BYTES);
            native.locations.truncate(32);
            detail = serde_json::to_string(&native).unwrap_or_default();
        }
        if all_files_added && detail.len() > MAX_PROVIDER_DETAIL_BYTES {
            // Locations can identify created files without the diff preview.
            native.content.clear();
            detail = serde_json::to_string(&native).unwrap_or_default();
        }
        if detail.len() > MAX_PROVIDER_DETAIL_BYTES {
            native.locations.clear();
            native.content.clear();
            detail = serde_json::to_string(&native).unwrap_or_default();
        }
        let mut command_unavailable = false;
        if native.kind == acp::ToolKind::Execute
            && (detail.len() > MAX_PROVIDER_DETAIL_BYTES || oversized_command_bytes.is_some())
        {
            if let Some(command) = command {
                (detail, command_unavailable) = compact_execute(
                    command.as_str(),
                    input_text(input, WORKING_DIRECTORY),
                    exit_code(&native),
                );
            } else {
                detail =
                    serde_json::to_string(&acp::ToolCall::new("", "").kind(acp::ToolKind::Execute))
                        .unwrap_or_default();
            }
        }
        if detail.len() > MAX_PROVIDER_DETAIL_BYTES {
            detail.clear();
        }
        if applied
            && !self.pictures.is_empty()
            && let Ok(Value::Object(mut object)) = serde_json::from_str(&detail)
        {
            object.insert(DETAIL_FIELD.to_owned(), json!(self.pictures));
            let with_pictures = Value::Object(object).to_string();
            if with_pictures.len() <= MAX_PROVIDER_DETAIL_BYTES {
                size = size.saturating_add(with_pictures.len().saturating_sub(detail.len()));
                detail = with_pictures;
            }
        }
        if applied
            && !self.applied_diffs.is_empty()
            && let Ok(Value::Object(mut object)) = serde_json::from_str(&detail)
        {
            object.insert(
                "ticketd_applied_diffs".to_owned(),
                json!(self.applied_diffs),
            );
            let with_diffs = Value::Object(object).to_string();
            if with_diffs.len() <= crate::contract::MAX_APPLIED_EDIT_BYTES {
                // Adding recorded edits must not hide truncation of the Step preview.
                size = size.saturating_add(with_diffs.len().saturating_sub(detail.len()));
                detail = with_diffs;
            }
        }
        (
            ProviderDetail::from_compacted_tool_input("tool_call", detail, size),
            command_unavailable,
        )
    }
}

pub(crate) fn read_patches(input: &str) -> Vec<ChatFilePatch> {
    let Ok(mut detail) = serde_json::from_str::<Value>(input) else {
        return Vec::new();
    };
    let Some(evidence) = detail.get_mut("ticketd_applied_diffs") else {
        return Vec::new();
    };
    let evidence: Vec<acp::ToolCallContent> =
        serde_json::from_value(evidence.take()).unwrap_or_default();
    evidence
        .into_iter()
        .filter_map(|part| {
            let acp::ToolCallContent::Diff(diff) = part else {
                return None;
            };
            Some(file_patch(diff))
        })
        .collect()
}

pub(super) fn proposed_edits(content: &[acp::ToolCallContent]) -> Vec<ChatFileDiff> {
    if !serde_json::to_vec(content)
        .is_ok_and(|bytes| bytes.len() <= crate::contract::MAX_PROPOSED_EDIT_BYTES)
    {
        return Vec::new();
    }
    content
        .iter()
        .filter_map(|part| match part {
            acp::ToolCallContent::Diff(diff) => Some(file_patch(diff.clone())),
            _ => None,
        })
        .map(|patch| {
            let (mut views, incomplete) = recorded_diffs(&patch.path, &[patch.change]);
            let view = views.pop()?;
            (!incomplete && !patch.path.trim().is_empty() && !view.binary && !view.baseline_missing)
                .then_some(view)
        })
        .collect::<Option<Vec<_>>>()
        .unwrap_or_default()
}

fn file_patch(diff: acp::Diff) -> ChatFilePatch {
    ChatFilePatch {
        path: edit_path(&diff.path.to_string_lossy()),
        change: match diff.old_text {
            Some(before) => ChatPatch::Snapshot {
                before,
                after: diff.new_text,
            },
            None => ChatPatch::Added(diff.new_text),
        },
    }
}

fn edit_path(path: &str) -> String {
    // ACP spells the same drive path as a verbatim Windows path or as /C:/...
    let drive = path
        .strip_prefix(r"\\?\")
        .or_else(|| path.strip_prefix('/'))
        .unwrap_or(path);
    if matches!(drive.as_bytes(), [letter, b':', b'/' | b'\\', ..] if letter.is_ascii_alphabetic())
    {
        drive.replace('/', "\\")
    } else {
        path.to_owned()
    }
}

fn diffs(tool: &acp::ToolCall) -> impl Iterator<Item = &acp::Diff> {
    tool.content.iter().filter_map(|item| match item {
        acp::ToolCallContent::Diff(diff) => Some(diff),
        _ => None,
    })
}

fn file_change(diff: &acp::Diff, count_lines: bool) -> FileChange {
    let created = diff.old_text.is_none();
    FileChange {
        path: diff.path.to_string_lossy().into_owned(),
        kind: if created {
            FileChangeKind::Added
        } else {
            FileChangeKind::Modified
        },
        added_lines: (created && count_lines)
            .then(|| u32::try_from(diff.new_text.lines().count()).unwrap_or(u32::MAX)),
        removed_lines: created.then_some(0),
        confirmed: false,
    }
}

/// What a `rawOutput` says. The recordings show `{output, exit_code}`; the camel-case
/// `combinedOutput` / `exitCode` of the harness's schema are read as well.
pub(super) struct RawFacts {
    pub(super) output: Option<String>,
    pub(super) exit_code: Option<i64>,
}

fn raw_output_str(raw: &Value) -> Option<&str> {
    raw.as_str()
        .or_else(|| raw["output"].as_str())
        .or_else(|| raw["combinedOutput"].as_str())
}

fn raw_exit_code(raw: &Value) -> Option<i64> {
    raw["exit_code"]
        .as_i64()
        .or_else(|| raw["exitCode"].as_i64())
}

pub(super) fn raw_facts(raw: &Value) -> RawFacts {
    RawFacts {
        output: raw_output_str(raw).map(safe_output).map(str::to_owned),
        exit_code: raw_exit_code(raw),
    }
}

/// The text parts of an update's `content`, joined. Whole: a task log is told what grew,
/// which a tail of fixed length cannot show once the output is longer than it.
pub(super) fn content_text(content: &[acp::ToolCallContent]) -> Option<String> {
    let texts: Vec<_> = content
        .iter()
        .filter_map(|part| match part {
            acp::ToolCallContent::Content(content)
                if let acp::ContentBlock::Text(text) = &content.content =>
            {
                Some(safe_output(&text.text))
            }
            _ => None,
        })
        .collect();
    (!texts.is_empty()).then(|| texts.join("\n"))
}

const UNVERIFIED_IMAGE: &str = "Antigravity did not provide a verified image preview.";

fn safe_output(text: &str) -> &str {
    // ACP reports offloads as text, with no independent source authorization.
    if text.contains("[Resource offloaded to file:") {
        UNVERIFIED_IMAGE
    } else {
        text
    }
}

fn output_tail(output: &str) -> String {
    // Keep the preceding character so the workspace still records a truncated
    // output and cuts it at the same UTF-8 boundary as the unabridged output.
    let mut start = output.len().saturating_sub(CHAT_TOOL_OUTPUT_LIMIT + 1);
    while !output.is_char_boundary(start) {
        start -= 1;
    }
    output[start..].to_owned()
}

pub(super) fn is_permission_gated_brain_tool(name: &str) -> bool {
    matches!(
        classify_brain_tool(&name.trim().to_ascii_lowercase()),
        acp::ToolKind::Execute | acp::ToolKind::Edit | acp::ToolKind::Delete | acp::ToolKind::Move
    )
}

fn classify_brain_tool(lower_name: &str) -> acp::ToolKind {
    match lower_name {
        "run_command" | "command" | "shell" | "bash" => acp::ToolKind::Execute,
        "read_file" | "view_file" | "view_file_outline" | "view_code_item" | "list_dir"
        | "list_directory" => acp::ToolKind::Read,
        "write_file"
        | "write_to_file"
        | "edit_file"
        | "replace_file_content"
        | "multi_replace_file_content" => acp::ToolKind::Edit,
        "delete_file" | "remove_file" => acp::ToolKind::Delete,
        "grep_search" | "find_by_name" | "search_files" | "glob" | "search_web" => {
            acp::ToolKind::Search
        }
        "read_url_content" | "fetch_url" | "web_fetch" => acp::ToolKind::Fetch,
        _ => acp::ToolKind::Other,
    }
}

fn first_trimmed<'a>(args: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter()
        .find_map(|key| args.get(*key).and_then(Value::as_str))
        .map(str::trim)
        .filter(|text| !text.is_empty())
}

fn canonical_args_fingerprint(value: &Value) -> String {
    fn normalize(value: &Value) -> Value {
        match value {
            Value::String(text) => Value::String(text.trim().to_owned()),
            Value::Array(items) => Value::Array(items.iter().map(normalize).collect()),
            Value::Object(map) => {
                let ordered: std::collections::BTreeMap<String, Value> = map
                    .iter()
                    .filter(|(_, item)| !item.is_null())
                    .map(|(key, item)| (key.clone(), normalize(item)))
                    .collect();
                Value::Object(ordered.into_iter().collect())
            }
            other => other.clone(),
        }
    }
    if value.is_null() {
        return String::new();
    }
    serde_json::to_string(&normalize(value)).unwrap_or_default()
}

fn truncate_utf8(text: &str, max_bytes: usize) -> &str {
    if text.len() <= max_bytes {
        return text;
    }
    let mut end = max_bytes;
    while !text.is_char_boundary(end) {
        end = end.saturating_sub(1);
    }
    &text[..end]
}

#[cfg(test)]
mod browser_tests {
    use super::*;

    #[test]
    fn browser_arguments_survive_acp_capture_with_only_bounded_display_fields() {
        let capture = |name| {
            let call = serde_json::from_value(json!({
                "toolCallId": "browser-call",
                "title": "Use the browser",
                "name": name,
                "status": "in_progress",
                "rawInput": {
                    "element": "Pay €98.00\nAgent context",
                    "selector": "é".repeat(MAX_BROWSER_LABEL_BYTES),
                    "ref": "e45",
                    "width": 390,
                    "height": 844,
                    "text": "private typed text"
                }
            }))
            .expect("ACP tool call");
            let (detail, _) = Tool::from_call(call).detail(false);
            serde_json::from_str::<Value>(detail.payload()).expect("stored tool details")
        };
        let saved = capture("mcp__playwright__browser_click");
        assert_eq!(saved["name"], "mcp__playwright__browser_click");
        let input = &saved["rawInput"];
        assert_eq!(input["element"], "Pay €98.00");
        assert_eq!(
            input["selector"].as_str().map(str::len),
            Some(MAX_BROWSER_LABEL_BYTES)
        );
        assert_eq!(input["ref"], "e45");
        assert_eq!(
            (input["width"].as_u64(), input["height"].as_u64()),
            (Some(390), Some(844))
        );
        assert!(input.get("text").is_none());
        assert!(
            capture("mcp__figma__get_variables")["rawInput"]
                .get("element")
                .is_none()
        );
    }
}
