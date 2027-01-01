//! Shared stdio and ownership of subprocess trees. Protocols choose their own
//! EOF handling, shutdown deadlines, and framing policy.

mod framing;
mod group;
mod owned;
mod pty;
pub mod terminal;

pub use framing::{Frame, FrameBuffer, Overflow};
pub use group::{GroupChild, OwnedGroup};
pub use owned::OwnedChild;
pub use pty::{OwnedPty, PtyCommand, PtySize, PtySpawnOptions};
