//! Agent Plugins folder inspection and the shared folder approval store.
mod folder;
mod paths;
mod registry;
mod server;
pub(crate) mod store;
pub use folder::{Folder, FolderError, ServerEntry, Tickets, Tool, Transport, read};
pub use registry::{ApprovedPlugin, PluginRegistry, PreparedPlugin};
use server::ServerDescriptor;
pub use server::{ProgramDescriptor, RemoteDescriptor, SignInField};

#[cfg(test)]
mod tests;
