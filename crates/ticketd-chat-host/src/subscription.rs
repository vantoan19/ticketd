//! A view's bounded feed of one Chat. A view that falls behind is told to resync
//! instead of holding an unbounded backlog.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use ticketd_core::{ChatChange, ChatItem};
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

struct CountingWriter(usize);

impl std::io::Write for CountingWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0 = self.0.saturating_add(buf.len());
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn serialized_json_len<T: serde::Serialize + ?Sized>(value: &T) -> usize {
    let mut counter = CountingWriter(0);
    match serde_json::to_writer(&mut counter, value) {
        Ok(()) => counter.0,
        Err(_) => 0,
    }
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
            Self::Changes(changes) => serialized_json_len(changes),
            Self::Preview(items) => serialized_json_len(items),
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
    use ticketd_core::{ChatNotice, ChatRecord};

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
