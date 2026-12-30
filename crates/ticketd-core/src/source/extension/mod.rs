//! Device-local development links and the process adapter.

mod add;
mod host;
mod logs;
mod process;
mod registry;
mod wire;

#[cfg(test)]
mod tests;

use crate::keys::Redactions;

use std::{borrow::Cow, collections::BTreeMap, sync::Arc};

use serde::de::DeserializeOwned;

use super::{
    Asking, CONTRACT_VERSION, Capability, ChoiceOption, ConfigValues, ConnectionCheck,
    Conversations, DiscoveryPage, ExternalIssue, ExternalRef, Facts, FetchedIssue, FieldIssue,
    FieldKind, New, PublicationCandidates, PublicationSearch, RefreshControl, SourceDescription,
    SourceError, SourceKey, TicketSource, Which, engine::verify_issue_timestamps,
};
use host::{Definition, Host};
use registry::Launch;
use wire::{Call, ConnectionParams, IssueParams};

pub use add::{
    AddError, ExtensionAction, FolderRefusal, PendingConsent, PendingExtensions,
    check_extension_folder,
};
pub(super) use process::password_output;
pub(super) use registry::{ApprovalRejection, ExtensionApprovals, RegistryApprovals};
pub use registry::{
    ExtensionConsent, ExtensionRegistry, ExtensionState, PreparedExtension, RegisteredExtension,
};
pub(crate) use registry::{RESERVED_IDS, inherited_env, valid_id};

/// The published JSON Schema generated from the types that encode and decode
/// messages on the process boundary.
pub fn contract_schema() -> schemars::Schema {
    wire::schema()
}

pub(super) fn reject_copied_credentials(
    schema: &super::ConfigSchema,
    resolved: &ConfigValues,
) -> Result<(), SourceError> {
    let redactions = Redactions::default();
    redactions.register(schema.fields.iter().filter_map(|field| {
        if matches!(field.kind, FieldKind::Secret) {
            resolved.get(&field.key).and_then(serde_json::Value::as_str)
        } else {
            None
        }
    }));
    for field in &schema.fields {
        if !matches!(field.kind, FieldKind::Secret)
            && schema.is_active(field, resolved)
            && resolved
                .get(&field.key)
                .is_some_and(|value| redactions.contains_secret(value))
        {
            return Err(SourceError::InvalidConfiguration(vec![
                FieldIssue::for_field(
                    &field.key,
                    "contains a credential; enter it in its credential field",
                ),
            ]));
        }
    }
    Ok(())
}

struct ExtensionSource {
    definition: Definition,
    description: SourceDescription,
    host: Arc<Host>,
}

impl ExtensionSource {
    fn request<'a, T: DeserializeOwned>(
        &self,
        by: Asking<'a>,
        call: impl FnOnce(ConnectionParams<'a>) -> Call<'a>,
        send: Option<super::publication::PublicationSend>,
    ) -> Result<T, SourceError> {
        if let Some(refresh) = by.refresh {
            refresh.check()?;
        }
        self.request_with_keys(by, by.connection.keys()?, call, send)
    }

    fn request_with_keys<'a, T: DeserializeOwned>(
        &self,
        by: Asking<'a>,
        keys: &BTreeMap<String, SourceKey>,
        call: impl FnOnce(ConnectionParams<'a>) -> Call<'a>,
        send: Option<super::publication::PublicationSend>,
    ) -> Result<T, SourceError> {
        if let Some(refresh) = by.refresh {
            refresh.check()?;
        }
        let id = by.connection.id.as_deref().ok_or_else(|| {
            SourceError::Protocol("a source extension operation requires a connection ID".into())
        })?;
        // Contract 2 carries the active secrets alongside ordinary settings.
        // Recombine them only for this request, registering them for redaction.
        let mut config = by.settings.clone();
        for (field, key) in keys {
            config.insert(field.clone(), key.expose().into());
        }
        let call = call(ConnectionParams {
            connection_id: id.into(),
            config: Cow::Owned(config),
        });
        self.host.call_controlled(
            &self.definition,
            Some(id),
            call,
            by.refresh,
            &keys.values().map(|key| key.expose()).collect::<Vec<_>>(),
            send,
        )
    }

    fn read<'a, T: DeserializeOwned>(
        &self,
        by: Asking<'a>,
        call: impl Fn(ConnectionParams<'a>) -> Call<'a>,
    ) -> Result<T, SourceError> {
        let error = match self.request(by, &call, None) {
            Err(error @ SourceError::Unauthenticated(_)) => error,
            result => return result,
        };
        let Some(replacement) = by.connection.after_provider_refusal()? else {
            return Err(error);
        };
        let account: ConnectionCheck =
            self.request_with_keys(by, replacement.values(), Call::CheckConnection, None)?;
        by.connection
            .accept_replacement(replacement, &account.connection)?;
        self.request(by, call, None)
    }
}

impl TicketSource for ExtensionSource {
    fn facts(&self, _: &ConfigValues) -> Facts {
        Facts {
            description: self.description.clone(),
            site: None,
            repository_host: None,
        }
    }

    fn account(&self, by: Asking<'_>, saving: bool) -> Result<ConnectionCheck, SourceError> {
        if saving {
            let issues: Vec<FieldIssue> = self.request(by, Call::Validate, None)?;
            if !issues.is_empty() {
                return Err(SourceError::InvalidConfiguration(issues));
            }
        }
        let error = match self.request(by, Call::CheckConnection, by.publication_preflight.cloned())
        {
            Err(error @ SourceError::Unauthenticated(_)) => error,
            result => return result,
        };
        let Some(replacement) = by.connection.after_provider_refusal()? else {
            return Err(error);
        };
        let checked: ConnectionCheck = self.request_with_keys(
            by,
            replacement.values(),
            Call::CheckConnection,
            by.publication_preflight.cloned(),
        )?;
        by.connection
            .accept_replacement(replacement, &checked.connection)?;
        Ok(checked)
    }

    fn choices(
        &self,
        by: Asking<'_>,
        field: &str,
        typed: &str,
    ) -> Result<Vec<ChoiceOption>, SourceError> {
        self.request(
            by,
            |connection| Call::Options {
                connection,
                field: field.into(),
                query: typed.into(),
            },
            None,
        )
    }

    fn list(
        &self,
        by: Asking<'_>,
        page: Option<&str>,
        size: usize,
    ) -> Result<DiscoveryPage, SourceError> {
        let page: DiscoveryPage = self.read(by, |connection| Call::Discover {
            connection,
            cursor: page.map(Cow::Borrowed),
            page_size: size,
        })?;
        for issue in &page.issues {
            verify_issue_timestamps(issue, true)?;
        }
        Ok(page)
    }

    fn get(&self, by: Asking<'_>, which: Which<'_>) -> Result<FetchedIssue, SourceError> {
        let issue = match which {
            Which::Known(reference) => self.read(by, |connection| {
                Call::Fetch(IssueParams {
                    connection,
                    reference: Cow::Borrowed(reference),
                })
            }),
            Which::Named { place, text } => self.request(
                by,
                |connection| Call::Locate {
                    connection,
                    destination: place.into(),
                    text: text.into(),
                },
                None,
            ),
        }?;
        verify_issue_timestamps(&issue, true)?;
        Ok(issue.into())
    }

    fn conversations<'a>(&'a self, by: Asking<'a>, of: &'a [&'a ExternalRef]) -> Conversations<'a> {
        Box::new(of.iter().map(move |reference| {
            self.read(by, |connection| {
                Call::Conversation(IssueParams {
                    connection,
                    reference: Cow::Borrowed(reference),
                })
            })
        }))
    }

    fn create(&self, by: Asking<'_>, new: New<'_>) -> Result<ExternalIssue, SourceError> {
        let issue = self.request(
            by,
            |connection| Call::Publish {
                connection,
                request: Cow::Borrowed(new.request),
            },
            Some(super::publication::PublicationSend {
                deadline: new.until,
                fence: new.fence.cloned(),
            }),
        )?;
        verify_issue_timestamps(&issue, true)?;
        Ok(issue)
    }

    fn recent(
        &self,
        by: Asking<'_>,
        lost: &PublicationSearch,
    ) -> Result<PublicationCandidates, SourceError> {
        let candidates: PublicationCandidates = self.request(
            by,
            |connection| Call::FindPublished {
                connection,
                search: Cow::Borrowed(lost),
            },
            None,
        )?;
        for issue in candidates.matches.iter().chain(&candidates.recent) {
            verify_issue_timestamps(issue, true)?;
        }
        Ok(candidates)
    }
}

fn redact_fields(redactions: &Redactions, fields: &mut [FieldIssue]) {
    for field in fields {
        field.message = redactions.text(&field.message);
        if let Some(key) = &mut field.field {
            *key = redactions.text(key);
        }
    }
}
