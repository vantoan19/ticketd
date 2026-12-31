//! Browsers that agents drive and people watch.
//!
//! Everything about an agent's browser lives here: starting it, the one line to it, what may reach the
//! network, and ending it. The crate knows neither the window nor the Chat.

mod browser;
mod contract;
mod driver;
mod folder;
mod gate;
mod holding;
mod job;
mod jobs;
mod launcher;
mod line;
mod lock;
mod outline;
mod page;
mod programs;
mod proxy;
mod secrets;
mod site;

pub use jobs::{
    Allowed, AllowedSite, Answer, Asker, BrowserJobs, BrowserView, Control, Ended, Holder, Input,
    MouseAction, MouseButton, PageQuestion, Picture, Pictures, Refused, Setup, Stage, Which, Who,
};
pub use launcher::launch_if_asked;
pub use lock::computer_is_locked;
