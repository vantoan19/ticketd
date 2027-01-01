use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

fn link(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const REPARSE_POINT: u32 = 0x400;
        meta.file_attributes() & REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    {
        meta.is_symlink()
    }
}

pub(super) fn inside(root: &Path, relative: &Path) -> io::Result<PathBuf> {
    let path = root.join(relative);
    #[cfg(windows)]
    {
        let mut current = root.to_path_buf();
        for part in relative.components() {
            current.push(part);
            if link(&current.symlink_metadata()?) {
                return Err(io::Error::other("Windows links are unsupported"));
            }
        }
    }
    let resolved = path.canonicalize()?;
    if !resolved.starts_with(root) {
        return Err(io::Error::other("link leads outside the plugin folder"));
    }
    Ok(resolved)
}

pub(super) fn document(root: &Path, file: &str) -> io::Result<Vec<u8>> {
    let path = inside(root, Path::new(file))?;
    if !path.metadata()?.is_file() {
        return Err(io::Error::other("use a regular file"));
    }
    const LIMIT: u64 = 1024 * 1024;
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT {
        return Err(io::Error::other("reduce the file to 1 MiB or less"));
    }
    Ok(bytes)
}

pub(super) fn omissions(root: &Path) -> io::Result<Vec<String>> {
    let mut warnings = Vec::new();
    let mut pending = vec![PathBuf::new()];
    while let Some(parent) = pending.pop() {
        for entry in fs::read_dir(root.join(&parent))? {
            let entry = entry?;
            let relative = parent.join(entry.file_name());
            let ignored = unused(root, &relative, &mut warnings);
            let meta = entry.metadata()?;
            if link(&meta) {
                if let Err(reason) = inside(root, &relative) {
                    warnings.push(format!("Skipped link {relative:?}. {reason}."));
                }
            } else if meta.is_dir() && !ignored {
                pending.push(relative);
            }
        }
    }
    warnings.sort();
    Ok(warnings)
}

/// Skills and hooks belong to other hosts. Name each skill, so a person can
/// tell what this plugin offers elsewhere.
fn unused(root: &Path, relative: &Path, warnings: &mut Vec<String>) -> bool {
    let skills = relative == Path::new("skills");
    if !skills && relative != Path::new("hooks.json") {
        return false;
    }
    let named = warnings.len();
    if skills
        && let Ok(folder) = inside(root, relative)
        && let Ok(entries) = fs::read_dir(folder)
    {
        warnings.extend(
            entries
                .flatten()
                .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
                .map(|entry| {
                    let name = entry.file_name();
                    format!("Skipped skill {name:?}. ticketd does not use it.")
                }),
        );
    }
    if warnings.len() == named {
        warnings.push(format!("Skipped {relative:?}. ticketd does not use it."));
    }
    true
}

pub(super) fn relative(path: &str) -> bool {
    !path.starts_with('/')
        && !path.contains(['\\', ':', '\0'])
        && !path.split('/').any(|part| part == "..")
}

pub(super) fn command(root: &Path, command: &str) -> bool {
    if let Some(path) = command.strip_prefix("./") {
        relative(path) && inside(root, Path::new(path)).is_ok_and(|p| p.is_file())
    } else {
        relative(command)
            && !command.contains('/')
            && !command.contains("${")
            && !matches!(command, "." | "..")
    }
}

pub(super) fn cwd(root: &Path, dir: &str) -> bool {
    if dir == "${PLUGIN_DATA}" || dir == "${PLUGIN_ROOT}" {
        return true;
    }
    if let Some(path) = dir.strip_prefix("${PLUGIN_DATA}/") {
        return relative(path);
    }
    dir.strip_prefix("./")
        .or_else(|| dir.strip_prefix("${PLUGIN_ROOT}/"))
        .is_some_and(|path| {
            relative(path) && inside(root, Path::new(path)).is_ok_and(|p| p.is_dir())
        })
}

pub(super) fn ignored_addition(path: &Path) -> bool {
    path == Path::new("skills")
        || path == Path::new("hooks.json")
        || path.file_name().is_some_and(|name| {
            name.as_encoded_bytes().starts_with(b".")
                || name == "node_modules"
                || name == "__pycache__"
        })
}

pub(super) const MAX_ENTRIES: usize = 20_000;
pub(super) const MAX_BYTES: u64 = 500_000_000;

pub(super) fn skip_install_entry(root: &Path, path: &Path, warnings: &mut Vec<String>) -> bool {
    unused(root, path, warnings) || path == Path::new(".git")
}

pub(super) fn copy_plugin(
    root: &Path,
    destination: &Path,
    warnings: &mut Vec<String>,
) -> io::Result<()> {
    #[derive(Default)]
    struct Budget {
        entries: usize,
        bytes: u64,
    }

    fn copy(
        root: &Path,
        source: &Path,
        destination: &Path,
        relative: &Path,
        parents: &mut Vec<PathBuf>,
        warnings: &mut Vec<String>,
        budget: &mut Budget,
    ) -> io::Result<()> {
        let metadata = source.symlink_metadata()?;
        if link(&metadata) {
            let target = match inside(root, relative) {
                Ok(target) if !parents.contains(&target) => target,
                Ok(_) => {
                    warnings.push(format!(
                        "Skipped link {relative:?}. It leads to a parent folder."
                    ));
                    return Ok(());
                }
                Err(error) => {
                    warnings.push(format!("Skipped link {relative:?}. {error}."));
                    return Ok(());
                }
            };
            return copy(
                root,
                &target,
                destination,
                relative,
                parents,
                warnings,
                budget,
            );
        }
        budget.entries += 1;
        if metadata.is_file() {
            budget.bytes = budget.bytes.saturating_add(metadata.len());
        }
        if budget.entries > MAX_ENTRIES || budget.bytes > MAX_BYTES {
            return Err(io::Error::other(
                "The plugin folder exceeds 20,000 entries or 500 MB.",
            ));
        }
        if metadata.is_dir() {
            fs::create_dir(destination)?;
            parents.push(source.to_owned());
            for entry in fs::read_dir(source)? {
                let entry = entry?;
                let child = relative.join(entry.file_name());
                if skip_install_entry(root, &child, warnings) {
                    continue;
                }
                copy(
                    root,
                    &entry.path(),
                    &destination.join(entry.file_name()),
                    &child,
                    parents,
                    warnings,
                    budget,
                )?;
            }
            parents.pop();
        } else if metadata.is_file() {
            fs::copy(source, destination)?;
        } else {
            warnings.push(format!(
                "Skipped {relative:?}. Use regular files and folders."
            ));
        }
        Ok(())
    }
    copy(
        root,
        root,
        destination,
        Path::new(""),
        &mut Vec::new(),
        warnings,
        &mut Budget::default(),
    )?;
    warnings.sort();
    Ok(())
}
