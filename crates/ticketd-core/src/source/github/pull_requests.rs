use chrono::Utc;
use serde::Deserialize;

use crate::{GithubPullRequest, GithubPullRequestObservation, GithubPullRequestState};

use super::{
    Api, ConnectionInfo, Connector, DEFAULT_API_URL, GithubConnector, SourceError,
    explicit_api_url, response_json, transport,
};

pub(crate) const HOST: &str = "github.com";

impl GithubConnector {
    pub(crate) fn for_pull_requests() -> Self {
        // The linked URL selects github.com, regardless of GH_HOST. Debug
        // builds also support the existing loopback API fixture.
        let api_url = explicit_api_url()
            .filter(|url| url::Url::parse(url).is_ok_and(|url| transport::is_debug_loopback(&url)))
            .unwrap_or_else(|| DEFAULT_API_URL.into());
        let mut connector = Self::using_api(api_url, Api::system());
        connector.web_site = Some(HOST.into());
        connector
    }

    pub(crate) fn pull_request_credential(
        &self,
        login: Option<&str>,
    ) -> Result<(Self, [u8; 32]), SourceError> {
        let api = self
            .api
            .as_ref()
            .ok_or_else(|| SourceError::Protocol("the GitHub transport is unavailable".into()))?
            .for_account(login)
            .for_workflow(HOST)?;
        let fingerprint = api
            .credential_fingerprint()
            .ok_or_else(super::missing_credential)?;
        let mut scoped = Self::using_api(self.api_url.clone(), api);
        scoped.web_site = Some(HOST.into());
        Ok((scoped, fingerprint))
    }

    pub(crate) fn verify_pull_request_account(
        &self,
        login: Option<&str>,
    ) -> Result<ConnectionInfo, SourceError> {
        let config = super::super::github_integration::host_configuration(HOST, login);
        Ok(self.check_connection(&config)?.connection)
    }

    pub(crate) fn read_pull_request(
        &self,
        key: &GithubPullRequest,
    ) -> Result<GithubPullRequestObservation, SourceError> {
        let url = format!(
            "{}/repos/{}/pulls/{}",
            self.api_url, key.repository, key.number
        );
        let response = self.get(&url, "the pull request")?;
        let pr: PullRequestResponse =
            serde_json::from_value(response_json(&response)?).map_err(|_| {
                SourceError::Protocol("GitHub returned an incomplete pull request".into())
            })?;
        let (state, ended_at) = match pr.state {
            PullRequestState::Open if pr.draft => (GithubPullRequestState::Draft, None),
            PullRequestState::Open => (GithubPullRequestState::Open, None),
            PullRequestState::Closed if pr.merged => (GithubPullRequestState::Merged, pr.merged_at),
            PullRequestState::Closed => (GithubPullRequestState::Closed, pr.closed_at),
        };
        Ok(GithubPullRequestObservation {
            title: pr.title,
            state,
            ended_at,
            last_checked_at: Utc::now(),
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum PullRequestState {
    Open,
    Closed,
}

#[derive(Deserialize)]
struct PullRequestResponse {
    title: String,
    state: PullRequestState,
    #[serde(default)]
    draft: bool,
    merged: bool,
    merged_at: Option<chrono::DateTime<Utc>>,
    closed_at: Option<chrono::DateTime<Utc>>,
}
