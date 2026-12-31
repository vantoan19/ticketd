//! Device-local credential references and per-request resolution.

use crate::format::{Storage, named::Migration};

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[],
    migrations: &[Migration {
        id: "source.bind-overrides-to-address",
        requires: &[],
        apply: |transaction| {
            crate::format::add_column_if_missing(
                transaction,
                "source_connections",
                "credential_namespace",
                "TEXT",
            )
        },
        tables: &[],
    }],
};

use std::{cell::Cell, collections::HashSet, env, path::PathBuf, time::Duration};

use rusqlite::{OpenFlags, OptionalExtension};

use serde_json::Value;
use uuid::Uuid;

use super::{ConfigSchema, ConfigValues, FieldIssue, FieldKind, SchemaField, SourceError};
use crate::keys::{KeychainError, Keys, References};

pub(super) use ticketd_source_sdk::{VALUE_LIMIT, env_part};

/// The destination seen alongside the original reference snapshot.
#[derive(Clone)]
pub(super) struct CredentialBinding {
    pub(super) path: PathBuf,
    pub(super) provider: String,
    pub(super) plugin_owner: Option<String>,
    pub(super) plugin_server: Option<String>,
    pub(super) site: String,
    pub(super) account_key: String,
    pub(super) configuration: String,
    pub(super) namespace: Option<String>,
    pub(super) pinned_revision: Option<String>,
}

impl CredentialBinding {
    pub(super) fn matches_plugin(&self, owner: &str, target: &str) -> bool {
        self.plugin_owner.as_deref() == Some(owner) && self.plugin_server.as_deref() == Some(target)
    }

    pub(super) fn verify_plugin(&self, owner: &str, target: &str) -> Result<(), SourceError> {
        if self.matches_plugin(owner, target) {
            Ok(())
        } else {
            Err(SourceError::Unavailable(
                "Remove this connection and connect again in Ticket sources to check the sign-in for the approved server.".into(),
            ))
        }
    }

    pub(super) fn current(&self, id: &str) -> bool {
        self.read_current(id, |_, _| Ok(()))
            .is_ok_and(|current| current.is_some())
    }

    pub(super) fn replacement(
        &self,
        id: &str,
    ) -> Result<Option<(References, String)>, crate::Error> {
        if self.pinned_revision.is_some() {
            return Ok(None);
        }
        self.read_current(id, |db, revision| {
            Ok((Keys::source_references(db, id)?, revision))
        })
    }

    fn read_current<T>(
        &self,
        id: &str,
        read: impl FnOnce(&rusqlite::Connection, String) -> Result<T, crate::Error>,
    ) -> Result<Option<T>, crate::Error> {
        let current = crate::workspace_storage::try_open_current(
            &self.path,
            OpenFlags::SQLITE_OPEN_READ_ONLY,
            Duration::from_millis(100),
        )?;
        crate::read_scope::run(current.connection(), |db| {
            let revision = db
                .query_row(
                    "SELECT revision FROM source_connections WHERE id = ?1
                        AND provider = ?2 AND site = ?3 AND configuration = ?4
                        AND credential_namespace IS ?5 AND account_key = ?6
                        AND json_extract(derived_configuration, '$.ticketd_plugin_owner') IS ?7
                        AND (?8 IS NULL OR revision = ?8)
                        AND json_extract(derived_configuration, '$.ticketd_plugin_server') IS ?9",
                    rusqlite::params![
                        id,
                        self.provider,
                        self.site,
                        self.configuration,
                        self.namespace,
                        self.account_key,
                        self.plugin_owner,
                        self.pinned_revision,
                        self.plugin_server
                    ],
                    |row| row.get(0),
                )
                .optional()?;
            revision.map(|revision| read(db, revision)).transpose()
        })
    }
}

/// Only names reserved for this connection may supply its credentials.
/// A new namespace makes older names ineligible even after returning to a prior address.
#[doc(hidden)]
#[derive(Clone, Default)]
pub struct CredentialEnvironment {
    pub(super) namespace: Option<String>,
    pub(super) names: HashSet<String>,
}

pub(super) fn env_id<'a>(id: &'a str, namespace: Option<&str>) -> std::borrow::Cow<'a, str> {
    match namespace {
        Some(namespace) => format!("{id}_{namespace}").into(),
        None => id.into(),
    }
}

fn env_key(id: &str, field: &str) -> String {
    format!("TICKETD_SOURCE_{}_{}", env_part(id), env_part(field))
}

#[derive(serde::Serialize)]
pub struct CredentialOverrideNames {
    pub variable: String,
    pub command: String,
}

pub(super) fn override_names<'a>(
    schema: &'a ConfigSchema,
    id: &'a str,
) -> impl Iterator<Item = (String, CredentialOverrideNames)> + 'a {
    schema
        .fields
        .iter()
        .filter(|field| matches!(field.kind, FieldKind::Secret))
        .map(move |field| {
            let variable = env_key(id, &field.key);
            let command = format!("{variable}_COMMAND");
            (
                field.key.clone(),
                CredentialOverrideNames { variable, command },
            )
        })
}

pub(super) fn env_keys(schema: &ConfigSchema, id: &str) -> HashSet<String> {
    override_names(schema, id)
        .flat_map(|(_, names)| [names.variable, names.command])
        .collect()
}

// Visibility can depend on a credential. Check presence without invoking a
// password command or opening the keychain, including for incomplete drafts.
pub(super) fn draft_visibility<'a>(
    schema: &'a ConfigSchema,
    id: Option<&str>,
    references: &References,
    permitted: Option<&HashSet<String>>,
    draft: &ConfigValues,
) -> (ConfigValues, Option<(&'a SchemaField, String)>) {
    let mut active_override = None;
    let mut effective = draft.clone();
    for field in &schema.fields {
        if !matches!(field.kind, FieldKind::Secret) {
            continue;
        }
        let name = id.and_then(|id| {
            let key = env_key(id, &field.key);
            [format!("{key}_COMMAND"), key].into_iter().find(|name| {
                permitted.is_none_or(|names| names.contains(name)) && env::var_os(name).is_some()
            })
        });
        if name.is_some() || references.contains_key(&field.key) {
            effective.insert(field.key.clone(), "present".into());
        }
        if let Some(name) = name {
            active_override.get_or_insert((field, name));
        }
    }
    (effective, active_override)
}

// Contract 2 has no address field type. Compare every possible address before
// resolving any credentials, including when a form is only asking for choices.
pub(super) fn check_draft_address(
    schema: &ConfigSchema,
    all_plain_fields: bool,
    current: &super::ConfiguredSource,
    draft: &ConfigValues,
) -> Result<bool, SourceError> {
    let id = env_id(
        &current.saved.id,
        current.permitted_env.namespace.as_deref(),
    );
    let (effective, active_override) =
        draft_visibility(schema, Some(&id), &current.credentials, None, draft);
    let changed = schema.fields.iter().any(|field| {
        if !matches!(field.kind, FieldKind::Text { .. }) {
            return false;
        }
        let before = current.saved.config.get(&field.key).and_then(Value::as_str);
        let after = draft
            .get(&field.key)
            .and_then(Value::as_str)
            .filter(|_| schema.is_active(field, &effective))
            .map(str::trim)
            .filter(|value| !value.is_empty());
        before != after
            && (all_plain_fields
                || before.is_some_and(is_address)
                || after.is_some_and(is_address)
                || names_address(&field.key)
                || names_address(&field.label))
    });
    if !changed {
        return Ok(false);
    }
    // A draft cannot inherit the current address’s environment. Require the
    // person to clear active overrides before trying the new destination.
    // Even a hidden field can become visible again on the new site.
    if let Some((field, name)) = active_override {
        return Err(invalid(
            &field.key,
            &format!("uses {name}. Unset it and enter the credential again for the new address"),
        ));
    }
    // A required credential may have come only from a different shell.
    // Ask for it here, before resolution can suggest a name that isn't saved yet.
    let required = schema
        .fields
        .iter()
        .filter(|field| {
            field.required
                && matches!(field.kind, FieldKind::Secret)
                && schema.is_active(field, &effective)
        })
        .map(|field| &field.key);
    for key in current.credentials.keys().chain(required) {
        if !schema.field(key).is_some_and(|field| {
            matches!(field.kind, FieldKind::Secret) && schema.is_active(field, &effective)
        }) {
            return Err(invalid(
                key,
                "is hidden. Add a new connection for the new address",
            ));
        }
        if draft
            .get(key)
            .and_then(Value::as_str)
            .is_none_or(|value| value.trim().is_empty())
        {
            return Err(invalid(
                key,
                "must be entered again because the address changed",
            ));
        }
    }
    Ok(true)
}

// A single-label intranet host looks just like a team or board name. Use
// the field's own description to distinguish them without invalidating every edit.
fn names_address(name: &str) -> bool {
    // "Site name" is a display label, while "Site" alone can be a host.
    // Recognize camel-case suffixes such as baseUrl and apiURL as well.
    const ADDRESS_WORDS: [&str; 7] = [
        "address", "host", "hostname", "url", "endpoint", "server", "domain",
    ];
    name.eq_ignore_ascii_case("site")
        || name
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|word| {
                word.char_indices().any(|(index, c)| {
                    (index == 0 || c.is_ascii_uppercase())
                        && ADDRESS_WORDS
                            .iter()
                            .any(|suffix| word[index..].eq_ignore_ascii_case(suffix))
                })
            })
}

fn is_address(text: &str) -> bool {
    if text.contains("://") {
        return true;
    }
    let host = text
        .trim_start_matches("//")
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default();
    !host.contains(['@', ' '])
        && (host.contains('.')
            || host.eq_ignore_ascii_case("localhost")
            || host
                .trim_matches(['[', ']'])
                .parse::<std::net::Ipv6Addr>()
                .is_ok()
            || host
                .rsplit_once(':')
                .is_some_and(|(_, port)| port.parse::<u16>().is_ok()))
}

pub(super) struct ResolutionError {
    pub(super) error: SourceError,
    pub(super) check_replacement: bool,
}

impl From<SourceError> for ResolutionError {
    fn from(error: SourceError) -> Self {
        Self {
            error,
            check_replacement: false,
        }
    }
}

pub(super) fn resolve(
    keys: &Keys,
    schema: &ConfigSchema,
    id: &str,
    references: &References,
    permitted_env: Option<&CredentialEnvironment>,
    raw: &ConfigValues,
) -> Result<(ConfigValues, bool), ResolutionError> {
    let id = env_id(id, permitted_env.and_then(|env| env.namespace.as_deref()));
    let resolver = Resolver {
        keys,
        schema,
        id: &id,
        references,
        permitted_env: permitted_env.map(|env| &env.names),
        used_saved_key: Cell::new(false),
    };
    let mut result = raw.clone();
    let mut checked = HashSet::new();
    for field in &schema.fields {
        resolver.resolve_field(field, &mut result, &mut checked)?;
    }
    Ok((result, resolver.used_saved_key.get()))
}

struct Resolver<'a> {
    keys: &'a Keys,
    schema: &'a ConfigSchema,
    id: &'a str,
    references: &'a References,
    permitted_env: Option<&'a HashSet<String>>,
    used_saved_key: Cell<bool>,
}

impl Resolver<'_> {
    fn resolve_field(
        &self,
        field: &SchemaField,
        values: &mut ConfigValues,
        checked: &mut HashSet<String>,
    ) -> Result<(), ResolutionError> {
        if !checked.insert(field.key.clone()) {
            return Ok(());
        }
        if let Some(parent) = field
            .show_if
            .as_deref()
            .and_then(|key| self.schema.field(key))
        {
            self.resolve_field(parent, values, checked)?;
        }
        if !self.schema.is_active(field, values) {
            values.remove(&field.key);
            return Ok(());
        }
        if !matches!(field.kind, FieldKind::Secret) {
            return Ok(());
        }
        let supplied = values.remove(&field.key).filter(|value| !value.is_null());
        let candidate = match supplied {
            Some(Value::String(value)) if !value.trim().is_empty() => Some(value),
            Some(other) if !other.is_string() => {
                return Err(invalid(&field.key, "must be a credential string").into());
            }
            _ => load(
                self.keys,
                self.id,
                &field.key,
                self.references.get(&field.key).copied(),
                self.permitted_env,
                &self.used_saved_key,
            )?,
        };
        let Some(candidate) = candidate else {
            return if field.required {
                Err(ResolutionError {
                    error: needs_sign_in(self.id, &field.key, "needs a credential"),
                    check_replacement: true,
                })
            } else {
                Ok(())
            };
        };
        if candidate.trim().is_empty() {
            return Err(needs_sign_in(self.id, &field.key, "has an empty credential").into());
        }
        if candidate.len() > VALUE_LIMIT {
            return Err(invalid(&field.key, "must be at most 64 KiB").into());
        }
        field
            .check_secret_pattern(&candidate)
            .map_err(|issue| SourceError::InvalidConfiguration(vec![issue]))?;
        values.insert(field.key.clone(), Value::String(candidate));
        Ok(())
    }
}

fn load(
    keys: &Keys,
    id: &str,
    field: &str,
    reference: Option<Uuid>,
    permitted_env: Option<&HashSet<String>>,
    used_saved_key: &Cell<bool>,
) -> Result<Option<String>, ResolutionError> {
    let read_override = |name: &str| {
        if permitted_env.is_none_or(|permitted| permitted.contains(name)) {
            env::var_os(name)
        } else {
            None
        }
    };
    let name = env_key(id, field);
    if let Some(value) = read_override(&name) {
        return value
            .into_string()
            .map(Some)
            .map_err(|_| invalid(field, "environment override must be valid UTF-8").into());
    }
    if let Some(command) = read_override(&format!("{name}_COMMAND")) {
        let command: Vec<String> = command.to_str().and_then(|value| serde_json::from_str(value).ok())
            .filter(|args: &Vec<String>| args.first().is_some_and(|executable| !executable.is_empty()))
            .ok_or_else(|| invalid(field, "password command must be a JSON array containing an executable and its arguments"))?;
        return super::extension::password_output(command)
            .map(Some)
            .map_err(|()| {
                needs_sign_in(
                    id,
                    field,
                    "could not read a credential from the password command",
                )
                .into()
            });
    }
    let Some(reference) = reference else {
        return Ok(None);
    };
    keys.read(reference)
        .map(|value| {
            used_saved_key.set(true);
            Some(value)
        })
        .map_err(|error| ResolutionError {
            check_replacement: matches!(error, KeychainError::Missing | KeychainError::Failed),
            error: keychain_error(error, id, field),
        })
}

fn invalid(field: &str, message: &str) -> SourceError {
    SourceError::InvalidConfiguration(vec![FieldIssue::for_field(field, message)])
}

fn needs_sign_in(id: &str, field: &str, message: &str) -> SourceError {
    SourceError::Unauthenticated(format!(
        "{field} {message}. Enter it in Settings › Ticket sources, or set {} before running ticketd",
        env_key(id, field),
    ))
}

pub(super) fn keychain_error(error: KeychainError, id: &str, field: &str) -> SourceError {
    match error {
        KeychainError::Missing => needs_sign_in(id, field, "needs a credential"),
        other => SourceError::Unavailable(other.guidance().into()),
    }
}
