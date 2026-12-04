//! Live history from locally accepted observations that have yet to reach the Workspace.

use std::collections::{HashMap, VecDeque};

use ticketd_core::{
    CHAT_TOOL_OUTPUT_LIMIT, ChatChange, ChatInteraction, ChatInteractionState, ChatItem,
    ChatMessage, ChatObservation, ChatObservationBatch, ChatRecord, ChatRole, ChatSnapshot,
    ChatTool, ChatTurn, ChatTurnState,
};

#[derive(Default)]
pub(crate) struct Preview {
    history: VecDeque<(u64, Vec<ChatItem>)>,
    /// Requests whose own batch has committed while the Harness still awaits a decision.
    live_requests: HashMap<String, ChatItem>,
    next_position: i64,
    published_through: u64,
}

impl Preview {
    pub(crate) fn observe(&mut self, batch: &ChatObservationBatch, cursor: i64) -> Vec<ChatItem> {
        let mut items = Vec::new();
        self.next_position = self.next_position.max(cursor);
        for observation in &batch.observations {
            self.next_position += 1;
            let position = self.next_position;
            if let Some(mut item) = self.project(batch, observation, position) {
                if let Some(previous) = self.latest(key(&item)) {
                    set_position(&mut item, previous.position());
                }
                items.push(item);
            }
        }
        items
    }

    pub(crate) fn accepted(&mut self, position: u64, items: Vec<ChatItem>) {
        if !items.is_empty() {
            self.history.push_back((position, items));
        }
    }

    pub(crate) fn committed(&mut self, position: u64, is_live: impl Fn(&str) -> bool) {
        self.live_requests.retain(|id, _| is_live(id));
        while let Some((_, items)) = self
            .history
            .pop_front_if(|(pending, _)| *pending <= position)
        {
            for item in items {
                if let ChatItem::Interaction(request) = &item
                    && is_live(&request.id)
                {
                    self.live_requests.insert(request.id.clone(), item);
                }
            }
        }
    }

    /// The pending records that the attached views have yet to receive.
    pub(crate) fn for_feed(&mut self, committed: u64) -> impl Iterator<Item = &[ChatItem]> {
        let after = committed.max(self.published_through);
        if let Some((position, _)) = self.history.back() {
            self.published_through = after.max(*position);
        }
        let first = self
            .history
            .partition_point(|(position, _)| *position <= after);
        self.history
            .range(first..)
            .map(|(_, items)| items.as_slice())
    }

    pub(crate) fn overlay(&self, snapshot: &mut ChatSnapshot) {
        let mut positions: HashMap<String, usize> = snapshot
            .items
            .iter()
            .enumerate()
            .map(|(index, item)| (key(item).to_owned(), index))
            .collect();
        let mut next_position = snapshot.sequence;
        for (_, pending) in &self.history {
            for item in pending {
                let mut item = item.clone();
                if let Some(&index) = positions.get(key(&item))
                    && let Some(existing) = snapshot.items.get_mut(index)
                {
                    if !matches!(existing, ChatItem::Turn(turn) if turn.state != ChatTurnState::Active)
                    {
                        set_position(&mut item, existing.position());
                        *existing = item;
                    }
                } else {
                    next_position += 1;
                    set_position(&mut item, next_position);
                    if let ChatItem::Turn(turn) = &item {
                        snapshot.chat.active_turn = Some(turn.clone());
                    }
                    positions.insert(key(&item).to_owned(), snapshot.items.len());
                    snapshot.items.push(item);
                }
            }
        }
    }

    fn latest(&self, id: &str) -> Option<&ChatItem> {
        self.history
            .iter()
            .rev()
            .find_map(|(_, items)| items.iter().rev().find(|item| key(item) == id))
    }

    fn project(
        &self,
        batch: &ChatObservationBatch,
        observation: &ChatObservation,
        position: i64,
    ) -> Option<ChatItem> {
        Some(match observation {
            ChatObservation::TurnStarted {
                turn_id,
                native_turn_id,
                origin,
            } => ChatItem::Turn(ChatTurn {
                id: turn_id.clone(),
                position,
                native_turn_id: native_turn_id.clone(),
                state: ChatTurnState::Active,
                detail: None,
                problem: None,
                problem_resets_at: None,
                ending: None,
                started_at: batch
                    .turn_start
                    .as_ref()
                    .and_then(|receipt| receipt.observed_at())
                    .unwrap_or_default()
                    .to_owned(),
                ended_at: None,
                origin: origin.clone(),
            }),
            ChatObservation::AssistantText {
                message_id,
                turn_id,
                owner,
                text,
                complete,
            } => ChatItem::Message(ChatMessage {
                id: message_id.clone(),
                position,
                role: ChatRole::Assistant,
                text: text.clone(),
                attachments: Vec::new(),
                complete: *complete,
                turn_id: turn_id.clone(),
                owner: owner.clone(),
                queued: false,
                editing: false,
                requires_link_context: false,
                note: None,
                attempts: Vec::new(),
                created_at: String::new(),
            }),
            ChatObservation::Tool {
                tool_id,
                turn_id,
                owner,
                name,
                input,
                state,
                output,
            } => {
                let output_start = output.as_ref().map_or(0, |text| {
                    text.ceil_char_boundary(text.len().saturating_sub(CHAT_TOOL_OUTPUT_LIMIT))
                });
                ChatItem::Tool(ChatTool {
                    id: tool_id.clone(),
                    position,
                    turn_id: turn_id.clone(),
                    owner: owner.clone(),
                    name: name.clone(),
                    input: input.clone(),
                    state: *state,
                    output: output.as_ref().map(|text| text[output_start..].to_owned()),
                    output_truncated: output_start > 0,
                    started_at: None,
                })
            }
            ChatObservation::InteractionRequested {
                interaction_id,
                turn_id,
                owner,
                kind,
                native_request_id,
                prompt,
                reason,
                tool_id,
            } => ChatItem::Interaction(ChatInteraction {
                id: interaction_id.clone(),
                position,
                turn_id: turn_id.clone(),
                owner: owner.clone(),
                kind: *kind,
                native_request_id: native_request_id.clone(),
                prompt: prompt.clone(),
                reason: reason.clone(),
                state: ChatInteractionState::Pending,
                response: None,
                tool_id: tool_id.clone(),
                asked_at: None,
                resolved_at: None,
            }),
            ChatObservation::InteractionResolved {
                interaction_id,
                state,
                response,
            } => {
                let original = self
                    .latest(interaction_id)
                    .or_else(|| self.live_requests.get(interaction_id))?;
                let ChatItem::Interaction(original) = original else {
                    return None;
                };
                ChatItem::Interaction(ChatInteraction {
                    state: *state,
                    response: response.clone(),
                    ..original.clone()
                })
            }
            _ => return None,
        })
    }
}

/// The last attached history window, followed in the supervisor's generation.
pub(crate) struct AttachedHistory(ChatSnapshot);

impl AttachedHistory {
    pub(crate) fn new(snapshot: ChatSnapshot) -> Self {
        let mut history = Self(snapshot);
        history.bound();
        history
    }

    pub(crate) fn window(&self, start: Option<i64>) -> Option<ChatSnapshot> {
        let snapshot = &self.0;
        if start.is_some_and(|start| {
            snapshot.earlier
                && snapshot
                    .items
                    .first()
                    .is_none_or(|item| item.position() > start)
        }) {
            return None;
        }
        let mut snapshot = snapshot.clone();
        if let Some(start) = start {
            let before = snapshot
                .items
                .partition_point(|item| item.position() < start);
            snapshot.earlier |= before > 0;
            snapshot.items.drain(..before);
        }
        Some(snapshot)
    }

    pub(crate) fn accepted(&mut self, items: &[ChatItem]) {
        let mut position = self
            .0
            .items
            .last()
            .map_or(self.0.sequence, ChatItem::position)
            .max(self.0.sequence);
        for item in items {
            let mut item = item.clone();
            if let Some(old) = self.0.items.iter().find(|old| key(old) == key(&item)) {
                set_position(&mut item, old.position());
            } else {
                position += 1;
                set_position(&mut item, position);
            }
            self.item(item);
        }
        self.bound();
    }

    pub(crate) fn committed(&mut self, changes: &[ChatChange], sequence: i64) {
        for change in changes {
            match &change.record {
                ChatRecord::Chat(chat) => self.0.chat = chat.clone(),
                ChatRecord::Item(item) => self.item(item.clone()),
                ChatRecord::SubAgent(agent) => {
                    if let Some(old) = self.0.sub_agents.iter_mut().find(|old| old.id == agent.id) {
                        *old = agent.clone();
                    } else {
                        self.0.sub_agents.push(agent.clone());
                    }
                }
            }
        }
        self.0.sequence = sequence;
        self.bound();
    }

    fn item(&mut self, item: ChatItem) {
        if let ChatItem::Turn(turn) = &item {
            if turn.state == ChatTurnState::Active {
                self.0.chat.active_turn = Some(turn.clone());
            } else if self
                .0
                .chat
                .active_turn
                .as_ref()
                .is_some_and(|active| active.id == turn.id)
            {
                self.0.chat.active_turn = None;
            }
        }
        if let Some(old) = self.0.items.iter_mut().find(|old| key(old) == key(&item)) {
            *old = item;
        } else if !self.0.earlier
            || self
                .0
                .items
                .first()
                .is_none_or(|first| item.position() >= first.position())
        {
            self.0.items.push(item);
        }
    }

    fn bound(&mut self) {
        self.0.items.sort_by_key(ChatItem::position);
        let overflow = self.0.items.len().saturating_sub(crate::SNAPSHOT_ITEMS);
        self.0.earlier |= overflow > 0;
        self.0.items.drain(..overflow);
    }
}

fn key(item: &ChatItem) -> &str {
    match item {
        ChatItem::Turn(turn) => &turn.id,
        ChatItem::Message(message) => &message.id,
        ChatItem::Tool(tool) => &tool.id,
        ChatItem::Interaction(request) => &request.id,
        ChatItem::Session(session) => &session.id,
        ChatItem::SubAgentRun(run) => &run.id,
        ChatItem::Notice(notice) => &notice.id,
    }
}

fn set_position(item: &mut ChatItem, position: i64) {
    match item {
        ChatItem::Turn(turn) => turn.position = position,
        ChatItem::Message(message) => message.position = position,
        ChatItem::Tool(tool) => tool.position = position,
        ChatItem::Interaction(request) => request.position = position,
        ChatItem::Session(session) => session.position = position,
        ChatItem::SubAgentRun(run) => run.position = position,
        ChatItem::Notice(notice) => notice.position = position,
    }
}
