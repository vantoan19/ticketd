//! Consolidated integration test binary for this crate.
//!
//! Keeping integration tests in one binary avoids linking hundreds of near-identical
//! test executables on every build while keeping each suite in its own module.

mod addressed;
mod advice;
#[cfg(unix)]
mod antigravity;
mod builder;
mod chat_guests;
mod context;
mod fake_adapter;
mod handover;
mod live;
mod live_handover;
mod live_steer;
mod program_marks;
mod settle;
mod supervisor;
#[path = "../support/mod.rs"]
mod support;
mod usage;
