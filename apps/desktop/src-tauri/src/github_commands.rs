use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};

use tauri::{Manager, State, Webview, ipc::JavaScriptChannelId};
use tauri_plugin_opener::OpenerExt;
use ticketd_core::{
    Workspace,
    source::{
        DiscoveryPreview, Engine, GithubHost, GithubReadinessSnapshot, GithubRepository,
        GithubRepositoryRule, GithubSavedRepositories, SourceError, sign_in_github,
    },
};
use tokio::sync::watch;

use crate::open_workspace;
use crate::source_commands::{SourceFailure, SourceRegistry, cached_engine, source_task};

#[derive(Clone, Default)]
pub(crate) struct GithubReadinessChecks(
    std::sync::Arc<Mutex<HashMap<String, (Instant, GithubHost)>>>,
);

impl GithubReadinessChecks {
    pub(super) fn check(
        &self,
        engine: &Engine,
        host: &str,
        retry: bool,
    ) -> Result<GithubHost, ticketd_core::Error> {
        const REUSE: Duration = Duration::from_secs(60);
        if !retry
            && let Ok(checks) = self.0.lock()
            && let Some((checked, readiness)) = checks.get(host)
            && checked.elapsed() < REUSE
        {
            return Ok(readiness.clone());
        }
        let started = Instant::now();
        let readiness = GithubHost::check(engine, host)?;
        if let Ok(mut checks) = self.0.lock() {
            if let Some((checked, newer)) = checks.get(&readiness.host)
                && *checked > started
            {
                return Ok(newer.clone());
            }
            checks.insert(readiness.host.clone(), (started, readiness.clone()));
        }
        Ok(readiness)
    }
}

#[derive(Default)]
pub(crate) struct GithubSignIns(Mutex<HashMap<String, watch::Sender<bool>>>);

struct SignIn<'a> {
    state: &'a GithubSignIns,
    host: String,
}

impl Drop for SignIn<'_> {
    fn drop(&mut self) {
        if let Ok(mut active) = self.state.0.lock() {
            active.remove(&self.host);
        }
    }
}

pub(crate) fn read_github_repositories(
    workspace: &Workspace,
) -> Result<GithubSavedRepositories, SourceFailure> {
    Ok(workspace.github_saved_repositories()?)
}

#[cfg(test)]
pub(crate) fn check_github_readiness(
    workspace: &mut Workspace,
    engine: &Engine,
    readiness: &GithubReadinessChecks,
    force: bool,
) -> Result<GithubReadinessSnapshot, SourceFailure> {
    Ok(workspace.github_readiness_with(engine, |host| readiness.check(engine, host, force))?)
}

fn configured_github_hosts(workspace: &Workspace) -> Result<Vec<String>, ticketd_core::Error> {
    workspace.github_host_names()
}

fn precheck_github_hosts(
    engine: &Engine,
    readiness: &GithubReadinessChecks,
    hosts: &[String],
    force: bool,
) -> Result<HashMap<String, GithubHost>, SourceFailure> {
    if hosts.is_empty() {
        return Ok(HashMap::new());
    }
    if hosts.len() == 1 {
        let host = &hosts[0];
        let checked = readiness.check(engine, host, force)?;
        return Ok(HashMap::from([(host.clone(), checked)]));
    }
    let worker_count = hosts.len().min(4);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let batches = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..worker_count)
            .map(|_| {
                scope.spawn(|| {
                    let mut local = Vec::new();
                    loop {
                        let idx = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(host) = hosts.get(idx) else {
                            break;
                        };
                        let outcome = readiness
                            .check(engine, host, force)
                            .map_err(SourceFailure::from);
                        local.push((host.clone(), outcome));
                    }
                    local
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| {
                handle.join().map_err(|_| {
                    SourceFailure::failed(
                        "Checking GitHub host readiness stopped unexpectedly.".into(),
                    )
                })
            })
            .collect::<Result<Vec<_>, SourceFailure>>()
    })?;
    let mut prechecked = HashMap::with_capacity(hosts.len());
    for batch in batches {
        for (host, outcome) in batch {
            prechecked.insert(host, outcome?);
        }
    }
    Ok(prechecked)
}

#[tauri::command]
pub(crate) async fn get_github_repositories() -> Result<GithubSavedRepositories, SourceFailure> {
    crate::command_dispatch::blocking(|| {
        let workspace = open_workspace()?;
        read_github_repositories(&workspace)
    })
    .await
    .map_err(|error| SourceFailure::failed(error.to_string()))?
}

#[tauri::command]
pub(crate) async fn get_github_readiness(
    sources: State<'_, SourceRegistry>,
    readiness: State<'_, GithubReadinessChecks>,
    force: Option<bool>,
) -> Result<GithubReadinessSnapshot, SourceFailure> {
    let readiness = readiness.inner().clone();
    let force = force.unwrap_or(false);
    source_task(sources, move |registry| {
        let engine = cached_engine(registry)?;
        let hosts = {
            let workspace = open_workspace()?;
            configured_github_hosts(&workspace)?
        };
        let prechecked = precheck_github_hosts(&engine, &readiness, &hosts, force)?;
        let mut workspace = open_workspace()?;
        Ok(workspace.github_readiness_with(&engine, |host| {
            if let Some(checked) = prechecked.get(host) {
                Ok(checked.clone())
            } else {
                readiness.check(&engine, host, force)
            }
        })?)
    })
    .await
}

#[tauri::command]
pub(crate) async fn get_github_host_readiness(
    sources: State<'_, SourceRegistry>,
    readiness: State<'_, GithubReadinessChecks>,
    host: String,
) -> Result<GithubHost, SourceFailure> {
    let readiness = readiness.inner().clone();
    source_task(sources, move |registry| {
        Ok(readiness.check(&cached_engine(registry)?, &host, true)?)
    })
    .await
}

#[tauri::command]
pub(crate) async fn preview_github_repository(
    sources: State<'_, SourceRegistry>,
    rule: GithubRepositoryRule,
) -> Result<DiscoveryPreview, SourceFailure> {
    source_task(sources, move |registry| {
        let engine = cached_engine(registry)?;
        Ok(open_workspace()?.preview_github_repository(&engine, rule)?)
    })
    .await
}

#[tauri::command]
pub(crate) async fn save_github_repository(
    sources: State<'_, SourceRegistry>,
    rule: GithubRepositoryRule,
) -> Result<GithubRepository, SourceFailure> {
    source_task(sources, move |registry| {
        let engine = cached_engine(registry)?;
        Ok(open_workspace()?.save_github_repository(&engine, rule)?)
    })
    .await
}

#[tauri::command]
pub(crate) async fn remove_github_repository(
    sources: State<'_, SourceRegistry>,
    repository: String,
) -> Result<(), SourceFailure> {
    source_task(sources, move |_| {
        Ok(open_workspace()?.remove_github_repository(&repository)?)
    })
    .await
}

#[tauri::command]
pub(crate) async fn set_github_project_login(
    sources: State<'_, SourceRegistry>,
    project_id: String,
    host: String,
    login: Option<String>,
) -> Result<(), SourceFailure> {
    source_task(sources, move |registry| {
        let engine = cached_engine(registry)?;
        Ok(open_workspace()?.set_github_project_login(
            &engine,
            &project_id,
            &host,
            login.as_deref(),
        )?)
    })
    .await
}

#[tauri::command]
pub(crate) async fn start_github_sign_in(
    webview: Webview,
    host: String,
    codes: JavaScriptChannelId,
    sessions: State<'_, GithubSignIns>,
    readiness: State<'_, GithubReadinessChecks>,
) -> Result<GithubHost, SourceFailure> {
    let host = host.trim().to_ascii_lowercase();
    let (cancel, pending) = watch::channel(false);
    {
        let mut active = sessions
            .0
            .lock()
            .map_err(|_| SourceError::Unavailable("GitHub sign-in could not start.".into()))?;
        if active.contains_key(&host) {
            return Err(SourceError::Unavailable(
                "GitHub sign-in is already running for this host.".into(),
            )
            .into());
        }
        active.insert(host.clone(), cancel);
    }
    let _sign_in = SignIn {
        state: &sessions,
        host: host.clone(),
    };
    let channel = codes.channel_on(webview.clone());
    let app = webview.app_handle().clone();
    sign_in_github(
        &host,
        pending,
        |code| channel.send(code).map_err(|_| SourceError::RefreshCanceled),
        |url| {
            app.opener().open_url(url, None::<&str>).map_err(|_| {
                SourceError::Unavailable("The browser could not open GitHub sign-in.".into())
            })
        },
    )
    .await?;
    let readiness = readiness.inner().clone();
    source_task(webview.state(), move |registry| {
        Ok(readiness.check(&cached_engine(registry)?, &host, true)?)
    })
    .await
}

#[tauri::command]
pub(crate) fn cancel_github_sign_in(
    host: String,
    sessions: State<'_, GithubSignIns>,
) -> Result<(), SourceFailure> {
    let state = sessions
        .0
        .lock()
        .map_err(|_| SourceError::Unavailable("GitHub sign-in could not be canceled.".into()))?;
    if let Some(cancel) = state.get(&host.trim().to_ascii_lowercase()) {
        let _ = cancel.send(true);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    use ticketd_core::{
        Workspace,
        source::{
            Asking, CONTRACT_VERSION, ChoiceOption, ConfigSchema, ConfigValues, ConnectionCheck,
            ConnectionInfo, DerivedConfiguration, DiscoveryPage, Facts, FetchedIssue,
            GITHUB_INTEGRATION, GithubReadiness, SourceDescription, SourceDescriptor, SourceError,
            TicketSource, Which,
        },
    };

    use super::*;

    struct CountingGithubSource {
        checks: Arc<AtomicUsize>,
    }

    impl TicketSource for CountingGithubSource {
        fn facts(&self, _: &ConfigValues) -> Facts {
            let descriptor = SourceDescriptor {
                provider: GITHUB_INTEGRATION.into(),
                name: "GitHub".into(),
                contract_version: CONTRACT_VERSION,
                capabilities: Vec::new(),
                schema: ConfigSchema { fields: Vec::new() },
            };
            Facts {
                description: SourceDescription {
                    descriptor,
                    presentation: Default::default(),
                },
                site: None,
                repository_host: None,
            }
        }

        fn account(&self, by: Asking<'_>, _: bool) -> Result<ConnectionCheck, SourceError> {
            self.checks.fetch_add(1, Ordering::SeqCst);
            let site = by
                .connection
                .settings
                .get("github_site")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("github.com")
                .to_owned();
            Ok(ConnectionCheck {
                connection: ConnectionInfo {
                    account: "octo".into(),
                    account_id: Some("id:1".into()),
                    site,
                    tracker_time: None,
                    publication_requires_tracker_time: false,
                },
                derived: DerivedConfiguration::default(),
            })
        }

        fn choices(
            &self,
            _: Asking<'_>,
            _field: &str,
            _query: &str,
        ) -> Result<Vec<ChoiceOption>, SourceError> {
            Ok(Vec::new())
        }

        fn list(
            &self,
            _: Asking<'_>,
            _: Option<&str>,
            _: usize,
        ) -> Result<DiscoveryPage, SourceError> {
            Err(SourceError::Unsupported("discover"))
        }

        fn get(&self, _: Asking<'_>, _: Which<'_>) -> Result<FetchedIssue, SourceError> {
            Err(SourceError::Unsupported("fetch"))
        }
    }

    #[test]
    fn saved_repositories_command_makes_zero_network_or_adapter_calls() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let mut workspace = Workspace::open(&path).unwrap();
        let web = workspace
            .create_project_with_remote(
                "Web",
                dir.path().to_str().unwrap(),
                Some("github.com/acme/web"),
            )
            .unwrap();
        let api_dir = dir.path().join("api");
        std::fs::create_dir(&api_dir).unwrap();
        let api = workspace
            .create_project_with_remote(
                "API",
                api_dir.to_str().unwrap(),
                Some("github.example.test/acme/api"),
            )
            .unwrap();
        drop(workspace);

        let fixture = rusqlite::Connection::open(&path).unwrap();
        fixture
            .execute_batch(&format!(
                "INSERT INTO github_repository_rules (repository, host, assignee, labels, revision, saved_at)
                 VALUES ('github.example.test/acme/api', 'github.example.test', NULL, '[]', 'rev-1', '2026-01-01T00:00:00Z');
                 INSERT INTO github_project_logins (project_id, host, login)
                 VALUES ('{}', 'github.example.test', 'bot');
                 INSERT INTO tickets (id, reference, title, status)
                 VALUES ('tracked-1', 'T-TR1', 'Tracked issue', 'Todo');
                 INSERT INTO external_identities (ticket_id, provider, external_id, locator, display, url, origin, partition, repository)
                 VALUES ('tracked-1', 'github', '42', 'acme/tracked#42', 'acme/tracked#42', 'https://github.com/acme/tracked/issues/42', 'imported', 'acme/tracked', 'github.com/acme/tracked');
                 INSERT INTO external_ownership (ticket_id, authority) VALUES ('tracked-1', 'external');
                 INSERT INTO github_ticket_bindings (ticket_id, repository) VALUES ('tracked-1', 'github.com/acme/tracked');",
                api.id
            ))
            .unwrap();
        drop(fixture);

        let checks = Arc::new(AtomicUsize::new(0));
        let mut engine = Engine::new();
        engine
            .register_source(Box::new(CountingGithubSource {
                checks: Arc::clone(&checks),
            }))
            .unwrap();
        let readiness = GithubReadinessChecks::default();
        let mut workspace = Workspace::open(&path).unwrap();

        let saved = read_github_repositories(&workspace).unwrap();
        assert_eq!(checks.load(Ordering::SeqCst), 0);
        assert_eq!(saved.id, "github");
        assert_eq!(saved.repositories.len(), 1);
        assert_eq!(
            saved.repositories[0].rule.repository,
            "github.example.test/acme/api"
        );
        assert_eq!(saved.repositories[0].project_login.as_deref(), Some("bot"));
        assert_eq!(saved.project_sites_without_rules.len(), 1);
        assert_eq!(saved.project_sites_without_rules[0].project.id, web.id);
        assert!(saved.has_tracked_tickets);

        let snapshot = check_github_readiness(&mut workspace, &engine, &readiness, false).unwrap();
        assert_eq!(checks.load(Ordering::SeqCst), 2);
        assert_eq!(snapshot.hosts.len(), 2);
        assert!(
            snapshot
                .hosts
                .iter()
                .all(|host| host.state == GithubReadiness::Connected
                    && host.login.as_deref() == Some("octo"))
        );

        let cached = check_github_readiness(&mut workspace, &engine, &readiness, false).unwrap();
        assert_eq!(checks.load(Ordering::SeqCst), 2);
        assert_eq!(cached.hosts, snapshot.hosts);

        let forced = check_github_readiness(&mut workspace, &engine, &readiness, true).unwrap();
        assert_eq!(checks.load(Ordering::SeqCst), 4);
        assert_eq!(forced.hosts, snapshot.hosts);
    }
}

command_family![
    get_github_repositories,
    get_github_readiness,
    get_github_host_readiness,
    preview_github_repository,
    save_github_repository,
    remove_github_repository,
    set_github_project_login,
    start_github_sign_in,
    cancel_github_sign_in,
];
