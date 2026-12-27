//! Reexports the storage contract used by Workspace sync.

pub use ticketd_remote_storage::{
    RemoteCapabilities, RemoteContent, RemoteError, RemoteFile, RemoteFolder, RemoteKey,
    RemoteKind, RemoteRevision, RemoteStorage,
};
pub(crate) use ticketd_remote_storage::{digest, invalid_identifier, valid_identifier};

#[cfg(feature = "fake-remote")]
pub use super::fake_remote::{FakeRemote, RemoteOp};
