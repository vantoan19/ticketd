//! Invitations from a discussion: the desktop's part. The core owns requests,
//! the discussion's Chat and publication; this only runs what the person asked for.

use std::sync::Arc;

use ticketd_chat_host::{Activity, ChatHost, HostError, SendMode, StartSettings};
use ticketd_core::{
    AgentRequest, AgentRequestState, ChangeTarget, ChatAttachmentContent, DesignChanges,
    DesignLooking, DiscussionSource, DiscussionSourceKind, DrivenStep, FileLocator, FirstMessage,
    NewAgentRequest, NewChat, NewSelection, TicketStart, Workspace,
};

use super::{
    AttachmentInput, ChatFailure, Chats, CommentSendGuard, Created, LinkKind, LinkRef,
    MAX_BACKUP_FILE_BYTES, NewChatInput, Outcome, RESTORING_WORKSPACE, blocking, failed, lock,
    managed_chat_folders,
};
use crate::chat_view::WORK_ON_LEAD;

/// The location in a File a first question is about.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct FileAsk {
    pub attachment_id: String,
    /// The earlier revision on screen; asking about one is refused.
    pub revision_id: Option<String>,
    pub locator: FileLocator,
    /// The stored bytes on screen, so a replacement is never pinned unseen.
    pub expected_locator: Option<String>,
}

/// The place in one Artifact version a first question is about.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct ArtifactAsk {
    pub artifact_id: String,
    pub version_id: String,
    pub member: String,
    pub locator: FileLocator,
}

/// What the discussion composer sends.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct AgentSend {
    pub request_id: String,
    /// `None` starts a new discussion with the question: on `file`, on `source`, or on
    /// `selection` or the whole of `document_id`.
    pub discussion_id: Option<String>,
    pub document_id: Option<String>,
    /// A Ticket, one of its updates or a Plan, for a new discussion there.
    #[serde(default)]
    pub source: Option<DiscussionSource>,
    pub selection: Option<NewSelection>,
    #[serde(default)]
    pub file: Option<FileAsk>,
    #[serde(default)]
    pub artifact: Option<ArtifactAsk>,
    pub agent_id: String,
    pub question: String,
    pub excluded: Vec<String>,
    /// Present when the send asks for a change: what its result is read from.
    #[serde(default)]
    pub change: Option<ChangeTarget>,
}

/// A message to an Agent that cannot answer in the Chat it is written in, because the
/// Agent runs with another Chat app. It starts a Chat that continues this one.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContinueChatInput {
    /// A UUID made once per send and repeated on a retry.
    pub command_id: String,
    pub chat_id: String,
    pub agent_id: String,
    pub message: String,
    /// Records the message mentions, linked besides those of the earlier Chat.
    pub links: Vec<LinkRef>,
    pub attachments: Vec<AttachmentInput>,
    /// Context sections the message leaves out.
    pub excluded: Vec<String>,
    /// The Whiteboard notes that go with the message.
    #[serde(default)]
    #[cfg_attr(test, ts(optional = nullable))]
    pub notes: Vec<String>,
}

/// What a new Chat is started for an Agent from: an earlier Chat it continues, or the
/// ticket the Agent is assigned to.
pub(super) enum Follows {
    Chat {
        chat_id: String,
        agent_id: String,
        excluded: Vec<String>,
        comment_guard: Option<CommentSendGuard>,
    },
    Ticket {
        ticket_id: String,
        agent_id: String,
        expected_status: Option<ticketd_core::Status>,
        visit: Option<String>,
    },
    /// A new Chat for words or comments sent from a Design.
    Design {
        changes: Box<DesignChanges>,
        continues: Option<String>,
        /// The Design's title, which names a Chat that continues no other.
        title: String,
    },
}

/// Comments of a Design that the person sends together, or words typed on the canvas.
#[derive(Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DesignSendInput {
    /// A UUID made once per send and repeated on a retry.
    pub request_id: String,
    pub artifact_id: String,
    /// The version on screen.
    pub version_id: String,
    pub discussion_ids: Vec<String>,
    /// An existing Chat to ask. Without one, `agent_id` or `harness_id` starts a new
    /// Chat.
    pub chat_id: Option<String>,
    pub agent_id: Option<String>,
    #[serde(default)]
    pub harness_id: Option<String>,
    /// The Chat the new one continues.
    #[serde(default)]
    pub continues: Option<String>,
    /// Typed in the field.
    #[serde(default)]
    pub words: Option<String>,
    /// What was in front of the person, with words and no comments.
    #[serde(default)]
    pub looking: Option<DesignLooking>,
    /// The design question that `words` answer.
    #[serde(default)]
    pub answers: Option<String>,
    /// Send this earlier request again as it was stored, to `chat_id`, `agent_id` or
    /// `harness_id`; the words, comments, files and answer above say nothing then.
    #[serde(default)]
    pub again: Option<String>,
    /// Pictures and sketches added in the field; ordinary attachments of the message.
    #[serde(default)]
    pub attachments: Vec<AttachmentInput>,
    /// The harness's last choices on this computer, for a new Chat.
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
    #[serde(default)]
    pub permission: Option<String>,
}

/// The request's pictures as the message takes them, refused while nothing is written
/// where `harness` cannot take them. Core checks the upload limit as the message is saved.
fn request_files(
    host: &ChatHost,
    harness: &str,
    files: Vec<AttachmentInput>,
) -> Outcome<Vec<ChatAttachmentContent>> {
    if files.is_empty() {
        return Ok(Vec::new());
    }
    let files = Chats::decode_message_attachments("", files, MAX_BACKUP_FILE_BYTES)?;
    host.check_attachment_input(harness, &files)?;
    Ok(files)
}

/// Starts the Agent assigned to a ticket.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StartTicketInput {
    pub reference: String,
    pub agent_id: String,
}

pub(super) fn ticket_start_admission(
    ticket: String,
    agent: String,
    chat: String,
    expected_status: Option<ticketd_core::Status>,
    visit: Option<String>,
) -> ticketd_chat_host::StartAdmission {
    Box::new(move |workspace| {
        let started = workspace.chat(&chat)?;
        if started.archived
            || started.trashed
            || workspace.agent(&agent)?.runs_with.harness.as_str() != started.harness
        {
            return Err(ticketd_core::Error::InvalidToday(
                "The ticket start is no longer available.".into(),
            ));
        }
        workspace.check_ticket_start_with_visit(
            &ticket,
            Some(&chat),
            None,
            Some(&agent),
            expected_status,
            visit.as_deref(),
        )
    })
}

/// The person's edits by hand leave with the request, as a version of their own. What
/// stops that stops the request, and says why in words for the field.
fn save_hand_edits(
    workspace: &mut Workspace,
    request_id: &str,
    changes: &mut DesignChanges,
) -> Outcome<()> {
    changes.version_id = workspace
        .design_hand_for_send(request_id, &changes.artifact_id, &changes.version_id)
        .map_err(|error| match error {
            ticketd_core::Error::Artifact(why) => failed(why),
            other => other.into(),
        })?;
    Ok(())
}

/// The record a new discussion is on.
pub fn asked_on(document_id: Option<&str>, source: Option<&DiscussionSource>) -> DiscussionSource {
    source
        .cloned()
        .unwrap_or_else(|| DiscussionSource::document(document_id.unwrap_or_default()))
}

impl Chats {
    /// The person's Send from a Design: one ordinary Chat message that carries the
    /// Design and its comments. Repeating `request_id` cannot send it twice. It also
    /// sends an earlier request again, whose held message then leaves its queue.
    pub async fn send_design_changes(self: &Arc<Self>, input: DesignSendInput) -> Outcome<Created> {
        let from = match &input.again {
            Some(from) => self.workspace()?.design_request_chat(from)?,
            None => None,
        };
        let created = self.send_design_message(input).await?;
        if let Some(chat_id) = from {
            self.host_async().await?.notify_changed(&chat_id).await?;
            self.resync(&chat_id);
        }
        Ok(created)
    }

    async fn send_design_message(self: &Arc<Self>, mut input: DesignSendInput) -> Outcome<Created> {
        let mut changes = DesignChanges {
            artifact_id: input.artifact_id,
            version_id: input.version_id,
            discussion_ids: input.discussion_ids,
            agent_id: input.agent_id.filter(|_| input.chat_id.is_none()),
            words: input.words,
            looking: input.looking,
            answers: input.answers,
            again: input.again,
        };
        let chats = Arc::clone(self);
        let host = self.host_async().await?;
        if changes.again.is_some() {
            input.attachments = self
                .workspace()?
                .design_again_files(&input.request_id, &changes)?
                .into_iter()
                .map(AttachmentInput::from_content)
                .collect();
        }
        match input.chat_id {
            Some(chat_id) => {
                let request_id = input.request_id.clone();
                let target = chat_id.clone();
                let sender = host.clone();
                let (words, files) = blocking(move || -> Outcome<_> {
                    let mut workspace = chats.workspace()?;
                    let harness = workspace.chat(&target)?.harness;
                    let files = request_files(&sender, &harness, input.attachments)?;
                    save_hand_edits(&mut workspace, &request_id, &mut changes)?;
                    workspace.prepare_design_changes(&request_id, &target, &changes)?;
                    let words = workspace.design_changes_message(&request_id, &changes)?;
                    Ok((words, files))
                })
                .await
                .map_err(|error| failed(error.to_string()))??;
                host.send_identified(
                    &chat_id,
                    &input.request_id,
                    &words,
                    // A request made during work waits as "Next".
                    SendMode::AfterTurn,
                    files,
                    Vec::new(),
                )
                .await?;
                self.resync(&chat_id);
                Ok(Created {
                    chat_id,
                    send_error: None,
                })
            }
            None => {
                let request_id = input.request_id.clone();
                let new = blocking(move || -> Outcome<_> {
                    let mut workspace = chats.workspace()?;
                    let (harness, model) = match changes.agent_id.as_deref() {
                        Some(id) => {
                            let agent = workspace.agent(id)?;
                            let harness = agent.runs_with.harness.as_str().to_owned();
                            (harness, agent.runs_with.model)
                        }
                        None => (
                            input
                                .harness_id
                                .ok_or_else(|| failed("choose who to ask"))?,
                            input.model,
                        ),
                    };
                    chats.check_agent_app(&harness)?;
                    // The new Chat's first message decodes them again, by the same rules.
                    request_files(&host, &harness, input.attachments.clone())?;
                    let continues = input.continues;
                    let earlier = if let Some(id) = &continues {
                        let earlier = workspace.chat(id)?;
                        workspace.prepare_chat_execution_folder(&earlier)?;
                        let worktree = workspace.chat_worktree_id(&earlier.id)?;
                        let gone = !earlier.folder_managed
                            && !std::path::Path::new(&earlier.execution_folder).is_dir();
                        if gone && worktree.is_some() {
                            return Err(failed(
                                "The earlier Chat's folder is unavailable. Restore it or choose another Chat.",
                            ));
                        }
                        Some((earlier, worktree, gone))
                    } else {
                        None
                    };
                    save_hand_edits(&mut workspace, &request_id, &mut changes)?;
                    let message = workspace.design_changes_message(&request_id, &changes)?;
                    let found = workspace.design_answerers(&changes.artifact_id)?;
                    // As "Continue with": the earlier Chat's folder and links. Else the
                    // Design's links and Project, else a folder of its own.
                    let (folder, worktree_id, links, board) = match earlier {
                        Some((earlier, worktree, gone)) => {
                            let folder = if earlier.folder_managed || gone {
                                found.project_folder
                            } else {
                                Some(earlier.execution_folder)
                            };
                            let links = earlier.links.into_iter().map(LinkRef::from).collect();
                            let board = workspace.chat_board(&earlier.id)?.map(|board| board.id);
                            (folder, worktree, links, board)
                        }
                        None => {
                            let links = found.links.into_iter().map(LinkRef::from).collect();
                            (found.project_folder, None, links, None)
                        }
                    };
                    let new = NewChatInput {
                        home: None,
                        command_id: input.request_id,
                        harness_id: harness,
                        codex_account_id: None,
                        folder,
                        new_worktree: None,
                        worktree_id,
                        links,
                        message,
                        attachments: input.attachments,
                        notes: Vec::new(),
                        new_design: false,
                        template_draft: None,
                        board,
                        model,
                        effort: input.effort,
                        permission: input.permission,
                    };
                    let title = workspace.artifact(&changes.artifact_id, None)?.title;
                    let changes = Box::new(changes);
                    let follows = Follows::Design {
                        changes,
                        continues,
                        title,
                    };
                    Ok((new, follows))
                })
                .await
                .map_err(|error| failed(error.to_string()))??;
                self.create_following(new.0, Some(new.1), None).await
            }
        }
    }

    /// Continues a Chat with an Agent on another Chat app: a new Chat in the same
    /// folder with the same linked records, whose first message is this one. The
    /// earlier Chat is only read.
    pub async fn continue_with(
        self: &Arc<Self>,
        input: ContinueChatInput,
        comment_guard: Option<CommentSendGuard>,
    ) -> Outcome<Created> {
        let chats = Arc::clone(self);
        let (new, follows) = blocking(move || -> Outcome<_> {
            let workspace = chats.workspace()?;
            let earlier = workspace.chat(&input.chat_id)?;
            if earlier.trashed {
                return Err(ticketd_core::Error::ChatTrashed(earlier.id).into());
            }
            let agent = workspace.agent(&input.agent_id)?;
            let mut links: Vec<LinkRef> = earlier.links.into_iter().map(LinkRef::from).collect();
            for link in input.links {
                if !links.contains(&link) {
                    links.push(link);
                }
            }
            let new = NewChatInput {
                home: None,
                command_id: input.command_id,
                harness_id: agent.runs_with.harness.as_str().to_owned(),
                codex_account_id: None,
                folder: Some(earlier.execution_folder),
                new_worktree: None,
                worktree_id: workspace.chat_worktree_id(&earlier.id)?,
                links,
                message: input.message,
                attachments: input.attachments,
                notes: input.notes,
                new_design: false,
                template_draft: None,
                board: workspace.chat_board(&earlier.id)?.map(|board| board.id),
                model: agent.runs_with.model,
                effort: None,
                permission: None,
            };
            let follows = Follows::Chat {
                chat_id: earlier.id,
                agent_id: agent.id,
                excluded: input.excluded,
                comment_guard,
            };
            Ok((new, follows))
        })
        .await
        .map_err(|error| failed(error.to_string()))??;
        self.create_following(new, Some(follows), None).await
    }

    /// Starts an Agent on a ticket, in a Chat of its own with the ticket linked. One
    /// start is one Chat: while that Chat works, or while its first message has not
    /// gone out, starting again answers with it and sends what is missing.
    pub async fn start_on_ticket(self: &Arc<Self>, input: StartTicketInput) -> Outcome<Created> {
        self.start_ticket_chat(input, false).await
    }

    /// The Chat of a ticket's step that the person drives: it gets the words, the folder
    /// and the mode that an Agent working alone would.
    pub async fn start_driven_step(self: &Arc<Self>, input: StartTicketInput) -> Outcome<Created> {
        self.start_ticket_chat(input, true).await
    }

    async fn start_ticket_chat(
        self: &Arc<Self>,
        input: StartTicketInput,
        driven: bool,
    ) -> Outcome<Created> {
        let _one_at_a_time = self.ticket_starts.lock().await;
        let host = self.host_async().await?;
        let chats = Arc::clone(self);
        let (new, follows, last, step) = blocking(move || -> Outcome<_> {
            let mut workspace = chats.workspace()?;
            let ticket = workspace.show_ticket(&input.reference)?;
            if ticket.trashed {
                return Err(failed(format!("{} is in Trash", ticket.reference)));
            }
            let workflow_task = ticketd_core::workflow_chat_task(&ticket);
            if workflow_task.is_none()
                && ticket
                    .prerequisites
                    .iter()
                    .any(|item| !item.trashed && item.unresolved)
            {
                return Err(failed("The ticket has open blockers."));
            }
            let agent = workspace.agent(&input.agent_id)?;
            let harness = agent.runs_with.harness.as_str().to_owned();
            chats.check_agent_app(&harness)?;
            let visit = workflow_task.as_ref().map(|(visit, _)| visit.clone());
            let last =
                workspace.last_ticket_start_for_visit(&ticket.id, &agent.id, visit.as_deref())?;
            // As "Chat about this ticket": the Project's folder, else a managed one.
            let folder = match &ticket.project_id {
                Some(id) => workspace
                    .list_projects()?
                    .into_iter()
                    .find(|project| project.id == *id && !project.archived)
                    .map(|project| project.path)
                    .filter(|path| !path.is_empty()),
                None => None,
            };
            // An earlier start that is under way already has its folder, and holds it.
            let under_way = last
                .as_ref()
                .is_some_and(|last| last.working || last.first_message == FirstMessage::Sent);
            let step = match driven && !under_way {
                true => workspace.prepare_driven_step(&ticket.reference, &agent.id)?,
                false => None,
            };
            let mut new = NewChatInput {
                home: None,
                command_id: uuid::Uuid::new_v4().to_string(),
                harness_id: harness,
                codex_account_id: None,
                folder,
                new_worktree: None,
                worktree_id: None,
                links: vec![LinkRef {
                    kind: LinkKind::Ticket,
                    id: ticket.id.clone(),
                }],
                message: workflow_task.map(|(_, task)| task).unwrap_or_else(|| {
                    format!("{WORK_ON_LEAD}{}: {}", ticket.reference, ticket.title)
                }),
                attachments: Vec::new(),
                notes: Vec::new(),
                new_design: false,
                template_draft: None,
                board: None,
                model: agent.runs_with.model,
                effort: None,
                permission: None,
            };
            if let Some(step) = &step {
                new.folder = Some(step.folder.clone());
                new.worktree_id = step.worktree;
                new.message = step.message.clone();
                new.permission = step.mode.map(str::to_owned);
            }
            let follows = Follows::Ticket {
                ticket_id: ticket.id,
                agent_id: agent.id,
                expected_status: Some(ticket.status),
                visit,
            };
            Ok((new, follows, last, step))
        })
        .await
        .map_err(|error| failed(error.to_string()))??;
        if let Some(last) = last {
            if last.working || self.live(&last.chat_id).activity != Activity::Idle {
                return Ok(Created {
                    chat_id: last.chat_id,
                    send_error: None,
                });
            }
            if last.first_message != FirstMessage::Sent {
                if let Follows::Ticket {
                    ticket_id,
                    agent_id,
                    expected_status,
                    visit,
                } = &follows
                {
                    self.finish_start(
                        &host,
                        &last,
                        new,
                        ticket_start_admission(
                            ticket_id.clone(),
                            agent_id.clone(),
                            last.chat_id.clone(),
                            *expected_status,
                            visit.clone(),
                        ),
                    )
                    .await?;
                }
                self.record_driven_step(&last.chat_id, step.as_ref())?;
                return Ok(Created {
                    chat_id: last.chat_id,
                    send_error: None,
                });
            }
        }
        if let Follows::Ticket {
            ticket_id,
            agent_id,
            expected_status,
            visit,
        } = &follows
        {
            self.workspace()?.check_ticket_start_with_visit(
                ticket_id,
                None,
                None,
                Some(agent_id),
                *expected_status,
                visit.as_deref(),
            )?;
        }
        let created = self.create_following(new, Some(follows), None).await?;
        self.record_driven_step(&created.chat_id, step.as_ref())?;
        Ok(created)
    }

    fn record_driven_step(&self, chat_id: &str, step: Option<&DrivenStep>) -> Outcome<()> {
        if let Some(step) = step {
            self.workspace()?.record_driven_step(chat_id, step)?;
        }
        Ok(())
    }

    /// Sends what an earlier start of this Chat could not, with the Agent's model and
    /// the message as the ticket reads now.
    async fn finish_start(
        self: &Arc<Self>,
        host: &ChatHost,
        last: &TicketStart,
        now: NewChatInput,
        admission: ticketd_chat_host::StartAdmission,
    ) -> Outcome<()> {
        let chats = Arc::clone(self);
        let chat_id = last.chat_id.clone();
        let chat_id = blocking(move || -> Outcome<String> {
            let chat = chats.workspace()?.chat(&chat_id)?;
            if chat.folder_managed {
                std::fs::create_dir_all(&chat.execution_folder).map_err(|error| {
                    failed(format!("could not create the Chat's folder: {error}"))
                })?;
            }
            Ok(chat.id)
        })
        .await
        .map_err(|error| failed(error.to_string()))??;
        let settings = StartSettings {
            model: now.model,
            ..StartSettings::default()
        };
        host.prepare_first_send(&chat_id, settings)
            .await
            .map_err(ChatFailure::from)?;
        if last.first_message == FirstMessage::Queued {
            match host.resume_start_queue(&chat_id, admission).await {
                // A Chat that is working takes its queue itself: a second click got here
                // while the first one's message was being handed over.
                Ok(()) | Err(HostError::Working) => {}
                Err(error) => return Err(error.into()),
            }
        } else {
            host.send_start(
                &chat_id,
                &last.request_id,
                &now.message,
                Vec::new(),
                admission,
            )
            .await
            .map_err(ChatFailure::from)?;
        }
        Ok(())
    }

    /// The person's explicit send to a saved Agent. Records the request with the
    /// discussion's Chat, then gives the Chat the question like any other input.
    /// Repeating `request_id` cannot send it twice.
    pub async fn request_agent(self: &Arc<Self>, send: AgentSend) -> Outcome<AgentRequest> {
        let host = self.host_async().await?;
        // An earlier Stop is saved first, so that it cannot take this request with it.
        self.advice(host.clone()).save_stops().await?;
        let chats = Arc::clone(self);
        let question = send.question.clone();
        let request_id = send.request_id.clone();
        let (mut request, queue_paused) = blocking(move || -> Outcome<_> {
            let mut workspace = chats.workspace()?;
            let agent = workspace.agent(&send.agent_id)?;
            let harness = agent.runs_with.harness.as_str().to_owned();
            if !chats
                .adapters
                .iter()
                .any(|adapter| adapter.harness().key.as_str() == harness)
            {
                return Err(failed(chats.unavailable(&harness)));
            }
            let folder = managed_chat_folders(&workspace)?.join(&send.request_id);
            let source = match (&send.discussion_id, &send.file) {
                (Some(id), _) => workspace.discussion(id, 1, 0)?.discussion.source,
                (None, Some(file)) => DiscussionSource::attachment(&file.attachment_id),
                (None, None) => match &send.artifact {
                    Some(artifact) => DiscussionSource::artifact(&artifact.artifact_id),
                    None => asked_on(send.document_id.as_deref(), send.source.as_ref()),
                },
            };
            let ticket = workspace
                .discussion_ticket_reference(&source)?
                .unwrap_or_default();
            let subject = match source.kind {
                DiscussionSourceKind::Document => {
                    let document = workspace.show_document(&source.id)?;
                    document.title.unwrap_or(document.heading)
                }
                DiscussionSourceKind::Ticket => ticket,
                DiscussionSourceKind::TicketUpdate => format!("an update on {ticket}"),
                DiscussionSourceKind::Attachment => workspace.attachment(&source.id)?.display_name,
                DiscussionSourceKind::Plan => workspace.show_plan(&source.id)?.plan.name,
                DiscussionSourceKind::Artifact => workspace.artifact(&source.id, None)?.title,
            };
            let title = format!("{} on {subject}", agent.name);
            let draft = NewAgentRequest {
                request_id: send.request_id,
                discussion_id: send.discussion_id.clone().unwrap_or_default(),
                agent_id: send.agent_id,
                question: send.question,
                excluded: send.excluded,
                chat: NewChat {
                    title: Some(title),
                    harness,
                    execution_folder: folder.to_string_lossy().into_owned(),
                    folder_managed: true,
                    links: Vec::new(),
                },
            };
            let request = match (&send.change, &send.discussion_id, &send.file) {
                (Some(change), Some(_), _) => workspace.request_change(draft, change)?,
                (Some(_), None, _) => {
                    return Err(failed("add the comment before asking for a change"));
                }
                (None, Some(_), _) => workspace.request_agent(draft)?,
                (None, None, Some(file)) => workspace.request_agent_in_new_file_discussion(
                    &file.attachment_id,
                    file.revision_id.as_deref(),
                    &file.locator,
                    file.expected_locator.as_deref(),
                    draft,
                )?,
                (None, None, None) if send.artifact.is_some() => {
                    let Some(at) = &send.artifact else {
                        return Err(failed("name the Artifact version"));
                    };
                    workspace.request_agent_in_new_artifact_discussion(
                        &at.artifact_id,
                        &at.version_id,
                        &at.member,
                        &at.locator,
                        draft,
                    )?
                }
                (None, None, None) => workspace.request_agent_in_new_discussion(
                    &source,
                    send.selection.as_ref(),
                    draft,
                )?,
            };
            let chat = workspace.chat(&request.chat_id)?;
            drop(workspace);
            if chat.folder_managed {
                std::fs::create_dir_all(&chat.execution_folder).map_err(|error| {
                    failed(format!("could not create the Chat's folder: {error}"))
                })?;
            }
            Ok((request, chat.queue_paused))
        })
        .await
        .map_err(|error| failed(error.to_string()))??;
        let message = host
            .send(
                &request.chat_id,
                Some(&request_id),
                &question,
                SendMode::Auto,
            )
            .await?;
        if request.answer_entry_id.is_some() || request.state == AgentRequestState::Stopped {
            return Ok(request);
        }
        if request.message_id.is_none()
            && request.state == AgentRequestState::Waiting
            && message.queued
        {
            request.message_id = Some(message.id);
            request.paused = queue_paused;
            return Ok(request);
        }
        let chats = Arc::clone(self);
        blocking(move || chats.agent_request(&request.discussion_id, &request_id))
            .await
            .map_err(|error| failed(error.to_string()))?
    }

    fn agent_request(&self, discussion_id: &str, request_id: &str) -> Outcome<AgentRequest> {
        self.workspace()?
            .agent_requests(discussion_id)?
            .into_iter()
            .find(|request| request.id == request_id)
            .ok_or_else(|| failed("this request is unknown"))
    }

    /// Stop one request: publication is revoked before anything is cancelled.
    pub async fn stop_agent_request(self: &Arc<Self>, request_id: &str) -> Outcome<AgentRequest> {
        Ok(self
            .advice(self.host_async().await?)
            .stop_agent_request(request_id)
            .await?)
    }

    /// Mark read the Chats whose latest outcome these discussions show.
    pub async fn discussions_seen(self: &Arc<Self>, discussion_ids: Vec<String>) -> Outcome<()> {
        let chats = Arc::clone(self);
        let (host, changed) = blocking(move || -> Outcome<(Option<ChatHost>, Vec<String>)> {
            let mut workspace = chats.workspace()?;
            let mut shown = Vec::new();
            let mut seen = std::collections::HashSet::new();
            for id in &discussion_ids {
                for chat_id in workspace.chats_shown_by_discussion(id)? {
                    if seen.insert(chat_id.clone()) {
                        shown.push(chat_id);
                    }
                }
            }
            if shown.is_empty() {
                return Ok((None, Vec::new()));
            }
            let host = match chats.started_host() {
                Some(host) => {
                    if lock(&chats.restore_state).replacing {
                        return Err(failed(RESTORING_WORKSPACE));
                    }
                    host
                }
                None => {
                    drop(workspace);
                    let host = chats.host()?;
                    workspace = chats.workspace()?;
                    host
                }
            };
            let mut changed = Vec::new();
            for chat_id in shown {
                let updated = chats
                    .write_explicit_seen(&chat_id, || workspace.try_mark_chat_seen(&chat_id))?;
                if updated.is_some() {
                    changed.push(chat_id);
                }
            }
            Ok((Some(host), changed))
        })
        .await
        .map_err(|error| failed(error.to_string()))??;
        if let Some(host) = host {
            for chat_id in changed {
                host.notify_changed(&chat_id).await?;
            }
        }
        Ok(())
    }

    /// Write settled answers to their discussions. Cheap when nothing is waiting.
    pub fn publish_agent_answers(&self) {
        // A Stop that is not saved yet may cover one of them.
        if self.started_host().is_some_and(|host| host.stops_unsaved()) {
            return;
        }
        let published = self
            .workspace()
            .and_then(|mut workspace| Ok(workspace.publish_agent_answers()?));
        if let Err(error) = published {
            tracing::warn!(error_kind = error.code, "could not publish Agent answers");
        }
    }
}
