//! The shared loopback channel can ask for a review. Only the main window
//! receives the review token and can answer through the desktop bridge.
use std::{path::PathBuf, sync::Arc};

use tauri::{Emitter, Manager};
use ticketd_core::{
    source::{ExtensionRegistry, PendingExtensions},
    terminal_ipc::{EXTENSION_REVIEW_TIME, ExtensionIpcRequest, ExtensionIpcResponse},
};
use tokio::io::{AsyncRead, AsyncReadExt};

use crate::terminal::registry::OpenWorkspaceFn;

#[derive(Clone)]
pub(crate) struct ExtensionDialogs {
    pub(crate) sources: Arc<ExtensionRegistry>,
    pub(crate) pending: Arc<PendingExtensions>,
    pub(crate) open_plugin: Arc<dyn Fn(PathBuf) -> Result<(), String> + Send + Sync>,
    pub(crate) notify: Arc<dyn Fn(bool) -> bool + Send + Sync>,
}

impl ExtensionDialogs {
    pub(crate) fn new(app: &tauri::AppHandle) -> Self {
        let app = app.clone();
        let plugin_app = app.clone();
        Self {
            sources: app.state::<Arc<ExtensionRegistry>>().inner().clone(),
            pending: app.state::<Arc<PendingExtensions>>().inner().clone(),
            open_plugin: Arc::new(move |folder| {
                crate::plugin_folder_commands::open_request(&plugin_app, folder)
            }),
            notify: Arc::new(move |show| {
                if show {
                    crate::tray::show_main_window(&app);
                }
                app.emit_to("main", "source-extension-request", ()).is_ok()
            }),
        }
    }

    pub(crate) async fn request(
        &self,
        request: ExtensionIpcRequest,
        open: OpenWorkspaceFn,
        mut client: impl AsyncRead + Unpin,
    ) -> ExtensionIpcResponse {
        if !request.folder.is_absolute() {
            return Err("Choose an absolute folder path.".into());
        }
        let sources = self.sources.clone();
        let pending = self.pending.clone();
        let (token, result) = tokio::task::spawn_blocking(move || {
            let saved = open()
                .and_then(|workspace| workspace.saved_sources_with_revisions())
                .map_err(|_| "Could not check the saved connections.".to_owned())?;
            pending
                .request(&sources, &request.folder, request.action, &saved)
                .map_err(|error| error.to_string())
        })
        .await
        .map_err(|_| "Could not prepare the ticket source request.")??;
        let answer = if (self.notify)(true) {
            tokio::select! {
                outcome = result => return outcome.unwrap_or_else(|_| Err("The ticket source request ended.".into())),
                _ = tokio::time::sleep(EXTENSION_REVIEW_TIME) => Err("The request timed out. Check Ticket sources in ticketd.".into()),
                _ = client.read_u8() => Err("The requesting command disconnected.".into()),
            }
        } else {
            Err("Could not open the ticket source request in ticketd.".into())
        };
        let pending = self.pending.clone();
        let _ = tokio::task::spawn_blocking(move || pending.cancel(&token)).await;
        (self.notify)(false);
        answer
    }
}
