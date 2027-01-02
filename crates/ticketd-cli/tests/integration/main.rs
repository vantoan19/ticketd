//! Consolidated integration test binary for this crate.
//!
//! Keeping integration tests in one binary avoids linking hundreds of near-identical
//! test executables on every build while keeping each suite in its own module.

mod advice_command;
mod agent_command;
mod argument_validation;
mod artifact_command;
mod attachment_command;
mod board_command;
mod claude_canvas;
mod connector_command;
mod design_command;
mod design_copy;
mod design_guide;
mod discussion_command;
mod github_cli;
mod hosted_agent;
mod instructions_command;
mod json_output;
mod logging;
mod memory_command;
mod output;
mod path_errors;
mod plan_records;
mod plan_report;
#[cfg(debug_assertions)]
mod plugin_command;
mod proposal_command;
mod pull_request_context;
mod skills_command;
#[cfg(debug_assertions)]
mod source_command;
mod source_extension;
mod step_agent;
mod step_question;
mod step_waiting;
mod template_command;
mod template_topics;

mod terminal_command;
mod today;
mod workspace_command;
