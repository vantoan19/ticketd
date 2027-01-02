//! Current history from committed records and live observations.

use std::collections::{HashMap, HashSet, VecDeque};

use ticketd_core::{
    CHAT_RESET_TIME_MAX, CHAT_TOOL_OUTPUT_LIMIT, ChatChange, ChatInteraction, ChatInteractionState,
    ChatItem, ChatMessage, ChatObservation, ChatObservationBatch, ChatOwner, ChatRecord, ChatRole,
    ChatSnapshot, ChatTool, ChatTurn, ChatTurnState,
};

const MAX_UNPUBLISHED_COMMITTED_ITEMS: usize = crate::subscription::SUBSCRIBER_BACKLOG_ITEMS / 4;
const MAX_UNPUBLISHED_COMMITTED_BYTES: usize = crate::subscription::SUBSCRIBER_BACKLOG_BYTES / 4;

struct ProjectedBatch {
    position: u64,
    items: Vec<Projection>,
    bytes: usize,
}

#[derive(Default)]
pub(crate) struct Preview {
    history: VecDeque<ProjectedBatch>,
    /// Latest `(batch_position, item_position)` for each item still in `history`.
    latest_by_item: HashMap<String, (u64, i64)>,
    /// Requests whose own batch has committed while the Harness still awaits a decision.
    live_requests: HashMap<String, ChatItem>,
    next_position: i64,
    published_through: u64,
    /// Committed journal position no longer needed in the projection history.
    retired_through: u64,
}

impl Preview {
    pub(crate) fn observe(&mut self, batch: &ChatObservationBatch, cursor: i64) -> Vec<Projection> {
        let mut items = Vec::new();
        self.next_position = self.next_position.max(cursor);
        for observation in &batch.observations {
            self.next_position += 1;
            let position = self.next_position;
            if let Some(mut projection) = self.project(batch, observation, position, |_| None) {
                if let Projection::Item { item, .. } = &mut projection
                    && let Some(previous_position) = self.latest_position(item.id())
                {
                    set_position(item, previous_position);
                }
                items.push(projection);
            }
        }
        if let (Some(loss), Some(receipt)) = (&batch.runtime_loss, &batch.turn_end) {
            items.push(Projection::TurnEnded(ProjectedTurnEnding {
                id: receipt.turn_id().to_owned(),
                state: ChatTurnState::Unknown,
                detail: Some(loss.detail.clone()),
                problem: None,
                problem_resets_at: None,
                ending: Some(loss.ending.clone()),
                ended_at: receipt.observed_at().map(str::to_owned),
            }));
        }
        items
    }

    pub(crate) fn accepted(&mut self, position: u64, items: Vec<Projection>) {
        if !items.is_empty() {
            for projection in &items {
                if let Some(item) = projection.item() {
                    self.latest_by_item
                        .insert(item.id().to_owned(), (position, item.position()));
                }
            }
            let bytes = items.iter().map(Projection::retained_bytes).sum();
            self.history.push_back(ProjectedBatch {
                position,
                items,
                bytes,
            });
        }
    }

    pub(crate) fn retired_through(&self) -> u64 {
        self.retired_through
    }

    pub(crate) fn retire_committed(
        &mut self,
        position: u64,
        is_live: impl Fn(&str) -> bool,
        cached: Option<&mut AttachedHistory>,
    ) {
        self.retired_through = self.retired_through.max(position);
        self.live_requests.retain(|id, _| is_live(id));
        let last = self
            .history
            .partition_point(|batch| batch.position <= position);
        if let Some(cached) = cached
            && last > 0
        {
            let mut overlay = SnapshotOverlay::new(&mut cached.0);
            for projection in self.history.range(..last).flat_map(|batch| &batch.items) {
                overlay.apply(projection, true);
            }
            cached.bound();
        }
        for projection in self.history.drain(..last).flat_map(|batch| batch.items) {
            if let Some(item) = projection.item()
                && self
                    .latest_by_item
                    .get(item.id())
                    .is_some_and(|(batch_position, _)| *batch_position <= position)
            {
                self.latest_by_item.remove(item.id());
            }
            if let Projection::Item {
                item: ChatItem::Interaction(request),
                ..
            } = projection
                && is_live(&request.id)
            {
                self.live_requests
                    .insert(request.id.clone(), ChatItem::Interaction(request));
            }
        }
    }

    pub(crate) fn published_through(&self) -> u64 {
        self.published_through
    }

    /// Flush an older committed prefix under sustained lag before it outgrows the feed.
    pub(crate) fn should_flush(&self, committed: u64) -> bool {
        let first = self
            .history
            .partition_point(|batch| batch.position <= self.published_through);
        let mut items = 0;
        let mut bytes = 0;
        for batch in self
            .history
            .range(first..)
            .take_while(|batch| batch.position <= committed)
        {
            items += batch.items.len();
            bytes += batch.bytes;
            if items >= MAX_UNPUBLISHED_COMMITTED_ITEMS || bytes >= MAX_UNPUBLISHED_COMMITTED_BYTES
            {
                return true;
            }
        }
        false
    }

    pub(crate) fn has_unpublished_through(&self, through: u64) -> bool {
        let after = self.retired_through.max(self.published_through);
        let first = self
            .history
            .partition_point(|batch| batch.position <= after);
        self.history
            .get(first)
            .is_some_and(|batch| batch.position <= through)
    }

    /// Text checkpoints reach attached views as deltas. Other local history retains order,
    /// including a committed prefix when a later save still holds up Workspace reads.
    pub(crate) fn for_feed(&mut self, through: u64) -> impl Iterator<Item = (u64, Vec<ChatItem>)> {
        let after = self.retired_through.max(self.published_through);
        self.published_through = after.max(through);
        let first = self
            .history
            .partition_point(|batch| batch.position <= after);
        let last = self
            .history
            .partition_point(|batch| batch.position <= through.max(after));
        self.history.range(first..last).map(|batch| {
            let items = batch
                .items
                .iter()
                .filter_map(|projection| match projection.item()? {
                    ChatItem::Message(message) if !message.complete => None,
                    item => Some(item.clone()),
                })
                .collect();
            (batch.position, items)
        })
    }

    pub(crate) fn overlay<'a>(
        &self,
        snapshot: &mut ChatSnapshot,
        deferred: impl IntoIterator<Item = &'a ChatObservationBatch>,
    ) -> HashSet<String> {
        let mut overlay = SnapshotOverlay::new(snapshot);
        for projection in self.history.iter().flat_map(|batch| &batch.items) {
            overlay.apply(projection, false);
        }
        // Deferred observations are visible to this view without entering the
        // accepted preview feed or moving its journal cursor.
        for batch in deferred {
            for observation in &batch.observations {
                if let Some(projection) =
                    self.project(batch, observation, overlay.next_position + 1, |id| {
                        overlay.item(id)
                    })
                {
                    overlay.apply(&projection, false);
                }
            }
        }
        overlay.preview_tool_ids()
    }

    fn latest_position(&self, id: &str) -> Option<i64> {
        self.latest_by_item.get(id).map(|(_, position)| *position)
    }

    fn latest(&self, id: &str) -> Option<&ChatItem> {
        self.history
            .iter()
            .rev()
            .flat_map(|batch| batch.items.iter().rev())
            .filter_map(Projection::item)
            .find(|item| item.id() == id)
    }

    fn project<'a>(
        &'a self,
        batch: &ChatObservationBatch,
        observation: &ChatObservation,
        position: i64,
        current: impl FnOnce(&str) -> Option<&'a ChatItem>,
    ) -> Option<Projection> {
        let mut append_from = None;
        let item = match observation {
            ChatObservation::TurnStarted {
                turn_id,
                native_turn_id,
                origin,
                harness,
                ..
            } => ChatItem::Turn(ChatTurn {
                model: None,
                id: turn_id.clone(),
                harness: harness.clone().unwrap_or_default(),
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
                branch_point_id: None,
            }),
            ChatObservation::TurnEnded {
                turn_id,
                state,
                detail,
                problem,
                problem_resets_at,
                ending,
            } => {
                return Some(Projection::TurnEnded(ProjectedTurnEnding {
                    id: turn_id.clone(),
                    state: *state,
                    detail: detail.clone(),
                    problem: problem.clone(),
                    problem_resets_at: problem_resets_at
                        .filter(|at| (0..=CHAT_RESET_TIME_MAX).contains(at)),
                    ending: ending.clone(),
                    ended_at: batch
                        .turn_end
                        .as_ref()
                        .filter(|receipt| receipt.turn_id() == turn_id)
                        .and_then(|receipt| receipt.observed_at())
                        .map(str::to_owned),
                }));
            }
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
                    ChatOwner::Main,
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
                let original = current(interaction_id)
                    .or_else(|| self.latest(interaction_id))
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
        Some(Projection::Item { item, append_from })
    }
}

struct SnapshotOverlay<'a> {
    snapshot: &'a mut ChatSnapshot,
    positions: HashMap<String, usize>,
    next_position: i64,
    original_tool_outputs: HashMap<String, Option<String>>,
}

impl<'a> SnapshotOverlay<'a> {
    fn new(snapshot: &'a mut ChatSnapshot) -> Self {
        let positions = snapshot
            .items
            .iter()
            .enumerate()
            .map(|(index, item)| (item.id().to_owned(), index))
            .collect();
        let next_position = snapshot.items.last().map_or(snapshot.sequence, |item| {
            item.position().max(snapshot.sequence)
        });
        Self {
            snapshot,
            positions,
            next_position,
            original_tool_outputs: HashMap::new(),
        }
    }

    fn item(&self, id: &str) -> Option<&ChatItem> {
        self.snapshot.items.get(*self.positions.get(id)?)
    }

    fn apply(&mut self, projection: &Projection, committed: bool) {
        let (item, append_from) = match projection {
            Projection::Item { item, append_from } => (item, append_from),
            Projection::TurnEnded(ending) => {
                if committed {
                    ending.update(self.snapshot, &self.positions);
                }
                return;
            }
        };
        if let Some(&index) = self.positions.get(item.id())
            && let Some(existing) = self.snapshot.items.get_mut(index)
        {
            if !committed
                && let (ChatItem::Tool(saved), ChatItem::Tool(update)) = (&mut *existing, item)
                && saved.output != update.output
            {
                // Keep the saved value until the last overlay without cloning its text.
                self.original_tool_outputs
                    .entry(saved.id.clone())
                    .or_insert_with(|| saved.output.take());
            }
            overlay_item(existing, item, *append_from);
        } else if append_from.is_none_or(|offset| offset == 0) {
            let mut item = item.clone();
            self.next_position += 1;
            set_position(&mut item, self.next_position);
            if !committed && let ChatItem::Tool(tool) = &item {
                self.original_tool_outputs.insert(tool.id.clone(), None);
            }
            if let ChatItem::Turn(turn) = &item {
                self.snapshot.chat.active_turn = Some(turn.clone());
            }
            self.positions
                .insert(item.id().to_owned(), self.snapshot.items.len());
            self.snapshot.items.push(item);
        }
    }

    fn preview_tool_ids(self) -> HashSet<String> {
        let Self {
            snapshot,
            positions,
            original_tool_outputs,
            ..
        } = self;
        original_tool_outputs
            .into_iter()
            .filter_map(|(id, original)| {
                match positions
                    .get(&id)
                    .and_then(|index| snapshot.items.get(*index))
                {
                    Some(ChatItem::Tool(tool)) if tool.output != original => Some(id),
                    _ => None,
                }
            })
            .collect()
    }
}

pub(crate) struct ProjectedTurnEnding {
    id: String,
    state: ChatTurnState,
    detail: Option<String>,
    problem: Option<String>,
    problem_resets_at: Option<i64>,
    ending: Option<String>,
    ended_at: Option<String>,
}

impl ProjectedTurnEnding {
    fn update(&self, snapshot: &mut ChatSnapshot, positions: &HashMap<String, usize>) {
        if self.state == ChatTurnState::Active {
            return;
        }
        if let Some(&index) = positions.get(&self.id)
            && let Some(ChatItem::Turn(turn)) = snapshot.items.get_mut(index)
            && turn.state != self.state
            && matches!(turn.state, ChatTurnState::Active | ChatTurnState::Unknown)
        {
            turn.state = self.state;
            turn.detail.clone_from(&self.detail);
            turn.problem.clone_from(&self.problem);
            turn.problem_resets_at = self.problem_resets_at;
            turn.ending.clone_from(&self.ending);
            if turn.ended_at.is_none() {
                turn.ended_at.clone_from(&self.ended_at);
            }
        }
        if snapshot
            .chat
            .active_turn
            .as_ref()
            .is_some_and(|turn| turn.id == self.id)
        {
            snapshot.chat.active_turn = None;
        }
    }
}

pub(crate) enum Projection {
    Item {
        item: ChatItem,
        /// A streamed checkpoint keeps only the newly accepted suffix.
        append_from: Option<usize>,
    },
    /// These only update the attached cache after the batch is confirmed. The
    /// feed gets authoritative terminal records via Workspace changes.
    TurnEnded(ProjectedTurnEnding),
}

impl Projection {
    fn item(&self) -> Option<&ChatItem> {
        match self {
            Self::Item { item, .. } => Some(item),
            Self::TurnEnded(_) => None,
        }
    }

    fn retained_bytes(&self) -> usize {
        let len = |value: Option<&str>| value.map_or(0, str::len);
        let owner_len = |owner: &ChatOwner| match owner {
            ChatOwner::Main => 0,
            ChatOwner::SubAgent { native_id } => native_id.len(),
        };
        let item = match self {
            Self::Item { item, .. } => item,
            Self::TurnEnded(ending) => {
                return size_of::<Self>()
                    + ending.id.len()
                    + len(ending.detail.as_deref())
                    + len(ending.problem.as_deref())
                    + len(ending.ending.as_deref())
                    + len(ending.ended_at.as_deref());
            }
        };
        size_of::<Self>()
            + item.id().len()
            + match item {
                ChatItem::Turn(turn) => {
                    turn.started_at.len()
                        + len(turn.native_turn_id.as_deref())
                        + len(turn
                            .origin
                            .as_ref()
                            .and_then(|origin| origin.sub_agent.as_deref()))
                }
                ChatItem::Message(message) => {
                    message.text.len() + len(message.turn_id.as_deref()) + owner_len(&message.owner)
                }
                ChatItem::Tool(tool) => {
                    tool.name.len()
                        + tool.input.len()
                        + len(tool.turn_id.as_deref())
                        + len(tool.output.as_deref())
                        + owner_len(&tool.owner)
                }
                ChatItem::Interaction(request) => {
                    request.prompt.len()
                        + len(request.turn_id.as_deref())
                        + len(request.native_request_id.as_deref())
                        + len(request.reason.as_deref())
                        + len(request.response.as_deref())
                        + len(request.tool_id.as_deref())
                        + owner_len(&request.owner)
                }
                _ => 0,
            }
    }
}

fn overlay_item(item: &mut ChatItem, update: &ChatItem, append_from: Option<usize>) {
    if let (Some(offset), ChatItem::Message(saved), ChatItem::Message(update)) =
        (append_from, &mut *item, update)
    {
        // The snapshot may already include this checkpoint, or its final text.
        if !saved.complete && saved.text.len() == offset {
            saved.text.push_str(&update.text);
        }
    } else {
        overlay_live_item(item, update);
    }
}

/// Apply accepted live values to a saved transcript entry of the same ID.
/// Identity, position, owner and creation metadata belong to the saved row.
pub fn overlay_live_item(item: &mut ChatItem, update: &ChatItem) -> bool {
    if item.id() != update.id() {
        return false;
    }
    match (item, update) {
        (ChatItem::Message(saved), ChatItem::Message(update)) => {
            saved.text.clone_from(&update.text);
            saved.complete = update.complete;
        }
        (ChatItem::Tool(saved), ChatItem::Tool(update)) => {
            saved.name.clone_from(&update.name);
            saved.input.clone_from(&update.input);
            saved.state = update.state;
            saved.output.clone_from(&update.output);
            saved.output_truncated = update.output_truncated;
        }
        (ChatItem::Interaction(saved), ChatItem::Interaction(update)) => {
            if update.state != ChatInteractionState::Pending {
                saved.state = update.state;
                saved.response.clone_from(&update.response);
            }
        }
        _ => return false,
    }
    true
}

pub(crate) fn assistant_message(
    position: i64,
    message_id: &str,
    turn_id: Option<String>,
    owner: ChatOwner,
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
        held: false,
        editing: false,
        requires_link_context: false,
        handover: None,
        note: None,
        attempts: Vec::new(),
        created_at: String::new(),
        native_sub_agent_run_id: None,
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
        if !self.covers(start) {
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

    pub(crate) fn covers(&self, start: Option<i64>) -> bool {
        start.is_none_or(|start| {
            !self.0.earlier
                || self
                    .0
                    .items
                    .first()
                    .is_some_and(|item| item.position() <= start)
        })
    }

    pub(crate) fn sequence(&self) -> i64 {
        self.0.sequence
    }

    pub(crate) fn committed(&mut self, changes: &[ChatChange], sequence: i64) {
        // A fresh attachment can have a newer snapshot than the shared feed.
        let snapshot_sequence = self.0.sequence;
        let use_index = changes.len() > 4;
        let mut item_index: Option<HashMap<String, usize>> = None;
        let mut sub_agent_index: Option<HashMap<String, usize>> = None;
        let mut task_index: Option<HashMap<String, usize>> = None;
        for change in changes
            .iter()
            .filter(|change| change.sequence > snapshot_sequence)
        {
            match &change.record {
                ChatRecord::Chat(chat) => self.0.chat = chat.clone(),
                ChatRecord::Item(item) => {
                    if use_index {
                        let index = item_index.get_or_insert_with(|| {
                            self.0
                                .items
                                .iter()
                                .enumerate()
                                .map(|(i, old)| (old.id().to_owned(), i))
                                .collect()
                        });
                        self.item_indexed(item.clone(), index);
                    } else {
                        self.item(item.clone());
                    }
                }
                ChatRecord::SubAgent(agent) => {
                    if use_index {
                        let index = sub_agent_index.get_or_insert_with(|| {
                            self.0
                                .sub_agents
                                .iter()
                                .enumerate()
                                .map(|(i, old)| (old.id.clone(), i))
                                .collect()
                        });
                        if let Some(&pos) = index.get(&agent.id) {
                            self.0.sub_agents[pos] = agent.clone();
                        } else {
                            index.insert(agent.id.clone(), self.0.sub_agents.len());
                            self.0.sub_agents.push(agent.clone());
                        }
                    } else if let Some(old) =
                        self.0.sub_agents.iter_mut().find(|old| old.id == agent.id)
                    {
                        *old = agent.clone();
                    } else {
                        self.0.sub_agents.push(agent.clone());
                    }
                }
                ChatRecord::BackgroundTask(task) => {
                    if use_index {
                        let index = task_index.get_or_insert_with(|| {
                            self.0
                                .background_tasks
                                .iter()
                                .enumerate()
                                .map(|(i, old)| (old.id.clone(), i))
                                .collect()
                        });
                        if let Some(&pos) = index.get(&task.id) {
                            self.0.background_tasks[pos] = task.clone();
                        } else {
                            index.insert(task.id.clone(), self.0.background_tasks.len());
                            self.0.background_tasks.push(task.clone());
                        }
                    } else if let Some(old) = self
                        .0
                        .background_tasks
                        .iter_mut()
                        .find(|old| old.id == task.id)
                    {
                        *old = task.clone();
                    } else {
                        self.0.background_tasks.push(task.clone());
                    }
                }
            }
        }
        self.0.sequence = self.0.sequence.max(sequence);
        self.bound();
    }

    fn update_active_turn(&mut self, item: &ChatItem) {
        if let ChatItem::Turn(turn) = item {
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
    }

    fn item_indexed(&mut self, item: ChatItem, index: &mut HashMap<String, usize>) {
        self.update_active_turn(&item);
        if let Some(&pos) = index.get(item.id()) {
            self.0.items[pos] = item;
        } else if !self.0.earlier
            || self
                .0
                .items
                .first()
                .is_none_or(|first| item.position() >= first.position())
        {
            index.insert(item.id().to_owned(), self.0.items.len());
            self.0.items.push(item);
        }
    }

    fn item(&mut self, item: ChatItem) {
        self.update_active_turn(&item);
        if let Some(old) = self.0.items.iter_mut().find(|old| old.id() == item.id()) {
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
