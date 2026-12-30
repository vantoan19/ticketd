//! Explicitly authorize a bundled Linear ticket source's saved key for Agents.

use std::{collections::BTreeMap, future::Future, pin::Pin};

use serde::Serialize;
use uuid::Uuid;

use super::tools::{LINEAR_CREATE_ISSUE, LINEAR_MCP_ADDRESS, linear_change_tool};
use crate::{
    Error, Workspace,
    connector_setup::{
        API_KEY, CheckedConnectorSignIn, ConnectorFailure, PendingConnectorSignIn, PluginConnector,
        PluginConnectorId, SignIn, SignInError, connector_workspace_path, seed_connector_tools,
        storage, validate_pasted_api_key,
    },
    keys::{Key, KeychainError},
    source::{ExtensionRegistry, LinearSourceSignIn, linear_source_sign_ins},
};

const PROVIDER: &str = "linear";
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Serialize)]
pub struct LinearSourceChoice {
    pub id: String,
    pub name: String,
    pub account: String,
    pub revision: String,
}

struct SharedOrigin {
    source: LinearSourceSignIn,
    approval: String,
}

pub struct PendingLinearSourceSignIn {
    origin: SharedOrigin,
    pending: PendingConnectorSignIn,
}

pub struct CheckedLinearSourceSignIn {
    origin: SharedOrigin,
    checked: CheckedConnectorSignIn,
}

/// The create-issue choice and exact bindings to recheck before publication.
pub struct LinearPublicationTool {
    pub(crate) account_id: String,
    pub(crate) workspace_id: String,
    pub(crate) key_reference: Uuid,
    pub setting: crate::connector_calls::ConnectorToolSetting,
    pub connector_revision: Uuid,
    pub source_revision: String,
}

impl PendingLinearSourceSignIn {
    pub async fn check<S: Sync>(
        self,
        server: &S,
        verify: impl for<'key> FnOnce(
            &'key S,
            &'key str,
        ) -> Pin<
            Box<dyn Future<Output = Result<SignIn, SignInError>> + Send + 'key>,
        >,
    ) -> Result<CheckedLinearSourceSignIn, Error> {
        let checked = self
            .pending
            .check(LINEAR_MCP_ADDRESS, server, verify)
            .await?;
        let account = &checked
            .binding
            .sign_in
            .as_ref()
            .ok_or(ConnectorFailure::Damaged)?
            .account;
        if account.workspace_id != self.origin.source.site
            || account.id != self.origin.source.account_id
        {
            return Err(ConnectorFailure::LinearSourceAccount.into());
        }
        Ok(CheckedLinearSourceSignIn {
            origin: self.origin,
            checked,
        })
    }
}

impl Workspace {
    pub fn linear_publication_tool(
        &self,
        registry: &ExtensionRegistry,
        source_id: &str,
    ) -> Result<LinearPublicationTool, Error> {
        let (_approval, _) = registry
            .lock_bundled_source(PROVIDER)?
            .ok_or(ConnectorFailure::LinearSourceChanged)?;
        linear_publication_tool_on(&self.connection, source_id)
    }
}

pub(crate) fn linear_publication_enabled(db: &rusqlite::Connection) -> Result<bool, Error> {
    let saved = storage::read(db, &PluginConnectorId::Linear.into())?;
    Ok(saved.binding.is_some() || saved.reference.is_some() || saved.browser)
}

pub(crate) fn linear_publication_tool_on(
    db: &rusqlite::Connection,
    source_id: &str,
) -> Result<LinearPublicationTool, Error> {
    let source = linear_source_sign_ins(db, Some(source_id))?
        .pop()
        .ok_or(ConnectorFailure::LinearSourceChanged)?;
    let saved = storage::read(db, &PluginConnectorId::Linear.into())?;
    let binding = saved
        .binding
        .filter(|binding| {
            !binding.key_refused
                && saved.address.as_deref() == Some(LINEAR_MCP_ADDRESS)
                && !saved.browser
                && saved.reference == Some(source.reference)
        })
        .ok_or(ConnectorFailure::LinearSourceAccount)?;
    let sign_in = binding
        .sign_in
        .filter(|signed| {
            signed.account.id == source.account_id && signed.account.workspace_id == source.site
        })
        .ok_or(ConnectorFailure::LinearSourceAccount)?;
    let tool = linear_change_tool(LINEAR_CREATE_ISSUE).ok_or(ConnectorFailure::Damaged)?;
    let shape = sign_in
        .tools
        .iter()
        .find(|shape| {
            shape.name == tool.wire && shape.kind == tool.kind && tool.supports(&shape.input)
        })
        .ok_or(ConnectorFailure::LinearPublicationUnavailable)?;
    let setting = crate::connector_calls::policy::setting_for_review(db, &tool.reviewed(shape))?
        .ok_or(ConnectorFailure::LinearPublicationUnavailable)?;
    Ok(LinearPublicationTool {
        account_id: source.account_id,
        workspace_id: source.site,
        key_reference: source.reference,
        setting,
        connector_revision: binding.revision,
        source_revision: source.revision,
    })
}

impl Workspace {
    pub fn linear_source_sign_in_choices(
        &self,
        registry: &ExtensionRegistry,
    ) -> Result<Vec<LinearSourceChoice>, Error> {
        let Some((_approval, _)) = registry.lock_bundled_source(PROVIDER)? else {
            return Ok(Vec::new());
        };
        Ok(linear_source_sign_ins(&self.connection, None)?
            .into_iter()
            .filter(|source| {
                source.reference.get_version() != Some(uuid::Version::Custom)
                    || source
                        .source
                        .session_secret_fields
                        .iter()
                        .any(|field| field == API_KEY)
            })
            .map(|source| LinearSourceChoice {
                id: source.source.id,
                name: source.source.name,
                account: source.source.account,
                revision: source.revision,
            })
            .collect())
    }

    pub fn begin_linear_source_sign_in(
        &self,
        registry: &ExtensionRegistry,
        id: &str,
        revision: &str,
    ) -> Result<PendingLinearSourceSignIn, Error> {
        let (_approval, approval) = registry
            .lock_bundled_source(PROVIDER)?
            .ok_or(ConnectorFailure::LinearSourceChanged)?;
        let source = linear_source_sign_ins(&self.connection, Some(id))?
            .pop()
            .filter(|source| source.revision == revision)
            .ok_or(ConnectorFailure::LinearSourceChanged)?;
        // Read the exact reference. Finding an environment or command override
        // belongs to source workflows and grants no connector use.
        let key = self
            .keys
            .read(source.reference)
            .map_err(|error| match error {
                KeychainError::Missing => ConnectorFailure::LinearSourceChanged,
                KeychainError::Locked => ConnectorFailure::KeychainLocked(error.guidance()),
                KeychainError::Failed => ConnectorFailure::KeychainUnavailable(error.guidance()),
                #[cfg(any(target_os = "linux", test))]
                KeychainError::Unavailable => {
                    ConnectorFailure::KeychainUnavailable(error.guidance())
                }
            })?;
        validate_pasted_api_key(&key).map_err(ConnectorFailure::Service)?;
        Ok(PendingLinearSourceSignIn {
            origin: SharedOrigin { source, approval },
            pending: PendingConnectorSignIn {
                context: self.connector_sign_in_context(PluginConnectorId::Linear)?,
                key: Key::new(key),
            },
        })
    }

    pub fn complete_linear_source_sign_in(
        &mut self,
        registry: &ExtensionRegistry,
        sign_in: CheckedLinearSourceSignIn,
    ) -> Result<PluginConnector, Error> {
        let CheckedLinearSourceSignIn { origin, checked } = sign_in;
        let CheckedConnectorSignIn {
            context,
            address,
            binding,
            key: _,
        } = checked;
        if connector_workspace_path(&self.connection)? != context.workspace {
            return Err(ConnectorFailure::Changed.into());
        }
        let (_approval, _) = registry
            .lock_bundled_source(PROVIDER)?
            .filter(|(_, approval)| *approval == origin.approval)
            .ok_or(ConnectorFailure::LinearSourceChanged)?;
        let connector = PluginConnectorId::Linear;
        let connector_id = connector.into();
        let _writer = self.keys.save_with(
            &self.connection,
            BTreeMap::new(),
            |_, error| ConnectorFailure::KeychainUnavailable(error.guidance()).into(),
            |tx, _| {
                let current = storage::read(tx, &connector_id)?;
                if current != context.before {
                    return Err(ConnectorFailure::Changed.into());
                }
                let source = linear_source_sign_ins(tx, Some(&origin.source.source.id))?.pop();
                if source.as_ref() != Some(&origin.source) {
                    return Err(ConnectorFailure::LinearSourceChanged.into());
                }
                storage::replace(
                    tx,
                    &connector_id,
                    &address,
                    &binding,
                    Some((API_KEY, origin.source.reference)),
                )?;
                seed_connector_tools(tx, connector, &binding, true)?;
                Ok(current.reference.into_iter().collect())
            },
        )?;
        self.keys.clean_pending(&self.connection);
        self.linear_connector()
    }
}
