//! Backgrounded `execute` calls. Antigravity names no background task: a command the
//! agent started and then moved on from stays an `in_progress` `execute` call, and its
//! output and completion arrive as `tool_call_update`s, possibly after the Prompt has
//! replied. This tracks those calls across Prompts, so the host hears of them as
//! background tasks. It cannot stop one: ACP has only `session/cancel`, which ends
//! everything.
use std::collections::HashMap;

use agent_client_protocol_schema::v1 as acp;
use serde_json::Value;

use crate::{
    BackgroundTaskEnd, BackgroundTaskKind, BackgroundTaskOutcome, BackgroundTaskOutputDelta,
    BackgroundTaskStart, EventKind, NativeBackgroundTaskId, NativeItemId, NativeSubAgentId,
};

use super::runtime::child_of;
use super::steps::{Tool, raw_facts};

/// What moved the planner on, and so left the `execute` calls still running behind it.
pub(super) enum Advance<'a> {
    /// Words, thoughts or a plan: only the main agent's.
    Main,
    /// A new tool call by this caller (`None`: the main agent); it is not itself behind.
    Call {
        caller: Option<&'a str>,
        call: &'a acp::ToolCallId,
    },
}

struct Execute {
    owner: Option<String>,
    command: Option<String>,
    /// The planner moved on while it ran: it is a background task from now on.
    background: bool,
    /// Bytes of output already told. `rawOutput.output` is the whole output so far.
    told: usize,
    /// The last exit code any update reported: a final status may come without one.
    exit_code: Option<i64>,
}

#[derive(Default)]
pub(super) struct Executes {
    calls: HashMap<acp::ToolCallId, Execute>,
}

impl Executes {
    pub(super) fn tracks(&self, id: &acp::ToolCallId) -> bool {
        self.calls.contains_key(id)
    }

    /// Take in an update to a tool call, merged into `tool` when a Prompt is running.
    /// Updates after the Prompt have no `tool`: only a task already known is followed.
    pub(super) fn observe(
        &mut self,
        id: &acp::ToolCallId,
        status: Option<acp::ToolCallStatus>,
        tool: Option<&Tool>,
        raw: Option<&Value>,
        content: Option<String>,
        events: &mut Vec<EventKind>,
    ) {
        let status = status.or_else(|| tool.map(Tool::status));
        let finished = matches!(
            status,
            Some(acp::ToolCallStatus::Completed | acp::ToolCallStatus::Failed)
        );
        let facts = raw.map(raw_facts);
        // Output may come as ACP `content` with no `rawOutput`: the Step shows it, so the
        // task's log does too.
        let reported = facts
            .as_ref()
            .and_then(|facts| facts.output.clone())
            .or(content)
            .or_else(|| tool.and_then(Tool::content_output).map(str::to_owned));
        let Some(call) = self.calls.get_mut(id) else {
            // A call that has not started (`pending`) is no task yet: it is admitted by the
            // update that says it runs.
            if tool.is_some_and(Tool::is_execute) && status == Some(acp::ToolCallStatus::InProgress)
            {
                let mut call = Execute {
                    owner: child_of(id).map(str::to_owned),
                    command: tool.and_then(Tool::command),
                    background: false,
                    told: 0,
                    exit_code: facts.as_ref().and_then(|facts| facts.exit_code),
                };
                if let Some(text) = &reported {
                    call.told = text.len();
                }
                self.calls.insert(id.clone(), call);
            }
            return;
        };
        if let Some(code) = facts.as_ref().and_then(|facts| facts.exit_code) {
            call.exit_code = Some(code);
        }
        if let Some(text) = reported.as_deref() {
            if call.background {
                if let Some(delta) = call.delta(text) {
                    events.push(output(id, delta));
                }
            } else {
                call.told = text.len();
            }
        }
        if finished
            && let Some(call) = self.calls.remove(id)
            && call.background
        {
            events.push(end(
                id,
                status == Some(acp::ToolCallStatus::Failed),
                facts.and_then(|facts| facts.exit_code).or(call.exit_code),
            ));
        }
    }

    /// The planner moved on: the calls still running behind it are background tasks.
    pub(super) fn advance(
        &mut self,
        advance: Advance<'_>,
        tools: &HashMap<acp::ToolCallId, Tool>,
        events: &mut Vec<EventKind>,
    ) {
        for (id, call) in &mut self.calls {
            let behind = !call.background
                && match &advance {
                    Advance::Main => call.owner.is_none(),
                    Advance::Call { caller, call: new } => {
                        *new != id && call.owner.as_deref() == *caller
                    }
                };
            if behind {
                call.promote(id, tools.get(id), events);
            }
        }
    }

    /// The Prompt replied. A call still running after a Prompt that completed was left
    /// running on purpose; after an interrupted or failed one it was cancelled with it.
    pub(super) fn settle(
        &mut self,
        completed: bool,
        tools: &HashMap<acp::ToolCallId, Tool>,
        events: &mut Vec<EventKind>,
    ) {
        if completed {
            for (id, call) in &mut self.calls {
                if !call.background {
                    call.promote(id, tools.get(id), events);
                }
            }
        } else {
            self.calls.retain(|_, call| call.background);
        }
    }

    pub(super) fn clear(&mut self) {
        self.calls.clear();
    }
}

impl Execute {
    fn promote(&mut self, id: &acp::ToolCallId, tool: Option<&Tool>, events: &mut Vec<EventKind>) {
        self.background = true;
        events.push(EventKind::BackgroundTaskStarted(BackgroundTaskStart {
            task: NativeBackgroundTaskId::new(id.0.as_ref()),
            run: None,
            kind: BackgroundTaskKind::Command,
            owner: self.owner.as_deref().map(NativeSubAgentId::new),
            tool: Some(NativeItemId::new(id.0.as_ref())),
            title: None,
            command: self.command.clone(),
            output_file: None,
        }));
        // What it said before the planner moved on, as far as the Step kept it.
        if let Some(text) = tool.and_then(Tool::output).filter(|text| !text.is_empty()) {
            events.push(output(id, text.to_owned()));
        }
    }

    /// The text `output` adds to what was told. Output that is not an extension of it
    /// (shorter, or cut mid-character) is told whole.
    fn delta(&mut self, output: &str) -> Option<String> {
        let delta = if output.len() > self.told && output.is_char_boundary(self.told) {
            Some(output[self.told..].to_owned())
        } else if output.len() == self.told {
            None
        } else {
            Some(output.to_owned())
        };
        self.told = output.len();
        delta
    }
}

fn output(id: &acp::ToolCallId, text: String) -> EventKind {
    EventKind::BackgroundTaskOutputDelta(BackgroundTaskOutputDelta {
        task: NativeBackgroundTaskId::new(id.0.as_ref()),
        run: None,
        text,
    })
}

fn end(id: &acp::ToolCallId, failed: bool, exit_code: Option<i64>) -> EventKind {
    let exit_code = exit_code.and_then(|code| i32::try_from(code).ok());
    let failed = failed || exit_code.is_some_and(|code| code != 0);
    EventKind::BackgroundTaskEnded(BackgroundTaskEnd {
        task: NativeBackgroundTaskId::new(id.0.as_ref()),
        run: None,
        outcome: if failed {
            BackgroundTaskOutcome::Failed
        } else {
            BackgroundTaskOutcome::Completed
        },
        summary: None,
        exit_code,
        detail: None,
        output_file: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tracked() -> (Executes, acp::ToolCallId, HashMap<acp::ToolCallId, Tool>) {
        let id = acp::ToolCallId::new("tool-1");
        let call = acp::ToolCall::new(id.clone(), "run")
            .kind(acp::ToolKind::Execute)
            .status(acp::ToolCallStatus::InProgress);
        let mut tools = HashMap::new();
        tools.insert(id.clone(), Tool::from_call(call));
        let mut executes = Executes::default();
        let mut events = Vec::new();
        executes.observe(
            &id,
            Some(acp::ToolCallStatus::InProgress),
            tools.get(&id),
            None,
            None,
            &mut events,
        );
        executes.advance(Advance::Main, &tools, &mut events);
        assert!(executes.tracks(&id));
        (executes, id, tools)
    }

    fn told(events: &[EventKind]) -> Vec<&str> {
        events
            .iter()
            .filter_map(|event| match event {
                EventKind::BackgroundTaskOutputDelta(delta) => Some(delta.text.as_str()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn content_output_keeps_flowing_past_the_tail_limit() {
        let (mut executes, id, _) = tracked();
        let big = "x".repeat(ticketd_core::CHAT_TOOL_OUTPUT_LIMIT + 100);
        let mut events = Vec::new();
        for content in [big.clone(), format!("{big}more\n")] {
            executes.observe(
                &id,
                Some(acp::ToolCallStatus::InProgress),
                None,
                None,
                Some(content),
                &mut events,
            );
        }
        let texts = told(&events);
        assert_eq!(texts.len(), 2, "{texts:?}");
        assert_eq!(texts[1], "more\n");
    }
}
