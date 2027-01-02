//! ticketd's own tool for a Codex agent: it runs the bundled `ticketd` command line in
//! ticketd's process space and returns what it printed. Codex's sandbox and its
//! permission questions are not involved.
//!
//! It comes in two widths. An unattended run has every command (`ticketd`), so it can
//! read and change tickets, Documents and Activities with its shell off and its files
//! read-only (#387). A person's own Chat has the Design commands only (`ticketd_design`,
//! ADR 0081): the request the person sent is the permission, and core still decides
//! what may be saved.
//!
//! The agent chooses the arguments and nothing else: the program is the one ticketd
//! found, the arguments go in as an array (no shell), the working directory is the
//! Chat's folder, and the environment is what a Claude Code agent's shell gets (the
//! run's and the Chat's IDs and the session proof, so the caller is the same one). The CLI has no
//! argument that selects another Workspace except `restore-workspace`, which is
//! refused here.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use serde_json::{Value, json};
use ticketd_core::{ChatProgramMarks, DESIGN_TOOL, DesignCommand, ManagedWorktreeUse};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::{Semaphore, TryAcquireError};
use tokio::time::timeout;

use crate::OpenRequest;
use crate::json_rpc::Response;
use crate::stdio::{Process, Serving, command, opening_chat_marks, opening_worktree_use};

/// The request Codex sends to run a tool the client declared on `thread/start`.
pub(super) const CALL_METHOD: &str = "item/tool/call";
pub(super) const NAME: &str = "ticketd";

/// Which commands the tool runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Scope {
    /// Every command: an unattended run, and a Chat taken over from one.
    Everything,
    /// `ticketd design …`: a person's own Chat.
    Design,
}

impl Scope {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Everything => NAME,
            Self::Design => DESIGN_TOOL,
        }
    }
}

/// What the person's Chat tool is for, in the words its Agent reads. It is all the Agent
/// is told about it: ticketd sends no instructions of its own into a person's Chat.
pub(crate) fn design_description() -> String {
    format!(
        "Run one of ticketd's Design commands for this Chat, without a permission question. \
         `arguments` are what would follow `ticketd design`, one string each, the command \
         first, for example [\"open\", \"ARTIFACT_ID\"] or [\"save\", \"ARTIFACT_ID\"]. The \
         commands are {}. Use this tool instead of running `ticketd design …` in a shell.",
        DesignCommand::verbs().join(", ")
    )
}

const MAX_ARGUMENTS: usize = 64;
const MAX_ARGUMENT_BYTES: usize = 64 * 1024;
const MAX_STDIN_BYTES: usize = 1024 * 1024;
const MAX_OUTPUT_BYTES: usize = 256 * 1024;
const MAX_IN_FLIGHT: usize = 4;
const RUN_TIMEOUT: Duration = Duration::from_secs(120);
const CLOSED: &str = "the Codex runtime is closed";

/// What the agent is told in the thread's developer instructions.
pub(super) const INSTRUCTIONS: &str = "ticketd tool for this run: you have no shell command \
for ticketd. To read or change tickets, Documents, Activities and Plans, call the `ticketd` \
tool. Its `arguments` are the arguments you would give the `ticketd` command, one string each \
(for example [\"skills\", \"get\", \"chat\"] or [\"show\", \"T-1\"]); its `stdin` is the text a \
command reads where its guide says `-` (for example `--body-file -`). Wherever the ticketd \
context or guide tells you to run a `ticketd` command, call the tool with those arguments \
instead. Never run `ticketd` in a shell command.";

/// The dynamic tool declared on `thread/start`.
pub(super) fn spec(scope: Scope) -> Value {
    let description = match scope {
        Scope::Everything => "Run the ticketd command line against this run's ticketd Workspace \
                              and return its output. Use it to read and change tickets, \
                              Documents, Activities and Plans."
            .to_owned(),
        Scope::Design => design_description(),
    };
    json!({
        "type": "function",
        "name": scope.name(),
        "description": description,
        "inputSchema": {
            "type": "object",
            "properties": {
                "arguments": {
                    "type": "array",
                    "items": {"type": "string"},
                    "minItems": 1,
                    "description": "The ticketd command's arguments, one string each, \
                                    without the program name."
                },
                "stdin": {
                    "type": "string",
                    "description": "Text for a command that reads standard input (`-`)."
                }
            },
            "required": ["arguments"],
            "additionalProperties": false
        }
    })
}

/// Everything the tool needs to run the CLI for one session.
#[derive(Debug)]
pub(super) struct TicketTool {
    scope: Scope,
    cli: PathBuf,
    /// The Chat's folder.
    working_directory: PathBuf,
    worktree_use: Option<ManagedWorktreeUse>,
    /// The command runs in a process group of its own, so it is marked like the Harness.
    marks: Option<ChatProgramMarks>,
    chat_id: String,
    /// `None` for a Chat the person took over from a run.
    run_id: Option<String>,
    secret: Option<ticketd_core::app_channel::SessionSecret>,
    /// Where `ticketd` puts the working files a command makes.
    scratchpad: Option<PathBuf>,
    slots: Arc<Semaphore>,
    /// Orders closing the slots with creating a child process.
    spawning: Mutex<()>,
}

struct Call {
    arguments: Vec<String>,
    stdin: Option<String>,
}

/// Checks the agent's tool input, which is untrusted.
fn parse(scope: Scope, input: &Value) -> Result<Call, String> {
    let fields = input.as_object().ok_or("the input must be an object")?;
    if let Some(unknown) = fields
        .keys()
        .find(|key| !["arguments", "stdin"].contains(&key.as_str()))
    {
        return Err(format!("unknown field `{unknown}`"));
    }
    let list = fields
        .get("arguments")
        .and_then(Value::as_array)
        .ok_or("`arguments` must be a list of strings")?;
    if list.is_empty() || list.len() > MAX_ARGUMENTS {
        return Err(format!("give 1 to {MAX_ARGUMENTS} arguments"));
    }
    let arguments = list
        .iter()
        .map(|argument| match argument.as_str() {
            Some(text) if text.len() <= MAX_ARGUMENT_BYTES && !text.contains('\0') => {
                Ok(text.to_owned())
            }
            _ => Err("each argument must be a string without NUL under 64 KiB".to_owned()),
        })
        .collect::<Result<Vec<_>, _>>()?;
    if scope == Scope::Design {
        design_only(&arguments)?;
    }
    // The first argument is the subcommand: `ticketd` has no option that comes first
    // and changes what it acts on.
    match (arguments[0].as_str(), arguments.get(1).map(String::as_str)) {
        ("restore-workspace", _) => {
            return Err(
                "`restore-workspace` replaces the Workspace and is not available to an agent"
                    .into(),
            );
        }
        ("skills", Some("install")) => {
            return Err(
                "`skills install` writes outside this step and is not available to an agent".into(),
            );
        }
        _ => {}
    }
    let stdin = match fields.get("stdin") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) if text.len() <= MAX_STDIN_BYTES => Some(text.clone()),
        Some(_) => return Err("`stdin` must be a string under 1 MiB".into()),
    };
    Ok(Call { arguments, stdin })
}

/// The Design tool takes a verb of the family and nothing that could point the command
/// somewhere else.
fn design_only(arguments: &[String]) -> Result<(), String> {
    let verbs = DesignCommand::verbs();
    if !verbs.contains(&arguments[0].as_str()) {
        return Err(format!(
            "give a Design command first: {}. Run other commands in the shell.",
            verbs.join(", ")
        ));
    }
    if arguments.iter().any(|argument| {
        let option = argument.split('=').next().unwrap_or_default();
        DesignCommand::REFUSED_OPTIONS.contains(&option)
    }) {
        return Err("the Workspace cannot be chosen".into());
    }
    Ok(())
}

fn response(success: bool, text: String) -> Value {
    json!({"success": success, "contentItems": [{"type": "inputText", "text": text}]})
}

/// `text` cut to `MAX_OUTPUT_BYTES` at a character boundary.
fn bounded(text: &str) -> String {
    if text.len() <= MAX_OUTPUT_BYTES {
        return text.to_owned();
    }
    let mut end = MAX_OUTPUT_BYTES;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\n[output cut at {MAX_OUTPUT_BYTES} bytes]", &text[..end])
}

impl TicketTool {
    /// The tool of the session `request` opens; `None` without the ticketd CLI.
    pub(super) fn of(scope: Scope, request: &OpenRequest) -> Option<Self> {
        Some(Self {
            scope,
            cli: request.ticketd_cli.clone()?,
            working_directory: request.working_directory.clone(),
            worktree_use: opening_worktree_use(),
            marks: opening_chat_marks(),
            chat_id: request.chat_id.clone(),
            run_id: request.unattended.as_ref().map(|run| run.run_id.clone()),
            secret: request.secret,
            scratchpad: request.scratchpad.clone(),
            slots: Arc::new(Semaphore::new(MAX_IN_FLIGHT)),
            spawning: Mutex::new(()),
        })
    }

    pub(super) fn name(&self) -> &'static str {
        self.scope.name()
    }

    /// Reserves capacity before the reader hands the answer to a task.
    pub(super) fn answer(self: &Arc<Self>, id: Value, input: Value) -> Response {
        match Arc::clone(&self.slots).try_acquire_owned() {
            Ok(slot) => {
                let tool = Arc::clone(self);
                Response::Deferred(Box::pin(async move {
                    let _slot = slot;
                    json!({"id": id, "result": tool.run(&input).await})
                }))
            }
            Err(error) => {
                let reason = match error {
                    TryAcquireError::Closed => CLOSED,
                    TryAcquireError::NoPermits => {
                        "the tool is busy. Wait for a call to finish and try again."
                    }
                };
                let result = response(false, self.problem(reason));
                Response::Immediate(json!({"id": id, "result": result}))
            }
        }
    }

    pub(super) fn close(&self) {
        let _spawning = self.spawning.lock().unwrap_or_else(PoisonError::into_inner);
        self.slots.close();
    }

    /// Runs the CLI for one tool call and returns the `DynamicToolCallResponse`.
    /// Anything wrong with the input or the process is the agent's answer, not an
    /// error of the protocol.
    async fn run(&self, input: &Value) -> Value {
        let call = match parse(self.scope, input) {
            Ok(call) => call,
            Err(reason) => return response(false, self.problem(&reason)),
        };
        match self.execute(call).await {
            Ok(done) => done,
            Err(reason) => response(false, self.problem(&reason)),
        }
    }

    fn problem(&self, reason: &str) -> String {
        format!("{} tool: {reason}", self.name())
    }

    async fn execute(&self, call: Call) -> Result<Value, String> {
        let family = (self.scope == Scope::Design).then_some("design");
        let arguments: Vec<&str> = family
            .into_iter()
            .chain(call.arguments.iter().map(String::as_str))
            .collect();
        let serving = Serving::Chat {
            chat_id: &self.chat_id,
            run_id: self.run_id.as_deref(),
            ticketd_cli: None,
            secret: self.secret,
            scratchpad: self.scratchpad.as_deref(),
        };
        let mut process = command(&self.cli, &arguments, serving);
        process.current_dir(&self.working_directory);
        let mut child = {
            let _spawning = self.spawning.lock().unwrap_or_else(PoisonError::into_inner);
            if self.slots.is_closed() {
                return Err(CLOSED.to_owned());
            }
            Process::spawn(process, self.worktree_use.as_ref(), self.marks.as_ref())
        }
        .map_err(|error| format!("could not start the ticketd command line: {error}"))?;
        let raw_child = child.child().map_err(|error| error.to_string())?;
        let missing = || "the ticketd command line has no standard streams".to_owned();
        let mut stdin = raw_child.stdin();
        let mut stdout = raw_child.stdout().ok_or_else(missing)?;
        let mut stderr = raw_child.stderr().ok_or_else(missing)?;
        // Written from its own task: a command that prints before it reads cannot
        // stall on a full pipe. Dropping the pipe ends the command's input.
        let input = call.stdin.unwrap_or_default();
        tokio::spawn(async move {
            if let Some(stdin) = stdin.as_mut() {
                let _ = stdin.write_all(input.as_bytes()).await;
            }
        });
        let mut stdout_bytes = Vec::new();
        let mut stderr_bytes = Vec::new();
        // On the deadline, the child owner requests termination and retains the
        // worktree protection until exit is observed.
        let (status, _, _) = timeout(RUN_TIMEOUT, async {
            tokio::try_join!(
                child.exit_status(),
                stdout.read_to_end(&mut stdout_bytes),
                stderr.read_to_end(&mut stderr_bytes),
            )
        })
        .await
        .map_err(|_| format!("the command took over {} seconds", RUN_TIMEOUT.as_secs()))?
        .map_err(|error| format!("the command could not be read: {error}"))?;
        let mut text = String::from_utf8_lossy(&stdout_bytes).into_owned();
        let errors = String::from_utf8_lossy(&stderr_bytes);
        if !errors.trim().is_empty() {
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            text.push_str(&errors);
        }
        if !status.success() {
            text.push_str(&format!("\n[{status}]"));
        }
        Ok(response(status.success(), bounded(&text)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refused(input: Value) -> String {
        refused_in(Scope::Everything, input)
    }

    fn refused_in(scope: Scope, input: Value) -> String {
        match parse(scope, &input) {
            Ok(_) => panic!("{input} should be refused"),
            Err(reason) => reason,
        }
    }

    #[test]
    fn the_agent_chooses_arguments_and_stdin_only() {
        let call = parse(
            Scope::Everything,
            &json!({"arguments": ["show", "T-1"], "stdin": "body"}),
        )
        .unwrap();
        assert_eq!(call.arguments, ["show", "T-1"]);
        assert_eq!(call.stdin.as_deref(), Some("body"));
        assert!(
            parse(Scope::Everything, &json!({"arguments": ["list"]}))
                .unwrap()
                .stdin
                .is_none()
        );

        refused(json!({"arguments": ["list"], "cwd": "/"}));
        refused(json!({"arguments": ["list"], "program": "sh"}));
        refused(json!({"arguments": "list"}));
        refused(json!({"arguments": []}));
        refused(json!({"arguments": ["list", 7]}));
        refused(json!({"arguments": ["list\0"]}));
        refused(json!({"arguments": ["list"], "stdin": 3}));
        refused(json!("show T-1"));
        refused(json!({"arguments": vec!["x"; MAX_ARGUMENTS + 1]}));
    }

    #[test]
    fn what_would_leave_the_runs_workspace_or_the_step_is_refused() {
        for input in [
            json!({"arguments": ["restore-workspace", "backup.db"]}),
            json!({"arguments": ["restore-workspace", "backup.db", "--target", "x.db"]}),
            json!({"arguments": ["skills", "install"]}),
        ] {
            assert!(refused(input).contains("not available to an agent"));
        }
        assert!(
            parse(
                Scope::Everything,
                &json!({"arguments": ["skills", "get", "chat"]})
            )
            .is_ok()
        );
    }

    #[test]
    fn chat_link_unlink_and_links_commands_are_permitted() {
        for arguments in [
            vec!["chat", "link", "T-KQ1"],
            vec!["chat", "link", "--plan", "plan-1"],
            vec!["chat", "link", "--document", "doc-1"],
            vec!["chat", "link", "--project", "proj-1"],
            vec!["chat", "unlink", "T-KQ1"],
            vec!["chat", "unlink", "--plan", "plan-1"],
            vec!["chat", "links"],
        ] {
            let call = parse(Scope::Everything, &json!({"arguments": arguments})).unwrap();
            assert_eq!(call.arguments, arguments);
        }
    }

    #[test]
    fn the_declared_tool_takes_the_same_input_it_checks() {
        let spec = spec(Scope::Everything);
        assert_eq!(spec["name"], NAME);
        assert_eq!(spec["inputSchema"]["required"], json!(["arguments"]));
        assert_eq!(spec["inputSchema"]["additionalProperties"], json!(false));
    }

    #[test]
    fn the_persons_tool_takes_design_commands_only() {
        for arguments in [
            json!(["open", "artifact-1"]),
            json!(["save", "artifact-1", "--note", "Bigger total"]),
            json!([
                "reply",
                "artifact-1",
                "--comment",
                "c",
                "--text",
                "Done: --workspace stays"
            ]),
        ] {
            assert!(parse(Scope::Design, &json!({ "arguments": arguments })).is_ok());
        }
        for arguments in [
            json!(["show", "T-1"]),
            json!(["design", "open", "artifact-1"]),
            json!(["--help"]),
            json!(["restore-workspace", "backup.db"]),
        ] {
            let why = refused_in(Scope::Design, json!({ "arguments": arguments }));
            assert!(why.contains("give a Design command first"), "{why}");
        }
        for option in ["--workspace", "--workspace=/x", "--target"] {
            let why = refused_in(
                Scope::Design,
                json!({"arguments": ["open", "artifact-1", option]}),
            );
            assert!(why.contains("cannot be chosen"), "{why}");
        }
        refused_in(Scope::Design, json!({"arguments": ["open"], "env": {}}));
    }

    #[test]
    fn the_persons_tool_is_named_and_described_for_designs() {
        let spec = spec(Scope::Design);
        assert_eq!(spec["name"], "ticketd_design");
        assert_eq!(spec["inputSchema"]["additionalProperties"], json!(false));
        let description = spec["description"].as_str().unwrap();
        assert!(description.contains("open, save"), "{description}");
    }

    /// Runs this test program as the "CLI": its arguments are real, and so are its
    /// exit status and output streams.
    fn tool() -> TicketTool {
        TicketTool {
            scope: Scope::Everything,
            cli: std::env::current_exe().unwrap(),
            working_directory: std::env::temp_dir(),
            worktree_use: None,
            marks: None,
            chat_id: "chat-1".into(),
            run_id: Some("run-1".into()),
            secret: None,
            scratchpad: None,
            slots: Arc::new(Semaphore::new(MAX_IN_FLIGHT)),
            spawning: Mutex::new(()),
        }
    }

    #[tokio::test]
    async fn a_command_that_succeeds_returns_its_output() {
        let done = tool().run(&json!({"arguments": ["--list"]})).await;
        assert_eq!(done["success"], json!(true));
        let text = done["contentItems"][0]["text"].as_str().unwrap();
        assert!(
            text.contains("a_command_that_succeeds_returns_its_output"),
            "{text}"
        );
    }

    #[tokio::test]
    async fn a_command_that_fails_says_so_with_its_message() {
        let done = tool().run(&json!({"arguments": ["--no-such-flag"]})).await;
        assert_eq!(done["success"], json!(false));
        assert!(
            done["contentItems"][0]["text"]
                .as_str()
                .unwrap()
                .contains("[exit")
        );
    }

    #[tokio::test]
    async fn a_missing_program_is_the_agents_answer_not_a_crash() {
        let missing = TicketTool {
            cli: PathBuf::from("/no/such/ticketd"),
            ..tool()
        };
        let done = missing.run(&json!({"arguments": ["list"]})).await;
        assert_eq!(done["success"], json!(false));
    }

    #[test]
    fn long_output_is_cut_on_a_character_boundary() {
        let long = "é".repeat(MAX_OUTPUT_BYTES);
        let cut = bounded(&long);
        assert!(cut.len() < long.len());
        assert!(cut.ends_with("bytes]"));
    }
}
