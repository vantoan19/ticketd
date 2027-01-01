use std::collections::{HashMap, VecDeque};
use std::io::Read;
use std::num::NonZeroU16;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use base64::Engine;
use serde::{Deserialize, Serialize};
use ticketd_core::{
    ManagedWorktreeChild, ManagedWorktreeUse, MetadataSelection, Project, TicketFilter, Workspace,
    WorkspaceGuard, WorktreeOwner,
};
use ticketd_process::{OwnedPty, PtyCommand, PtySize, PtySpawnOptions};
use tokio::sync::{Notify, watch};
use uuid::Uuid;

use crate::BridgeFailure;

pub type OpenWorkspaceFn =
    Arc<dyn Fn() -> Result<WorkspaceGuard, ticketd_core::Error> + Send + Sync>;
pub type DefaultFolderFn = Arc<dyn Fn() -> Option<PathBuf> + Send + Sync>;
pub type TerminalEventSink = Arc<dyn Fn(TerminalStreamEvent) -> bool + Send + Sync>;

const SCROLLBACK_LINES: usize = 5_000;
const MAX_RAW_REPLAY_BYTES: usize = 512 * 1024;
const PTY_READ_BUFFER_BYTES: usize = 32 * 1024;
const PTY_COALESCE_MAX_BYTES: usize = 64 * 1024;
const PTY_COALESCE_WINDOW: Duration = Duration::from_millis(4);
const DEFAULT_PAGE_LINES: usize = 200;
const MAX_PAGE_LINES: usize = 500;
const MAX_PAGE_BYTES: usize = 64 * 1024;
const TERMINATE_GRACE: Duration = Duration::from_millis(250);
const READER_DRAIN_TIMEOUT: Duration = Duration::from_millis(500);

pub use crate::MainObjectOwner;

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TerminalStatus {
    Running,
    Exited { code: u32 },
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct TerminalInfo {
    pub id: String,
    pub owner: MainObjectOwner,
    pub folder: String,
    pub shell_name: String,
    pub title: String,
    pub status: TerminalStatus,
    pub hidden_from_agents: bool,
    pub order: u64,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TerminalFolderSource {
    Override,
    Chat,
    TicketProject,
    PlanProject,
    DefaultSetting,
    Home,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ResolvedTerminalFolder {
    pub folder: String,
    pub source: TerminalFolderSource,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TerminalStreamEvent {
    Output { id: String, data_base64: String },
    Title { id: String, title: String },
    Status { id: String, status: TerminalStatus },
    Exit { id: String, code: u32 },
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct TerminalOutputPage {
    pub terminal_id: String,
    pub lines: Vec<String>,
    pub offset: u64,
    pub next_offset: u64,
    pub total_lines: u64,
    pub truncated: bool,
    pub has_more: bool,
    pub status: TerminalStatus,
}

struct NewlineCounter(u64);

impl std::fmt::Write for NewlineCounter {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        self.0 = self
            .0
            .saturating_add(s.bytes().filter(|&b| b == b'\n').count() as u64);
        Ok(())
    }

    fn write_char(&mut self, c: char) -> std::fmt::Result {
        if c == '\n' {
            self.0 = self.0.saturating_add(1);
        }
        Ok(())
    }
}

struct StartsWithNewline(Option<bool>);

impl std::fmt::Write for StartsWithNewline {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        if let Some(&first) = s.as_bytes().first() {
            self.0 = Some(first == b'\n');
            return Err(std::fmt::Error);
        }
        Ok(())
    }

    fn write_char(&mut self, c: char) -> std::fmt::Result {
        self.0 = Some(c == '\n');
        Err(std::fmt::Error)
    }
}

fn has_pending_newline(state: &vt100::capture::BasicFormattedCaptureState) -> bool {
    // `BasicFormattedCaptureState::newline_pending` is private in `vt100`, so probe the
    // first byte against a non-empty 1x1 screen because `write_formatted_basic` emits a
    // leading `\n` iff `newline_pending` is set.
    let mut parser = vt100::Parser::new(NonZeroU16::MIN, NonZeroU16::MIN, 0);
    parser.process(b"x");
    let mut probe = StartsWithNewline(None);
    let mut probe_state = state.clone();
    let _ = parser.screen().write_contents_formatted_basic(
        &mut probe,
        vt100::capture::BasicFormattedCaptureRange::Full(&mut probe_state),
    );
    probe.0 == Some(true)
}

#[derive(Default)]
struct EmulatorCallbacks {
    title: Option<String>,
    title_dirty: bool,
    scrolled_newlines: u64,
    has_scrolled: bool,
    scroll_capture: vt100::capture::BasicFormattedCaptureState,
}

impl vt100::Callbacks for EmulatorCallbacks {
    fn set_window_title(&mut self, _: &mut vt100::Screen, title: &[u8]) {
        let sanitized = sanitize_terminal_title(title);
        if !sanitized.is_empty() && self.title.as_deref() != Some(sanitized.as_str()) {
            self.title = Some(sanitized);
            self.title_dirty = true;
        }
    }

    fn on_scroll(&mut self, contents: vt100::capture::RowContents<'_>, alternate_screen: bool) {
        if alternate_screen {
            return;
        }
        let mut counter = NewlineCounter(0);
        let _ = contents.write_formatted_basic(&mut counter, &mut self.scroll_capture);
        self.scrolled_newlines = self.scrolled_newlines.saturating_add(counter.0);
        self.has_scrolled = true;
    }
}

fn sanitize_terminal_title(raw: &[u8]) -> String {
    String::from_utf8_lossy(raw)
        .chars()
        .filter(|ch| !ch.is_control())
        .collect::<String>()
        .trim()
        .to_owned()
}

struct TerminalEmulator {
    parser: vt100::Parser<EmulatorCallbacks>,
    raw_replay: VecDeque<u8>,
}

impl TerminalEmulator {
    fn new(cols: u16, rows: u16) -> Self {
        let cols = clamp_cols(cols);
        let rows = clamp_rows(rows);
        Self {
            parser: vt100::Parser::new_with_callbacks(
                rows,
                cols,
                SCROLLBACK_LINES,
                EmulatorCallbacks::default(),
            ),
            raw_replay: VecDeque::new(),
        }
    }

    fn process(&mut self, bytes: &[u8]) -> Option<String> {
        self.append_raw_replay(bytes);
        self.parser.process(bytes);
        let callbacks = self.parser.callbacks_mut();
        if callbacks.title_dirty {
            callbacks.title_dirty = false;
            return callbacks.title.clone();
        }
        None
    }

    fn append_raw_replay(&mut self, bytes: &[u8]) {
        if bytes.len() >= MAX_RAW_REPLAY_BYTES {
            self.raw_replay.clear();
            let start = bytes.len() - MAX_RAW_REPLAY_BYTES;
            let aligned = bytes[start..]
                .iter()
                .position(|&b| b == b'\n')
                .map_or(start, |idx| start + idx + 1);
            self.raw_replay.extend(&bytes[aligned..]);
            return;
        }
        self.raw_replay.extend(bytes);
        if self.raw_replay.len() > MAX_RAW_REPLAY_BYTES {
            let excess = self.raw_replay.len() - MAX_RAW_REPLAY_BYTES;
            let newline_cut = self
                .raw_replay
                .iter()
                .skip(excess)
                .take(4096)
                .position(|&b| b == b'\n')
                .map(|idx| excess + idx + 1);
            let drop_count = newline_cut.unwrap_or(excess).min(self.raw_replay.len());
            self.raw_replay.drain(..drop_count);
        }
    }

    fn resize(&mut self, cols: u16, rows: u16) {
        self.parser.set_size(clamp_rows(rows), clamp_cols(cols));
    }

    fn raw_replay_bytes(&self) -> Vec<u8> {
        let (front, back) = self.raw_replay.as_slices();
        let mut out = Vec::with_capacity(front.len() + back.len());
        out.extend_from_slice(front);
        out.extend_from_slice(back);
        out
    }

    fn plain_scrollback_text(&self) -> (u64, String, bool) {
        let callbacks = self.parser.callbacks();
        let last_scrolled_row_ended_line =
            callbacks.has_scrolled && has_pending_newline(&callbacks.scroll_capture);
        let start_line = callbacks
            .scrolled_newlines
            .saturating_add(u64::from(last_scrolled_row_ended_line));
        let mut capture_state = callbacks.scroll_capture.clone();
        let had_leading_newline = last_scrolled_row_ended_line;

        let mut formatted = String::new();
        let _ = self.parser.screen().write_contents_formatted_basic(
            &mut formatted,
            vt100::capture::BasicFormattedCaptureRange::Full(&mut capture_state),
        );
        let plain: String = vt100::capture::basic_formatted_to_plain(&formatted).collect();
        (start_line, plain, had_leading_newline)
    }
}

fn clamp_cols(cols: u16) -> NonZeroU16 {
    NonZeroU16::new(cols.clamp(1, 512)).unwrap_or(vt100::Parser::DEFAULT_COLS)
}

fn clamp_rows(rows: u16) -> NonZeroU16 {
    NonZeroU16::new(rows.clamp(1, 256)).unwrap_or(vt100::Parser::DEFAULT_ROWS)
}

struct WorktreeClaim {
    _usage: ManagedWorktreeUse,
    marker: Option<ManagedWorktreeChild>,
}

impl WorktreeClaim {
    fn release(&mut self) {
        if let Some(marker) = self.marker.take() {
            marker.confirm_exit();
        }
    }
}

impl Drop for WorktreeClaim {
    fn drop(&mut self) {
        self.release();
    }
}

struct LivePty {
    pty: Arc<OwnedPty>,
    worktree_claim: Mutex<Option<WorktreeClaim>>,
    exit_done: watch::Sender<bool>,
}

impl LivePty {
    fn worktree_marker_id(&self) -> Option<Uuid> {
        self.worktree_claim
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .and_then(|claim| claim.marker.as_ref().map(ManagedWorktreeChild::marker_id))
    }

    fn release_worktree_claim(&self) {
        let mut guard = self
            .worktree_claim
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(mut claim) = guard.take() {
            claim.release();
        }
    }

    async fn wait_exit_done(&self) {
        let mut rx = self.exit_done.subscribe();
        if *rx.borrow() {
            return;
        }
        let _ = rx.wait_for(|done| *done).await;
    }
}

struct CachedPlainScrollback {
    mutation_seq: u64,
    start_line: u64,
    plain: String,
    line_ranges: Vec<(usize, usize)>,
}

struct TerminalSessionInner {
    id: String,
    owner: MainObjectOwner,
    folder: String,
    canonical_folder: PathBuf,
    shell_name: String,
    title: String,
    status: TerminalStatus,
    hidden_from_agents: bool,
    order: u64,
    emulator: TerminalEmulator,
    mutation_seq: u64,
    plain_scrollback: Option<CachedPlainScrollback>,
    sink: Option<TerminalEventSink>,
    sink_generation: u64,
    live: Arc<LivePty>,
}

impl TerminalSessionInner {
    fn info(&self) -> TerminalInfo {
        TerminalInfo {
            id: self.id.clone(),
            owner: self.owner.clone(),
            folder: self.folder.clone(),
            shell_name: self.shell_name.clone(),
            title: self.title.clone(),
            status: self.status,
            hidden_from_agents: self.hidden_from_agents,
            order: self.order,
        }
    }

    fn invalidate_plain_scrollback(&mut self) {
        self.mutation_seq = self.mutation_seq.wrapping_add(1);
        self.plain_scrollback = None;
    }

    fn plain_scrollback_cache(&mut self) -> &CachedPlainScrollback {
        if self
            .plain_scrollback
            .as_ref()
            .is_some_and(|cached| cached.mutation_seq != self.mutation_seq)
        {
            self.plain_scrollback = None;
        }
        let mutation_seq = self.mutation_seq;
        let emulator = &self.emulator;
        self.plain_scrollback.get_or_insert_with(|| {
            let (start_line, plain, had_leading_newline) = emulator.plain_scrollback_text();
            let start_offset = usize::from(had_leading_newline && plain.starts_with('\n'));
            let end_offset = plain[start_offset..].trim_end_matches('\n').len() + start_offset;
            let mut line_ranges = Vec::new();
            if start_offset < end_offset {
                let mut cursor = start_offset;
                for part in plain[start_offset..end_offset].split('\n') {
                    let next = cursor + part.len();
                    line_ranges.push((cursor, next));
                    cursor = next + 1;
                }
            }
            CachedPlainScrollback {
                mutation_seq,
                start_line,
                plain,
                line_ranges,
            }
        })
    }
}

struct TerminalSession {
    inner: Mutex<TerminalSessionInner>,
    /// Serializes IPC event delivery (replay in `attach`/`restart` vs. live reader/exit
    /// emits) without holding `inner` during base64 encoding or channel writes.
    /// Lock order when both are acquired: `emit_lock` -> (`sessions`) -> `inner`.
    emit_lock: tokio::sync::Mutex<()>,
}

impl TerminalSession {
    fn info(&self) -> TerminalInfo {
        self.inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .info()
    }
}

#[derive(Default)]
struct CoordinatorState {
    next_id: u64,
    inflight_spawns: HashMap<u64, InflightSpawn>,
    closing_folders: HashMap<u64, PathBuf>,
    removing_folders: HashMap<u64, PathBuf>,
    closing_owners: HashMap<u64, MainObjectOwner>,
}

struct InflightSpawn {
    owner: MainObjectOwner,
    folder: Option<PathBuf>,
}

#[derive(Clone)]
struct Coordinator {
    state: Arc<Mutex<CoordinatorState>>,
    notify: Arc<Notify>,
}

impl Default for Coordinator {
    fn default() -> Self {
        Self {
            state: Arc::new(Mutex::new(CoordinatorState::default())),
            notify: Arc::new(Notify::new()),
        }
    }
}

struct SpawnGuard {
    id: u64,
    coordinator: Coordinator,
}

impl Drop for SpawnGuard {
    fn drop(&mut self) {
        let mut state = self
            .coordinator
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        state.inflight_spawns.remove(&self.id);
        drop(state);
        self.coordinator.notify.notify_waiters();
    }
}

pub struct FolderTeardownGuard {
    id: u64,
    coordinator: Coordinator,
}

impl Drop for FolderTeardownGuard {
    fn drop(&mut self) {
        let mut state = self
            .coordinator
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        state.closing_folders.remove(&self.id);
        drop(state);
        self.coordinator.notify.notify_waiters();
    }
}

/// Active per-worktree barrier that rejects new terminal spawns into the
/// worktree while running terminals are stopped and `git worktree remove` runs.
pub struct WorktreeRemovalBarrier {
    id: u64,
    coordinator: Coordinator,
}

impl Drop for WorktreeRemovalBarrier {
    fn drop(&mut self) {
        let mut state = self
            .coordinator
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        state.removing_folders.remove(&self.id);
        drop(state);
        self.coordinator.notify.notify_waiters();
    }
}

struct OwnerTeardownGuard {
    id: u64,
    coordinator: Coordinator,
}

impl Drop for OwnerTeardownGuard {
    fn drop(&mut self) {
        let mut state = self
            .coordinator
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        state.closing_owners.remove(&self.id);
        drop(state);
        self.coordinator.notify.notify_waiters();
    }
}

impl Coordinator {
    async fn begin_owner_spawn(&self, owner: &MainObjectOwner) -> SpawnGuard {
        loop {
            let notified = self.notify.notified();
            {
                let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
                if !state.closing_owners.values().any(|o| o == owner) {
                    state.next_id = state.next_id.saturating_add(1);
                    let id = state.next_id;
                    state.inflight_spawns.insert(
                        id,
                        InflightSpawn {
                            owner: owner.clone(),
                            folder: None,
                        },
                    );
                    return SpawnGuard {
                        id,
                        coordinator: self.clone(),
                    };
                }
            }
            notified.await;
        }
    }

    async fn wait_for_folder_gate(
        &self,
        guard: &SpawnGuard,
        folder: &Path,
    ) -> Result<(), BridgeFailure> {
        loop {
            let notified = self.notify.notified();
            {
                let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
                if state
                    .removing_folders
                    .values()
                    .any(|removing| folder.starts_with(removing))
                {
                    return Err(BridgeFailure::plain(
                        "This worktree is being removed. Try again, or pick another folder.",
                    ));
                }
                let owner_blocked = state
                    .inflight_spawns
                    .get(&guard.id)
                    .is_some_and(|s| state.closing_owners.values().any(|o| o == &s.owner));
                let folder_blocked = state
                    .closing_folders
                    .values()
                    .any(|closing| paths_overlap(closing, folder));
                if !owner_blocked && !folder_blocked {
                    if let Some(entry) = state.inflight_spawns.get_mut(&guard.id) {
                        entry.folder = Some(folder.to_path_buf());
                    }
                    return Ok(());
                }
            }
            notified.await;
        }
    }

    async fn begin_worktree_removal(&self, folder: PathBuf) -> WorktreeRemovalBarrier {
        let id = {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            state.next_id = state.next_id.saturating_add(1);
            let id = state.next_id;
            state.removing_folders.insert(id, folder.clone());
            id
        };
        let barrier = WorktreeRemovalBarrier {
            id,
            coordinator: self.clone(),
        };
        loop {
            let notified = self.notify.notified();
            {
                let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
                let busy = state
                    .inflight_spawns
                    .values()
                    .any(|spawn| spawn.folder.as_ref().is_none_or(|f| f.starts_with(&folder)));
                if !busy {
                    return barrier;
                }
            }
            notified.await;
        }
    }

    async fn begin_folder_teardown(&self, folder: PathBuf) -> FolderTeardownGuard {
        let id = {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            state.next_id = state.next_id.saturating_add(1);
            let id = state.next_id;
            state.closing_folders.insert(id, folder.clone());
            id
        };
        let guard = FolderTeardownGuard {
            id,
            coordinator: self.clone(),
        };
        loop {
            let notified = self.notify.notified();
            {
                let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
                let busy = state.inflight_spawns.values().any(|spawn| {
                    spawn
                        .folder
                        .as_ref()
                        .is_none_or(|f| paths_overlap(f, &folder))
                });
                if !busy {
                    return guard;
                }
            }
            notified.await;
        }
    }

    async fn begin_owner_teardown(&self, owner: MainObjectOwner) -> OwnerTeardownGuard {
        let id = {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            state.next_id = state.next_id.saturating_add(1);
            let id = state.next_id;
            state.closing_owners.insert(id, owner.clone());
            id
        };
        let guard = OwnerTeardownGuard {
            id,
            coordinator: self.clone(),
        };
        loop {
            let notified = self.notify.notified();
            {
                let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
                let busy = state
                    .inflight_spawns
                    .values()
                    .any(|spawn| spawn.owner == owner);
                if !busy {
                    return guard;
                }
            }
            notified.await;
        }
    }
}

pub struct TerminalRegistry {
    open_workspace: OpenWorkspaceFn,
    default_folder: DefaultFolderFn,
    sessions: Mutex<HashMap<String, Arc<TerminalSession>>>,
    next_order: AtomicU64,
    shutting_down: AtomicBool,
    coordinator: Coordinator,
    /// Extra environment for every shell. Empty in the app; tests use it to start
    /// shells without the developer's own startup files.
    shell_env: ShellEnv,
}

type ShellEnv = Arc<Vec<(std::ffi::OsString, std::ffi::OsString)>>;

impl TerminalRegistry {
    pub fn new(open_workspace: OpenWorkspaceFn, default_folder: DefaultFolderFn) -> Self {
        Self {
            open_workspace,
            default_folder,
            sessions: Mutex::new(HashMap::new()),
            next_order: AtomicU64::new(1),
            shutting_down: AtomicBool::new(false),
            coordinator: Coordinator::default(),
            shell_env: Arc::default(),
        }
    }

    /// Starts every shell with these extra variables (tests only).
    #[cfg(test)]
    pub(crate) fn with_shell_env(
        mut self,
        env: Vec<(std::ffi::OsString, std::ffi::OsString)>,
    ) -> Self {
        self.shell_env = Arc::new(env);
        self
    }

    pub(crate) fn open_workspace_fn(&self) -> OpenWorkspaceFn {
        Arc::clone(&self.open_workspace)
    }

    pub async fn spawn(
        &self,
        owner: MainObjectOwner,
        folder_override: Option<String>,
        cols: u16,
        rows: u16,
        sink: TerminalEventSink,
    ) -> Result<TerminalInfo, BridgeFailure> {
        owner.validate()?;
        if self.shutting_down.load(Ordering::SeqCst) {
            return Err(BridgeFailure::plain("ticketd is shutting down."));
        }
        let spawn_guard = self.coordinator.begin_owner_spawn(&owner).await;
        if self.shutting_down.load(Ordering::SeqCst) {
            return Err(BridgeFailure::plain("ticketd is shutting down."));
        }

        let (resolved, canonical_target) = if let Some(raw_override) = folder_override {
            tokio::task::spawn_blocking(move || {
                let resolved = resolve_folder_override(&raw_override)?;
                let canonical = canonicalize_best_effort(Path::new(&resolved.folder));
                Ok::<_, BridgeFailure>((resolved, canonical))
            })
            .await
            .map_err(|error| BridgeFailure::plain(&error.to_string()))??
        } else {
            let open_workspace = Arc::clone(&self.open_workspace);
            let default_folder = (self.default_folder)();
            let owner_for_resolve = owner.clone();
            tokio::task::spawn_blocking(move || {
                let workspace = open_workspace().map_err(BridgeFailure::from)?;
                match &owner_for_resolve {
                    MainObjectOwner::Chat { id } => {
                        if let Ok(chat) = workspace.chat(id) {
                            workspace
                                .prepare_chat_execution_folder(&chat)
                                .map_err(BridgeFailure::from)?;
                        }
                    }
                    MainObjectOwner::Ticket { id } => {
                        workspace
                            .restore_owned_worktree(&WorktreeOwner::Ticket(id.clone()))
                            .map_err(BridgeFailure::from)?;
                    }
                    MainObjectOwner::Plan { id } => {
                        workspace
                            .restore_owned_worktree(&WorktreeOwner::Plan(id.clone()))
                            .map_err(BridgeFailure::from)?;
                    }
                    MainObjectOwner::Board { .. } => {}
                }
                let resolved = resolve_terminal_folder(
                    &workspace,
                    &owner_for_resolve,
                    None,
                    default_folder.as_deref().and_then(|p| p.to_str()),
                    std::env::home_dir(),
                )?;
                let canonical = canonicalize_best_effort(Path::new(&resolved.folder));
                Ok::<_, BridgeFailure>((resolved, canonical))
            })
            .await
            .map_err(|error| BridgeFailure::plain(&error.to_string()))??
        };

        self.coordinator
            .wait_for_folder_gate(&spawn_guard, &canonical_target)
            .await?;
        if self.shutting_down.load(Ordering::SeqCst) {
            return Err(BridgeFailure::plain("ticketd is shutting down."));
        }

        let open_workspace = Arc::clone(&self.open_workspace);
        let spawn_dir = PathBuf::from(&resolved.folder);
        let shell_env = Arc::clone(&self.shell_env);
        let launched = tokio::task::spawn_blocking(move || {
            let workspace = open_workspace().map_err(BridgeFailure::from)?;
            spawn_claimed_pty(workspace, &spawn_dir, cols, rows, &shell_env)
        })
        .await
        .map_err(|error| BridgeFailure::plain(&error.to_string()))??;

        let id = Uuid::new_v4().to_string();
        let order = self.next_order.fetch_add(1, Ordering::Relaxed);
        let shell_name = launched.pty.shell_name().to_owned();
        let folder_str = launched.folder.to_string_lossy().into_owned();
        let canonical_folder = launched.canonical_folder;

        let (exit_done, _) = watch::channel(false);
        let live = Arc::new(LivePty {
            pty: Arc::clone(&launched.pty),
            worktree_claim: Mutex::new(launched.worktree_claim),
            exit_done,
        });

        let session = Arc::new(TerminalSession {
            inner: Mutex::new(TerminalSessionInner {
                id: id.clone(),
                owner,
                folder: folder_str,
                canonical_folder,
                shell_name: shell_name.clone(),
                title: shell_name,
                status: TerminalStatus::Running,
                hidden_from_agents: false,
                order,
                emulator: TerminalEmulator::new(cols, rows),
                mutation_seq: 0,
                plain_scrollback: None,
                sink: Some(sink),
                sink_generation: 0,
                live: Arc::clone(&live),
            }),
            emit_lock: tokio::sync::Mutex::new(()),
        });

        let info = session.info();
        let registered = {
            let mut sessions = self
                .sessions
                .lock()
                .map_err(|_| BridgeFailure::plain("Terminal registry state was poisoned"))?;
            // `shutdown_all` sets the flag before draining under this lock, so checking
            // here means a shell is either drained with the rest or never registered.
            let open = !self.shutting_down.load(Ordering::SeqCst);
            if open {
                sessions.insert(id, Arc::clone(&session));
            }
            open
        };
        if !registered {
            discard_live_pty(&live).await;
            return Err(BridgeFailure::plain("ticketd is shutting down."));
        }

        start_session_tasks(session, live, launched.reader);
        tracing::info!(
            terminal_id = %info.id,
            shell = %info.shell_name,
            folder = %ticketd_diagnostics::display_path(Path::new(&info.folder)),
            "started terminal session"
        );
        Ok(info)
    }

    pub async fn attach(
        &self,
        id: &str,
        sink: TerminalEventSink,
    ) -> Result<TerminalInfo, BridgeFailure> {
        let session = self.get_session(id)?;
        crate::command_dispatch::blocking(move || -> Result<TerminalInfo, BridgeFailure> {
            let _emit = session.emit_lock.blocking_lock();
            let (info, replay) = {
                let mut inner = session
                    .inner
                    .lock()
                    .map_err(|_| BridgeFailure::plain("Terminal session state was poisoned"))?;
                inner.sink = Some(Arc::clone(&sink));
                inner.sink_generation = inner.sink_generation.wrapping_add(1);
                (inner.info(), inner.emulator.raw_replay_bytes())
            };
            let _ = sink(TerminalStreamEvent::Title {
                id: info.id.clone(),
                title: info.title.clone(),
            });
            let _ = sink(TerminalStreamEvent::Status {
                id: info.id.clone(),
                status: info.status,
            });
            if !replay.is_empty() {
                let data_base64 = base64::engine::general_purpose::STANDARD.encode(&replay);
                let _ = sink(TerminalStreamEvent::Output {
                    id: info.id.clone(),
                    data_base64,
                });
            }
            if let TerminalStatus::Exited { code } = info.status {
                let _ = sink(TerminalStreamEvent::Exit {
                    id: info.id.clone(),
                    code,
                });
            }
            Ok(info)
        })
        .await
        .map_err(BridgeFailure::from)?
    }

    pub fn write(&self, id: &str, data: &[u8]) -> Result<(), BridgeFailure> {
        let session = self.get_session(id)?;
        let pty = {
            let inner = session
                .inner
                .lock()
                .map_err(|_| BridgeFailure::plain("Terminal session state was poisoned"))?;
            if inner.status != TerminalStatus::Running {
                return Err(BridgeFailure::plain("This terminal is no longer running."));
            }
            Arc::clone(&inner.live.pty)
        };
        pty.write_all(data)
            .and_then(|()| pty.flush())
            .map_err(|error| BridgeFailure::plain(&format!("Couldn't write to terminal: {error}")))
    }

    pub fn resize(&self, id: &str, cols: u16, rows: u16) -> Result<(), BridgeFailure> {
        let session = self.get_session(id)?;
        let pty = {
            let mut inner = session
                .inner
                .lock()
                .map_err(|_| BridgeFailure::plain("Terminal session state was poisoned"))?;
            inner.emulator.resize(cols, rows);
            inner.invalidate_plain_scrollback();
            if inner.status != TerminalStatus::Running {
                return Ok(());
            }
            Arc::clone(&inner.live.pty)
        };
        pty.resize(cols, rows)
            .map_err(|error| BridgeFailure::plain(&format!("Couldn't resize terminal: {error}")))
    }

    pub async fn close(&self, id: &str) -> Result<bool, BridgeFailure> {
        let removed = {
            let mut sessions = self
                .sessions
                .lock()
                .map_err(|_| BridgeFailure::plain("Terminal registry state was poisoned"))?;
            sessions.remove(id)
        };
        let Some(session) = removed else {
            return Ok(false);
        };
        stop_and_wait_session(&session).await;
        tracing::info!(terminal_id = %id, "closed terminal session");
        Ok(true)
    }

    pub async fn restart(
        &self,
        id: &str,
        cols: u16,
        rows: u16,
        sink: TerminalEventSink,
    ) -> Result<TerminalInfo, BridgeFailure> {
        if self.shutting_down.load(Ordering::SeqCst) {
            return Err(BridgeFailure::plain("ticketd is shutting down."));
        }
        let session = self.get_session(id)?;
        let (owner, folder, canonical_folder, old_live) = {
            let inner = session
                .inner
                .lock()
                .map_err(|_| BridgeFailure::plain("Terminal session state was poisoned"))?;
            (
                inner.owner.clone(),
                PathBuf::from(&inner.folder),
                inner.canonical_folder.clone(),
                Arc::clone(&inner.live),
            )
        };

        let spawn_guard = self.coordinator.begin_owner_spawn(&owner).await;
        self.coordinator
            .wait_for_folder_gate(&spawn_guard, &canonical_folder)
            .await?;
        if self.shutting_down.load(Ordering::SeqCst) {
            return Err(BridgeFailure::plain("ticketd is shutting down."));
        }

        stop_live_pty(&old_live).await;

        let open_workspace = Arc::clone(&self.open_workspace);
        let spawn_dir = folder.clone();
        let shell_env = Arc::clone(&self.shell_env);
        let launched = tokio::task::spawn_blocking(move || {
            let workspace = open_workspace().map_err(BridgeFailure::from)?;
            spawn_claimed_pty(workspace, &spawn_dir, cols, rows, &shell_env)
        })
        .await
        .map_err(|error| BridgeFailure::plain(&error.to_string()))??;

        let shell_name = launched.pty.shell_name().to_owned();
        let folder_str = launched.folder.to_string_lossy().into_owned();
        let canonical = launched.canonical_folder;
        let (exit_done, _) = watch::channel(false);
        let live = Arc::new(LivePty {
            pty: Arc::clone(&launched.pty),
            worktree_claim: Mutex::new(launched.worktree_claim),
            exit_done,
        });

        let info = {
            let _emit = session.emit_lock.lock().await;
            let swapped =
                {
                    // Swap in the new shell only while the session is still registered: if it
                    // was closed or shut down during the restart, nothing would ever stop it.
                    let sessions = self.sessions.lock().map_err(|_| {
                        BridgeFailure::plain("Terminal registry state was poisoned")
                    })?;
                    let still_open = !self.shutting_down.load(Ordering::SeqCst)
                        && sessions
                            .get(id)
                            .is_some_and(|current| Arc::ptr_eq(current, &session));
                    if !still_open {
                        None
                    } else {
                        let mut inner = session.inner.lock().map_err(|_| {
                            BridgeFailure::plain("Terminal session state was poisoned")
                        })?;
                        inner.folder = folder_str;
                        inner.canonical_folder = canonical;
                        inner.shell_name = shell_name.clone();
                        inner.title = shell_name;
                        inner.status = TerminalStatus::Running;
                        inner.emulator = TerminalEmulator::new(cols, rows);
                        inner.invalidate_plain_scrollback();
                        inner.sink = Some(Arc::clone(&sink));
                        inner.sink_generation = inner.sink_generation.wrapping_add(1);
                        inner.live = Arc::clone(&live);
                        Some(inner.info())
                    }
                };
            if let Some(ref info) = swapped {
                let _ = sink(TerminalStreamEvent::Title {
                    id: info.id.clone(),
                    title: info.title.clone(),
                });
                let _ = sink(TerminalStreamEvent::Status {
                    id: info.id.clone(),
                    status: info.status,
                });
            }
            swapped
        };
        let Some(info) = info else {
            discard_live_pty(&live).await;
            return Err(BridgeFailure::coded(
                "not_found",
                "That terminal was closed.".into(),
            ));
        };

        start_session_tasks(session, live, launched.reader);
        tracing::info!(
            terminal_id = %info.id,
            shell = %info.shell_name,
            "restarted terminal session"
        );
        Ok(info)
    }

    pub fn list(&self, owner: Option<&MainObjectOwner>) -> Vec<TerminalInfo> {
        let sessions = self.sessions.lock().unwrap_or_else(PoisonError::into_inner);
        let mut items: Vec<TerminalInfo> = sessions
            .values()
            .map(|session| session.info())
            .filter(|info| owner.is_none_or(|expected| &info.owner == expected))
            .collect();
        items.sort_by_key(|info| info.order);
        items
    }

    /// Agent-visible terminal listing for the local IPC read endpoint (`T-UB766`).
    pub fn list_for_owners(&self, owners: &[MainObjectOwner]) -> Vec<TerminalInfo> {
        let sessions = self.sessions.lock().unwrap_or_else(PoisonError::into_inner);
        let mut items: Vec<TerminalInfo> = sessions
            .values()
            .map(|session| session.info())
            .filter(|info| !info.hidden_from_agents && owners.contains(&info.owner))
            .collect();
        items.sort_by_key(|info| info.order);
        items
    }

    pub fn set_hidden_from_agents(
        &self,
        id: &str,
        hidden: bool,
    ) -> Result<TerminalInfo, BridgeFailure> {
        let session = self.get_session(id)?;
        let mut inner = session
            .inner
            .lock()
            .map_err(|_| BridgeFailure::plain("Terminal session state was poisoned"))?;
        inner.hidden_from_agents = hidden;
        Ok(inner.info())
    }

    pub fn running_for_owner(&self, owner: &MainObjectOwner) -> Vec<TerminalInfo> {
        let sessions = self.sessions.lock().unwrap_or_else(PoisonError::into_inner);
        let mut items: Vec<TerminalInfo> = sessions
            .values()
            .map(|session| session.info())
            .filter(|info| &info.owner == owner && info.status == TerminalStatus::Running)
            .collect();
        items.sort_by_key(|info| info.order);
        items
    }

    pub async fn close_owner_terminals(
        &self,
        owner: &MainObjectOwner,
    ) -> Result<usize, BridgeFailure> {
        let _guard = self.coordinator.begin_owner_teardown(owner.clone()).await;
        let removed: Vec<Arc<TerminalSession>> = {
            let mut sessions = self
                .sessions
                .lock()
                .map_err(|_| BridgeFailure::plain("Terminal registry state was poisoned"))?;
            let matching: Vec<String> = sessions
                .iter()
                .filter(|(_, session)| &session.info().owner == owner)
                .map(|(id, _)| id.clone())
                .collect();
            matching
                .into_iter()
                .filter_map(|id| sessions.remove(&id))
                .collect()
        };
        let count = removed.len();
        stop_and_wait_sessions(removed).await;
        tracing::info!(closed_count = count, "closed owner terminal sessions");
        Ok(count)
    }

    pub fn running_in_folder(&self, folder: &str) -> Vec<TerminalInfo> {
        self.running_in_folder_with_markers(folder).0
    }

    pub fn running_in_folder_with_markers(&self, folder: &str) -> (Vec<TerminalInfo>, Vec<Uuid>) {
        let target = canonicalize_best_effort(Path::new(folder));
        let raw_target = strip_windows_verbatim_prefix(PathBuf::from(folder));
        let sessions = self.sessions.lock().unwrap_or_else(PoisonError::into_inner);
        let mut items = Vec::new();
        let mut marker_ids = Vec::new();
        for session in sessions.values() {
            let inner = session.inner.lock().unwrap_or_else(PoisonError::into_inner);
            let matches = inner.canonical_folder.starts_with(&target)
                || Path::new(&inner.folder).starts_with(&raw_target);
            if !matches {
                continue;
            }
            if let Some(marker_id) = inner.live.worktree_marker_id() {
                marker_ids.push(marker_id);
            }
            if inner.status == TerminalStatus::Running {
                items.push(inner.info());
            }
        }
        items.sort_by_key(|info| info.order);
        (items, marker_ids)
    }

    pub async fn begin_worktree_removal(&self, folder: &str) -> WorktreeRemovalBarrier {
        let target = canonicalize_best_effort(Path::new(folder));
        self.coordinator.begin_worktree_removal(target).await
    }

    pub async fn stop_terminals_in_folder_during_removal(
        &self,
        folder: &str,
        _barrier: &WorktreeRemovalBarrier,
    ) -> Result<usize, BridgeFailure> {
        let target = canonicalize_best_effort(Path::new(folder));
        let raw_target = strip_windows_verbatim_prefix(PathBuf::from(folder));
        let removed = self.remove_sessions_in_folder(&target, &raw_target)?;
        let count = removed.len();
        stop_and_wait_sessions(removed).await;
        tracing::info!(
            closed_count = count,
            folder = %ticketd_diagnostics::display_path(&target),
            "closed terminal sessions for worktree removal"
        );
        Ok(count)
    }

    pub async fn close_terminals_in_folder(&self, folder: &str) -> Result<usize, BridgeFailure> {
        let (count, _guard) = self.close_terminals_in_folder_held(folder).await?;
        Ok(count)
    }

    pub async fn close_terminals_in_folder_held(
        &self,
        folder: &str,
    ) -> Result<(usize, FolderTeardownGuard), BridgeFailure> {
        let target = canonicalize_best_effort(Path::new(folder));
        let raw_target = strip_windows_verbatim_prefix(PathBuf::from(folder));
        let guard = self.coordinator.begin_folder_teardown(target.clone()).await;

        let removed = self.remove_sessions_in_folder(&target, &raw_target)?;
        let count = removed.len();
        stop_and_wait_sessions(removed).await;
        tracing::info!(
            closed_count = count,
            folder = %ticketd_diagnostics::display_path(&target),
            "closed terminal sessions inside folder"
        );
        Ok((count, guard))
    }

    fn remove_sessions_in_folder(
        &self,
        target: &Path,
        raw_target: &Path,
    ) -> Result<Vec<Arc<TerminalSession>>, BridgeFailure> {
        let mut sessions = self
            .sessions
            .lock()
            .map_err(|_| BridgeFailure::plain("Terminal registry state was poisoned"))?;
        let matching: Vec<String> = sessions
            .iter()
            .filter_map(|(id, session)| {
                let inner = session.inner.lock().unwrap_or_else(PoisonError::into_inner);
                let matches = inner.canonical_folder.starts_with(target)
                    || Path::new(&inner.folder).starts_with(raw_target);
                matches.then(|| id.clone())
            })
            .collect();
        Ok(matching
            .into_iter()
            .filter_map(|id| sessions.remove(&id))
            .collect())
    }

    pub fn read_output_paged(
        &self,
        id: &str,
        offset: Option<u64>,
        limit: Option<u32>,
    ) -> Result<TerminalOutputPage, BridgeFailure> {
        let session = self.get_session(id)?;
        let mut inner = session
            .inner
            .lock()
            .map_err(|_| BridgeFailure::plain("Terminal session state was poisoned"))?;
        Ok(page_from_session(&mut inner, offset, limit))
    }

    /// Agent-scoped paged output reader returning the IPC wire page atomically under the
    /// session lock so `title`, `owner`, `status`, and paged lines stay consistent.
    pub fn read_agent_output_paged_for_owners(
        &self,
        id: &str,
        owners: &[MainObjectOwner],
        offset: Option<u64>,
        limit: Option<u32>,
    ) -> Result<ticketd_core::terminal_ipc::TerminalReadPage, BridgeFailure> {
        let session = self.get_session(id)?;
        let mut inner = session
            .inner
            .lock()
            .map_err(|_| BridgeFailure::plain("Terminal session state was poisoned"))?;
        if inner.hidden_from_agents || !owners.contains(&inner.owner) {
            return Err(BridgeFailure::coded(
                "not_found",
                "That terminal could not be found.".into(),
            ));
        }
        let page = page_from_session(&mut inner, offset, limit);
        Ok(ticketd_core::terminal_ipc::TerminalReadPage {
            terminal_id: page.terminal_id,
            title: inner.title.clone(),
            owner: to_ipc_owner(&inner.owner),
            status: to_ipc_status(page.status),
            lines: page.lines,
            offset: page.offset,
            next_offset: page.next_offset,
            total_lines: page.total_lines,
            truncated: page.truncated,
            has_more: page.has_more,
        })
    }

    pub async fn shutdown_all(&self) {
        self.shutting_down.store(true, Ordering::SeqCst);
        let all: Vec<Arc<TerminalSession>> = {
            let mut sessions = self.sessions.lock().unwrap_or_else(PoisonError::into_inner);
            sessions.drain().map(|(_, s)| s).collect()
        };
        stop_and_wait_sessions(all).await;
    }

    fn get_session(&self, id: &str) -> Result<Arc<TerminalSession>, BridgeFailure> {
        let sessions = self
            .sessions
            .lock()
            .map_err(|_| BridgeFailure::plain("Terminal registry state was poisoned"))?;
        sessions.get(id).cloned().ok_or_else(|| {
            BridgeFailure::coded("not_found", "That terminal could not be found.".into())
        })
    }
}

impl Drop for TerminalRegistry {
    fn drop(&mut self) {
        self.shutting_down.store(true, Ordering::SeqCst);
        let sessions = self
            .sessions
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner);
        for session in sessions.values() {
            let inner = session.inner.lock().unwrap_or_else(PoisonError::into_inner);
            let _ = inner.live.pty.kill();
            inner.live.release_worktree_claim();
        }
        sessions.clear();
    }
}

pub(crate) fn to_ipc_owner(owner: &MainObjectOwner) -> ticketd_core::terminal_ipc::TerminalOwner {
    match owner {
        MainObjectOwner::Chat { id } => {
            ticketd_core::terminal_ipc::TerminalOwner::Chat { id: id.clone() }
        }
        MainObjectOwner::Ticket { id } => {
            ticketd_core::terminal_ipc::TerminalOwner::Ticket { id: id.clone() }
        }
        MainObjectOwner::Plan { id } => {
            ticketd_core::terminal_ipc::TerminalOwner::Plan { id: id.clone() }
        }
        MainObjectOwner::Board { id } => {
            ticketd_core::terminal_ipc::TerminalOwner::Board { id: id.clone() }
        }
    }
}

pub(crate) fn to_ipc_status(
    status: TerminalStatus,
) -> ticketd_core::terminal_ipc::TerminalIpcStatus {
    match status {
        TerminalStatus::Running => ticketd_core::terminal_ipc::TerminalIpcStatus::Running,
        TerminalStatus::Exited { code } => {
            ticketd_core::terminal_ipc::TerminalIpcStatus::Exited { code }
        }
    }
}

fn page_from_session(
    inner: &mut TerminalSessionInner,
    offset: Option<u64>,
    limit: Option<u32>,
) -> TerminalOutputPage {
    let terminal_id = inner.id.clone();
    let status = inner.status;
    let cache = inner.plain_scrollback_cache();
    let start_line = cache.start_line;
    let line_count = cache.line_ranges.len();
    let total_lines = start_line.saturating_add(line_count as u64);
    let wanted = offset.unwrap_or(0);
    let served_start = wanted.clamp(start_line, total_lines);
    let max_lines = limit
        .and_then(|value| usize::try_from(value).ok())
        .unwrap_or(DEFAULT_PAGE_LINES)
        .clamp(1, MAX_PAGE_LINES);

    let start_idx = usize::try_from(served_start.saturating_sub(start_line)).unwrap_or(usize::MAX);
    let mut selected = Vec::new();
    let mut bytes_used = 0usize;
    if let Some(ranges) = cache.line_ranges.get(start_idx..) {
        for &(start, end) in ranges {
            if selected.len() >= max_lines {
                break;
            }
            let line = &cache.plain[start..end];
            let added = line.len().saturating_add(1);
            if !selected.is_empty() && bytes_used.saturating_add(added) > MAX_PAGE_BYTES {
                break;
            }
            bytes_used = bytes_used.saturating_add(added);
            selected.push(line.to_owned());
        }
    }

    let next_offset = served_start.saturating_add(selected.len() as u64);
    TerminalOutputPage {
        terminal_id,
        lines: selected,
        offset: served_start,
        next_offset,
        total_lines,
        truncated: wanted < start_line,
        has_more: next_offset < total_lines,
        status,
    }
}

struct LaunchedPty {
    pty: Arc<OwnedPty>,
    reader: Box<dyn Read + Send>,
    folder: PathBuf,
    canonical_folder: PathBuf,
    worktree_claim: Option<WorktreeClaim>,
}

fn spawn_claimed_pty(
    workspace: WorkspaceGuard,
    folder: &Path,
    cols: u16,
    rows: u16,
    shell_env: &[(std::ffi::OsString, std::ffi::OsString)],
) -> Result<LaunchedPty, BridgeFailure> {
    let (admitted_folder, worktree_use) = workspace
        .admit_managed_worktree_terminal(folder)
        .map_err(BridgeFailure::from)?;
    drop(workspace);
    let marker = worktree_use
        .as_ref()
        .map(ManagedWorktreeUse::prepare_terminal_child)
        .transpose()
        .map_err(BridgeFailure::from)?;

    let pty = match OwnedPty::spawn(PtySpawnOptions {
        command: PtyCommand::LoginShell,
        cwd: admitted_folder.clone(),
        size: PtySize { cols, rows },
        env_overrides: shell_env
            .iter()
            .filter(|(name, _)| {
                !name.eq_ignore_ascii_case(ticketd_core::app_channel::SESSION_VARIABLE)
            })
            .cloned()
            .collect(),
        env_remove: vec![
            ticketd_core::CHAT_ID_VARIABLE.into(),
            ticketd_core::AUTOMATION_RUN_ID_VARIABLE.into(),
            ticketd_core::app_channel::SESSION_VARIABLE.into(),
        ],
    }) {
        Ok(pty) => Arc::new(pty),
        Err(error) => {
            if let Some(m) = marker {
                m.confirm_exit();
            }
            return Err(BridgeFailure::plain(&format!(
                "Couldn't start terminal shell: {error}"
            )));
        }
    };

    if let Some(m) = &marker
        && let Err(error) = m.record_pid(pty.child_pid().unwrap_or(0))
    {
        let _ = pty.kill();
        drop(pty);
        if let Some(m) = marker {
            m.confirm_exit();
        }
        return Err(BridgeFailure::from(error));
    }

    let reader = match pty.try_clone_reader() {
        Ok(reader) => reader,
        Err(error) => {
            let _ = pty.kill();
            drop(pty);
            if let Some(m) = marker {
                m.confirm_exit();
            }
            return Err(BridgeFailure::plain(&format!(
                "Couldn't attach terminal output stream: {error}"
            )));
        }
    };

    let worktree_claim = worktree_use.map(|usage| WorktreeClaim {
        _usage: usage,
        marker,
    });

    let canonical_folder = canonicalize_best_effort(&admitted_folder);

    Ok(LaunchedPty {
        pty,
        reader,
        folder: admitted_folder,
        canonical_folder,
        worktree_claim,
    })
}

struct ReaderChunk {
    bytes: Vec<u8>,
    title_update: Option<String>,
    sink: TerminalEventSink,
    sink_generation: u64,
    id: String,
}

fn start_session_tasks(
    session: Arc<TerminalSession>,
    live: Arc<LivePty>,
    mut reader: Box<dyn Read + Send>,
) {
    let (reader_done_tx, reader_done_rx) = tokio::sync::oneshot::channel::<()>();
    let (chunk_tx, mut chunk_rx) = tokio::sync::mpsc::channel::<ReaderChunk>(16);
    let reader_session = Arc::clone(&session);
    let reader_live = Arc::clone(&live);

    let thread_result = std::thread::Builder::new()
        .name("ticketd-pty-reader".into())
        .spawn(move || {
            let mut buf = vec![0u8; PTY_READ_BUFFER_BYTES];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let chunk = &buf[..n];
                        let (sink_and_id, title_update) = {
                            let mut inner = reader_session
                                .inner
                                .lock()
                                .unwrap_or_else(PoisonError::into_inner);
                            if !Arc::ptr_eq(&inner.live, &reader_live) {
                                break;
                            }
                            let title_update = inner.emulator.process(chunk);
                            inner.invalidate_plain_scrollback();
                            if let Some(ref title) = title_update {
                                inner.title = title.clone();
                            }
                            let sink_and_id = inner.sink.as_ref().map(|sink| {
                                (Arc::clone(sink), inner.sink_generation, inner.id.clone())
                            });
                            (sink_and_id, title_update)
                        };
                        if let Some((sink, sink_generation, id)) = sink_and_id
                            && chunk_tx
                                .blocking_send(ReaderChunk {
                                    bytes: chunk.to_vec(),
                                    title_update,
                                    sink,
                                    sink_generation,
                                    id,
                                })
                                .is_err()
                        {
                            break;
                        }
                    }
                }
            }
        });

    if let Err(error) = thread_result {
        tracing::error!(%error, "could not spawn terminal reader thread");
        let _ = live.pty.kill();
    }

    let emitter_session = Arc::clone(&session);
    tokio::spawn(async move {
        let mut last_emit: Option<tokio::time::Instant> = None;
        let mut carryover: Option<ReaderChunk> = None;
        let mut eof = false;
        loop {
            let first = match carryover.take() {
                Some(chunk) => chunk,
                None => {
                    if eof {
                        break;
                    }
                    match chunk_rx.recv().await {
                        Some(chunk) => chunk,
                        None => break,
                    }
                }
            };
            let mut bytes = first.bytes;
            let mut title_update = first.title_update;
            let sink = first.sink;
            let sink_generation = first.sink_generation;
            let id = first.id;

            let idle = last_emit.is_none_or(|prev| prev.elapsed() >= PTY_COALESCE_WINDOW);
            if title_update.is_none() && bytes.len() < PTY_COALESCE_MAX_BYTES {
                if idle {
                    while bytes.len() < PTY_COALESCE_MAX_BYTES && title_update.is_none() {
                        match chunk_rx.try_recv() {
                            Ok(next) => {
                                if sink_generation == next.sink_generation && id == next.id {
                                    bytes.extend_from_slice(&next.bytes);
                                    if next.title_update.is_some() {
                                        title_update = next.title_update;
                                        break;
                                    }
                                } else {
                                    carryover = Some(next);
                                    break;
                                }
                            }
                            Err(tokio::sync::mpsc::error::TryRecvError::Empty) => break,
                            Err(tokio::sync::mpsc::error::TryRecvError::Disconnected) => {
                                eof = true;
                                break;
                            }
                        }
                    }
                } else {
                    let deadline = last_emit
                        .map(|prev| prev + PTY_COALESCE_WINDOW)
                        .unwrap_or_else(tokio::time::Instant::now);
                    let sleep = tokio::time::sleep_until(deadline);
                    tokio::pin!(sleep);
                    while bytes.len() < PTY_COALESCE_MAX_BYTES && title_update.is_none() {
                        tokio::select! {
                            biased;
                            next = chunk_rx.recv() => match next {
                                Some(next) => {
                                    if sink_generation == next.sink_generation && id == next.id {
                                        bytes.extend_from_slice(&next.bytes);
                                        if next.title_update.is_some() {
                                            title_update = next.title_update;
                                            break;
                                        }
                                    } else {
                                        carryover = Some(next);
                                        break;
                                    }
                                }
                                None => {
                                    eof = true;
                                    break;
                                }
                            },
                            () = &mut sleep => break,
                        }
                    }
                }
            }

            let data_base64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
            let _emit = emitter_session.emit_lock.lock().await;
            let sent = sink(TerminalStreamEvent::Output {
                id: id.clone(),
                data_base64,
            });
            if sent && let Some(title) = title_update {
                let _ = sink(TerminalStreamEvent::Title { id, title });
            }
            last_emit = Some(tokio::time::Instant::now());
        }
        let _ = reader_done_tx.send(());
    });

    tokio::spawn(async move {
        let code = live.pty.wait().await.unwrap_or(1);
        let _ = tokio::time::timeout(READER_DRAIN_TIMEOUT, reader_done_rx).await;

        {
            let _emit = session.emit_lock.lock().await;
            let exit_event = {
                let mut inner = session.inner.lock().unwrap_or_else(PoisonError::into_inner);
                if Arc::ptr_eq(&inner.live, &live) {
                    let status = TerminalStatus::Exited { code };
                    inner.status = status;
                    inner
                        .sink
                        .as_ref()
                        .map(|sink| (Arc::clone(sink), inner.id.clone(), status))
                } else {
                    None
                }
            };
            if let Some((sink, id, status)) = exit_event {
                let _ = sink(TerminalStreamEvent::Status {
                    id: id.clone(),
                    status,
                });
                let _ = sink(TerminalStreamEvent::Exit { id, code });
            }
        }

        live.release_worktree_claim();
        live.exit_done.send_replace(true);
    });
}

async fn stop_and_wait_session(session: &TerminalSession) {
    let live = {
        let inner = session.inner.lock().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(&inner.live)
    };
    stop_live_pty(&live).await;
}

async fn stop_and_wait_sessions(sessions: Vec<Arc<TerminalSession>>) {
    if sessions.is_empty() {
        return;
    }
    if let [session] = sessions.as_slice() {
        stop_and_wait_session(session).await;
        return;
    }
    let mut join_set = tokio::task::JoinSet::new();
    for session in sessions {
        join_set.spawn(async move {
            stop_and_wait_session(&session).await;
        });
    }
    while join_set.join_next().await.is_some() {}
}

/// Kills a shell that was started but never registered, and frees its worktree claim.
async fn discard_live_pty(live: &LivePty) {
    kill_off_runtime(&live.pty).await;
    live.release_worktree_claim();
}

/// `OwnedPty::terminate` and `kill` walk the process table (`ps`), so they run on
/// the blocking pool instead of stalling an async worker.
async fn terminate_off_runtime(pty: &Arc<OwnedPty>) {
    let pty = Arc::clone(pty);
    let _ = tokio::task::spawn_blocking(move || pty.terminate()).await;
}

async fn kill_off_runtime(pty: &Arc<OwnedPty>) {
    let pty = Arc::clone(pty);
    let _ = tokio::task::spawn_blocking(move || pty.kill()).await;
}

async fn stop_live_pty(live: &LivePty) {
    if live.pty.try_wait().ok().flatten().is_none() {
        terminate_off_runtime(&live.pty).await;
        let exited = tokio::time::timeout(TERMINATE_GRACE, live.wait_exit_done())
            .await
            .is_ok();
        if !exited {
            kill_off_runtime(&live.pty).await;
        }
    }
    live.wait_exit_done().await;
    live.release_worktree_claim();
}

fn paths_overlap(a: &Path, b: &Path) -> bool {
    a.starts_with(b) || b.starts_with(a)
}

pub(crate) fn canonicalize_best_effort(path: &Path) -> PathBuf {
    if path.as_os_str().is_empty() {
        return PathBuf::new();
    }
    if let Ok(canonical) = std::fs::canonicalize(path) {
        return strip_windows_verbatim_prefix(canonical);
    }
    let mut missing = Vec::new();
    let mut current = path;
    while let Some(last) = {
        let mut parts = current.components();
        let last = parts.next_back();
        current = parts.as_path();
        last
    } {
        if matches!(last, Component::RootDir | Component::Prefix(_)) {
            break;
        }
        missing.push(last);
        let probe = if current.as_os_str().is_empty() && path.is_relative() {
            Path::new(".")
        } else if current.as_os_str().is_empty() {
            break;
        } else {
            current
        };
        if let Ok(mut canonical) = std::fs::canonicalize(probe) {
            for component in missing.into_iter().rev() {
                match component {
                    Component::Normal(name) => canonical.push(name),
                    Component::ParentDir => {
                        canonical.pop();
                    }
                    Component::CurDir | Component::RootDir | Component::Prefix(_) => {}
                }
            }
            return strip_windows_verbatim_prefix(canonical);
        }
        if current.as_os_str().is_empty() {
            break;
        }
    }
    strip_windows_verbatim_prefix(path.to_path_buf())
}

pub(crate) fn canonical_existing_dir(path: &Path) -> Option<PathBuf> {
    if path.as_os_str().is_empty() {
        return None;
    }
    let canonical = std::fs::canonicalize(path).ok()?;
    if !canonical.is_dir() {
        return None;
    }
    Some(strip_windows_verbatim_prefix(canonical))
}

#[cfg(windows)]
fn strip_windows_verbatim_prefix(path: PathBuf) -> PathBuf {
    if let Some(raw) = path.to_str()
        && let Some(rest) = raw.strip_prefix(r"\\?\")
        && rest.as_bytes().get(1) == Some(&b':')
    {
        return PathBuf::from(rest);
    }
    path
}

#[cfg(not(windows))]
fn strip_windows_verbatim_prefix(path: PathBuf) -> PathBuf {
    path
}

fn project_local_folder(project: &Project) -> Option<PathBuf> {
    std::iter::once(&project.path)
        .chain(&project.paths)
        .find_map(|candidate| {
            let trimmed = candidate.trim();
            (!trimmed.is_empty()).then(|| canonical_existing_dir(Path::new(trimmed)))?
        })
}

fn ticket_project_id(
    workspace: &Workspace,
    id_or_ref: &str,
) -> Result<Option<String>, ticketd_core::Error> {
    let filter = TicketFilter {
        limit: 1,
        ..TicketFilter::default()
    };
    let page = workspace.find_ticket_metadata(
        &filter,
        Some(MetadataSelection::Ids(&[id_or_ref.to_owned()])),
        false,
    )?;
    if let Some(ticket) = page.items.into_iter().next() {
        return Ok(ticket.project_id);
    }
    match workspace.show_ticket(id_or_ref) {
        Ok(ticket) => Ok(ticket.project_id),
        Err(ticketd_core::Error::NotFound(_)) => Ok(None),
        Err(error) => Err(error),
    }
}

fn plan_winning_project_folder(
    workspace: &Workspace,
    plan_id: &str,
) -> Result<Option<PathBuf>, ticketd_core::Error> {
    const PAGE: u32 = 100;
    let mut counts: HashMap<String, usize> = HashMap::new();
    let mut offset = 0u32;
    loop {
        let filter = TicketFilter {
            plan: Some(plan_id.to_owned()),
            limit: PAGE,
            offset,
            ..TicketFilter::default()
        };
        let page = workspace.find_ticket_metadata(&filter, None, false)?;
        let count = page.items.len();
        for ticket in page.items {
            if let Some(project_id) = ticket.project_id {
                *counts.entry(project_id).or_default() += 1;
            }
        }
        if count < PAGE as usize {
            break;
        }
        offset = offset.saturating_add(PAGE);
    }
    if counts.is_empty() {
        return Ok(None);
    }
    let projects = workspace.list_projects()?;
    let project_map: HashMap<String, (usize, Option<PathBuf>)> = projects
        .into_iter()
        .enumerate()
        .filter(|(_, project)| counts.contains_key(&project.id))
        .map(|(index, project)| {
            let folder = project_local_folder(&project);
            (project.id, (index, folder))
        })
        .collect();

    let winner = counts
        .into_iter()
        .max_by(|(id_a, count_a), (id_b, count_b)| {
            let has_dir_a = project_map
                .get(id_a)
                .is_some_and(|(_, folder)| folder.is_some());
            let has_dir_b = project_map
                .get(id_b)
                .is_some_and(|(_, folder)| folder.is_some());
            let order_a = project_map.get(id_a).map_or(usize::MAX, |(idx, _)| *idx);
            let order_b = project_map.get(id_b).map_or(usize::MAX, |(idx, _)| *idx);
            count_a
                .cmp(count_b)
                .then_with(|| has_dir_a.cmp(&has_dir_b))
                .then_with(|| order_b.cmp(&order_a))
                .then_with(|| id_b.cmp(id_a))
        });

    Ok(winner.and_then(|(id, _)| project_map.get(&id).and_then(|(_, folder)| folder.clone())))
}

fn resolve_folder_override(raw_override: &str) -> Result<ResolvedTerminalFolder, BridgeFailure> {
    let trimmed = raw_override.trim();
    let canonical = canonical_existing_dir(Path::new(trimmed)).ok_or_else(|| {
        BridgeFailure::coded(
            "not_a_folder",
            "That folder is unavailable. Choose another folder.".into(),
        )
    })?;
    Ok(ResolvedTerminalFolder {
        folder: canonical.to_string_lossy().into_owned(),
        source: TerminalFolderSource::Override,
    })
}

pub fn resolve_terminal_folder(
    workspace: &Workspace,
    owner: &MainObjectOwner,
    folder_override: Option<&str>,
    configured_default: Option<&str>,
    home_dir: Option<PathBuf>,
) -> Result<ResolvedTerminalFolder, BridgeFailure> {
    owner.validate()?;
    if let Some(raw_override) = folder_override {
        return resolve_folder_override(raw_override);
    }

    match owner {
        MainObjectOwner::Chat { id } => {
            if let Ok(chat) = workspace.chat(id)
                && workspace
                    .chat_can_request_execution_folder(&chat)
                    .map_err(BridgeFailure::from)?
            {
                let path = Path::new(&chat.execution_folder);
                let folder = canonical_existing_dir(path).unwrap_or_else(|| path.to_owned());
                return Ok(ResolvedTerminalFolder {
                    folder: folder.to_string_lossy().into_owned(),
                    source: TerminalFolderSource::Chat,
                });
            }
        }
        MainObjectOwner::Ticket { id } => {
            if let Some(path) = workspace
                .owned_worktree_path(&WorktreeOwner::Ticket(id.clone()))
                .map_err(BridgeFailure::from)?
            {
                return Ok(ResolvedTerminalFolder {
                    folder: path.to_string_lossy().into_owned(),
                    source: TerminalFolderSource::TicketProject,
                });
            }
            if let Some(project_id) =
                ticket_project_id(workspace, id).map_err(BridgeFailure::from)?
                && let Ok(project) = workspace.show_project(&project_id)
                && let Some(canonical) = project_local_folder(&project)
            {
                return Ok(ResolvedTerminalFolder {
                    folder: canonical.to_string_lossy().into_owned(),
                    source: TerminalFolderSource::TicketProject,
                });
            }
        }
        MainObjectOwner::Plan { id } => {
            if let Some(path) = workspace
                .owned_worktree_path(&WorktreeOwner::Plan(id.clone()))
                .map_err(BridgeFailure::from)?
            {
                return Ok(ResolvedTerminalFolder {
                    folder: path.to_string_lossy().into_owned(),
                    source: TerminalFolderSource::PlanProject,
                });
            }
            if let Some(canonical) =
                plan_winning_project_folder(workspace, id).map_err(BridgeFailure::from)?
            {
                return Ok(ResolvedTerminalFolder {
                    folder: canonical.to_string_lossy().into_owned(),
                    source: TerminalFolderSource::PlanProject,
                });
            }
        }
        // A board has no folder of its own.
        MainObjectOwner::Board { .. } => {}
    }

    if let Some(raw_default) = configured_default {
        let trimmed = raw_default.trim();
        if !trimmed.is_empty()
            && let Some(canonical) = canonical_existing_dir(Path::new(trimmed))
        {
            return Ok(ResolvedTerminalFolder {
                folder: canonical.to_string_lossy().into_owned(),
                source: TerminalFolderSource::DefaultSetting,
            });
        }
    }

    if let Some(home) = home_dir
        && let Some(canonical) = canonical_existing_dir(&home)
    {
        return Ok(ResolvedTerminalFolder {
            folder: canonical.to_string_lossy().into_owned(),
            source: TerminalFolderSource::Home,
        });
    }

    Err(BridgeFailure::coded(
        "not_a_folder",
        "No starting folder is available on this computer.".into(),
    ))
}
