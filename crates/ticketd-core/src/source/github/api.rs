//! Authenticated requests, conditional reads, and rate limits for GitHub.

use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};

use sha2::{Digest, Sha256};

use super::{
    SourceError,
    credentials::Secret,
    gh, request_headers, request_is_limited, retry_after,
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
    limits: HashMap<(String, &'static str), Instant>,
    entries: VecDeque<(CacheKey, Arc<HttpResponse>)>,
    bytes: usize,
}

#[derive(PartialEq, Eq)]
struct CacheKey {
    credential: [u8; 32],
    host: String,
    endpoint: String,
}

impl Shared {
    fn remove(&mut self, key: &CacheKey) {
        if let Some(index) = self
            .entries
            .iter()
            .position(|(candidate, _)| candidate == key)
            && let Some((_, previous)) = self.entries.remove(index)
        {
            self.bytes -= previous.body.len();
        }
    }

    fn store(&mut self, key: CacheKey, response: HttpResponse) {
        self.remove(&key);
        self.bytes += response.body.len();
        self.entries.push_back((key, Arc::new(response)));
        while self.bytes > CACHE_BYTES || self.entries.len() > CACHE_ENTRIES {
            if let Some((_, evicted)) = self.entries.pop_front() {
                self.bytes -= evicted.body.len();
            }
        }
    }
}

type TokenLookup =
    dyn Fn(&str, Option<&str>, Duration) -> Result<Secret, SourceError> + Send + Sync;

#[derive(Clone)]
pub(super) struct Api {
    lookup: Arc<TokenLookup>,
    transport: Arc<dyn HttpTransport>,
    state: Arc<Mutex<Shared>>,
    credential: Option<(Arc<Secret>, [u8; 32])>,
    account: Option<String>,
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
        }
    }

    pub(super) fn system() -> Self {
        static API: OnceLock<Api> = OnceLock::new();
        API.get_or_init(|| Self::new(gh::token, UreqTransport::new()))
            .clone()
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
    ) -> Result<HttpResponse, SourceError> {
        let now = Instant::now();
        let stop = deadline.map_or(now + TIMEOUT, |deadline| (now + TIMEOUT).min(deadline));
        let bucket = (host.to_owned(), operation.bucket(endpoint));
        self.check_rate_limit(&bucket)?;
        let (token, fingerprint) = self.credential(host, request_timeout(stop, operation)?)?;
        let cache_key =
            (operation == Operation::Read && !endpoint.ends_with("/user")).then(|| CacheKey {
                credential: fingerprint,
                host: host.to_owned(),
                endpoint: endpoint.to_owned(),
            });
        let cached = cache_key.as_ref().and_then(|key| {
            self.state
                .lock()
                .ok()?
                .entries
                .iter()
                .find(|(existing, _)| existing == key)
                .map(|(_, response)| response.clone())
        });
        let mut headers = request_headers(&token, body.is_some());
        if let Some(etag) = cached.as_ref().and_then(|response| response.header("etag")) {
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
            self.check_rate_limit(&bucket)?;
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
            let mut response = result.map_err(|error| {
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
            if request_is_limited(&response) || graphql_rate_limit(&response, operation) {
                let seconds = retry_after(&response).unwrap_or(RATE_LIMIT_FALLBACK).max(1);
                if let Ok(mut state) = self.state.lock()
                    && let Some(reset) = Instant::now().checked_add(Duration::from_secs(seconds))
                {
                    state
                        .limits
                        .entry(bucket)
                        .and_modify(|until| *until = (*until).max(reset))
                        .or_insert(reset);
                }
                return Err(SourceError::RateLimited {
                    retry_after_secs: Some(seconds),
                });
            }
            if response.status == 304 {
                let cached = cached.as_ref().ok_or_else(|| {
                    SourceError::Protocol("GitHub returned 304 without a cached response".into())
                })?;
                // A 304 updates metadata for the response that supplied the validator.
                let mut merged = cached.as_ref().clone();
                merged.headers.append(&mut response.headers);
                if let Some(key) = &cache_key
                    && let Ok(mut state) = self.state.lock()
                    && let Some((_, entry)) = state
                        .entries
                        .iter_mut()
                        .find(|(existing, _)| existing == key)
                    && Arc::ptr_eq(entry, cached)
                {
                    *entry = Arc::new(merged.clone());
                }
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

    fn check_rate_limit(&self, bucket: &(String, &'static str)) -> Result<(), SourceError> {
        if let Ok(mut state) = self.state.lock() {
            let now = Instant::now();
            state.limits.retain(|_, until| *until > now);
            if let Some(until) = state.limits.get(bucket) {
                return Err(SourceError::RateLimited {
                    retry_after_secs: Some(until.duration_since(now).as_secs().max(1)),
                });
            }
        }
        Ok(())
    }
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

fn graphql_rate_limit(response: &HttpResponse, operation: Operation) -> bool {
    operation == Operation::GraphQl
        && serde_json::from_slice::<serde_json::Value>(&response.body)
            .ok()
            .and_then(|value| {
                Some(value.get("errors")?.as_array()?.iter().any(|error| {
                    error.get("type").and_then(serde_json::Value::as_str) == Some("RATE_LIMITED")
                        || error
                            .get("message")
                            .and_then(serde_json::Value::as_str)
                            .is_some_and(|message| {
                                message.to_ascii_lowercase().contains("rate limit")
                            })
                }))
            })
            .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn credential(_: &str, _: Option<&str>, _: Duration) -> Result<Secret, SourceError> {
        Ok(Secret::new("fixture-token"))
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
    fn a_rate_limit_pauses_only_the_reported_host_and_bucket() {
        let calls = Arc::new(AtomicUsize::new(0));
        let counted = calls.clone();
        let api = Api::new(credential, move |_: &HttpRequest| {
            Ok(if counted.fetch_add(1, Ordering::Relaxed) == 0 {
                HttpResponse {
                    status: 403,
                    headers: [
                        ("x-ratelimit-remaining".into(), "0".into()),
                        ("retry-after".into(), "30".into()),
                    ]
                    .into(),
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
            Err(SourceError::RateLimited {
                retry_after_secs: Some(30)
            })
        ));
        assert!(matches!(
            request(
                "github.com",
                "https://api.github.com/repos/o/r/issues",
                Operation::Write
            ),
            Err(SourceError::RateLimited { .. })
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
}
