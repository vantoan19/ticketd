//! Agent Plugins folder inspection and the shared folder approval store.
mod approved_files;
mod folder;
mod paths;
mod program_launch;
mod program_wire;
pub(crate) mod programs;
mod registry;
mod removal;
mod review;
mod server;
pub(crate) mod store;
pub use folder::{
    Folder, FolderError, ProgramPreview, ServerEntry, Tickets, Tool, Transport, read,
};
pub use programs::{Answer, Fault, Given, Program, ProgramTrial, Purpose, StartError};
pub use registry::{ApprovedPlugin, PluginRegistry, PreparedPlugin};
pub use removal::PluginRemoval;
pub use review::PluginReview;
use server::ServerDescriptor;
pub use server::{ProgramDescriptor, RemoteDescriptor, SignInField};

#[cfg(test)]
mod tests;
