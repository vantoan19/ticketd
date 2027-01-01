use super::*;
use ticketd_core::{
    browser_use::{KeepQuestion, SiteQuestion},
    connector_calls::ConnectorApproval,
};

const MAX_OPEN_QUESTIONS: usize = 8;

pub(super) enum RequestSource {
    Harness {
        generation: RuntimeGeneration,
        request: NativeRequestId,
    },
    Part {
        admission: crate::CallerAdmission,
        /// The ID of the option that the person chose.
        reply: Reply<&'static str>,
    },
}

/// A question that a part of ticketd asks the person in a caller's Chat.
pub(crate) struct PartQuestion {
    pub(crate) id: String,
    pub(crate) kind: ChatInteractionKind,
    pub(crate) prompt: String,
    pub(crate) reason: String,
    pub(crate) ask: InteractionKind,
}

fn choices<const N: usize>(
    description: String,
    labels: [(&str, String, crate::ApprovalOptionKind); N],
) -> InteractionKind {
    InteractionKind::NativeApproval {
        description,
        reason: None,
        options: labels
            .into_iter()
            .map(|(id, label, kind)| crate::ApprovalOption {
                kind: Some(kind),
                id: id.into(),
                label,
                warning: None,
            })
            .collect(),
    }
}

impl PartQuestion {
    pub(crate) fn connector(approval: &ConnectorApproval) -> Result<Self, HostError> {
        // The connector can correlate a Step for display. The question still
        // belongs to the authenticated Chat and the person answers it there.
        let prompt = format!(
            "{} wants to {} in {}",
            approval.asker, approval.action, approval.service
        );
        let reason =
            serde_json::to_string(approval).map_err(|error| HostError::Core(error.into()))?;
        let ask = if approval.always_allow {
            choices(
                approval.action.clone(),
                [
                    (
                        "allow",
                        "Allow once".into(),
                        crate::ApprovalOptionKind::AllowOnce,
                    ),
                    (
                        "always_allow",
                        permanent_connector_option(approval),
                        crate::ApprovalOptionKind::AllowAlways,
                    ),
                    (
                        "deny",
                        "Decline".into(),
                        crate::ApprovalOptionKind::RejectOnce,
                    ),
                ],
            )
        } else {
            InteractionKind::approval(
                Some(&approval.action),
                None,
                "Connector change",
                vec![ApprovalDecision::Allow, ApprovalDecision::Deny],
            )
        };
        Ok(Self {
            id: approval.interaction_id(),
            kind: ChatInteractionKind::ConnectorApproval,
            prompt,
            reason,
            ask,
        })
    }

    pub(crate) fn keep(request: uuid::Uuid, question: &KeepQuestion) -> Result<Self, HostError> {
        let prompt = format!("{} wants to keep {}", question.asker, question.what());
        Ok(Self {
            id: KeepQuestion::interaction_id(request),
            // A plain approval, which every version of ticketd can read.
            kind: ChatInteractionKind::Approval,
            reason: serde_json::to_string(question)
                .map_err(|error| HostError::Core(error.into()))?,
            // No "always": each keep is asked.
            ask: choices(
                prompt.clone(),
                [
                    ("keep", "Keep".into(), crate::ApprovalOptionKind::AllowOnce),
                    (
                        "deny",
                        "Don't keep".into(),
                        crate::ApprovalOptionKind::RejectOnce,
                    ),
                ],
            ),
            prompt,
        })
    }

    pub(crate) fn site(request: uuid::Uuid, question: &SiteQuestion) -> Result<Self, HostError> {
        let prompt = format!(
            "{} wants to use {} in a browser",
            question.asker,
            question.site()
        );
        Ok(Self {
            id: SiteQuestion::interaction_id(request),
            // A plain approval, which every version of ticketd can read.
            kind: ChatInteractionKind::Approval,
            reason: serde_json::to_string(question)
                .map_err(|error| HostError::Core(error.into()))?,
            ask: choices(
                prompt.clone(),
                [
                    (
                        "allow",
                        "Allow for this task".into(),
                        crate::ApprovalOptionKind::AllowOnce,
                    ),
                    (
                        "always_allow",
                        "Always allow here".into(),
                        crate::ApprovalOptionKind::AllowAlways,
                    ),
                    (
                        "deny",
                        "Don't allow".into(),
                        crate::ApprovalOptionKind::RejectOnce,
                    ),
                    // Choices of their own, so that no window takes a bare yes for more than it says.
                    // The card offers these two as a switch.
                    (
                        "allow_pictures",
                        "Allow for this task, with pictures".into(),
                        crate::ApprovalOptionKind::AllowOnce,
                    ),
                    (
                        "always_allow_pictures",
                        "Always allow here, with pictures".into(),
                        crate::ApprovalOptionKind::AllowAlways,
                    ),
                ],
            ),
            prompt,
        })
    }
}

impl RequestSource {
    pub(super) fn is_harness(&self) -> bool {
        matches!(self, Self::Harness { .. })
    }

    pub(super) fn generation(&self) -> Option<RuntimeGeneration> {
        match self {
            Self::Harness { generation, .. } => Some(*generation),
            Self::Part { .. } => None,
        }
    }
}

/// Register for closure of each pending broker receiver without a timer.
pub(super) async fn wait_for_withdrawn_question(interactions: &mut BTreeMap<String, LiveRequest>) {
    std::future::poll_fn(|cx| {
        for live in interactions.values_mut() {
            if let RequestSource::Part { reply, .. } = &mut live.from
                && live.answering.is_none()
                && reply.poll_closed(cx).is_ready()
            {
                return std::task::Poll::Ready(());
            }
        }
        std::task::Poll::Pending
    })
    .await
}

fn permanent_connector_option(approval: &ConnectorApproval) -> String {
    let tool = approval
        .tool_label
        .as_deref()
        .filter(|label| !label.trim().is_empty())
        .or_else(|| {
            approval
                .tool_review
                .as_ref()
                .map(|review| review.tool.as_str())
        })
        .filter(|name| !name.trim().is_empty());
    match tool {
        Some(tool) => format!("Always allow “{}” in Chats", tool.escape_debug()),
        None => "Always allow this tool in Chats".into(),
    }
}

impl Supervisor {
    pub(super) async fn ask_part(
        &mut self,
        admission: crate::CallerAdmission,
        question: PartQuestion,
        reply: Reply<&'static str>,
    ) {
        self.expire_stopped_questions();
        if reply.is_closed()
            || self.unattended.is_some()
            || admission.identity().run_id.is_some()
            || admission.identity().chat_id != self.chat_id
            || admission.with_original_stops(|| ()).is_err()
        {
            let _ = reply.send(Err(HostError::InteractionExpired));
            return;
        }
        if self.interactions.len() >= MAX_OPEN_QUESTIONS {
            let _ = reply.send(Err(HostError::QuestionQueueFull));
            return;
        }
        let PartQuestion {
            id,
            kind,
            prompt,
            reason,
            ask,
        } = question;
        if self.interactions.contains_key(&id) {
            let _ = reply.send(Err(HostError::InteractionExpired));
            return;
        }
        let chat = self.chat_id.clone();
        let interaction_id = id.clone();
        let written = self
            .write_workspace_command(move |core| {
                core.record_chat_observations(
                    &chat,
                    vec![ChatObservation::InteractionRequested {
                        interaction_id,
                        turn_id: None,
                        owner: ChatOwner::Main,
                        kind,
                        native_request_id: None,
                        prompt,
                        reason: Some(reason),
                        tool_id: None,
                    }],
                )
            })
            .await;
        if let Err(error) = written {
            let _ = reply.send(Err(HostError::ApprovalPromptNotSaved(Box::new(error))));
            return;
        }
        self.interactions.insert(
            id,
            LiveRequest {
                from: RequestSource::Part { admission, reply },
                turn_id: None,
                owner: ChatOwner::Main,
                kind: ask,
                answering: None,
            },
        );
        self.expire_stopped_questions();
    }

    async fn respond_to_part(&mut self, id: String, answer: InteractionAnswer, reply: Reply<()>) {
        self.expire_stopped_questions();
        let Some(LiveRequest {
            from: RequestSource::Part { admission, .. },
            kind,
            answering,
            ..
        }) = self
            .interactions
            .get_mut(&id)
            .filter(|live| live.answering.is_none())
        else {
            let _ = reply.send(Err(HostError::InteractionExpired));
            return;
        };
        let response = match answer {
            InteractionAnswer::Approval(ApprovalDecision::Allow) => "allow",
            InteractionAnswer::Approval(ApprovalDecision::Deny) => "deny",
            InteractionAnswer::NativeApproval(option)
                if matches!(kind,
                    InteractionKind::NativeApproval { options, .. }
                        if options.iter().any(|item| item.id == option)
                ) =>
            {
                match option.as_str() {
                    "always_allow" => "always_allow",
                    "allow" => "allow",
                    "keep" => "keep",
                    "allow_pictures" => "allow_pictures",
                    "always_allow_pictures" => "always_allow_pictures",
                    _ => "deny",
                }
            }
            _ => {
                let _ = reply.send(Err(HostError::InteractionExpired));
                return;
            }
        };
        let admission = admission.clone();
        let chat = self.chat_id.clone();
        let interaction_id = id.clone();
        *answering = Some(response.into());
        let saved = self
            .write_workspace_command(move |core| {
                if admission.with_original_stops(|| ()).is_err() {
                    return Ok(false);
                }
                core.record_chat_observations(
                    &chat,
                    vec![ChatObservation::InteractionResolved {
                        interaction_id,
                        state: ChatInteractionState::Answered,
                        response: Some(response.into()),
                    }],
                )?;
                Ok(true)
            })
            .await;
        if matches!(&saved, Ok(true)) {
            if let Some(LiveRequest {
                from: RequestSource::Part { reply: waiting, .. },
                ..
            }) = self.interactions.remove(&id)
            {
                let _ = waiting.send(Ok(response));
            }
        } else if let Some(live) = self.interactions.get_mut(&id) {
            live.answering = None;
        }
        self.expire_stopped_questions();
        let _ = reply.send(saved.and_then(|yes| {
            if yes {
                Ok(())
            } else {
                Err(HostError::InteractionExpired)
            }
        }));
    }

    pub(super) fn expire_stopped_questions(&mut self) {
        self.expire_questions_where(|admission, reply| {
            reply.is_closed() || admission.with_original_stops(|| ()).is_err()
        });
    }

    pub(super) fn expire_part_questions(&mut self) {
        self.expire_questions_where(|_, _| true);
    }

    fn expire_questions_where(
        &mut self,
        should_expire: impl Fn(&crate::CallerAdmission, &Reply<&'static str>) -> bool,
    ) {
        let mut expired = Vec::new();
        self.interactions.retain(|id, live| {
            if let RequestSource::Part { admission, reply } = &live.from
                && live.answering.is_none()
                && should_expire(admission, reply)
            {
                expired.push(ChatObservation::InteractionResolved {
                    interaction_id: id.clone(),
                    state: ChatInteractionState::Expired,
                    response: None,
                });
                return false;
            }
            true
        });
        self.record_if_any(expired);
    }

    /// Only a request in the live registry, issued by the current runtime and not yet
    /// answered, can receive an answer.
    pub(super) async fn respond(
        &mut self,
        interaction_id: String,
        answer: InteractionAnswer,
        reply: Reply<()>,
    ) {
        if self
            .interactions
            .get(&interaction_id)
            .is_some_and(|live| !live.from.is_harness())
        {
            self.respond_to_part(interaction_id, answer, reply).await;
            return;
        }
        let current = self.runtime.as_ref().map(|runtime| runtime.generation);
        let live = self.interactions.get_mut(&interaction_id).filter(|live| {
            live.from.generation() == current && live.from.is_harness() && live.answering.is_none()
        });
        let (Some(live), Some(runtime)) = (live, &self.runtime) else {
            let _ = reply.send(Err(HostError::InteractionExpired));
            return;
        };
        // The harness still holds the native request if it refuses a mismatched answer.
        if matches!(live.kind, InteractionKind::NativeApproval { .. })
            && !matches!(answer, InteractionAnswer::NativeApproval(_))
        {
            let _ = reply.send(Err(HostError::InteractionExpired));
            return;
        }
        let response = match &answer {
            InteractionAnswer::Approval(ApprovalDecision::Allow) => "allow".to_owned(),
            InteractionAnswer::Approval(ApprovalDecision::AllowForSession) => {
                "allow for session".to_owned()
            }
            InteractionAnswer::Approval(ApprovalDecision::Deny) => "deny".to_owned(),
            InteractionAnswer::NativeApproval(id) => {
                let InteractionKind::NativeApproval { options, .. } = &live.kind else {
                    let _ = reply.send(Err(HostError::InteractionExpired));
                    return;
                };
                let Some(option) = options.iter().find(|option| option.id == *id) else {
                    let _ = reply.send(Err(HostError::InteractionExpired));
                    return;
                };
                format!("choice:{}", option.label)
            }
            InteractionAnswer::Refuse(_) => {
                let _ = reply.send(Err(HostError::InteractionExpired));
                return;
            }
            InteractionAnswer::Answers(answers) => answers
                .iter()
                .map(|answer| answer.values.join(", "))
                .collect::<Vec<_>>()
                .join("\n"),
        };
        live.answering = Some(response.clone());
        let RequestSource::Harness {
            generation,
            request,
        } = &live.from
        else {
            let _ = reply.send(Err(HostError::InteractionExpired));
            return;
        };
        let request = InteractionResponse {
            generation: *generation,
            request: request.clone(),
            answer,
        };
        let (handle, done) = (runtime.handle.clone(), self.done.clone());
        tokio::spawn(async move {
            let outcome = timeout(HARNESS_CALL_TIMEOUT, handle.respond(request))
                .await
                .unwrap_or(RespondOutcome::UnknownAfterLoss);
            let _ = done.send(Done::Responded {
                interaction_id,
                response,
                outcome,
                reply,
            });
        });
    }

    pub(super) fn on_interaction(
        &mut self,
        run: &str,
        generation: RuntimeGeneration,
        request: InteractionRequest,
        mut observations: Vec<ChatObservation>,
    ) {
        self.expire_stopped_questions();
        if self.interactions.len() >= MAX_OPEN_QUESTIONS {
            self.record(observations);
            if let Some(runtime) = &self.runtime {
                let handle = runtime.handle.clone();
                let response = InteractionResponse {
                    generation,
                    request: request.request,
                    answer: InteractionAnswer::Refuse(HostError::QuestionQueueFull.to_string()),
                };
                tokio::spawn(async move {
                    let _ = timeout(HARNESS_CALL_TIMEOUT, handle.respond(response)).await;
                });
            }
            return;
        }
        // A sub-agent's request belongs to the sub-agent, not to the turn that happens to
        // be running: it needs no turn, and no turn's end takes it away.
        let (turn_id, owner) = match request.owner {
            Some(owner) => (None, ChatOwner::SubAgent { native_id: owner.0 }),
            None => {
                let native_turn = request
                    .turn
                    .or_else(|| self.active.as_ref().map(|active| active.native.clone()));
                let Some(turn_id) =
                    native_turn.and_then(|turn| self.turn(&turn, &mut observations))
                else {
                    // It cannot be recorded, so it cannot be offered; it stays unanswered.
                    self.notice(
                        "The harness asked something outside a turn; it was not answered."
                            .to_owned(),
                    );
                    return;
                };
                (Some(turn_id), ChatOwner::Main)
            }
        };
        let interaction_id = format!("{run}:request:{}", request.request.0);
        let (kind, prompt, reason) = match &request.kind {
            InteractionKind::Approval {
                description,
                reason,
                ..
            }
            | InteractionKind::NativeApproval {
                description,
                reason,
                ..
            } => (
                ChatInteractionKind::Approval,
                description.clone(),
                reason.clone(),
            ),
            InteractionKind::Question { questions } => (
                ChatInteractionKind::Question,
                questions
                    .iter()
                    .map(|question| question.prompt.as_str())
                    .collect::<Vec<_>>()
                    .join("\n"),
                None,
            ),
        };
        observations.push(ChatObservation::InteractionRequested {
            interaction_id: interaction_id.clone(),
            turn_id: turn_id.clone(),
            owner: owner.clone(),
            kind,
            native_request_id: Some(request.request.0.clone()),
            prompt,
            reason,
            tool_id: request
                .item
                .as_ref()
                .map(|item| format!("{run}:{}", item.0)),
        });
        self.record(observations);
        self.interactions.insert(
            interaction_id,
            LiveRequest {
                from: RequestSource::Harness {
                    generation,
                    request: request.request,
                },
                turn_id,
                owner,
                kind: request.kind,
                answering: None,
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::FakeAdapter;
    use ticketd_core::Workspace;

    async fn shown(host: &crate::ChatHost, chat: &str, id: &str) {
        timeout(Duration::from_secs(5), async {
            while !host.live().get(chat).is_some_and(|live| {
                live.interactions
                    .iter()
                    .any(|item| item.interaction_id == id)
            }) {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn a_site_question_is_saved_first_and_answered_only_by_a_person() {
        use ticketd_core::browser_use::SiteQuestion;

        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("workspace.sqlite3");
        let mut workspace = Workspace::open(&path).unwrap();
        let chat = workspace
            .create_chat(
                None,
                ticketd_core::NewChat {
                    title: None,
                    harness: "claude-code".into(),
                    execution_folder: folder.path().to_string_lossy().into_owned(),
                    folder_managed: false,
                    links: Vec::new(),
                },
            )
            .unwrap();
        workspace
            .set_chat_effective_settings(&chat.id, r#"{"permission":"full"}"#)
            .unwrap();
        drop(workspace);
        let fake = FakeAdapter::claude();
        let host = crate::ChatHost::new(
            crate::test_hooks::warm_opener(&path),
            vec![Arc::new(fake.clone())],
        )
        .unwrap();
        host.continue_after_limit(&chat.id).await.unwrap();
        timeout(Duration::from_secs(5), fake.wait_for_submissions(1))
            .await
            .unwrap();
        let admission = host
            .admit_caller(
                fake.opens()[0].secret,
                &ticketd_core::app_channel::CallerClaims::default(),
            )
            .unwrap();
        let question = SiteQuestion::new(
            "Codex".into(),
            "http://localhost:5173".into(),
            "Check the save",
        );
        let ask = |request: uuid::Uuid| {
            let (host, admission, question) = (host.clone(), admission.clone(), question.clone());
            tokio::spawn(async move { host.ask_site(admission, request, question).await })
        };

        for (option, answer) in [
            ("allow", crate::SiteAnswer::ThisTask { pictures: false }),
            (
                "always_allow",
                crate::SiteAnswer::Always { pictures: false },
            ),
            (
                "allow_pictures",
                crate::SiteAnswer::ThisTask { pictures: true },
            ),
            (
                "always_allow_pictures",
                crate::SiteAnswer::Always { pictures: true },
            ),
            ("deny", crate::SiteAnswer::No),
        ] {
            let request = uuid::Uuid::new_v4();
            let id = SiteQuestion::interaction_id(request);
            let waiting = ask(request);
            shown(&host, &chat.id, &id).await;
            // Saved before it is asked, as an approval that every version can read.
            let pending = Workspace::open(&path)
                .unwrap()
                .chat_pending_interactions(&chat.id)
                .unwrap();
            let [ChatItem::Interaction(stored)] = pending.as_slice() else {
                panic!("one question");
            };
            assert_eq!(stored.kind, ChatInteractionKind::Approval);
            assert_eq!(
                stored.prompt,
                "Codex wants to use localhost:5173 in a browser"
            );
            assert_eq!(SiteQuestion::stored(stored), Some(question.clone()));
            let InteractionKind::NativeApproval { options, .. } =
                host.live()[&chat.id].interactions[0].kind.clone()
            else {
                panic!("the choices");
            };
            assert_eq!(
                options
                    .iter()
                    .map(|option| option.label.as_str())
                    .collect::<Vec<_>>(),
                [
                    "Allow for this task",
                    "Always allow here",
                    "Don't allow",
                    "Allow for this task, with pictures",
                    "Always allow here, with pictures"
                ]
            );
            // Full access answers nothing by itself.
            assert!(!waiting.is_finished());
            host.respond(
                &chat.id,
                &id,
                InteractionAnswer::NativeApproval(option.into()),
            )
            .await
            .unwrap();
            assert_eq!(waiting.await.unwrap().unwrap(), answer);
        }

        // Keeping pictures is asked the same way, with no "always".
        for (option, yes) in [("keep", true), ("deny", false)] {
            let request = uuid::Uuid::new_v4();
            let id = ticketd_core::browser_use::KeepQuestion::interaction_id(request);
            let keep = ticketd_core::browser_use::KeepQuestion {
                asker: "Codex".into(),
                origin: "http://localhost:5173".into(),
                pictures: 2,
                record: "T-12 Save".into(),
            };
            let (asking, admission) = (host.clone(), admission.clone());
            let waiting =
                tokio::spawn(async move { asking.ask_keep(admission, request, keep).await });
            shown(&host, &chat.id, &id).await;
            let InteractionKind::NativeApproval { options, .. } =
                host.live()[&chat.id].interactions[0].kind.clone()
            else {
                panic!("the choices");
            };
            assert_eq!(options.len(), 2);
            host.respond(
                &chat.id,
                &id,
                InteractionAnswer::NativeApproval(option.into()),
            )
            .await
            .unwrap();
            assert_eq!(waiting.await.unwrap().unwrap(), yes);
        }

        let request = uuid::Uuid::new_v4();
        let id = SiteQuestion::interaction_id(request);
        let waiting = ask(request);
        shown(&host, &chat.id, &id).await;
        waiting.abort();
        timeout(Duration::from_secs(5), async {
            while host
                .live()
                .get(&chat.id)
                .is_some_and(|live| !live.interactions.is_empty())
            {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
        assert!(
            host.respond(
                &chat.id,
                &id,
                InteractionAnswer::NativeApproval("allow".into()),
            )
            .await
            .is_err()
        );
        assert_eq!(fake.respond_calls(), 0);
        assert!(host.quit().await.is_empty());
    }

    #[tokio::test]
    async fn connector_approval_survives_harness_loss_and_only_a_person_can_answer_it() {
        use ticketd_core::{
            connector_calls::{ReviewedConnectorTool, ToolChoice},
            connector_setup::ToolKind,
        };

        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("workspace.sqlite3");
        let mut workspace = Workspace::open(&path).unwrap();
        let chat = workspace
            .create_chat(
                None,
                ticketd_core::NewChat {
                    title: None,
                    harness: "claude-code".into(),
                    execution_folder: folder.path().to_string_lossy().into_owned(),
                    folder_managed: false,
                    links: Vec::new(),
                },
            )
            .unwrap();
        workspace
            .set_chat_effective_settings(&chat.id, r#"{"permission":"full"}"#)
            .unwrap();
        let review = workspace
            .review_connector_tools(
                "notion",
                &[ReviewedConnectorTool::new(
                    "notion",
                    "notion-update-page",
                    "Change a page",
                    ToolKind::Change,
                    &serde_json::json!({}),
                )],
            )
            .unwrap()
            .remove(0);
        drop(workspace);
        let fake = FakeAdapter::claude();
        let host = crate::ChatHost::new(
            crate::test_hooks::warm_opener(&path),
            vec![Arc::new(fake.clone())],
        )
        .unwrap();
        host.continue_after_limit(&chat.id).await.unwrap();
        timeout(Duration::from_secs(5), fake.wait_for_submissions(1))
            .await
            .unwrap();
        let proof = fake.opens()[0].secret.unwrap();
        let admit = || {
            host.admit_caller(
                Some(proof),
                &ticketd_core::app_channel::CallerClaims::default(),
            )
            .unwrap()
        };
        let ask = || ConnectorApproval {
            call_id: uuid::Uuid::new_v4(),
            asker: "An agent in this Chat".into(),
            service: "Development Connector".into(),
            action: "update a note".into(),
            tool_label: None,
            account: None,
            place_title: Some("Launch checklist".into()),
            place: "launch".into(),
            before: Some("Prior note".into()),
            preview: None,
            exact: r#"{"id":"launch","text":"New note"}"#.into(),
            prior_uncertain: false,
            prior_uncertain_call: None,
            tool_review: None,
            always_allow: false,
        };
        let first = ConnectorApproval {
            service: "Notion".into(),
            action: "change page passages".into(),
            tool_label: Some(review.description),
            tool_review: Some(review.key.clone()),
            always_allow: true,
            ..ask()
        };
        let stale = ConnectorApproval {
            call_id: uuid::Uuid::new_v4(),
            tool_review: Some(ticketd_core::connector_calls::ConnectorToolKey {
                revision: "obsolete revision".into(),
                ..review.key.clone()
            }),
            ..first.clone()
        };
        let stale_id = stale.interaction_id();
        let stopped = ask();
        let one = first.interaction_id();
        let two = stopped.interaction_id();
        let admission = admit();
        let first_wait = tokio::spawn({
            let host = host.clone();
            let admission = admission.clone();
            let approval = first.clone();
            async move { host.ask_connector_approval(admission, approval).await }
        });
        let stopped_wait = tokio::spawn({
            let host = host.clone();
            let admission = admission.clone();
            async move { host.ask_connector_approval(admission, stopped).await }
        });
        let stale_wait = tokio::spawn({
            let host = host.clone();
            let admission = admission.clone();
            async move { host.ask_connector_approval(admission, stale).await }
        });
        shown(&host, &chat.id, &stale_id).await;
        shown(&host, &chat.id, &one).await;
        shown(&host, &chat.id, &two).await;
        let live = host.live();
        let chat_live = live.get(&chat.id).unwrap();
        let kind = |id: &str| {
            &chat_live
                .interactions
                .iter()
                .find(|item| item.interaction_id == id)
                .unwrap()
                .kind
        };
        let InteractionKind::NativeApproval { options, .. } = kind(&one) else {
            panic!("expected three connector choices");
        };
        assert_eq!(
            options
                .iter()
                .map(|option| (option.id.as_str(), option.label.as_str()))
                .collect::<Vec<_>>(),
            [
                ("allow", "Allow once"),
                ("always_allow", "Always allow “Change a page” in Chats"),
                ("deny", "Decline"),
            ]
        );
        assert!(matches!(
            kind(&two),
            InteractionKind::Approval { decisions, .. }
                if decisions == &[ApprovalDecision::Allow, ApprovalDecision::Deny]
        ));
        assert!(
            host.respond(
                &chat.id,
                &one,
                InteractionAnswer::Approval(ApprovalDecision::AllowForSession)
            )
            .await
            .is_err()
        );

        fake.lose_process().await;
        timeout(Duration::from_secs(5), async {
            while admission.check().is_ok() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
        let workspace = Workspace::open(&path).unwrap();
        let pending = workspace.chat_pending_interactions(&chat.id).unwrap();
        assert_eq!(pending.len(), 3);
        assert!(
            pending
                .iter()
                .any(|item| matches!(item, ChatItem::Interaction(item)
            if ConnectorApproval::stored(item).as_ref() == Some(&first)))
        );
        drop(workspace);

        let rejected = host
            .respond(
                &chat.id,
                &stale_id,
                InteractionAnswer::NativeApproval("always_allow".into()),
            )
            .await
            .unwrap_err();
        assert!(rejected.to_string().contains("tool settings changed"));
        assert!(!stale_wait.is_finished());

        host.respond(
            &chat.id,
            &one,
            InteractionAnswer::NativeApproval("always_allow".into()),
        )
        .await
        .unwrap();
        assert_eq!(first_wait.await.unwrap().unwrap(), ApprovalDecision::Allow);
        assert_eq!(fake.respond_calls(), 0);
        assert!(
            host.respond(
                &chat.id,
                &one,
                InteractionAnswer::Approval(ApprovalDecision::Allow)
            )
            .await
            .is_err()
        );
        host.stop(&chat.id).await.unwrap();
        assert!(stopped_wait.await.unwrap().is_err());
        assert!(stale_wait.await.unwrap().is_err());
        assert!(admission.with_original_stops(|| ()).is_err());
        assert!(
            host.respond(
                &chat.id,
                &two,
                InteractionAnswer::Approval(ApprovalDecision::Allow)
            )
            .await
            .is_err()
        );
        assert!(host.quit().await.is_empty());

        let workspace = Workspace::open(&path).unwrap();
        assert_eq!(
            workspace.connector_tool_choice(&review.key).unwrap(),
            ToolChoice::Allow
        );
        let snapshot = workspace.chat_snapshot(&chat.id, 30).unwrap();
        assert!(
            snapshot
                .items
                .iter()
                .any(|item| matches!(item, ChatItem::Interaction(item)
            if item.id == two && item.state == ChatInteractionState::Expired))
        );
    }
}

#[cfg(test)]
mod shared_limit_tests {
    use super::*;
    use crate::testing::{FakeAdapter, Written};
    use ticketd_core::Workspace;

    fn approval() -> ConnectorApproval {
        ConnectorApproval {
            call_id: uuid::Uuid::new_v4(),
            asker: "An agent in this Chat".into(),
            service: "Fixture".into(),
            action: "post an update".into(),
            tool_label: None,
            account: None,
            place_title: None,
            place: "Launch".into(),
            before: None,
            preview: None,
            exact: "{}".into(),
            prior_uncertain: false,
            prior_uncertain_call: None,
            tool_review: None,
            always_allow: false,
        }
    }

    fn question(index: usize) -> EventKind {
        EventKind::InteractionRequested(InteractionRequest {
            request: NativeRequestId::new(format!("question-{index}")),
            turn: Some(NativeTurnId::new("turn-1")),
            owner: None,
            item: None,
            kind: InteractionKind::Question {
                questions: vec![crate::Question {
                    id: "input".into(),
                    prompt: format!("Question {index}?"),
                    options: Vec::new(),
                    multi_select: false,
                }],
            },
            detail: None,
        })
    }

    #[tokio::test]
    #[allow(clippy::unwrap_used)] // Fixture setup and assertions.
    async fn a_failed_approval_prompt_save_never_displays_the_question() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("workspace.sqlite3");
        let mut workspace = Workspace::open(&path).unwrap();
        let chat = workspace
            .create_chat(
                None,
                ticketd_core::NewChat {
                    title: None,
                    harness: "codex".into(),
                    execution_folder: folder.path().display().to_string(),
                    folder_managed: false,
                    links: Vec::new(),
                },
            )
            .unwrap();
        drop(workspace);
        let fake = FakeAdapter::codex();
        let host = crate::ChatHost::new(
            crate::test_hooks::warm_opener(&path),
            vec![Arc::new(fake.clone())],
        )
        .unwrap();
        host.continue_after_limit(&chat.id).await.unwrap();
        timeout(Duration::from_secs(5), fake.wait_for_submissions(1))
            .await
            .unwrap();
        let admission = host
            .admit_caller(
                fake.opens()[0].secret,
                &ticketd_core::app_channel::CallerClaims::default(),
            )
            .unwrap();

        let fault = rusqlite::Connection::open(&path).unwrap();
        fault
            .execute_batch(
                "CREATE TRIGGER fail_approval_save BEFORE INSERT ON chat_interactions
                 BEGIN SELECT RAISE(ABORT, 'fixture approval write failure'); END;",
            )
            .unwrap();
        let approval = approval();
        let id = approval.interaction_id();
        let failure = timeout(
            Duration::from_secs(5),
            host.ask_connector_approval(admission, approval),
        )
        .await
        .unwrap()
        .unwrap_err();
        assert!(matches!(failure, HostError::ApprovalPromptNotSaved(_)));
        assert_eq!(
            failure.to_string(),
            "Could not save the approval prompt in the Workspace."
        );
        assert!(
            host.live()
                .get(&chat.id)
                .is_none_or(|live| live.interactions.is_empty())
        );
        let persisted: bool = fault
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM chat_interactions WHERE id = ?1)",
                [id],
                |row| row.get(0),
            )
            .unwrap();
        assert!(!persisted);
        let _ = host.quit().await;
    }

    #[tokio::test]
    async fn withdrawing_one_connector_question_leaves_the_other_answerable() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("workspace.sqlite3");
        let mut workspace = Workspace::open(&path).unwrap();
        let chat = workspace
            .create_chat(
                None,
                ticketd_core::NewChat {
                    title: None,
                    harness: "codex".into(),
                    execution_folder: folder.path().display().to_string(),
                    folder_managed: false,
                    links: Vec::new(),
                },
            )
            .unwrap();
        drop(workspace);
        let fake = FakeAdapter::codex();
        let host = crate::ChatHost::new(
            crate::test_hooks::warm_opener(&path),
            vec![Arc::new(fake.clone())],
        )
        .unwrap();
        host.continue_after_limit(&chat.id).await.unwrap();
        timeout(Duration::from_secs(5), fake.wait_for_submissions(1))
            .await
            .unwrap();
        let admission = host
            .admit_caller(
                fake.opens()[0].secret,
                &ticketd_core::app_channel::CallerClaims::default(),
            )
            .unwrap();
        let ask = |question: ConnectorApproval| {
            let host = host.clone();
            let admission = admission.clone();
            tokio::spawn(async move { host.ask_connector_approval(admission, question).await })
        };
        let first = approval();
        let second = approval();
        let first_id = first.interaction_id();
        let second_id = second.interaction_id();
        let mut changed = host.changed();
        let first = ask(first);
        let second = ask(second);
        let interaction_ids = || {
            host.live_for(&chat.id)
                .interactions
                .into_iter()
                .map(|item| item.interaction_id)
                .collect::<HashSet<_>>()
        };
        timeout(Duration::from_secs(5), async {
            while interaction_ids() != HashSet::from([first_id.clone(), second_id.clone()]) {
                changed.changed().await.unwrap();
            }
        })
        .await
        .unwrap();

        first.abort();
        assert!(first.await.unwrap_err().is_cancelled());
        timeout(Duration::from_secs(5), async {
            while interaction_ids() != HashSet::from([second_id.clone()]) {
                changed.changed().await.unwrap();
            }
        })
        .await
        .unwrap();
        assert!(matches!(
            host.respond(
                &chat.id,
                &first_id,
                InteractionAnswer::Approval(ApprovalDecision::Allow),
            )
            .await,
            Err(HostError::InteractionExpired)
        ));
        host.respond(
            &chat.id,
            &second_id,
            InteractionAnswer::Approval(ApprovalDecision::Allow),
        )
        .await
        .unwrap();
        assert_eq!(second.await.unwrap().unwrap(), ApprovalDecision::Allow);
        assert!(host.quit().await.is_empty());

        let workspace = Workspace::open(&path).unwrap();
        let snapshot = workspace.chat_snapshot(&chat.id, 30).unwrap();
        for (id, state) in [
            (first_id, ChatInteractionState::Expired),
            (second_id, ChatInteractionState::Answered),
        ] {
            assert!(snapshot.items.iter().any(|item| matches!(
                item, ChatItem::Interaction(item) if item.id == id && item.state == state
            )));
        }
    }

    #[tokio::test]
    async fn the_ninth_question_reports_the_same_limit_in_either_arrival_order() {
        for connector_questions in [0, 4, 8] {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("workspace.sqlite3");
            let mut workspace = Workspace::open(&path).unwrap();
            let chat = workspace
                .create_chat(
                    None,
                    ticketd_core::NewChat {
                        title: None,
                        harness: "codex".into(),
                        execution_folder: folder.path().display().to_string(),
                        folder_managed: false,
                        links: Vec::new(),
                    },
                )
                .unwrap();
            drop(workspace);
            let fake = FakeAdapter::codex();
            let host = crate::ChatHost::new(
                crate::test_hooks::warm_opener(&path),
                vec![Arc::new(fake.clone())],
            )
            .unwrap();
            host.continue_after_limit(&chat.id).await.unwrap();
            timeout(Duration::from_secs(5), fake.wait_for_submissions(1))
                .await
                .unwrap();
            let proof = fake.opens()[0].secret.unwrap();
            let admission = host
                .admit_caller(
                    Some(proof),
                    &ticketd_core::app_channel::CallerClaims::default(),
                )
                .unwrap();
            assert!(
                fake.emit(EventKind::TurnStarted {
                    turn: NativeTurnId::new("turn-1"),
                    origin: None,
                })
                .await
            );
            let mut connector_waiters = Vec::new();
            for index in 0..8 {
                if index < connector_questions {
                    let host = host.clone();
                    let admission = admission.clone();
                    connector_waiters.push(tokio::spawn(async move {
                        host.ask_connector_approval(admission, approval()).await
                    }));
                } else {
                    assert!(fake.emit(question(index)).await);
                }
            }
            timeout(Duration::from_secs(5), async {
                while !host
                    .live()
                    .get(&chat.id)
                    .is_some_and(|live| live.interactions.len() == 8)
                {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
            .await
            .unwrap();

            let reason = "This Chat already has eight open questions.";
            if connector_questions == 8 {
                assert!(fake.emit(question(8)).await);
                timeout(Duration::from_secs(5), async {
                    while !fake.written().iter().any(|command| {
                        matches!(
                            command, Written::Respond(response)
                                if response.request == NativeRequestId::new("question-8")
                                    && response.answer == InteractionAnswer::Refuse(reason.into())
                        )
                    }) {
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                })
                .await
                .unwrap();
                // The harness can confirm its denial. There is no history card to resolve.
                assert!(
                    fake.emit(EventKind::InteractionResolved {
                        request: NativeRequestId::new("question-8"),
                        resolution: InteractionResolution::Answered,
                    })
                    .await
                );
            } else {
                let refused = timeout(
                    Duration::from_secs(5),
                    host.ask_connector_approval(admission, approval()),
                )
                .await
                .unwrap()
                .unwrap_err();
                assert!(matches!(refused, HostError::QuestionQueueFull));
                assert_eq!(refused.to_string(), reason);
            }
            assert_eq!(host.live()[&chat.id].interactions.len(), 8);
            assert!(host.quit().await.is_empty());
            for waiter in connector_waiters {
                assert!(waiter.await.unwrap().is_err());
            }
        }
    }
}
