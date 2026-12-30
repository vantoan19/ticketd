//! A plugin bundle is the contents of an Agent Plugins folder at the root of a ZIP.
use std::{
    collections::{BTreeMap, btree_map::Entry},
    fs::{self, File},
    io::{self, BufReader, Read},
    path::Path,
};

use tempfile::NamedTempFile;
use zip::{
    CompressionMethod, ZipReadOptions, ZipWriter,
    read::{ArchiveOffset, Config},
    unstable::read::ZipIterable,
    write::SimpleFileOptions,
};

use super::{Folder, FolderError, folder, paths, store::package_entry};
use FolderError::Bundle;

// Allow for ZIP headers, names and incompressible data on top of the folder budget.
const MAX_ARCHIVE_BYTES: u64 = paths::MAX_BYTES + 50_000_000;
const LIMIT: &str = "The plugin exceeds 20,000 entries or 500 MB unpacked.";

pub fn is_bundle(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            ext.eq_ignore_ascii_case("ticketd-plugin") || ext.eq_ignore_ascii_case("zip")
        })
}

/// An author may already have the plugin installed on this device.
pub fn inspect_folder(path: &Path) -> Result<Folder, FolderError> {
    folder::inspect(path, |_| Ok(false))
}

fn zip_error(error: zip::result::ZipError) -> FolderError {
    Bundle(format!("Cannot process the plugin ZIP. {error}"))
}

#[derive(PartialEq)]
enum Kind {
    Parent,
    Directory,
    File(u64),
}

#[derive(Default)]
struct Tree {
    entries: BTreeMap<String, (String, Kind)>,
    bytes: u64,
}

impl Tree {
    fn add(&mut self, name: &str, kind: Kind) -> Result<(), FolderError> {
        if name.len() > 1024
            || name.contains('\\')
            || name.split('/').count() > 64
            || !name
                .split('/')
                .all(crate::projects::is_safe_win32_component)
        {
            return Err(Bundle(format!("Unsafe or oversized plugin path {name:?}.")));
        }
        if let Kind::File(size) = kind {
            self.bytes = self.bytes.saturating_add(size);
            if self.bytes > paths::MAX_BYTES {
                return Err(Bundle(LIMIT.into()));
            }
        }
        // ZIPs may omit directory entries or list them after their children.
        // Count implied parents too and reject alternate spellings on all hosts.
        for (end, _) in name.match_indices('/') {
            self.record(&name[..end], Kind::Parent)?;
        }
        self.record(name, kind)
    }

    fn record(&mut self, name: &str, kind: Kind) -> Result<(), FolderError> {
        let key = icu_normalizer::DecomposingNormalizer::new_nfd()
            .normalize(name)
            .to_lowercase();
        match self.entries.entry(key) {
            Entry::Vacant(slot) => {
                slot.insert((name.to_owned(), kind));
            }
            Entry::Occupied(mut slot) => {
                let (old, existing) = slot.get_mut();
                if old != name
                    || matches!(kind, Kind::File(_))
                    || matches!(existing, Kind::File(_))
                    || (kind == Kind::Directory && *existing == Kind::Directory)
                {
                    return Err(Bundle(format!("Conflicting plugin path {name:?}.")));
                }
                if kind == Kind::Directory {
                    *existing = kind;
                }
            }
        }
        // The folder copier also counts the root directory.
        if self.entries.len() >= paths::MAX_ENTRIES {
            return Err(Bundle(LIMIT.into()));
        }
        Ok(())
    }
}

fn inventory(folder: &Path) -> Result<Tree, FolderError> {
    package_entry(&folder.symlink_metadata()?)?;
    let mut tree = Tree::default();
    let mut pending = vec![String::new()];
    while let Some(parent) = pending.pop() {
        for child in fs::read_dir(folder.join(&parent))? {
            let child = child?;
            let basename = child
                .file_name()
                .into_string()
                .map_err(|_| Bundle("Use UTF-8 names for plugin files.".into()))?;
            let lower = basename.to_ascii_lowercase();
            if matches!(lower.as_str(), ".git" | ".env" | ".ds_store")
                || lower.starts_with(".env.")
                || lower.ends_with(".ticketd-plugin")
                || (parent.is_empty() && matches!(basename.as_str(), "skills" | "hooks.json"))
            {
                continue;
            }
            let name = if parent.is_empty() {
                basename
            } else {
                format!("{parent}/{basename}")
            };
            let meta = child.metadata()?;
            package_entry(&meta).map_err(|e| Bundle(format!("Cannot pack {name:?}. {e}")))?;
            if meta.is_dir() {
                tree.add(&name, Kind::Directory)?;
                pending.push(name);
            } else {
                tree.add(&name, Kind::File(meta.len()))?;
            }
        }
    }
    Ok(tree)
}

/// Stream exactly the budgeted bytes, including a read past the declared end
/// to force CRC validation and catch a growing source or excess ZIP output.
fn copy_exact(
    source: impl Read,
    target: &mut impl io::Write,
    size: u64,
) -> Result<(), FolderError> {
    let copied = io::copy(&mut source.take(size + 1), target)
        .map_err(|e| Bundle(format!("Cannot copy plugin data. {e}")))?;
    if copied != size {
        return Err(Bundle(
            "A plugin file changed or has an incorrect size.".into(),
        ));
    }
    Ok(())
}

/// Write a new bundle and return the report for its contents. Inventory before
/// creating our temporary file so packing inside the folder excludes the output.
pub fn pack(folder: &Path, output: &Path) -> Result<Folder, FolderError> {
    if !is_bundle(output) {
        return Err(Bundle(
            "Choose a .ticketd-plugin or .zip output file.".into(),
        ));
    }
    if output.try_exists()? {
        return Err(Bundle(format!(
            "Choose a new output path. {output:?} already exists."
        )));
    }
    let tree = inventory(folder)?;
    let mut temp = NamedTempFile::new_in(output.parent().unwrap_or(Path::new(".")))?;
    let mut zip = ZipWriter::new(temp.as_file_mut());
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (name, kind) in tree.entries.into_values() {
        if let Kind::File(size) = kind {
            let path = folder.join(&name);
            package_entry(&path.symlink_metadata()?)?;
            let source = File::open(path)?;
            #[cfg(unix)]
            let options = {
                use std::os::unix::fs::PermissionsExt;
                options.unix_permissions(source.metadata()?.permissions().mode() & 0o777)
            };
            zip.start_file(name, options).map_err(zip_error)?;
            copy_exact(source, &mut zip, size)?;
        } else {
            zip.add_directory(name, options).map_err(zip_error)?;
        }
    }
    zip.finish().map_err(zip_error)?.sync_all()?;
    // An excluded file or directory can invalidate a server's command or cwd.
    // Check the exact payload before publishing it, just as a recipient would.
    let report = folder::inspect_bundle(temp.path())?;
    temp.persist_noclobber(output)
        .map_err(|e| Bundle(format!("Cannot create {output:?}. {}", e.error)))?;
    Ok(report)
}

/// Extract only into an existing, empty, private scratch directory. The caller
/// discards it on failure and reviews the extracted folder before installation.
pub fn unpack(file: &Path, destination: &Path) -> Result<(), FolderError> {
    let metadata = file.symlink_metadata()?;
    package_entry(&metadata)?;
    if !metadata.is_file() || metadata.len() > MAX_ARCHIVE_BYTES {
        return Err(Bundle(
            "Choose a regular plugin ZIP file of at most 550 MB.".into(),
        ));
    }
    package_entry(&destination.symlink_metadata()?)?;
    if fs::read_dir(destination)?.next().is_some() {
        return Err(Bundle(
            "The plugin extraction directory must be empty.".into(),
        ));
    }
    let config = Config {
        archive_offset: ArchiveOffset::Known(0),
    };
    // Unlike ZipArchive, ZipIterable preserves duplicate names for validation.
    let mut zip = ZipIterable::try_new(BufReader::new(File::open(file)?), config)
        .map_err(zip_error)?
        .enforce_header_consistency(true);
    if zip.len() >= paths::MAX_ENTRIES {
        return Err(Bundle(LIMIT.into()));
    }
    let mut tree = Tree::default();
    let mut compressed = 0u64;
    let files = zip.files().map_err(zip_error)?;
    while let Some(entry) = files.next() {
        let entry = entry.map_err(zip_error)?;
        compressed = compressed.saturating_add(entry.compressed_size());
        if compressed > metadata.len() {
            return Err(Bundle("Invalid compressed plugin size.".into()));
        }
        let dir = entry.is_dir();
        let mode = entry.unix_mode().unwrap_or_default();
        let file_type = mode & 0o170000;
        let expected_type = if dir { 0o040000 } else { 0o100000 };
        if entry.is_symlink()
            || (file_type != 0 && file_type != expected_type)
            || (dir && entry.size() != 0)
        {
            return Err(Bundle(
                "Use only regular files and directories in the plugin ZIP.".into(),
            ));
        }
        let name = entry.name().map_err(zip_error)?;
        let name = if dir {
            name.strip_suffix('/').unwrap_or(&name)
        } else {
            &name
        };
        let size = entry.size();
        tree.add(
            name,
            if dir {
                Kind::Directory
            } else {
                Kind::File(size)
            },
        )?;
        let path = destination.join(name);
        let source = entry
            .with_reader(files.reader_mut(), ZipReadOptions::default())
            .map_err(zip_error)?;
        if dir {
            copy_exact(source, &mut io::sink(), 0)?;
            fs::create_dir_all(path)?;
        } else {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut target = File::create_new(path)?;
            copy_exact(source, &mut target, size)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                target.set_permissions(fs::Permissions::from_mode(0o600 | (mode & 0o111)))?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn round_trip_preserves_relative_programs_and_empty_directories() {
        let source = tempfile::tempdir().unwrap();
        let root = source.path();
        fs::create_dir(root.join("bin")).unwrap();
        fs::create_dir(root.join("work")).unwrap();
        let manifest = r#"{"$schema":"https://agent-plugins.org/schemas/1.1.0/plugin.schema.json","name":"example"}"#;
        fs::write(root.join("plugin.json"), manifest).unwrap();
        fs::write(
            root.join("mcp.json"),
            r#"{"$schema":"https://agent-plugins.org/schemas/1.1.0/mcp.schema.json",
            "mcpServers":{"example":{"type":"stdio","command":"./bin/run","cwd":"./work"}}}"#,
        )
        .unwrap();
        fs::write(root.join("bin/run"), b"program").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(root.join("bin/run"), fs::Permissions::from_mode(0o755)).unwrap();
        }
        fs::write(root.join(".env"), b"secret").unwrap();
        fs::create_dir(root.join(".git")).unwrap();
        fs::write(root.join(".git/config"), b"secret").unwrap();
        let file = root.join("plugin.ticketd-plugin");
        pack(root, &file).unwrap();
        let dest = tempfile::tempdir().unwrap();
        unpack(&file, dest.path()).unwrap();
        assert_eq!(
            fs::read(dest.path().join("plugin.json")).unwrap(),
            manifest.as_bytes()
        );
        let program = dest.path().join("bin/run");
        assert_eq!(fs::read(&program).unwrap(), b"program");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_ne!(program.metadata().unwrap().permissions().mode() & 0o100, 0);
        }
        assert!(dest.path().join("work").is_dir());
        assert_eq!(fs::read_dir(dest.path()).unwrap().count(), 4);
    }

    #[test]
    fn checking_a_manual_zip_and_adding_it_both_omit_unsupported_files() {
        let root = tempfile::tempdir().unwrap();
        let registry = crate::source::ExtensionRegistry::new(root.path().join("extensions"));
        for omitted in ["skills/run", "hooks.json", ".git/run"] {
            let file = root.path().join("manual.zip");
            let mut zip = ZipWriter::new(File::create(&file).unwrap());
            let options = SimpleFileOptions::default();
            zip.start_file("plugin.json", options).unwrap();
            zip.write_all(br#"{"$schema":"https://agent-plugins.org/schemas/1.1.0/plugin.schema.json","name":"example"}"#).unwrap();
            zip.start_file("mcp.json", options).unwrap();
            serde_json::to_writer(
                &mut zip,
                &serde_json::json!({
                    "$schema": "https://agent-plugins.org/schemas/1.1.0/mcp.schema.json",
                    "mcpServers": {"example": {"type": "stdio", "command": format!("./{omitted}")}}
                }),
            )
            .unwrap();
            zip.start_file(omitted, options).unwrap();
            zip.write_all(b"program").unwrap();
            zip.finish().unwrap();
            assert!(
                matches!(
                    folder::read(&file, &registry),
                    Err(FolderError::NothingToUse(_))
                ),
                "{omitted}"
            );
            assert!(
                matches!(
                    registry.plugins().prepare_import(&file),
                    Err(FolderError::NothingToUse(_))
                ),
                "{omitted}"
            );
        }
    }

    #[test]
    fn unsafe_names_links_and_conflicting_entries_are_rejected() {
        for names in [
            vec!["../outside"],
            vec!["./inside"],
            vec!["/absolute"],
            vec!["C:/Windows"],
            vec!["a\\b"],
            vec!["a//b"],
            vec!["dir/CON.txt"],
            vec!["a./b"],
            vec!["a", "A"],
            vec!["bin/a", "BIN/b"],
            vec!["café", "cafe\u{301}"],
            vec!["a", "a/b"],
            vec!["a/b", "a"],
            vec!["link"],
        ] {
            let root = tempfile::tempdir().unwrap();
            let file = root.path().join("plugin.zip");
            let dest = root.path().join("extracted");
            fs::create_dir(&dest).unwrap();
            let mut zip = ZipWriter::new(File::create(&file).unwrap());
            let options = SimpleFileOptions::default();
            for name in &names {
                if *name == "link" {
                    zip.add_symlink(name, "../outside", options).unwrap();
                } else {
                    zip.start_file(name, options).unwrap();
                    zip.write_all(b"data").unwrap();
                }
            }
            zip.finish().unwrap();
            assert!(unpack(&file, &dest).is_err(), "{names:?}");
            assert!(!root.path().join("outside").exists());
        }
    }

    #[test]
    fn rejects_a_damaged_file_even_when_its_size_matches() {
        let root = tempfile::tempdir().unwrap();
        let dest = tempfile::tempdir().unwrap();
        let mut zip = ZipWriter::new(io::Cursor::new(Vec::new()));
        let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        zip.start_file("bin/run", stored).unwrap();
        zip.write_all(b"original").unwrap();
        let mut bytes = zip.finish().unwrap().into_inner();
        let payload = bytes.windows(8).position(|b| b == b"original").unwrap();
        bytes[payload] ^= 1;
        let file = root.path().join("damaged.zip");
        fs::write(&file, bytes).unwrap();
        assert!(unpack(&file, dest.path()).is_err());
    }

    #[test]
    fn refuses_oversized_files_without_publishing_partial_bundles() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("plugin.zip");
        File::create(root.path().join("large"))
            .unwrap()
            .set_len(paths::MAX_BYTES + 1)
            .unwrap();
        assert!(matches!(
            pack(root.path(), &file),
            Err(FolderError::Bundle(_))
        ));
        assert!(!file.exists());
    }

    #[cfg(unix)]
    #[test]
    fn pack_refuses_links_even_when_they_resolve_inside_the_folder() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("target"), b"data").unwrap();
        std::os::unix::fs::symlink("target", root.path().join("link")).unwrap();
        let file = root.path().join("plugin.zip");
        assert!(matches!(
            pack(root.path(), &file),
            Err(FolderError::Bundle(_))
        ));
        assert!(!file.exists());
    }
}
