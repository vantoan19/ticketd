//! Stands in for the desktop program when a test starts Chromium.

fn main() {
    ticketd_browser_use::launch_if_asked();
    std::process::exit(2);
}
