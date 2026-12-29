//! Static inspection of Agent Plugins folders.
mod folder;
mod paths;
mod server;
pub use folder::{Folder, FolderError, ServerEntry, Tickets, Tool, Transport, read};

#[cfg(test)]
mod tests;
