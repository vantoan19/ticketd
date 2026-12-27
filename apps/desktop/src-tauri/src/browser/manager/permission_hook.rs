//! Connects the vendored wry's permission deferral hook to the Browser manager.
//!
//! wry keeps a platform permission request open when a tab's handler returns
//! `Default` and a hook is set (see `vendor/README.md`). The hook runs on the same
//! thread, right after the handler, so it finds the tab the handler noted.

use tauri::{AppHandle, Manager};

use super::super::site_decisions::BrowserSitePermission;
use super::BrowserManager;
use super::requests::{PermissionAnswer, take_permission_context};

fn site_permission(kind: wry::PermissionKind) -> Option<BrowserSitePermission> {
    match kind {
        wry::PermissionKind::Camera => Some(BrowserSitePermission::Camera),
        wry::PermissionKind::Microphone => Some(BrowserSitePermission::Microphone),
        wry::PermissionKind::Geolocation => Some(BrowserSitePermission::Location),
        wry::PermissionKind::ClipboardRead => Some(BrowserSitePermission::ClipboardRead),
        _ => None,
    }
}

pub(super) fn install(app: &AppHandle) {
    let app = app.clone();
    wry::set_permission_deferral_hook(Some(Box::new(
        move |kinds, requesting_origin, responder| {
            let answer: PermissionAnswer = Box::new(move |allow| {
                if allow {
                    responder.allow();
                } else {
                    responder.deny();
                }
            });
            let Some(context) = take_permission_context() else {
                return answer(false);
            };
            let permissions: Option<Vec<BrowserSitePermission>> =
                kinds.into_iter().map(site_permission).collect();
            let Some(permissions) = permissions else {
                return answer(false);
            };
            app.state::<BrowserManager>().handle_permission_request(
                &app,
                context,
                requesting_origin,
                permissions,
                answer,
            );
        },
    )));
}
