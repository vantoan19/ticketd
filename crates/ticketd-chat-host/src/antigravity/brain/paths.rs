//! Safe local `brain/` path resolution and validation for Antigravity Chats.
//!
//! Only read-only access to `<root>/<conversationId>/.system_generated/{logs/transcript.jsonl,
//! subagents/<childId>.json, swarm/members.json}` is ever permitted. Credentials, tokens, and
//! other Antigravity state outside those paths are never accessed.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use crate::install::LaunchEnvironment;

const SYSTEM_DIR: &str = ".system_generated";
const LOGS_DIR: &str = "logs";
const TRANSCRIPT_FILE: &str = "transcript.jsonl";
const SUBAGENTS_DIR: &str = "subagents";
const SWARM_DIR: &str = "swarm";
const SWARM_MEMBERS_FILE: &str = "members.json";
const MAX_CONVERSATION_ID_LEN: usize = 128;

/// Maximum bytes read from a single `subagents/<childId>.json` metadata file.
pub(crate) const MAX_SUBAGENT_META_BYTES: usize = 256 * 1024;
/// Maximum bytes read from `swarm/members.json`.
pub(crate) const MAX_SWARM_MEMBERS_BYTES: usize = 1024 * 1024;

/// Validates an Antigravity conversation ID (`^[A-Za-z0-9][A-Za-z0-9-]{0,127}$`).
///
/// Rejects path traversal segments, separators, leading hyphens, empty values, and overly long IDs.
pub(crate) fn is_valid_conversation_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    let Some((&first, rest)) = bytes.split_first() else {
        return false;
    };
    if bytes.len() > MAX_CONVERSATION_ID_LEN || !first.is_ascii_alphanumeric() {
        return false;
    }
    rest.iter()
        .all(|&byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

/// Resolves the default Antigravity `brain/` directory (`GEMINI_HOME` or `$HOME/.gemini`).
pub(crate) fn default_brain_root() -> Option<PathBuf> {
    let gemini_dir = std::env::var_os("GEMINI_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            LaunchEnvironment::current()
                .home
                .map(|home| home.join(".gemini"))
        })?;
    Some(gemini_dir.join("antigravity-cli").join("brain"))
}

fn system_generated_dir(root: &Path, conversation_id: &str) -> Option<PathBuf> {
    if !is_valid_conversation_id(conversation_id) {
        return None;
    }
    Some(root.join(conversation_id).join(SYSTEM_DIR))
}

/// Returns `<root>/<id>/.system_generated/logs/transcript.jsonl` when `id` is valid.
pub(crate) fn transcript_path(root: &Path, conversation_id: &str) -> Option<PathBuf> {
    Some(
        system_generated_dir(root, conversation_id)?
            .join(LOGS_DIR)
            .join(TRANSCRIPT_FILE),
    )
}

/// Returns `<root>/<id>/.system_generated/subagents` when `id` is valid.
pub(crate) fn subagents_dir(root: &Path, conversation_id: &str) -> Option<PathBuf> {
    Some(system_generated_dir(root, conversation_id)?.join(SUBAGENTS_DIR))
}

/// Returns `<root>/<parentId>/.system_generated/subagents/<childId>.json` when both IDs are valid.
pub(crate) fn subagent_meta_path(root: &Path, parent_id: &str, child_id: &str) -> Option<PathBuf> {
    if !is_valid_conversation_id(child_id) {
        return None;
    }
    Some(subagents_dir(root, parent_id)?.join(format!("{child_id}.json")))
}

/// Returns `<root>/<rootId>/.system_generated/swarm/members.json` when `root_id` is valid.
pub(crate) fn swarm_members_path(root: &Path, root_id: &str) -> Option<PathBuf> {
    Some(
        system_generated_dir(root, root_id)?
            .join(SWARM_DIR)
            .join(SWARM_MEMBERS_FILE),
    )
}

fn stays_within_root(canonical_root: &Path, path: &Path) -> bool {
    let Ok(canonical_target) = fs::canonicalize(path) else {
        return false;
    };
    canonical_target.starts_with(canonical_root)
}

/// Checks that `path` exists as a non-symlink regular file confined inside `root`.
pub(crate) fn is_safe_regular_file(root: &Path, path: &Path) -> bool {
    let Ok(canonical_root) = fs::canonicalize(root) else {
        return false;
    };
    let Ok(meta) = fs::symlink_metadata(path) else {
        return false;
    };
    if meta.file_type().is_symlink() || !meta.is_file() {
        return false;
    }
    stays_within_root(&canonical_root, path)
}

/// Lists valid child conversation IDs from `<root>/<parentId>/.system_generated/subagents/*.json`.
pub(crate) fn list_subagent_ids(root: &Path, parent_id: &str) -> Vec<String> {
    let Some(dir) = subagents_dir(root, parent_id) else {
        return Vec::new();
    };
    let Ok(canonical_root) = fs::canonicalize(root) else {
        return Vec::new();
    };
    let Ok(dir_meta) = fs::symlink_metadata(&dir) else {
        return Vec::new();
    };
    if dir_meta.file_type().is_symlink()
        || !dir_meta.is_dir()
        || !stays_within_root(&canonical_root, &dir)
    {
        return Vec::new();
    }
    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut ids = Vec::new();
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() || !file_type.is_file() {
            continue;
        }
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str() else {
            continue;
        };
        let Some(stem) = name.strip_suffix(".json") else {
            continue;
        };
        if is_valid_conversation_id(stem) && stays_within_root(&canonical_root, &entry.path()) {
            ids.push(stem.to_owned());
        }
    }
    ids.sort();
    ids
}

/// Reads a bounded UTF-8 file after verifying it is a non-symlink file inside `root`.
///
/// Returns `None` if the file is missing, unsafe, invalid UTF-8, or exceeds `max_bytes`.
pub(crate) fn read_bounded_file(root: &Path, path: &Path, max_bytes: usize) -> Option<String> {
    if !is_safe_regular_file(root, path) {
        return None;
    }
    let file = File::open(path).ok()?;
    let limit = u64::try_from(max_bytes).ok()?.saturating_add(1);
    let mut buf = Vec::new();
    let mut reader = file.take(limit);
    if io::Read::read_to_end(&mut reader, &mut buf).is_err() || buf.len() > max_bytes {
        return None;
    }
    String::from_utf8(buf).ok()
}
