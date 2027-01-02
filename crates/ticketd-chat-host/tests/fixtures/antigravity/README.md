# Antigravity ACP recordings

These fixtures record the official agy 1.5.15 Apple silicon binary over ACP
stdio. The binary ran with a disposable profile and external network access
denied. For authenticated cases, a synthetic Gemini API key and a loopback
model endpoint let the native server open a Session, request tool permission
and complete Prompts. The model text, prompts and shell commands are fixture inputs.

Each line contains one JSON-RPC frame under `client` or `server`. Host paths
and process-generated Session and tool call IDs have been replaced with stable
fixture values. The three mode and resume recordings share a Session ID across
process restarts.

- `signed-out.jsonl` captures the unauthenticated session error.
- `prompt.jsonl` captures a basic Prompt and its updates.
- `question.jsonl` shows that agy 1.5.15 presents a question as a native message
  with numbered answers, followed by a Prompt reply.
- `overlapping-prompts.jsonl` shows two prompt replies and notifications
  carrying the Session ID.
- `session-modes.jsonl` captures the initial config and the server's confirmation
  of the three mode choices.
- `resume-full-access.jsonl` resumes that Session in a process launched with the
  native Full access flag. The shell Prompt runs without an ACP approval request.
- `resume-own-settings.jsonl` resumes again without the flag. The server asks
  for shell approval, which the probe cancels.
- `resume-missing-session.jsonl` captures the resume error from a different
  disposable profile that has no history for the Session.

The captures do not establish signed-in account behavior, persistent approval
scope, or shell environment propagation inside agy's sandbox.

`background_execute.jsonl` is not a recording of a background command. It reuses
`prompt.jsonl`'s startup and the `run_command` frame shape of `resume-full-access.jsonl`
(`rawOutput` is `{output, exit_code}`), and scripts a command that is still `in_progress`
when the agent speaks, then keeps reporting after the Prompt's reply. agy was not run for it.

`background_command.jsonl`, `background_command_failed.jsonl`, `background_child.jsonl`,
`background_interrupted.jsonl` and `background_runtime_loss.jsonl` are the same kind of
fixture for the whole-host tests (`host_script/antigravity_background.rs`): the handshake
of `sub_agent_stop.jsonl` followed by scripted `execute` updates. They are not live
recordings of agy.

`no_asking_mode.jsonl` is not a recording: the handshake of `host_prompt.jsonl` from an agy
that offers no `default` mode, for a switch that cannot open in the mode that asks first.
