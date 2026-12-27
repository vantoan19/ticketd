use rusqlite::Connection;
use ticketd_core::{
    Workspace,
    source::{AttemptState, GithubMigrationNotice, Ownership, SourceHealth, VerifiedGithubLogin},
};

#[test]
fn upgrades_github_connections_and_preserves_tickets_and_recovery() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    ticketd_core::create_workspace_at_format_version(&path, 106).unwrap();
    let fixture = Connection::open(&path).unwrap();
    fixture.execute_batch(
        "INSERT INTO source_connections
           (id, name, provider, site, configuration, account, account_key, contract_version, saved_at, revision)
         VALUES
           ('github','First','github','','{\"repositories\":[\"Owner/One\"],\"assignee\":\"@me\"}','sam','sam',2,'2026-01-01T00:00:00Z','first'),
           ('github-2','Second','github','','{\"repositories\":[\"Owner/Two\",\"Owner/Three\"],\"labels\":[\"bug\"]}','pat','id:22',2,'2026-01-01T00:00:00Z','second'),
           ('linear','Team','linear','','{}','lin','lin',2,'2026-01-01T00:00:00Z','linear');
         INSERT INTO projects (id, name, path, remote) VALUES ('two','Two','/tmp/ticketd-fixture','github.com/owner/two');
         INSERT INTO source_connection_status (connection_id,last_attempt_at,last_refreshed_at,error_code,error_message,read_partitions)
         VALUES ('github','2026-01-05T00:00:00Z','2026-01-04T00:00:00Z','rate_limited','Wait','[\"owner/one\"]');
         INSERT INTO tickets (id, reference, title, body, status)
         VALUES ('issue','T-AB','Saved issue','','Todo'),
                ('tracked','T-AB2','Cached imported issue','Cached body','In progress');
         INSERT INTO external_identities
           (ticket_id,provider,external_id,locator,display,url,origin,partition,repository)
         VALUES ('tracked','github','91','owner/one#9','owner/one#9','https://github.com/owner/one/issues/9','imported','owner/one','github.com/owner/one');
         INSERT INTO external_ownership (ticket_id,authority) VALUES ('tracked','external');
         INSERT INTO source_sync (ticket_id,state_category,state_name,last_refreshed_at,last_attempt_at,last_error_code,last_error_message)
         VALUES ('tracked','open','Open','2026-01-04T00:00:00Z','2026-01-05T00:00:00Z','rate_limited','Wait');
         INSERT INTO source_connection_tickets VALUES ('tracked','github');
         INSERT INTO publication_attempts
           (id,ticket_id,provider,destination,destination_host,title,body,status,started_at,lease_expires_at,updated_at)
         VALUES
           ('uncertain','issue','github','owner/one','github.com','Saved issue','','unresolved','2026-01-02T00:00:00Z','2026-01-02T00:01:00Z','2026-01-02T00:01:00Z'),
           ('finished','tracked','github','owner/one','github.com','Cached imported issue','Cached body','succeeded','2026-01-02T00:00:00Z','2026-01-02T00:01:00Z','2026-01-02T00:01:00Z');
         INSERT INTO publication_connections VALUES
           ('uncertain','github','2026-01-02T00:00:01Z'), ('finished','github','2026-01-02T00:00:01Z');",
    ).unwrap();
    drop(fixture);

    let mut workspace = Workspace::open(&path).unwrap();
    assert!(
        workspace
            .github_repositories()
            .unwrap()
            .iter()
            .all(|repository| repository.last_refreshed_at.is_none())
    );
    assert_eq!(
        workspace
            .reconcile_github_migration(|_, _| None)
            .unwrap()
            .len(),
        3
    );
    let changed_login = workspace
        .reconcile_github_migration(|_, login| {
            Some(VerifiedGithubLogin {
                login: login.unwrap_or("SAM").into(),
                account_id: Some("id:99".into()),
            })
        })
        .unwrap();
    assert!(
        changed_login
            .iter()
            .any(|notice| notice.repository == "github.com/owner/two"
                && notice.message.contains("could not be verified"))
    );
    assert_eq!(
        workspace
            .github_project_login(Some("two"), "github.com")
            .unwrap(),
        None
    );
    let notices = workspace
        .reconcile_github_migration(|host, login| {
            assert_eq!(host, "github.com");
            Some(match login {
                Some("pat") => VerifiedGithubLogin {
                    login: "pat".into(),
                    account_id: Some("id:22".into()),
                },
                None => VerifiedGithubLogin {
                    login: "SAM".into(),
                    account_id: Some("id:1".into()),
                },
                _ => panic!("unexpected migration login"),
            })
        })
        .unwrap();
    assert_eq!(notices, vec![GithubMigrationNotice {
        repository: "github.com/owner/three".into(),
        message: "The previous GitHub login pat differs from the active login and no active Project claims this repository.".into(),
    }]);
    let repositories = workspace.github_repositories().unwrap();
    assert_eq!(repositories.len(), 3);
    let one = &repositories[0];
    assert_eq!(one.rule.repository, "github.com/owner/one");
    assert_eq!(one.rule.assignee.as_deref(), Some("@me"));
    assert_eq!(one.error.as_ref().unwrap().code, "rate_limited");
    let two = &repositories[2];
    assert_eq!(two.rule.labels, ["bug"]);
    assert_eq!(two.project_login.as_deref(), Some("pat"));
    assert_eq!(workspace.show_ticket("T-AB").unwrap().id, "issue");
    let uncertain = &workspace.publication_attempts("T-AB").unwrap()[0];
    assert_eq!(uncertain.id, "uncertain");
    assert_eq!(uncertain.state, AttemptState::Unresolved);
    let cached = workspace.show_ticket("T-AB2").unwrap();
    assert_eq!(cached.id, "tracked");
    assert_eq!(cached.body, "Cached body");
    assert_eq!(cached.project_id, None);
    let source = cached.source.unwrap();
    assert_eq!(source.id, "91");
    assert_eq!(source.ownership, Ownership::External);
    assert_eq!(source.last_error.unwrap().code, "rate_limited");
    assert_eq!(
        workspace.publication_attempts("T-AB2").unwrap()[0].state,
        AttemptState::Succeeded
    );
    let export = workspace.export().unwrap();
    let context = export["github_publication_context"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["attempt_id"] == "uncertain")
        .unwrap();
    assert_eq!(context["host"], "github.com");
    assert_eq!(context["login"], "sam");
    assert_eq!(context["tracker_started_at"], "2026-01-02T00:00:01Z");
    assert_eq!(
        workspace
            .saved_sources()
            .unwrap()
            .into_iter()
            .map(|source| source.id)
            .collect::<Vec<_>>(),
        ["linear"]
    );
    drop(workspace);
    assert_eq!(
        Workspace::open(path)
            .unwrap()
            .github_repositories()
            .unwrap(),
        repositories
    );
}

#[test]
fn overlapping_legacy_rules_keep_failures_and_only_share_coverage_for_the_same_account() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    ticketd_core::create_workspace_at_format_version(&path, 105).unwrap();
    let fixture = Connection::open(&path).unwrap();
    fixture.execute_batch(
        "INSERT INTO source_connections
           (id, name, provider, site, configuration, account, account_key, contract_version, saved_at, revision)
         VALUES
           ('one','One','github','','{\"repositories\":[\"owner/same\",\"owner/conflict\"]}','sam','id:1',2,'2026-01-01T00:00:00Z','one'),
           ('two','Two','github','','{\"repositories\":[\"owner/same\"]}','SAM','sam',2,'2026-01-01T00:00:00Z','two'),
           ('three','Three','github','','{\"repositories\":[\"owner/conflict\"]}','pat','id:2',2,'2026-01-01T00:00:00Z','three');
         INSERT INTO source_connection_status
           (connection_id,last_attempt_at,last_refreshed_at,error_code,error_message,last_checked_tickets,read_partitions)
         VALUES
           ('one','2026-01-04T00:00:00Z','2026-01-04T00:00:00Z',NULL,NULL,3,'[\"owner/same\",\"owner/conflict\"]'),
           ('two','2026-01-05T00:00:00Z',NULL,'unavailable','Offline',NULL,NULL),
           ('three','2026-01-06T00:00:00Z',NULL,'unauthenticated','Sign in again',NULL,NULL);",
    ).unwrap();
    drop(fixture);

    let mut workspace = Workspace::open(path).unwrap();
    let repositories = workspace.github_repositories().unwrap();
    assert!(
        repositories[0]
            .error
            .as_ref()
            .unwrap()
            .message
            .contains("pat: Sign in again")
    );
    assert_eq!(repositories[0].last_refreshed_at, None);
    assert!(
        repositories[1]
            .error
            .as_ref()
            .unwrap()
            .message
            .contains("SAM: Offline")
    );
    let token = workspace.change_token().unwrap();
    let notices = workspace
        .reconcile_github_migration(|_, login| {
            login.is_none().then(|| VerifiedGithubLogin {
                login: "sam".into(),
                account_id: Some("id:1".into()),
            })
        })
        .unwrap();
    assert!(workspace.change_token().unwrap() > token);
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].repository, "github.com/owner/conflict");
    let repositories = workspace.github_repositories().unwrap();
    assert_eq!(repositories[0].last_refreshed_at, None);
    assert_eq!(
        repositories[1].last_refreshed_at.as_deref(),
        Some("2026-01-04T00:00:00Z")
    );
    assert_eq!(repositories[1].error.as_ref().unwrap().message, "Offline");
    assert_eq!(
        workspace.source_statuses().unwrap()[0].last_checked_tickets,
        None
    );
}

#[test]
fn a_successful_repository_does_not_hide_another_repositorys_failure() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let fixture = Connection::open(&path).unwrap();
    fixture.execute_batch(
        "INSERT INTO github_repository_rules (repository, host, labels, revision, saved_at)
         VALUES ('github.com/o/failed', 'github.com', '[]', '1', '2026-01-01T00:00:00Z'),
                ('github.com/o/healthy', 'github.com', '[]', '2', '2026-01-01T00:00:00Z');
         INSERT INTO github_repository_status
           (repository, last_attempt_at, last_refreshed_at, error_code, error_message, failing_since, last_checked_tickets)
         VALUES ('github.com/o/failed', '2026-01-02T00:00:00Z', NULL,
                 'unavailable', 'Repository is offline', '2026-01-02T00:00:00Z', NULL),
                ('github.com/o/healthy', '2026-01-03T00:00:00Z', '2026-01-03T00:00:00Z',
                 NULL, NULL, NULL, 0);",
    ).unwrap();

    let statuses = workspace.source_statuses().unwrap();
    assert_eq!(statuses.len(), 1);
    let status = &statuses[0];
    assert_eq!(
        status.last_refreshed_at.as_deref(),
        Some("2026-01-03T00:00:00Z")
    );
    assert_eq!(
        status.error.as_ref().unwrap().message,
        "Repository is offline"
    );
    assert_eq!(status.health, SourceHealth::Partial);
    assert_eq!(status.last_checked_tickets, None);

    workspace
        .remove_github_repository("github.com/o/failed")
        .unwrap();
    assert!(workspace.source_statuses().unwrap()[0].error.is_none());
}

#[test]
fn a_name_only_migration_pins_a_project_login_only_after_verification() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    ticketd_core::create_workspace_at_format_version(&path, 105).unwrap();
    let fixture = Connection::open(&path).unwrap();
    fixture.execute_batch(
        "INSERT INTO source_connections
           (id, name, provider, site, configuration, account, account_key, contract_version, saved_at, revision)
         VALUES ('github','GitHub','github','','{\"repositories\":[\"o/r\"]}','octo','octo',2,'2026-01-01T00:00:00Z','old');
         INSERT INTO projects (id, name, path, remote)
         VALUES ('project','Project','/tmp/ticketd-fixture','github.com/o/r');",
    ).unwrap();
    drop(fixture);
    let mut workspace = Workspace::open(&path).unwrap();
    let active = VerifiedGithubLogin {
        login: "different".into(),
        account_id: Some("id:2".into()),
    };

    let notices = workspace
        .reconcile_github_migration(|_, login| login.is_none().then(|| active.clone()))
        .unwrap();
    assert_eq!(notices.len(), 1);
    assert!(notices[0].message.contains("could not be verified"));
    assert_eq!(
        workspace
            .github_project_login(Some("project"), "github.com")
            .unwrap(),
        None
    );

    let notices = workspace
        .reconcile_github_migration(|_, login| {
            Some(match login {
                Some("octo") => VerifiedGithubLogin {
                    login: "Octo".into(),
                    account_id: Some("id:1".into()),
                },
                None => active.clone(),
                _ => panic!("unexpected migration login"),
            })
        })
        .unwrap();
    assert!(notices.is_empty());
    assert_eq!(
        workspace
            .github_project_login(Some("project"), "github.com")
            .unwrap()
            .as_deref(),
        Some("Octo")
    );
}

#[test]
fn a_verified_project_pin_resumes_equivalent_filters_without_an_active_login() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    ticketd_core::create_workspace_at_format_version(&path, 105).unwrap();
    let fixture = Connection::open(&path).unwrap();
    fixture.execute_batch(
        r#"INSERT INTO source_connections
           (id, name, provider, site, configuration, account, account_key, contract_version, saved_at, revision)
         VALUES
            ('one','First','github','','{"repositories":["o/r"],"labels":["bug","urgent"]}','octo','id:1',2,'2026-01-01T00:00:00Z','one'),
            ('two','Second','github','','{"repositories":["o/r","o/other"],"labels":["urgent","bug","bug"]}','OCTO','octo',2,'2026-01-01T00:00:00Z','two');
         INSERT INTO projects (id, name, path, remote)
         VALUES ('project','Project','/tmp/ticketd-fixture','github.com/o/r');
         INSERT INTO source_connection_status
           (connection_id,last_attempt_at,last_refreshed_at,read_partitions)
         VALUES
           ('one','2026-01-02T00:00:00Z','2026-01-02T00:00:00Z','["o/r"]'),
           ('two','2026-01-03T00:00:00Z','2026-01-03T00:00:00Z','["o/other"]');"#,
    ).unwrap();
    drop(fixture);
    let mut workspace = Workspace::open(&path).unwrap();
    Connection::open(&path)
        .unwrap()
        .execute(
            "INSERT INTO github_project_logins VALUES ('project','github.com','octo')",
            [],
        )
        .unwrap();
    let notices = workspace
        .reconcile_github_migration(|_, login| {
            (login == Some("octo")).then(|| VerifiedGithubLogin {
                login: "octo".into(),
                account_id: Some("id:1".into()),
            })
        })
        .unwrap();
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].repository, "github.com/o/other");
    let repository = workspace
        .github_repositories()
        .unwrap()
        .into_iter()
        .find(|repository| repository.rule.repository == "github.com/o/r")
        .unwrap();
    assert_eq!(repository.rule.labels, ["bug", "urgent"]);
    assert_eq!(repository.project_login.as_deref(), Some("octo"));
    assert_eq!(
        repository.last_refreshed_at.as_deref(),
        Some("2026-01-02T00:00:00Z")
    );
}

#[test]
fn saved_repositories_read_returns_local_state_without_checking_hosts() {
    use ticketd_core::source::{Engine, GithubHost, GithubReadiness};

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let web = workspace
        .create_project_with_remote(
            "Web",
            directory.path().to_str().unwrap(),
            Some("github.com/acme/web"),
        )
        .unwrap();
    let api_dir = directory.path().join("api");
    std::fs::create_dir(&api_dir).unwrap();
    let api = workspace
        .create_project_with_remote(
            "API",
            api_dir.to_str().unwrap(),
            Some("github.example.test/acme/api"),
        )
        .unwrap();
    drop(workspace);

    let fixture = Connection::open(&path).unwrap();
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

    let mut workspace = Workspace::open(&path).unwrap();
    let saved = workspace.github_saved_repositories().unwrap();
    assert_eq!(saved.id, "github");
    assert_eq!(saved.repositories.len(), 1);
    assert_eq!(
        saved.repositories[0].rule.repository,
        "github.example.test/acme/api"
    );
    assert_eq!(saved.repositories[0].project_login.as_deref(), Some("bot"));
    assert_eq!(saved.project_sites_without_rules.len(), 1);
    assert_eq!(saved.project_sites_without_rules[0].project.id, web.id);
    assert_eq!(saved.project_sites_without_rules[0].host, "github.com");
    assert!(saved.has_tracked_tickets);

    let engine = Engine::new();
    let mut checked = Vec::new();
    let readiness = workspace
        .github_readiness_with(&engine, |host| {
            checked.push(host.to_owned());
            Ok(GithubHost {
                host: host.into(),
                state: GithubReadiness::Connected,
                login: Some("octo".into()),
                message: None,
            })
        })
        .unwrap();
    assert_eq!(checked, ["github.com", "github.example.test"]);
    assert_eq!(readiness.hosts.len(), 2);
    assert!(readiness.migration_notices.is_empty());
}

#[test]
fn github_repositories_show_their_projects_and_can_be_linked() {
    use ticketd_core::source::Engine;

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let project = workspace
        .create_project("Site", directory.path().to_str().unwrap())
        .unwrap();
    Connection::open(&path)
        .unwrap()
        .execute_batch(
            "INSERT INTO github_repository_rules (repository, host, assignee, labels, revision, saved_at)
             VALUES ('github.com/mori/studio-site', 'github.com', NULL, '[]', 'rev-1', '2026-01-01T00:00:00Z')",
        )
        .unwrap();
    let engine = Engine::new();

    let routes = workspace
        .source_repository_routes(&engine, "github")
        .unwrap();
    assert_eq!(routes.len(), 1);
    assert_eq!(routes[0].repository, "github.com/mori/studio-site");
    assert!(routes[0].project.is_none());

    assert!(matches!(
        workspace.link_source_repository_project(
            &engine,
            "github",
            "github.com/mori/other",
            &project.id
        ),
        Err(ticketd_core::Error::SourceRepositoryNotListed(_))
    ));
    workspace
        .link_source_repository_project(
            &engine,
            "github",
            "github.com/mori/studio-site",
            &project.id,
        )
        .unwrap();
    let routes = workspace
        .source_repository_routes(&engine, "github")
        .unwrap();
    assert_eq!(routes[0].project.as_ref().unwrap().id, project.id);
}
