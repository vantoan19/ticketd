//! Authenticated requests, conditional reads, and rate limits for GitHub.

use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};

use sha2::{Digest, Sha256};

use super::{
    SourceError,
    credentials::Secret,
    gh, primary_reset_after, request_headers, request_is_limited, response_message,
    retry_after_header,
    transport::{HttpRequest, HttpResponse, HttpTransport, Method, UreqTransport},
};

const TIMEOUT: Duration = Duration::from_secs(30);

const CACHE_ENTRIES: usize = 512;
const CACHE_BYTES: usize = 16 * 1024 * 1024;
const RATE_LIMIT_FALLBACK: u64 = 60;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Operation {
    Read,
    GraphQl,
    Write,
}

impl Operation {
    fn bucket(self, endpoint: &str) -> &'static str {
        if self == Self::GraphQl {
            "graphql"
        } else if url::Url::parse(endpoint).is_ok_and(|url| {
            let path = url.path().trim_start_matches('/');
            path.strip_prefix("api/v3/")
                .unwrap_or(path)
                .starts_with("search/")
        }) {
            "search"
        } else {
            "core"
        }
    }
}

#[derive(Default)]
struct Shared {
    limits: HashMap<(String, &'static str), RateLimits>,
    entries: HashMap<CacheKey, CacheEntry>,
    order: VecDeque<(CacheKey, Arc<()>)>,
    bytes: usize,
}

#[derive(Default)]
struct RateLimits {
    primary: HashMap<[u8; 32], Instant>,
    shared: Option<Instant>,
}

#[derive(Debug)]
pub(crate) enum RequestError {
    Source(SourceError),
    SharedRateLimit(u64),
    CombinedRateLimit { primary: u64, shared: u64 },
    LocalPrimaryRateLimit { primary: u64, shared: Option<u64> },
}

impl RequestError {
    // A PR hold can persist the credential's primary reset. The shared pause stays in Api.
    pub(crate) fn into_credential_error(self) -> SourceError {
        match self {
            Self::CombinedRateLimit { primary, .. }
            | Self::LocalPrimaryRateLimit { primary, .. } => SourceError::RateLimited {
                retry_after_secs: Some(primary),
            },
            error => error.into(),
        }
    }
}

impl From<SourceError> for RequestError {
    fn from(error: SourceError) -> Self {
        Self::Source(error)
    }
}

impl From<RequestError> for SourceError {
    fn from(error: RequestError) -> Self {
        match error {
            RequestError::Source(error) => error,
            RequestError::SharedRateLimit(seconds) => Self::RateLimited {
                retry_after_secs: Some(seconds),
            },
            RequestError::CombinedRateLimit { primary, shared } => Self::RateLimited {
                retry_after_secs: Some(primary.max(shared)),
            },
            RequestError::LocalPrimaryRateLimit { primary, shared } => Self::RateLimited {
                retry_after_secs: Some(primary.max(shared.unwrap_or(0))),
            },
        }
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct CacheKey {
    credential: [u8; 32],
    host: String,
    endpoint: String,
}

#[derive(Clone)]
struct CacheEntry {
    // A 304 can update headers without replacing the representation.
    generation: Arc<()>,
    status: u16,
    headers: BTreeMap<String, String>,
    body: Arc<Vec<u8>>,
}

impl CacheEntry {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(String::as_str)
    }

    fn to_http_response(&self) -> HttpResponse {
        HttpResponse {
            status: self.status,
            headers: self.headers.clone(),
            body: self.body.as_ref().clone(),
        }
    }
}

impl Shared {
    fn remove(&mut self, key: &CacheKey) {
        if let Some(previous) = self.entries.remove(key) {
            self.bytes -= previous.body.len();
        }
    }

    fn store(&mut self, key: CacheKey, response: HttpResponse) {
        self.remove(&key);
        if headers_forbid_storage(&response.headers) {
            return;
        }
        let generation = Arc::new(());
        self.bytes += response.body.len();
        self.entries.insert(
            key.clone(),
            CacheEntry {
                generation: Arc::clone(&generation),
                status: response.status,
                headers: response.headers,
                body: Arc::new(response.body),
            },
        );
        self.order.push_back((key, generation));
        while self.bytes > CACHE_BYTES || self.entries.len() > CACHE_ENTRIES {
            let Some((evict_key, evict_generation)) = self.order.pop_front() else {
                break;
            };
            if self
                .entries
                .get(&evict_key)
                .is_some_and(|entry| Arc::ptr_eq(&entry.generation, &evict_generation))
                && let Some(evicted) = self.entries.remove(&evict_key)
            {
                self.bytes -= evicted.body.len();
            }
        }
        if self.order.len() > CACHE_ENTRIES * 4 {
            self.order.retain(|(candidate, candidate_generation)| {
                self.entries
                    .get(candidate)
                    .is_some_and(|entry| Arc::ptr_eq(&entry.generation, candidate_generation))
            });
        }
    }

    fn revalidate(
        &mut self,
        key: &CacheKey,
        observed: &CacheEntry,
        headers: BTreeMap<String, String>,
    ) -> HttpResponse {
        if let Some(current) = self
            .entries
            .get_mut(key)
            .filter(|entry| Arc::ptr_eq(&entry.generation, &observed.generation))
        {
            current.headers.extend(headers);
            let response = current.to_http_response();
            if headers_forbid_storage(&response.headers) {
                self.remove(key);
            }
            return response;
        }
        let mut merged = observed.to_http_response();
        merged.headers.extend(headers);
        merged
    }
}

fn headers_forbid_storage(headers: &BTreeMap<String, String>) -> bool {
    headers.get("cache-control").is_some_and(|value| {
        value
            .split(',')
            .any(|directive| directive.trim().eq_ignore_ascii_case("no-store"))
    })
}

type TokenLookup =
    dyn Fn(&str, Option<&str>, Duration) -> Result<Secret, SourceError> + Send + Sync;

type RequestBudget = dyn Fn(Instant) -> Result<(), SourceError> + Send + Sync;

#[derive(Clone)]
pub(super) struct Api {
    lookup: Arc<TokenLookup>,
    transport: Arc<dyn HttpTransport>,
    state: Arc<Mutex<Shared>>,
    credential: Option<(Arc<Secret>, [u8; 32])>,
    account: Option<String>,
    request_budget: Option<Arc<RequestBudget>>,
}

impl Api {
    pub(super) fn new(
        lookup: impl Fn(&str, Option<&str>, Duration) -> Result<Secret, SourceError>
        + Send
        + Sync
        + 'static,
        transport: impl HttpTransport + 'static,
    ) -> Self {
        Self {
            lookup: Arc::new(lookup),
            transport: Arc::new(transport),
            state: Arc::default(),
            credential: None,
            account: None,
            request_budget: None,
        }
    }

    pub(super) fn system() -> Self {
        static API: OnceLock<Api> = OnceLock::new();
        API.get_or_init(|| Self::new(gh::token, UreqTransport::new()))
            .clone()
    }

    pub(super) fn with_request_budget(
        mut self,
        budget: impl Fn(Instant) -> Result<(), SourceError> + Send + Sync + 'static,
    ) -> Self {
        self.request_budget = Some(Arc::new(budget));
        self
    }

    pub(super) fn for_account(&self, account: Option<&str>) -> Self {
        let mut scoped = self.clone();
        scoped.credential = None;
        scoped.account = account.map(str::to_owned);
        scoped
    }

    pub(super) fn with_account_if_unset(&self, account: Option<&str>) -> Self {
        if self.credential.is_none() && self.account.is_none() && account.is_some() {
            self.for_account(account)
        } else {
            self.clone()
        }
    }

    pub(super) fn needs_named_scope(&self, account: Option<&str>) -> bool {
        self.credential.is_none() && (self.account.is_some() || account.is_some())
    }

    pub(super) fn for_workflow(&self, host: &str) -> Result<Self, SourceError> {
        if self.credential.is_some() {
            return Ok(self.clone());
        }
        let mut scoped = self.clone();
        scoped.credential = Some(self.credential(host, TIMEOUT)?);
        Ok(scoped)
    }

    pub(super) fn credential_fingerprint(&self) -> Option<[u8; 32]> {
        self.credential
            .as_ref()
            .map(|(_, fingerprint)| *fingerprint)
    }

    fn credential(
        &self,
        host: &str,
        timeout: Duration,
    ) -> Result<(Arc<Secret>, [u8; 32]), SourceError> {
        if let Some(credential) = &self.credential {
            return Ok(credential.clone());
        }
        let token = (self.lookup)(host, self.account.as_deref(), timeout)?;
        let fingerprint = Sha256::digest(token.expose().as_bytes()).into();
        Ok((Arc::new(token), fingerprint))
    }

    pub(super) fn request(
        &self,
        host: &str,
        endpoint: &str,
        operation: Operation,
        body: Option<&[u8]>,
        deadline: Option<Instant>,
    ) -> Result<HttpResponse, RequestError> {
        let now = Instant::now();
        let stop = deadline.map_or(now + TIMEOUT, |deadline| (now + TIMEOUT).min(deadline));
        let bucket = (host.to_owned(), operation.bucket(endpoint));
        // Resolve the token first so a shared pause can't mask its primary reset.
        let (token, fingerprint) = self.credential(host, request_timeout(stop, operation)?)?;
        let cache_key =
            (operation == Operation::Read && !endpoint.ends_with("/user")).then(|| CacheKey {
                credential: fingerprint,
                host: host.to_owned(),
                endpoint: endpoint.to_owned(),
            });
        let cached = cache_key
            .as_ref()
            .and_then(|key| self.state.lock().ok()?.entries.get(key).cloned());
        let mut headers = request_headers(&token, body.is_some());
        if let Some(etag) = cached.as_ref().and_then(|entry| entry.header("etag")) {
            headers.push(("If-None-Match".into(), etag.to_owned()));
        }
        let request = HttpRequest {
            method: match operation {
                Operation::Read => Method::Get,
                Operation::GraphQl | Operation::Write => Method::Post,
            },
            url: endpoint.to_owned(),
            headers,
            body: body.map(<[u8]>::to_vec),
        };

        let mut backoffs = [Duration::from_millis(250), Duration::from_secs(1)].into_iter();
        loop {
            self.check_rate_limit(&bucket, &fingerprint)?;
            if let Some(budget) = &self.request_budget {
                budget(stop)?;
                self.check_rate_limit(&bucket, &fingerprint)?;
            }
            let timeout = request_timeout(stop, operation)?;
            let result = self.transport.send(&request, timeout);
            let retry = match &result {
                Ok(response) => (500..600).contains(&response.status),
                Err(_) => true,
            };
            if operation != Operation::Write
                && retry
                && let Some(delay) = backoffs.next()
                && delay < stop.saturating_duration_since(Instant::now())
            {
                std::thread::sleep(delay);
                continue;
            }
            let response = result.map_err(|error| {
                if operation == Operation::Write && error.before_send {
                    SourceError::NotSent("Could not reach GitHub. The issue was never sent.".into())
                } else {
                    SourceError::Unavailable(
                        "Could not reach GitHub. Check your network connection and try again."
                            .into(),
                    )
                }
                .with_detail(error)
            })?;
            let graphql_limit = graphql_rate_limit(&response, operation);
            let provider_limited = request_is_limited(&response) || graphql_limit.is_some();
            let (primary, shared) = if provider_limited {
                let primary = (response.header("x-ratelimit-remaining") == Some("0")).then(|| {
                    primary_reset_after(&response)
                        .unwrap_or(RATE_LIMIT_FALLBACK)
                        .max(1)
                });
                let retry_after = retry_after_header(&response);
                let secondary = retry_after.is_some()
                    || matches!(graphql_limit, Some(GraphqlRateLimit::Secondary))
                    || response_message(&response)
                        .is_some_and(|message| is_secondary_limit(&message.to_ascii_lowercase()));
                let shared = (primary.is_none() || secondary)
                    .then(|| retry_after.unwrap_or(RATE_LIMIT_FALLBACK).max(1));
                (primary, shared)
            } else if (200..300).contains(&response.status) || response.status == 304 {
                // A successful response can spend the last of the credential's primary quota.
                (
                    primary_reset_after(&response).filter(|seconds| *seconds > 0),
                    None,
                )
            } else {
                (None, None)
            };
            if (primary.is_some() || shared.is_some())
                && let Ok(mut state) = self.state.lock()
            {
                let limits = state.limits.entry(bucket.clone()).or_default();
                let now = Instant::now();
                if let Some(reset) =
                    primary.and_then(|seconds| now.checked_add(Duration::from_secs(seconds)))
                {
                    limits
                        .primary
                        .entry(fingerprint)
                        .and_modify(|until| *until = (*until).max(reset))
                        .or_insert(reset);
                }
                if let Some(retry) =
                    shared.and_then(|seconds| now.checked_add(Duration::from_secs(seconds)))
                {
                    // The secondary pause belongs to the host and bucket in this process.
                    limits.shared = limits.shared.max(Some(retry));
                }
            }
            if provider_limited {
                rate_limit_result(primary, shared)?;
            }
            if response.status == 304 {
                let cached = cached.as_ref().ok_or_else(|| {
                    SourceError::Protocol("GitHub returned 304 without a cached response".into())
                })?;
                if let Some(key) = &cache_key
                    && let Ok(mut state) = self.state.lock()
                {
                    return Ok(state.revalidate(key, cached, response.headers));
                }
                let mut merged = cached.to_http_response();
                merged.headers.extend(response.headers);
                return Ok(merged);
            }
            if let Some(key) = cache_key
                && let Ok(mut state) = self.state.lock()
            {
                if response.status == 200 && response.header("etag").is_some() {
                    state.store(key, response.clone());
                } else if response.status < 500 {
                    state.remove(&key);
                }
            }
            return Ok(response);
        }
    }

    pub(super) fn retry_until(
        &self,
        host: &str,
        endpoint: &str,
        operation: Operation,
        fingerprint: Option<&[u8; 32]>,
    ) -> Option<Instant> {
        let state = self.state.lock().ok()?;
        let limits = state
            .limits
            .get(&(host.to_owned(), operation.bucket(endpoint)))?;
        limits
            .shared
            .max(fingerprint.and_then(|key| limits.primary.get(key).copied()))
    }

    fn check_rate_limit(
        &self,
        bucket: &(String, &'static str),
        fingerprint: &[u8; 32],
    ) -> Result<(), RequestError> {
        if let Ok(mut state) = self.state.lock() {
            let now = Instant::now();
            state.limits.retain(|_, limits| {
                limits.primary.retain(|_, until| *until > now);
                limits.shared = limits.shared.filter(|until| *until > now);
                !limits.primary.is_empty() || limits.shared.is_some()
            });
            if let Some(limits) = state.limits.get(bucket) {
                let seconds = |until: Instant| retry_seconds(until.duration_since(now));
                let shared = limits.shared.map(seconds);
                if let Some(primary) = limits.primary.get(fingerprint).copied().map(seconds) {
                    return Err(RequestError::LocalPrimaryRateLimit { primary, shared });
                }
                if let Some(shared) = shared {
                    return Err(RequestError::SharedRateLimit(shared));
                }
            }
        }
        Ok(())
    }
}

fn rate_limit_result(primary: Option<u64>, shared: Option<u64>) -> Result<(), RequestError> {
    match (primary, shared) {
        (Some(primary), Some(shared)) => Err(RequestError::CombinedRateLimit { primary, shared }),
        (Some(seconds), None) => Err(SourceError::RateLimited {
            retry_after_secs: Some(seconds),
        }
        .into()),
        (None, Some(seconds)) => Err(RequestError::SharedRateLimit(seconds)),
        (None, None) => Ok(()),
    }
}

fn retry_seconds(wait: Duration) -> u64 {
    wait.as_secs()
        .saturating_add(u64::from(wait.subsec_nanos() > 0))
}

fn request_timeout(stop: Instant, operation: Operation) -> Result<Duration, SourceError> {
    let timeout = stop.saturating_duration_since(Instant::now());
    if timeout.is_zero() {
        return Err(if operation == Operation::Write {
            SourceError::NotSent("The publication deadline passed before GitHub was called.".into())
        } else {
            SourceError::Unavailable("the GitHub request timed out".into())
        });
    }
    Ok(timeout)
}

enum GraphqlRateLimit {
    Secondary,
    Other,
}

fn is_secondary_limit(message: &str) -> bool {
    message.contains("secondary rate limit")
}

#[derive(serde::Deserialize)]
struct GraphqlErrorProbe {
    #[serde(default)]
    errors: Option<Vec<GraphqlErrorEntry>>,
}

#[derive(serde::Deserialize)]
struct GraphqlErrorEntry {
    #[serde(default, rename = "type", deserialize_with = "opt_str")]
    kind: Option<String>,
    #[serde(default, deserialize_with = "opt_str")]
    message: Option<String>,
}

fn opt_str<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct OptStr;

    impl<'de> serde::de::Visitor<'de> for OptStr {
        type Value = Option<String>;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("any JSON value")
        }

        fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
            Ok(Some(v.to_owned()))
        }

        fn visit_string<E>(self, v: String) -> Result<Self::Value, E> {
            Ok(Some(v))
        }

        fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_none<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_seq<A: serde::de::SeqAccess<'de>>(
            self,
            mut seq: A,
        ) -> Result<Self::Value, A::Error> {
            while seq.next_element::<serde::de::IgnoredAny>()?.is_some() {}
            Ok(None)
        }

        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut map: A,
        ) -> Result<Self::Value, A::Error> {
            while map
                .next_entry::<serde::de::IgnoredAny, serde::de::IgnoredAny>()?
                .is_some()
            {}
            Ok(None)
        }
    }

    deserializer.deserialize_any(OptStr)
}

fn graphql_rate_limit(response: &HttpResponse, operation: Operation) -> Option<GraphqlRateLimit> {
    if operation != Operation::GraphQl {
        return None;
    }
    let probe = serde_json::from_slice::<GraphqlErrorProbe>(&response.body).ok()?;
    let mut limit = None;
    for error in probe.errors? {
        let message = error.message.as_deref().map(str::to_ascii_lowercase);
        if message.as_deref().is_some_and(is_secondary_limit) {
            return Some(GraphqlRateLimit::Secondary);
        }
        if error.kind.as_deref() == Some("RATE_LIMITED")
            || message.is_some_and(|message| message.contains("rate limit"))
        {
            limit = Some(GraphqlRateLimit::Other);
        }
    }
    limit
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn credential(_: &str, _: Option<&str>, _: Duration) -> Result<Secret, SourceError> {
        Ok(Secret::new("fixture-token"))
    }

    fn epoch_seconds() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs()
    }

    fn remaining_seconds(
        until: Instant,
        before: Instant,
        after: Instant,
    ) -> std::ops::RangeInclusive<u64> {
        retry_seconds(until.saturating_duration_since(after))
            ..=retry_seconds(until.saturating_duration_since(before))
    }

    #[test]
    fn unchanged_reads_reuse_only_the_current_credentials_representation() {
        let calls = AtomicUsize::new(0);
        let api = Api::new(
            |_, account, _| Ok(Secret::new(account.unwrap_or("fixture-token"))),
            move |request: &HttpRequest| {
                let call = calls.fetch_add(1, Ordering::Relaxed);
                let validator = request
                    .headers
                    .iter()
                    .find(|(key, _)| key == "If-None-Match")
                    .map(|(_, value)| value.as_str());
                assert_eq!(validator, (call == 1 || call == 2).then_some("\"one\""));
                Ok(match call {
                    0 | 3 => HttpResponse {
                        status: 200,
                        headers: [("etag".into(), "\"one\"".into())].into(),
                        body: vec![call as u8],
                    },
                    1 => HttpResponse {
                        status: 304,
                        headers: [("link".into(), "updated link".into())].into(),
                        ..Default::default()
                    },
                    2 => HttpResponse {
                        status: 304,
                        ..Default::default()
                    },
                    _ => panic!("unexpected repository request"),
                })
            },
        );
        let address = "https://api.github.com/user/repos";
        let read = |api: &Api| {
            api.request("github.com", address, Operation::Read, None, None)
                .unwrap()
        };
        let first = read(&api);
        let unchanged = read(&api);
        assert_eq!(unchanged.body, first.body);
        assert_eq!(unchanged.header("link"), Some("updated link"));
        assert_eq!(read(&api).header("link"), unchanged.header("link"));
        assert_ne!(read(&api.for_account(Some("other-token"))).body, first.body);
    }

    #[test]
    fn concurrent_304s_merge_headers_until_the_representation_changes() {
        let mut cache = Shared::default();
        let key = CacheKey {
            credential: [0; 32],
            host: "github.com".into(),
            endpoint: "https://api.github.com/user/repos".into(),
        };
        cache.store(
            key.clone(),
            HttpResponse {
                status: 200,
                headers: [("link".into(), "old page".into())].into(),
                body: vec![1],
            },
        );
        let observed = cache.entries[&key].clone();

        cache.revalidate(&key, &observed, BTreeMap::new());
        cache.revalidate(&key, &observed, [("link".into(), "new page".into())].into());
        assert_eq!(cache.entries[&key].header("link"), Some("new page"));

        cache.store(
            key.clone(),
            HttpResponse {
                status: 200,
                body: vec![2],
                ..Default::default()
            },
        );
        let late = cache.revalidate(
            &key,
            &observed,
            [("link".into(), "obsolete page".into())].into(),
        );
        assert_eq!(late.body, [1]);
        assert_eq!(cache.entries[&key].body.as_slice(), [2]);
        assert_eq!(cache.entries[&key].header("link"), None);
    }

    #[test]
    fn no_store_responses_leave_no_validator_for_the_next_read() {
        let calls = AtomicUsize::new(0);
        let api = Api::new(credential, move |request: &HttpRequest| {
            let call = calls.fetch_add(1, Ordering::Relaxed);
            assert_eq!(
                request
                    .headers
                    .iter()
                    .any(|(key, _)| key == "If-None-Match"),
                call == 2
            );
            let mut headers = BTreeMap::from([("etag".into(), r#""one""#.into())]);
            if call == 0 || call == 2 {
                headers.insert("cache-control".into(), "private, No-Store".into());
            }
            Ok(if call == 2 {
                HttpResponse {
                    status: 304,
                    headers,
                    ..Default::default()
                }
            } else {
                HttpResponse {
                    status: 200,
                    headers,
                    body: vec![call as u8],
                }
            })
        });
        let read = || {
            api.request(
                "github.com",
                "https://api.github.com/user/repos",
                Operation::Read,
                None,
                None,
            )
            .unwrap()
        };
        assert_eq!(read().body, [0]);
        assert_eq!(read().body, [1]);
        assert_eq!(read().body, [1]);
        assert_eq!(read().body, [3]);
    }

    #[test]
    fn a_secondary_limit_uses_the_short_fallback_despite_a_primary_reset() {
        let api = Api::new(credential, |_: &HttpRequest| {
            let reset = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs()
                + 3600;
            Ok(HttpResponse {
                status: 403,
                headers: [
                    ("x-ratelimit-remaining".into(), "100".into()),
                    ("x-ratelimit-reset".into(), reset.to_string()),
                ]
                .into(),
                body: br#"{"message":"You have exceeded a secondary rate limit."}"#.to_vec(),
            })
        });
        let result = api.request(
            "github.com",
            "https://api.github.com/user",
            Operation::Read,
            None,
            None,
        );
        assert!(matches!(
            result,
            Err(RequestError::SharedRateLimit(RATE_LIMIT_FALLBACK))
        ));
    }

    #[test]
    fn a_rate_limit_pauses_only_the_reported_host_and_bucket() {
        let calls = Arc::new(AtomicUsize::new(0));
        let counted = calls.clone();
        let api = Api::new(credential, move |_: &HttpRequest| {
            Ok(if counted.fetch_add(1, Ordering::Relaxed) == 0 {
                HttpResponse {
                    status: 403,
                    headers: [("x-ratelimit-remaining".into(), "0".into())].into(),
                    ..Default::default()
                }
            } else {
                HttpResponse {
                    status: 200,
                    ..Default::default()
                }
            })
        });
        let request =
            |host, endpoint, operation| api.request(host, endpoint, operation, None, None);
        assert!(matches!(
            request("github.com", "https://api.github.com/user", Operation::Read),
            Err(RequestError::Source(SourceError::RateLimited {
                retry_after_secs: Some(RATE_LIMIT_FALLBACK)
            }))
        ));
        assert!(matches!(
            request(
                "github.com",
                "https://api.github.com/repos/o/r/issues",
                Operation::Write
            ),
            Err(RequestError::LocalPrimaryRateLimit { shared: None, .. })
        ));
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        assert!(
            request(
                "github.com",
                "https://api.github.com/graphql",
                Operation::GraphQl
            )
            .is_ok()
        );
        assert!(
            request(
                "github.example",
                "https://github.example/api/v3/user",
                Operation::Read
            )
            .is_ok()
        );
        assert_eq!(calls.load(Ordering::Relaxed), 3);
    }

    #[test]
    fn a_successful_last_page_pauses_its_credential_after_returning_the_page() {
        const FIRST_PAGE: &[u8] = br#"{"data":{"node":{"pageInfo":{"hasNextPage":true}}}}"#;
        const LAST_PAGE: &[u8] = br#"{"data":{"node":{"pageInfo":{"hasNextPage":false}}}}"#;
        let primary_reset = epoch_seconds() + 600;
        let calls = Arc::new(AtomicUsize::new(0));
        let counted = calls.clone();
        let budget = Arc::new(AtomicUsize::new(0));
        let spent = budget.clone();
        let api = Api::new(
            |_, account, _| Ok(Secret::new(account.unwrap_or("selected-fixture-token"))),
            move |_: &HttpRequest| {
                let (remaining, body) = match counted.fetch_add(1, Ordering::Relaxed) {
                    0 | 2 => ("1", FIRST_PAGE),
                    1 => ("0", LAST_PAGE),
                    _ => panic!("unexpected GraphQL request"),
                };
                Ok(HttpResponse {
                    status: 200,
                    headers: [
                        ("x-ratelimit-remaining".into(), remaining.into()),
                        ("x-ratelimit-reset".into(), primary_reset.to_string()),
                    ]
                    .into(),
                    body: body.to_vec(),
                })
            },
        )
        .with_request_budget(move |_| {
            spent.fetch_add(1, Ordering::Relaxed);
            Ok(())
        });
        let host = "github.com";
        let endpoint = "https://api.github.com/graphql";
        let selected = api.for_workflow(host).unwrap();
        let other = api
            .for_account(Some("other-fixture-token"))
            .for_workflow(host)
            .unwrap();
        let request =
            |api: &Api| api.request(host, endpoint, Operation::GraphQl, Some(b"{}"), None);
        assert_eq!(request(&selected).unwrap().body, FIRST_PAGE);

        let wall_before = epoch_seconds();
        let before = Instant::now();
        assert_eq!(request(&selected).unwrap().body, LAST_PAGE);
        let after = Instant::now();
        let wall_after = epoch_seconds();
        let until = api
            .retry_until(
                host,
                endpoint,
                Operation::GraphQl,
                selected.credential_fingerprint().as_ref(),
            )
            .unwrap();
        let earliest = before + Duration::from_secs(primary_reset.saturating_sub(wall_after));
        let latest = after + Duration::from_secs(primary_reset.saturating_sub(wall_before));
        assert!((earliest..=latest).contains(&until));

        let before = Instant::now();
        let paused = request(&selected);
        let after = Instant::now();
        assert!(matches!(
            paused,
            Err(RequestError::LocalPrimaryRateLimit { primary, shared: None })
                if remaining_seconds(until, before, after).contains(&primary)
        ));
        assert_eq!(calls.load(Ordering::Relaxed), 2);
        assert_eq!(budget.load(Ordering::Relaxed), 2);
        assert_eq!(request(&other).unwrap().body, FIRST_PAGE);
        assert_eq!(calls.load(Ordering::Relaxed), 3);
        assert_eq!(budget.load(Ordering::Relaxed), 3);
    }

    #[test]
    fn a_successful_response_uses_the_provider_clock_for_the_primary_reset() {
        const SERVER_DATE: &str = "Sun, 06 Nov 1994 08:49:37 GMT";
        const SERVER_EPOCH: u64 = 784_111_777;
        const WAIT: Duration = Duration::from_secs(600);
        const LAST_PAGE: &[u8] = br#"{"data":{"node":{"pageInfo":{"hasNextPage":false}}}}"#;
        let primary_reset = SERVER_EPOCH + WAIT.as_secs();
        assert!(primary_reset < epoch_seconds());
        let calls = Arc::new(AtomicUsize::new(0));
        let counted = calls.clone();
        let api = Api::new(
            |_, account, _| Ok(Secret::new(account.unwrap_or("selected-fixture-token"))),
            move |_: &HttpRequest| {
                Ok(if counted.fetch_add(1, Ordering::Relaxed) == 0 {
                    HttpResponse {
                        status: 200,
                        headers: [
                            ("date".into(), SERVER_DATE.into()),
                            ("x-ratelimit-remaining".into(), "0".into()),
                            ("x-ratelimit-reset".into(), primary_reset.to_string()),
                        ]
                        .into(),
                        body: LAST_PAGE.to_vec(),
                    }
                } else {
                    HttpResponse {
                        status: 200,
                        ..Default::default()
                    }
                })
            },
        );
        let host = "github.com";
        let endpoint = "https://api.github.com/graphql";
        let selected = api.for_workflow(host).unwrap();
        let other = api
            .for_account(Some("other-fixture-token"))
            .for_workflow(host)
            .unwrap();
        let request =
            |api: &Api| api.request(host, endpoint, Operation::GraphQl, Some(b"{}"), None);

        let before = Instant::now();
        assert_eq!(request(&selected).unwrap().body, LAST_PAGE);
        let after = Instant::now();
        let until = api
            .retry_until(
                host,
                endpoint,
                Operation::GraphQl,
                selected.credential_fingerprint().as_ref(),
            )
            .unwrap();
        assert!((before + WAIT..=after + WAIT).contains(&until));

        let selected =
            selected.with_request_budget(|_| panic!("a paused request must not spend its budget"));
        assert!(matches!(
            request(&selected),
            Err(RequestError::LocalPrimaryRateLimit { shared: None, .. })
        ));
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        assert!(request(&other).is_ok());
        assert_eq!(calls.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn a_combined_rate_limit_tracks_shared_retry_and_primary_reset() {
        let primary_reset = epoch_seconds() + 600;
        let calls = Arc::new(AtomicUsize::new(0));
        let counted = calls.clone();
        let api = Api::new(
            |_, account, _| Ok(Secret::new(account.unwrap_or("selected-fixture-token"))),
            move |_: &HttpRequest| {
                Ok(if counted.fetch_add(1, Ordering::Relaxed) == 0 {
                    HttpResponse {
                        status: 200,
                        headers: [
                            ("date".into(), "invalid date".into()),
                            ("x-ratelimit-remaining".into(), "0".into()),
                            ("x-ratelimit-reset".into(), primary_reset.to_string()),
                            ("retry-after".into(), "30".into()),
                        ]
                        .into(),
                        body: br#"{"errors":[{"type":"RATE_LIMITED"}]}"#.to_vec(),
                    }
                } else {
                    HttpResponse {
                        status: 200,
                        ..Default::default()
                    }
                })
            },
        );
        let host = "github.com";
        let selected = api.for_workflow(host).unwrap();
        let other = api
            .for_account(Some("other-fixture-token"))
            .for_workflow(host)
            .unwrap();
        let request = |api: &Api| {
            api.request(
                host,
                "https://api.github.com/graphql",
                Operation::GraphQl,
                Some(b"{}"),
                None,
            )
        };
        let primary_seconds = || primary_reset.saturating_sub(epoch_seconds()).max(1);
        let most_seconds = primary_seconds();
        let initial = request(&selected);
        let expected = primary_seconds()..=most_seconds;
        assert!(matches!(
            &initial,
            Err(RequestError::CombinedRateLimit { primary, shared: 30 }) if expected.contains(primary)
        ));
        assert!(matches!(
            initial.map_err(SourceError::from),
            Err(SourceError::RateLimited {
                retry_after_secs: Some(seconds),
            }) if expected.contains(&seconds)
        ));

        let bucket = (host.to_owned(), "graphql");
        let (primary_until, shared_until) = {
            let state = api.state.lock().unwrap();
            let limits = &state.limits[&bucket];
            let fingerprint = selected.credential_fingerprint().unwrap();
            (limits.primary[&fingerprint], limits.shared.unwrap())
        };
        let unbound = api
            .clone()
            .with_request_budget(|_| panic!("a paused request must not spend its budget"));
        let before = Instant::now();
        let combined = request(&unbound);
        let after = Instant::now();
        assert!(matches!(
            combined,
            Err(RequestError::LocalPrimaryRateLimit { primary, shared: Some(shared) })
                if remaining_seconds(primary_until, before, after).contains(&primary)
                    && remaining_seconds(shared_until, before, after).contains(&shared)
        ));
        let before = Instant::now();
        let shared = request(&other);
        let after = Instant::now();
        assert!(matches!(
            shared,
            Err(RequestError::SharedRateLimit(seconds))
                if remaining_seconds(shared_until, before, after).contains(&seconds)
        ));
        assert_eq!(calls.load(Ordering::Relaxed), 1);

        api.state
            .lock()
            .unwrap()
            .limits
            .get_mut(&bucket)
            .unwrap()
            .shared = Some(Instant::now() - Duration::from_secs(1));
        assert!(request(&other).is_ok());
        assert!(matches!(
            request(&selected),
            Err(RequestError::LocalPrimaryRateLimit { shared: None, .. })
        ));
        assert_eq!(calls.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn a_primary_limit_pauses_only_the_selected_credential() {
        let calls = Arc::new(AtomicUsize::new(0));
        let counted = calls.clone();
        let api = Api::new(
            |_, account, _| {
                Ok(Secret::new(match account {
                    Some("other") => "second-fixture-token",
                    _ => "first-fixture-token",
                }))
            },
            move |_: &HttpRequest| {
                Ok(if counted.fetch_add(1, Ordering::Relaxed) == 0 {
                    HttpResponse {
                        status: 200,
                        headers: [("x-ratelimit-remaining".into(), "0".into())].into(),
                        body: br#"{"errors":[{"type":"RATE_LIMITED"}]}"#.to_vec(),
                    }
                } else {
                    HttpResponse {
                        status: 200,
                        ..Default::default()
                    }
                })
            },
        );
        let request = |account| {
            api.for_account(account)
                .for_workflow("github.com")
                .unwrap()
                .request(
                    "github.com",
                    "https://api.github.com/graphql",
                    Operation::GraphQl,
                    Some(b"{}"),
                    None,
                )
        };

        assert!(matches!(
            request(Some("first")),
            Err(RequestError::Source(SourceError::RateLimited { .. }))
        ));
        assert!(request(Some("other")).is_ok());
        assert!(matches!(
            request(None),
            Err(RequestError::LocalPrimaryRateLimit { shared: None, .. })
        ));
        assert_eq!(calls.load(Ordering::Relaxed), 2);
    }
}
