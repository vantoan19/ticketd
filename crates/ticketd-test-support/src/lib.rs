//! Shared fixtures for test targets.

#[cfg(feature = "chat")]
pub mod chat;
#[cfg(feature = "source")]
extern crate ticketd_core;
#[cfg(feature = "source")]
pub mod fake_source;
#[cfg(feature = "workspace")]
pub mod workspace;
