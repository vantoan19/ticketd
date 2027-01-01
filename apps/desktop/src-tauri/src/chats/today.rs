use super::{
    Activity, Chats, LinkKind, LinkRef, NewChatInput, Outcome, blocking, failed, folder_users,
    harness_name,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::Arc,
};
use ticketd_chat_host::{
    ChatProblem, HostError, StartSettings, attention::Rank, conditions::ChatProblemKind,
};
use ticketd_core::{
    ChatLink, ChatTurnState, NewManagedWorktree, Workspace, WriteRequest, WriteResult,
    today::{PlanningHelper, TodayAction, TodayTarget},
};
use uuid::Uuid;

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Recipient {
    Agent { id: String },
    App { id: String },
}

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TodayGiveInput {
    pub request_id: Uuid,
    pub row: Option<String>,
    pub earlier_chat: Option<String>,
    pub(super) to: Recipient,
    pub(super) model: Option<String>,
    pub(super) effort: Option<String>,
    pub(super) permission: Option<String>,
}

#[derive(Debug, Serialize)]
pub(crate) struct TodayGiven {
    pub chat_id: String,
    pub row: String,
    pub notice: Option<&'static str>,
}

#[derive(Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub(crate) enum TodayStartStatus {
    Starting,
    Started,
    Failed { message: String },
}

#[derive(Clone, Deserialize, Serialize)]
struct Launch {
    request: TodayGiveInput,
    #[serde(default)]
    approval_required: bool,
    harness: String,
    agent_name: String,
    model: Option<String>,
    folder: Option<String>,
    base_ref: Option<String>,
    links: Vec<ChatLink>,
    message: String,
    warning: Option<FolderWarning>,
}

#[derive(Clone)]
pub(super) struct TodayDispatch {
    pub(super) input: TodayGiveInput,
    approval: TodayGiveInput,
    approval_required: bool,
    row: String,
    revision: String,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
enum FolderWarning {
    Scratch,
    Shared,
}

impl FolderWarning {
    fn sentence(self) -> &'static str {
        match self {
            Self::Scratch => {
                "The Project’s folder isn’t here. The agent is using a scratch folder."
            }
            Self::Shared => "The agents are sharing this folder. It has no Git worktree.",
        }
    }
}

impl TodayGiveInput {
    fn recipient(&self) -> PlanningHelper {
        match &self.to {
            Recipient::Agent { id } => PlanningHelper::Agent { id: id.clone() },
            Recipient::App { id } => PlanningHelper::App { id: id.clone() },
        }
    }

    pub(super) fn agent_id(&self) -> Option<&str> {
        match &self.to {
            Recipient::Agent { id } => Some(id),
            Recipient::App { .. } => None,
        }
    }
}

impl TodayDispatch {
    pub(super) fn check(
        &self,
        workspace: &Workspace,
        chat: &str,
    ) -> Result<(), ticketd_core::Error> {
        let unavailable = |message: &str| ticketd_core::Error::InvalidToday(message.into());
        let saved = workspace.today_chat_start(self.input.request_id)?;
        if !saved.is_some_and(|saved| {
            saved.chat_id.as_deref() == Some(chat)
                && saved.todo_id == self.row
                && saved.row_revision.as_deref() == Some(self.revision.as_str())
        }) {
            return Err(unavailable("This start does not match the saved to-do."));
        }
        if self.approval_required && !workspace.today_start_needs_approval(self.input.request_id)? {
            return Err(unavailable("This start is no longer authorized."));
        }
        workspace.check_today_start(
            self.input.request_id,
            &self.row,
            &self.input.recipient(),
            Some(&self.revision),
            Some(chat),
            self.input.earlier_chat.as_deref(),
        )?;
        if self.approval.request_id != self.input.request_id {
            let original = self.input.request_id.to_string();
            let retry = workspace
                .today_chat_start(self.approval.request_id)?
                .filter(|retry| {
                    retry.reuses_request.as_deref() == Some(original.as_str())
                        && retry.todo_id == self.row
                })
                .ok_or_else(|| unavailable("This retry does not match the saved to-do."))?;
            let launch: Launch = serde_json::from_str(&retry.plan)?;
            if launch.request != self.approval {
                return Err(unavailable("This retry does not match the saved request."));
            }
            if launch.approval_required
                && !workspace.today_start_needs_approval(self.approval.request_id)?
            {
                return Err(unavailable("This start is no longer authorized."));
            }
            workspace.check_today_start(
                self.approval.request_id,
                &self.row,
                &self.approval.recipient(),
                Some(&self.revision),
                Some(chat),
                self.approval.earlier_chat.as_deref(),
            )?;
        }
        let chat = workspace.chat(chat)?;
        if chat.archived || chat.trashed {
            return Err(unavailable("This Chat is unavailable."));
        }
        if let Some(agent) = self.input.agent_id()
            && workspace.agent(agent)?.runs_with.harness.as_str() != chat.harness
        {
            return Err(unavailable(
                "The agent changed Chat apps before it could start.",
            ));
        }
        Ok(())
    }

    pub(super) fn admission(&self, chat: String) -> ticketd_chat_host::StartAdmission {
        let dispatch = self.clone();
        Box::new(move |workspace| dispatch.check(workspace, &chat))
    }
}

fn chat_tickets(chat: &super::Summary) -> impl Iterator<Item = &str> {
    chat.tickets
        .iter()
        .map(|ticket| ticket.reference.as_str())
        .chain(chat.first_ticket.as_deref())
}

pub(super) fn hide_unavailable_today_answer(
    workspace: &Workspace,
    chat: &mut super::Summary,
) -> Outcome<()> {
    if let (Some(row), Some(answer)) = (&chat.today_todo_id, &chat.today_answer)
        && !workspace.today_reply_available(row, &answer.ended_at)?
    {
        chat.today_answer = None;
    }
    Ok(())
}

/// Projects the same Needs you entries as Inbox for the system surfaces. The
/// notifier still uses the original Chat ranks and mute setting.
pub(super) fn inbox_badges(
    workspace: &Workspace,
    rows: &[super::Summary],
) -> Outcome<(usize, usize)> {
    let now = chrono::Utc::now();
    let week = chrono::TimeDelta::days(7);
    let within_week = |value: &str| {
        chrono::DateTime::parse_from_rfc3339(value)
            .is_ok_and(|at| now.signed_duration_since(at) <= week)
    };
    let asking = |row: &super::Summary| {
        row.status.rank == Rank::Approval
            || (row.status.rank == Rank::Question
                && row.problem != Some(ChatProblemKind::UncertainDelivery))
    };
    let scheduled = |row: &super::Summary| {
        row.problem == Some(ChatProblemKind::UsageLimit)
            && (row.continue_at.is_some()
                || row.limit_resets_at.is_some_and(|at| at > now.timestamp()))
    };
    let waiting = rows.iter().filter(|row| {
        row.status.rank.needs_you()
            && (!row.planning || row.status.rank == Rank::Approval)
            && !matches!(
                row.problem,
                Some(
                    ChatProblemKind::ProbeFailed
                        | ChatProblemKind::NotSubscription
                        | ChatProblemKind::SignInUnknown
                )
            )
            && !scheduled(row)
    });
    let questions: HashSet<_> = waiting
        .clone()
        .filter(|row| asking(row))
        .flat_map(chat_tickets)
        .collect();
    let inbox = workspace.inbox_badge_attention()?;
    let busy: HashSet<_> = rows
        .iter()
        .filter(|row| {
            row.retention == "active"
                && !row.planning
                && row.sub_agent.is_none()
                && !asking(row)
                && (matches!(row.status.rank, Rank::Working | Rank::Monitoring) || scheduled(row))
        })
        .flat_map(chat_tickets)
        .chain(inbox.busy_tickets.iter().map(String::as_str))
        .collect();
    let covered = |reference: &str| questions.contains(reference) || busy.contains(reference);
    let closed: HashSet<_> = inbox
        .closed_chat_tickets
        .iter()
        .map(String::as_str)
        .collect();
    let closed_todos: HashSet<_> = inbox
        .closed_today_todos
        .iter()
        .map(String::as_str)
        .collect();
    let reviews: HashMap<_, _> = inbox
        .entries
        .iter()
        .filter_map(|entry| {
            let review = entry.review_cycle.as_ref()?;
            (within_week(&entry.timestamp) && !covered(&entry.reference)).then_some((
                entry.reference.as_str(),
                review.plan_id.as_deref().unwrap_or(&review.id),
            ))
        })
        .collect();
    let mut merged = HashSet::new();
    let mut chat_count = 0;
    let mut unmuted = 0;
    let mut counted = HashSet::new();
    let mut attention_tickets: HashSet<_> = reviews.keys().copied().collect();
    for row in waiting {
        if !asking(row)
            && (chat_tickets(row).any(|reference| busy.contains(reference))
                || chat_tickets(row)
                    .filter_map(|reference| reviews.get(reference))
                    .any(|group| merged.insert(*group)))
        {
            continue;
        }
        counted.insert(row.id.as_str());
        attention_tickets.extend(chat_tickets(row));
        chat_count += 1;
        unmuted += usize::from(!row.muted);
    }
    for row in rows {
        let Some(answer) = row
            .today_answer
            .as_ref()
            .filter(|answer| within_week(&answer.ended_at))
        else {
            continue;
        };
        if row.retention != "active"
            || counted.contains(row.id.as_str())
            || row.planning
            || row.sub_agent.is_some()
            || (row.today_todo_id.is_none() && !row.tracked_main_turn)
            || chat_tickets(row)
                .any(|reference| covered(reference) || reviews.contains_key(reference))
            || chat_tickets(row).any(|reference| closed.contains(reference))
            || row
                .today_todo_id
                .as_deref()
                .is_some_and(|id| closed_todos.contains(id))
        {
            continue;
        }
        if let Some(todo) = &row.today_todo_id
            && !workspace.today_reply_available(todo, &answer.ended_at)?
        {
            continue;
        }
        attention_tickets.extend(chat_tickets(row));
        chat_count += 1;
        unmuted += usize::from(!row.muted);
    }
    let groups = reviews.values().collect::<HashSet<_>>().len();
    let runs = inbox.entries.iter().filter(|entry| {
        entry.run_needs_you
            && !covered(&entry.reference)
            && !reviews.contains_key(entry.reference.as_str())
    });
    let run_count = runs.clone().count();
    attention_tickets.extend(runs.map(|entry| entry.reference.as_str()));
    let due = inbox
        .entries
        .iter()
        .filter(|entry| {
            entry.kind == "reminder"
                && !covered(&entry.reference)
                && !attention_tickets.contains(entry.reference.as_str())
                && chrono::DateTime::parse_from_rfc3339(&entry.to_value).is_ok_and(|due| due <= now)
        })
        .map(|entry| entry.reference.as_str())
        .collect::<HashSet<_>>()
        .len();
    let shared = groups + run_count + due;
    Ok((chat_count + shared, unmuted + shared))
}

impl Chats {
    pub(crate) fn settle_today_delegations(
        &self,
        rows: &[super::Summary],
        trashed: &[super::Summary],
    ) {
        let Ok(mut workspace) = self.workspace() else {
            return;
        };
        let mut changed = match workspace.settle_stopped_today_delegations() {
            Ok(updated) => updated,
            Err(error) => {
                tracing::warn!(?error, "could not settle stopped Today delegation");
                false
            }
        };
        let starts = workspace.pending_today_chat_rows().unwrap_or_default();
        for chat in rows.iter().chain(trashed) {
            let Some(row) = chat.today_todo_id.as_deref() else {
                continue;
            };
            if chat.retention == "active"
                && starts
                    .get(&chat.id)
                    .is_some_and(|(_, spoken)| *spoken || chat.activity == "waiting")
            {
                match workspace.confirm_today_delegation(row, &chat.id) {
                    Ok(updated) => changed |= updated,
                    Err(error) => tracing::warn!(?error, "could not move delegated to-do"),
                }
            }
            if !chat.turn_running && chat.today_answer.is_none() && chat.retention != "trashed" {
                continue;
            }
            match workspace.settle_today_delegation(
                row,
                &chat.id,
                chat.today_answer
                    .as_ref()
                    .map(|answer| answer.turn.as_str()),
                false,
            ) {
                Ok(updated) => changed |= updated,
                Err(error) => tracing::warn!(?error, "could not settle Today delegation"),
            }
        }
        if changed {
            crate::wake::CHANGED.notify();
        }
    }
    /// Like Assign and start, with the same Chat creation, participant and worktree receipts.
    pub(crate) async fn give_today(
        self: &Arc<Self>,
        request: TodayGiveInput,
    ) -> Outcome<TodayGiven> {
        self.give_today_checked(request, None, true).await
    }

    pub(super) async fn give_today_checked(
        self: &Arc<Self>,
        request: TodayGiveInput,
        expected_revision: Option<String>,
        // False when a planning Turn asked for the start.
        by_person: bool,
    ) -> Outcome<TodayGiven> {
        let _one_at_a_time = self.ticket_starts.lock().await;
        let host = self.host()?;
        let host = if by_person { host.from_person() } else { host };
        let service = Arc::clone(self);
        let approval = request.clone();
        let (row, launch, existing, revision) =
            blocking(move || service.plan_today_start(request, expected_revision.as_deref()))
                .await
                .map_err(|error| failed(error.to_string()))??;
        let request = &launch.request;
        let dispatch = || -> Outcome<TodayDispatch> {
            Ok(TodayDispatch {
                input: request.clone(),
                approval: approval.clone(),
                approval_required: launch.approval_required,
                row: row.clone(),
                revision: revision.clone().ok_or_else(|| {
                    failed("This start predates the saved to-do revision. Give it again.")
                })?,
            })
        };
        self.check_agent_app(&launch.harness)?;
        let picks = StartSettings {
            model: launch.model.clone(),
            effort: request.effort.clone(),
            permission: safe_permission(&launch.harness, request.permission.clone()),
            ..StartSettings::default()
        };
        let mut already_spoken = false;
        let chat_id = if let Some(chat_id) = existing {
            let (queued, has_input, last, spoken) = {
                let workspace = self.workspace()?;
                if workspace.chat(&chat_id)?.trashed {
                    return Err(failed("This Chat is in Trash."));
                }
                (
                    !workspace.chat_queue(&chat_id)?.is_empty(),
                    workspace.chat_first_input_text(&chat_id)?.is_some(),
                    workspace.chat_latest_turn(&chat_id)?,
                    workspace
                        .today_chat_rows()?
                        .get(&chat_id)
                        .is_some_and(|(_, spoken)| *spoken),
                )
            };
            already_spoken = spoken;
            let live = self.live(&chat_id);
            if queued && live.activity == Activity::Idle && !spoken {
                host.prepare_first_send(&chat_id, picks.clone()).await?;
                let admission = dispatch()?.admission(chat_id.clone());
                match host.resume_start_queue(&chat_id, admission).await {
                    Ok(()) | Err(HostError::Working) => {}
                    Err(error) => return Err(error.into()),
                }
                chat_id
            } else if has_input {
                if !spoken
                    && live.activity == Activity::Idle
                    && let Some(turn) = last.filter(|turn| turn.state == ChatTurnState::Failed)
                {
                    host.prepare_first_send(&chat_id, picks.clone()).await?;
                    let retry = format!("{}:retry:{}", request.request_id, turn.id);
                    let mut workspace = self.workspace()?;
                    if let Some(agent) = request.agent_id() {
                        workspace.prepare_chat_input(&retry, &chat_id, Some(agent), &[])?;
                    }
                    drop(workspace);
                    host.send_start(
                        &chat_id,
                        &retry,
                        &launch.message,
                        Vec::new(),
                        dispatch()?.admission(chat_id.clone()),
                    )
                    .await?;
                }
                chat_id
            } else {
                self.create_today_chat(dispatch()?, &launch, picks, by_person)
                    .await?
            }
        } else {
            self.create_today_chat(dispatch()?, &launch, picks, by_person)
                .await?
        };
        if !already_spoken {
            self.workspace()?.record_today_delegation(
                request.request_id,
                &row,
                request.agent_id().map(str::to_owned),
                &launch.agent_name,
            )?;
        }
        crate::wake::CHANGED.notify();
        Ok(TodayGiven {
            chat_id,
            row,
            notice: launch.warning.map(FolderWarning::sentence).or_else(|| {
                launch
                    .base_ref
                    .is_some()
                    .then_some("Starting in its own worktree")
            }),
        })
    }

    fn plan_today_start(
        &self,
        request: TodayGiveInput,
        expected_revision: Option<&str>,
    ) -> Outcome<(String, Launch, Option<String>, Option<String>)> {
        let mut workspace = self.workspace()?;
        if let Some(saved) = workspace.today_chat_start(request.request_id)? {
            let launch: Launch =
                serde_json::from_str(&saved.plan).map_err(|error| failed(error.to_string()))?;
            if launch.request != request {
                return Err(
                    ticketd_core::Error::RequestConflict(request.request_id.to_string()).into(),
                );
            }
            let approval_required = launch.approval_required;
            let (saved, launch) = if let Some(original) = saved.reuses_request.as_deref() {
                let original =
                    Uuid::parse_str(original).map_err(|error| failed(error.to_string()))?;
                let original = workspace
                    .today_chat_start(original)?
                    .ok_or_else(|| failed("The original start is unavailable."))?;
                let canonical = serde_json::from_str(&original.plan)
                    .map_err(|error| failed(error.to_string()))?;
                (original, canonical)
            } else {
                (saved, launch)
            };
            let completed = if let Some(chat) = &saved.chat_id {
                self.live(chat).activity != Activity::Idle
                    || workspace
                        .today_chat_rows()?
                        .get(chat)
                        .is_some_and(|(_, spoken)| *spoken)
            } else {
                false
            };
            if !completed {
                if (approval_required
                    && !workspace.today_start_needs_approval(request.request_id)?)
                    || (launch.approval_required
                        && !workspace.today_start_needs_approval(launch.request.request_id)?)
                {
                    return Err(failed("This start is no longer authorized."));
                }
                let revision = saved.row_revision.as_deref().ok_or_else(|| {
                    failed("This start predates the saved to-do revision. Give it again.")
                })?;
                if expected_revision.is_some_and(|expected| expected != revision) {
                    return Err(failed("The to-do changed before it could be given."));
                }
                workspace.check_today_start(
                    request.request_id,
                    &saved.todo_id,
                    &request.recipient(),
                    Some(revision),
                    saved.chat_id.as_deref(),
                    request.earlier_chat.as_deref(),
                )?;
            }
            return Ok((saved.todo_id, launch, saved.chat_id, saved.row_revision));
        }
        let approval_required = workspace.today_start_needs_approval(request.request_id)?;
        if approval_required && request.row.is_none() {
            return Err(failed("This start requires the suggested to-do."));
        }
        let (harness, agent_name, model) = match &request.to {
            Recipient::Agent { id } => {
                let agent = workspace.agent(id)?;
                (
                    agent.runs_with.harness.as_str().to_owned(),
                    agent.name,
                    agent.runs_with.model,
                )
            }
            Recipient::App { id } => {
                self.check_agent_app(id)?;
                (id.clone(), harness_name(id).to_owned(), None)
            }
        };
        self.check_agent_app(&harness)?;
        let remembered = model.or_else(|| request.model.clone());
        let mut links = Vec::new();
        let earlier = request
            .earlier_chat
            .as_ref()
            .map(|id| workspace.chat(id))
            .transpose()?;
        if let Some(earlier) = &earlier {
            if earlier.trashed {
                return Err(failed("This Chat is in Trash."));
            }
            links.clone_from(&earlier.links);
        }
        let row = match (&request.row, &earlier) {
            (Some(row), _) => row.clone(),
            (None, Some(earlier)) => {
                if let Some((row, _)) = workspace.today_chat_rows()?.get(&earlier.id) {
                    row.clone()
                } else {
                    let target = links
                        .iter()
                        .find(|link| link.kind == ticketd_core::ChatLinkKind::Ticket)
                        .map(|link| TodayTarget::ticket(&link.id))
                        .unwrap_or_else(|| TodayTarget::Text {
                            words: earlier
                                .title
                                .clone()
                                .unwrap_or_else(|| "Continue this Chat".into()),
                        });
                    let WriteResult::Today(change) = workspace.write(
                        Some(&format!("{}:today_add", request.request_id)),
                        WriteRequest::Today {
                            action: TodayAction::Add {
                                target,
                                note: None,
                                day: None,
                                tomorrow: false,
                            },
                        },
                    )?
                    else {
                        return Err(failed("Could not add the to-do."));
                    };
                    change.todo.id
                }
            }
            (None, None) => return Err(failed("Choose a to-do first.")),
        };
        let todo = workspace.check_today_start_revision(&row, expected_revision)?;
        let launches = workspace.today_chat_rows()?;
        if let Some(saved) = workspace.latest_today_chat_start(&row)?
            && let Some(chat_id) = saved.chat_id
            && launches.get(&chat_id).is_some_and(|(_, spoken)| !spoken)
        {
            let launch: Launch =
                serde_json::from_str(&saved.plan).map_err(|error| failed(error.to_string()))?;
            if (!launch.approval_required
                || workspace.today_start_needs_approval(launch.request.request_id)?)
                && launch.request.to == request.to
                && launch.request.earlier_chat == request.earlier_chat
                && saved.row_revision.as_deref() == Some(todo.revision.as_str())
            {
                workspace.check_today_start(
                    request.request_id,
                    &row,
                    &request.recipient(),
                    Some(&todo.revision),
                    Some(&chat_id),
                    request.earlier_chat.as_deref(),
                )?;
                match workspace.check_today_start(
                    launch.request.request_id,
                    &row,
                    &launch.request.recipient(),
                    Some(&todo.revision),
                    Some(&chat_id),
                    launch.request.earlier_chat.as_deref(),
                ) {
                    Ok(_) => {
                        let mut retry = launch.clone();
                        retry.request = request.clone();
                        retry.approval_required = approval_required;
                        let plan = serde_json::to_string(&retry)
                            .map_err(|error| failed(error.to_string()))?;
                        workspace.save_today_chat_retry(
                            request.request_id,
                            launch.request.request_id,
                            &row,
                            &plan,
                            &todo.revision,
                        )?;
                        return Ok((row, launch, Some(chat_id), saved.row_revision));
                    }
                    Err(ticketd_core::Error::InvalidToday(_)) => {}
                    Err(error) => return Err(error.into()),
                }
            }
        }
        workspace.check_today_start(
            request.request_id,
            &row,
            &request.recipient(),
            Some(&todo.revision),
            None,
            request.earlier_chat.as_deref(),
        )?;
        let mut folder = earlier
            .as_ref()
            .filter(|chat| !chat.folder_managed)
            .map(|chat| chat.execution_folder.clone());
        let mut ticket_ref = None;
        let message = match todo.target {
            TodayTarget::Record { id, .. } => {
                let reference = workspace
                    .ticket_reference_of(&id)?
                    .ok_or_else(|| failed("The ticket did not arrive on this computer."))?;
                let ticket = workspace.show_ticket(&reference)?;
                let link = ticketd_core::ChatLink {
                    kind: ticketd_core::ChatLinkKind::Ticket,
                    id: ticket.id,
                };
                if !links.contains(&link) {
                    links.insert(0, link);
                }
                if let Some(project_id) = ticket.project_id {
                    folder = workspace
                        .list_projects()?
                        .into_iter()
                        .find(|project| project.id == project_id && !project.archived)
                        .map(|project| project.path)
                        .filter(|path| !path.is_empty());
                }
                ticket_ref = Some(ticket.reference.clone());
                format!(
                    "{}{}: {}",
                    crate::chat_view::WORK_ON_LEAD,
                    ticket.reference,
                    ticket.title
                )
            }
            TodayTarget::Text { words } => match todo.note {
                Some(note) if !note.trim().is_empty() => format!("{words}\n\n{note}"),
                _ => words,
            },
        };
        let mut base_ref = None;
        let mut warning = None;
        if let Some(path) = &folder {
            if !Path::new(path).is_dir() {
                folder = None;
                warning = Some(FolderWarning::Scratch);
            } else {
                let live = self.live_states();
                let physical = std::fs::canonicalize(path).ok();
                let shares = folder_users(&workspace)?.into_iter().any(|chat| {
                    live.get(&chat.id).is_some_and(|state| {
                        state.activity != Activity::Idle
                            || state.background_tasks > 0
                            || state.opening.is_some()
                    }) && (chat.execution_folder == *path
                        || physical.as_ref().is_some_and(|physical| {
                            std::fs::canonicalize(&chat.execution_folder).as_ref().ok()
                                == Some(physical)
                        }))
                });
                if shares {
                    base_ref = workspace
                        .worktree_branch_choices(Path::new(path))?
                        .map(|choices| choices.default_ref);
                    if base_ref.is_none() {
                        warning = Some(FolderWarning::Shared);
                    }
                }
            }
        }

        for (chat_id, (todo_id, spoken)) in launches {
            if todo_id != row || spoken || earlier.as_ref().is_some_and(|chat| chat.id == chat_id) {
                continue;
            }
            let live = self.live(&chat_id);
            if live.activity != Activity::Idle || live.delivery_unconfirmed {
                return Err(failed("An agent is already starting on this to-do."));
            }
            if !workspace.chat(&chat_id)?.trashed {
                workspace.set_chat_trashed(&chat_id, true)?;
            }
        }
        if let (Some(reference), Some(agent)) = (ticket_ref, request.agent_id()) {
            let expected = workspace
                .show_ticket(&reference)?
                .assigned_agent
                .map(|agent| agent.id);
            if expected.as_deref() != Some(agent) {
                workspace.assign_agent_to_start(&reference, agent, expected)?;
            }
        }
        let launch = Launch {
            request,
            approval_required,
            harness,
            agent_name,
            model: remembered,
            folder,
            base_ref,
            links,
            message,
            warning,
        };
        let plan = serde_json::to_string(&launch).map_err(|error| failed(error.to_string()))?;
        workspace.save_today_chat_start(launch.request.request_id, &row, &plan, &todo.revision)?;
        Ok((row, launch, None, Some(todo.revision)))
    }

    async fn create_today_chat(
        self: &Arc<Self>,
        dispatch: TodayDispatch,
        launch: &Launch,
        picks: StartSettings,
        by_person: bool,
    ) -> Outcome<String> {
        let id = launch.request.request_id;
        let links: Vec<LinkRef> = launch.links.iter().cloned().map(LinkRef::from).collect();
        let follows = launch.request.agent_id().and_then(|agent_id| {
            if let Some(ticket) = links.iter().find(|link| link.kind == LinkKind::Ticket) {
                Some(super::participation::Follows::Ticket {
                    ticket_id: ticket.id.clone(),
                    agent_id: agent_id.to_owned(),
                    expected_status: None,
                })
            } else {
                launch.request.earlier_chat.clone().map(|chat_id| {
                    super::participation::Follows::Chat {
                        chat_id,
                        agent_id: agent_id.to_owned(),
                        excluded: Vec::new(),
                    }
                })
            }
        });
        let created = self
            .create_following(
                NewChatInput {
                    home: None,
                    command_id: id.to_string(),
                    harness_id: launch.harness.clone(),
                    codex_account_id: None,
                    folder: launch.folder.clone(),
                    new_worktree: launch.base_ref.as_ref().map(|base_ref| NewManagedWorktree {
                        base_ref: base_ref.clone(),
                        branch: format!("today/{}", id.simple()),
                    }),
                    worktree_id: None,
                    links,
                    message: launch.message.clone(),
                    attachments: Vec::new(),
                    notes: Vec::new(),
                    board: None,
                    model: picks.model,
                    effort: picks.effort,
                    permission: picks.permission,
                },
                follows,
                Some(dispatch),
                by_person,
            )
            .await?;
        if let Some(error) = created.send_error {
            return Err(failed(error));
        }
        Ok(created.chat_id)
    }

    pub(crate) fn today_start_status(&self, chat_id: &str) -> Outcome<TodayStartStatus> {
        let mut workspace = self.workspace()?;
        let starts = workspace.today_chat_rows()?;
        let (row, spoken) = starts
            .get(chat_id)
            .ok_or_else(|| failed("This start is unavailable."))?;
        let live = self.live(chat_id);
        if *spoken || live.activity == Activity::WaitingForYou {
            if workspace.confirm_today_delegation(row, chat_id)? {
                crate::wake::CHANGED.notify();
            }
            return Ok(TodayStartStatus::Started);
        }
        if let Some(problem) = &live.problem {
            let detail = match problem {
                ChatProblem::OpenFailed { problem, .. } => problem.message.clone(),
                ChatProblem::DispatchRefused { detail } | ChatProblem::RuntimeLost { detail } => {
                    detail.clone()
                }
                _ => "The agent could not start.".into(),
            };
            return Ok(TodayStartStatus::Failed { message: detail });
        }
        if let Some(turn) = workspace.chat_latest_turn(chat_id)?
            && turn.state != ChatTurnState::Active
        {
            if turn.state == ChatTurnState::Completed {
                return Ok(TodayStartStatus::Started);
            }
            return Ok(TodayStartStatus::Failed {
                message: turn
                    .detail
                    .unwrap_or_else(|| "The agent stopped before replying.".into()),
            });
        }
        Ok(TodayStartStatus::Starting)
    }
}

fn safe_permission(harness: &str, permission: Option<String>) -> Option<String> {
    // Delegation can outlive the window that queued it. Use only restricted picks.
    permission.filter(|permission| match harness {
        "codex" => matches!(permission.as_str(), "read-only" | "workspace-write"),
        "claude-code" => matches!(permission.as_str(), "default" | "acceptEdits" | "plan"),
        _ => false,
    })
}
