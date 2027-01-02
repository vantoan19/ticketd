//! Desktop Chat host: the harness adapter contract and the per-Chat supervisor.
//!
//! Adapters translate one harness protocol and report what they observed. They never
//! write workspace storage and never decide queue policy; the supervisor does both
//! through core workflows.

mod addressed;
mod advice;
mod antigravity;
mod attachment_input;
pub mod attention;
mod caller;
mod claude;
pub mod cli;
mod codex;
pub mod conditions;
#[cfg(test)]
mod conformance;
mod connection;
pub mod context;
mod contract;
pub mod diffstat;
mod handover;
mod held;
pub use handover::{HandoverAccountReview, OutstandingKind, OutstandingWork, Release};
mod host;
#[cfg(test)]
mod host_script;
mod install;
mod json_rpc;
mod monitor;
mod outcome;
mod persistence;
mod preview;
#[cfg(all(debug_assertions, unix))]
mod recording;
pub mod records;
mod registry;
mod runtime;
mod scratchpad;
pub use scratchpad::for_caller as caller_scratchpad;
#[cfg(test)]
mod scripted;
mod stdio;
pub mod step_kind;
mod step_pictures;
mod subscription;
mod supervisor;
#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
pub mod test_hooks;

// Unit tests implement the local trait types, while downstream tests use the
// normally compiled host. Share the script without linking a second host here.
#[cfg(test)]
extern crate self as ticketd_chat_host;
#[cfg(test)]
#[path = "../../ticketd-test-support/src/chat.rs"]
mod testing;
mod tool_steps;
mod turn_ending;
mod unattended;
mod wire;
mod write_credit;

pub use addressed::AddressSource;
pub use advice::{AdviceClock, AdviceCoordinator, with_advice};
pub use caller::{CallerAdmission, CallerError, CallerIdentity};
pub use claude::{BRIDGE_SIDECAR_NAME, ClaudeAdapter, read_claude_steps};
pub use codex::{
    CodexAccounts, CodexAdapter, CodexSignIn, CodexUpdate, InstallError as CodexInstallError,
    InstallStage as CodexInstallStage, ManagedCodex,
};
pub use contract::*;
pub use host::*;
pub use preview::overlay_live_item;
#[cfg(all(debug_assertions, unix))]
pub use recording::prepare_harness_recording;
pub use registry::{HostResources, REGISTRATIONS, Registration, registration};
pub use step_pictures::{
    PictureComparison, StepPicture, StepPictureAvailability, StepPictureKind, StepPictureLoss,
    StepPictureSource, TurnScreenshotView, read_step_pictures, read_turn_screenshots,
};
pub use subscription::{
    ChatUpdate, SUBSCRIBER_BACKLOG_BYTES, SUBSCRIBER_BACKLOG_ITEMS, Subscription,
};
pub use tool_steps::*;
pub use turn_ending::{StopReason, TurnEnding};
pub use unattended::{TurnEnd, UnattendedConnector};
/// How long a harness's listed models are reused before asking again.
/// Model catalogs can change server-side while the CLI version stays the same.
pub const OPTIONS_TTL: std::time::Duration = std::time::Duration::from_secs(5 * 60);

pub use monitor::{
    HarnessMonitor, HarnessSnapshot, HarnessUsageUpdate, PAUSED_ACCOUNT_REASON,
    READINESS_RETRY_DELAY, READINESS_TTL, REMOVED_ACCOUNT_REASON, TargetCatalogSnapshot,
    TargetState, TargetUsageSnapshot, USAGE_CACHE_TTL, USAGE_FAILURE_BACKOFF_MAX,
};
