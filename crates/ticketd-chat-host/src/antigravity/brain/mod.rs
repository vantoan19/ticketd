//! Antigravity local `brain/` sub-agent and swarm observer module.
//!
//! Reads only `<root>/<id>/.system_generated/{logs/transcript.jsonl,subagents/<id>.json,
//! swarm/members.json}` on demand with strict path validation and byte bounds.

mod codec;
mod observer;
mod paths;

#[cfg(test)]
mod tests;

pub(crate) use observer::{BrainChildOutcome, BrainDelta, BrainObserver, PollMode, TRIGGER_TOOLS};
pub(crate) use paths::default_brain_root;
