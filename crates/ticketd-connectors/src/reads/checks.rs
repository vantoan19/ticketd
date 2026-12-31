//! Person-initiated checks and diagnostic-only sampling for an admitted Agent.

use super::*;
use ticketd_core::plugins::{CheckFinding, CheckState};

pub struct ConnectionCheck<'a> {
    server: &'a Arc<dyn ReadServer>,
    broker: &'a ReadBroker,
    connector: &'a str,
    admission: Option<&'a ReadAdmission>,
}

impl ReadBroker {
    pub async fn check_connection(
        &self,
        connector: &str,
        approval: Option<&str>,
        admission: Option<&ReadAdmission>,
    ) -> Vec<CheckFinding> {
        let Some(server) = self.server(connector) else {
            return vec![CheckFinding {
                connector: connector.to_owned(),
                tool: None,
                state: CheckState::Fix,
                message: "Open Settings → Plugins and check that this connector is available."
                    .into(),
            }];
        };
        let check = ConnectionCheck {
            server: &server,
            broker: self,
            connector,
            admission,
        };
        if server.approval().as_deref() != approval {
            return vec![check.finding(
                None,
                CheckState::Fix,
                "The approved plugin changed. Review it in Settings → Plugins, then check again.",
            )];
        }
        match tokio::time::timeout(Duration::from_secs(75), server.check_connection(&check)).await {
            Ok(findings) => findings,
            Err(_) => vec![check.finding(None, CheckState::Fix,
                "The connection check timed out. Check that the service is reachable and try again.")],
        }
    }
}

impl ConnectionCheck<'_> {
    pub(super) fn is_agent(&self) -> bool {
        self.admission.is_some()
    }

    pub(super) fn permit(&self) -> ReadPermit {
        ReadPermit {
            admission: self.admission.cloned().unwrap_or_else(|| ReadAdmission {
                caller: ReadCaller {
                    chat_id: String::new(),
                    participant_id: None,
                    run_id: None,
                    agent_id: None,
                    turn_id: None,
                    advice_lead_chat_id: None,
                },
                while_current: Arc::new(|effect| {
                    effect();
                    true
                }),
                change_approval: None,
                unattended_refusal: None,
            }),
            shutdown: self.broker.shutdown.clone(),
            policy: None,
        }
    }

    pub(super) async fn tool_permit(&self, tool: &str) -> Result<ReadPermit, ReadError> {
        let mut permit = self.permit();
        permit.check()?;
        let Some(admission) = self.admission else {
            return Ok(permit);
        };
        let server = self.server.clone();
        let store = self.broker.open_workspace.clone();
        let caller = admission.caller.clone();
        let tool = tool.to_owned();
        permit.policy = Some(
            tokio::task::spawn_blocking(move || {
                let workspace = store().map_err(|_| ReadError::stopped())?;
                let (shape, key, generation) = workspace
                    .read(|workspace| {
                        let Some(shape) = server
                            .policy_tools(workspace)?
                            .into_iter()
                            .find(|entry| entry.tool == tool && entry.kind == ToolKind::Read)
                        else {
                            return Ok(Err(changed_tool()));
                        };
                        let Some(setting) = workspace.connector_tool_setting(&shape)? else {
                            return Ok(Err(changed_tool()));
                        };
                        if caller.run_id.is_none()
                            && !workspace.connector_read_allowed(
                                &setting.key,
                                &caller.chat_id,
                                None,
                            )?
                        {
                            return Ok(Err(blocked_tool()));
                        }
                        Ok(Ok((shape, setting.key, workspace.chat_change_cursor()?.0)))
                    })
                    .map_err(|_| ReadError::stopped())??;
                drop(workspace);
                Ok(ReadPolicy {
                    store,
                    server,
                    shape,
                    key,
                    approval: None,
                    generation,
                    for_comparison: false,
                })
            })
            .await
            .map_err(|_| ReadError::stopped())??,
        );
        permit.check()?;
        Ok(permit)
    }

    pub(super) fn finding(
        &self,
        tool: Option<&str>,
        state: CheckState,
        message: &str,
    ) -> CheckFinding {
        CheckFinding {
            connector: self.connector.to_owned(),
            tool: tool.map(str::to_owned),
            state,
            message: message.to_owned(),
        }
    }

    pub(super) fn failed(&self, tool: Option<&str>, error: &ReadError) -> CheckFinding {
        // Use only guidance defined in ticketd. Provider error text may carry keys
        // or arbitrary content and is never part of a diagnostic report.
        let message = match error.code {
            "disconnected" => {
                "Connect this service in Settings → Plugins, then run the check again."
            }
            "sign_in_again" | "connection_changed" => {
                "Reconnect this service in Settings → Plugins, then run the check again."
            }
            "stopped" | "dispatch_access_revoked" => {
                "The check stopped. Start it again from the current session."
            }
            "blocked" => "Review the connector's tool settings in Settings → Plugins.",
            "program_stopped" => {
                "Choose Try again in the plugin's settings, then run the check again."
            }
            _ => error.next,
        };
        self.finding(tool, CheckState::Fix, message)
    }

    pub(super) async fn check_tools(
        &self,
        tools: Vec<ReadTool>,
        server: &(impl ReadServer + ?Sized),
    ) -> Vec<CheckFinding> {
        let mut findings =
            vec![self.finding(None, CheckState::Passed, "The connector listed its tools.")];
        for tool in tools {
            if !empty_input(&tool.input) {
                continue;
            }
            let result = async {
                let permit = self.tool_permit(&tool.tool).await?;
                let call = server.prepare(&tool.tool, Input::new())?;
                if !call.input.is_empty() {
                    return Ok(false);
                }
                server.read(&call, &permit).await?;
                Ok(true)
            }
            .await;
            match result {
                Ok(true) => findings.push(self.finding(
                    Some(&tool.tool),
                    CheckState::Passed,
                    "Read completed.",
                )),
                Ok(false) => {}
                Err(error) => findings.push(self.failed(Some(&tool.tool), &error)),
            }
        }
        findings
    }
}

pub(super) fn empty_input(schema: &Value) -> bool {
    jsonschema::validator_for(schema)
        .is_ok_and(|validator| validator.is_valid(&Value::Object(Input::new())))
}
