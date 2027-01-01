use ticketd_core::{
    Error, Workspace,
    connector_calls::{
        ConnectorApproval, ConnectorToolKey, ConnectorToolSetting, ReviewedConnectorTool,
        ToolChoice,
    },
    connector_setup::{ConnectorFailure, PluginConnectorId, ToolKind},
};

use super::*;

pub(super) fn approval_tool_label(setting: &ConnectorToolSetting) -> Option<String> {
    // Built-in tool descriptions come from ticketd's inventory. A folder
    // connector can supply arbitrary descriptions, so show its tool ID instead.
    PluginConnectorId::from_hosted_name(setting.key.connector.as_str())
        .map(|_| setting.description.clone())
}

impl changes::Changes {
    fn reviewed_inventory(
        &self,
        workspace: &Workspace,
        connector: &str,
        server: Option<&dyn ReadServer>,
    ) -> Result<Vec<ReviewedConnectorTool>, ticketd_core::Error> {
        let mut inventory = match server {
            Some(server) => server.policy_tools(workspace)?,
            None => Vec::new(),
        };
        inventory.extend(self.reviewed_tools(workspace, connector)?);
        Ok(inventory)
    }

    /// Directory and Automation listings can omit one unreadable inventory.
    /// Dispatch still needs a current, valid binding for every call.
    pub(super) fn listed_inventory(
        &self,
        workspace: &Workspace,
        connector: &str,
        server: Option<&dyn ReadServer>,
    ) -> Result<Vec<ReviewedConnectorTool>, Error> {
        match self.reviewed_inventory(workspace, connector, server) {
            Err(Error::ConnectorSignIn(ConnectorFailure::Damaged)) => Ok(Vec::new()),
            result => result,
        }
    }
}

impl ReadBroker {
    /// Remote sign-in and refresh commit reviews together with the inventory.
    /// An observer can only use the review that matches its binding snapshot.
    fn saved_reviews(
        &self,
        workspace: &Workspace,
        connector: &str,
        server: Option<&dyn ReadServer>,
    ) -> Result<Vec<(ConnectorToolSetting, ReviewedConnectorTool)>, ticketd_core::Error> {
        workspace.read(|workspace| {
            let inventory = self
                .changes
                .listed_inventory(workspace, connector, server)?;
            let mut reviews = Vec::new();
            for shape in inventory {
                if let Some(setting) = workspace.connector_tool_setting(&shape)? {
                    reviews.push((setting, shape));
                }
            }
            Ok(reviews)
        })
    }

    pub(super) fn automation_tool_settings(
        &self,
        workspace: &Workspace,
        connector: &str,
    ) -> Result<Vec<ConnectorToolSetting>, ticketd_core::Error> {
        let server = self.server(connector);
        Ok(self
            .saved_reviews(workspace, connector, server.as_deref())?
            .into_iter()
            .filter(|(setting, _)| {
                server
                    .as_ref()
                    .is_none_or(|server| server.allows_automation_setting(&setting.key.tool))
            })
            .map(|(setting, _)| setting)
            .collect())
    }

    fn resolve_reviews(
        &self,
        workspace: &mut Workspace,
        connector: &str,
    ) -> Result<Vec<(ConnectorToolSetting, ReviewedConnectorTool)>, ticketd_core::Error> {
        let server = self.server(connector);
        if server
            .as_ref()
            .is_some_and(|server| server.uses_saved_review())
        {
            return self.saved_reviews(workspace, connector, server.as_deref());
        }
        if server.is_none() && connector != ticketd_core::connector_calls::DEVELOPMENT_CONNECTOR {
            return Ok(Vec::new());
        }
        // Development and injected adapters have no persisted sign-in.
        let inventory = self
            .changes
            .reviewed_inventory(workspace, connector, server.as_deref())?;
        let settings = workspace.review_connector_tools(connector, &inventory)?;
        Ok(settings.into_iter().zip(inventory).collect())
    }

    pub fn tool_settings(
        &self,
        connector: &str,
    ) -> Result<Vec<ConnectorToolSetting>, ticketd_core::Error> {
        let mut workspace = (self.open_workspace)()?;
        self.listed_settings(&mut workspace, connector)
    }

    /// The saved settings, each marked when the service changed its tool.
    fn listed_settings(
        &self,
        workspace: &mut Workspace,
        connector: &str,
    ) -> Result<Vec<ConnectorToolSetting>, ticketd_core::Error> {
        let mut settings: Vec<_> = self
            .resolve_reviews(workspace, connector)?
            .into_iter()
            .map(|(setting, _)| setting)
            .collect();
        if let Some(server) = self.server(connector) {
            let changed = server.changed_by_service(workspace);
            for setting in &mut settings {
                setting.service_changed = changed.contains(&setting.key.tool);
            }
        }
        Ok(settings)
    }

    pub fn choose_tools(
        &self,
        connector: &str,
        kind: ToolKind,
        tool: Option<ConnectorToolKey>,
        choice: ToolChoice,
    ) -> Result<Vec<ConnectorToolSetting>, ticketd_core::Error> {
        let mut workspace = (self.open_workspace)()?;
        let reviews = self.resolve_reviews(&mut workspace, connector)?;
        let keys: Vec<_> = reviews
            .into_iter()
            .map(|(setting, _)| setting.key)
            .filter(|key| key.kind == kind && tool.as_ref().is_none_or(|tool| key == tool))
            .collect();
        if tool.is_some() && keys.is_empty() {
            return Err(ticketd_core::Error::Chat(
                "This tool changed. Reopen its settings and choose again.".into(),
            ));
        }
        workspace.choose_connector_tools(&keys, tool.is_some(), choice)?;
        self.listed_settings(&mut workspace, connector)
    }

    pub(super) fn review_selection(
        &self,
        workspace: &mut Workspace,
        connector: &str,
        tool: &str,
    ) -> Result<Option<(ConnectorToolSetting, ReviewedConnectorTool)>, ticketd_core::Error> {
        Ok(self
            .resolve_reviews(workspace, connector)?
            .into_iter()
            .find(|(setting, _)| setting.key.tool == tool))
    }

    pub(super) async fn decide(
        &self,
        admission: &ReadAdmission,
        approval: &ConnectorApproval,
        retirement: Option<watch::Receiver<()>>,
    ) -> Result<Option<bool>, ReadError> {
        let Some(capability) = admission.change_approval.as_ref() else {
            return Ok(None);
        };
        if admission.caller.run_id.is_some() {
            return Ok(None);
        }
        let mut quitting = self.shutdown.subscribe();
        tokio::select! {
            biased;
            _ = quitting.wait_for(|ended| *ended) => Ok(None),
            _ = async {
                match retirement {
                    Some(mut lifetime) => {
                        let _ = lifetime.changed().await;
                    }
                    None => std::future::pending().await,
                }
            } => Ok(None),
            answer = (capability.ask)(approval.clone()) => answer,
        }
    }
}

#[derive(Clone)]
pub(super) struct ReadPolicy {
    pub(super) store: Arc<OpenWorkspace>,
    pub(super) server: Arc<dyn ReadServer>,
    pub(super) shape: ReviewedConnectorTool,
    pub(super) key: ConnectorToolKey,
    pub(super) approval: Option<ConnectorApproval>,
    pub(super) generation: String,
    pub(super) for_comparison: bool,
}

impl ReadPolicy {
    pub(super) fn check(&self, caller: &ReadCaller) -> Result<WorkspaceGuard, ReadError> {
        let workspace = (self.store)().map_err(|_| ReadError::stopped())?;
        workspace
            .read(|workspace| {
                if workspace.chat_change_cursor()?.0 != self.generation {
                    return Ok(Err(ReadError::stopped()));
                }
                if !self.server.policy_tools(workspace)?.contains(&self.shape) {
                    return Ok(Err(changed_tool()));
                }
                if caller.run_id.is_some() {
                    if !super::automation_allowed(caller, workspace, &self.key)? {
                        return Ok(Err(automation_blocked()));
                    }
                } else if !workspace.connector_read_allowed(
                    &self.key,
                    &caller.chat_id,
                    self.approval.as_ref(),
                )? {
                    return Ok(Err(blocked_tool()));
                }
                Ok(Ok(()))
            })
            .map_err(|_| ReadError::stopped())??;
        Ok(workspace)
    }
}

pub(super) fn blocked_tool() -> ReadError {
    ReadError {
        code: "blocked",
        why: "This call is blocked by the connector’s tool settings.".into(),
        next: "The person can review the tool in Settings → Plugins.",
    }
}

pub(super) fn automation_blocked() -> ReadError {
    ReadError {
        code: "blocked",
        why: super::Reason::fixed(ticketd_core::connector_calls::AUTOMATION_TOOL_BLOCKED),
        next: "Review the agent’s connector choices in Automations.",
    }
}

pub(crate) fn changed_tool() -> ReadError {
    ReadError {
        code: "blocked",
        why: "This tool is new or its reviewed shape changed.".into(),
        next: "The person can review the tool in Settings → Plugins.",
    }
}

/// A reviewed tool the service has changed since the person connected.
pub(crate) fn service_changed_tool() -> ReadError {
    ReadError {
        code: "blocked",
        why: "The service changed this tool since the person connected.".into(),
        next: "The person can connect again in Settings → Plugins.",
    }
}

impl ReadError {
    pub const APPROVAL_NOT_SAVED: Self = Self {
        code: "approval_not_saved",
        why: super::Reason::fixed("Could not save the approval prompt in the Workspace."),
        next: "Check the Workspace before asking again.",
    };

    pub const APPROVAL_UNAVAILABLE: Self = Self {
        code: "approval_unavailable",
        why: super::Reason::fixed("The Chat could not request approval."),
        next: "Resume the Chat in ticketd before asking again.",
    };
}

pub(super) fn unanswered(decision: Result<Option<bool>, ReadError>) -> ReadError {
    match decision {
        Err(refused) => refused,
        Ok(Some(false)) => ReadError {
            code: "declined",
            why: "The person declined this connector call.".into(),
            next: "Continue without making the call.",
        },
        _ => ReadError {
            code: "approval_closed",
            why: "The connector call did not receive approval.".into(),
            next: "Check the Chat before asking again.",
        },
    }
}
