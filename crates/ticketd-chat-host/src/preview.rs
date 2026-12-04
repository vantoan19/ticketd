//! Current history from committed records and locally accepted observations.

use std::collections::{HashMap, VecDeque};

use ticketd_core::{
    CHAT_TOOL_OUTPUT_LIMIT, ChatChange, ChatInteraction, ChatInteractionState, ChatItem,
    ChatMessage, ChatObservation, ChatObservationBatch, ChatRecord, ChatRole, ChatSnapshot,
    ChatTool, ChatTurn, ChatTurnState,
};

#[derive(Default)]
pub(crate) struct Preview {
    history: VecDeque<(u64, Vec<Projection>)>,
    /// Requests whose own batch has committed while the Harness still awaits a decision.
    live_requests: HashMap<String, ChatItem>,
    next_position: i64,
    published_through: u64,
    /// Journal position covered by a Workspace read, or discarded when no view needs it.
    committed_through: u64,
}

impl Preview {
    pub(crate) fn observe(&mut self, batch: &ChatObservationBatch, cursor: i64) -> Vec<Projection> {
        let mut items = Vec::new();
        self.next_position = self.next_position.max(cursor);
        for observation in &batch.observations {
            self.next_position += 1;
            let position = self.next_position;
            if let Some(mut item) = self.project(batch, observation, position) {
                if let Some(previous) = self.latest(key(&item.item)) {
                    set_position(&mut item.item, previous.position());
                }
                items.push(item);
            }
        }
        items
    }

    pub(crate) fn accepted(&mut self, position: u64, items: Vec<Projection>) {
        if !items.is_empty() {
            self.history.push_back((position, items));
        }
    }

    pub(crate) fn committed_through(&self) -> u64 {
        self.committed_through
    }

    pub(crate) fn committed(&mut self, position: u64, is_live: impl Fn(&str) -> bool) {
        self.committed_through = self.committed_through.max(position);
        self.live_requests.retain(|id, _| is_live(id));
        while let Some((_, items)) = self
            .history
            .pop_front_if(|(pending, _)| *pending <= position)
        {
            for projection in items {
                if let ChatItem::Interaction(request) = &projection.item
                    && is_live(&request.id)
                {
                    self.live_requests
                        .insert(request.id.clone(), projection.item);
                }
            }
        }
    }

    /// Text checkpoints reach attached views as deltas. Other pending records retain order,
    /// including a committed prefix if the Workspace read could not catch the view up.
    pub(crate) fn for_feed(&mut self) -> impl Iterator<Item = Vec<ChatItem>> {
        let after = self.committed_through.max(self.published_through);
        if let Some((position, _)) = self.history.back() {
            self.published_through = after.max(*position);
        }
        let first = self
            .history
            .partition_point(|(position, _)| *position <= after);
        self.history.range(first..).map(|(_, items)| {
            items
                .iter()
                .filter_map(|projection| match &projection.item {
                    ChatItem::Message(message) if !message.complete => None,
                    item => Some(item.clone()),
                })
                .collect()
        })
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
            for projection in pending {
                if let Some(&index) = positions.get(key(&projection.item))
                    && let Some(existing) = snapshot.items.get_mut(index)
                {
                    projection.update(existing);
                } else if projection.append_from.is_none_or(|offset| offset == 0) {
                    let mut item = projection.item.clone();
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
            .flat_map(|(_, items)| items.iter().rev())
            .map(|projection| &projection.item)
            .find(|item| key(item) == id)
    }

    fn project(
        &self,
        batch: &ChatObservationBatch,
        observation: &ChatObservation,
        position: i64,
    ) -> Option<Projection> {
        let mut append_from = None;
        let item = match observation {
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
            } => ChatItem::Message(assistant_message(
                position,
                message_id,
                turn_id.clone(),
                owner.clone(),
                text,
                *complete,
            )),
            ChatObservation::AssistantTextAppend {
                message_id,
                turn_id,
                offset,
                text,
            } => {
                append_from = Some(*offset);
                ChatItem::Message(assistant_message(
                    position,
                    message_id,
                    Some(turn_id.clone()),
                    ticketd_core::ChatOwner::Main,
                    text,
                    false,
                ))
            }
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
        };
        Some(Projection { item, append_from })
    }
}

/// A pending item carries only the text newly accepted at a checkpoint.
pub(crate) struct Projection {
    item: ChatItem,
    append_from: Option<usize>,
}

impl Projection {
    fn update(&self, item: &mut ChatItem) {
        // The Workspace keeps the identity, position, owner and creation metadata
        // of an existing row when applying an observation.
        match (item, &self.item) {
            (ChatItem::Message(saved), ChatItem::Message(update)) => {
                if let Some(offset) = self.append_from {
                    // The snapshot may already include this checkpoint, or its final text.
                    if !saved.complete && saved.text.len() == offset {
                        saved.text.push_str(&update.text);
                    }
                } else {
                    saved.text.clone_from(&update.text);
                    saved.complete = update.complete;
                }
            }
            (ChatItem::Tool(saved), ChatItem::Tool(update)) => {
                saved.name.clone_from(&update.name);
                saved.input.clone_from(&update.input);
                saved.state = update.state;
                saved.output.clone_from(&update.output);
                saved.output_truncated = update.output_truncated;
            }
            (ChatItem::Interaction(saved), ChatItem::Interaction(update))
                if update.state != ChatInteractionState::Pending =>
            {
                saved.state = update.state;
                saved.response.clone_from(&update.response);
            }
            _ => {}
        }
    }
}

fn assistant_message(
    position: i64,
    message_id: &str,
    turn_id: Option<String>,
    owner: ticketd_core::ChatOwner,
    text: &str,
    complete: bool,
) -> ChatMessage {
    ChatMessage {
        id: message_id.to_owned(),
        position,
        role: ChatRole::Assistant,
        text: text.to_owned(),
        attachments: Vec::new(),
        complete,
        turn_id,
        owner,
        queued: false,
        editing: false,
        requires_link_context: false,
        note: None,
        attempts: Vec::new(),
        created_at: String::new(),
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

    pub(crate) fn committed(&mut self, changes: &[ChatChange], sequence: i64) {
        // A fresh attachment can have a newer snapshot than the shared feed.
        let snapshot_sequence = self.0.sequence;
        for change in changes
            .iter()
            .filter(|change| change.sequence > snapshot_sequence)
        {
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
        self.0.sequence = self.0.sequence.max(sequence);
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
