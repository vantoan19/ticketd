//! Agent Plugins folder inspection and the shared folder approval store.
mod folder;
mod paths;
mod server;
pub(crate) mod store;
pub use folder::{Folder, FolderError, ServerEntry, Tickets, Tool, Transport, read};

#[cfg(test)]
mod tests;
