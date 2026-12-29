//! History and live updates delivered to attached views.

use std::collections::{HashSet, VecDeque};
use std::future::pending;
use std::sync::Arc;

use ticketd_core::{ChatItem, ChatObservationBatch, ChatSnapshot, Error, FailureKind};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::{Instant, timeout};

use crate::host::{
    Activity, CLOSE_TIMEOUT, ChatLive, ChatView, HostError, SNAPSHOT_ITEMS, WorkspaceOpener,
};
use crate::persistence::{Confirmation, Persistence};
use crate::preview::{AttachedHistory, Preview};
use crate::subscription::{self, ChatUpdate, Publisher, Subscription};

use super::{Done, QUEUE_READ_RETRY, Reply, TextBuffer};

struct AttachedView {
    publisher: Publisher,
    /// Locally accepted observations already represented by the attached snapshot.
    preview_through: u64,
    /// Committed changes already represented by the attached snapshot.
    changes_through: i64,
}

pub(super) struct JournalProgress {
    accepted: u64,
    committed: u64,
    workspace_waiting: bool,
    preview_available: bool,
}

impl JournalProgress {
    pub(super) fn new(accepted: u64, confirmation: &Confirmation) -> Self {
        Self {
            accepted,
            committed: confirmation.committed,
            workspace_waiting: confirmation.waiting_for_workspace,
            preview_available: confirmation.waiting_for_workspace || confirmation.failure.is_some(),
        }
    }
}

pub(super) struct HistorySource<'a> {
    pub(super) chat_id: &'a str,
    pub(super) open: &'a WorkspaceOpener,
    pub(super) done: &'a mpsc::UnboundedSender<Done>,
}

pub(super) struct AttachRequest {
    pub(super) start: Option<i64>,
    pub(super) load_earlier: bool,
    pub(super) reply: Reply<(ChatView, Subscription)>,
}

pub(super) enum AttachSnapshot {
    Workspace(Box<ChatSnapshot>),
    Cached { lock_error: Option<Error> },
}

struct AttachRead {
    request: Option<AttachRequest>,
    committed: u64,
    worker: JoinHandle<Result<AttachSnapshot, Error>>,
}

/// Monotonic revision counters for heavy, rarely-changing `ChatLive` fields so
/// `Supervisor::publish()` can skip constructing and deep-cloning `ChatLive` when
/// nothing changed.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct LiveRevisions {
    pub(super) settings: u64,
    pub(super) commands: u64,
    pub(super) context: u64,
    pub(super) sub_agent_direct_input: u64,
}

#[derive(Default)]
pub(super) struct Views {
    preview: Preview,
    attached_history: Option<AttachedHistory>,
    subscribers: Vec<AttachedView>,
    history_reader: Option<JoinHandle<()>>,
    attach_reader: Option<AttachRead>,
    pending_attaches: VecDeque<AttachRequest>,
    retry_history_at: Option<Instant>,
    cursor: i64,
    last_live: Option<ChatLive>,
    last_live_revs: Option<LiveRevisions>,
    unpublished: bool,
}

impl Views {
    pub(super) fn new() -> Self {
        Self {
            unpublished: true,
            ..Self::default()
        }
    }

    pub(super) fn admitted(&mut self, position: u64, batch: &ChatObservationBatch) {
        let items = self.preview.observe(batch, self.cursor);
        self.preview.accepted(position, items);
    }

    pub(super) fn history_changed(&mut self) {
        self.unpublished = true;
    }

    pub(super) fn invalidate_live(&mut self) {
        self.last_live = None;
        self.last_live_revs = None;
    }

    pub(super) fn detach_all(&mut self) {
        self.subscribers.clear();
    }

    pub(super) fn retry_at(&self) -> Option<Instant> {
        self.retry_history_at
    }

    pub(super) fn clear_expired_retry(&mut self, now: Instant) -> bool {
        if self.retry_history_at.is_some_and(|at| at <= now) {
            self.retry_history_at = None;
            true
        } else {
            false
        }
    }

    pub(super) fn remember_snapshot(
        &mut self,
        snapshot: &ChatSnapshot,
        committed: u64,
        has_interaction: impl Fn(&str) -> bool,
    ) {
        // A commit may have landed after publish. Existing views still
        // need its change records, even if this snapshot includes them.
        if self.subscribers.is_empty() {
            self.preview
                .retire_committed(committed, has_interaction, None);
            self.cursor = snapshot.sequence;
        }
        self.attached_history = Some(AttachedHistory::new(snapshot.clone()));
    }

    pub(super) fn cached_window(&self, start: Option<i64>) -> Option<ChatSnapshot> {
        self.attached_history.as_ref()?.window(start)
    }

    pub(super) fn request_attach(&mut self, request: AttachRequest, capacity: usize) {
        self.pending_attaches
            .retain(|request| !request.reply.is_closed());
        if self.pending_attaches.len() >= capacity {
            let _ = request.reply.send(Err(HostError::Working));
        } else {
            self.pending_attaches.push_back(request);
        }
    }

    pub(super) fn read_for_attach(
        &mut self,
        progress: JournalProgress,
        chat_id: &str,
        open: &WorkspaceOpener,
        persistence: &Arc<Persistence>,
    ) {
        if self.attach_reader.is_some() {
            return;
        }
        self.pending_attaches
            .retain(|request| !request.reply.is_closed());
        let Some(request) = self.pending_attaches.pop_front() else {
            return;
        };
        let can_cache = !request.load_earlier
            && self
                .attached_history
                .as_ref()
                .is_some_and(|history| history.covers(request.start));
        let (start, load_earlier) = (request.start, request.load_earlier);
        let chat_id = chat_id.to_owned();
        let open = open.clone();
        let persistence = persistence.clone();
        let worker = tokio::task::spawn_blocking(move || {
            if progress.workspace_waiting && can_cache && !persistence.needs_rebind()? {
                return Ok(AttachSnapshot::Cached { lock_error: None });
            }
            match open().and_then(|workspace| {
                workspace.chat_history_window(&chat_id, SNAPSHOT_ITEMS, start, load_earlier)
            }) {
                Ok(snapshot) => Ok(AttachSnapshot::Workspace(Box::new(snapshot))),
                Err(error)
                    if can_cache
                        && error.kind() == FailureKind::WorkspaceLocked
                        && !persistence.needs_rebind()? =>
                {
                    Ok(AttachSnapshot::Cached {
                        lock_error: Some(error),
                    })
                }
                Err(error) => Err(error),
            }
        });
        self.attach_reader = Some(AttachRead {
            request: Some(request),
            committed: progress.committed,
            worker,
        });
    }

    pub(super) async fn next_attach(
        &mut self,
    ) -> (
        Option<AttachRequest>,
        u64,
        Result<AttachSnapshot, HostError>,
    ) {
        let Some(read) = &mut self.attach_reader else {
            return pending().await;
        };
        let snapshot = (&mut read.worker)
            .await
            .map_err(|_| HostError::Quitting)
            .and_then(|result| result.map_err(HostError::Core));
        let (request, committed) = (read.request.take(), read.committed);
        self.attach_reader = None;
        (request, committed, snapshot)
    }

    pub(super) fn retry_attach(&mut self, request: AttachRequest) {
        self.pending_attaches.push_front(request);
    }

    pub(super) fn snapshot_is_current(&self, snapshot: &ChatSnapshot, committed: u64) -> bool {
        // Another read may have advanced the feed, or a confirmation may have retired
        // previews, while the new snapshot was being read.
        self.preview.retired_through() <= committed
            && snapshot.sequence >= self.cursor
            && self
                .attached_history
                .as_ref()
                .is_none_or(|history| snapshot.sequence >= history.sequence())
    }

    pub(super) fn cancel_attaches(&mut self) {
        self.pending_attaches.clear();
        if let Some(reader) = &mut self.attach_reader {
            reader.request = None;
        }
    }

    pub(super) fn overlay<'a>(
        &self,
        snapshot: &mut ChatSnapshot,
        deferred: impl Iterator<Item = &'a ChatObservationBatch>,
    ) -> HashSet<String> {
        self.preview.overlay(snapshot, deferred)
    }

    pub(super) fn attach(
        &mut self,
        view: ChatView,
        accepted: u64,
        revs: LiveRevisions,
    ) -> (ChatView, Subscription) {
        let (publisher, subscription) = subscription::channel();
        self.publish_live(view.live.clone(), revs);
        self.subscribers.push(AttachedView {
            publisher,
            preview_through: accepted,
            changes_through: view.snapshot.sequence,
        });
        (view, subscription)
    }

    pub(super) fn broadcast(&self, update: ChatUpdate) {
        let Some((last, rest)) = self.subscribers.split_last() else {
            return;
        };
        let bytes = update.bytes();
        for subscriber in rest {
            subscriber.publisher.push_with_bytes(update.clone(), bytes);
        }
        last.publisher.push_with_bytes(update, bytes);
    }

    #[cfg(test)]
    pub(super) fn reading_history(&self) -> bool {
        self.history_reader.is_some()
    }

    #[cfg(test)]
    pub(super) fn cursor(&self) -> i64 {
        self.cursor
    }

    #[cfg(test)]
    pub(super) fn retired_through(&self) -> u64 {
        self.preview.retired_through()
    }

    pub(super) fn publish_before_text(&mut self, through: u64) {
        if self.subscribers.is_empty() || !self.preview.has_unpublished_through(through) {
            return;
        }
        // The authoritative catch-up may still be reading SQLite.
        self.publish_previews_through(through);
    }

    /// Publishes history and changes to live state since the last call.
    pub(super) fn publish(
        &mut self,
        live: Option<(ChatLive, LiveRevisions)>,
        progress: JournalProgress,
        history: HistorySource<'_>,
        shutting_down: bool,
        has_interaction: impl Fn(&str) -> bool,
    ) {
        self.subscribers
            .retain(|subscriber| subscriber.publisher.open());
        let JournalProgress {
            accepted,
            committed,
            workspace_waiting,
            preview_available,
        } = progress;
        if self.subscribers.is_empty() {
            let idle_and_saved = live
                .as_ref()
                .map(|(live, _)| live)
                .or(self.last_live.as_ref())
                .is_some_and(|live| live.activity == Activity::Idle && !live.saving);
            if idle_and_saved {
                self.attached_history = None;
            }
            if let Some((live, revs)) = live {
                self.last_live = Some(live);
                self.last_live_revs = Some(revs);
            }
            if self.attached_history.is_none() {
                self.preview
                    .retire_committed(committed, has_interaction, None);
                return;
            }
        } else if let Some((live, revs)) = live {
            self.set_live(live, revs);
        }

        // A later batch can be blocked even when an earlier batch already committed.
        // Keep that prefix available to the preview feed until views can read it.
        if !workspace_waiting && accepted <= committed {
            self.read_history(committed, history, shutting_down);
        }
        if !self.subscribers.is_empty() {
            let through = if preview_available {
                Some(accepted)
            } else {
                self.preview.should_flush(committed).then_some(committed)
            };
            if let Some(through) = through {
                self.publish_previews_through(through);
            }
        }
        let retire_through = if self.subscribers.is_empty() {
            committed
        } else {
            self.preview.published_through().min(committed)
        };
        if retire_through > self.preview.retired_through() {
            self.preview.retire_committed(
                retire_through,
                has_interaction,
                self.attached_history.as_mut(),
            );
        }
    }

    pub(super) fn publish_previews_through(&mut self, through: u64) {
        if self.subscribers.is_empty() {
            return;
        }
        for (position, items) in self.preview.for_feed(through) {
            if !items.is_empty() {
                let mut bytes = None;
                for subscriber in &self.subscribers {
                    if position > subscriber.preview_through {
                        let update = ChatUpdate::Preview(items.clone());
                        let size = *bytes.get_or_insert_with(|| update.bytes());
                        subscriber.publisher.push_with_bytes(update, size);
                    }
                }
            }
        }
    }

    fn read_history(&mut self, committed: u64, history: HistorySource<'_>, shutting_down: bool) {
        if shutting_down
            || self.history_reader.is_some()
            || self.retry_history_at.is_some_and(|at| at > Instant::now())
        {
            return;
        }
        self.retry_history_at = None;
        if !std::mem::take(&mut self.unpublished) && committed <= self.preview.retired_through() {
            return;
        }
        let chat = history.chat_id.to_owned();
        let open = history.open.clone();
        let done = history.done.clone();
        let cursor = self.cursor;
        self.history_reader = Some(tokio::task::spawn_blocking(move || {
            let result = open().and_then(|workspace| workspace.chat_changes(&chat, cursor, 500));
            drop(open);
            let _ = done.send(Done::HistoryRead {
                cursor,
                committed,
                result,
            });
        }));
    }

    pub(super) async fn finish_history_read(&mut self) -> bool {
        // A blocking read already in flight retains the Workspace journal owner
        // through its opener. Keep the shutdown receipt behind that release.
        self.cancel_attaches();
        let history = self.history_reader.take();
        let attach = self.attach_reader.take().map(|read| read.worker);
        if let Some(reader) = &history {
            reader.abort();
        }
        if let Some(reader) = &attach {
            reader.abort();
        }
        timeout(CLOSE_TIMEOUT, async {
            if let Some(reader) = history {
                let _ = reader.await;
            }
            if let Some(reader) = attach {
                let _ = reader.await;
            }
        })
        .await
        .is_ok()
    }

    pub(super) fn on_history_read(
        &mut self,
        cursor: i64,
        committed: u64,
        result: Result<ticketd_core::ChatCatchUp, Error>,
        text: &[TextBuffer],
        has_interaction: impl Fn(&str) -> bool,
    ) {
        self.history_reader = None;
        if self.cursor != cursor {
            // An attach with no prior subscribers already advanced the cursor.
            self.unpublished = true;
            return;
        }
        match result {
            Ok(ticketd_core::ChatCatchUp::Changes {
                mut changes,
                sequence,
                more,
            }) => {
                self.cursor = sequence;
                if let Some(history) = &mut self.attached_history {
                    history.committed(&changes, sequence);
                }
                // A persisted checkpoint can be shorter than the text already shown.
                for change in &mut changes {
                    if let ticketd_core::ChatRecord::Item(ChatItem::Message(message)) =
                        &mut change.record
                        && !message.complete
                        && let Some(buffer) =
                            text.iter().find(|buffer| buffer.message_id == message.id)
                        && buffer.shown > message.text.len()
                    {
                        message.text = buffer.text[..buffer.shown].to_owned();
                    }
                }
                if !changes.is_empty() && !self.subscribers.is_empty() {
                    if let [only] = self.subscribers.as_slice() {
                        let first = changes
                            .partition_point(|change| change.sequence <= only.changes_through);
                        if first < changes.len() {
                            if first > 0 {
                                changes.drain(..first);
                            }
                            let update = ChatUpdate::Changes(changes);
                            let bytes = update.bytes();
                            only.publisher.push_with_bytes(update, bytes);
                        }
                    } else {
                        let mut full_bytes = None;
                        for subscriber in &self.subscribers {
                            let first = changes.partition_point(|change| {
                                change.sequence <= subscriber.changes_through
                            });
                            if first < changes.len() {
                                let update = ChatUpdate::Changes(changes[first..].to_vec());
                                let bytes = if first == 0 {
                                    *full_bytes.get_or_insert_with(|| update.bytes())
                                } else {
                                    update.bytes()
                                };
                                subscriber.publisher.push_with_bytes(update, bytes);
                            }
                        }
                    }
                }
                self.unpublished |= more;
                if !more {
                    self.preview
                        .retire_committed(committed, has_interaction, None);
                }
            }
            Ok(ticketd_core::ChatCatchUp::Resync) => {
                self.attached_history = None;
                for subscriber in self.subscribers.drain(..) {
                    subscriber.publisher.resync();
                }
            }
            Err(_) => {
                self.unpublished = true;
                self.retry_history_at = Some(Instant::now() + QUEUE_READ_RETRY);
            }
        }
    }

    pub(super) fn last_live(&self) -> Option<&ChatLive> {
        self.last_live.as_ref()
    }

    pub(super) fn last_live_with_revisions(&self) -> Option<(&ChatLive, LiveRevisions)> {
        Some((self.last_live.as_ref()?, self.last_live_revs?))
    }

    pub(super) fn sync_live_revisions(&mut self, revs: LiveRevisions) {
        if self.last_live.is_some() {
            self.last_live_revs = Some(revs);
        }
    }

    pub(super) fn publish_live(&mut self, live: ChatLive, revs: LiveRevisions) {
        if self.last_live.as_ref() != Some(&live) {
            self.set_live(live, revs);
        } else {
            self.last_live_revs = Some(revs);
        }
    }

    fn set_live(&mut self, live: ChatLive, revs: LiveRevisions) {
        if let Some((last, rest)) = self.subscribers.split_last() {
            let update = ChatUpdate::Live(Box::new(live.clone()));
            let bytes = update.bytes();
            for subscriber in rest {
                subscriber.publisher.push_with_bytes(update.clone(), bytes);
            }
            last.publisher.push_with_bytes(update, bytes);
        }
        self.last_live = Some(live);
        self.last_live_revs = Some(revs);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_history_read_started_before_the_current_snapshot_does_not_schedule_a_retry() {
        let mut views = Views {
            cursor: 9,
            ..Views::default()
        };
        views.on_history_read(8, 1, Err(Error::NoDataDirectory), &[], |_| false);

        assert_eq!(views.cursor, 9);
        assert!(views.unpublished);
        assert_eq!(views.retry_at(), None);
    }
}
