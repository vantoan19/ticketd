//! Live history from locally accepted observations that have yet to reach the Workspace.

use std::collections::VecDeque;

use ticketd_core::{
    CHAT_TOOL_OUTPUT_LIMIT, ChatInteraction, ChatInteractionState, ChatItem, ChatMessage,
    ChatObservation, ChatObservationBatch, ChatRole, ChatSnapshot, ChatTool, ChatTurn,
    ChatTurnState,
};

#[derive(Default)]
pub(crate) struct Preview {
    history: VecDeque<(u64, Vec<ChatItem>)>,
    next_position: i64,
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

    pub(crate) fn committed(&mut self, position: u64) {
        while self
            .history
            .front()
            .is_some_and(|(pending, _)| *pending <= position)
        {
            self.history.pop_front();
        }
    }

    pub(crate) fn overlay(&self, snapshot: &mut ChatSnapshot) {
        let mut positions: std::collections::HashMap<String, usize> = snapshot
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
                let ChatItem::Interaction(original) = self.latest(interaction_id)? else {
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
