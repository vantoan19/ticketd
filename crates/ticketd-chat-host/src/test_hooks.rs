//! Internal host seams used by the separate test-support crate.

use std::sync::Arc;

use crate::HarnessAdapter;

pub type ScriptedRuntimeState = crate::runtime::RuntimeState<()>;

/// Records the account approval that would have accompanied Send in a fixture
/// that constructs its underlying hold separately from its opening draft.
pub async fn approve_handover_fixture_account(
    host: &crate::ChatHost,
    handover: &ticketd_core::ChatHandover,
) -> Result<Option<ticketd_core::HandoverAccountBinding>, crate::HostError> {
    host.approve_handover_fixture_account(handover).await
}

/// Gives input checkout ten seconds, for this whole process.
pub fn raise_input_checkout_timeout() {
    crate::supervisor::raise_input_checkout_timeout();
}

/// Starts the ordinary Chat host with a small in-memory budget for pending observations.
pub fn chat_host_with_pending_bytes(
    open: crate::WorkspaceOpener,
    adapters: Vec<Arc<dyn HarnessAdapter>>,
    max_bytes: usize,
) -> Result<crate::ChatHost, crate::HostError> {
    crate::ChatHost::with_observation_store(
        open,
        adapters,
        None,
        Box::new(crate::persistence::MemoryStore::with_bytes(max_bytes)),
    )
}

/// Starts ChatHost with an in-memory observation store for tests that model a restart
/// with overlapping hosts in the same process.
pub fn chat_host_with_memory(
    open: crate::WorkspaceOpener,
    adapters: Vec<Arc<dyn HarnessAdapter>>,
) -> Result<crate::ChatHost, crate::HostError> {
    chat_host_with_memory_and_context(open, adapters, None)
}

/// As `chat_host_with_memory`, giving each new session the ticketd context from `context`.
pub fn chat_host_with_memory_and_context(
    open: crate::WorkspaceOpener,
    adapters: Vec<Arc<dyn HarnessAdapter>>,
    context: Option<crate::ContextSource>,
) -> Result<crate::ChatHost, crate::HostError> {
    crate::ChatHost::with_observation_store(
        open,
        adapters,
        context,
        Box::new(crate::persistence::MemoryStore::default()),
    )
}

/// Exercises the production journal with a small budget for pending observations.
pub fn chat_host_with_durable_pending_bytes(
    open: crate::WorkspaceOpener,
    adapters: Vec<Arc<dyn HarnessAdapter>>,
    max_bytes: usize,
) -> Result<crate::ChatHost, crate::HostError> {
    crate::ChatHost::with_durable_store(open, adapters, None, max_bytes, None)
}

/// Runs the normal durable path and visits the process-exit seam between the
/// Workspace commit and removal of the accepted journal entry.
pub fn chat_host_before_journal_cleanup(
    open: crate::WorkspaceOpener,
    adapters: Vec<Arc<dyn HarnessAdapter>>,
    before_cleanup: impl Fn(&ticketd_core::ChatObservationBatch) + Send + 'static,
) -> Result<crate::ChatHost, crate::HostError> {
    crate::ChatHost::with_durable_store(
        open,
        adapters,
        None,
        crate::persistence::MAX_PENDING_BYTES,
        Some(Box::new(before_cleanup)),
    )
}

/// An opener on one warm pool, as desktop keeps it. A cold pool for every checkout can
/// outlast the wall-clock deadline for saving input when many tests run at once.
#[cfg(test)]
pub(crate) fn warm_opener(path: &std::path::Path) -> crate::WorkspaceOpener {
    #[allow(clippy::unwrap_used)]
    let session = ticketd_core::WorkspaceSession::for_file(path).unwrap();
    Arc::new(move || session.workspace())
}

/// Stands in for the mark a real program leaves when an adapter spawns it: reserved
/// during `open`, and to be confirmed once the fake's program has "exited".
pub fn mark_opening_program() -> Option<ticketd_core::ProgramMark> {
    crate::stdio::opening_chat_marks()?.reserve().ok()
}

/// A real program standing in for a Harness's: started in a process group or Job of
/// its own and marked for the Chat, as an adapter starts one.
pub struct FakeProgram(crate::stdio::Process);

/// Call it during `open`.
pub fn start_program(command: std::process::Command) -> std::io::Result<FakeProgram> {
    let marks = crate::stdio::opening_chat_marks();
    crate::stdio::Process::spawn(command.into(), None, marks.as_ref()).map(FakeProgram)
}

impl FakeProgram {
    /// Ends it and everything it started, and confirms that they are gone.
    pub async fn end(mut self) -> std::io::Result<()> {
        use crate::stdio::ChildProcess as _;
        self.0.kill().await;
        self.0.wait().await.map(drop)
    }
}

impl std::fmt::Debug for FakeProgram {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("FakeProgram")
    }
}

/// Plans a usage-limit restart that has come due and runs it, as the desktop's timer does.
pub async fn restart_after_limit(
    host: &crate::ChatHost,
    chat_id: &str,
) -> Result<(), crate::HostError> {
    host.workspace()?
        .set_chat_continue_at(chat_id, Some("2020-01-01T00:00:00Z"))?;
    host.continue_after_limit(chat_id, std::time::SystemTime::now())
        .await
}
