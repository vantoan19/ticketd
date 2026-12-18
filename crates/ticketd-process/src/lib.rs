//! Shared stdio and ownership of subprocess trees. Protocols choose their own
//! EOF handling, shutdown deadlines, and framing policy.

mod framing;
mod owned;

pub use framing::{Frame, FrameBuffer, Overflow};
pub use owned::OwnedChild;
