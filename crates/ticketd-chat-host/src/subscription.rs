//! A view's bounded feed of one Chat. A view that falls behind is told to resync
//! instead of holding an unbounded backlog.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use ticketd_core::{ChatChange, ChatItem, ChatRecord};
use tokio::sync::Notify;

use crate::host::ChatLive;

/// Provisional bounds, to be measured in #267.
pub const SUBSCRIBER_BACKLOG_ITEMS: usize = 1_000;
pub const SUBSCRIBER_BACKLOG_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatUpdate {
    /// Committed records in change order. Apply as upserts keyed by ID.
    Changes(Vec<ChatChange>),
    /// Locally accepted history presented under the same IDs the commit will use.
    Preview(Vec<ChatItem>),
    /// Streamed assistant text not yet committed. Append `delta` to the message; a later
    /// change for the same message replaces its text.
    Text {
        message_id: String,
        turn_id: String,
        delta: String,
    },
    /// State that exists only while the host runs. Boxed: it is far larger than the
    /// other updates.
    Live(Box<ChatLive>),
    /// The view fell behind. This is the last update; attach again for a new snapshot.
    Resync,
}

fn opt_str_len(value: &Option<String>) -> usize {
    value.as_deref().map_or(0, str::len)
}

fn estimated_item_bytes(item: &ChatItem) -> usize {
    match item {
        ChatItem::Session(session) => 128usize
            .saturating_add(session.id.len())
            .saturating_add(session.native_session_id.len())
            .saturating_add(session.started_at.len()),
        ChatItem::Message(message) => {
            let mut bytes = 192usize
                .saturating_add(message.id.len())
                .saturating_add(message.text.len())
                .saturating_add(opt_str_len(&message.turn_id))
                .saturating_add(opt_str_len(&message.native_sub_agent_run_id))
                .saturating_add(message.created_at.len())
                .saturating_add(message.attachments.len().saturating_mul(128));
            if let Some(note) = &message.note {
                bytes = bytes.saturating_add(64).saturating_add(note.text.len());
                for id in &note.sub_agents {
                    bytes = bytes.saturating_add(id.len().saturating_add(4));
                }
                for id in &note.background_tasks {
                    bytes = bytes.saturating_add(id.len().saturating_add(4));
                }
            }
            for attempt in &message.attempts {
                bytes = bytes
                    .saturating_add(96)
                    .saturating_add(attempt.id.len())
                    .saturating_add(opt_str_len(&attempt.turn_id))
                    .saturating_add(opt_str_len(&attempt.detail));
            }
            bytes
        }
        ChatItem::Turn(turn) => 192usize
            .saturating_add(turn.id.len())
            .saturating_add(opt_str_len(&turn.native_turn_id))
            .saturating_add(opt_str_len(&turn.detail))
            .saturating_add(opt_str_len(&turn.problem))
            .saturating_add(opt_str_len(&turn.ending))
            .saturating_add(turn.started_at.len())
            .saturating_add(opt_str_len(&turn.ended_at))
            .saturating_add(opt_str_len(&turn.branch_point_id)),
        ChatItem::Tool(tool) => 192usize
            .saturating_add(tool.id.len())
            .saturating_add(opt_str_len(&tool.turn_id))
            .saturating_add(tool.name.len())
            .saturating_add(tool.input.len())
            .saturating_add(opt_str_len(&tool.output))
            .saturating_add(opt_str_len(&tool.started_at)),
        ChatItem::Interaction(interaction) => 192usize
            .saturating_add(interaction.id.len())
            .saturating_add(opt_str_len(&interaction.turn_id))
            .saturating_add(opt_str_len(&interaction.native_request_id))
            .saturating_add(interaction.prompt.len())
            .saturating_add(opt_str_len(&interaction.reason))
            .saturating_add(opt_str_len(&interaction.response))
            .saturating_add(opt_str_len(&interaction.tool_id)),
        ChatItem::Notice(notice) => 128usize
            .saturating_add(notice.id.len())
            .saturating_add(notice.text.len())
            .saturating_add(notice.created_at.len()),
        ChatItem::SubAgentRun(run) => 192usize
            .saturating_add(run.id.len())
            .saturating_add(run.sub_agent.len())
            .saturating_add(opt_str_len(&run.native_run_id))
            .saturating_add(opt_str_len(&run.turn_id))
            .saturating_add(opt_str_len(&run.tool_id))
            .saturating_add(opt_str_len(&run.stop_reason))
            .saturating_add(opt_str_len(&run.detail))
            .saturating_add(run.started_at.len())
            .saturating_add(opt_str_len(&run.ended_at)),
    }
}

fn estimated_change_bytes(change: &ChatChange) -> usize {
    let record_bytes = match &change.record {
        ChatRecord::Chat(chat) => {
            let mut bytes = 320usize
                .saturating_add(chat.id.len())
                .saturating_add(opt_str_len(&chat.title))
                .saturating_add(chat.harness.len())
                .saturating_add(chat.execution_folder.len())
                .saturating_add(opt_str_len(&chat.effective_settings))
                .saturating_add(opt_str_len(&chat.native_session_id))
                .saturating_add(chat.links.len().saturating_mul(64));
            for id in &chat.restart_notice {
                bytes = bytes.saturating_add(id.len().saturating_add(4));
            }
            if let Some(turn) = &chat.active_turn {
                bytes = bytes
                    .saturating_add(192)
                    .saturating_add(turn.id.len())
                    .saturating_add(opt_str_len(&turn.detail))
                    .saturating_add(opt_str_len(&turn.problem));
            }
            bytes
        }
        ChatRecord::Item(item) => estimated_item_bytes(item),
        ChatRecord::SubAgent(sub_agent) => {
            let mut bytes = 192usize
                .saturating_add(sub_agent.id.len())
                .saturating_add(sub_agent.native_id.len())
                .saturating_add(opt_str_len(&sub_agent.parent))
                .saturating_add(opt_str_len(&sub_agent.tool_id))
                .saturating_add(sub_agent.payload.len());
            for run in &sub_agent.runs {
                bytes = bytes
                    .saturating_add(192)
                    .saturating_add(run.id.len())
                    .saturating_add(run.sub_agent.len())
                    .saturating_add(opt_str_len(&run.detail));
            }
            bytes
        }
        ChatRecord::BackgroundTask(task) => 256usize
            .saturating_add(task.id.len())
            .saturating_add(task.native_id.len())
            .saturating_add(opt_str_len(&task.run_id))
            .saturating_add(opt_str_len(&task.owner))
            .saturating_add(opt_str_len(&task.tool_id))
            .saturating_add(opt_str_len(&task.turn_id))
            .saturating_add(opt_str_len(&task.title))
            .saturating_add(opt_str_len(&task.command))
            .saturating_add(opt_str_len(&task.summary))
            .saturating_add(opt_str_len(&task.output_file))
            .saturating_add(task.output_preview.len())
            .saturating_add(opt_str_len(&task.detail))
            .saturating_add(task.payload.len()),
    };
    32usize.saturating_add(record_bytes)
}

impl ChatUpdate {
    fn items(&self) -> usize {
        match self {
            Self::Changes(changes) => changes.len().max(1),
            Self::Preview(items) => items.len().max(1),
            Self::Text { .. } | Self::Live(_) | Self::Resync => 1,
        }
    }

    pub(crate) fn bytes(&self) -> usize {
        match self {
            Self::Changes(changes) => changes.iter().fold(2usize, |acc, change| {
                acc.saturating_add(estimated_change_bytes(change))
            }),
            Self::Preview(items) => items.iter().fold(2usize, |acc, item| {
                acc.saturating_add(estimated_item_bytes(item))
            }),
            Self::Text { delta, .. } => delta.len(),
            Self::Live(_) | Self::Resync => 256,
        }
    }
}

#[derive(Debug, Default)]
struct Backlog {
    updates: VecDeque<(ChatUpdate, usize)>,
    items: usize,
    bytes: usize,
    closed: bool,
}

impl Backlog {
    fn resync(&mut self) {
        self.updates.clear();
        self.updates.push_back((ChatUpdate::Resync, 0));
        self.items = 1;
        self.bytes = 0;
        self.closed = true;
    }
}

#[derive(Debug, Default)]
struct Shared {
    backlog: Mutex<Backlog>,
    wake: Notify,
}

impl Shared {
    fn backlog(&self) -> MutexGuard<'_, Backlog> {
        self.backlog.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The view's end. Dropping it detaches the view; the Chat keeps running.
#[derive(Debug)]
pub struct Subscription {
    shared: Arc<Shared>,
}

impl Subscription {
    /// The next update, or `None` once the feed has ended.
    pub async fn next(&mut self) -> Option<ChatUpdate> {
        loop {
            {
                let mut backlog = self.shared.backlog();
                if let Some((update, bytes)) = backlog.updates.pop_front() {
                    backlog.items -= update.items();
                    backlog.bytes -= bytes;
                    return Some(update);
                }
                if backlog.closed {
                    return None;
                }
            }
            self.shared.wake.notified().await;
        }
    }
}

#[derive(Debug)]
pub(crate) struct Publisher {
    shared: Arc<Shared>,
}

pub(crate) fn channel() -> (Publisher, Subscription) {
    let shared = Arc::new(Shared::default());
    (
        Publisher {
            shared: shared.clone(),
        },
        Subscription { shared },
    )
}

impl Drop for Publisher {
    /// A supervisor that ends, however it ends, ends its views' feeds: what is already
    /// queued is still delivered, then `next` returns `None`.
    fn drop(&mut self) {
        self.shared.backlog().closed = true;
        self.shared.wake.notify_one();
    }
}

impl Publisher {
    /// False once the view is gone or was told to resync.
    pub(crate) fn open(&self) -> bool {
        Arc::strong_count(&self.shared) > 1 && !self.shared.backlog().closed
    }

    #[cfg(test)]
    pub(crate) fn push(&self, update: ChatUpdate) {
        let bytes = update.bytes();
        self.push_with_bytes(update, bytes);
    }

    pub(crate) fn push_with_bytes(&self, update: ChatUpdate, bytes: usize) {
        let items = update.items();
        let mut backlog = self.shared.backlog();
        if backlog.closed {
            return;
        }
        if backlog.items + items > SUBSCRIBER_BACKLOG_ITEMS
            || backlog.bytes + bytes > SUBSCRIBER_BACKLOG_BYTES
        {
            backlog.resync();
        } else {
            backlog.updates.push_back((update, bytes));
            backlog.items += items;
            backlog.bytes += bytes;
        }
        drop(backlog);
        self.shared.wake.notify_one();
    }

    pub(crate) fn resync(&self) {
        self.shared.backlog().resync();
        self.shared.wake.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ticketd_core::ChatNotice;

    fn text(bytes: usize) -> ChatUpdate {
        ChatUpdate::Text {
            message_id: "m".to_owned(),
            turn_id: "t".to_owned(),
            delta: "x".repeat(bytes),
        }
    }

    #[tokio::test]
    async fn a_backlog_over_the_byte_bound_is_replaced_by_one_resync() {
        let (publisher, mut subscription) = channel();
        publisher.push(text(SUBSCRIBER_BACKLOG_BYTES));
        assert!(publisher.open());

        publisher.push(text(1));

        assert!(!publisher.open());
        assert_eq!(subscription.next().await, Some(ChatUpdate::Resync));
        assert_eq!(subscription.next().await, None);
    }

    #[tokio::test]
    async fn a_backlog_counts_the_records_inside_both_kinds_of_batch() {
        let (publisher, mut subscription) = channel();
        let item = ChatItem::Notice(ChatNotice {
            id: "notice".to_owned(),
            position: 1,
            text: "A notice".to_owned(),
            created_at: String::new(),
            from_harness: false,
            sub_agents_stopped: None,
        });
        let half = SUBSCRIBER_BACKLOG_ITEMS / 2;
        let changes = ChatUpdate::Changes(vec![
            ChatChange {
                sequence: 1,
                record: ChatRecord::Item(item.clone()),
            };
            half
        ]);
        let preview = ChatUpdate::Preview(vec![item; SUBSCRIBER_BACKLOG_ITEMS - half]);
        publisher.push(changes.clone());
        publisher.push(preview);
        assert!(publisher.open(), "the exact item bound fits");

        assert_eq!(subscription.next().await, Some(changes.clone()));
        publisher.push(changes);
        assert!(publisher.open(), "reading a batch frees its items");

        publisher.push(text(1));
        assert!(!publisher.open());
        assert_eq!(subscription.next().await, Some(ChatUpdate::Resync));
        assert_eq!(subscription.next().await, None);
    }

    #[tokio::test]
    async fn a_feed_ends_when_its_publisher_is_dropped() {
        let (publisher, mut subscription) = channel();
        publisher.push(text(1));
        let waiting = tokio::spawn(async move {
            let first = subscription.next().await;
            (first, subscription.next().await)
        });

        drop(publisher);

        let (first, second) = waiting.await.expect("the reader finishes");
        assert_eq!(first, Some(text(1)));
        assert_eq!(second, None);
    }
}
