//! The built-in GitHub Issues adapter.
//!
//! It translates GitHub's API into the neutral adapter contract. It
//! uses the person's own GitHub credential and permissions, sends nothing
//! ticketd-specific to GitHub, and never touches the workspace database.

mod api;
mod credentials;
mod gh;
mod pull_request_changes;
mod pull_requests;
pub(crate) use pull_requests::HOST as PULL_REQUEST_HOST;
mod transport;

pub(crate) use api::RequestError;
use api::{Api, Operation};
#[cfg(test)]
use credentials::CredentialSource;
#[cfg(test)]
use transport::{HttpRequest, HttpTransport};
use transport::{HttpResponse, Method};

use serde_json::Value;

use super::{
    Asking, Conversations, Facts, FieldPresentation, IssueName, New, PullRequestLink,
    RefreshControl, SignInGuidance, SourceDescription, SourcePresentation, SummaryPart,
    TargetPresentation, TicketSource, Which,
    contract::{
        CONTRACT_VERSION, Capability, ConnectionCheck, ConnectionInfo, Conversation,
        DerivedConfiguration, DestinationRules, DestinationValidation, DiscoveryPage,
        ExternalComment, ExternalEvent, ExternalEventKind, ExternalIdentity, ExternalIssue,
        ExternalRef, ExternalState, FetchedIssue, PublicationCandidates, PublicationSearch,
        PublishRequest, SkippedPartition, SourceDescriptor, SourceError, StateCategory,
        check_publication_deadline,
    },
    schema::{
        ChoiceOption, ConfigSchema, ConfigValues, FieldIssue, FieldKind, FieldPattern,
        OptionSource, SchemaField, ValueFormat,
    },
};

pub(crate) const PROVIDER: &str = "github";
/// What people call this provider.
pub(crate) const DISPLAY_NAME: &str = "GitHub";
pub(super) const SITE_CONFIG: &str = "github_site";
pub(crate) use gh::NOT_INSTALLED as GH_NOT_INSTALLED;
pub(super) use gh::sign_in;
const DEFAULT_API_URL: &str = "https://api.github.com";
/// Overrides the API address, for GitHub Enterprise or a test server.
pub(crate) const API_URL_VARIABLE: &str = "TICKETD_GITHUB_API_URL";
const MAX_REDIRECTS: usize = 3;
const OPTION_PAGES: usize = 5;
const LABEL_REPOSITORIES: usize = 5;
/// Pages (of 100) read for one issue's comments or events before giving up.
const CONVERSATION_PAGES: usize = 50;
const CONVERSATION_BATCH_SIZE: usize = 25;
const CONVERSATION_WORKERS: usize = 4;
/// Pages (of 100) read when looking for a publication's issue before giving up.
const SEARCH_PAGES: usize = 5;

#[derive(Default)]
pub(super) struct Workflow {
    shared: bool,
    source: std::sync::OnceLock<Box<GithubSource>>,
}

impl Workflow {
    pub(super) fn shared() -> Self {
        Self {
            shared: true,
            ..Self::default()
        }
    }
}

pub(crate) struct GithubSource {
    api_url: String,
    web_site: Option<String>,
    api: Option<Api>,
    #[cfg(test)]
    fixture: Option<(Box<dyn HttpTransport>, Box<dyn CredentialSource>)>,
}

impl GithubSource {
    /// The application uses the active GitHub CLI account for its configured host.
    pub(crate) fn ambient() -> Self {
        Self::using_api(
            configured_api_url().unwrap_or_else(|| DEFAULT_API_URL.to_owned()),
            Api::system(),
        )
    }

    fn using_api(api_url: String, api: Api) -> Self {
        Self {
            web_site: url::Url::parse(&api_url).ok().as_ref().and_then(web_site),
            api_url,
            api: Some(api),
            #[cfg(test)]
            fixture: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn new(
        api_url: impl Into<String>,
        transport: Box<dyn HttpTransport>,
        credentials: Box<dyn CredentialSource>,
    ) -> Self {
        let api_url = api_url.into().trim_end_matches('/').to_owned();
        let web_site = url::Url::parse(&api_url).ok().as_ref().and_then(web_site);
        Self {
            api_url,
            web_site,
            api: None,
            fixture: Some((transport, credentials)),
        }
    }

    fn gh_host(&self) -> Result<&str, SourceError> {
        self.api_base_url()?;
        self.web_site
            .as_deref()
            .map(site_host)
            .filter(|host| !host.is_empty())
            .ok_or_else(|| {
                SourceError::InvalidConfiguration(vec![FieldIssue::for_field(
                    API_URL_VARIABLE,
                    "must identify a GitHub host",
                )])
            })
    }

    fn validate_api_endpoint(&self, endpoint: &str) -> Result<url::Url, SourceError> {
        let base = self.api_base_url()?;
        let path_prefix = format!("{}/", base.path().trim_end_matches('/'));
        url::Url::parse(endpoint)
            .ok()
            .filter(|url| {
                url.origin() == base.origin()
                    && url.username().is_empty()
                    && url.password().is_none()
                    && url.fragment().is_none()
                    && (url.path().starts_with(&path_prefix) || endpoint == self.graphql_url())
            })
            .ok_or_else(|| {
                SourceError::Protocol("the source referred to an address outside its API".into())
            })
    }

    fn api_base_url(&self) -> Result<url::Url, SourceError> {
        url::Url::parse(&self.api_url)
            .ok()
            .filter(credential_may_travel)
            .ok_or_else(|| {
                SourceError::InvalidConfiguration(vec![FieldIssue::for_field(
                    API_URL_VARIABLE,
                    "must be an https API address without credentials, a query, or a fragment",
                )])
            })
    }

    fn raw_request(
        &self,
        operation: Operation,
        url: &str,
        body: Option<&[u8]>,
        deadline: Option<std::time::Instant>,
    ) -> Result<HttpResponse, RequestError> {
        let url = self.validate_api_endpoint(url)?;
        if let Some(api) = &self.api {
            return api.request(self.gh_host()?, url.as_str(), operation, body, deadline);
        }
        #[cfg(test)]
        if let Some((transport, credentials)) = &self.fixture {
            let token = credentials.token().ok_or_else(missing_credential)?;
            let request = HttpRequest {
                method: if body.is_some() {
                    Method::Post
                } else {
                    Method::Get
                },
                url: url.to_string(),
                headers: request_headers(&token, body.is_some()),
                body: body.map(<[u8]>::to_vec),
            };
            check_publication_deadline(deadline)?;
            return transport.send(&request, std::time::Duration::from_secs(30)).map_err(|error| {
                let error = if operation == Operation::Write && error.before_send {
                    SourceError::NotSent(format!("could not reach GitHub, so nothing was sent: {error}"))
                } else if operation == Operation::Write {
                    SourceError::Unavailable(format!(
                        "GitHub did not answer, so the issue may or may not have been created: {error}"
                    ))
                } else {
                    SourceError::Unavailable(format!("could not reach GitHub: {error}"))
                };
                error.into()
            });
        }
        Err(SourceError::Protocol("the GitHub transport is unavailable".into()).into())
    }

    fn site(&self) -> String {
        site_of(&self.api_url)
    }

    fn issue_identity(&self, id: u64) -> Result<ExternalIdentity, SourceError> {
        let host = self
            .web_site
            .as_deref()
            .ok_or_else(|| SourceError::Protocol("the GitHub API has no valid host".into()))?;
        Ok(ExternalIdentity {
            provider: PROVIDER.into(),
            id: issue_id(&id.to_string(), host),
        })
    }

    fn check_issue_host(&self, reference: &ExternalRef) -> Result<(), SourceError> {
        let host = issue_id_site(&reference.identity.id);
        if let (Some(host), Some(configured)) = (host, self.web_site.as_deref()) {
            if host == configured {
                return Ok(());
            }
            return Err(SourceError::NotFound(format!(
                "{} belongs to GitHub host {host}; the current source uses {configured}",
                reference.locator
            )));
        }
        Err(SourceError::NotFound(format!(
            "the GitHub host of {} could not be identified",
            reference.locator
        )))
    }

    fn schema() -> ConfigSchema {
        ConfigSchema {
            fields: vec![
                SchemaField {
                    key: "repositories".into(),
                    label: "Repositories".into(),
                    help: Some("Issues from these repositories are discovered, and tickets can be published only to them. Type owner/name, then press Enter.".into()),
                    required: true,
                    placeholder: Some("e.g. acme/billing-api".into()),
                    pattern: None,
                    advanced: false,
                    show_if: None,
                    kind: FieldKind::MultiSelect {
                        options: OptionSource::Dynamic { depends_on: vec![] },
                        allow_custom: true,
                        min_items: 1,
                        max_items: 25,
                        format: Some(ValueFormat::OwnerName),
                    },
                },
                SchemaField {
                    key: "assignee".into(),
                    label: "Assignee".into(),
                    help: Some(
                        "Only issues assigned to this GitHub user. Leave empty for any assignee."
                            .into(),
                    ),
                    required: false,
                    placeholder: Some("e.g. octocat".into()),
                    pattern: Some(FieldPattern {
                        regex: "^(?:@me|[A-Za-z0-9](?:[A-Za-z0-9-]{0,37}[A-Za-z0-9])?)$".into(),
                        message: "must be a username of letters, digits and hyphens".into(),
                    }),
                    advanced: false,
                    show_if: None,
                    kind: FieldKind::Text { format: None },
                },
                SchemaField {
                    key: "labels".into(),
                    label: "Labels".into(),
                    help: Some(
                        "Only issues that have every one of these labels. Leave empty for any."
                            .into(),
                    ),
                    required: false,
                    placeholder: Some("e.g. bug, payments".into()),
                    pattern: None,
                    advanced: false,
                    show_if: None,
                    kind: FieldKind::MultiSelect {
                        options: OptionSource::Dynamic {
                            depends_on: vec!["repositories".into()],
                        },
                        allow_custom: true,
                        min_items: 0,
                        max_items: 10,
                        format: None,
                    },
                },
                SchemaField {
                    key: "account".into(),
                    label: "GitHub CLI account".into(),
                    help: Some("Choose a username already signed in with gh. Leave empty to use the active account.".into()),
                    required: false,
                    placeholder: Some("e.g. octocat".into()),
                    pattern: None,
                    advanced: true,
                    show_if: None,
                    kind: FieldKind::Text { format: Some(ValueFormat::Handle) },
                },
            ],
        }
    }

    /// Sends an authenticated GET and maps failures to [`SourceError`].
    /// `subject` names what was requested, for a useful not-found message.
    fn http_get(&self, url: &str, subject: &str) -> Result<HttpResponse, SourceError> {
        self.send(Method::Get, url, None, subject)
            .map(|(response, _)| response)
            .map_err(SourceError::from)
    }

    fn send(
        &self,
        method: Method,
        url: &str,
        body: Option<Vec<u8>>,
        subject: &str,
    ) -> Result<(HttpResponse, Option<String>), RequestError> {
        let mut url = url.to_owned();
        let mut permanent_issue_redirect =
            method == Method::Get && self.issue_api_locator(&url).is_some();
        for redirects in 0..=MAX_REDIRECTS {
            let operation = if method == Method::Post {
                Operation::GraphQl
            } else {
                Operation::Read
            };
            let response = self.raw_request(operation, &url, body.as_deref(), None)?;
            if method == Method::Get && matches!(response.status, 301 | 302 | 303 | 307 | 308) {
                let location = response
                    .header("location")
                    .ok_or_else(|| SourceError::Protocol("a redirect had no destination".into()))?;
                url = url::Url::parse(&url)
                    .and_then(|base| base.join(location))
                    .map_err(|_| {
                        SourceError::Protocol("a redirect had an invalid destination".into())
                    })?
                    .to_string();
                permanent_issue_redirect &=
                    matches!(response.status, 301 | 308) && self.issue_api_locator(&url).is_some();
                continue;
            }
            let target = (redirects > 0 && permanent_issue_redirect && response.status == 200)
                .then_some(url);
            return Ok((classify(response, subject)?, target));
        }
        Err(SourceError::Protocol("too many redirects".into()).into())
    }

    fn user_connection(&self, config: &ConfigValues) -> Result<ConnectionInfo, RequestError> {
        let (response, _) = self.send(
            Method::Get,
            &format!("{}/user", self.api_url),
            None,
            "the signed-in GitHub user",
        )?;
        let user = response_json(&response)?;
        let tracker_time = response_date(&response)
            .map(|time| time.to_rfc3339_opts(chrono::SecondsFormat::Secs, true));
        let account = user
            .get("login")
            .and_then(Value::as_str)
            .ok_or_else(|| SourceError::Protocol("the user has no login".into()))?;
        if config
            .get("account")
            .and_then(Value::as_str)
            .is_some_and(|expected| {
                !expected.trim().is_empty() && !expected.trim().eq_ignore_ascii_case(account)
            })
        {
            return Err(SourceError::Unauthenticated(
                "the GitHub credential belongs to a different account".into(),
            )
            .into());
        }
        Ok(ConnectionInfo {
            account: account.to_owned(),
            account_id: Some(format!(
                "id:{}",
                user_database_id(&user)
                    .ok_or_else(|| SourceError::Protocol("the user has no valid ID".into()))?
            )),
            site: self.site(),
            tracker_time,
            publication_requires_tracker_time: false,
        })
    }

    /// Creates an issue. A POST is never repeated or redirected: whether the
    /// first one took effect is the caller's question, so any answer other than
    /// a definite refusal or a readable 201 leaves creation unproven.
    fn create_issue(
        &self,
        repository: &str,
        request: &PublishRequest,
        deadline: Option<std::time::Instant>,
    ) -> Result<ExternalIssue, SourceError> {
        require_repository(repository)?;
        let body = serde_json::json!({ "title": request.title, "body": request.body }).to_string();
        check_publication_deadline(deadline)?;
        let response = self.raw_request(
            Operation::Write,
            &format!("{}/repos/{}/issues", self.api_url, encode_path(repository)),
            Some(body.as_bytes()),
            deadline,
        )?;
        if response.status == 201 {
            let value: Value = serde_json::from_slice(&response.body).map_err(|_| {
                SourceError::Protocol("GitHub created the issue but the answer is not JSON".into())
            })?;
            return translate_issue(self, &value, repository)?
                .ok_or_else(|| SourceError::Protocol("GitHub's answer was not an issue".into()));
        }
        let subject = format!("creating an issue in {repository}");
        match response.status {
            // The request was understood and declined (validation, issues
            // disabled, gone): the shared classification would call these protocol errors.
            status @ (400 | 405 | 410 | 422) => Err(SourceError::Rejected(format!(
                "GitHub refused {subject}; check that issues are enabled and the ticket content is accepted"
            ))
            .with_detail(format_args!("HTTP {status}"))),
            status @ 300..=399 => Err(SourceError::Protocol(
                "GitHub redirected the publication. Check whether it created the issue before sending again.".into(),
            ).with_detail(format_args!("HTTP {status}"))),
            // Other 2xx and server errors also leave the outcome uncertain.
            _ => match classify(response, &subject) {
                Ok(_) => Err(SourceError::Protocol(
                    "GitHub answered the new issue with an unexpected success status".into(),
                )),
                Err(error) => Err(error),
            },
        }
    }

    /// GitHub Enterprise Server serves GraphQL beside, not under, its REST root.
    fn graphql_url(&self) -> String {
        match self.api_url.strip_suffix("/api/v3") {
            Some(host) => format!("{host}/api/graphql"),
            None => format!("{}/graphql", self.api_url),
        }
    }

    /// The canonical issue a duplicate was marked as a duplicate of.
    ///
    /// GitHub's REST issue payload and its timeline `marked_as_duplicate` event do
    /// not name the canonical issue; only GraphQL does. Closing as "duplicate of #N"
    /// records it on this issue's own `ClosedEvent.duplicateOf`; marking records it
    /// on `MarkedAsDuplicateEvent.canonical`, which a timeline also shows on the
    /// canonical issue, so only marked events whose `duplicate` is this issue count.
    /// The latest event wins, and a later `UnmarkedAsDuplicateEvent` withdraws the
    /// target. Anything unavailable (no access, an error, a pull
    /// request as canonical) is "not supplied", never a failure of the fetch.
    fn canonical_of(&self, repository: &str, number: &str, id: u64) -> Canonical {
        self.look_up_canonical(repository, number, id)
            .unwrap_or(Canonical::NotSupplied)
    }

    fn look_up_canonical(&self, repository: &str, number: &str, id: u64) -> Option<Canonical> {
        let (owner, name) = repository.split_once('/')?;
        let body = serde_json::json!({
            "query": CANONICAL_QUERY,
            "variables": {"owner": owner, "name": name, "number": number.parse::<u64>().ok()?},
        })
        .to_string()
        .into_bytes();
        let (response, _) = self
            .send(
                Method::Post,
                &self.graphql_url(),
                Some(body),
                "duplicate timeline",
            )
            .ok()?;
        let value: Value = serde_json::from_slice(&response.body).ok()?;
        let nodes = value
            .pointer("/data/repository/issue/timelineItems/nodes")?
            .as_array()?;
        let mut target = Canonical::NotSupplied;
        for node in nodes {
            // Closing as "duplicate of #N" records the canonical on this issue's own
            // closed event; the marked event then appears only on the canonical's
            // timeline. A closure that names no issue leaves an earlier mark standing.
            if node.get("__typename").and_then(Value::as_str) == Some("ClosedEvent") {
                if let Some((reference, url)) = node
                    .get("duplicateOf")
                    .and_then(|issue| canonical_reference(self, issue))
                {
                    target = Canonical::Named { reference, url };
                }
                continue;
            }
            if node
                .pointer("/duplicate/databaseId")
                .and_then(Value::as_u64)
                != Some(id)
            {
                continue;
            }
            target = match node.get("__typename").and_then(Value::as_str) {
                Some("MarkedAsDuplicateEvent") => canonical_reference(self, node.get("canonical")?)
                    .map_or(Canonical::NotSupplied, |(reference, url)| {
                        Canonical::Named { reference, url }
                    }),
                // A definite withdrawal, not a missing answer.
                Some("UnmarkedAsDuplicateEvent") => Canonical::Withdrawn,
                _ => continue,
            };
        }
        Some(target)
    }

    fn issue_api_locator(&self, url: &str) -> Option<String> {
        let url = self.validate_api_endpoint(url).ok()?;
        let base = self.api_base_url().ok()?;
        let path = url
            .path()
            .strip_prefix(base.path().trim_end_matches('/'))?
            .strip_prefix("/repos/")?;
        if url.query().is_some() {
            return None;
        }
        let (repository, number) = path.rsplit_once("/issues/")?;
        let locator = format!("{repository}#{number}");
        split_locator(&locator).ok()?;
        if repository.split('/').any(|part| matches!(part, "." | ".."))
            || number.parse::<u64>().ok()? == 0
        {
            return None;
        }
        Some(locator)
    }

    fn json(&self, url: &str, subject: &str) -> Result<(Value, Option<String>), SourceError> {
        let response = self.http_get(url, subject)?;
        json_page(&response)
    }

    fn repository_options_page(&self, url: &str) -> Result<(Value, Option<String>), SourceError> {
        const SUBJECT: &str = "the list of your repositories";
        url.strip_prefix(&self.api_url)
            .and_then(|path| path.strip_prefix('/'))
            .filter(|path| *path == "user/repos" || path.starts_with("user/repos?"))
            .ok_or_else(|| {
                SourceError::Protocol(
                    "the repository list referred to an unexpected next page".into(),
                )
            })?;
        self.json(url, SUBJECT)
    }

    fn repositories(config: &ConfigValues) -> Vec<String> {
        strings(config.get("repositories"))
    }

    fn api_url_for(&self, settings: &ConfigValues) -> std::borrow::Cow<'_, str> {
        match settings.get(SITE_CONFIG).and_then(Value::as_str) {
            Some(site) if self.api.is_some() && self.web_site.as_deref() != Some(site) => {
                api_url_for_host(site).into()
            }
            _ => self.api_url.as_str().into(),
        }
    }

    fn workflow<'a>(&'a self, by: Asking<'a>) -> Result<&'a Self, SourceError> {
        let Some(api) = &self.api else {
            return Ok(self);
        };
        let session = &by.github.source;
        if let Some(source) = session.get() {
            return Ok(source);
        }
        // The connection pins the host and login even when a check omits a
        // saved login to verify a renamed account by its stable database ID.
        let settings = &by.connection.settings;
        let account = configured_account(settings).or_else(|| configured_account(by.settings));
        let mut source = Self::using_api(
            self.api_url_for(settings).into_owned(),
            api.for_account(account),
        );
        // An incomplete picker may make no requests. Leave the active login
        // lazy unless it must be shared across the workflow.
        if (by.github.shared || account.is_some())
            && let Some(api) = &source.api
        {
            source.api = Some(api.for_workflow(source.gh_host()?)?);
        }
        Ok(session.get_or_init(|| Box::new(source)))
    }

    fn descriptor() -> SourceDescriptor {
        SourceDescriptor {
            provider: PROVIDER.into(),
            name: DISPLAY_NAME.into(),
            contract_version: CONTRACT_VERSION,
            capabilities: vec![
                Capability::Discover,
                Capability::Fetch,
                Capability::Comments,
                Capability::Publish,
            ],
            schema: Self::schema(),
        }
    }

    fn presentation(api_url: &str) -> SourcePresentation {
        SourcePresentation {
            icon_svg: Some(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor"><path d="M12 .297c-6.63 0-12 5.373-12 12 0 5.303 3.438 9.8 8.205 11.385.6.113.82-.258.82-.577 0-.285-.01-1.04-.015-2.04-3.338.724-4.042-1.61-4.042-1.61C4.422 18.07 3.633 17.7 3.633 17.7c-1.087-.744.084-.729.084-.729 1.205.084 1.838 1.236 1.838 1.236 1.07 1.835 2.809 1.305 3.495.998.108-.776.417-1.305.76-1.605-2.665-.3-5.466-1.332-5.466-5.93 0-1.31.465-2.38 1.235-3.22-.135-.303-.54-1.523.105-3.176 0 0 1.005-.322 3.3 1.23.96-.267 1.98-.399 3-.405 1.02.006 2.04.138 3 .405 2.28-1.552 3.285-1.23 3.285-1.23.645 1.653.24 2.873.12 3.176.765.84 1.23 1.91 1.23 3.22 0 4.61-2.805 5.625-5.475 5.92.42.36.81 1.096.81 2.22 0 1.606-.015 2.896-.015 3.286 0 .315.21.69.825.57C20.565 22.092 24 17.592 24 12.297c0-6.627-5.373-12-12-12"/></svg>"#.into()),
            issue_name: IssueName {
                separator: "#".into(),
                separator_in_number: true,
                place_separator: Some("/".into()),
            },
            sign_in: SignInGuidance {
                terminal_hint: Some("For scripts, the GitHub CLI reads GH_TOKEN or GH_ENTERPRISE_TOKEN.".into()),
                desktop_hint: Some("Then choose Check connection in Settings › Ticket sources.".into()),
                desktop_instruction: Some("Run “gh auth login” in a terminal, then choose Check connection.".into()),
            },
            fields: [
                ("repositories".into(), FieldPresentation {
                    placeholder: Some("e.g. acme/billing-api".into()),
                    additional_placeholder: Some("Add another repository".into()),
                }),
                ("assignee".into(), FieldPresentation {
                    placeholder: Some("e.g. octocat".into()),
                    additional_placeholder: None,
                }),
                ("labels".into(), FieldPresentation {
                    placeholder: Some("e.g. bug, payments".into()),
                    additional_placeholder: None,
                }),
            ].into(),
            target: Some(TargetPresentation {
                field: "repositories".into(),
                label: "Repository".into(),
                example: "owner/name".into(),
                choose: "Choose a repository".into(),
                add: "Add a repository".into(),
            }),
            discovery_note: Some("Pull requests are not included.".into()),
            pull_request_link: Some(PullRequestLink {
                host: "github.com".into(),
                segment: "pull".into(),
            }),
            connection_link: None,
            hosts: vec![host_of(api_url)],
            item_name: None,
        }
    }

    fn validate_rules(config: &ConfigValues) -> Result<(), SourceError> {
        let mut issues = Vec::new();
        if let Some(assignee) = config.get("assignee").and_then(Value::as_str)
            && assignee != "@me"
            && !ValueFormat::Handle.is_valid(assignee)
        {
            issues.push(FieldIssue::for_field(
                "assignee",
                "must be a username of letters, digits and hyphens",
            ));
        }
        for label in strings(config.get("labels")) {
            if !ValueFormat::Label.is_valid(&label) {
                issues.push(FieldIssue::for_field(
                    "labels",
                    format!(
                        "'{label}' must be at most 50 characters without commas or line breaks"
                    ),
                ));
            }
        }
        if issues.is_empty() {
            Ok(())
        } else {
            Err(SourceError::InvalidConfiguration(issues))
        }
    }

    fn picker_options(
        &self,
        field: &str,
        query: &str,
        config: &ConfigValues,
    ) -> Result<Vec<ChoiceOption>, SourceError> {
        let needs_credential = match field {
            "repositories" => true,
            "labels" => Self::repositories(config)
                .iter()
                .any(|name| ValueFormat::OwnerName.is_valid(name)),
            _ => false,
        };
        if let Some(api) = &self.api
            && needs_credential
            && api.credential_fingerprint().is_none()
        {
            let scoped = api.for_workflow(self.gh_host()?)?;
            return Self::using_api(self.api_url.clone(), scoped)
                .picker_options(field, query, config);
        }
        let needle = query.to_lowercase();
        let mut options = Vec::new();
        match field {
            "repositories" => {
                let mut url = Some(format!(
                    "{}/user/repos?per_page=100&sort=pushed&affiliation=owner,collaborator,organization_member",
                    self.api_url
                ));
                for _ in 0..OPTION_PAGES {
                    let Some(current) = url.take() else { break };
                    let (page, next) = self.repository_options_page(&current)?;
                    for repository in page.as_array().into_iter().flatten() {
                        let Some(name) = repository.get("full_name").and_then(Value::as_str) else {
                            continue;
                        };
                        if !name.to_lowercase().contains(&needle) {
                            continue;
                        }
                        let private = repository
                            .get("private")
                            .and_then(Value::as_bool)
                            .unwrap_or(false);
                        options.push(ChoiceOption {
                            value: name.to_owned(),
                            label: name.to_owned(),
                            description: Some(if private { "Private" } else { "Public" }.into()),
                        });
                    }
                    url = next;
                }
            }
            "labels" => {
                let repositories: Vec<String> = Self::repositories(config)
                    .into_iter()
                    .filter(|r| ValueFormat::OwnerName.is_valid(r))
                    .take(LABEL_REPOSITORIES)
                    .collect();
                let pages: Vec<Value> = if repositories.len() <= 1 {
                    repositories
                        .iter()
                        .map(|repository| {
                            let url = format!(
                                "{}/repos/{}/labels?per_page=100",
                                self.api_url,
                                encode_path(repository)
                            );
                            self.json(&url, &format!("repository {repository}"))
                                .map(|(page, _)| page)
                        })
                        .collect::<Result<Vec<_>, _>>()?
                } else {
                    type LabelPageSlot = std::sync::Mutex<Option<Result<Value, SourceError>>>;
                    let workers = repositories.len().min(4);
                    let next = std::sync::atomic::AtomicUsize::new(0);
                    let failed = std::sync::atomic::AtomicBool::new(false);
                    let results: Vec<LabelPageSlot> = (0..repositories.len())
                        .map(|_| std::sync::Mutex::new(None))
                        .collect();
                    let run_worker = || {
                        loop {
                            if failed.load(std::sync::atomic::Ordering::Acquire) {
                                break;
                            }
                            let index = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            let Some(repository) = repositories.get(index) else {
                                break;
                            };
                            let url = format!(
                                "{}/repos/{}/labels?per_page=100",
                                self.api_url,
                                encode_path(repository)
                            );
                            let outcome = self
                                .json(&url, &format!("repository {repository}"))
                                .map(|(page, _)| page);
                            if outcome.is_err() {
                                failed.store(true, std::sync::atomic::Ordering::Release);
                            }
                            if let Ok(mut slot) = results[index].lock() {
                                *slot = Some(outcome);
                            }
                        }
                    };
                    std::thread::scope(|scope| {
                        let mut handles = Vec::with_capacity(workers.saturating_sub(1));
                        for _ in 1..workers {
                            handles.push(scope.spawn(run_worker));
                        }
                        run_worker();
                        for handle in handles {
                            if handle.join().is_err() {
                                return Err(SourceError::Protocol(
                                    "a GitHub label lookup worker stopped".into(),
                                ));
                            }
                        }
                        Ok::<_, SourceError>(())
                    })?;
                    let mut pages = Vec::with_capacity(repositories.len());
                    for slot in results {
                        let entry = slot
                            .into_inner()
                            .map_err(|_| {
                                SourceError::Protocol("a GitHub label lookup worker stopped".into())
                            })?
                            .ok_or_else(|| {
                                SourceError::Protocol(
                                    "a GitHub label lookup did not complete".into(),
                                )
                            })?;
                        pages.push(entry?);
                    }
                    pages
                };
                let mut seen_labels = std::collections::HashSet::new();
                for page in pages {
                    for label in page.as_array().into_iter().flatten() {
                        let Some(name) = label.get("name").and_then(Value::as_str) else {
                            continue;
                        };
                        if name.to_lowercase().contains(&needle)
                            && seen_labels.insert(name.to_owned())
                        {
                            options.push(ChoiceOption {
                                value: name.to_owned(),
                                label: name.to_owned(),
                                description: None,
                            });
                        }
                    }
                }
            }
            _ => {}
        }
        Ok(options)
    }

    fn issue_page(
        &self,
        config: &ConfigValues,
        page: Option<&str>,
        size: usize,
    ) -> Result<DiscoveryPage, SourceError> {
        let repositories = Self::repositories(config);
        let cursor = match page {
            Some(text) => Cursor::decode(text)?,
            None => Cursor::default(),
        };
        let Some(repository) = repositories.get(cursor.repository) else {
            return Ok(DiscoveryPage {
                issues: Vec::new(),
                next_cursor: None,
                skipped: Vec::new(),
            });
        };
        let url = match cursor.next {
            Some(url) => url,
            None => {
                let mut url = format!(
                    "{}/repos/{}/issues?state=open&per_page={}",
                    self.api_url,
                    encode_path(repository),
                    size.clamp(1, 100)
                );
                if let Some(assignee) = config.get("assignee").and_then(Value::as_str) {
                    url.push_str("&assignee=");
                    url.push_str(&encode_component(assignee));
                }
                let labels = strings(config.get("labels"));
                if !labels.is_empty() {
                    url.push_str("&labels=");
                    url.push_str(
                        &labels
                            .iter()
                            .map(|label| encode_component(label))
                            .collect::<Vec<_>>()
                            .join(","),
                    );
                }
                url
            }
        };
        let (page, next) = match self.json(&url, &format!("repository {repository}")) {
            Ok(found) => found,
            // One repository that is gone or closed to this account says nothing
            // about the others: skip it, say so, and carry on with the next.
            Err(error @ (SourceError::NotFound(_) | SourceError::Forbidden(_))) => {
                let next_cursor = (cursor.repository + 1 < repositories.len()).then(|| {
                    Cursor {
                        repository: cursor.repository + 1,
                        next: None,
                    }
                    .encode()
                });
                return Ok(DiscoveryPage {
                    issues: Vec::new(),
                    next_cursor,
                    skipped: vec![SkippedPartition {
                        code: error.code().to_owned(),
                        class: error.class(),
                        message: match error {
                            SourceError::NotFound(_) => {
                                format!("{repository} was not found, or your account cannot see it")
                            }
                            other => other.to_string(),
                        },
                        field: Some("repositories".to_owned()),
                        partition: partition_name(self.web_site.as_deref(), repository),
                    }],
                });
            }
            Err(error) => return Err(error),
        };
        let items = page
            .as_array()
            .ok_or_else(|| SourceError::Protocol("expected a list of issues".into()))?;
        let mut issues = Vec::new();
        for item in items {
            if let Some(issue) = translate_issue(self, item, repository)? {
                issues.push(issue);
            }
        }
        let next_cursor = match next {
            Some(url) => Some(
                Cursor {
                    repository: cursor.repository,
                    next: Some(url),
                }
                .encode(),
            ),
            None if cursor.repository + 1 < repositories.len() => Some(
                Cursor {
                    repository: cursor.repository + 1,
                    next: None,
                }
                .encode(),
            ),
            None => None,
        };
        Ok(DiscoveryPage {
            issues,
            next_cursor,
            skipped: Vec::new(),
        })
    }

    fn conversation_batch<'a>(
        &'a self,
        by: Asking<'a>,
        mut batch: &'a [&'a ExternalRef],
        empty: Vec<ExternalIdentity>,
    ) -> Conversations<'a> {
        let mut pending = Vec::new().into_iter();
        let mut first_read = true;
        let check_canceled = move || by.refresh.map_or(Ok(()), RefreshControl::check);
        Box::new(std::iter::from_fn(move || {
            if let Some(read) = pending.next() {
                return Some(check_canceled().and(read));
            }
            let (issue, rest) = batch.split_first()?;
            if let Err(error) = check_canceled() {
                batch = rest;
                return Some(Err(error));
            }
            if empty.contains(&issue.identity) {
                batch = rest;
                return Some(Ok(Conversation::default()));
            }

            // Stop on source-wide failures from the first real read before
            // starting additional calls. Successes return in input order.
            let workers = if first_read || self.api.is_none() {
                1
            } else {
                CONVERSATION_WORKERS
            };
            first_read = false;
            let (window, rest) = batch.split_at(workers.min(batch.len()));
            batch = rest;
            let read = |issue: &ExternalRef| {
                check_canceled()?;
                if empty.contains(&issue.identity) {
                    Ok(Conversation::default())
                } else {
                    self.workflow(by)?
                        .read_conversation(issue, by.refresh, window.len() == 1)
                }
            };
            pending = conversation_window(window, read).into_iter();
            pending.next().map(|read| check_canceled().and(read))
        }))
    }

    fn read_conversation(
        &self,
        reference: &ExternalRef,
        refresh: Option<&RefreshControl>,
        parallel_lists: bool,
    ) -> Result<Conversation, SourceError> {
        self.check_issue_host(reference)?;
        let (repository, number) = split_locator(&reference.locator)?;
        let subject = format!("issue {}", reference.locator);
        let base = format!(
            "{}/repos/{}/issues/{number}",
            self.api_url,
            encode_path(repository)
        );
        let comments_url = format!("{base}/comments?per_page=100");
        let events_url = format!("{base}/events?per_page=100");
        let (comments_items, events_items) = if parallel_lists && self.api.is_some() {
            let (comments_result, events_result) = std::thread::scope(|scope| {
                let events = scope.spawn(|| self.all_pages(&events_url, &subject, refresh));
                let comments = self.all_pages(&comments_url, &subject, refresh);
                let events = events.join().unwrap_or_else(|_| {
                    Err(SourceError::Unavailable(
                        "GitHub events request panicked".into(),
                    ))
                });
                (comments, events)
            });
            (comments_result?, events_result?)
        } else {
            (
                self.all_pages(&comments_url, &subject, refresh)?,
                self.all_pages(&events_url, &subject, refresh)?,
            )
        };
        let mut conversation = Conversation::default();
        for item in comments_items {
            conversation.comments.push(translate_comment(&item)?);
        }
        for item in events_items {
            if let Some(event) = translate_event(&item)? {
                conversation.events.push(event);
            }
        }
        Ok(conversation)
    }

    fn repository_remote(&self, destination: &str) -> Option<String> {
        let host = site_host(self.web_site.as_deref()?);
        crate::project_remote::normalize_project_remote(&format!("{host}/{destination}"))
    }

    fn named_issue(&self, destination: &str, text: &str) -> Result<ExternalIssue, SourceError> {
        let number = issue_number_in(text, destination, self.web_site.as_deref())?;
        let url = format!(
            "{}/repos/{}/issues/{number}",
            self.api_url,
            encode_path(destination)
        );
        let (value, _) = self.json(&url, &format!("issue {destination}#{number}"))?;
        let issue = translate_issue(self, &value, destination)?.ok_or_else(|| {
            SourceError::NotFound(format!(
                "{destination}#{number} is a pull request, not an issue"
            ))
        })?;
        // An issue transferred elsewhere still answers here; it is not in the destination.
        let repository = issue.display.rsplit_once('#').map_or("", |(repo, _)| repo);
        if !repository.eq_ignore_ascii_case(destination) {
            return Err(not_in_destination(destination));
        }
        Ok(issue)
    }

    fn publication_candidates(
        &self,
        search: &PublicationSearch,
    ) -> Result<PublicationCandidates, SourceError> {
        let destination = &search.request.destination;
        require_repository(destination)?;
        // Only the tracker clock observed before creation establishes a
        // lower bound. With no clock, read from the beginning of history
        // and rule out a remaining issue only when the destination is empty.
        let since = search
            .tracker_since
            .as_deref()
            .and_then(|time| chrono::DateTime::parse_from_rfc3339(time).ok());
        let mut request = format!(
            "{}/repos/{}/issues?state=all&sort=created&direction=desc&per_page=100",
            self.api_url,
            encode_path(destination),
        );
        if let Some(since) = since {
            let since_text = since
                .to_utc()
                .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
            request.push_str("&since=");
            request.push_str(&encode_component(&since_text));
        }
        let mut url = Some(request);
        let mut reliable = true;
        let subject = format!("repository {destination}");
        let mut matches = Vec::new();
        let mut recent = Vec::new();
        let account = search.account.as_deref();
        let account_id = account.and_then(account_database_id);
        for _ in 0..SEARCH_PAGES {
            let Some(current) = url.take() else {
                break;
            };
            let (page, next) = self.json(&current, &subject)?;
            let items = page
                .as_array()
                .ok_or_else(|| SourceError::Protocol("expected a list of issues".into()))?;
            for item in items {
                let Some(issue) = translate_issue(self, item, destination)? else {
                    continue;
                };
                // Newest first: the first issue older than the window ends the read.
                let created = chrono::DateTime::parse_from_rfc3339(&issue.created_at).ok();
                reliable &= since.is_some() && created.is_some();
                if let (Some(created), Some(since)) = (created, since)
                    && created < since
                {
                    return Ok(PublicationCandidates {
                        matches,
                        recent,
                        complete: reliable,
                    });
                }
                // An issue the connected account created in the window may have been
                // rewritten by a teammate or an automation, so it is also a
                // candidate and blocks "not created".
                let creator = item.get("user");
                let by_account = if let Some(account_id) = account_id {
                    let creator_id = creator.and_then(user_database_id);
                    reliable &= creator_id.is_some();
                    creator_id == Some(account_id)
                } else {
                    account.is_some_and(|account| {
                        creator
                            .and_then(|user| user.get("login"))
                            .and_then(Value::as_str)
                            .is_some_and(|login| login.eq_ignore_ascii_case(account))
                    })
                };
                if could_be_published(&issue, &search.request) {
                    matches.push(issue);
                } else if by_account {
                    recent.push(issue);
                }
            }
            url = next;
        }
        Ok(PublicationCandidates {
            matches,
            recent,
            complete: reliable && url.is_none(),
        })
    }
    /// Derived answers also keep older saved settings usable before the first
    /// successful connection check under the new contract.
    fn derived_configuration(config: &ConfigValues, host: Option<&str>) -> DerivedConfiguration {
        let destinations = Self::repositories(config);
        let partitions = destinations
            .iter()
            .map(|repository| partition_name(host, repository))
            .collect();
        // GitHub matches logins and label names without regard to case.
        let mut scope = Vec::new();
        if let Some(assignee) = config.get("assignee").and_then(Value::as_str) {
            scope.push(format!("assignee={}", assignee.to_lowercase()));
        }
        let mut labels: Vec<String> = strings(config.get("labels"))
            .iter()
            .map(|label| label.to_lowercase())
            .collect();
        labels.sort();
        labels.dedup();
        if !labels.is_empty() {
            scope.push(format!("labels={}", labels.join(",")));
        }
        DerivedConfiguration {
            partitions,
            discovery_scope: scope.join("&"),
            publication: DestinationRules {
                destinations,
                case_insensitive: true,
                validation: Some(DestinationValidation {
                    format: ValueFormat::OwnerName,
                    message: DESTINATION_FORMAT_MESSAGE.into(),
                }),
                ..DestinationRules::default()
            },
        }
    }

    fn probe_empty_conversations(
        &self,
        references: &[&ExternalRef],
    ) -> Option<Vec<ExternalIdentity>> {
        self.api.as_ref()?;
        let mut query = String::from("query TicketdEmptyConversations {");
        for (index, reference) in references.iter().enumerate() {
            self.check_issue_host(reference).ok()?;
            let (repository, number) = split_locator(&reference.locator).ok()?;
            let (owner, name) = repository.split_once('/')?;
            let number = number.parse::<i32>().ok()?;
            let owner = serde_json::to_string(owner).ok()?;
            let name = serde_json::to_string(name).ok()?;
            query.push_str(&format!(
                " i{index}: repository(owner:{owner},name:{name}) {{ issue(number:{number}) {{ \
                 databaseId comments(first:1) {{ totalCount }} \
                 timelineItems(first:1,itemTypes:[CLOSED_EVENT,REOPENED_EVENT,ASSIGNED_EVENT,UNASSIGNED_EVENT]) {{ \
                 nodes {{ __typename }} pageInfo {{ hasNextPage }} }} }} }}"
            ));
        }
        query.push('}');
        let input = serde_json::json!({ "query": query }).to_string();
        let (response, _) = self
            .send(
                Method::Post,
                &self.graphql_url(),
                Some(input.into_bytes()),
                "issue conversations",
            )
            .ok()?;
        let data = response_json(&response)
            .ok()?
            .get("data")?
            .as_object()?
            .clone();
        Some(
            references
                .iter()
                .enumerate()
                .filter_map(|(index, reference)| {
                    let issue = data.get(&format!("i{index}"))?.get("issue")?;
                    let database_id = issue.get("databaseId")?.as_u64()?.to_string();
                    let expected_id = reference.identity.id.rsplit(':').next()?;
                    // The REST contract has stable numeric event IDs. GraphQL only
                    // establishes that there is nothing to reconcile, for this issue
                    // identity and with no omitted timeline pages.
                    (database_id == expected_id
                        && issue.pointer("/comments/totalCount")?.as_u64()? == 0
                        && issue
                            .pointer("/timelineItems/nodes")?
                            .as_array()?
                            .is_empty()
                        && !issue
                            .pointer("/timelineItems/pageInfo/hasNextPage")?
                            .as_bool()?)
                    .then(|| reference.identity.clone())
                })
                .collect(),
        )
    }

    fn read_issue(&self, reference: &ExternalRef) -> Result<FetchedIssue, SourceError> {
        self.check_issue_host(reference)?;
        let (repository, number) = split_locator(&reference.locator)?;
        let url = format!(
            "{}/repos/{}/issues/{number}",
            self.api_url,
            encode_path(repository)
        );
        let (response, target) = self.send(
            Method::Get,
            &url,
            None,
            &format!("issue {}", reference.locator),
        )?;
        let value: Value = serde_json::from_slice(&response.body)
            .map_err(|_| SourceError::Protocol("GitHub returned a body that is not JSON".into()))?;
        let mut issue = translate_issue(self, &value, repository)?.ok_or_else(|| {
            SourceError::NotFound(format!(
                "{} is a pull request, not an issue",
                reference.locator
            ))
        })?;
        // A GitHub transfer can allocate a different REST ID. Require the old
        // issue path to redirect permanently to the exact new issue path, and
        // corroborate it with the destination's API and web links.
        let transferred_from = target
            .filter(|target| {
                let Ok((destination, number)) = split_locator(&issue.reference.locator) else {
                    return false;
                };
                let api_repository = target.strip_suffix(&format!("/issues/{number}"));
                issue.reference.identity != reference.identity
                    && !repository.eq_ignore_ascii_case(destination)
                    && value
                        .get("id")
                        .and_then(Value::as_u64)
                        .is_some_and(|id| id > 0)
                    && value.get("url").and_then(Value::as_str) == Some(target.as_str())
                    && api_repository.is_some()
                    && value.get("repository_url").and_then(Value::as_str) == api_repository
                    && self.issue_api_locator(target).is_some_and(|locator| {
                        locator.eq_ignore_ascii_case(&issue.reference.locator)
                    })
                    && issue_site_from_url(&issue.reference.locator, &issue.url).as_deref()
                        == self.web_site.as_deref()
            })
            .map(|_| reference.clone());
        if issue.state.category == StateCategory::Duplicate {
            let id = value
                .get("id")
                .and_then(Value::as_u64)
                .ok_or_else(|| SourceError::Protocol("an issue had no id".into()))?;
            let (observed_repository, observed_number) = split_locator(&issue.reference.locator)?;
            match self.canonical_of(observed_repository, observed_number, id) {
                Canonical::Named { reference, url } => {
                    issue.duplicate_of = Some(reference);
                    issue.duplicate_of_url = url;
                }
                Canonical::Withdrawn => issue.duplicate_withdrawn = true,
                Canonical::NotSupplied => {}
            }
        }
        Ok(FetchedIssue {
            issue,
            transferred_from,
        })
    }

    /// Every item of a paginated list, following `Link` headers that stay under the API.
    fn all_pages(
        &self,
        first: &str,
        subject: &str,
        refresh: Option<&RefreshControl>,
    ) -> Result<Vec<Value>, SourceError> {
        let mut items = Vec::new();
        let mut url = Some(first.to_owned());
        for _ in 0..CONVERSATION_PAGES {
            let Some(current) = url.take() else {
                return Ok(items);
            };
            if let Some(refresh) = refresh {
                refresh.check()?;
            }
            let (page, next) = self.json(&current, subject)?;
            let Value::Array(array) = page else {
                return Err(SourceError::Protocol("expected a list".into()));
            };
            items.extend(array);
            url = next;
        }
        match url {
            None => Ok(items),
            Some(_) => Err(SourceError::Protocol(
                "the conversation has too many pages to read".into(),
            )),
        }
    }
}

fn not_in_destination(destination: &str) -> SourceError {
    SourceError::InvalidConfiguration(vec![super::schema::FieldIssue::for_field(
        "issue",
        format!("is not in {destination}"),
    )])
}

/// The issue number in `text`, which may be `12`, `#12`, `owner/name#12` or an
/// issue link on the current host, provided it names `destination` (compared without case).
fn issue_number_in(text: &str, destination: &str, host: Option<&str>) -> Result<u64, SourceError> {
    let text = text.trim();
    let invalid = || {
        SourceError::InvalidConfiguration(vec![super::schema::FieldIssue::for_field(
            "issue",
            "must be an issue number, owner/name#number or an issue link",
        )])
    };
    let (repository, number) = if let Some(rest) = text
        .strip_prefix("https://")
        .or_else(|| text.strip_prefix("http://"))
    {
        let (authority, path) = rest.split_once('/').ok_or_else(invalid)?;
        if authority.is_empty()
            || authority.contains('@')
            || text.contains(|c: char| c.is_whitespace() || c.is_control() || c == '\\')
        {
            return Err(invalid());
        }
        let url = url::Url::parse(text).map_err(|_| invalid())?;
        if web_site(&url).as_deref() != host {
            return Err(SourceError::InvalidConfiguration(vec![
                FieldIssue::for_field("issue", "use an issue link on the current GitHub host"),
            ]));
        }
        let path = path.split(['?', '#']).next().unwrap_or_default();
        let parts: Vec<&str> = path.trim_end_matches('/').split('/').collect();
        match parts.as_slice() {
            [owner, name, "issues", number] => (Some(format!("{owner}/{name}")), *number),
            _ => return Err(invalid()),
        }
    } else if let Some((repository, number)) = text.rsplit_once('#') {
        (
            Some(repository.to_owned()).filter(|r| !r.is_empty()),
            number,
        )
    } else {
        (None, text)
    };
    let number: u64 = number.parse().map_err(|_| invalid())?;
    if number == 0 {
        return Err(invalid());
    }
    if let Some(repository) = repository
        && !repository.eq_ignore_ascii_case(destination)
    {
        return Err(not_in_destination(destination));
    }
    Ok(number)
}

/// Whether `issue` could be the one `request` created: same title, or the same
/// non-empty description (GitHub may normalize line endings and trim).
fn could_be_published(issue: &ExternalIssue, request: &PublishRequest) -> bool {
    let plain = |text: &str| text.replace("\r\n", "\n").trim().to_owned();
    plain(&issue.title) == plain(&request.title)
        || (!plain(&request.body).is_empty() && plain(&issue.body) == plain(&request.body))
}

pub(super) fn legacy_state_name(provider: &str, state: &str) -> Option<&'static str> {
    match (provider, state) {
        (PROVIDER, "open") => Some("Open"),
        (PROVIDER, "closed") => Some("Closed"),
        _ => None,
    }
}

pub(super) fn legacy_reference_partition(
    provider: &str,
    id: &str,
    locator: &str,
) -> Option<String> {
    (provider == PROVIDER).then(|| {
        let repository = locator.rsplit_once('#').map_or(locator, |(part, _)| part);
        partition_name(issue_id_site(id), repository)
    })
}

pub(super) fn connection_presentation(
    site: &str,
    config: &ConfigValues,
) -> super::SourceConnectionPresentation {
    let site = if site.is_empty() { "github.com" } else { site };
    let open_url = url::Url::parse(&format!("https://{site}/"))
        .ok()
        .filter(|url| {
            url.has_host()
                && url.username().is_empty()
                && url.password().is_none()
                && url.path() == "/"
                && url.query().is_none()
                && url.fragment().is_none()
        })
        .map(String::from);
    let repositories = GithubSource::repositories(config);
    let names: Vec<_> = repositories
        .iter()
        .map(|name| name.rsplit('/').next().unwrap_or(name))
        .collect();
    let distinct = names
        .iter()
        .collect::<std::collections::BTreeSet<_>>()
        .len()
        == names.len();
    let target_labels = repositories
        .iter()
        .zip(names)
        .map(|(repository, name)| {
            (
                repository.clone(),
                if distinct {
                    name.to_owned()
                } else {
                    repository.clone()
                },
            )
        })
        .collect();
    super::SourceConnectionPresentation {
        target_labels,
        open_url,
        open_label: Some("Open on GitHub".into()),
        target_plural: Some("Repositories".into()),
    }
}

pub(super) fn configuration_summary(config: &ConfigValues) -> Vec<SummaryPart> {
    let repositories = GithubSource::repositories(config);
    let labels = strings(config.get("labels"));
    let assignee = config
        .get("assignee")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let plain = |text: &str| SummaryPart {
        text: text.into(),
        emphasis: false,
    };
    let emphasis = |text: String| SummaryPart {
        text,
        emphasis: true,
    };
    let mut summary = vec![
        plain("Imports open issues from "),
        emphasis(if repositories.is_empty() {
            "no repository yet".into()
        } else {
            repositories.join(", ")
        }),
    ];
    if let Some((last, rest)) = labels.split_last() {
        summary.push(plain(if rest.is_empty() {
            " that have the label "
        } else {
            " that have the labels "
        }));
        summary.push(emphasis(if rest.is_empty() {
            last.clone()
        } else {
            format!("{} and {last}", rest.join(", "))
        }));
    }
    summary.push(plain(", assigned to "));
    summary.push(emphasis(
        if assignee.is_empty() {
            "anyone"
        } else {
            assignee
        }
        .into(),
    ));
    summary.push(plain("."));
    summary
}

impl TicketSource for GithubSource {
    fn facts(&self, settings: &ConfigValues) -> Facts {
        let api_url = self.api_url_for(settings);
        let site = url::Url::parse(&api_url).ok().as_ref().and_then(web_site);
        let repository_host = site.as_deref().map(site_host).map(str::to_owned);
        Facts {
            description: SourceDescription {
                descriptor: Self::descriptor(),
                presentation: Self::presentation(&api_url),
            },
            site: site.map(|site| {
                if site == "github.com" {
                    String::new()
                } else {
                    site
                }
            }),
            repository_host,
        }
    }

    fn account(&self, by: Asking<'_>, saving: bool) -> Result<ConnectionCheck, SourceError> {
        if saving {
            Self::validate_rules(by.settings)?;
        }
        let source = self.workflow(by)?;
        let connection = source.user_connection(by.settings)?;
        let derived = Self::derived_configuration(
            &super::github_integration::resolve_assignee(
                PROVIDER,
                by.settings,
                &connection.account,
            ),
            source.web_site.as_deref(),
        );
        Ok(ConnectionCheck {
            connection,
            derived,
        })
    }

    fn choices(
        &self,
        by: Asking<'_>,
        field: &str,
        typed: &str,
    ) -> Result<Vec<ChoiceOption>, SourceError> {
        self.workflow(by)?.picker_options(field, typed, by.settings)
    }

    fn list(
        &self,
        by: Asking<'_>,
        page: Option<&str>,
        size: usize,
    ) -> Result<DiscoveryPage, SourceError> {
        self.workflow(by)?.issue_page(by.settings, page, size)
    }

    fn get(&self, by: Asking<'_>, which: Which<'_>) -> Result<FetchedIssue, SourceError> {
        let source = self.workflow(by)?;
        match which {
            Which::Known(issue) => source.read_issue(issue),
            Which::Named { place, text } => source.named_issue(place, text).map(Into::into),
        }
    }

    fn conversations<'a>(&'a self, by: Asking<'a>, of: &'a [&'a ExternalRef]) -> Conversations<'a> {
        let mut batches = of.chunks(CONVERSATION_BATCH_SIZE);
        let mut first_batch = true;
        Box::new(
            std::iter::from_fn(move || {
                // Let the caller see the first batch before probing ahead.
                let workers = if first_batch || self.api.is_none() {
                    1
                } else {
                    CONVERSATION_WORKERS
                };
                first_batch = false;
                let window: Vec<_> = batches.by_ref().take(workers).collect();
                if window.is_empty() {
                    return None;
                }
                let read = |batch: &[&ExternalRef]| {
                    if let Some(refresh) = by.refresh {
                        refresh.check()?;
                    }
                    Ok(self
                        .workflow(by)
                        .ok()
                        .and_then(|source| source.probe_empty_conversations(batch))
                        .unwrap_or_default())
                };
                let probes = conversation_window(&window, read);
                Some(window.into_iter().zip(probes))
            })
            .flatten()
            .flat_map(move |(batch, probe)| {
                self.conversation_batch(by, batch, probe.unwrap_or_default())
            }),
        )
    }

    fn create(&self, by: Asking<'_>, new: New<'_>) -> Result<ExternalIssue, SourceError> {
        check_publication_deadline(new.until)?;
        self.workflow(by)?
            .create_issue(&new.request.destination, new.request, new.until)
    }

    fn recent(
        &self,
        by: Asking<'_>,
        lost: &PublicationSearch,
    ) -> Result<PublicationCandidates, SourceError> {
        self.workflow(by)?.publication_candidates(lost)
    }
}

fn conversation_window<T: ?Sized + Sync, R: Send>(
    window: &[&T],
    read: impl Fn(&T) -> Result<R, SourceError> + Sync,
) -> Vec<Result<R, SourceError>> {
    let [first, rest @ ..] = window else {
        return Vec::new();
    };
    if rest.is_empty() {
        return vec![read(first)];
    }
    std::thread::scope(|scope| {
        let read = &read;
        let workers: Vec<_> = rest
            .iter()
            .map(|item| scope.spawn(move || read(item)))
            .collect();
        let initial = read(first);
        std::iter::once(initial)
            .chain(workers.into_iter().map(|worker| {
                worker.join().unwrap_or_else(|_| {
                    Err(SourceError::Unavailable(
                        "GitHub conversation worker stopped".into(),
                    ))
                })
            }))
            .collect()
    })
}

fn configured_account(config: &ConfigValues) -> Option<&str> {
    config
        .get("account")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| ValueFormat::Handle.is_valid(name))
}

fn explicit_api_url() -> Option<String> {
    std::env::var(API_URL_VARIABLE)
        .ok()
        .map(|url| url.trim().trim_end_matches('/').to_owned())
        .filter(|url| !url.is_empty())
}

fn configured_api_url() -> Option<String> {
    explicit_api_url().or_else(|| {
        let host = std::env::var("GH_HOST").ok()?;
        let host = host.trim().to_ascii_lowercase();
        (!host.is_empty()).then(|| api_url_for_host(&host))
    })
}

fn api_url_for_host(host: &str) -> String {
    if host == "github.com" {
        DEFAULT_API_URL.to_owned()
    } else if host.ends_with(".ghe.com") {
        format!("https://api.{host}")
    } else {
        format!("https://{host}/api/v3")
    }
}

fn web_site(url: &url::Url) -> Option<String> {
    let host = web_host_for_api(url.host_str()?);
    Some(match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_owned(),
    })
}

fn site_of(url: &str) -> String {
    url::Url::parse(url)
        .ok()
        .as_ref()
        .and_then(web_site)
        .filter(|site| site != "github.com")
        .unwrap_or_default()
}

/// Historical GitHub IDs are numbers, so known different hosts cannot share one.
pub(crate) fn legacy_issue_origin_matches(provider: &str, stored: &str, incoming: &str) -> bool {
    if provider != PROVIDER || stored == incoming {
        return true;
    }
    let site = |text: &str| {
        let url = url::Url::parse(text).ok()?;
        (matches!(url.scheme(), "https" | "http") && url.has_host()).then(|| site_of(url.as_str()))
    };
    match (site(stored), site(incoming)) {
        (Some(stored), Some(incoming)) => stored == incoming,
        (Some(_), None) => false,
        (None, _) => true,
    }
}

pub(super) fn legacy_site(issue_urls: &[String]) -> String {
    // Prior settings did not store the API host. An explicit API gateway can
    // differ from the hostname in a tracker’s human-readable issue links.
    if let Some(api) = explicit_api_url().filter(|api| {
        api.starts_with("https://")
            || (api.starts_with("http://")
                && matches!(host_of(api).as_str(), "localhost" | "127.0.0.1" | "[::1]"))
    }) {
        return site_of(&api);
    }
    let mut sites = issue_urls.iter().filter_map(|text| {
        let url = url::Url::parse(text).ok()?;
        (matches!(url.scheme(), "https" | "http") && url.has_host()).then(|| site_of(url.as_str()))
    });
    if let Some(site) = sites.next()
        && sites.all(|observed| observed == site)
    {
        return site;
    }
    String::new()
}

pub(super) fn legacy_derived_configuration(
    provider: &str,
    site: &str,
    config: &ConfigValues,
) -> Option<DerivedConfiguration> {
    (provider == PROVIDER).then(|| {
        let host = if site.is_empty() { "github.com" } else { site };
        GithubSource::derived_configuration(config, Some(host))
    })
}

const DESTINATION_FORMAT_MESSAGE: &str = "must be a repository in the form owner/name";

/// A destination must be a repository in the form `owner/name`.
fn require_repository(destination: &str) -> Result<(), SourceError> {
    if ValueFormat::OwnerName.is_valid(destination) {
        return Ok(());
    }
    Err(SourceError::InvalidConfiguration(vec![
        FieldIssue::for_field("destination", DESTINATION_FORMAT_MESSAGE),
    ]))
}

/// The headers of every authenticated request, with a JSON body when `json_body`.
fn request_headers(token: &credentials::Secret, json_body: bool) -> Vec<(String, String)> {
    let mut headers = vec![
        (
            "Accept".to_owned(),
            "application/vnd.github+json".to_owned(),
        ),
        ("X-GitHub-Api-Version".to_owned(), "2022-11-28".to_owned()),
        ("User-Agent".to_owned(), "ticketd".to_owned()),
        (
            "Authorization".to_owned(),
            format!("Bearer {}", token.expose()),
        ),
    ];
    if json_body {
        headers.push(("Content-Type".to_owned(), "application/json".to_owned()));
    }
    headers
}

/// The host part of an API address.
fn host_of(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority.rsplit('@').next().unwrap_or("");
    authority
        .rsplit_once(':')
        .filter(|(_, port)| port.chars().all(|c| c.is_ascii_digit()))
        .map_or(authority, |(host, _)| host)
        .to_owned()
}

fn credential_may_travel(url: &url::Url) -> bool {
    (url.scheme() == "https" || transport::is_debug_loopback(url))
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none()
}

pub(super) fn split_locator(locator: &str) -> Result<(&str, &str), SourceError> {
    locator
        .rsplit_once('#')
        .filter(|(repository, number)| {
            ValueFormat::OwnerName.is_valid(repository)
                && !number.is_empty()
                && number.chars().all(|c| c.is_ascii_digit())
        })
        .ok_or_else(|| SourceError::Protocol("the issue locator is not valid".into()))
}

/// GitHub.com and data residency have dedicated API hostnames. Enterprise
/// Server can use any hostname, including one that starts with `api.`.
pub(super) fn web_host_for_api(host: &str) -> &str {
    if host == "api.github.com" {
        return "github.com";
    }
    host.strip_prefix("api.")
        .filter(|web| {
            web.strip_suffix(".ghe.com")
                .is_some_and(|tenant| !tenant.is_empty() && !tenant.contains('.'))
        })
        .unwrap_or(host)
}

fn issue_id(id: &str, host: &str) -> String {
    if host == "github.com" {
        id.to_owned()
    } else {
        format!("@{host}:{id}")
    }
}

pub(super) fn partition_name(host: Option<&str>, repository: &str) -> String {
    let repository = repository.to_lowercase();
    match host {
        // Keep the bare keys that public GitHub workspaces have already saved.
        Some("github.com") => repository,
        _ => format!("@{}/{repository}", host.unwrap_or_default()),
    }
}

pub(crate) fn issue_id_host(id: &str) -> Option<&str> {
    issue_id_site(id).map(site_host)
}

pub(crate) fn issue_id_site(id: &str) -> Option<&str> {
    if id.parse::<u64>().is_ok() {
        return Some("github.com");
    }
    let (host, number) = id.strip_prefix('@')?.rsplit_once(':')?;
    (!host.is_empty() && number.parse::<u64>().is_ok()).then_some(host)
}

pub(super) fn site_host(site: &str) -> &str {
    site.rsplit_once(':')
        .filter(|(_, port)| port.parse::<u16>().is_ok())
        .map_or(site, |(host, _)| host)
}

/// Older Enterprise issues qualified the ID with the hostname only. An exact
/// saved issue URL can supply their nondefault port.
pub(super) fn scope_host_only_issue_id(id: &str, site: &str) -> Option<String> {
    let stored = issue_id_site(id)?;
    let number = id.rsplit_once(':').map_or(id, |(_, number)| number);
    (site != stored && site_host(site) == stored).then(|| issue_id(number, site))
}

pub(crate) fn issue_site_from_url(locator: &str, url: &str) -> Option<String> {
    repository_from_issue_url(locator, url)?;
    web_site(&url::Url::parse(url).ok()?)
}

/// Legacy GitHub IDs were numeric for every host. Keep unverified IDs away from
/// public GitHub's numeric range as well, without guessing where they came from.
pub(super) fn scope_legacy_issue_id(id: &str, host: Option<&str>) -> Option<String> {
    id.parse::<u64>().ok()?;
    Some(issue_id(id, host.unwrap_or_default()))
}

pub(crate) fn unverified_issue_id(id: &str) -> Option<&str> {
    let database_id = id.strip_prefix("@:")?;
    database_id.parse::<u64>().ok()?;
    Some(database_id)
}

/// Recover a legacy issue's host only when the saved web URL corroborates its locator.
pub(super) fn repository_from_issue_url(locator: &str, issue_url: &str) -> Option<String> {
    let (url_locator, repository) = issue_location_from_url(issue_url)?;
    url_locator
        .eq_ignore_ascii_case(locator)
        .then_some(repository)
}

/// Parse a full issue URL as its issue locator and hosted repository.
pub(super) fn issue_location_from_url(issue_url: &str) -> Option<(String, String)> {
    if issue_url.contains(|c: char| c.is_whitespace() || c.is_control() || c == '\\') {
        return None;
    }
    let url = url::Url::parse(issue_url).ok()?;
    if !matches!(url.scheme(), "http" | "https")
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    // Check the literal path because the URL parser collapses dot segments.
    let (authority, path) = issue_url.split_once("://")?.1.split_once('/')?;
    let (url_repository, url_number) = path.rsplit_once("/issues/")?;
    if authority.is_empty()
        || authority.contains('@')
        || !ValueFormat::OwnerName.is_valid(url_repository)
        || !url_number.bytes().all(|digit| digit.is_ascii_digit())
        || url_number.parse::<u64>().ok()? == 0
    {
        return None;
    }
    let repository = crate::project_remote::normalize_project_remote(&format!(
        "{}/{url_repository}",
        web_host_for_api(url.host_str()?)
    ))?;
    Some((format!("{url_repository}#{url_number}"), repository))
}

fn translate_comment(item: &Value) -> Result<ExternalComment, SourceError> {
    let text = |key: &str| item.get(key).and_then(Value::as_str);
    let id = item
        .get("id")
        .and_then(Value::as_u64)
        .ok_or_else(|| SourceError::Protocol("a comment had no id".into()))?;
    let created_at = text("created_at").unwrap_or_default().to_owned();
    Ok(ExternalComment {
        id: id.to_string(),
        // GitHub reports a deleted account's comments with no user.
        author: item
            .get("user")
            .and_then(|user| user.get("login"))
            .and_then(Value::as_str)
            .unwrap_or("ghost")
            .to_owned(),
        body: text("body").unwrap_or_default().to_owned(),
        url: text("html_url").unwrap_or_default().to_owned(),
        updated_at: text("updated_at").map_or_else(|| created_at.clone(), str::to_owned),
        created_at,
    })
}

/// Only the events the design shows; labels, milestones, references and the
/// rest are not part of the conversation.
fn translate_event(item: &Value) -> Result<Option<ExternalEvent>, SourceError> {
    let kind = match item.get("event").and_then(Value::as_str) {
        Some("closed") => ExternalEventKind::Closed(StateCategory::from_closure(
            item.get("state_reason").and_then(Value::as_str),
        )),
        Some("reopened") => ExternalEventKind::Reopened,
        Some("assigned") => ExternalEventKind::Assigned,
        Some("unassigned") => ExternalEventKind::Unassigned,
        _ => return Ok(None),
    };
    let id = item
        .get("id")
        .and_then(Value::as_u64)
        .ok_or_else(|| SourceError::Protocol("an event had no id".into()))?;
    let login = |key: &str| {
        item.get(key)
            .and_then(|who| who.get("login"))
            .and_then(Value::as_str)
            .map(str::to_owned)
    };
    Ok(Some(ExternalEvent {
        id: id.to_string(),
        kind,
        actor: login("actor"),
        subject: login("assignee"),
        created_at: item
            .get("created_at")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
    }))
}

const CANONICAL_QUERY: &str = "query($owner: String!, $name: String!, $number: Int!) { \
repository(owner: $owner, name: $name) { issue(number: $number) { \
timelineItems(last: 50, itemTypes: [CLOSED_EVENT, MARKED_AS_DUPLICATE_EVENT, UNMARKED_AS_DUPLICATE_EVENT]) { nodes { \
__typename \
... on ClosedEvent { stateReason duplicateOf { __typename ... on Issue { databaseId number url repository { nameWithOwner } } } } \
... on MarkedAsDuplicateEvent { duplicate { ... on Issue { databaseId } } \
canonical { __typename ... on Issue { databaseId number url repository { nameWithOwner } } } } \
... on UnmarkedAsDuplicateEvent { duplicate { ... on Issue { databaseId } } } } } } } }";

/// An issue named as canonical, or `None` for anything ticketd cannot track
/// (a pull request, or a target the credential cannot read).
fn canonical_reference(
    adapter: &GithubSource,
    canonical: &Value,
) -> Option<(ExternalRef, Option<String>)> {
    if canonical.get("__typename").and_then(Value::as_str) != Some("Issue") {
        return None;
    }
    let id = canonical.get("databaseId").and_then(Value::as_u64)?;
    let number = canonical.get("number").and_then(Value::as_u64)?;
    let repository = canonical.pointer("/repository/nameWithOwner")?.as_str()?;
    let url = canonical
        .get("url")
        .and_then(Value::as_str)
        .map(str::to_owned);
    Some((
        ExternalRef {
            identity: adapter.issue_identity(id).ok()?,
            locator: format!("{repository}#{number}"),
            partition: partition_name(adapter.web_site.as_deref(), repository),
        },
        url,
    ))
}

/// What the timeline says about a duplicate's canonical issue.
enum Canonical {
    Named {
        reference: ExternalRef,
        url: Option<String>,
    },
    /// The marking was withdrawn.
    Withdrawn,
    /// Nothing usable came back (no access, an error, a pull request).
    NotSupplied,
}

#[derive(Default)]
struct Cursor {
    repository: usize,
    next: Option<String>,
}

impl Cursor {
    fn encode(&self) -> String {
        serde_json::json!({ "repository": self.repository, "next": self.next }).to_string()
    }

    fn decode(text: &str) -> Result<Self, SourceError> {
        let invalid = || SourceError::Protocol("the paging position is not valid".into());
        let value: Value = serde_json::from_str(text).map_err(|_| invalid())?;
        let repository = value
            .get("repository")
            .and_then(Value::as_u64)
            .and_then(|n| usize::try_from(n).ok())
            .ok_or_else(invalid)?;
        let next = match value.get("next") {
            Some(Value::String(url)) => Some(url.clone()),
            _ => None,
        };
        Ok(Self { repository, next })
    }
}

/// The shared half of the guidance: each surface adds its own with
/// [`SourceError::message_for`].
fn missing_credential() -> SourceError {
    SourceError::Unauthenticated(
        "no GitHub credential found. Run `gh auth login` to sign in.".into(),
    )
}

fn classify(response: HttpResponse, subject: &str) -> Result<HttpResponse, SourceError> {
    let status = response.status;
    if (200..300).contains(&status) {
        return Ok(response);
    }
    let error = match status {
        401 => SourceError::Unauthenticated(
            "GitHub rejected the credential. Run `gh auth login` to sign in again.".into(),
        ),
        403 | 429 => {
            if request_is_limited(&response) {
                SourceError::RateLimited {
                    retry_after_secs: retry_after(&response),
                }
            } else {
                SourceError::Forbidden(format!(
                    "GitHub denied access to {subject}; the credential needs permission to read issues there"
                ))
            }
        }
        // A deleted issue, or a repository with issues disabled.
        404 | 410 => SourceError::NotFound(format!(
            "{subject} was not found, or the credential cannot see it"
        )),
        500..=599 => SourceError::Unavailable(format!(
            "GitHub is unavailable (status {status}); retry later"
        )),
        _ => SourceError::Protocol(format!("GitHub answered {subject} with status {status}")),
    };
    // An arbitrary response message can echo credentials or submitted content.
    Err(error.with_detail(format_args!("HTTP {status}")))
}

fn request_is_limited(response: &HttpResponse) -> bool {
    response.status == 429
        || (response.status == 403
            && (response.header("x-ratelimit-remaining") == Some("0")
                || response.header("retry-after").is_some()
                || response_message(response)
                    .is_some_and(|message| message.to_ascii_lowercase().contains("rate limit"))))
}

fn user_database_id(user: &Value) -> Option<u64> {
    user.get("id").and_then(Value::as_u64).filter(|id| *id != 0)
}

pub(super) fn account_database_id(key: &str) -> Option<u64> {
    key.strip_prefix("id:")?
        .parse::<u64>()
        .ok()
        .filter(|id| *id != 0)
}

fn response_json(response: &HttpResponse) -> Result<Value, SourceError> {
    serde_json::from_slice(&response.body)
        .map_err(|_| SourceError::Protocol("GitHub returned a body that is not JSON".into()))
}

fn json_page(response: &HttpResponse) -> Result<(Value, Option<String>), SourceError> {
    let next = response.header("link").and_then(next_link);
    Ok((response_json(response)?, next))
}

fn response_message(response: &HttpResponse) -> Option<String> {
    let value: Value = serde_json::from_slice(&response.body).ok()?;
    let message = value.get("message")?.as_str()?;
    Some(message.chars().take(200).collect())
}

fn retry_after(response: &HttpResponse) -> Option<u64> {
    retry_after_header(response).max(primary_reset_after(response))
}

fn retry_after_header(response: &HttpResponse) -> Option<u64> {
    response
        .header("retry-after")
        .and_then(|v| v.trim().parse().ok())
}

fn response_date(response: &HttpResponse) -> Option<chrono::DateTime<chrono::Utc>> {
    let date = chrono::DateTime::parse_from_rfc2822(response.header("date")?).ok()?;
    Some(date.to_utc())
}

fn primary_reset_after(response: &HttpResponse) -> Option<u64> {
    // Secondary limits can apply while the primary quota is still available.
    if response.header("x-ratelimit-remaining") != Some("0") {
        return None;
    }
    let reset: u64 = response.header("x-ratelimit-reset")?.trim().parse().ok()?;
    // GitHub's reset and Date use the same clock.
    let now = response_date(response)
        .unwrap_or_else(chrono::Utc::now)
        .timestamp();
    let remaining = i128::from(reset) - i128::from(now);
    u64::try_from(remaining.max(0)).ok()
}

/// The `rel="next"` target of a `Link` header.
fn next_link(header: &str) -> Option<String> {
    header.split(',').find_map(|part| {
        let (target, parameters) = part.split_once(';')?;
        let is_next = parameters
            .split(';')
            .any(|p| p.trim().replace(' ', "") == "rel=\"next\"");
        let target = target.trim().strip_prefix('<')?.strip_suffix('>')?;
        is_next.then(|| target.to_owned())
    })
}

/// Translates one item of GitHub's issues list. Pull requests, which that
/// endpoint also returns, are not tickets and yield `None`.
fn translate_issue(
    adapter: &GithubSource,
    item: &Value,
    requested_repository: &str,
) -> Result<Option<ExternalIssue>, SourceError> {
    if item.get("pull_request").is_some() {
        return Ok(None);
    }
    let missing = |what: &str| SourceError::Protocol(format!("an issue had no {what}"));
    let id = item
        .get("id")
        .and_then(Value::as_u64)
        .ok_or_else(|| missing("id"))?;
    let number = item
        .get("number")
        .and_then(Value::as_u64)
        .ok_or_else(|| missing("number"))?;
    let text = |key: &str| item.get(key).and_then(Value::as_str);
    let title = text("title").ok_or_else(|| missing("title"))?;
    let state = match text("state") {
        Some("open") => ExternalState::named(StateCategory::Open, "Open"),
        Some("closed") => {
            ExternalState::named(StateCategory::from_closure(text("state_reason")), "Closed")
        }
        _ => return Err(missing("recognized state")),
    };
    let repository = text("repository_url")
        .and_then(|url| url.split_once("/repos/").map(|(_, name)| name))
        .unwrap_or(requested_repository);
    let display = format!("{repository}#{number}");
    Ok(Some(ExternalIssue {
        reference: ExternalRef {
            identity: adapter.issue_identity(id)?,
            locator: display.clone(),
            partition: partition_name(adapter.web_site.as_deref(), repository),
        },
        display,
        url: text("html_url").unwrap_or_default().to_owned(),
        repository: adapter.repository_remote(repository),
        title: title.to_owned(),
        body: text("body").unwrap_or_default().to_owned(),
        state,
        assignees: item
            .get("assignees")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|a| a.get("login").and_then(Value::as_str).map(str::to_owned))
            .collect(),
        labels: item
            .get("labels")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|label| {
                label
                    .as_str()
                    .or_else(|| label.get("name").and_then(Value::as_str))
                    .map(str::to_owned)
            })
            .collect(),
        created_at: text("created_at").unwrap_or_default().to_owned(),
        updated_at: text("updated_at").unwrap_or_default().to_owned(),
        // GitHub reports an issue opened by a deleted account with no user.
        author: Some(
            item.get("user")
                .and_then(|user| user.get("login"))
                .and_then(Value::as_str)
                .unwrap_or("ghost")
                .to_owned(),
        ),
        // The issue payload does not name the canonical issue; `fetch` looks it up.
        duplicate_of: None,
        duplicate_of_url: None,
        duplicate_withdrawn: false,
    }))
}

fn strings(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect()
}

fn encode_component(text: &str) -> String {
    let mut encoded = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            encoded.push(char::from(byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

fn encode_path(path: &str) -> String {
    path.split('/')
        .map(encode_component)
        .collect::<Vec<_>>()
        .join("/")
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod pull_request_tests;
