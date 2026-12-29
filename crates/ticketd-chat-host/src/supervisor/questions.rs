use super::*;
use ticketd_core::connector_calls::ConnectorApproval;

pub(super) enum RequestSource {
    Harness {
        generation: RuntimeGeneration,
        request: NativeRequestId,
    },
    Part {
        admission: crate::CallerAdmission,
        reply: Reply<ApprovalDecision>,
    },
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

impl Supervisor {
    pub(super) async fn ask_connector_approval(
        &mut self,
        admission: crate::CallerAdmission,
        approval: ConnectorApproval,
        reply: Reply<ApprovalDecision>,
    ) {
        if self.unattended.is_some()
            || admission.identity().run_id.is_some()
            || admission.identity().chat_id != self.chat_id
            || admission.with_original_stops(|| ()).is_err()
            || self.interactions.len() >= 8
        {
            let _ = reply.send(Err(HostError::InteractionExpired));
            return;
        }
        let id = approval.interaction_id();
        if self.interactions.contains_key(&id) {
            let _ = reply.send(Err(HostError::InteractionExpired));
            return;
        }
        let prompt = format!(
            "{} wants to {} in {}",
            approval.asker, approval.action, approval.service
        );
        let reason = match serde_json::to_string(&approval) {
            Ok(payload) => payload,
            Err(error) => {
                let _ = reply.send(Err(HostError::Core(error.into())));
                return;
            }
        };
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
                        kind: ChatInteractionKind::ConnectorApproval,
                        native_request_id: None,
                        prompt,
                        reason: Some(reason),
                        tool_id: None,
                    }],
                )
            })
            .await;
        if let Err(error) = written {
            let _ = reply.send(Err(error));
            return;
        }
        self.interactions.insert(
            id,
            LiveRequest {
                from: RequestSource::Part { admission, reply },
                turn_id: None,
                owner: ChatOwner::Main,
                kind: InteractionKind::approval(
                    Some(&approval.action),
                    None,
                    "Connector change",
                    vec![ApprovalDecision::Allow, ApprovalDecision::Deny],
                ),
                answering: None,
            },
        );
        self.expire_stopped_questions();
    }

    async fn respond_to_part(&mut self, id: String, answer: InteractionAnswer, reply: Reply<()>) {
        let InteractionAnswer::Approval(
            decision @ (ApprovalDecision::Allow | ApprovalDecision::Deny),
        ) = answer
        else {
            let _ = reply.send(Err(HostError::InteractionExpired));
            return;
        };
        self.expire_stopped_questions();
        let Some(LiveRequest {
            from: RequestSource::Part { admission, .. },
            ..
        }) = self.interactions.get(&id)
        else {
            let _ = reply.send(Err(HostError::InteractionExpired));
            return;
        };
        let admission = admission.clone();
        let chat = self.chat_id.clone();
        let interaction_id = id.clone();
        let response = match decision {
            ApprovalDecision::Allow => "allow",
            _ => "deny",
        };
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
                let _ = waiting.send(Ok(decision));
            }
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
        self.expire_questions_where(|admission| admission.with_original_stops(|| ()).is_err());
    }

    pub(super) fn expire_part_questions(&mut self) {
        self.expire_questions_where(|_| true);
    }

    fn expire_questions_where(&mut self, should_expire: impl Fn(&crate::CallerAdmission) -> bool) {
        let mut expired = Vec::new();
        self.interactions.retain(|id, live| {
            if let RequestSource::Part { admission, .. } = &live.from
                && should_expire(admission)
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
