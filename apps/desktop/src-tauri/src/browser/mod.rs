//! Embedded Browser host, security policies, and isolation boundaries.

pub mod external_apps;
pub mod manager;
pub mod policy;
pub mod site_decisions;

#[cfg(test)]
mod tests;

pub(crate) use manager::BrowserManager;

pub(crate) fn on_window_event(app: &tauri::AppHandle, label: &str, event: &tauri::WindowEvent) {
    use tauri::Manager;
    if let Some(browser) = app.try_state::<BrowserManager>() {
        browser.on_window_event(app, label, event);
    }
}

pub(crate) fn shutdown(app: &tauri::AppHandle) {
    use tauri::Manager;
    if let Some(browser) = app.try_state::<BrowserManager>() {
        browser.shutdown(app);
    }
}
