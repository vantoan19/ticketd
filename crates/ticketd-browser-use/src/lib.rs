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
mod install;
mod job;
mod jobs;
mod launcher;
mod line;
mod lock;
mod outline;
mod page;
mod picture;
mod programs;
mod proxy;
mod secrets;
mod site;

pub use install::{Install, InstallState, Source, download_size};
pub use jobs::{
    Allowed, AllowedSite, Answer, Asker, BrowserJobs, BrowserView, Control, Ended, Holder, Input,
    May, MouseAction, MouseButton, PageQuestion, Picture, Pictures, Refused, Setup, Stage, Verdict,
    Which, Who,
};
pub use launcher::launch_if_asked;
pub use lock::computer_is_locked;

/// The browser that this release drives.
pub const BROWSER_VERSION: &str = programs::Programs::BROWSER_VERSION;

/// The origin of `address` if it is a site that an agent's browser can ever reach.
pub fn site_origin(address: &str) -> Option<String> {
    site::Site::parse(address)
        .ok()
        .map(|site| site.origin().to_owned())
}
