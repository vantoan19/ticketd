use std::{ffi::OsString, fs::OpenOptions, path::PathBuf, time::Duration};

use chrono::{DateTime, Utc};
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior, params};
use sha2::{Digest, Sha256};

use super::{CachedWatch, GithubPullRequest, GithubPullRequestProblem, sign_in_problem};
use crate::Error;

fn path(workspace: &Connection) -> Result<PathBuf, Error> {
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
         );",
        )?;
        transaction.commit()?;
    }
    Ok(cache)
}

fn schema_initialized(cache: &Connection, require_credential_state: bool) -> Result<bool, Error> {
    Ok(cache.query_row(
        "SELECT COUNT(*) = 2 AND (NOT ?1 OR EXISTS (
            SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = 'pull_request_credential_state'
         ))
         FROM sqlite_schema WHERE type = 'table'
           AND name IN ('pull_request_observations', 'pull_request_revocations')",
        [require_credential_state],
        |row| row.get(0),
    )?)
}

#[derive(Default)]
pub(super) struct CredentialState {
    pub(super) revoked_at: Option<DateTime<Utc>>,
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

pub(super) struct Account {
    cache: Connection,
    key: [u8; 32],
}

impl Account {
    pub(super) fn new(cache: Connection, workspace: String, fingerprint: [u8; 32]) -> Self {
        // The fingerprint proves the local CLI selected the very credential that
        // read the PR. Scope its persisted form to this Workspace and use case.
        let key = Sha256::new()
            .chain_update(b"ticketd pull request observations\0")
            .chain_update(workspace)
            .chain_update(fingerprint)
            .finalize()
            .into();
        Self { cache, key }
    }

    pub(super) fn credential_state(&self) -> Result<CredentialState, Error> {
        let has_state = self.cache.query_row(
            "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE name = 'pull_request_credential_state')",
            [],
            |row| row.get(0),
        )?;
        let (verified, retry, verification_retry): (Option<i64>, Option<i64>, Option<i64>) =
            if has_state {
                self.cache
                    .query_row(
                        "SELECT verified_at, retry_at, verification_retry_at
                     FROM pull_request_credential_state WHERE credential = ?1",
                        params![self.key],
                        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                    )
                    .optional()?
                    .unwrap_or_default()
            } else {
                (None, None, None)
            };
        // An older cache can establish recovery with a successful later observation.
        let revoked_at: Option<i64> = self
            .cache
            .query_row(
                "SELECT attempt_started FROM pull_request_revocations AS revoked
             WHERE credential = ?1 AND attempt_started >= ?2
               AND NOT EXISTS (
                 SELECT 1 FROM pull_request_observations
                 WHERE credential = ?1 AND attempt_started > revoked.attempt_started
               )",
                params![self.key, verified.unwrap_or(0)],
                |row| row.get(0),
            )
            .optional()?;
        Ok(CredentialState {
            revoked_at: revoked_at.and_then(DateTime::from_timestamp_micros),
            retry_at: retry.and_then(DateTime::from_timestamp_micros),
            verification_retry_at: verification_retry.and_then(DateTime::from_timestamp_micros),
        })
    }

    pub(super) fn read(
        &self,
        keys: &[GithubPullRequest],
        login: Option<&str>,
        now: DateTime<Utc>,
    ) -> Result<Vec<CachedWatch>, Error> {
        crate::read_scope::run(&self.cache, |_| {
            let state = self.credential_state()?;
            let hold = state.hold(now);
            keys.iter()
                .map(|key| {
                    if state.revoked_at.is_some() {
                        return Ok(CachedWatch {
                            problem: Some(sign_in_problem(login)),
                            ..Default::default()
                        });
                    }
                    let mut cached = self.get(key, login)?;
                    if cached.problem.is_none() {
                        cached.problem = hold.clone();
                    }
                    Ok(cached)
                })
                .collect()
        })
    }

    pub(super) fn remember_hold(
        &self,
        retry: Option<DateTime<Utc>>,
        verification_retry: Option<DateTime<Utc>>,
    ) -> Result<(), Error> {
        self.cache.execute(
            "INSERT INTO pull_request_credential_state (credential, retry_at, verification_retry_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(credential) DO UPDATE SET
               retry_at = CASE WHEN ?2 IS NULL THEN retry_at ELSE MAX(COALESCE(retry_at, 0), ?2) END,
               verification_retry_at = CASE WHEN ?3 IS NULL THEN verification_retry_at
                 ELSE MAX(COALESCE(verification_retry_at, 0), ?3) END",
            params![
                self.key,
                retry.map(|time| time.timestamp_micros()),
                verification_retry.map(|time| time.timestamp_micros()),
            ],
        )?;
        Ok(())
    }

    pub(super) fn remember_recovery(&self, verified: DateTime<Utc>) -> Result<(), Error> {
        self.cache.execute(
            "INSERT INTO pull_request_credential_state (credential, verified_at) VALUES (?1, ?2)
             ON CONFLICT(credential) DO UPDATE SET verified_at = excluded.verified_at
             WHERE excluded.verified_at > COALESCE(verified_at, 0)",
            params![self.key, verified.timestamp_micros()],
        )?;
        Ok(())
    }

    pub(super) fn get(
        &self,
        pr: &GithubPullRequest,
        login: Option<&str>,
    ) -> Result<CachedWatch, Error> {
        let snapshot: Option<(String, i64)> = self
            .cache
            .query_row(
                "SELECT observation, attempt_started FROM pull_request_observations
              WHERE credential = ?1 AND repository = ?2 AND number = ?3
                AND attempt_started > COALESCE(
                  (SELECT attempt_started FROM pull_request_revocations WHERE credential = ?1), 0
                )",
                params![self.key, pr.repository, pr.number],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((text, attempted)) = snapshot else {
            return Ok(CachedWatch::default());
        };
        let mut cached: CachedWatch = serde_json::from_str(&text)?;
        cached.attempted_at = DateTime::from_timestamp_micros(attempted);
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

    pub(super) fn put(
        &self,
        pr: &GithubPullRequest,
        cached: &CachedWatch,
        started: DateTime<Utc>,
    ) -> Result<bool, Error> {
        let observation = serde_json::to_string(cached)?;
        let rows = self.cache.execute(
            "INSERT INTO pull_request_observations
             SELECT ?1, ?2, ?3, ?4, ?5
              WHERE ?4 > COALESCE(
                  (SELECT attempt_started FROM pull_request_revocations WHERE credential = ?1), 0
              )
             ON CONFLICT(credential, repository, number) DO UPDATE
                 SET attempt_started = excluded.attempt_started, observation = excluded.observation
               WHERE excluded.attempt_started >= pull_request_observations.attempt_started",
            params![
                self.key,
                pr.repository,
                pr.number,
                started.timestamp_micros(),
                observation
            ],
        )?;
        Ok(rows != 0)
    }

    pub(super) fn revoke(&self, started: DateTime<Utc>) -> Result<bool, Error> {
        let transaction = self.cache.unchecked_transaction()?;
        let revoked = transaction.execute(
            "INSERT INTO pull_request_revocations VALUES (?1, ?2)
             ON CONFLICT(credential) DO UPDATE SET attempt_started = excluded.attempt_started
               WHERE excluded.attempt_started > pull_request_revocations.attempt_started",
            params![self.key, started.timestamp_micros()],
        )?;
        let removed = transaction.execute(
            "DELETE FROM pull_request_observations
               WHERE credential = ?1 AND attempt_started <= ?2",
            params![self.key, started.timestamp_micros()],
        )?;
        transaction.commit()?;
        Ok(revoked > 0 || removed > 0)
    }
}
