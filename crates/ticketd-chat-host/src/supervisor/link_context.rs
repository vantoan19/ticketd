use std::{collections::VecDeque, sync::Arc, time::Duration};

use ticketd_core::{ChatObservation, ChatOwner, ChatToolState};
use tokio::time::Instant;
use uuid::Uuid;

use crate::host::CONTEXT_RECORD_NAME;

const LINK_CONTEXT_RETRY: Duration = Duration::from_secs(1);
pub(super) const MAX_PENDING_CONTEXTS: usize = 64;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum ContextRefreshScope {
    LinkedInput,
    NextTurn,
}

#[derive(Clone, Copy)]
enum Refresh {
    Reading {
        request: Uuid,
        retrying: bool,
        scope: ContextRefreshScope,
    },
    RetryAt {
        at: Instant,
        armed: bool,
        scope: ContextRefreshScope,
    },
}

#[derive(Clone)]
pub(super) struct Links {
    pub(super) text: Arc<str>,
    silent_seq: Option<i64>,
}

struct Transfer {
    attempt: String,
    links: Option<Links>,
    guide_title: Option<String>,
}

#[derive(Default)]
pub(super) struct LinkContext {
    next: Option<Links>,
    pending: VecDeque<Transfer>,
    refresh: Option<Refresh>,
}

pub(super) struct SessionContext {
    delivered: Option<Arc<str>>,
    seen_silent_seq: Option<i64>,
    guide_given: bool,
}

impl SessionContext {
    pub(super) fn new(previous: Option<String>, seen_silent_seq: Option<i64>) -> Self {
        let guide_given = previous.is_some();
        Self {
            delivered: previous.filter(|text| !text.is_empty()).map(Arc::from),
            seen_silent_seq,
            guide_given,
        }
    }

    /// The session was told of the Chat's records and its guide another way.
    pub(super) fn told(&mut self, links: Option<String>, silent_seq: Option<i64>) {
        self.delivered = links.map(Into::into);
        self.seen_silent_seq = silent_seq;
        self.guide_given = true;
    }

    pub(super) fn guide_given(&self) -> bool {
        self.guide_given
    }

    pub(super) fn forget_sequence(&mut self) {
        self.seen_silent_seq = None;
    }
}

impl LinkContext {
    pub(super) fn runtime_gone(&mut self) {
        self.refresh = None;
        self.pending.clear();
    }

    pub(super) fn refresh_pending(&self) -> bool {
        self.refresh.is_some()
    }

    pub(super) fn blocks_automatic_turn(&self) -> bool {
        matches!(
            self.refresh,
            Some(
                Refresh::Reading {
                    scope: ContextRefreshScope::NextTurn,
                    ..
                } | Refresh::RetryAt {
                    scope: ContextRefreshScope::NextTurn,
                    ..
                }
            )
        )
    }

    pub(super) fn begin_read(&mut self, mut scope: ContextRefreshScope) -> Option<Uuid> {
        let retrying = match self.refresh {
            Some(Refresh::RetryAt {
                at,
                armed,
                scope: previous,
            }) => {
                if previous == ContextRefreshScope::NextTurn {
                    scope = previous;
                }
                if at > Instant::now() {
                    self.refresh = Some(Refresh::RetryAt { at, armed, scope });
                    return None;
                }
                true
            }
            Some(Refresh::Reading {
                retrying,
                scope: previous,
                ..
            }) => {
                if previous == ContextRefreshScope::NextTurn {
                    scope = previous;
                }
                retrying
            }
            None => false,
        };
        let request = Uuid::new_v4();
        self.refresh = Some(Refresh::Reading {
            request,
            retrying,
            scope,
        });
        Some(request)
    }

    pub(super) fn is_current_read(&self, request: Uuid) -> bool {
        matches!(self.refresh, Some(Refresh::Reading { request: latest, .. }) if latest == request)
    }

    pub(super) fn retry_at(&self) -> Option<Instant> {
        match self.refresh {
            Some(Refresh::RetryAt { at, armed, scope })
                if armed || scope == ContextRefreshScope::NextTurn =>
            {
                Some(at)
            }
            _ => None,
        }
    }

    pub(super) fn schedule_retry(&mut self, scope: ContextRefreshScope) {
        self.refresh = Some(Refresh::RetryAt {
            at: Instant::now() + LINK_CONTEXT_RETRY,
            armed: false,
            scope,
        });
    }

    pub(super) fn arm_retry(&mut self, enabled: bool) {
        if let Some(Refresh::RetryAt { armed, .. }) = &mut self.refresh {
            *armed = enabled;
        }
    }

    /// Apply only the latest read for the current session. A failure returns
    /// whether its notice was already reported during this retry sequence.
    pub(super) fn read_finished(
        &mut self,
        session: &mut SessionContext,
        request: Uuid,
        silent_seq: Option<i64>,
        report: Result<Option<String>, String>,
    ) -> Option<(String, bool)> {
        let Some(Refresh::Reading {
            request: latest,
            retrying,
            scope,
        }) = self.refresh
        else {
            return None;
        };
        if request != latest {
            return None;
        }
        self.refresh = None;
        match report {
            Ok(Some(text)) => {
                let changed = match (session.seen_silent_seq, silent_seq) {
                    (Some(seen), Some(latest)) => seen != latest,
                    _ => true,
                };
                if changed || self.given(session) != Some(text.as_str()) {
                    self.set(text, silent_seq);
                }
                session.seen_silent_seq = silent_seq;
                None
            }
            Ok(None) => {
                self.clear(session);
                session.seen_silent_seq = silent_seq;
                None
            }
            Err(error) => {
                self.schedule_retry(scope);
                Some((error, retrying))
            }
        }
    }

    pub(super) fn has_pending_delivery(&self) -> bool {
        self.next.is_some() || self.last_pending_links().is_some()
    }

    fn last_pending_links(&self) -> Option<&Links> {
        self.pending
            .iter()
            .rev()
            .find_map(|transfer| transfer.links.as_ref())
    }

    pub(super) fn given<'a>(&'a self, session: &'a SessionContext) -> Option<&'a str> {
        self.next
            .as_ref()
            .or_else(|| self.last_pending_links())
            .map(|links| links.text.as_ref())
            .or(session.delivered.as_deref())
    }

    pub(super) fn set(&mut self, text: String, silent_seq: Option<i64>) {
        let retained = self
            .pending
            .iter()
            .filter_map(|transfer| transfer.links.as_ref())
            .find(|links| links.text.as_ref() == text)
            .map(|links| links.text.clone());
        self.next = Some(Links {
            text: retained.unwrap_or_else(|| Arc::from(text)),
            silent_seq,
        });
    }

    pub(super) fn clear(&mut self, session: &mut SessionContext) {
        self.next = None;
        session.delivered = None;
    }

    /// A written turn can time out before receiving its context.
    pub(super) fn take_for_dispatch(&mut self) -> Option<Links> {
        self.next
            .take()
            .or_else(|| self.last_pending_links().cloned())
    }

    pub(super) fn sent(
        &mut self,
        attempt: String,
        links: Option<Links>,
        guide_title: Option<String>,
    ) {
        if links.is_none() && guide_title.is_none() {
            return;
        }
        // An older attempt can still settle delivery without a context record.
        if self.pending.len() == MAX_PENDING_CONTEXTS {
            self.pending.pop_front();
        }
        self.pending.push_back(Transfer {
            attempt,
            links,
            guide_title,
        });
    }

    pub(super) fn rejected(&mut self, attempt: &str) {
        if let Some(index) = self.position(attempt)
            && let Some(transfer) = self.pending.remove(index)
            && let Some(links) = transfer.links
            && self
                .pending
                .range(index..)
                .all(|later| later.links.is_none())
            && self.next.is_none()
        {
            self.next = Some(links);
        }
    }

    pub(super) fn confirmed(
        &mut self,
        session: &mut SessionContext,
        attempt: &str,
        turn_id: &str,
        observations: &mut Vec<ChatObservation>,
    ) {
        let Some(index) = self.position(attempt) else {
            return;
        };
        let Some(transfer) = self.pending.remove(index) else {
            return;
        };
        if let Some(links) = &transfer.links {
            // Older link transfers cannot replace a newer confirmed one.
            self.pending.drain(..index);
            session.delivered = Some(links.text.clone());
        }
        if transfer.links.is_some() || !session.guide_given {
            session.guide_given = true;
            let tool_id = format!("{turn_id}:ticketd-context");
            observations.push(ChatObservation::Tool {
                tool_id: tool_id.clone(),
                turn_id: Some(turn_id.to_owned()),
                owner: ChatOwner::Main,
                name: CONTEXT_RECORD_NAME.to_owned(),
                input: transfer
                    .links
                    .as_ref()
                    .map_or("", |links| links.text.as_ref())
                    .to_owned(),
                state: ChatToolState::Completed,
                output: transfer.guide_title,
            });
            if let Some(silent_link_seq) = transfer.links.and_then(|links| links.silent_seq) {
                observations.push(ChatObservation::LinkContextRecorded {
                    tool_id,
                    silent_link_seq,
                });
            }
        }
    }

    fn position(&self, attempt: &str) -> Option<usize> {
        self.pending
            .iter()
            .position(|transfer| transfer.attempt == attempt)
    }
}

#[cfg(test)]
impl LinkContext {
    pub(super) fn clear_retry(&mut self) {
        self.refresh = None;
    }

    pub(super) fn next_link_text(&self) -> Option<Arc<str>> {
        self.next.as_ref().map(|links| links.text.clone())
    }

    pub(super) fn pending_links_share(&self, original: &Arc<str>) -> bool {
        self.pending.iter().all(|transfer| {
            transfer
                .links
                .as_ref()
                .is_some_and(|links| Arc::ptr_eq(&links.text, original))
        })
    }

    pub(super) fn next_text(&self) -> Option<&str> {
        self.next.as_ref().map(|links| links.text.as_ref())
    }

    pub(super) fn pending_text(&self) -> Option<&str> {
        self.last_pending_links().map(|links| links.text.as_ref())
    }

    pub(super) fn pending_attempts(
        &self,
    ) -> impl DoubleEndedIterator<Item = &str> + ExactSizeIterator {
        self.pending
            .iter()
            .map(|transfer| transfer.attempt.as_str())
    }

    pub(super) fn current_read(&self) -> Option<Uuid> {
        match self.refresh {
            Some(Refresh::Reading { request, .. }) => Some(request),
            _ => None,
        }
    }
}

#[cfg(test)]
impl SessionContext {
    pub(super) fn set_delivered(&mut self, text: &str) {
        self.delivered = Some(text.into());
    }

    pub(super) fn seen_silent_seq(&self) -> Option<i64> {
        self.seen_silent_seq
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_older_transfer_cannot_overwrite_confirmed_links() {
        let mut links = LinkContext::default();
        let mut session = SessionContext::new(None, None);
        links.set("old link".into(), Some(1));
        let first = links.take_for_dispatch();
        links.sent("first".into(), first, None);
        links.set("current link".into(), Some(2));
        let second = links.take_for_dispatch();
        links.sent("second".into(), second, None);

        let mut observations = Vec::new();
        links.confirmed(&mut session, "second", "turn-2", &mut observations);
        links.confirmed(&mut session, "first", "turn-1", &mut observations);
        assert_eq!(links.given(&session), Some("current link"));
        assert!(matches!(
            observations.as_slice(),
            [
                ChatObservation::Tool { .. },
                ChatObservation::LinkContextRecorded {
                    silent_link_seq: 2,
                    ..
                }
            ]
        ));
    }
}
