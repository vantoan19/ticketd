use std::time::Instant;

use ticketd_core::{
    connector_setup::{ConnectorCredential, ProgramConnectorSignIn},
    plugins::{Answer, CheckFinding, CheckState, Purpose},
};

use super::*;
use crate::reads::{ConnectionCheck, checks::empty_input};

const SAMPLE_TIMEOUT: Duration = Duration::from_secs(10);

impl RemoteRead {
    pub(super) async fn check_connector(&self, check: &ConnectionCheck<'_>) -> Vec<CheckFinding> {
        let result = async {
            check.permit().check()?;
            let binding = self.credentials().await?;
            if let Some(folder) = self.adapter.program() {
                self.check_program(folder, &binding, check).await
            } else {
                self.check_remote(&binding, check).await
            }
        }
        .await;
        result.unwrap_or_else(|error| vec![check.failed(None, &error)])
    }

    fn check_listing(
        &self,
        check: &ConnectionCheck<'_>,
        binding: &ConnectorCredentials,
        inventory: &[Tool],
    ) -> Vec<CheckFinding> {
        self.note_listing(binding, inventory);
        if let Some(folder) = self.adapter.folder()
            && folder.check_inventory(inventory).is_err()
        {
            return vec![check.finding(None, CheckState::Fix,
                "Match every declared tool and its comparison read to the server's live inventory. Check the input fields of any comparison read.")];
        }
        let has_added_tools = self.adapter.folder().is_some()
            && inventory.iter().any(|tool| {
                !binding
                    .tools()
                    .iter()
                    .any(|saved| tool.name == saved.name.as_str())
            });
        let checked = binding.tools();
        if let Some(change) = self.change_tools().into_iter().find(|tool| {
            let name = &tool.tool;
            let wire = self.adapter.wire_tool(name);
            self.adapter.required_comparison_read(name).is_some()
                && checked.iter().any(|shape| {
                    shape.name == wire
                        && shape.kind == self.adapter.kind(name)
                        && self.adapter.supports(name, &shape.input)
                })
                && !comparison_read_available(self.adapter.as_ref(), name, checked, |read| {
                    self.current_shape(read, inventory)
                })
        }) {
            return vec![check.finding(
                Some(&change.tool),
                CheckState::Fix,
                "The required comparison read is unavailable. Review the server's tool list and reconnect in Settings → Plugins.",
            )];
        }
        if has_added_tools
            || checked
                .iter()
                .any(|shape| !self.current_shape(shape, inventory))
        {
            return vec![check.finding(None, CheckState::Fix,
                "The live tools changed. Review the server's tool list and reconnect in Settings → Plugins.")];
        }
        if let Some(message) = self.adapter.no_public_tools_message()
            && self.live(self.tools(), binding, inventory).is_empty()
            && self
                .live(self.change_tools(), binding, inventory)
                .is_empty()
        {
            return vec![check.finding(None, CheckState::Fix, message)];
        }
        vec![check.finding(
            None,
            CheckState::Passed,
            "Listed the live tools and checked their reviewed shapes.",
        )]
    }

    fn samples(
        &self,
        binding: &ConnectorCredentials,
        inventory: &[Tool],
    ) -> Vec<(ReadTool, ToolShape)> {
        self.live(self.tools(), binding, inventory)
            .into_iter()
            .filter(|(tool, shape)| {
                let wire = self.adapter.wire_tool(&tool.tool);
                !wire.starts_with('_')
                    && self.adapter.session_probe() != Some(wire)
                    && empty_input(&shape.input)
                    && self
                        .adapter
                        .prepare_read(&tool.tool, Input::new())
                        .is_ok_and(|call| call.input.is_empty())
            })
            .collect()
    }

    async fn check_program(
        &self,
        folder: &crate::FolderRemote,
        binding: &Arc<ConnectorCredentials>,
        check: &ConnectionCheck<'_>,
    ) -> Result<Vec<CheckFinding>, ReadError> {
        let (_, entry) = folder.approved_program();
        let sign_in = self.program_sign_in(folder, binding).await?;
        let permit = check.permit();
        permit.check()?;
        let trial = folder
            .check_trial(Purpose::Tools, &sign_in)
            .await
            .map_err(program::start_error)?;
        let program = trial.program();
        let inventory = program.tools();
        binding.check_current().map_err(credential_error)?;
        permit.check()?;
        let mut findings = self.check_listing(check, binding, &inventory);
        if findings.iter().any(|item| item.state == CheckState::Fix) {
            return Ok(findings);
        }
        let samples = self.samples(binding, &inventory);
        if samples.is_empty() {
            findings.push(check.finding(
                None,
                CheckState::Passed,
                "No connector read accepts empty arguments.",
            ));
        }
        for (tool, shape) in samples {
            let name = self.adapter.wire_tool(&tool.tool).to_owned();
            let result = async {
                let permit = check.tool_permit(&tool.tool).await?;
                let current = binding.clone();
                let adapter = self.adapter.clone();
                let answer = program
                    .call_guarded(
                        name,
                        Input::new(),
                        Instant::now() + SAMPLE_TIMEOUT,
                        move |live, send| {
                            permit
                                .while_current(|| {
                                    program::check_shape(adapter.as_ref(), live, &shape)?;
                                    current.check_current().map_err(credential_error)?;
                                    send();
                                    Ok(())
                                })
                                .and_then(|result| result)
                                .map_err(|error| error.to_string())
                        },
                    )
                    .await;
                binding.check_current().map_err(credential_error)?;
                check.permit().check()?;
                match answer {
                    Ok(Answer::Result(reply)) if reply.is_error != Some(true) => Ok(()),
                    Ok(Answer::Withheld { .. }) => Err(withheld()),
                    Ok(Answer::Result(reply)) => Err(program::service_read_fault(
                        ticketd_core::plugins::ReadFault::from_result(&reply),
                    )),
                    Err(error) => Err(program::read_fault(error)),
                }
            }
            .await;
            findings.push(sample_finding(check, &tool.tool, result));
        }
        drop(trial);
        if entry.tickets.is_some() {
            self.check_tickets(folder, binding, check, &sign_in, &mut findings)
                .await;
        }
        Ok(findings)
    }

    async fn check_tickets(
        &self,
        folder: &crate::FolderRemote,
        binding: &Arc<ConnectorCredentials>,
        check: &ConnectionCheck<'_>,
        sign_in: &ProgramConnectorSignIn,
        findings: &mut Vec<CheckFinding>,
    ) {
        if check.is_agent() {
            findings.push(check.finding(
                None,
                CheckState::Skipped,
                "Run this check yourself to sample the ticket source's reads.",
            ));
            return;
        }
        let permit = check.permit();
        let result = async {
            permit.check()?;
            binding.check_current().map_err(credential_error)?;
            let trial = folder
                .check_trial(Purpose::Tickets, sign_in)
                .await
                .map_err(program::start_error)?;
            let current = binding.clone();
            let owner = self.adapter.id().as_str().to_owned();
            Ok(
                ticketd_core::plugins::check_ticket_reads(trial.program(), &owner, move |send| {
                    permit
                        .while_current(|| {
                            current.check_current().map_err(credential_error)?;
                            send();
                            Ok(())
                        })
                        .and_then(|result| result)
                        .map_err(|error| error.to_string())
                })
                .await,
            )
        }
        .await;
        match result {
            Ok(results) => findings.extend(results),
            Err(error) => findings.push(check.failed(None, &error)),
        }
    }

    async fn check_remote(
        &self,
        binding: &Arc<ConnectorCredentials>,
        check: &ConnectionCheck<'_>,
    ) -> Result<Vec<CheckFinding>, ReadError> {
        let current = binding.clone();
        let secret: ConnectorCredential =
            tokio::task::spawn_blocking(move || current.read_for_check())
                .await
                .map_err(|_| unavailable())?
                .map_err(credential_error)?;
        let permit = check.permit();
        let (line, inventory) = open_line(self.adapter.clone(), binding.clone(), &secret, &permit)
            .await
            .map_err(Fault::guidance)?;
        let mut findings = self.check_listing(check, binding, &inventory);
        if findings.iter().any(|item| item.state == CheckState::Fix) {
            return Ok(findings);
        }
        let samples = self.samples(binding, &inventory);
        if samples.is_empty() {
            findings.push(check.finding(
                None,
                CheckState::Passed,
                "No connector read accepts empty arguments.",
            ));
        }
        for (tool, shape) in samples {
            let result = async {
                let permit = check.tool_permit(&tool.tool).await?;
                let agent_line;
                let transport = if check.is_agent() {
                    let (line, inventory) =
                        open_line(self.adapter.clone(), binding.clone(), &secret, &permit)
                            .await
                            .map_err(Fault::guidance)?;
                    let live = inventory
                        .iter()
                        .find(|actual| actual.name == shape.name.as_str())
                        .ok_or_else(changed_tool)?;
                    program::check_shape(self.adapter.as_ref(), live, &shape)?;
                    agent_line = line;
                    &agent_line
                } else {
                    &line
                };
                // Provider-private probes are not sampled. If a provider requires
                // one before a public read, diagnostics must not bypass that check.
                if self.adapter.session_probe().is_some() {
                    return Ok(false);
                }
                let call = tokio::time::timeout(
                    SAMPLE_TIMEOUT,
                    complete_call(
                        transport,
                        &shape.name,
                        Input::new(),
                        RequestAuthority::read(&permit),
                    ),
                )
                .await
                .map_err(|_| ReadError {
                    code: "timeout",
                    why: format!(
                        "The service did not answer the sample read within {} seconds.",
                        SAMPLE_TIMEOUT.as_secs()
                    )
                    .into(),
                    next: "Check the service and run the plugin check again.",
                })?
                .map_err(Fault::guidance)?;
                binding.check_current().map_err(credential_error)?;
                permit.check()?;
                if transport.service().0.load(Ordering::Acquire) {
                    return Err(changed_tool());
                }
                if !safe_value(&call.1, &secret, None) || !self.adapter.safe_projection(&call.1) {
                    return Err(withheld());
                }
                if call.0 {
                    return Err(unexpected());
                }
                Ok(true)
            }
            .await;
            match result {
                Ok(true) => findings.push(sample_finding(check, &tool.tool, Ok(()))),
                Ok(false) => findings.push(check.finding(
                    Some(&tool.tool),
                    CheckState::Skipped,
                    "The provider requires a separate account check for this read.",
                )),
                Err(error) => findings.push(sample_finding(check, &tool.tool, Err(error))),
            }
        }
        Ok(findings)
    }
}

fn sample_finding(
    check: &ConnectionCheck<'_>,
    tool: &str,
    result: Result<(), ReadError>,
) -> CheckFinding {
    match result {
        Ok(()) => check.finding(Some(tool), CheckState::Passed, "Read completed."),
        Err(error) => check.failed(Some(tool), &error),
    }
}
