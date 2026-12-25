//! Built-in Chat plug-ins. Listing a plug-in or reading a Step starts no process.
use std::path::PathBuf;
use std::sync::Arc;

use ticketd_core::ChatFilePatch;
use ticketd_core::harnesses::{ANTIGRAVITY, CLAUDE_CODE, CODEX, HarnessDescriptor};

use crate::codex::steps::read_codex_steps;
use crate::{CodexAdapter, HarnessAdapter, Problem, StepReader, read_claude_steps};

#[derive(Clone, Default)]
pub struct HostResources {
    /// The application directory where its bundled sidecars are installed.
    pub executable_directory: Option<PathBuf>,
    /// Shared CLI discovery and non-sensitive cache handle.
    pub locator: Option<Arc<crate::cli::Locator>>,
}

pub struct Registration {
    pub descriptor: &'static HarnessDescriptor,
    pub make_adapter: fn(&HostResources) -> Result<Arc<dyn HarnessAdapter>, Problem>,
    pub read_steps: StepReader,
    pub read_patches: Option<fn(&str) -> Vec<ChatFilePatch>>,
    /// The oldest version Chats can run on, when the program has one ticketd knows.
    pub minimum_version: Option<(u64, u64, u64)>,
}

pub static REGISTRATIONS: &[Registration] = &[
    Registration {
        descriptor: &CLAUDE_CODE,
        make_adapter: crate::claude::make_adapter,
        read_steps: read_claude_steps,
        read_patches: Some(crate::claude::read_patches),
        minimum_version: None,
    },
    Registration {
        descriptor: &CODEX,
        make_adapter: make_codex,
        read_steps: read_codex_steps,
        read_patches: Some(crate::codex::steps::read_patches),
        minimum_version: Some(crate::codex::MINIMUM_VERSION),
    },
    Registration {
        descriptor: &ANTIGRAVITY,
        make_adapter: crate::antigravity::make_adapter,
        read_steps: crate::antigravity::read_steps,
        // Antigravity stores the paths and counts, without the edit contents.
        read_patches: None,
        minimum_version: Some(crate::antigravity::MINIMUM_VERSION),
    },
];

fn make_codex(resources: &HostResources) -> Result<Arc<dyn HarnessAdapter>, Problem> {
    let locator = resources
        .locator
        .clone()
        .unwrap_or_else(crate::cli::Locator::shared);
    Ok(Arc::new(CodexAdapter::new().with_locator(locator)))
}

pub fn registration(key: &str) -> Option<&'static Registration> {
    REGISTRATIONS
        .iter()
        .find(|entry| entry.descriptor.key.as_str() == key)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use ticketd_core::harnesses::HARNESS_DESCRIPTORS;

    #[test]
    fn the_core_catalog_and_host_registry_have_the_same_unique_keys() {
        let registered: HashSet<_> = REGISTRATIONS
            .iter()
            .map(|entry| entry.descriptor.key.as_str())
            .collect();
        let catalog: HashSet<_> = HARNESS_DESCRIPTORS
            .iter()
            .map(|descriptor| descriptor.key.as_str())
            .collect();
        assert_eq!(registered.len(), REGISTRATIONS.len());
        assert_eq!(catalog.len(), HARNESS_DESCRIPTORS.len());
        assert_eq!(registered, catalog);
        for descriptor in HARNESS_DESCRIPTORS {
            let entry = registration(descriptor.key.as_str()).expect("registered harness");
            assert!(std::ptr::eq(*descriptor, entry.descriptor));
        }
    }

    #[test]
    fn programs_with_a_known_minimum_version_say_it() {
        let minimum = |key: &str| registration(key).and_then(|entry| entry.minimum_version);
        assert_eq!(minimum("antigravity"), Some((1, 5, 2)));
        assert!(minimum("codex").is_some());
    }
}
