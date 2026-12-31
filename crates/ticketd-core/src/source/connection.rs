//! Settings and credentials belong to one connection for one workflow.

use std::{
    collections::BTreeMap,
    sync::{Arc, OnceLock},
};

use super::{
    ConfigSchema, ConfigValues, ConnectionInfo, CredentialEnvironment, FieldKind, SourceError,
    credentials,
};

pub use crate::keys::Key as SourceKey;
use crate::{
    keys::{Keys, References},
    plugins::{ProgramTrial, programs::BindingCurrent},
};

pub(super) struct BorrowedProgramSignIn {
    pub(super) current: BindingCurrent,
    pub(super) trial: tokio::sync::OnceCell<ProgramTrial>,
}

pub struct SourceConnection {
    pub id: Option<String>,
    pub settings: ConfigValues,
    schema: ConfigSchema,
    typed: ConfigValues,
    references: References,
    permitted_env: Option<CredentialEnvironment>,
    keeper: Keys,
    binding: Option<credentials::CredentialBinding>,
    borrowed_program: Option<Arc<BorrowedProgramSignIn>>,
    keys: OnceLock<ResolvedKeys>,
    key_replacement_revision: Option<Arc<OnceLock<String>>>,
    rechecked_provider_refusal: OnceLock<()>,
    renewed: OnceLock<ResolvedKeys>,
}

struct ResolvedKeys {
    values: BTreeMap<String, SourceKey>,
    used_saved_key: bool,
}

pub(super) struct ReplacementKeys(ResolvedKeys, String);

impl ReplacementKeys {
    pub(super) fn values(&self) -> &BTreeMap<String, SourceKey> {
        &self.0.values
    }
}

impl SourceConnection {
    pub(super) fn open(
        schema: ConfigSchema,
        id: Option<&str>,
        raw: &ConfigValues,
        references: References,
        permitted_env: Option<CredentialEnvironment>,
        keeper: Keys,
        binding: Option<credentials::CredentialBinding>,
    ) -> Self {
        let mut connection = Self {
            id: id.map(str::to_owned),
            settings: ConfigValues::new(),
            typed: split(&schema, raw).1,
            schema,
            references,
            permitted_env,
            keeper,
            binding,
            borrowed_program: None,
            keys: OnceLock::new(),
            key_replacement_revision: None,
            rechecked_provider_refusal: OnceLock::new(),
            renewed: OnceLock::new(),
        };
        connection.settings = connection.draft_settings(raw);
        connection
    }

    /// A binding may serve many requests. Only a workflow prepared by the engine
    /// has resolved keys to reuse across its account check, pages and writes.
    pub(super) fn for_request(self: &Arc<Self>, raw: &ConfigValues) -> Arc<Self> {
        if !has_key(&self.schema) || self.keys.get().is_some() {
            return self.clone();
        }
        let mut connection = Self::open(
            self.schema.clone(),
            self.id.as_deref(),
            raw,
            self.references.clone(),
            self.permitted_env.clone(),
            self.keeper.clone(),
            self.binding.clone(),
        );
        connection.key_replacement_revision = self.key_replacement_revision.clone();
        connection.borrowed_program = self.borrowed_program.clone();
        Arc::new(connection)
    }

    pub(super) fn verify_plugin_binding(
        &self,
        plugin: &super::plugin_tickets::PluginSource,
    ) -> Result<(), SourceError> {
        if let Some(binding) = &self.binding {
            binding.verify_plugin(&plugin.plugin, &plugin.sign_in_target)?;
        }
        Ok(())
    }

    pub(super) fn set_borrowed_program_sign_in(&mut self, current: BindingCurrent) {
        self.borrowed_program = Some(Arc::new(BorrowedProgramSignIn {
            current,
            trial: tokio::sync::OnceCell::new(),
        }));
    }

    pub(super) fn borrowed_program_sign_in(&self) -> Option<Arc<BorrowedProgramSignIn>> {
        self.borrowed_program.clone()
    }

    pub(super) fn program_binding(&self) -> Option<Arc<dyn Fn() -> bool + Send + Sync>> {
        let binding = self.binding.clone()?;
        let id = self.id.clone()?;
        Some(Arc::new(move || binding.current(&id)))
    }

    pub(super) fn draft_settings(&self, raw: &ConfigValues) -> ConfigValues {
        let env = self.permitted_env.as_ref();
        let id = self
            .id
            .as_deref()
            .map(|id| credentials::env_id(id, env.and_then(|env| env.namespace.as_deref())));
        let (effective, _) = credentials::draft_visibility(
            &self.schema,
            id.as_deref(),
            &self.references,
            env.map(|env| &env.names),
            raw,
        );
        let mut settings = raw.clone();
        settings.retain(|key, _| {
            self.schema.field(key).is_some_and(|field| {
                !matches!(field.kind, FieldKind::Secret) && self.schema.is_active(field, &effective)
            })
        });
        settings
    }

    /// Resolve active fields once so every page uses the account we checked.
    /// A failed lookup can be retried.
    pub fn keys(&self) -> Result<&BTreeMap<String, SourceKey>, SourceError> {
        if let Some(keys) = self.renewed.get().or_else(|| self.keys.get()) {
            return Ok(&keys.values);
        }
        if self
            .borrowed_program
            .as_ref()
            .is_some_and(|borrowed| !(borrowed.current)())
        {
            return Err(SourceError::Unavailable(
                "The saved connector changed. Choose the sign-in again.".into(),
            ));
        }
        let resolved = match self.resolve(&self.references) {
            Err(error) if error.check_replacement => match self.replacement()? {
                Some((references, revision)) => {
                    let resolved = self.resolve(&references).map_err(|error| error.error)?;
                    if let Some(key_replacement_revision) = &self.key_replacement_revision {
                        let _ = key_replacement_revision.set(revision);
                    }
                    resolved
                }
                None => return Err(error.error),
            },
            other => other.map_err(|error| error.error)?,
        };
        Ok(&self.keys.get_or_init(|| resolved).values)
    }

    fn replacement(&self) -> Result<Option<(References, String)>, SourceError> {
        let (Some(binding), Some(id)) = (&self.binding, &self.id) else {
            return Ok(None);
        };
        binding
            .replacement(id)
            .map(|replacement| replacement.filter(|(references, _)| *references != self.references))
            .map_err(|error| {
                SourceError::Unavailable(format!(
                    "Could not check whether the saved key has changed ({}). Try again",
                    error.kind().code()
                ))
            })
    }

    pub(super) fn with_key_replacement_revision(
        mut self,
        revision: Option<Arc<OnceLock<String>>>,
    ) -> Self {
        self.key_replacement_revision = revision;
        self
    }

    // The caller only asks after an authenticated read reached the provider.
    pub(super) fn after_provider_refusal(&self) -> Result<Option<ReplacementKeys>, SourceError> {
        if !self
            .key_replacement_revision
            .as_ref()
            .is_some_and(|revision| revision.get().is_none())
            || !self.keys.get().is_some_and(|keys| keys.used_saved_key)
            || self.rechecked_provider_refusal.set(()).is_err()
        {
            return Ok(None);
        }
        self.replacement()?
            .map(|(references, revision)| {
                let resolved = self.resolve(&references).map_err(|error| error.error)?;
                Ok(ReplacementKeys(resolved, revision))
            })
            .transpose()
    }

    pub(super) fn accept_replacement(
        &self,
        replacement: ReplacementKeys,
        actual: &ConnectionInfo,
    ) -> Result<(), SourceError> {
        let (Some(binding), Some(revision)) = (&self.binding, &self.key_replacement_revision)
        else {
            return Err(SourceError::Protocol(
                "missing saved credential binding".into(),
            ));
        };
        if actual.site != binding.site || actual.account_key() != binding.account_key {
            return Err(SourceError::Unauthenticated(
                "The replacement credential belongs to a different account or site".into(),
            ));
        }
        let _ = self.renewed.set(replacement.0);
        let _ = revision.set(replacement.1);
        Ok(())
    }

    fn resolve(
        &self,
        references: &References,
    ) -> Result<ResolvedKeys, credentials::ResolutionError> {
        let mut raw = self.settings.clone();
        raw.extend(self.typed.clone());
        // An unbound request has no authority to read environment overrides.
        let none = CredentialEnvironment::default();
        let (id, permitted) = self
            .id
            .as_deref()
            .map_or(("", Some(&none)), |id| (id, self.permitted_env.as_ref()));
        let (resolved, used_saved_key) =
            credentials::resolve(&self.keeper, &self.schema, id, references, permitted, &raw)?;
        let (_, secrets) = split(&self.schema, &resolved);
        let values = secrets
            .into_iter()
            .filter_map(|(name, value)| {
                value
                    .as_str()
                    .map(|key| (name, SourceKey::new(key.to_owned())))
            })
            .collect();
        Ok(ResolvedKeys {
            values,
            used_saved_key,
        })
    }

    /// Validate the original field names before filtering a draft. An older
    /// connection may name an address the current extension no longer knows.
    pub(super) fn account_settings(&self, raw: &ConfigValues) -> Result<ConfigValues, SourceError> {
        let (resolved, _) = self.resolved(raw)?;
        let checked = self
            .schema
            .validate_connection_draft(&resolved)
            .map_err(SourceError::InvalidConfiguration)?;
        Ok(split(&self.schema, &checked).0)
    }

    fn resolved(&self, raw: &ConfigValues) -> Result<(ConfigValues, ConfigValues), SourceError> {
        let (mut settings, typed) = split(&self.schema, raw);
        if has_key(&self.schema) {
            for (field, value) in self.keys()? {
                settings.insert(field.clone(), value.expose().into());
            }
        }
        Ok((settings, typed))
    }

    /// Include keys in schema checks. Only freshly typed ones may be staged for saving.
    pub(super) fn checked(&self, raw: &ConfigValues) -> Result<ConfigValues, SourceError> {
        let (settings, typed) = self.resolved(raw)?;
        if has_key(&self.schema) {
            super::extension::reject_copied_credentials(&self.schema, &settings)?;
        }
        let mut checked = self
            .schema
            .validate(&settings)
            .map_err(SourceError::InvalidConfiguration)?;
        for field in &self.schema.fields {
            if matches!(field.kind, FieldKind::Secret)
                && !typed.get(&field.key).is_some_and(super::schema::has_value)
            {
                checked.remove(&field.key);
            }
        }
        Ok(checked)
    }
}

pub(super) fn has_key(schema: &ConfigSchema) -> bool {
    schema
        .fields
        .iter()
        .any(|field| matches!(field.kind, FieldKind::Secret))
}

pub(super) fn split(schema: &ConfigSchema, raw: &ConfigValues) -> (ConfigValues, ConfigValues) {
    let mut settings = raw.clone();
    let mut typed = ConfigValues::new();
    for field in &schema.fields {
        if matches!(field.kind, FieldKind::Secret)
            && let Some(value) = settings.remove(&field.key)
        {
            typed.insert(field.key.clone(), value);
        }
    }
    (settings, typed)
}
