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
    today::{TodayAction, TodayTarget},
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

#[derive(Deserialize, Serialize)]
struct Launch {
    request: TodayGiveInput,
    harness: String,
    agent_name: String,
    model: Option<String>,
    folder: Option<String>,
    base_ref: Option<String>,
    links: Vec<ChatLink>,
    message: String,
    warning: Option<FolderWarning>,
}

pub(super) struct TodayDispatch<'a> {
    pub request: Uuid,
    pub agent: Option<&'a str>,
    pub row: &'a str,
    pub revision: Option<&'a str>,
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
    fn recipient_id(&self) -> &str {
        match &self.to {
            Recipient::Agent { id } | Recipient::App { id } => id,
        }
    }

    fn agent_id(&self) -> Option<&str> {
        match &self.to {
            Recipient::Agent { id } => Some(id),
            Recipient::App { .. } => None,
        }
    }
}

fn chat_tickets(chat: &super::Summary) -> impl Iterator<Item = &str> {
    chat.tickets
        .iter()
        .map(|ticket| ticket.reference.as_str())
        .chain(chat.first_ticket.as_deref())
}

pub(super) fn hide_answer_for_finished_todo(
    workspace: &Workspace,
    chat: &mut super::Summary,
) -> Outcome<()> {
    if let (Some(row), Some(answer)) = (&chat.today_todo_id, &chat.today_answer)
        && !workspace.today_reply_pending(row, &answer.ended_at)?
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
        .collect();
    let covered = |reference: &str| questions.contains(reference) || busy.contains(reference);
    let inbox = workspace.inbox_attention()?;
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
    for row in waiting {
        if !asking(row)
            && (chat_tickets(row).any(|reference| busy.contains(reference))
                || chat_tickets(row)
                    .filter_map(|reference| reviews.get(reference))
                    .any(|group| merged.insert(*group)))
        {
            continue;
        }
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
            || row.planning
            || row.sub_agent.is_some()
            || (row.today_todo_id.is_none() && !row.tracked_main_turn)
            || chat_tickets(row)
                .any(|reference| covered(reference) || reviews.contains_key(reference))
            || row.tickets.iter().any(|ticket| {
                matches!(
                    ticket.status.as_str(),
                    "Done" | "Canceled" | "Duplicate" | "In review"
                )
            })
        {
            continue;
        }
        if let Some(todo) = &row.today_todo_id
            && !workspace.today_reply_pending(todo, &answer.ended_at)?
        {
            continue;
        }
        chat_count += 1;
        unmuted += usize::from(!row.muted);
    }
    let groups = reviews.values().collect::<HashSet<_>>().len();
    let runs = inbox
        .entries
        .iter()
        .filter(|entry| {
            entry.run_needs_you
                && !covered(&entry.reference)
                && !reviews.contains_key(entry.reference.as_str())
        })
        .count();
    let due = inbox
        .entries
        .iter()
        .filter(|entry| {
            entry.kind == "reminder"
                && inbox.reminders.iter().any(|reminder| {
                    reminder.reference == entry.reference
                        && reminder.due_at == entry.to_value
                        && chrono::DateTime::parse_from_rfc3339(&reminder.due_at)
                            .is_ok_and(|due| due <= now)
                })
        })
        .count();
    let shared = groups + runs + due;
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
        let starts = workspace.today_chat_rows().unwrap_or_default();
        for chat in rows.iter().chain(trashed) {
            let Some(row) = chat.today_todo_id.as_deref() else {
                continue;
            };
            if chat.retention == "active"
                && (starts.get(&chat.id).is_some_and(|(_, spoken)| *spoken)
                    || chat.activity == "waiting")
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
        self.give_today_checked(request, None).await
    }

    pub(super) async fn give_today_checked(
        self: &Arc<Self>,
        request: TodayGiveInput,
        expected_revision: Option<String>,
    ) -> Outcome<TodayGiven> {
        let _one_at_a_time = self.ticket_starts.lock().await;
        let host = self.host()?;
        let service = Arc::clone(self);
        let (row, launch, existing, revision) =
            blocking(move || service.plan_today_start(request, expected_revision.as_deref()))
                .await
                .map_err(|error| failed(error.to_string()))??;
        let request = &launch.request;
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
                self.workspace()?
                    .check_today_start_revision(&row, revision.as_deref())?;
                match host.resume_queue(&chat_id).await {
                    Ok(()) | Err(HostError::Working) => {}
                    Err(error) => return Err(error.into()),
                }
                chat_id
            } else if has_input {
                if !spoken
                    && live.activity == Activity::Idle
                    && let Some(turn) = last.filter(|turn| turn.state == ChatTurnState::Failed)
                {
                    let retry = format!("{}:retry:{}", request.request_id, turn.id);
                    let mut workspace = self.workspace()?;
                    workspace.check_today_start_revision(&row, revision.as_deref())?;
                    if let Some(agent) = request.agent_id() {
                        workspace.prepare_chat_input(&retry, &chat_id, Some(agent), &[])?;
                    }
                    drop(workspace);
                    host.send(
                        &chat_id,
                        Some(&retry),
                        &launch.message,
                        ticketd_chat_host::SendMode::Auto,
                    )
                    .await?;
                }
                chat_id
            } else {
                self.create_today_chat(&row, revision.as_deref(), &launch, picks)
                    .await?
            }
        } else {
            self.create_today_chat(&row, revision.as_deref(), &launch, picks)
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
                workspace.check_today_start_revision(
                    &saved.todo_id,
                    saved.row_revision.as_deref().or(expected_revision),
                )?;
            }
            return Ok((saved.todo_id, launch, saved.chat_id, saved.row_revision));
        }
        workspace.check_chat_suggestion_start(
            request.request_id,
            request.row.as_deref(),
            request.recipient_id(),
        )?;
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
            if launch.request.to == request.to
                && launch.request.earlier_chat == request.earlier_chat
                && saved.row_revision.as_deref() == Some(todo.revision.as_str())
            {
                return Ok((row, launch, Some(chat_id), saved.row_revision));
            }
        }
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
        row: &str,
        revision: Option<&str>,
        launch: &Launch,
        picks: StartSettings,
    ) -> Outcome<String> {
        let id = launch.request.request_id;
        let links: Vec<LinkRef> = launch.links.iter().cloned().map(LinkRef::from).collect();
        let follows = launch.request.agent_id().and_then(|agent_id| {
            if let Some(ticket) = links.iter().find(|link| link.kind == LinkKind::Ticket) {
                Some(super::participation::Follows::Ticket {
                    ticket_id: ticket.id.clone(),
                    agent_id: agent_id.to_owned(),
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
                Some(TodayDispatch {
                    request: id,
                    agent: launch.request.agent_id(),
                    row,
                    revision,
                }),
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
