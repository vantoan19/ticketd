//! Explicitly share a checked sign-in with the other side of the same program.

use std::{path::PathBuf, sync::Arc, time::Duration};

use rusqlite::{Connection, OpenFlags};
use serde::Serialize;
use uuid::Uuid;

use crate::{
    Error, Workspace,
    connector_setup::{ConnectorFailure, PendingProgramSignIn, SharedProgramOrigin},
    keys::{Keys, References},
    plugins::{ApprovedPlugin, programs::BindingCurrent},
};

use super::{
    ChoiceOption, ConfigValues, ConnectionInfo, CredentialEnvironment, DiscoveryPreview, Engine,
    ExtensionRegistry, SaveOutcome, SourceError, configured_source, configured_sources,
    connection_name,
};

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Serialize)]
pub struct PluginSignInChoice {
    pub id: String,
    pub name: String,
    pub account: String,
    pub revision: String,
    pub approval: String,
    #[cfg_attr(feature = "desktop-bindings", ts(type = "Record<string, unknown>"))]
    pub settings: ConfigValues,
    pub secret_fields: Vec<String>,
}

#[derive(Clone)]
pub(crate) struct SharedSourceOrigin {
    id: String,
    provider: String,
    revision: String,
    account: String,
    configuration: ConfigValues,
    references: References,
}

impl SharedSourceOrigin {
    pub(crate) fn id(&self) -> &str {
        &self.id
    }

    pub(crate) fn binding_current(&self, workspace: PathBuf) -> BindingCurrent {
        let origin = self.clone();
        Arc::new(move || {
            crate::workspace_storage::try_open_current(
                &workspace,
                OpenFlags::SQLITE_OPEN_READ_ONLY,
                Duration::from_millis(100),
            )
            .and_then(|current| {
                crate::read_scope::run(current.connection(), |db| origin.recheck(db))
            })
            .is_ok()
        })
    }

    pub(crate) fn account_id(&self) -> &str {
        &self.account
    }

    pub(crate) fn references(&self) -> &References {
        &self.references
    }

    pub(crate) fn recheck(&self, db: &Connection) -> Result<(), Error> {
        let current = configured_source(db, &self.id)?.ok_or(ConnectorFailure::Changed)?;
        if current.saved.provider != self.provider
            || current.revision != self.revision
            || current.account_key != self.account
            || current.saved.config != self.configuration
            || current.credentials != self.references
        {
            return Err(ConnectorFailure::Changed.into());
        }
        Ok(())
    }
}

impl SharedProgramOrigin {
    pub(in crate::source) fn verify_account(&self, verified: &ConnectionInfo) -> Result<(), Error> {
        if self
            .account()
            .is_none_or(|account| account.id != verified.account_key())
        {
            return Err(changed().into());
        }
        Ok(())
    }
}

impl Workspace {
    pub fn plugin_source_connector_choice(
        &self,
        registry: &ExtensionRegistry,
        provider: &str,
        approval_revision: &str,
    ) -> Result<Option<PluginSignInChoice>, Error> {
        let engine = registry.engine_for_approval(provider, Some(approval_revision))?;
        let Some(source) = engine.plugin_source(provider) else {
            return Ok(None);
        };
        let plugin = approved(registry, &engine, provider)?;
        let Ok(origin) = self.shared_program_origin(&plugin, &source.server) else {
            return Ok(None);
        };
        if origin.references().is_empty() || !shareable(origin.references()) {
            return Ok(None);
        }
        let account = origin.account().ok_or_else(changed)?;
        let id =
            crate::connector_setup::ConnectorId::from_plugin(&plugin.folder, &source.server.name)
                .ok_or_else(changed)?;
        Ok(Some(PluginSignInChoice {
            id: id.as_str().into(),
            name: source.name.clone(),
            account: account.name.clone(),
            revision: origin.revision().to_string(),
            approval: plugin.approval_id(),
            settings: origin
                .settings()
                .ok_or_else(changed)?
                .iter()
                .map(|(field, value)| (field.clone(), value.clone().into()))
                .collect(),
            secret_fields: origin.references().keys().cloned().collect(),
        }))
    }

    // Keep the approval and sign-in snapshot explicit alongside the option query.
    #[allow(clippy::too_many_arguments)]
    pub fn plugin_source_options_with_sign_in(
        &self,
        registry: &ExtensionRegistry,
        provider: &str,
        approval_revision: &str,
        sign_in_revision: Uuid,
        field: &str,
        query: &str,
        raw: &ConfigValues,
    ) -> Result<Vec<ChoiceOption>, Error> {
        let engine = registry.engine_for_approval(provider, Some(approval_revision))?;
        let id = self.next_source_connection_id(provider)?;
        let origin = self.plugin_source_share(registry, &engine, provider, sign_in_revision)?;
        let scoped = self.bind_plugin_sign_in(&engine, provider, &id, raw, &origin)?;
        Ok(scoped.options(provider, field, query, raw)?)
    }

    pub fn check_plugin_source_with_sign_in(
        &self,
        registry: &ExtensionRegistry,
        provider: &str,
        approval_revision: &str,
        sign_in_revision: Uuid,
        raw: &ConfigValues,
    ) -> Result<ConnectionInfo, Error> {
        let engine = registry.engine_for_approval(provider, Some(approval_revision))?;
        let id = self.next_source_connection_id(provider)?;
        let origin = self.plugin_source_share(registry, &engine, provider, sign_in_revision)?;
        let scoped = self.bind_plugin_sign_in(&engine, provider, &id, raw, &origin)?;
        let verified = scoped.check_connection(provider, raw)?;
        origin.verify_account(&verified)?;
        Ok(verified)
    }

    pub fn preview_plugin_source_with_sign_in(
        &self,
        registry: &ExtensionRegistry,
        provider: &str,
        approval_revision: &str,
        sign_in_revision: Uuid,
        raw: &ConfigValues,
    ) -> Result<DiscoveryPreview, Error> {
        let engine = registry.engine_for_approval(provider, Some(approval_revision))?;
        let id = self.next_source_connection_id(provider)?;
        let origin = self.plugin_source_share(registry, &engine, provider, sign_in_revision)?;
        let prepared = self.prepare_source_write_with_sign_in(
            &engine,
            provider,
            &id,
            None,
            raw,
            Some(origin),
        )?;
        Ok(prepared.preview)
    }

    // Saving also checks the reviewed connection ID and accepts a display name.
    #[allow(clippy::too_many_arguments)]
    pub fn add_plugin_source_with_sign_in(
        &mut self,
        registry: &ExtensionRegistry,
        provider: &str,
        approval_revision: &str,
        sign_in_revision: Uuid,
        expected_id: Option<&str>,
        name: Option<&str>,
        raw: &ConfigValues,
    ) -> Result<SaveOutcome, Error> {
        let engine = registry.engine_for_approval(provider, Some(approval_revision))?;
        let id = self.next_source_connection_id(provider)?;
        if expected_id.is_some_and(|expected| expected != id) {
            return Err(super::connection_id_changed());
        }
        let default_name = engine.descriptor(provider)?.name;
        let name = connection_name(name.unwrap_or(&default_name))?;
        let origin = self.plugin_source_share(registry, &engine, provider, sign_in_revision)?;
        let prepared = self.prepare_source_write_with_sign_in(
            &engine,
            provider,
            &id,
            None,
            raw,
            Some(origin),
        )?;
        self.persist_source(Some(name), None, prepared)
    }

    fn plugin_source_share(
        &self,
        registry: &ExtensionRegistry,
        engine: &Engine,
        provider: &str,
        expected: Uuid,
    ) -> Result<SharedProgramOrigin, Error> {
        let plugin = approved(registry, engine, provider)?;
        let source = engine.plugin_source(provider).ok_or_else(changed)?;
        let origin = self.shared_program_origin(&plugin, &source.server)?;
        if origin.revision() != expected
            || origin.references().is_empty()
            || !shareable(origin.references())
        {
            return Err(changed().into());
        }
        Ok(origin)
    }

    pub(in crate::source) fn bind_plugin_sign_in(
        &self,
        engine: &Engine,
        provider: &str,
        id: &str,
        raw: &ConfigValues,
        origin: &SharedProgramOrigin,
    ) -> Result<Engine, Error> {
        let source = engine.plugin_source(provider).ok_or_else(changed)?;
        if origin.settings() != Some(&source.plain(raw))
            || origin
                .references()
                .keys()
                .any(|field| raw.contains_key(field))
        {
            return Err(changed().into());
        }
        // Neither an environment variable nor a password command can
        // impersonate the sign-in the person chose explicitly.
        Ok(engine
            .clone()
            .using_keys(self.keys.clone())
            .for_connection_with_secret_refs(
                provider,
                id,
                raw,
                origin.references(),
                Some(&CredentialEnvironment::default()),
                None,
            )
            .with_borrowed_program_sign_in(provider, origin.binding_current(self)?)?)
    }

    pub fn program_connector_source_choices(
        &self,
        plugin: &ApprovedPlugin,
        server: &crate::plugins::ServerEntry,
    ) -> Result<Vec<PluginSignInChoice>, Error> {
        let Some(provider) = server.tickets.as_ref().map(|tickets| &tickets.id) else {
            return Ok(vec![]);
        };
        if server.program().is_none()
            || !plugin.folder.servers.iter().any(|entry| {
                entry.name == server.name
                    && entry
                        .tickets
                        .as_ref()
                        .is_some_and(|tickets| &tickets.id == provider)
            })
        {
            return Ok(vec![]);
        }
        let target = plugin.ticket_sign_in_target(&server.name);
        Ok(configured_sources(&self.connection)?
            .into_iter()
            .filter(|source| {
                &source.saved.provider == provider
                    && source
                        .credential_binding
                        .as_ref()
                        .is_some_and(|binding| binding.matches_plugin(&plugin.folder.name, &target))
                    && !source.account_key.is_empty()
                    && !source.credentials.is_empty()
                    && shareable(&source.credentials)
                    && server.sign_in_fields.iter().all(|field| {
                        if field.secret {
                            source.credentials.contains_key(&field.key)
                        } else {
                            source
                                .saved
                                .config
                                .get(&field.key)
                                .and_then(serde_json::Value::as_str)
                                .is_some()
                        }
                    })
            })
            .map(|source| PluginSignInChoice {
                id: source.saved.id,
                name: source.saved.name,
                account: source.saved.account,
                revision: source.revision,
                approval: plugin.approval_id(),
                settings: source
                    .saved
                    .config
                    .into_iter()
                    .filter(|(key, _)| {
                        server
                            .sign_in_fields
                            .iter()
                            .any(|field| !field.secret && &field.key == key)
                    })
                    .collect(),
                secret_fields: source.credentials.into_keys().collect(),
            })
            .collect())
    }

    pub fn begin_program_connector_source_sign_in(
        &self,
        plugin: ApprovedPlugin,
        server: &crate::plugins::ServerEntry,
        id: &str,
        revision: &str,
    ) -> Result<PendingProgramSignIn, Error> {
        let choice = self
            .program_connector_source_choices(&plugin, server)?
            .into_iter()
            .find(|source| source.id == id && source.revision == revision)
            .ok_or_else(changed)?;
        let selected = configured_source(&self.connection, id)?
            .filter(|source| source.revision == revision)
            .ok_or_else(changed)?;
        let mut values: std::collections::BTreeMap<_, _> = choice
            .settings
            .into_iter()
            .filter_map(|(field, value)| value.as_str().map(|value| (field, value.to_owned())))
            .collect();
        for (field, reference) in &selected.credentials {
            let value = self.keys.read(*reference).map_err(|error| match error {
                crate::keys::KeychainError::Locked => {
                    ConnectorFailure::KeychainLocked(error.guidance())
                }
                crate::keys::KeychainError::Missing | crate::keys::KeychainError::Failed => {
                    ConnectorFailure::KeychainUnavailable(error.guidance())
                }
                #[cfg(any(target_os = "linux", test))]
                crate::keys::KeychainError::Unavailable => {
                    ConnectorFailure::KeychainUnavailable(error.guidance())
                }
            })?;
            values.insert(field.clone(), value);
        }
        let origin = SharedSourceOrigin {
            id: id.to_owned(),
            provider: selected.saved.provider,
            revision: revision.to_owned(),
            configuration: selected.saved.config,
            account: selected.account_key,
            references: selected.credentials,
        };
        self.begin_program_sign_in(plugin, server, values, Some(origin))
    }
}

pub(super) fn approved(
    registry: &ExtensionRegistry,
    engine: &Engine,
    provider: &str,
) -> Result<ApprovedPlugin, Error> {
    let source = engine.plugin_source(provider).ok_or_else(changed)?;
    registry
        .plugins()
        .list()
        .map_err(|_| changed())?
        .into_iter()
        .find(|plugin| {
            plugin.folder.name == source.plugin
                && plugin.generation == source.generation
                && plugin.revision == source.revision
        })
        .ok_or_else(|| changed().into())
}

fn shareable(references: &References) -> bool {
    let session = Keys::session_fields(references);
    references.iter().all(|(field, reference)| {
        reference.get_version() != Some(uuid::Version::Custom) || session.contains(field)
    })
}

fn changed() -> SourceError {
    SourceError::Rejected("The saved sign-in changed. Choose it again or enter a new key.".into())
}
