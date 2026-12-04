//! Antigravity local `brain/` sub-agent and swarm observer module.
//!
//! Reads only `<root>/<id>/.system_generated/{logs/transcript.jsonl,subagents/<id>.json,
//! swarm/members.json}` on demand with strict path validation and byte bounds.

mod codec;
mod observer;
mod paths;

#[cfg(test)]
mod tests;

#[allow(unused_imports)] // Public API consumed by antigravity::runtime in the next slice.
pub(crate) use observer::{
    BrainChildOutcome, BrainDelta, BrainObserver, MAX_ACTIVE_CHILDREN,
    MAX_PENDING_LAUNCHES_PER_PARENT, MAX_RETIRED_CURSORS, TRIGGER_TOOLS,
};
#[allow(unused_imports)]
pub(crate) use paths::{default_brain_root, is_valid_conversation_id};
