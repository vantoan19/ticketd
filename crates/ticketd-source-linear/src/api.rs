//! Linear's authenticated GraphQL transport. Error text from the tracker can
//! contain credentials or issue content, so only status and error codes cross it.
use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime},
};

use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use ticketd_source_sdk::{ErrorCode, ExtensionError, RequestContext};
use ureq::http::HeaderValue;

const ENDPOINT: &str = "https://api.linear.app/graphql";
const QUERIES: &str = include_str!("linear.graphql");
pub(crate) const PAGE_SIZE: usize = 50;

pub(crate) struct Client {
    endpoint: String,
    agent: ureq::Agent,
}

impl Client {
    pub(crate) fn new() -> Result<Self, ExtensionError> {
        let endpoint = endpoint()?;
        let builder = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(24)))
            .http_status_as_error(false)
            .max_redirects(0)
            .max_redirects_will_error(false);
        let builder = if endpoint == ENDPOINT {
            builder
        } else {
            builder.proxy(None)
        };
        Ok(Self {
            endpoint,
            agent: builder.build().into(),
        })
    }

    pub(crate) fn with_key<'a>(
        &'a self,
        context: &'a RequestContext<'a>,
        key: &str,
    ) -> Result<Graphql<'a>, ExtensionError> {
        let authorization = HeaderValue::from_str(key).map_err(|_| {
            ExtensionError::new(
                ErrorCode::Unauthenticated,
                "the Linear API key is not valid",
            )
        })?;
        Ok(Graphql {
            client: self,
            context,
            authorization,
            completed: Cell::new(0),
            response_time: Cell::new(None),
        })
    }
}

#[cfg(not(debug_assertions))]
fn endpoint() -> Result<String, ExtensionError> {
    Ok(ENDPOINT.into())
}

#[cfg(debug_assertions)]
fn endpoint() -> Result<String, ExtensionError> {
    use url::{Host, Url};

    let Some(raw) = std::env::var_os("LINEAR_GRAPHQL_TEST_ENDPOINT") else {
        return Ok(ENDPOINT.into());
    };
    let denied = || {
        ExtensionError::new(
            ErrorCode::Protocol,
            "the Linear test endpoint must be a numeric loopback HTTP /graphql URL",
        )
    };
    let url = Url::parse(raw.to_str().ok_or_else(denied)?).map_err(|_| denied())?;
    let loopback = match url.host() {
        Some(Host::Ipv4(address)) => address.is_loopback(),
        Some(Host::Ipv6(address)) => address.is_loopback(),
        _ => false,
    };
    if !loopback
        || url.scheme() != "http"
        || url.path() != "/graphql"
        || url.port().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(denied());
    }
    Ok(url.into())
}

pub(crate) struct Graphql<'a> {
    client: &'a Client,
    context: &'a RequestContext<'a>,
    authorization: HeaderValue,
    completed: Cell<u32>,
    response_time: Cell<Option<SystemTime>>,
}

/// Thread-safe handle for executing independent read-only GraphQL requests concurrently
/// without crossing `RequestContext` across threads.
#[derive(Clone)]
pub(crate) struct ConcurrentGraphql<'a> {
    client: &'a Client,
    authorization: HeaderValue,
    canceled: &'a AtomicBool,
}

fn canceled_error() -> ExtensionError {
    ExtensionError::new(ErrorCode::NotSent, "the Linear request was canceled")
}

impl ConcurrentGraphql<'_> {
    pub(crate) fn is_canceled(&self) -> bool {
        self.canceled.load(Ordering::Acquire)
    }

    pub(crate) fn check_canceled(&self) -> Result<(), ExtensionError> {
        if self.is_canceled() {
            return Err(canceled_error());
        }
        Ok(())
    }

    pub(crate) fn request<T: DeserializeOwned>(
        &self,
        operation: &str,
        variables: Value,
        path: &[&str],
    ) -> Result<(T, Option<SystemTime>), ExtensionError> {
        self.check_canceled()?;
        self.client
            .send_raw(&self.authorization, operation, variables, path, false)
    }

    pub(crate) fn all<T: DeserializeOwned>(
        &self,
        operation: &str,
        mut variables: Value,
        path: &[&str],
    ) -> Result<(Vec<T>, u32), ExtensionError> {
        self.check_canceled()?;
        variables["first"] = json!(PAGE_SIZE);
        let (mut page, _) = self.request::<Page<T>>(operation, variables.clone(), path)?;
        let mut count = 1_u32;
        let mut items = Vec::new();
        let mut seen = HashSet::new();
        loop {
            self.check_canceled()?;
            let cursor = page.next_cursor()?;
            items.append(&mut page.nodes);
            let Some(cursor) = cursor else {
                return Ok((items, count));
            };
            if !seen.insert(cursor.clone()) {
                return Err(ExtensionError::new(
                    ErrorCode::Protocol,
                    "Linear repeated a continuation cursor",
                ));
            }
            variables["after"] = json!(cursor);
            let (next_page, _) = self.request::<Page<T>>(operation, variables.clone(), path)?;
            count = count.saturating_add(1);
            page = next_page;
        }
    }
}

impl<'a> Graphql<'a> {
    pub(crate) fn concurrent(&self) -> Result<ConcurrentGraphql<'a>, ExtensionError> {
        self.check_canceled()?;
        Ok(ConcurrentGraphql {
            client: self.client,
            authorization: self.authorization.clone(),
            canceled: self.context.canceled_flag(),
        })
    }

    pub(crate) fn check_canceled(&self) -> Result<(), ExtensionError> {
        if self.context.is_canceled() {
            return Err(canceled_error());
        }
        Ok(())
    }

    pub(crate) fn record_completed(
        &self,
        pages: u32,
        response_time: Option<SystemTime>,
    ) -> Result<(), ExtensionError> {
        if let Some(time) = response_time {
            self.response_time.set(Some(time));
        }
        if pages > 0 {
            let completed = self.completed.get().saturating_add(pages);
            self.completed.set(completed);
            self.context.progress(completed, None)?;
        }
        Ok(())
    }

    pub(crate) fn response_time(&self) -> Option<SystemTime> {
        self.response_time.get()
    }

    pub(crate) fn request<T: DeserializeOwned>(
        &self,
        operation: &str,
        variables: Value,
        path: &[&str],
    ) -> Result<T, ExtensionError> {
        self.send(operation, variables, path, false)
    }

    pub(crate) fn create_issue<T: DeserializeOwned>(
        &self,
        input: Value,
    ) -> Result<T, ExtensionError> {
        self.send(
            "LinearPublish",
            json!({"input": input}),
            &["issueCreate"],
            true,
        )
    }

    fn send<T: DeserializeOwned>(
        &self,
        operation: &str,
        variables: Value,
        path: &[&str],
        publishing: bool,
    ) -> Result<T, ExtensionError> {
        self.check_canceled()?;
        let (value, time) =
            self.client
                .send_raw(&self.authorization, operation, variables, path, publishing)?;
        self.response_time.set(time);
        let completed = self.completed.get().saturating_add(1);
        self.completed.set(completed);
        self.context.progress(completed, None)?;
        Ok(value)
    }

    /// Walk a single GraphQL connection with its own cursor. An independently
    /// fetched first page (such as an issue's labels) can seed the walk.
    pub(crate) fn all<T: DeserializeOwned>(
        &self,
        operation: &str,
        mut variables: Value,
        path: &[&str],
        first: Option<Page<T>>,
    ) -> Result<Vec<T>, ExtensionError> {
        variables["first"] = json!(PAGE_SIZE);
        let mut page = match first {
            Some(page) => page,
            None => self.request(operation, variables.clone(), path)?,
        };
        let mut items = Vec::new();
        let mut seen = HashSet::new();
        loop {
            let cursor = page.next_cursor()?;
            items.append(&mut page.nodes);
            let Some(cursor) = cursor else {
                return Ok(items);
            };
            if !seen.insert(cursor.clone()) {
                return Err(ExtensionError::new(
                    ErrorCode::Protocol,
                    "Linear repeated a continuation cursor",
                ));
            }
            variables["after"] = json!(cursor);
            page = self.request(operation, variables.clone(), path)?;
        }
    }
}

#[derive(Deserialize)]
struct Envelope {
    data: Option<Value>,
    #[serde(default)]
    errors: Vec<GraphqlError>,
}

#[derive(Deserialize)]
struct GraphqlError {
    #[serde(default)]
    extensions: Value,
}

impl GraphqlError {
    fn classify(&self) -> Option<ErrorCode> {
        [self.extensions.get("code"), self.extensions.get("type")]
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(|code| code.to_ascii_uppercase().replace(['_', '-', ' '], ""))
            .find_map(|code| match code.as_str() {
                "AUTHENTICATIONERROR" | "UNAUTHENTICATED" | "INVALIDAPIKEY" => {
                    Some(ErrorCode::Unauthenticated)
                }
                "FORBIDDEN" | "FORBIDDENERROR" | "PERMISSIONDENIED" => Some(ErrorCode::Forbidden),
                "NOTFOUND" | "ENTITYNOTFOUND" => Some(ErrorCode::NotFound),
                "RATELIMITED" => Some(ErrorCode::RateLimited),
                "INTERNALSERVERERROR" | "SERVICEUNAVAILABLE" => Some(ErrorCode::Unavailable),
                _ => None,
            })
    }
}

fn unconfirmed_creation() -> ExtensionError {
    ExtensionError::new(
        ErrorCode::Unavailable,
        "Linear did not confirm whether it created the issue",
    )
}

fn failure(code: ErrorCode) -> ExtensionError {
    let message = match code {
        ErrorCode::Unauthenticated => "Linear did not accept the personal API key",
        ErrorCode::Forbidden => "the Linear API key does not have access",
        ErrorCode::NotFound => "the Linear record could not be found",
        ErrorCode::Unavailable => "the Linear API is temporarily unavailable",
        _ => "Linear returned an unexpected GraphQL response",
    };
    ExtensionError::new(code, message)
}

fn retry_after(value: &str) -> Option<u64> {
    value.parse().ok().or_else(|| {
        let until = httpdate::parse_http_date(value).ok()?;
        Some(
            until
                .duration_since(SystemTime::now())
                .unwrap_or_default()
                .as_secs(),
        )
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Page<T> {
    pub(crate) nodes: Vec<T>,
    page_info: PageInfo,
}

impl<T> Page<T> {
    pub(crate) fn next_cursor(&self) -> Result<Option<String>, ExtensionError> {
        if !self.page_info.has_next_page {
            return Ok(None);
        }
        self.page_info
            .end_cursor
            .clone()
            .filter(|cursor| !cursor.is_empty())
            .map(Some)
            .ok_or_else(|| {
                ExtensionError::new(ErrorCode::Protocol, "Linear omitted a continuation cursor")
            })
    }
}

impl Client {
    fn send_raw<T: DeserializeOwned>(
        &self,
        authorization: &HeaderValue,
        operation: &str,
        variables: Value,
        path: &[&str],
        publishing: bool,
    ) -> Result<(T, Option<SystemTime>), ExtensionError> {
        let query = operation_query(operation);
        let payload = json!({"operationName": operation, "query": query, "variables": variables});
        let mut response = self
            .agent
            .post(&self.endpoint)
            .header("Authorization", authorization.clone())
            .header("Content-Type", "application/json")
            .send(payload.to_string())
            .map_err(|error| {
                let code = match error {
                    ureq::Error::HostNotFound | ureq::Error::ConnectionFailed => ErrorCode::NotSent,
                    _ => ErrorCode::Unavailable,
                };
                ExtensionError::new(code, "could not reach the Linear API")
            })?;
        let time = response
            .headers()
            .get("date")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| httpdate::parse_http_date(value).ok());
        let status = response.status().as_u16();
        let retry_after = response
            .headers()
            .get("retry-after")
            .and_then(|value| value.to_str().ok())
            .and_then(retry_after);
        // These statuses refuse the mutation's only POST. Execution errors
        // inside a GraphQL response can arrive after the issue was created.
        if publishing {
            let refusal = match status {
                401 => Some("Linear rejected the API key"),
                403 => Some("Linear denied access to create the issue"),
                429 => Some("Linear rate limited the create request"),
                _ => None,
            };
            if let Some(message) = refusal {
                return Err(ExtensionError::new(ErrorCode::Rejected, message));
            }
            if !(200..300).contains(&status) {
                return Err(unconfirmed_creation());
            }
        }
        match status {
            401 => return Err(failure(ErrorCode::Unauthenticated)),
            403 => return Err(failure(ErrorCode::Forbidden)),
            429 => return Err(ExtensionError::rate_limited(retry_after)),
            500..=599 => return Err(failure(ErrorCode::Unavailable)),
            200..=299 | 400 => {}
            _ => return Err(failure(ErrorCode::Protocol)),
        }
        let bytes = response
            .body_mut()
            .with_config()
            .limit(8 * 1024 * 1024)
            .read_to_vec()
            .map_err(|_| failure(ErrorCode::Unavailable))?;
        let envelope: Envelope =
            serde_json::from_slice(&bytes).map_err(|_| failure(ErrorCode::Protocol))?;
        if !envelope.errors.is_empty() {
            if publishing {
                return Err(unconfirmed_creation());
            }
            let code = envelope
                .errors
                .iter()
                .find_map(GraphqlError::classify)
                .unwrap_or(ErrorCode::Protocol);
            return Err(if code == ErrorCode::RateLimited {
                ExtensionError::rate_limited(retry_after)
            } else {
                failure(code)
            });
        }
        if status >= 400 {
            return Err(failure(ErrorCode::Protocol));
        }
        let mut data = envelope.data.ok_or_else(|| failure(ErrorCode::Protocol))?;
        for part in path {
            data = data
                .as_object_mut()
                .and_then(|object| object.remove(*part))
                .filter(|value| !value.is_null())
                .ok_or_else(|| failure(ErrorCode::Protocol))?;
        }
        let value = serde_json::from_value(data).map_err(|_| failure(ErrorCode::Protocol))?;
        Ok((value, time))
    }
}

/// Slice `QUERIES` once into minimal per-operation documents containing only the
/// requested operation and the fragments it references.
fn operation_query(operation: &str) -> &'static str {
    static SLICED: OnceLock<HashMap<&'static str, String>> = OnceLock::new();
    SLICED
        .get_or_init(build_operation_queries)
        .get(operation)
        .map_or(QUERIES, String::as_str)
}

fn build_operation_queries() -> HashMap<&'static str, String> {
    let mut operations: Vec<(&'static str, &'static str)> = Vec::new();
    let mut fragments: HashMap<&'static str, &'static str> = HashMap::new();
    let bytes = QUERIES.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        while index < bytes.len() && bytes[index].is_ascii_whitespace() {
            index += 1;
        }
        if index >= bytes.len() {
            break;
        }
        let start = index;
        let rest = &QUERIES[index..];
        let (is_fragment, keyword_len) = if rest.starts_with("query ") {
            (false, "query ".len())
        } else if rest.starts_with("mutation ") {
            (false, "mutation ".len())
        } else if rest.starts_with("fragment ") {
            (true, "fragment ".len())
        } else {
            // Skip unexpected line/comment.
            match rest.find('\n') {
                Some(offset) => index += offset + 1,
                None => break,
            }
            continue;
        };
        let name_start = start + keyword_len;
        let mut name_end = name_start;
        while name_end < bytes.len()
            && (bytes[name_end].is_ascii_alphanumeric() || bytes[name_end] == b'_')
        {
            name_end += 1;
        }
        let name = &QUERIES[name_start..name_end];
        let mut depth = 0_usize;
        let mut saw_brace = false;
        let mut cursor = name_end;
        while cursor < bytes.len() {
            match bytes[cursor] {
                b'{' => {
                    depth += 1;
                    saw_brace = true;
                }
                b'}' => {
                    depth = depth.saturating_sub(1);
                    if saw_brace && depth == 0 {
                        cursor += 1;
                        break;
                    }
                }
                _ => {}
            }
            cursor += 1;
        }
        let block = &QUERIES[start..cursor];
        if is_fragment {
            fragments.insert(name, block);
        } else if !name.is_empty() {
            operations.push((name, block));
        }
        index = cursor;
    }
    let mut sliced = HashMap::with_capacity(operations.len());
    for (name, body) in operations {
        let mut document = String::from(body);
        let mut included: HashSet<&'static str> = HashSet::new();
        let mut queue: Vec<&'static str> = vec![body];
        while let Some(source) = queue.pop() {
            for (&frag_name, &frag_body) in &fragments {
                if contains_fragment_spread(source, frag_name) && included.insert(frag_name) {
                    document.push_str("\n\n");
                    document.push_str(frag_body);
                    queue.push(frag_body);
                }
            }
        }
        sliced.insert(name, document);
    }
    sliced
}

fn contains_fragment_spread(source: &str, frag_name: &str) -> bool {
    let bytes = source.as_bytes();
    let mut offset = 0;
    while let Some(pos) = source[offset..].find("...") {
        let after_dots = offset + pos + 3;
        if source[after_dots..].starts_with(frag_name) {
            let after_name = after_dots + frag_name.len();
            let boundary = bytes
                .get(after_name)
                .is_none_or(|b| !b.is_ascii_alphanumeric() && *b != b'_');
            if boundary {
                return true;
            }
        }
        offset = after_dots;
    }
    false
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageInfo {
    has_next_page: bool,
    end_cursor: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slices_every_linear_operation_with_only_its_required_fragments() {
        let all = build_operation_queries();
        for (op, needs_issue, needs_page) in [
            ("LinearConnection", false, false),
            ("LinearConfiguredTeams", false, true),
            ("LinearMe", false, false),
            ("LinearTeams", false, true),
            ("LinearAssignees", false, true),
            ("LinearLabels", false, true),
            ("LinearProjects", false, true),
            ("LinearDiscover", true, true),
            ("LinearFetch", true, true),
            ("LinearIssueLabels", false, true),
            ("LinearRelations", false, true),
            ("LinearComments", false, true),
            ("LinearHistory", false, true),
            ("LinearPublish", true, true),
            ("LinearLocate", true, true),
            ("LinearDestinationTeam", false, false),
            ("LinearPublicationSearch", true, true),
        ] {
            let query = all.get(op).map(String::as_str).unwrap_or("");
            assert!(query.contains(op), "missing {op}");
            assert!(query.len() < QUERIES.len(), "{op} was not sliced");
            assert_eq!(query.contains("fragment LinearIssue"), needs_issue, "{op}");
            assert_eq!(query.contains("fragment LinearPage"), needs_page, "{op}");
        }
    }

    #[test]
    fn fragment_spread_matching_respects_identifier_boundaries() {
        assert!(!contains_fragment_spread(
            "{ ...LinearPageV2 }",
            "LinearPage"
        ));
        assert!(!contains_fragment_spread(
            "{ ...LinearPage_extra }",
            "LinearPage"
        ));
        assert!(contains_fragment_spread("{ ...LinearPage }", "LinearPage"));
        assert!(contains_fragment_spread("{ ...LinearPage}", "LinearPage"));
        assert!(contains_fragment_spread("...LinearPage", "LinearPage"));
        assert!(contains_fragment_spread(
            "{ ...LinearPageV2 ...LinearPage }",
            "LinearPage"
        ));
    }
}
