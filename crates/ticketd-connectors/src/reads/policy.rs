use ticketd_core::{
    Workspace,
    connector_calls::{
        ConnectorApproval, ConnectorToolKey, ConnectorToolSetting, ReviewedConnectorTool,
        ToolChoice,
    },
    connector_setup::ToolKind,
};

use super::*;

pub(super) fn approval_tool_label(setting: &ConnectorToolSetting) -> Option<String> {
    // Built-in tool descriptions come from ticketd's inventory. A folder
    // connector can supply arbitrary descriptions, so show its tool ID instead.
    match setting.key.connector.as_str() {
        "notion" | "linear" | "atlassian" => Some(setting.description.clone()),
        _ => None,
    }
}

impl ReadBroker {
    pub(super) fn reviewed_inventory(
        &self,
        workspace: &Workspace,
        connector: &str,
    ) -> Vec<ReviewedConnectorTool> {
        let mut inventory = self
            .server(connector)
            .map(|server| server.policy_tools(workspace))
            .unwrap_or_default();
        inventory.extend(self.changes.reviewed_tools(workspace, connector));
        inventory
    }

    pub fn tool_settings(
        &self,
        connector: &str,
    ) -> Result<Vec<ConnectorToolSetting>, ticketd_core::Error> {
        let mut workspace = (self.open_workspace)()?;
        let inventory = self.reviewed_inventory(&workspace, connector);
        workspace.review_connector_tools(connector, &inventory)
    }

    pub fn choose_tools(
        &self,
        connector: &str,
        kind: ToolKind,
        tool: Option<ConnectorToolKey>,
        choice: ToolChoice,
    ) -> Result<Vec<ConnectorToolSetting>, ticketd_core::Error> {
        let mut workspace = (self.open_workspace)()?;
        let inventory = self.reviewed_inventory(&workspace, connector);
        let settings = workspace.review_connector_tools(connector, &inventory)?;
        let keys: Vec<_> = settings
            .into_iter()
            .filter(|setting| {
                setting.key.kind == kind && tool.as_ref().is_none_or(|tool| &setting.key == tool)
            })
            .map(|setting| setting.key)
            .collect();
        if tool.is_some() && keys.is_empty() {
            return Err(ticketd_core::Error::Chat(
                "This tool changed. Reopen its settings and choose again.".into(),
            ));
        }
        workspace.choose_connector_tools(&keys, tool.is_some(), choice)?;
        workspace.review_connector_tools(connector, &inventory)
    }

    pub(super) fn review_selection(
        &self,
        workspace: &mut Workspace,
        connector: &str,
        tool: &str,
    ) -> Result<Option<(ConnectorToolSetting, ReviewedConnectorTool)>, ticketd_core::Error> {
        let inventory = self.reviewed_inventory(workspace, connector);
        let settings = workspace.review_connector_tools(connector, &inventory)?;
        let setting = settings
            .into_iter()
            .find(|setting| setting.key.tool == tool);
        let shape = inventory.into_iter().find(|entry| entry.tool == tool);
        Ok(setting.zip(shape))
    }

    pub(super) async fn decide(
        &self,
        admission: &ReadAdmission,
        approval: &ConnectorApproval,
    ) -> Option<bool> {
        let capability = admission.change_approval.as_ref()?;
        if admission.caller.run_id.is_some() {
            return None;
        }
        let mut quitting = self.shutdown.subscribe();
        tokio::select! {
            biased;
            _ = quitting.wait_for(|ended| *ended) => None,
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
}

impl ReadPolicy {
    pub(super) fn check(&self, caller: &ReadCaller) -> Result<WorkspaceGuard, ReadError> {
        let workspace = (self.store)().map_err(|_| ReadError::stopped())?;
        if workspace
            .chat_change_cursor()
            .map_err(|_| ReadError::stopped())?
            .0
            != self.generation
        {
            return Err(ReadError::stopped());
        }
        if !self.server.policy_tools(&workspace).contains(&self.shape) {
            return Err(changed_tool());
        }
        if caller.run_id.is_some() {
            if !caller
                .automation_allowed(&workspace, &self.key)
                .map_err(|_| ReadError::stopped())?
            {
                return Err(automation_blocked());
            }
        } else if !workspace
            .connector_read_allowed(&self.key, &caller.chat_id, self.approval.as_ref())
            .map_err(|_| ReadError::stopped())?
        {
            return Err(blocked_tool());
        }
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
        why: "This tool is not allowed for this Automation agent on this computer.".into(),
        next: "Review the agent’s connector choices in Automations.",
    }
}

pub(super) fn changed_tool() -> ReadError {
    ReadError {
        code: "blocked",
        why: "This tool is new or its reviewed shape changed.".into(),
        next: "The person can review the tool in Settings → Plugins.",
    }
}

pub(super) fn unanswered(decision: Option<bool>) -> ReadError {
    match decision {
        Some(false) => ReadError {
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
