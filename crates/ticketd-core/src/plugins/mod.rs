//! Agent Plugins inspection and the shared approval store.
mod read_fault;
pub use read_fault::ReadFault;

mod approved_files;
pub mod bundle;
mod check;
mod folder;
mod logo;
mod paths;
mod program_launch;
mod program_wire;
pub(crate) mod programs;
mod registry;
mod removal;
mod review;
mod server;
pub(crate) mod store;
pub use crate::source::plugin_tickets::check_ticket_reads;
pub use check::{CHECK_PART, CheckFinding, CheckReport, CheckState, CheckTarget};
pub use folder::{
    Folder, FolderError, ProgramPreview, ServerEntry, Tickets, Tool, Transport, read,
};
pub use logo::{Logo, LogoFiles, PluginLogos};
pub use programs::{
    Answer, Fault, Given, Program, ProgramRetirement, ProgramTrial, Purpose, StartError,
};
pub use registry::{ApprovalLease, ApprovedPlugin, PluginRegistry, PreparedPlugin};
pub use removal::PluginRemoval;
pub use review::PluginReview;
use server::ServerDescriptor;
pub use server::{ProgramDescriptor, RemoteDescriptor, SignInField};

#[cfg(test)]
mod tests;
