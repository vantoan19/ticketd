use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{DateTime, Utc};
use serde::Serialize;

use super::{
    GithubPullRequest, GithubPullRequestCheckStatus, GithubPullRequestReviewDecision, cache,
};
use crate::{
    Error, Workspace, embedded_attachments,
    source::github::{GithubConnector, PULL_REQUEST_HOST},
};

type Candidates = HashMap<Option<String>, HashMap<GithubPullRequest, HashSet<String>>>;

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// Each deadline represents one distinct PR that needs attention for the reason.
#[derive(Debug, Serialize)]
pub struct GithubPullRequestAttention {
    pub reference: String,
    pub checks_failed_until: Vec<DateTime<Utc>>,
    pub changes_requested_until: Vec<DateTime<Utc>>,
}

impl Workspace {
    /// Reads the device cache for the effective GitHub login of each ticket.
    /// Resolves and rechecks credentials locally through the GitHub CLI.
    pub fn ticket_pull_request_attention(
        &self,
        references: &[String],
    ) -> Result<Vec<GithubPullRequestAttention>, Error> {
        self.read_ticket_pull_request_attention(
            references,
            Utc::now(),
            &GithubConnector::for_pull_requests(),
        )
    }

    pub(crate) fn read_ticket_pull_request_attention(
        &self,
        references: &[String],
        now: DateTime<Utc>,
        github: &GithubConnector,
    ) -> Result<Vec<GithubPullRequestAttention>, Error> {
        if references.is_empty() {
            return Ok(Vec::new());
        }
        let references = serde_json::to_string(references)?;
        let (candidates, version) = self.read(|workspace| {
            Ok((
                workspace.pull_request_attention_candidates(&references)?,
                workspace.change_token()?,
            ))
        })?;
        if candidates.is_empty() {
            return Ok(Vec::new());
        }
        let Some(cache) = cache::open_existing(&self.connection)? else {
            return Ok(Vec::new());
        };
        let workspace_id = embedded_attachments::workspace_id(&self.connection)?;
        let mut rows = BTreeMap::new();
        let mut contributing_credentials = Vec::new();
        for (pin, pull_requests) in &candidates {
            let pin = pin.as_deref();
            let Ok((_, fingerprint)) = github.pull_request_credential(pin) else {
                continue;
            };
            let account = cache::AccountRef::new(&cache, &workspace_id, fingerprint);
            let credential = account.credential_state()?;
            if credential.revoked_at.is_some()
                || credential.hold(now).is_some()
                || github
                    .pull_request_retry_until(Some(&fingerprint))
                    .is_some()
            {
                continue;
            }
            let mut cached_by_key = account.get_many(pull_requests.keys(), pin)?;
            let mut contributes = false;
            for (key, tickets) in pull_requests {
                let cached = cached_by_key.remove(key).unwrap_or_default();
                let Some(observation) = cached.observation else {
                    continue;
                };
                let Some(deadline) = observation.fresh_until().filter(|deadline| *deadline > now)
                else {
                    continue;
                };
                if cached.problem.is_some() || cached.account_id.is_none() {
                    continue;
                }
                let failed = observation.checks.is_some_and(|checks| {
                    checks.status == GithubPullRequestCheckStatus::Failed
                        && checks.revision.is_some()
                });
                let requested = observation.review.is_some_and(|review| {
                    review.decision == GithubPullRequestReviewDecision::ChangesRequested
                });
                if !failed && !requested {
                    continue;
                }
                contributes = true;
                for reference in tickets {
                    let row = rows
                        .entry(reference)
                        .or_insert_with(|| GithubPullRequestAttention {
                            reference: reference.clone(),
                            checks_failed_until: Vec::new(),
                            changes_requested_until: Vec::new(),
                        });
                    if failed {
                        row.checks_failed_until.push(deadline);
                    }
                    if requested {
                        row.changes_requested_until.push(deadline);
                    }
                }
            }
            if contributes {
                contributing_credentials.push((pin, fingerprint));
            }
        }
        if contributing_credentials
            .into_iter()
            .any(|(pin, fingerprint)| !github.matches_pull_request_credential(pin, fingerprint))
        {
            return Ok(Vec::new());
        }
        // Check Workspace changes after the local credential rechecks to cover
        // pin changes, moves and evidence edits while they were in progress.
        if !rows.is_empty()
            && self.change_token()? != version
            && self.pull_request_attention_candidates(&references)? != candidates
        {
            return Ok(Vec::new());
        }
        Ok(rows
            .into_values()
            .map(|mut row| {
                row.checks_failed_until.sort_unstable();
                row.changes_requested_until.sort_unstable();
                row
            })
            .collect())
    }

    fn pull_request_attention_candidates(&self, references: &str) -> Result<Candidates, Error> {
        let mut statement = self.connection.prepare_cached(
            "SELECT ticket.reference, pin.login, evidence.value
             FROM tickets AS ticket JOIN evidence ON evidence.ticket_id = ticket.id
             LEFT JOIN github_project_logins AS pin
                    ON pin.project_id = ticket.project_id AND pin.host = ?2
             WHERE ticket.reference IN (SELECT value FROM json_each(?1))
               AND ticket.trashed = 0 AND evidence.kind = 'pull_request'",
        )?;
        let mut rows = statement.query([references, PULL_REQUEST_HOST])?;
        let mut candidates = Candidates::new();
        while let Some(row) = rows.next()? {
            let value: String = row.get(2)?;
            if let Some(key) = GithubPullRequest::from_url(&value) {
                let pin: Option<String> = row.get(1)?;
                candidates
                    .entry(pin.map(|pin| pin.to_ascii_lowercase()))
                    .or_default()
                    .entry(key)
                    .or_default()
                    .insert(row.get(0)?);
            }
        }
        Ok(candidates)
    }
}
