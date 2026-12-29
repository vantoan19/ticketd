use std::{
    sync::{Arc, Mutex},
    time::Instant,
};

use rmcp::model::Tool;
use ticketd_core::{
    connector_setup::{ConnectorCredentials, ToolShape},
    plugins::{Answer, Fault, Program, StartError},
};

use super::{
    Delivery, FirstEffect, PreparedChange, PreparedRead, ReadError, ReadPermit, ReadServer,
    RemoteRead, ResultOfRead, changed_tool, check_input, connection_changed, credential_error,
    unavailable, unexpected, verified_tool, watch_binding, withheld,
};
use crate::{FolderRemote, reads::READ_DEADLINE};

pub(super) fn start_error(error: StartError) -> ReadError {
    ReadError {
        code: match error {
            StartError::Crashed => "program_stopped",
            StartError::NotApproved => "connection_changed",
            _ => "program_unavailable",
        },
        why: error.to_string().into(),
        next: "Open Settings → Plugins to check this program or try again.",
    }
}

fn read_fault(error: Fault) -> ReadError {
    ReadError {
        code: match error {
            Fault::NotSent(_) => "program_not_sent",
            Fault::NoAnswer => "program_no_answer",
            Fault::Error { .. } => "service_refused",
        },
        why: error.to_string().into(),
        next: "Check the program and the signed-in account in Settings → Plugins.",
    }
}

impl RemoteRead {
    async fn pinned_program(
        &self,
        adapter: &FolderRemote,
        binding: &ConnectorCredentials,
        permit: &ReadPermit,
    ) -> Result<Program, ReadError> {
        let (plugin, server) = adapter.approved_program();
        let (plugin, server) = (plugin.clone(), server.clone());
        let store = self.workspace.clone();
        let sign_in = tokio::task::spawn_blocking(move || {
            let workspace = store().map_err(|_| unavailable())?;
            workspace
                .read(|workspace| workspace.program_connector_sign_in(&plugin, &server))
                .map_err(|_| connection_changed())
        })
        .await
        .map_err(|_| unavailable())??;
        if sign_in.revision() != binding.revision() {
            return Err(connection_changed());
        }
        permit.check()?;
        let program = adapter
            .open_program(sign_in.given())
            .await
            .map_err(start_error)?;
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
            self.tools()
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
        let adapter = self.adapter.clone();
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
                    let result = check_shape(adapter.as_ref(), live, &shape).and_then(|()| {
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
        let answer =
            response.map_err(|error| take_error(&fail).unwrap_or_else(|| read_fault(error)))?;
        match answer {
            Answer::Withheld { .. } => Err(withheld()),
            Answer::Result(answer) if answer.is_error == Some(true) => {
                let result = serde_json::to_value(answer).map_err(|_| unexpected())?;
                Err(self.adapter.read_error(&result).unwrap_or_else(unexpected))
            }
            Answer::Result(answer) => {
                let result = serde_json::to_value(answer).map_err(|_| unexpected())?;
                let answer = self.adapter.project_read(call, result)?;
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
        let adapter = self.adapter.clone();
        let fail = Arc::new(Mutex::new(None));
        let failure = Arc::clone(&fail);
        let mut effect = effect;
        let response = program
            .call_guarded(
                self.adapter.wire_tool(tool).to_owned(),
                call.input.clone(),
                Instant::now() + READ_DEADLINE,
                move |live, send| {
                    let result = check_shape(adapter.as_ref(), live, &shape).and_then(|()| {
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
                succeeded: true, ..
            }) => Delivery::Confirmed(None),
            Ok(Answer::Result(answer)) if answer.is_error != Some(true) => {
                match serde_json::to_value(answer)
                    .ok()
                    .and_then(|value| self.adapter.project_change(&call, value).ok())
                {
                    Some(answer) => Delivery::Confirmed(Some(answer)),
                    None => Delivery::Unconfirmed,
                }
            }
            _ => Delivery::Unconfirmed,
        }
    }
}

pub(super) fn check_shape(
    adapter: &dyn super::RemoteConnector,
    live: &Tool,
    shape: &ToolShape,
) -> Result<(), ReadError> {
    if !verified_tool(shape.name.as_str(), shape, std::slice::from_ref(live))
        || adapter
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
