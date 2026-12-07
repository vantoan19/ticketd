//! Consolidated integration test binary for this crate.
//!
//! Keeping integration tests in one binary avoids linking hundreds of near-identical
//! test executables on every build while keeping each suite in its own module.

mod crash_signals;
mod desktop_logs;
mod export;
mod export_fixture;
mod recent_errors;
mod webview_reports;
