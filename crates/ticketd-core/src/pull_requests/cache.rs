use std::{ffi::OsString, fs::OpenOptions, path::PathBuf, time::Duration};

use chrono::{DateTime, Utc};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use sha2::{Digest, Sha256};

use super::{CachedWatch, GithubPullRequest};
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
    Ok(Some(cache))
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
    let cache = Connection::open(path)?;
    cache.busy_timeout(Duration::from_secs(5))?;
    cache.execute_batch(
        "CREATE TABLE IF NOT EXISTS pull_request_observations (
            credential BLOB NOT NULL, repository TEXT NOT NULL, number INTEGER NOT NULL,
            attempt_started INTEGER NOT NULL, observation TEXT NOT NULL,
            PRIMARY KEY (credential, repository, number)
         );
         CREATE TABLE IF NOT EXISTS pull_request_revocations (
            credential BLOB PRIMARY KEY NOT NULL, attempt_started INTEGER NOT NULL
         );",
    )?;
    Ok(cache)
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
        Ok(snapshot
            .and_then(|(text, attempted)| {
                let mut cached = serde_json::from_str::<CachedWatch>(&text).ok()?;
                cached.attempted_at = DateTime::from_timestamp_micros(attempted);
                Some(cached)
            })
            .filter(|cached| {
                login.is_none_or(|login| {
                    cached
                        .login
                        .as_deref()
                        .is_some_and(|verified| login.eq_ignore_ascii_case(verified))
                })
            })
            .unwrap_or_default())
    }

    pub(super) fn put(
        &self,
        pr: &GithubPullRequest,
        cached: &CachedWatch,
        started: DateTime<Utc>,
    ) -> Result<(), Error> {
        let observation = serde_json::to_string(cached)?;
        self.cache.execute(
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
        Ok(())
    }

    pub(super) fn revoke(&self, started: DateTime<Utc>) -> Result<bool, Error> {
        let transaction = self.cache.unchecked_transaction()?;
        transaction.execute(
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
        Ok(removed > 0)
    }
}
