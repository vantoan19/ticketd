//! Settings and credentials belong to one connection for one workflow.

use std::{
    collections::BTreeMap,
    sync::{Arc, OnceLock},
};

use super::{
    ConfigSchema, ConfigValues, CredentialEnvironment, FieldKind, SourceError, credentials,
};

pub use crate::keys::Key as SourceKey;
use crate::keys::{Keys, References};

pub struct SourceConnection {
    pub id: Option<String>,
    pub settings: ConfigValues,
    schema: ConfigSchema,
    typed: ConfigValues,
    references: References,
    permitted_env: Option<CredentialEnvironment>,
    keeper: Keys,
    binding: Option<credentials::CredentialBinding>,
    keys: OnceLock<BTreeMap<String, SourceKey>>,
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
            keys: OnceLock::new(),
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
        Arc::new(Self::open(
            self.schema.clone(),
            self.id.as_deref(),
            raw,
            self.references.clone(),
            self.permitted_env.clone(),
            self.keeper.clone(),
            self.binding.clone(),
        ))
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
        if let Some(keys) = self.keys.get() {
            return Ok(keys);
        }
        let mut raw = self.settings.clone();
        raw.extend(self.typed.clone());
        // An unbound request has no authority to read environment overrides.
        let none = CredentialEnvironment::default();
        let (id, permitted) = self
            .id
            .as_deref()
            .map_or(("", Some(&none)), |id| (id, self.permitted_env.as_ref()));
        let resolve = |references| {
            credentials::resolve(&self.keeper, &self.schema, id, references, permitted, &raw)
        };
        let resolved = match resolve(&self.references) {
            Err(error @ SourceError::Unauthenticated(_)) if !self.references.is_empty() => {
                let Some(binding) = &self.binding else {
                    return Err(error);
                };
                let references = binding.replacement(id).map_err(|_| {
                    SourceError::Unavailable(
                        "Could not check whether the saved key has changed. Try again".into(),
                    )
                })?;
                match references {
                    Some(references) if references != self.references => resolve(&references)?,
                    _ => return Err(error),
                }
            }
            other => other?,
        };
        let (_, secrets) = split(&self.schema, &resolved);
        Ok(self.keys.get_or_init(|| {
            secrets
                .into_iter()
                .filter_map(|(name, value)| {
                    value
                        .as_str()
                        .map(|key| (name, SourceKey::new(key.to_owned())))
                })
                .collect()
        }))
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
