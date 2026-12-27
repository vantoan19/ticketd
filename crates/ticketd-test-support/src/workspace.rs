use std::path::PathBuf;

pub mod worktree_git;

/// Gives a test its own Workspace location. The directory owns cleanup of the
/// database and its sibling files. The caller decides how to open or seed it.
pub fn temp_workspace() -> std::io::Result<(tempfile::TempDir, PathBuf)> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("workspace.sqlite3");
    Ok((directory, path))
}
