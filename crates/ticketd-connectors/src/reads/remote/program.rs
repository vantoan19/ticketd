use std::{
    sync::{Arc, Mutex},
    time::Instant,
};

use rmcp::model::Tool;
use ticketd_core::{
    connector_setup::{
        ConnectorCredential, ConnectorCredentialError, ConnectorCredentials, ConnectorFailure,
        ProgramConnectorSignIn, ToolShape,
    },
    plugins::{Answer, Fault, Program, ReadFault, StartError},
};

use super::{
    Delivery, FirstEffect, PreparedChange, PreparedRead, ReadError, ReadPermit, ReadServer,
    RemoteRead, ResultOfRead, changed_tool, check_input, connection_changed, credential_error,
    unavailable, unexpected, verified_tool, watch_binding, withheld,
};
use crate::{
    FolderRemote,
    reads::{READ_DEADLINE, Reason},
};

pub(super) fn start_error(error: StartError) -> ReadError {
    let (code, why) = match error {
        StartError::Crashed => (
            "program_stopped",
            "The plugin program stopped repeatedly. Choose Try again to restart it.",
        ),
        StartError::NotApproved => (
            "connection_changed",
            "This plugin program revision is no longer approved.",
        ),
        StartError::MissingServer => (
            "program_unavailable",
            "This plugin has no program with this server name.",
        ),
        StartError::Timeout => (
            "program_unavailable",
            "The plugin program did not finish starting before the deadline.",
        ),
        StartError::NotStarted(_) => ("program_unavailable", "The plugin program could not start."),
        StartError::CommandNotFound(_) => (
            "program_unavailable",
            "ticketd can’t find the program this plugin runs.",
        ),
    };
    ReadError {
        code,
        why: why.into(),
        next: "Open Settings → Plugins to check this program or try again.",
    }
}

pub(super) fn sign_in_error(error: ticketd_core::Error) -> ReadError {
    match error {
        ticketd_core::Error::ConnectorSignIn(ConnectorFailure::ProgramKeyMissing) => {
            credential_error(ConnectorCredentialError::SignInAgain)
        }
        ticketd_core::Error::ConnectorSignIn(
            ConnectorFailure::KeychainLocked(why) | ConnectorFailure::KeychainUnavailable(why),
        ) => credential_error(ConnectorCredentialError::NotNow(why)),
        ticketd_core::Error::ConnectorSignIn(ConnectorFailure::Changed) => connection_changed(),
        _ => unavailable(),
    }
}

pub(super) fn read_fault(error: Fault) -> ReadError {
    let (code, why) = match error {
        Fault::NotSent(_) => (
            "program_not_sent",
            "The plugin program did not send the request.",
        ),
        Fault::NoAnswer => (
            "program_no_answer",
            "The plugin program did not return an answer.",
        ),
        Fault::Error { said, wait, .. } => {
            return service_read_fault(ReadFault::from_message(&said, wait));
        }
    };
    ReadError {
        code,
        why: why.into(),
        next: "Check the program and the signed-in account in Settings → Plugins.",
    }
}

pub(super) async fn folder_fault(
    adapter: &FolderRemote,
    binding: &Arc<ConnectorCredentials>,
    previous: Option<&Arc<ConnectorCredential>>,
    fault: ReadFault,
) -> ReadError {
    if fault == ReadFault::SignIn {
        let Some(approval) = adapter.approval_lease() else {
            return connection_changed();
        };
        let binding = binding.clone();
        let previous = previous.cloned();
        match tokio::task::spawn_blocking(move || {
            let result = binding.record_folder_sign_in_refusal(previous.as_deref());
            drop(approval);
            result
        })
        .await
        {
            Ok(Ok(true)) => {}
            Ok(Ok(false)) => return connection_changed(),
            Ok(Err(error)) => return credential_error(error),
            Err(_) => return unavailable(),
        }
    }
    service_read_fault(fault)
}

pub(super) fn service_read_fault(fault: ReadFault) -> ReadError {
    let (code, why, next) = match fault {
        ReadFault::SignIn => (
            "sign_in_again",
            "The plugin did not accept this sign-in.".into(),
            "Sign in again in Settings → Plugins.",
        ),
        ReadFault::NotFound => (
            "not_found",
            "The plugin could not find the requested item.".into(),
            "Check the item in the service.",
        ),
        ReadFault::Refused => (
            "service_refused",
            "The plugin refused access to the requested item.".into(),
            "Check access with the signed-in account.",
        ),
        ReadFault::Wait { seconds } => (
            "rate_limited",
            seconds.map_or_else(
                || "The plugin asked ticketd to wait.".into(),
                |seconds| Reason::wait("The plugin asked ticketd to wait.", seconds),
            ),
            "Try the read again later.",
        ),
        ReadFault::Other => (
            "service_refused",
            "The plugin could not complete the read.".into(),
            "Check the program and the signed-in account in Settings → Plugins.",
        ),
    };
    ReadError { code, why, next }
}

impl RemoteRead {
    pub(super) async fn program_sign_in(
        &self,
        adapter: &FolderRemote,
        binding: &ConnectorCredentials,
    ) -> Result<ProgramConnectorSignIn, ReadError> {
        let (plugin, server) = adapter.approved_program();
        let (plugin, server) = (plugin.clone(), server.clone());
        let store = self.workspace.clone();
        let sign_in = tokio::task::spawn_blocking(move || {
            let workspace = store().map_err(|_| unavailable())?;
            workspace
                .program_connector_sign_in(&plugin, &server)
                .map_err(sign_in_error)
        })
        .await
        .map_err(|_| unavailable())??;
        if sign_in.revision() != binding.revision() {
            return Err(connection_changed());
        }
        Ok(sign_in)
    }

    async fn pinned_program(
        &self,
        adapter: &FolderRemote,
        binding: &ConnectorCredentials,
        permit: &ReadPermit,
    ) -> Result<Program, ReadError> {
        let sign_in = self.program_sign_in(adapter, binding).await?;
        permit.check()?;
        let program = adapter.open_program(&sign_in).await.map_err(start_error)?;
        binding.check_current().map_err(credential_error)?;
        permit.check()?;
        Ok(program)
    }

    pub(super) async fn read_program(
        &self,
        adapter: &FolderRemote,
        binding: &Arc<ConnectorCredentials>,
        permit: &ReadPermit,
        call: Option<&PreparedRead>,
    ) -> Result<ResultOfRead, ReadError> {
        let program = tokio::select! {
            biased;
            error = watch_binding(binding, permit) => return Err(error),
            started = self.pinned_program(adapter, binding, permit) => started?,
        };
        let offered = if call.is_none() {
            self.searchable_tools()
        } else {
            self.reviewed_reads()
        };
        let tools = self.live(offered, binding, &program.tools());
        let Some(call) = call else {
            return Ok(ResultOfRead::Tools(
                tools
                    .into_iter()
                    .map(|(tool, shape)| self.adapter.discovered_tool(tool, &shape))
                    .collect(),
            ));
        };
        let shape = tools
            .into_iter()
            .find(|(tool, _)| tool.tool == call.tool)
            .ok_or_else(changed_tool)?
            .1;
        check_input(shape.input.clone(), call.input.clone()).await?;
        let authorization = permit.clone();
        let credentials = binding.clone();
        let guarded_adapter = self.adapter.clone();
        let fail = Arc::new(Mutex::new(None));
        let failure = Arc::clone(&fail);
        let response = tokio::select! {
            biased;
            error = watch_binding(binding, permit) => return Err(error),
            response = program.call_guarded(
                self.adapter.wire_tool(&call.tool).to_owned(),
                call.input.clone(),
                Instant::now() + READ_DEADLINE,
                move |live, send| {
                    let result = check_shape(guarded_adapter.as_ref(), live, &shape).and_then(|()| {
                        authorization.while_connected(&credentials, || {
                            send();
                        })
                    });
                    store_error(&failure, result)
                },
            ) => response,
        };
        let current = binding.clone();
        tokio::task::spawn_blocking(move || current.check_current())
            .await
            .map_err(|_| unavailable())?
            .map_err(credential_error)?;
        permit.check()?;
        let answer = match response {
            Ok(answer) => answer,
            Err(Fault::Error { said, wait, .. }) => {
                return Err(folder_fault(
                    adapter,
                    binding,
                    None,
                    ReadFault::from_message(&said, wait),
                )
                .await);
            }
            Err(error) => return Err(take_error(&fail).unwrap_or_else(|| read_fault(error))),
        };
        match answer {
            Answer::Withheld { .. } => Err(withheld()),
            Answer::Result(answer) if answer.is_error == Some(true) => {
                Err(folder_fault(adapter, binding, None, ReadFault::from_result(&answer)).await)
            }
            Answer::Result(answer) => {
                let result = serde_json::to_value(answer).map_err(|_| unexpected())?;
                let answer = self.project_read_result(permit, call, result)?;
                Ok(ResultOfRead::Answer(answer))
            }
        }
    }

    pub(super) async fn write_program(
        &self,
        adapter: &FolderRemote,
        tool: &str,
        call: PreparedChange,
        permit: ReadPermit,
        binding: Arc<ConnectorCredentials>,
        effect: FirstEffect,
    ) -> Delivery {
        let program = match self.pinned_program(adapter, &binding, &permit).await {
            Ok(program) => program,
            Err(error) => return Delivery::Unsent(error),
        };
        let Some((_, shape)) = self
            .live(self.change_tools(), &binding, &program.tools())
            .into_iter()
            .find(|(entry, _)| entry.tool == tool)
        else {
            return Delivery::Unsent(changed_tool());
        };
        if let Err(error) = check_input(shape.input.clone(), call.input.clone()).await {
            return Delivery::Unsent(error);
        }
        let guarded_adapter = self.adapter.clone();
        let fail = Arc::new(Mutex::new(None));
        let failure = Arc::clone(&fail);
        let mut effect = effect;
        let response = program
            .call_guarded(
                self.adapter.wire_tool(tool).to_owned(),
                call.input.clone(),
                Instant::now() + READ_DEADLINE,
                move |live, send| {
                    let result =
                        check_shape(guarded_adapter.as_ref(), live, &shape).and_then(|()| {
                            effect(&mut || {
                                send();
                            })
                        });
                    store_error(&failure, result)
                },
            )
            .await;
        match response {
            Err(error @ Fault::NotSent(_)) => {
                Delivery::Unsent(take_error(&fail).unwrap_or_else(|| read_fault(error)))
            }
            Ok(Answer::Withheld {
                succeeded: true,
                reason,
            }) => Delivery::Withheld(reason.into()),
            Ok(Answer::Result(answer)) if answer.is_error != Some(true) => {
                match serde_json::to_value(answer)
                    .ok()
                    .and_then(|value| self.adapter.project_change(&call, &[], value).ok())
                {
                    Some(answer) => Delivery::Confirmed(answer),
                    None => Delivery::Unconfirmed,
                }
            }
            Err(Fault::Error { said, wait, .. }) => uncertain_fault(
                folder_fault(
                    adapter,
                    &binding,
                    None,
                    ReadFault::from_message(&said, wait),
                )
                .await,
            ),
            Ok(Answer::Result(answer)) => uncertain_fault(
                folder_fault(adapter, &binding, None, ReadFault::from_result(&answer)).await,
            ),
            Err(Fault::NoAnswer)
            | Ok(Answer::Withheld {
                succeeded: false, ..
            }) => Delivery::Unconfirmed,
        }
    }
}

fn uncertain_fault(error: ReadError) -> Delivery {
    if matches!(error.code, "sign_in_again" | "rate_limited") {
        Delivery::UnconfirmedWithGuidance(error)
    } else {
        Delivery::Unconfirmed
    }
}

pub(super) fn check_shape(
    adapter: &dyn super::RemoteConnector,
    live: &Tool,
    shape: &ToolShape,
) -> Result<(), ReadError> {
    if !verified_tool(
        adapter,
        shape.name.as_str(),
        shape,
        std::slice::from_ref(live),
    ) || adapter
        .classify_live(live)
        .is_some_and(|kind| kind != shape.kind)
    {
        return Err(changed_tool());
    }
    Ok(())
}

fn store_error(
    fail: &Mutex<Option<ReadError>>,
    result: Result<(), ReadError>,
) -> Result<(), String> {
    result.map_err(|error| {
        let why = error.to_string();
        *fail.lock().unwrap_or_else(|error| error.into_inner()) = Some(error);
        why
    })
}

fn take_error(fail: &Mutex<Option<ReadError>>) -> Option<ReadError> {
    fail.lock()
        .unwrap_or_else(|error| error.into_inner())
        .take()
}
