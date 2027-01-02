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
                    .any(|path| path_is_within(&folder, Path::new(path)))
            })
    }
}

pub(crate) fn path_is_within(folder: &Path, root: &Path) -> bool {
    if root.as_os_str().is_empty() {
        return false;
    }
    if folder.starts_with(root) {
        return true;
    }
    // Pre-existing Windows rows or >MAX_PATH subdirectories under shorter roots
    // mix `\\?\` verbatim prefixes and ordinary paths. Compare matching forms.
    if let (Some(folder_str), Some(root_str)) = (folder.to_str(), root.to_str()) {
        let root_variants = stored_path_variants(root_str);
        return stored_path_variants(folder_str).iter().any(|folder_var| {
            let folder_path = Path::new(folder_var);
            root_variants
                .iter()
                .any(|root_var| folder_path.starts_with(root_var))
        });
    }
    false
}

pub(crate) fn paths_match(left: &Path, right: &Path) -> bool {
    if left == right {
        return true;
    }
    if let (Some(left_str), Some(right_str)) = (left.to_str(), right.to_str()) {
        let right_variants = stored_path_variants(right_str);
        return stored_path_variants(left_str)
            .iter()
            .any(|variant| right_variants.contains(variant));
    }
    false
}

fn is_windows_reserved_name(component: &str) -> bool {
    let stem = component
        .split('.')
        .next()
        .unwrap_or(component)
        .trim_end_matches(' ');
    let mut chars = stem.chars();
    match (
        chars.next().map(|c| c.to_ascii_uppercase()),
        chars.next().map(|c| c.to_ascii_uppercase()),
        chars.next().map(|c| c.to_ascii_uppercase()),
        chars.next(),
        chars.next(),
    ) {
        (Some('C'), Some('O'), Some('N'), None, None)
        | (Some('P'), Some('R'), Some('N'), None, None)
        | (Some('A'), Some('U'), Some('X'), None, None)
        | (Some('N'), Some('U'), Some('L'), None, None) => true,
        (Some('C'), Some('O'), Some('M'), Some(d), None)
        | (Some('L'), Some('P'), Some('T'), Some(d), None) => {
            matches!(d, '1'..='9' | '¹' | '²' | '³')
        }
        _ => false,
    }
}

pub(crate) fn is_safe_win32_component(component: &str) -> bool {
    !component.is_empty()
        && component != "."
        && component != ".."
        && !component.ends_with(['.', ' '])
        && !component
            .chars()
            .any(|c| matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*') || (c as u32) < 0x20)
        && !is_windows_reserved_name(component)
}

/// Simplifies a Windows `\\?\` verbatim path to its ordinary form (`C:\...` or
/// `\\server\share\...`) when Win32 path parsing preserves the exact same target.
fn simplify_windows_verbatim_str(text: &str) -> Option<String> {
    let rest = text.strip_prefix(r"\\?\")?;
    let (candidate, tail) = if let Some(unc) = rest.strip_prefix(r"UNC\") {
        let mut parts = unc.splitn(3, '\\');
        let server = parts
            .next()
            .filter(|part| !matches!(*part, "" | "." | "?"))?;
        let share = parts.next().filter(|part| !part.is_empty())?;
        if !is_safe_win32_component(server) || !is_safe_win32_component(share) {
            return None;
        }
        let remainder = parts.next().unwrap_or("");
        let candidate = if remainder.is_empty() {
            format!(r"\\{server}\{share}")
        } else {
            format!(r"\\{server}\{share}\{remainder}")
        };
        (candidate, remainder)
    } else {
        let mut chars = rest.chars();
        let drive = chars.next().filter(char::is_ascii_alphabetic)?;
        if chars.next() != Some(':') || chars.next() != Some('\\') {
            return None;
        }
        let tail = &rest[3..];
        (format!("{drive}:\\{tail}"), tail)
    };

    if candidate.contains('/') || candidate.contains('\0') {
        return None;
    }
    // Win32 non-verbatim APIs require length < MAX_PATH (260 UTF-16 code units including NUL).
    if candidate.encode_utf16().count() > 259 {
        return None;
    }
    let tail_without_trailing_sep = tail.strip_suffix('\\').unwrap_or(tail);
    if !tail_without_trailing_sep.is_empty()
        && !tail_without_trailing_sep
            .split('\\')
            .all(is_safe_win32_component)
    {
        return None;
    }
    Some(candidate)
}

/// Converts an ordinary Windows path (`C:\...` or `\\server\share...`) into its
/// `\\?\` verbatim counterpart, for matching pre-existing verbatim database rows.
fn windows_verbatim_alias(text: &str) -> Option<String> {
    if text.starts_with(r"\\?\") {
        return None;
    }
    if let Some(unc) = text.strip_prefix(r"\\") {
        let mut parts = unc.splitn(2, '\\');
        let server = parts
            .next()
            .filter(|part| !matches!(*part, "" | "." | "?"))?;
        let rest = parts.next().filter(|part| !part.is_empty())?;
        return Some(format!(r"\\?\UNC\{server}\{rest}"));
    }
    let mut chars = text.chars();
    let drive = chars.next().filter(char::is_ascii_alphabetic)?;
    if chars.next() == Some(':') && chars.next() == Some('\\') {
        return Some(format!(r"\\?\{drive}:\{}", &text[3..]));
    }
    None
}

pub(crate) fn stored_path_variants(path: &str) -> Vec<String> {
    let mut variants = vec![path.to_owned()];
    if let Some(simplified) = simplify_windows_verbatim_str(path)
        && !variants.contains(&simplified)
    {
        variants.push(simplified);
    }
    if let Some(verbatim) = windows_verbatim_alias(path)
        && !variants.contains(&verbatim)
    {
        variants.push(verbatim);
    }
    variants
}

pub(crate) fn simplify_path_for_storage(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    if let Some(text) = path.to_str()
        && let Some(simplified) = simplify_windows_verbatim_str(text)
    {
        return PathBuf::from(simplified);
    }
    path
}

/// Canonicalize `path`, or its deepest existing ancestor when `path` does not exist yet,
/// so folder prefix matching sees the same canonical root (Windows ordinary/verbatim / 8.3
/// paths, Unix symlinks) as stored checkout and worktree paths while normalizing `.` and `..`.
pub(crate) fn canonicalize_for_matching(path: &Path) -> PathBuf {
    if path.as_os_str().is_empty() {
        return PathBuf::new();
    }
    if let Ok(canonical) = std::fs::canonicalize(path) {
        return simplify_path_for_storage(canonical);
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
        if let Ok(canonical) = std::fs::canonicalize(probe) {
            let mut canonical = simplify_path_for_storage(canonical);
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
            // Collapse any pre-existing Windows verbatim alias (e.g. `\\?\C:\...`) for this
            // project instead of registering a second row for the same folder.
            let already_registered = project.paths.iter().any(|existing| existing == path);
            if !already_registered {
                let mut migrated_existing = false;
                for alias in stored_path_variants(path) {
                    if alias == path {
                        continue;
                    }
                    let updated = tx.execute(
                        "UPDATE project_checkouts SET path = ?1 WHERE project_id = ?2 AND path = ?3",
                        params![path, id, alias],
                    )?;
                    if updated > 0 {
                        migrated_existing = true;
                        if project.path == alias {
                            tx.execute(
                                "UPDATE projects SET path = ?1 WHERE id = ?2",
                                params![path, id],
                            )?;
                        }
                    }
                }
                if !migrated_existing {
                    tx.execute(
                        "INSERT OR IGNORE INTO project_checkouts (project_id, path) VALUES (?1, ?2)",
                        params![id, path],
                    )?;
                }
            }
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
        let variants = stored_path_variants(&normalized);
        crate::write_scope::run(&self.connection, |tx| {
            let project = ensure_active(tx, id)?;
            let mut removed = 0;
            for variant in &variants {
                removed += tx.execute(
                    "DELETE FROM project_checkouts WHERE project_id = ?1 AND path = ?2",
                    params![id, variant],
                )?;
            }
            // A stale primary path that an older version left behind counts as registered:
            // unregistering it clears it below.
            if removed == 0 && !variants.contains(&project.path) {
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
        let directory = simplify_path_for_storage(std::fs::canonicalize(directory)?);
        let (projects, worktree_projects) = self.read(|workspace| {
            let mut statement = workspace.connection.prepare_cached(
                "SELECT p.id, p.name, p.path, p.remote, c.path
                   FROM projects p
                   LEFT JOIN project_checkouts c ON c.project_id = p.id
                  WHERE p.archived = 0
                  ORDER BY p.name, p.id, c.path",
            )?;
            let mut projects: Vec<Project> = Vec::new();
            let mut rows = statement.query([])?;
            while let Some(row) = rows.next()? {
                let id: String = row.get(0)?;
                let checkout: Option<String> = row.get(4)?;
                if let Some(last) = projects.last_mut().filter(|project| project.id == id) {
                    if let Some(path) = checkout {
                        last.paths.push(path);
                    }
                } else {
                    let mut paths = Vec::new();
                    if let Some(path) = checkout {
                        paths.push(path);
                    }
                    projects.push(Project {
                        id,
                        name: row.get(1)?,
                        path: row.get(2)?,
                        paths,
                        remote: row.get(3)?,
                        archived: false,
                    });
                }
            }
            drop(rows);
            drop(statement);
            if projects.is_empty() {
                return Ok((projects, Vec::new()));
            }
            let worktree_projects = if include_worktrees {
                crate::managed_worktrees::ready_worktree_projects_for_folder(
                    &workspace.connection,
                    &directory,
                )?
            } else {
                Vec::new()
            };
            Ok((projects, worktree_projects))
        })?;
        if projects.is_empty() {
            return Ok(None);
        }
        let mut matches = Vec::new();
        for project in projects {
            let in_checkout = project.paths.iter().any(|path| {
                std::fs::canonicalize(path)
                    .map(simplify_path_for_storage)
                    .is_ok_and(|root| path_is_within(&directory, &root))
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
                Err(Error::NoCheckoutFolder(_))
                    if !path.is_empty()
                        && stored_path_variants(&old.path).iter().any(|v| v == path) =>
                {
                    None
                }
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
                for old_variant in stored_path_variants(&old.path) {
                    if old_variant != path {
                        tx.execute(
                            "DELETE FROM project_checkouts WHERE project_id = ?1 AND path = ?2",
                            params![id, old_variant],
                        )?;
                    }
                }
                for target_variant in stored_path_variants(&path) {
                    if target_variant != path {
                        tx.execute(
                            "DELETE FROM project_checkouts WHERE project_id = ?1 AND path = ?2",
                            params![id, target_variant],
                        )?;
                    }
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
    let mut statement = connection.prepare_cached(
        "SELECT id, name, path, remote, archived FROM projects ORDER BY name, id",
    )?;
    let mut projects = statement
        .query_map([], row)?
        .collect::<Result<Vec<_>, _>>()?;
    if projects.is_empty() {
        return Ok(projects);
    }
    let mut checkouts = connection.prepare_cached(
        "SELECT project_id, path FROM project_checkouts ORDER BY project_id, path",
    )?;
    let mut by_project: std::collections::HashMap<String, Vec<String>> =
        std::collections::HashMap::with_capacity(projects.len());
    let mut rows = checkouts.query([])?;
    while let Some(row) = rows.next()? {
        by_project.entry(row.get(0)?).or_default().push(row.get(1)?);
    }
    for project in &mut projects {
        if let Some(paths) = by_project.remove(&project.id) {
            project.paths = paths;
        }
    }
    Ok(projects)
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
    for variant in stored_path_variants(path) {
        let owner: Option<String> = connection
            .query_row(
                "SELECT p.name FROM project_checkouts c JOIN projects p ON p.id = c.project_id WHERE c.path = ?1 AND c.project_id <> ?2 ORDER BY p.name LIMIT 1",
                params![variant, project_id],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(name) = owner {
            return Err(Error::CheckoutTaken(name));
        }
    }
    Ok(())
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

pub(crate) fn exists(connection: &Connection, id: &str) -> Result<(), Error> {
    let found: Option<i64> = connection
        .prepare_cached("SELECT 1 FROM projects WHERE id = ?1")?
        .query_row([id], |row| row.get(0))
        .optional()?;
    found
        .map(|_| ())
        .ok_or_else(|| Error::ProjectNotFound(id.to_owned()))
}

pub(crate) fn ensure_active_id(connection: &Connection, id: &str) -> Result<(), Error> {
    let (name, archived): (String, bool) = connection
        .prepare_cached("SELECT name, archived FROM projects WHERE id = ?1")?
        .query_row([id], |row| Ok((row.get(0)?, row.get(1)?)))
        .optional()?
        .ok_or_else(|| Error::ProjectNotFound(id.to_owned()))?;
    if archived {
        return Err(Error::ProjectArchived(name));
    }
    Ok(())
}

pub(crate) fn find(connection: &Connection, id: &str) -> Result<Project, Error> {
    let mut project = connection
        .prepare_cached("SELECT id, name, path, remote, archived FROM projects WHERE id = ?1")?
        .query_row([id], row)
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
        .prepare_cached("SELECT path FROM project_checkouts WHERE project_id = ?1 ORDER BY path")?;
    Ok(statement
        .query_map([id], |row| row.get(0))?
        .collect::<Result<Vec<_>, _>>()?)
}

fn normalize(path: &str) -> Result<String, Error> {
    let canonical = match std::fs::canonicalize(path) {
        Ok(canonical) if canonical.is_dir() => simplify_path_for_storage(canonical),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simplifies_ordinary_windows_verbatim_paths_and_preserves_unsafe_ones() {
        assert_eq!(
            simplify_windows_verbatim_str(r"\\?\C:\Users\me\code\app").as_deref(),
            Some(r"C:\Users\me\code\app")
        );
        assert_eq!(
            simplify_windows_verbatim_str(r"\\?\C:\").as_deref(),
            Some(r"C:\")
        );
        assert_eq!(
            simplify_windows_verbatim_str(r"\\?\UNC\server\share\repo").as_deref(),
            Some(r"\\server\share\repo")
        );
        assert_eq!(
            simplify_windows_verbatim_str(r"\\?\UNC\server\share").as_deref(),
            Some(r"\\server\share")
        );

        // Paths that exceed MAX_PATH or contain reserved names / special components stay verbatim.
        let too_long = format!(r"\\?\C:\{}", "a".repeat(260));
        assert_eq!(simplify_windows_verbatim_str(&too_long), None);
        // 259 UTF-16 code units fits (`C:\` = 3 + 256 = 259); adding 1 surrogate pair (2 UTF-16 units) exceeds 259.
        let fits_utf16 = format!(r"\\?\C:\{}", "a".repeat(256));
        assert!(simplify_windows_verbatim_str(&fits_utf16).is_some());
        let surrogate_over_limit = format!(r"\\?\C:\{}😀", "a".repeat(255));
        assert_eq!(surrogate_over_limit.len(), 4 + 3 + 255 + 4);
        assert_eq!(simplify_windows_verbatim_str(&surrogate_over_limit), None);
        assert_eq!(simplify_windows_verbatim_str(r"\\?\C:"), None);
        assert_eq!(simplify_windows_verbatim_str(r"\\?\UNC\.\pipe\foo"), None);
        assert_eq!(simplify_windows_verbatim_str(r"\\?\UNC\?\C:\foo"), None);
        assert_eq!(simplify_windows_verbatim_str(r"\\?\C:\dir\CON"), None);
        assert_eq!(simplify_windows_verbatim_str(r"\\?\C:\dir\nul.txt"), None);
        assert_eq!(simplify_windows_verbatim_str(r"\\?\C:\dir\COM1"), None);
        assert_eq!(simplify_windows_verbatim_str(r"\\?\C:\dir\foo "), None);
        assert_eq!(simplify_windows_verbatim_str(r"\\?\C:\dir\foo."), None);
        assert_eq!(simplify_windows_verbatim_str(r"\\?\C:\dir\..\other"), None);
        assert_eq!(simplify_windows_verbatim_str(r"C:\Users\me"), None);
    }

    #[test]
    fn stored_path_variants_pair_ordinary_and_verbatim_forms() {
        assert_eq!(
            stored_path_variants(r"C:\Users\me\repo"),
            vec![r"C:\Users\me\repo", r"\\?\C:\Users\me\repo"]
        );
        assert_eq!(
            stored_path_variants(r"\\?\C:\Users\me\repo"),
            vec![r"\\?\C:\Users\me\repo", r"C:\Users\me\repo"]
        );
        assert_eq!(
            stored_path_variants(r"\\?\UNC\server\share\repo"),
            vec![r"\\?\UNC\server\share\repo", r"\\server\share\repo"]
        );
        assert_eq!(stored_path_variants(r"\\.\pipe\foo"), vec![r"\\.\pipe\foo"]);
        assert_eq!(
            stored_path_variants("/Users/me/repo"),
            vec!["/Users/me/repo"]
        );
    }

    #[test]
    fn paths_match_and_path_is_within_pair_ordinary_and_verbatim_forms() {
        let short_root = Path::new(r"C:\Users\me\repo");
        let verbatim_root = Path::new(r"\\?\C:\Users\me\repo");
        assert!(paths_match(short_root, verbatim_root));
        assert!(paths_match(verbatim_root, short_root));
        let deep = format!(r"\\?\C:\Users\me\repo\{}", "a".repeat(260));
        assert_eq!(simplify_windows_verbatim_str(&deep), None);
        assert!(
            stored_path_variants(r"C:\Users\me\repo").contains(&r"\\?\C:\Users\me\repo".to_owned())
        );
        assert!(path_is_within(verbatim_root, short_root));
    }

    #[cfg(windows)]
    #[test]
    fn path_is_within_matches_verbatim_stored_path_with_ordinary_folder() {
        let verbatim_project_path = Path::new(r"\\?\C:\Users\me\code\app");
        assert!(path_is_within(
            Path::new(r"C:\Users\me\code\app\nested"),
            verbatim_project_path
        ));
        assert!(path_is_within(
            Path::new(r"\\?\C:\Users\me\code\app\nested"),
            Path::new(r"C:\Users\me\code\app")
        ));
        let deep = format!(r"\\?\C:\Users\me\repo\{}", "a".repeat(260));
        assert!(path_is_within(
            Path::new(&deep),
            Path::new(r"C:\Users\me\repo")
        ));
    }

    #[test]
    fn path_is_within_string_variants_match_across_platforms() {
        let variants = stored_path_variants(r"\\?\C:\Users\me\code\app");
        assert!(variants.iter().any(|v| v == r"C:\Users\me\code\app"));
        // On non-Windows hosts `\` is not a separator, so simulate folder prefixes on Windows
        // semantics using exact component equality (`folder == variant`) as well.
        assert!(path_is_within(
            Path::new(r"C:\Users\me\code\app"),
            Path::new(r"\\?\C:\Users\me\code\app")
        ));
        assert!(path_is_within(
            Path::new(r"\\?\C:\Users\me\code\app"),
            Path::new(r"C:\Users\me\code\app")
        ));
    }

    #[test]
    fn simplify_windows_verbatim_keeps_reserved_and_forbidden_win32_components() {
        assert_eq!(
            simplify_windows_verbatim_str(r"\\?\C:\Users\me\CON .txt"),
            None
        );
        assert_eq!(simplify_windows_verbatim_str(r"\\?\C:\Users\me\CON:"), None);
        assert_eq!(
            simplify_windows_verbatim_str(r"\\?\C:\Users\me\bad*name"),
            None
        );
        assert_eq!(
            simplify_windows_verbatim_str(r"\\?\C:\Users\me\bad?name"),
            None
        );
        assert_eq!(
            simplify_windows_verbatim_str("\\\\?\\C:\\Users\\me\\bad\x01name"),
            None
        );
    }
}
