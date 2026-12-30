use std::{
    collections::{HashMap, HashSet},
    ffi::OsString,
    fs::OpenOptions,
    path::{Path, PathBuf},
    time::Duration,
};

use chrono::{DateTime, Utc};
use rusqlite::{
    Connection, OpenFlags, OptionalExtension, Row, Transaction, TransactionBehavior, params,
};
use sha2::{Digest, Sha256};

use super::{
    CachedWatch, GithubPullRequest, GithubPullRequestProblem, apply_rate_limit, sign_in_problem,
};
use crate::Error;

pub(super) fn path(workspace: &Connection) -> Result<PathBuf, Error> {
    let path = workspace
        .path()
        .filter(|path| !path.is_empty())
        .ok_or_else(|| {
            Error::Backup("The Workspace has no path for local pull request observations.".into())
        })?;
    let mut path = OsString::from(path);
    path.push(".pull-requests");
    Ok(PathBuf::from(path))
}

pub(super) fn open_initialized_path(path: &Path) -> Result<Connection, Error> {
    let cache = Connection::open(path)?;
    cache.busy_timeout(Duration::from_secs(5))?;
    Ok(cache)
}

pub(super) fn open_existing(workspace: &Connection) -> Result<Option<Connection>, Error> {
    let path = path(workspace)?;
    if !path.try_exists()? {
        return Ok(None);
    }
    let cache = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    cache.busy_timeout(Duration::from_secs(5))?;
    // The first writer can create the file before its schema is visible. Both
    // original tables are required, including for caches that predate holds.
    Ok(schema_initialized(&cache, false)?.then_some(cache))
}

pub(super) fn open(workspace: &Connection) -> Result<Connection, Error> {
    let path = path(workspace)?;
    let mut options = OpenOptions::new();
    options.create(true).truncate(false).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(&path)?;
    let mut cache = Connection::open(path)?;
    cache.busy_timeout(Duration::from_secs(5))?;
    if !schema_initialized(&cache, true)? {
        let transaction = cache.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if !schema_initialized(&transaction, true)? {
            // Keep the legacy columns as ordering keys. Seed the counter past
            // their existing values and store wall time separately from then on.
            transaction.execute_batch(
                "CREATE TABLE IF NOT EXISTS pull_request_observations (
                    credential BLOB NOT NULL, repository TEXT NOT NULL, number INTEGER NOT NULL,
                    attempt_started INTEGER NOT NULL, observation TEXT NOT NULL,
                    PRIMARY KEY (credential, repository, number)
                 );
                 CREATE TABLE IF NOT EXISTS pull_request_revocations (
                    credential BLOB PRIMARY KEY NOT NULL, attempt_started INTEGER NOT NULL
                 );
                 CREATE TABLE IF NOT EXISTS pull_request_credential_state (
                    credential BLOB PRIMARY KEY NOT NULL, verified_at INTEGER,
                    retry_at INTEGER, verification_retry_at INTEGER
                 );
                 ALTER TABLE pull_request_observations ADD COLUMN attempted_at INTEGER;
                 ALTER TABLE pull_request_revocations ADD COLUMN attempted_at INTEGER;
                 CREATE TABLE pull_request_attempt_sequence (
                    id INTEGER PRIMARY KEY CHECK (id = 1), last_order INTEGER NOT NULL
                 );
                 INSERT INTO pull_request_attempt_sequence VALUES (1, MAX(
                    0,
                    COALESCE((SELECT MAX(attempt_started) FROM pull_request_observations), 0),
                    COALESCE((SELECT MAX(attempt_started) FROM pull_request_revocations), 0),
                    COALESCE((SELECT MAX(verified_at) FROM pull_request_credential_state), 0)
                 ));",
            )?;
        }
        transaction.commit()?;
    }
    Ok(cache)
}

fn schema_initialized(cache: &Connection, require_sequence: bool) -> Result<bool, Error> {
    Ok(cache.query_row(
        "SELECT COUNT(*) = 2 AND (NOT ?1 OR EXISTS (
            SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = 'pull_request_attempt_sequence'
         ))
         FROM sqlite_schema WHERE type = 'table'
           AND name IN ('pull_request_observations', 'pull_request_revocations')",
        [require_sequence],
        |row| row.get(0),
    )?)
}

fn attempted_at(row: &Row<'_>, order: i64) -> rusqlite::Result<Option<DateTime<Utc>>> {
    // Read-only callers can also open a sidecar that has never been upgraded.
    let timestamp = match row.get::<_, Option<i64>>("attempted_at") {
        Ok(timestamp) => timestamp.unwrap_or(order),
        Err(rusqlite::Error::InvalidColumnName(_)) => order,
        Err(error) => return Err(error),
    };
    Ok(DateTime::from_timestamp_micros(timestamp))
}

#[derive(Clone, Copy)]
pub(super) struct Attempt {
    order: i64,
    started: DateTime<Utc>,
}

#[derive(Default)]
pub(super) struct CredentialState {
    pub(super) revoked_at: Option<DateTime<Utc>>,
    revoked_through: Option<i64>,
    pub(super) retry_at: Option<DateTime<Utc>>,
    pub(super) verification_retry_at: Option<DateTime<Utc>>,
}

impl CredentialState {
    pub(super) fn hold(&self, now: DateTime<Utc>) -> Option<GithubPullRequestProblem> {
        if let Some(retry_at) = self.retry_at.filter(|until| *until > now) {
            Some(GithubPullRequestProblem::RateLimited {
                retry_at: Some(retry_at),
            })
        } else if self.verification_retry_at.is_some_and(|until| until > now) {
            Some(GithubPullRequestProblem::GithubUnavailable)
        } else {
            None
        }
    }
}

fn credential_key(workspace: &str, fingerprint: [u8; 32]) -> [u8; 32] {
    // The fingerprint proves the local CLI selected the very credential that
    // read the PR. Scope its persisted form to this Workspace and use case.
    Sha256::new()
        .chain_update(b"ticketd pull request observations\0")
        .chain_update(workspace)
        .chain_update(fingerprint)
        .finalize()
        .into()
}

pub(super) struct Account {
    cache: Connection,
    key: [u8; 32],
}

impl Account {
    pub(super) fn new(cache: Connection, workspace: String, fingerprint: [u8; 32]) -> Self {
        let key = credential_key(&workspace, fingerprint);
        Self { cache, key }
    }

    fn as_ref(&self) -> AccountRef<'_> {
        AccountRef {
            cache: &self.cache,
            key: self.key,
        }
    }

    pub(super) fn read<'a>(
        &self,
        keys: impl IntoIterator<Item = &'a GithubPullRequest>,
        login: Option<&str>,
        now: DateTime<Utc>,
    ) -> Result<Vec<CachedWatch>, Error> {
        self.as_ref().read(keys, login, now)
    }
}

pub(super) struct AccountRef<'a> {
    cache: &'a Connection,
    key: [u8; 32],
}

impl<'a> AccountRef<'a> {
    pub(super) fn new(cache: &'a Connection, workspace: &str, fingerprint: [u8; 32]) -> Self {
        Self {
            cache,
            key: credential_key(workspace, fingerprint),
        }
    }

    // Plan and reserve an attempt against one snapshot before contacting GitHub.
    pub(super) fn plan_attempt(&self) -> Result<Transaction<'_>, Error> {
        Ok(Transaction::new_unchecked(
            self.cache,
            TransactionBehavior::Immediate,
        )?)
    }

    pub(super) fn reserve_attempt(&self, started: DateTime<Utc>) -> Result<Attempt, Error> {
        let order = self
            .cache
            .prepare_cached(
                "UPDATE pull_request_attempt_sequence SET last_order = last_order + 1
                 WHERE id = 1 RETURNING last_order",
            )?
            .query_row([], |row| row.get(0))?;
        Ok(Attempt { order, started })
    }

    pub(super) fn credential_state(&self) -> Result<CredentialState, Error> {
        let has_state: bool = self
            .cache
            .prepare_cached(
                "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE name = 'pull_request_credential_state')",
            )?
            .query_row([], |row| row.get(0))?;
        let (verified, retry, verification_retry): (Option<i64>, Option<i64>, Option<i64>) =
            if has_state {
                self.cache
                    .prepare_cached(
                        "SELECT verified_at, retry_at, verification_retry_at
                         FROM pull_request_credential_state WHERE credential = ?1",
                    )?
                    .query_row(params![self.key], |row| {
                        Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                    })
                    .optional()?
                    .unwrap_or_default()
            } else {
                (None, None, None)
            };
        // An older cache can establish recovery with a successful later observation.
        let (revoked_through, revoked_at) = self
            .cache
            .prepare_cached(
                "SELECT revoked.*, attempt_started >= COALESCE(?2, 0) AND (
                    ?2 IS NOT NULL OR NOT EXISTS (
                      SELECT 1 FROM pull_request_observations
                      WHERE credential = ?1 AND attempt_started > revoked.attempt_started
                    )
                  ) AS active
                 FROM pull_request_revocations AS revoked WHERE credential = ?1",
            )?
            .query_row(params![self.key, verified], |row| {
                let order = row.get("attempt_started")?;
                let time = if row.get("active")? {
                    attempted_at(row, order)?
                } else {
                    None
                };
                Ok((Some(order), time))
            })
            .optional()?
            .unwrap_or_default();
        Ok(CredentialState {
            revoked_at,
            revoked_through,
            retry_at: retry.and_then(DateTime::from_timestamp_micros),
            verification_retry_at: verification_retry.and_then(DateTime::from_timestamp_micros),
        })
    }

    pub(super) fn read<'b>(
        &self,
        keys: impl IntoIterator<Item = &'b GithubPullRequest>,
        login: Option<&str>,
        now: DateTime<Utc>,
    ) -> Result<Vec<CachedWatch>, Error> {
        let keys: Vec<&'b GithubPullRequest> = keys.into_iter().collect();
        if keys.is_empty() {
            return Ok(Vec::new());
        }
        crate::read_scope::run(self.cache, |_| {
            let state = self.credential_state()?;
            if state.revoked_at.is_some() {
                return Ok(keys.iter().map(|_| revoked_watch(login)).collect());
            }
            let hold = state.hold(now);
            let mut batch = self.get_many(keys.iter().copied(), login)?;
            let mut seen = HashSet::with_capacity(keys.len());
            keys.into_iter()
                .map(|key| {
                    let mut cached = if seen.insert(key) {
                        batch.remove(key).unwrap_or_default()
                    } else {
                        self.get(key, login)?
                    };
                    match &hold {
                        Some(GithubPullRequestProblem::RateLimited {
                            retry_at: Some(retry),
                        }) => apply_rate_limit(&mut cached.problem, *retry),
                        _ if cached.problem.is_none() => cached.problem.clone_from(&hold),
                        _ => {}
                    }
                    Ok(cached)
                })
                .collect()
        })
    }

    pub(super) fn reload(
        &self,
        watches: &mut [(GithubPullRequest, CachedWatch)],
        login: Option<&str>,
        now: DateTime<Utc>,
    ) -> Result<(), Error> {
        let latest = self.read(watches.iter().map(|(key, _)| key), login, now)?;
        for ((_, cached), latest) in watches.iter_mut().zip(latest) {
            *cached = latest;
        }
        Ok(())
    }

    // A verification can end a revocation without making the observations it
    // invalidated reusable. Check the cutoff before reusing in-memory watches.
    pub(super) fn reconcile_revocation(
        &self,
        watches: &mut [(GithubPullRequest, CachedWatch)],
        login: Option<&str>,
    ) -> Result<bool, Error> {
        crate::read_scope::run(self.cache, |_| {
            let state = self.credential_state()?;
            if state.revoked_at.is_some() {
                for (_, cached) in watches {
                    *cached = revoked_watch(login);
                }
                return Ok(true);
            }
            if state.revoked_through.is_some() {
                let sign_in = sign_in_problem(login);
                let to_check: Vec<usize> = watches
                    .iter()
                    .enumerate()
                    .filter_map(|(index, (_, cached))| {
                        let signed_out = cached.problem.as_ref() == Some(&sign_in);
                        (cached.attempt_order.is_some() || signed_out).then_some(index)
                    })
                    .collect();
                if !to_check.is_empty() {
                    let mut batch =
                        self.get_many(to_check.iter().map(|&idx| &watches[idx].0), login)?;
                    for index in to_check {
                        let (key, cached) = &mut watches[index];
                        let signed_out = cached.problem.as_ref() == Some(&sign_in);
                        let latest = batch.remove(key).unwrap_or_default();
                        if signed_out || cached.attempt_order != latest.attempt_order {
                            *cached = latest;
                        }
                    }
                }
            }
            Ok(false)
        })
    }

    pub(super) fn remember_hold(
        &self,
        retry: Option<DateTime<Utc>>,
        verification_retry: Option<DateTime<Utc>>,
    ) -> Result<bool, Error> {
        let rows = self
            .cache
            .prepare_cached(
                "INSERT INTO pull_request_credential_state (credential, retry_at, verification_retry_at)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT(credential) DO UPDATE SET
                   retry_at = CASE WHEN ?2 IS NULL THEN retry_at
                     ELSE MAX(COALESCE(retry_at, ?2), ?2) END,
                   verification_retry_at = CASE WHEN ?3 IS NULL THEN verification_retry_at
                     ELSE MAX(COALESCE(verification_retry_at, ?3), ?3) END
                 WHERE (?2 IS NOT NULL AND (retry_at IS NULL OR ?2 > retry_at))
                    OR (?3 IS NOT NULL AND (verification_retry_at IS NULL OR ?3 > verification_retry_at))",
            )?
            .execute(params![
                self.key,
                retry.map(|time| time.timestamp_micros()),
                verification_retry.map(|time| time.timestamp_micros()),
            ])?;
        Ok(rows != 0)
    }

    pub(super) fn remember_verification(&self, attempt: Attempt) -> Result<bool, Error> {
        let transaction = self.plan_attempt()?;
        let previous = self.credential_state()?;
        self.cache
            .prepare_cached(
                "INSERT INTO pull_request_credential_state (credential, verified_at) VALUES (?1, ?2)
                 ON CONFLICT(credential) DO UPDATE SET verified_at = excluded.verified_at
                 WHERE excluded.verified_at > COALESCE(verified_at, 0)",
            )?
            .execute(params![self.key, attempt.order])?;
        transaction.commit()?;
        Ok(previous.revoked_at.is_some()
            && previous
                .revoked_through
                .is_some_and(|order| order < attempt.order))
    }

    pub(super) fn get(
        &self,
        pr: &GithubPullRequest,
        login: Option<&str>,
    ) -> Result<CachedWatch, Error> {
        let snapshot = self
            .cache
            .prepare_cached(
                "SELECT * FROM pull_request_observations
              WHERE credential = ?1 AND repository = ?2 AND number = ?3
                AND attempt_started > COALESCE(
                  (SELECT attempt_started FROM pull_request_revocations WHERE credential = ?1), 0
                )",
            )?
            .query_row(params![self.key, pr.repository, pr.number], |row| {
                let order = row.get("attempt_started")?;
                Ok((
                    row.get::<_, String>("observation")?,
                    order,
                    attempted_at(row, order)?,
                ))
            })
            .optional()?;
        let Some((text, order, attempted)) = snapshot else {
            return Ok(CachedWatch::default());
        };
        let mut cached: CachedWatch = serde_json::from_str(&text)?;
        cached.attempt_order = Some(order);
        cached.attempted_at = attempted;
        if login.is_some_and(|login| {
            !cached
                .login
                .as_deref()
                .is_some_and(|verified| login.eq_ignore_ascii_case(verified))
        }) {
            return Ok(CachedWatch::default());
        }
        Ok(cached)
    }

    pub(super) fn get_many<'b>(
        &self,
        prs: impl IntoIterator<Item = &'b GithubPullRequest>,
        login: Option<&str>,
    ) -> Result<HashMap<GithubPullRequest, CachedWatch>, Error> {
        let keys: Vec<(&str, u32)> = prs
            .into_iter()
            .map(|pr| (pr.repository.as_str(), pr.number))
            .collect();
        if keys.is_empty() {
            return Ok(HashMap::new());
        }
        if keys.len() == 1 {
            let pr = GithubPullRequest {
                repository: keys[0].0.to_owned(),
                number: keys[0].1,
            };
            let cached = self.get(&pr, login)?;
            let mut results = HashMap::with_capacity(1);
            results.insert(pr, cached);
            return Ok(results);
        }
        let payload = serde_json::to_string(&keys)?;
        let mut statement = self.cache.prepare_cached(
            "WITH revoked(cutoff) AS (
                 SELECT COALESCE(
                     (SELECT attempt_started FROM pull_request_revocations WHERE credential = ?1),
                     0
                 )
             )
             SELECT o.*
             FROM json_each(?2) AS req
             JOIN pull_request_observations AS o
               ON o.credential = ?1
              AND o.repository = json_extract(req.value, '$[0]')
              AND o.number = json_extract(req.value, '$[1]')
             WHERE o.attempt_started > (SELECT cutoff FROM revoked)",
        )?;
        let mut rows = statement.query(params![self.key, payload])?;
        let mut results = HashMap::with_capacity(keys.len());
        while let Some(row) = rows.next()? {
            let repository: String = row.get("repository")?;
            let number: u32 = row.get("number")?;
            let text: String = row.get("observation")?;
            let order: i64 = row.get("attempt_started")?;
            let attempted = attempted_at(row, order)?;
            let mut cached: CachedWatch = serde_json::from_str(&text)?;
            cached.attempt_order = Some(order);
            cached.attempted_at = attempted;
            if login.is_some_and(|login| {
                !cached
                    .login
                    .as_deref()
                    .is_some_and(|verified| login.eq_ignore_ascii_case(verified))
            }) {
                continue;
            }
            results.insert(GithubPullRequest { repository, number }, cached);
        }
        Ok(results)
    }

    pub(super) fn put(
        &self,
        pr: &GithubPullRequest,
        cached: &CachedWatch,
        attempt: Attempt,
    ) -> Result<bool, Error> {
        let observation = serde_json::to_string(cached)?;
        let rows = self
            .cache
            .prepare_cached(
                "INSERT INTO pull_request_observations
                    (credential, repository, number, attempt_started, observation, attempted_at)
                 SELECT ?1, ?2, ?3, ?4, ?5, ?6
                  WHERE ?4 > COALESCE(
                      (SELECT attempt_started FROM pull_request_revocations WHERE credential = ?1), 0
                  )
                 ON CONFLICT(credential, repository, number) DO UPDATE
                     SET attempt_started = excluded.attempt_started, observation = excluded.observation,
                         attempted_at = excluded.attempted_at
                   WHERE excluded.attempt_started >= pull_request_observations.attempt_started",
            )?
            .execute(params![
                self.key,
                pr.repository,
                pr.number,
                attempt.order,
                observation,
                attempt.started.timestamp_micros(),
            ])?;
        Ok(rows != 0)
    }

    pub(super) fn revoke(&self, attempt: Attempt) -> Result<bool, Error> {
        let transaction = self.cache.unchecked_transaction()?;
        // A PR request can return a 401 after its own account verification.
        // Only a strictly newer verification can supersede that 401.
        let revoked = transaction
            .prepare_cached(
                "INSERT INTO pull_request_revocations (credential, attempt_started, attempted_at)
                 SELECT ?1, ?2, ?3 WHERE ?2 >= COALESCE((
                     SELECT verified_at FROM pull_request_credential_state WHERE credential = ?1
                 ), 0)
                 ON CONFLICT(credential) DO UPDATE SET attempt_started = excluded.attempt_started,
                     attempted_at = excluded.attempted_at
                   WHERE excluded.attempt_started > pull_request_revocations.attempt_started",
            )?
            .execute(params![
                self.key,
                attempt.order,
                attempt.started.timestamp_micros()
            ])?;
        if revoked != 0 {
            // A later hold can update an old observation's attempt order, but
            // cannot keep the underlying observation alive through revocation.
            transaction
                .prepare_cached("DELETE FROM pull_request_observations WHERE credential = ?1")?
                .execute(params![self.key])?;
        }
        transaction.commit()?;
        Ok(revoked != 0)
    }
}

fn revoked_watch(login: Option<&str>) -> CachedWatch {
    CachedWatch {
        problem: Some(sign_in_problem(login)),
        ..Default::default()
    }
}
