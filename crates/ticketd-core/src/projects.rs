use crate::format::{ChangeToken::Moves, Storage, Table};

pub(crate) const STORAGE: Storage = Storage::baseline(&[
    Table::exported("project_checkouts", "project_id, path", Moves).legacy_export_order(20),
    Table::exported_with_omissions(
        "projects",
        "id, name, path, remote, archived, workflow_guide_mode, workflow_guide_id, trashed_workflow_guide_id",
        &[(
            "archive_change",
            "an identifier for the desktop's short-lived archive Undo",
        )],
        Moves,
    ).legacy_export_order(19),
]);

use std::path::{Component, Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::project_remote::normalize_project_remote;
use crate::{Error, Workspace, detect_project_remote};

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub path: String,
    pub paths: Vec<String>,
    #[serde(default)]
    pub remote: Option<String>,
    #[serde(default)]
    pub archived: bool,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub struct ProjectArchiveOutcome {
    pub project: Project,
    /// Identifies a transition this write made, so Undo can check it later.
    pub change: Option<String>,
}

impl Project {
    /// The first active Project, in list order, that holds this folder.
    pub fn for_folder<'a>(projects: &'a [Self], folder: &Path) -> Option<&'a Self> {
        let folder = canonicalize_for_matching(folder);
        projects
            .iter()
            .filter(|project| !project.archived)
            .find(|project| {
                std::iter::once(&project.path)
                    .chain(&project.paths)
                    .any(|path| !path.is_empty() && folder.starts_with(path))
            })
    }
}

/// Canonicalize `path`, or its deepest existing ancestor when `path` does not exist yet,
/// so folder prefix matching sees the same canonical root (Windows `\\?\` / 8.3 paths,
/// Unix symlinks) as stored checkout and worktree paths while normalizing `.` and `..`.
pub(crate) fn canonicalize_for_matching(path: &Path) -> PathBuf {
    if path.as_os_str().is_empty() {
        return PathBuf::new();
    }
    if let Ok(canonical) = std::fs::canonicalize(path) {
        return canonical;
    }
    let mut missing = Vec::new();
    let mut current = path;
    while let Some(last) = {
        let mut parts = current.components();
        let last = parts.next_back();
        current = parts.as_path();
        last
    } {
        if matches!(last, Component::RootDir | Component::Prefix(_)) {
            break;
        }
        missing.push(last);
        let probe = if current.as_os_str().is_empty() && path.is_relative() {
            Path::new(".")
        } else if current.as_os_str().is_empty() {
            break;
        } else {
            current
        };
        if let Ok(mut canonical) = std::fs::canonicalize(probe) {
            for component in missing.into_iter().rev() {
                match component {
                    Component::Normal(name) => canonical.push(name),
                    Component::ParentDir => {
                        canonical.pop();
                    }
                    Component::CurDir | Component::RootDir | Component::Prefix(_) => {}
                }
            }
            return canonical;
        }
        if current.as_os_str().is_empty() {
            break;
        }
    }
    path.to_path_buf()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectRemoteChange<'a> {
    Keep,
    Set(&'a str),
    Clear,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckoutRegistration {
    pub project: Project,
    pub warning: Option<CheckoutRemoteMismatch>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckoutRemoteMismatch {
    pub project_remote: String,
    pub checkout_remote: String,
}

pub(crate) fn migrate(tx: &Transaction<'_>) -> Result<(), Error> {
    tx.execute_batch("CREATE TABLE projects (id TEXT PRIMARY KEY, name TEXT NOT NULL, path TEXT NOT NULL); ALTER TABLE tickets ADD COLUMN project_id TEXT REFERENCES projects(id); CREATE INDEX tickets_project_id ON tickets(project_id);")?;
    Ok(())
}

pub(crate) fn migrate_checkouts(tx: &Transaction<'_>) -> Result<(), Error> {
    tx.execute_batch("CREATE TABLE project_checkouts (project_id TEXT NOT NULL REFERENCES projects(id), path TEXT NOT NULL, PRIMARY KEY(project_id, path)); INSERT INTO project_checkouts SELECT id, path FROM projects;")?;
    Ok(())
}

pub(crate) fn migrate_remote(tx: &Transaction<'_>) -> Result<(), Error> {
    let present: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('projects') WHERE name = 'remote')",
        [],
        |row| row.get(0),
    )?;
    if !present {
        tx.execute_batch("ALTER TABLE projects ADD COLUMN remote TEXT COLLATE NOCASE")?;
    }
    tx.execute_batch(
        "CREATE UNIQUE INDEX IF NOT EXISTS projects_remote ON projects(remote) WHERE remote IS NOT NULL",
    )?;
    Ok(())
}

pub(crate) fn migrate_archived(tx: &Transaction<'_>) -> Result<(), Error> {
    tx.execute_batch(
        "ALTER TABLE projects ADD COLUMN archived INTEGER NOT NULL DEFAULT 0;
         ALTER TABLE projects ADD COLUMN archive_change TEXT;",
    )?;
    Ok(())
}

impl Workspace {
    pub fn register_checkout(&mut self, id: &str, path: &str) -> Result<Project, Error> {
        self.register_normalized_checkout(id, &normalize(path)?)
    }

    pub fn register_checkout_with_warning(
        &mut self,
        id: &str,
        path: &str,
    ) -> Result<CheckoutRegistration, Error> {
        let path = normalize(path)?;
        let project = self.register_normalized_checkout(id, &path)?;
        let warning = project.remote.as_ref().and_then(|project_remote| {
            let checkout_remote = detect_project_remote(Path::new(&path)).suggested?;
            (!project_remote.eq_ignore_ascii_case(&checkout_remote)).then(|| {
                CheckoutRemoteMismatch {
                    project_remote: project_remote.clone(),
                    checkout_remote,
                }
            })
        });
        Ok(CheckoutRegistration { project, warning })
    }

    fn register_normalized_checkout(&mut self, id: &str, path: &str) -> Result<Project, Error> {
        crate::write_scope::run(&self.connection, |tx| {
            let project = ensure_active(tx, id)?;
            ensure_path_free(tx, path, id)?;
            tx.execute(
                "INSERT OR IGNORE INTO project_checkouts (project_id, path) VALUES (?1, ?2)",
                params![id, path],
            )?;
            // The first checkout registered after the last was removed becomes primary.
            if project.path.is_empty() {
                tx.execute(
                    "UPDATE projects SET path = ?1 WHERE id = ?2",
                    params![path, id],
                )?;
            }
            find(tx, id)
        })
    }

    pub fn remove_checkout(&mut self, id: &str, path: &str) -> Result<Project, Error> {
        // The folder may be gone already, which is why it is being unregistered;
        // normalize outside the write lock just like `register_checkout`.
        let normalized = normalize(path).unwrap_or_else(|_| path.trim().to_owned());
        crate::write_scope::run(&self.connection, |tx| {
            let project = ensure_active(tx, id)?;
            let removed = tx.execute(
                "DELETE FROM project_checkouts WHERE project_id = ?1 AND path = ?2",
                params![id, &normalized],
            )?;
            // A stale primary path that an older version left behind counts as registered:
            // unregistering it clears it below.
            if removed == 0 && project.path != normalized {
                return Err(Error::CheckoutNotRegistered(project.name));
            }
            // `path` names the primary checkout and must stay one of `paths`: move it to a
            // remaining checkout, or clear it when the last one is gone.
            let remaining = paths(tx, id)?;
            if !remaining.contains(&project.path) {
                let next = remaining.into_iter().next().unwrap_or_default();
                tx.execute(
                    "UPDATE projects SET path = ?1 WHERE id = ?2",
                    params![next, id],
                )?;
            }
            find(tx, id)
        })
    }

    pub fn resolve_project(&self, directory: &std::path::Path) -> Result<Option<Project>, Error> {
        self.resolve_project_for_directory(directory, false)
    }

    /// Resolve an explicit instruction scope from a folder, including managed worktrees.
    pub fn resolve_instruction_project(&self, directory: &Path) -> Result<Option<Project>, Error> {
        self.resolve_project_for_directory(directory, true)
    }

    fn resolve_project_for_directory(
        &self,
        directory: &Path,
        include_worktrees: bool,
    ) -> Result<Option<Project>, Error> {
        let directory = std::fs::canonicalize(directory)?;
        self.read(|workspace| {
            let worktree_projects = if include_worktrees {
                crate::managed_worktrees::ready_worktree_projects_for_folder(
                    &workspace.connection,
                    &directory,
                )?
            } else {
                Vec::new()
            };
            let mut matches = Vec::new();
            for project in list_projects_on(&workspace.connection)?
                .into_iter()
                .filter(|project| !project.archived)
            {
                let in_checkout = project.paths.iter().any(|path| {
                    std::fs::canonicalize(path).is_ok_and(|root| directory.starts_with(root))
                });
                let in_worktree = worktree_projects.iter().any(|pid| pid == &project.id);
                if in_checkout || in_worktree {
                    matches.push(project);
                }
            }
            match matches.len() {
                0 => Ok(None),
                1 => Ok(matches.pop()),
                _ => Err(Error::AmbiguousProject(
                    matches
                        .iter()
                        .map(|project| format!("{} ({})", project.name, project.id))
                        .collect::<Vec<_>>()
                        .join(", "),
                )),
            }
        })
    }

    pub fn create_project(&mut self, name: &str, path: &str) -> Result<Project, Error> {
        self.create_project_with_remote(name, path, None)
    }

    pub fn create_project_with_remote(
        &mut self,
        name: &str,
        path: &str,
        remote: Option<&str>,
    ) -> Result<Project, Error> {
        let mut project = prepare_create(name, path)?;
        project.remote = remote.map(validate_remote).transpose()?;
        crate::write_scope::run(&self.connection, |tx| insert(tx, project))
    }

    pub fn edit_project(&mut self, id: &str, name: &str, path: &str) -> Result<Project, Error> {
        self.edit_project_with_remote(id, name, path, ProjectRemoteChange::Keep)
    }

    pub fn edit_project_with_remote(
        &mut self,
        id: &str,
        name: &str,
        path: &str,
        remote: ProjectRemoteChange<'_>,
    ) -> Result<Project, Error> {
        let (name, path) = (name.trim(), path.trim());
        crate::write_scope::run(&self.connection, |tx| {
            let old = ensure_active(tx, id)?;
            if name.is_empty() {
                return Err(Error::EmptyProject);
            }
            // Moving the checkout needs a folder that exists. Sending the path back
            // unchanged is a rename: it must still work after the folder was moved away.
            let target = match normalize(path) {
                Ok(path) => Some(path),
                Err(_) if path.is_empty() && old.path.is_empty() => None,
                Err(Error::NoCheckoutFolder(_)) if !path.is_empty() && path == old.path => None,
                Err(Error::NoCheckoutFolder(_)) if path.is_empty() => {
                    return Err(Error::EmptyProject);
                }
                Err(error) => return Err(error),
            };
            if let Some(path) = &target {
                ensure_path_free(tx, path, id)?;
            }
            let remote = match remote {
                ProjectRemoteChange::Keep => old.remote,
                ProjectRemoteChange::Set(remote) => {
                    let remote = validate_remote(remote)?;
                    ensure_remote_free(tx, &remote, id)?;
                    Some(remote)
                }
                ProjectRemoteChange::Clear => None,
            };
            tx.execute(
                "UPDATE projects SET name = ?1, remote = ?2 WHERE id = ?3",
                params![name, remote, id],
            )?;
            if let Some(path) = target {
                tx.execute(
                    "UPDATE projects SET path = ?1 WHERE id = ?2",
                    params![path, id],
                )?;
                if old.path != path {
                    tx.execute(
                        "DELETE FROM project_checkouts WHERE project_id = ?1 AND path = ?2",
                        params![id, old.path],
                    )?;
                }
                // Also when the path is unchanged: a path an older version left behind after
                // its checkout was unregistered is registered again by naming it.
                tx.execute(
                    "INSERT OR IGNORE INTO project_checkouts (project_id, path) VALUES (?1, ?2)",
                    params![id, path],
                )?;
            }
            self.show_project(id)
        })
    }

    pub fn set_project_archived(&mut self, id: &str, archived: bool) -> Result<Project, Error> {
        Ok(self.change_project_archive(id, archived, None)?.project)
    }

    /// With an expected change, apply Undo only if the same transition is still current.
    pub fn change_project_archive(
        &mut self,
        id: &str,
        archived: bool,
        expected_change: Option<&str>,
    ) -> Result<ProjectArchiveOutcome, Error> {
        crate::write_scope::run(&self.connection, |tx| {
            let mut project = find(tx, id)?;
            let change = if project.archived == archived {
                None
            } else {
                let change = Uuid::new_v4().to_string();
                let updated = tx.execute(
                    "UPDATE projects SET archived = ?1, archive_change = ?2
                     WHERE id = ?3 AND (?4 IS NULL OR archive_change = ?4)",
                    params![archived, change, id, expected_change],
                )?;
                if updated == 1 {
                    project.archived = archived;
                    Some(change)
                } else {
                    None
                }
            };
            Ok(ProjectArchiveOutcome { project, change })
        })
    }

    pub fn show_project(&self, id: &str) -> Result<Project, Error> {
        find(&self.connection, id)
    }

    /// The Project whose registered checkout holds `folder`.
    /// Checkout paths are stored canonical, so the folder is resolved first when it exists.
    pub fn project_for_folder(&self, folder: &Path) -> Result<Option<Project>, Error> {
        Ok(Project::for_folder(&self.list_projects()?, folder).cloned())
    }

    pub fn list_projects(&self) -> Result<Vec<Project>, Error> {
        self.read(|_| list_projects_on(&self.connection))
    }
}

pub(crate) fn list_projects_on(connection: &Connection) -> Result<Vec<Project>, Error> {
    let mut statement = connection
        .prepare("SELECT id, name, path, remote, archived FROM projects ORDER BY name, id")?;
    let rows = statement
        .query_map([], row)?
        .collect::<Result<Vec<_>, _>>()?;
    rows.into_iter()
        .map(|mut project| {
            project.paths = paths(connection, &project.id)?;
            Ok(project)
        })
        .collect()
}

/// How an execution folder identified an active Project.
pub(crate) enum ProjectFolderMatch {
    Worktree,
    Checkout,
}

/// Active Project matching `folder` via a ready managed worktree, then a registered checkout.
pub(crate) fn match_active_project_folder(
    connection: &Connection,
    folder: &Path,
) -> Result<Option<(Project, ProjectFolderMatch)>, Error> {
    let projects = list_projects_on(connection)?;
    let worktree_projects =
        crate::managed_worktrees::ready_worktree_projects_for_folder(connection, folder)?;
    if let Some(project) = projects
        .iter()
        .find(|project| !project.archived && worktree_projects.iter().any(|pid| pid == &project.id))
    {
        return Ok(Some((project.clone(), ProjectFolderMatch::Worktree)));
    }
    Ok(Project::for_folder(&projects, folder)
        .cloned()
        .map(|project| (project, ProjectFolderMatch::Checkout)))
}

pub(crate) fn prepare_create(name: &str, path: &str) -> Result<Project, Error> {
    let (name, path) = validate(name, path)?;
    let path = normalize(path)?;
    Ok(Project {
        id: Uuid::new_v4().to_string(),
        name: name.to_owned(),
        paths: vec![path.clone()],
        path,
        remote: None,
        archived: false,
    })
}

pub(crate) fn insert(
    tx: &crate::write_scope::WriteScope<'_>,
    project: Project,
) -> Result<Project, Error> {
    ensure_path_free(tx, &project.path, &project.id)?;
    if let Some(remote) = &project.remote {
        ensure_remote_free(tx, remote, &project.id)?;
    }
    tx.execute(
        "INSERT INTO projects (id, name, path, remote) VALUES (?1, ?2, ?3, ?4)",
        params![project.id, project.name, project.path, project.remote],
    )?;
    tx.execute(
        "INSERT INTO project_checkouts (project_id, path) VALUES (?1, ?2)",
        params![project.id, project.path],
    )?;
    Ok(project)
}

/// Reject a checkout folder already registered to another Project. Checked in code,
/// not by a UNIQUE index, so existing workspaces that already hold duplicates still open.
fn ensure_path_free(connection: &Connection, path: &str, project_id: &str) -> Result<(), Error> {
    let owner: Option<String> = connection
        .query_row(
            "SELECT p.name FROM project_checkouts c JOIN projects p ON p.id = c.project_id WHERE c.path = ?1 AND c.project_id <> ?2 ORDER BY p.name LIMIT 1",
            params![path, project_id],
            |row| row.get(0),
        )
        .optional()?;
    match owner {
        Some(name) => Err(Error::CheckoutTaken(name)),
        None => Ok(()),
    }
}

pub(crate) fn link_remote_if_unset(
    tx: &crate::write_scope::WriteScope<'_>,
    id: &str,
    remote: &str,
) -> Result<Project, Error> {
    let mut project = ensure_active(tx, id)?;
    if project.remote.is_some() {
        return Err(Error::ProjectAlreadyHasRemote(project.name));
    }
    if project.paths.is_empty() {
        return Err(Error::ProjectCheckoutRequired(project.name));
    }
    let remote = validate_remote(remote)?;
    ensure_remote_free(tx, &remote, id)?;
    tx.execute(
        "UPDATE projects SET remote = ?1 WHERE id = ?2",
        params![remote, id],
    )?;
    project.remote = Some(remote);
    Ok(project)
}

fn ensure_remote_free(
    connection: &Connection,
    remote: &str,
    project_id: &str,
) -> Result<(), Error> {
    if let Some(project) = find_by_remote(connection, remote)?
        && project.id != project_id
    {
        return Err(Error::ProjectRemoteTaken {
            remote: remote.to_owned(),
            project: project.name,
        });
    }
    Ok(())
}

fn validate_remote(remote: &str) -> Result<String, Error> {
    normalize_project_remote(remote).ok_or(Error::InvalidProjectRemote)
}

fn validate<'a>(name: &'a str, path: &'a str) -> Result<(&'a str, &'a str), Error> {
    let (name, path) = (name.trim(), path.trim());
    if name.is_empty() || path.is_empty() {
        return Err(Error::EmptyProject);
    }
    Ok((name, path))
}

fn row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Project> {
    Ok(Project {
        id: row.get(0)?,
        name: row.get(1)?,
        path: row.get(2)?,
        paths: Vec::new(),
        remote: row.get(3)?,
        archived: row.get(4)?,
    })
}

pub(crate) fn find(connection: &Connection, id: &str) -> Result<Project, Error> {
    let mut project = connection
        .query_row(
            "SELECT id, name, path, remote, archived FROM projects WHERE id = ?1",
            [id],
            row,
        )
        .optional()?
        .ok_or_else(|| Error::ProjectNotFound(id.to_owned()))?;
    project.paths = paths(connection, id)?;
    Ok(project)
}

pub(crate) fn ensure_active(connection: &Connection, id: &str) -> Result<Project, Error> {
    let project = find(connection, id)?;
    if project.archived {
        return Err(Error::ProjectArchived(project.name));
    }
    Ok(project)
}

pub(crate) fn find_by_remote(
    connection: &Connection,
    remote: &str,
) -> Result<Option<Project>, Error> {
    let mut project = connection
        .query_row(
            "SELECT id, name, path, remote, archived FROM projects WHERE remote = ?1",
            [remote],
            row,
        )
        .optional()?;
    if let Some(project) = &mut project {
        project.paths = paths(connection, &project.id)?;
    }
    Ok(project)
}

fn paths(connection: &Connection, id: &str) -> Result<Vec<String>, Error> {
    let mut statement = connection
        .prepare("SELECT path FROM project_checkouts WHERE project_id = ?1 ORDER BY path")?;
    Ok(statement
        .query_map([id], |row| row.get(0))?
        .collect::<Result<Vec<_>, _>>()?)
}

fn normalize(path: &str) -> Result<String, Error> {
    let canonical = match std::fs::canonicalize(path) {
        Ok(canonical) if canonical.is_dir() => canonical,
        // A file is not the folder of a checkout.
        Ok(_) => return Err(Error::NoCheckoutFolder(path.to_owned())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(Error::NoCheckoutFolder(path.to_owned()));
        }
        Err(error) => return Err(error.into()),
    };
    canonical
        .to_str()
        .map(str::to_owned)
        .ok_or(Error::InvalidCheckoutPath)
}
