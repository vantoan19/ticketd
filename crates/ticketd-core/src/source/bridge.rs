//! Transitional adapter for GitHub, Contract 2 and existing test fixtures.
//! Their scoped adapters still own credential resolution and draft validation.

use std::{collections::HashSet, sync::Arc};

use super::{
    Asking, ChoiceOption, ConfigValues, ConnectionCheck, Conversation, Conversations,
    DiscoveryPage, DiscoveryRequest, ExternalIssue, ExternalRef, Facts, FetchedIssue, New,
    Publication, PublicationCandidates, PublicationSearch, SourceAdapter, SourceDescription,
    SourceError, TicketSource, Which,
};

#[derive(Clone)]
pub(super) struct Bridge(pub Arc<dyn SourceAdapter>);

impl Bridge {
    fn publication(&self) -> Result<&dyn Publication, SourceError> {
        self.0
            .publication()
            .ok_or(SourceError::Unsupported("publishing"))
    }
}

impl TicketSource for Bridge {
    fn facts(&self, _: &ConfigValues) -> Facts {
        Facts {
            description: SourceDescription {
                descriptor: self.0.descriptor(),
                presentation: self.0.presentation(),
            },
            site: self.0.effective_site(),
            repository_host: self
                .0
                .issue_site()
                .map(super::github::site_host)
                .map(str::to_owned),
        }
    }

    fn account(&self, by: Asking<'_>, _: bool) -> Result<ConnectionCheck, SourceError> {
        self.0.check_connection(by.settings)
    }

    fn choices(
        &self,
        by: Asking<'_>,
        field: &str,
        typed: &str,
    ) -> Result<Vec<ChoiceOption>, SourceError> {
        self.0.options(field, typed, by.settings)
    }

    fn list(
        &self,
        by: Asking<'_>,
        page: Option<&str>,
        size: usize,
    ) -> Result<DiscoveryPage, SourceError> {
        self.0.discover(DiscoveryRequest {
            config: by.settings,
            cursor: page,
            page_size: size,
        })
    }

    fn get(&self, by: Asking<'_>, which: Which<'_>) -> Result<FetchedIssue, SourceError> {
        match which {
            Which::Known(issue) => self.0.fetch_tracked(by.settings, issue),
            Which::Named { place, text } => self
                .publication()?
                .locate(by.settings, place, text)
                .map(Into::into),
        }
    }

    fn conversations<'a>(&'a self, by: Asking<'a>, of: &'a [&'a ExternalRef]) -> Conversations<'a> {
        const BATCH_SIZE: usize = 25;
        Box::new(of.chunks(BATCH_SIZE).flat_map(move |batch| {
            let empty: HashSet<_> = self.0.empty_conversations(batch).into_iter().collect();
            batch.iter().map(move |issue| {
                if let Some(refresh) = by.refresh {
                    refresh.check()?;
                }
                if empty.contains(&issue.identity) {
                    Ok(Conversation::default())
                } else {
                    self.0.conversation(by.settings, issue)
                }
            })
        }))
    }

    fn create(&self, by: Asking<'_>, new: New<'_>) -> Result<ExternalIssue, SourceError> {
        match new.until {
            Some(until) => self
                .publication()?
                .publish_before(by.settings, new.request, until),
            None => self.publication()?.publish(by.settings, new.request),
        }
    }

    fn recent(
        &self,
        by: Asking<'_>,
        lost: &PublicationSearch,
    ) -> Result<PublicationCandidates, SourceError> {
        self.publication()?.find_published(by.settings, lost)
    }
}
