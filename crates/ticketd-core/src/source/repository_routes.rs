use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{
    ConfiguredSource, Engine, GITHUB_INTEGRATION, REPOSITORIES, SourceError, configured_source,
    unknown_connection,
};
use crate::{Error, Project, Workspace, projects, read_scope, write_scope};

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceRepositoryProject {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceRepositoryRoute {
    /// The repository as it appears in the saved discovery configuration.
    pub repository: String,
    /// The connector's canonical Project remote, when it can identify the repository.
    pub project_remote: Option<String>,
    /// The active Project that would receive a newly discovered ticket.
    pub project: Option<SourceRepositoryProject>,
    /// An archived Project still reserves the remote while import routing is paused.
    #[serde(default)]
    pub archived_project_name: Option<String>,
}

impl Workspace {
    /// Reads the persisted discovery repositories and their current routes offline.
    pub fn source_repository_routes(
        &self,
        engine: &Engine,
        connection_id: &str,
    ) -> Result<Vec<SourceRepositoryRoute>, Error> {
        read_scope::run(&self.connection, |connection| {
            if connection_id == GITHUB_INTEGRATION {
                return github_repositories(connection)?
                    .into_iter()
                    .map(|repository| route(connection, repository.clone(), Some(repository)))
                    .collect();
            }
            let Some(source) = configured_source(connection, connection_id)? else {
                return Ok(Vec::new());
            };
            let scoped = source.bind(engine);
            let available = match source.verify_effective_site(&scoped) {
                Ok(()) => true,
                Err(SourceError::UnknownProvider(_)) => false,
                Err(error) => return Err(error.into()),
            };
            saved_repositories(&source)
                .into_iter()
                .map(|repository| {
                    let project_remote = if available {
                        scoped.repository_for_destination(&source.saved.provider, &repository)?
                    } else {
                        None
                    };
                    route(connection, repository, project_remote)
                })
                .collect()
        })
    }

    /// Sets only the Project remote, provided the repository is still saved and the
    /// project still has no remote. Backfill is reviewed and confirmed separately.
    pub fn link_source_repository_project(
        &mut self,
        engine: &Engine,
        connection_id: &str,
        repository: &str,
        project_id: &str,
    ) -> Result<Project, Error> {
        write_scope::run(&self.connection, |tx| {
            let remote = saved_repository_remote(tx, engine, connection_id, repository)?;
            projects::link_remote_if_unset(tx, project_id, &remote)
        })
    }

    /// Creates a project and its first checkout for a still-saved discovery repository.
    pub fn create_source_repository_project(
        &mut self,
        engine: &Engine,
        connection_id: &str,
        repository: &str,
        name: &str,
        path: &str,
    ) -> Result<Project, Error> {
        let mut project = projects::prepare_create(name, path)?;
        write_scope::run(&self.connection, |tx| {
            let remote = saved_repository_remote(tx, engine, connection_id, repository)?;
            project.remote = Some(
                crate::project_remote::normalize_project_remote(&remote)
                    .ok_or(Error::InvalidProjectRemote)?,
            );
            projects::insert(tx, project)
        })
    }
}

/// GitHub keeps its repositories as rules, already spelled as Project remotes.
fn github_repositories(connection: &Connection) -> Result<Vec<String>, Error> {
    let mut statement =
        connection.prepare("SELECT repository FROM github_repository_rules ORDER BY repository")?;
    Ok(statement
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?)
}

fn route(
    connection: &Connection,
    repository: String,
    project_remote: Option<String>,
) -> Result<SourceRepositoryRoute, Error> {
    let claim = match &project_remote {
        Some(remote) => projects::find_by_remote(connection, remote)?,
        None => None,
    };
    let (project, archived_project_name) = match claim {
        Some(project) if project.archived => (None, Some(project.name)),
        Some(project) => (
            Some(SourceRepositoryProject {
                id: project.id,
                name: project.name,
            }),
            None,
        ),
        None => (None, None),
    };
    Ok(SourceRepositoryRoute {
        repository,
        project_remote,
        project,
        archived_project_name,
    })
}

fn saved_repository_remote(
    connection: &Connection,
    engine: &Engine,
    connection_id: &str,
    repository: &str,
) -> Result<String, Error> {
    if connection_id == GITHUB_INTEGRATION {
        return github_repositories(connection)?
            .into_iter()
            .find(|saved| saved == repository)
            .ok_or_else(|| Error::SourceRepositoryNotListed(repository.to_owned()));
    }
    let source = configured_source(connection, connection_id)?
        .ok_or_else(|| unknown_connection(connection_id))?;
    if !saved_repositories(&source)
        .iter()
        .any(|saved| saved == repository)
    {
        return Err(Error::SourceRepositoryNotListed(repository.to_owned()));
    }
    let scoped = source.bind(engine);
    source.verify_effective_site(&scoped)?;
    scoped
        .repository_for_destination(&source.saved.provider, repository)?
        .ok_or_else(|| {
            SourceError::Unsupported("linking a discovery repository to a project").into()
        })
}

fn saved_repositories(source: &ConfiguredSource) -> Vec<String> {
    source
        .saved
        .config
        .get(REPOSITORIES)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}
