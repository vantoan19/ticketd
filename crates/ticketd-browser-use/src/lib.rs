//! Browsers that agents drive and people watch.
//!
//! Everything about an agent's browser lives here: starting it, the one line to it, what may reach the
//! network, and ending it. The crate knows neither the window nor the Chat.

mod holding;
mod launcher;
mod outline;

pub use launcher::launch_if_asked;
