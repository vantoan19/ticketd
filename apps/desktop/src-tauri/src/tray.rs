//! Unified system tray controller for ticketd.
//!
//! Owns the always-on menu bar / system tray icon, native right-click menu,
//! live Chats/Automations tooltip & status row, and main-window hide/show
//! coordination. Replaces the Chats-only temporary tray previously built in
//! `chat_commands.rs` while preserving every Chat/Automation safety guarantee.

use std::sync::Mutex;

use serde::Serialize;
use tauri::menu::{Menu, MenuBuilder, MenuItemBuilder, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, Wry};

use crate::chats::{CloseAction, Overview, tray_tooltip};
use crate::quick_capture_prefs::QuickCaptureSettings;

pub const TRAY_ID: &str = "ticketd-tray";

/// Emitted when the tray asks to open or toggle Quick Capture (consumed by Slice 3).
pub const QUICK_CAPTURE_EVENT: &str = "ticketd://quick-capture-requested";
/// Emitted to `"main"` when the tray navigates to Inbox, Chats, or Settings.
pub const OPEN_DESTINATION_EVENT: &str = "ticketd://open-destination";

const MENU_QUICK_CAPTURE: &str = "tray-quick-capture";
const MENU_NEW_TICKET: &str = "tray-new-ticket";
const MENU_NEW_DOCUMENT: &str = "tray-new-document";
#[cfg(target_os = "macos")]
const MENU_CAPTURE_SCREENSHOT: &str = "tray-capture-screenshot";
const MENU_CHAT_STATUS: &str = "tray-chat-status";
const MENU_INBOX_STATUS: &str = "tray-inbox-status";
const MENU_OPEN: &str = "tray-open";
const MENU_SETTINGS: &str = "tray-settings";
const MENU_QUIT: &str = "tray-quit";

#[cfg(target_os = "macos")]
const MACOS_TRAY_TEMPLATE_PNG: &[u8] = include_bytes!("../icons/tray-template.png");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseDecision {
    HideToTray,
    Quit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum QuickCaptureIntent {
    Toggle,
    NewTicket,
    NewDocument,
    #[cfg(target_os = "macos")]
    CaptureScreenshot,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
enum OpenDestination {
    Chats,
    Inbox,
    Settings { section: &'static str },
}

#[derive(Clone, PartialEq, Eq)]
struct RenderedTray {
    prefs: QuickCaptureSettings,
    overview: Overview,
    main_hidden: bool,
}

#[derive(Default)]
struct TraySnapshot {
    overview: Overview,
    main_hidden: bool,
    chat_keeps_running: bool,
    last_rendered: Option<RenderedTray>,
}

pub struct TrayState {
    snapshot: Mutex<TraySnapshot>,
}

/// Decides whether closing the main window hides ticketd to the tray or quits.
///
/// An explicit confirmed Quit always exits. Active Chats or Automations keep
/// ticketd running in the tray even when the user turned off the Quick Capture
/// tray preference, so background work is never silently killed.
pub fn close_decision(
    prefs: &QuickCaptureSettings,
    chat_close: CloseAction,
    quit_confirmed: bool,
) -> CloseDecision {
    if quit_confirmed {
        return CloseDecision::Quit;
    }
    if chat_close == CloseAction::KeepRunning {
        return CloseDecision::HideToTray;
    }
    if prefs.tray_enabled && prefs.keep_in_tray_on_close {
        return CloseDecision::HideToTray;
    }
    CloseDecision::Quit
}

/// Whether the system tray icon should currently exist.
pub fn should_show_tray(
    prefs: &QuickCaptureSettings,
    main_hidden: bool,
    chat_keeps_running: bool,
) -> bool {
    prefs.tray_enabled || (main_hidden && chat_keeps_running)
}

/// Tooltip shown when hovering the tray icon.
pub fn tooltip_text(overview: &Overview, main_hidden: bool) -> String {
    if overview.tray_attention.unwrap_or(overview.needs_you) > 0
        || overview.working > 0
        || main_hidden
    {
        tray_tooltip(overview)
    } else {
        "ticketd".to_owned()
    }
}

/// Optional live Chat status row shown inside the native right-click tray menu.
pub fn chat_status_label(overview: &Overview) -> Option<String> {
    match overview.tray_attention {
        Some(1) => return Some("1 item needs you · Open Inbox".to_owned()),
        Some(count) if count > 1 => return Some(format!("{count} items need you · Open Inbox")),
        _ => {}
    }
    match (
        overview.tray_attention.unwrap_or(overview.needs_you),
        overview.working,
    ) {
        (1, _) => Some("1 Chat needs you · Open Chats".to_owned()),
        (n, _) if n > 1 => Some(format!("{n} Chats need you · Open Chats")),
        (0, 1) => Some("1 Chat working · Open Chats".to_owned()),
        (0, n) if n > 1 => Some(format!("{n} Chats working · Open Chats")),
        _ => None,
    }
}

/// Normalizes a configured global shortcut string for a native tray menu accelerator.
fn menu_accelerator(shortcut: Option<&str>) -> Option<&str> {
    shortcut.map(str::trim).filter(|value| !value.is_empty())
}

fn build_menu(
    app: &AppHandle,
    prefs: &QuickCaptureSettings,
    overview: &Overview,
) -> tauri::Result<Menu<Wry>> {
    let quick_capture = match menu_accelerator(prefs.shortcut.as_deref()) {
        Some(accel) => MenuItemBuilder::with_id(MENU_QUICK_CAPTURE, "Quick Capture")
            .accelerator(accel)
            .build(app)
            .or_else(|_| {
                MenuItemBuilder::with_id(MENU_QUICK_CAPTURE, "Quick Capture").build(app)
            })?,
        None => MenuItemBuilder::with_id(MENU_QUICK_CAPTURE, "Quick Capture").build(app)?,
    };
    let new_ticket = MenuItemBuilder::with_id(MENU_NEW_TICKET, "New Ticket…").build(app)?;
    let new_document = MenuItemBuilder::with_id(MENU_NEW_DOCUMENT, "New Document…").build(app)?;
    #[cfg(target_os = "macos")]
    let capture_screenshot =
        MenuItemBuilder::with_id(MENU_CAPTURE_SCREENSHOT, "Capture Screenshot…").build(app)?;

    let sep_capture = PredefinedMenuItem::separator(app)?;
    let status_id = if overview.tray_attention.is_some_and(|count| count > 0) {
        MENU_INBOX_STATUS
    } else {
        MENU_CHAT_STATUS
    };
    let chat_status = chat_status_label(overview)
        .map(|label| MenuItemBuilder::with_id(status_id, label).build(app))
        .transpose()?;
    let open = MenuItemBuilder::with_id(MENU_OPEN, "Open ticketd").build(app)?;
    let settings = MenuItemBuilder::with_id(MENU_SETTINGS, "Settings…")
        .accelerator("CmdOrCtrl+,")
        .build(app)?;
    let sep_quit = PredefinedMenuItem::separator(app)?;
    let quit = MenuItemBuilder::with_id(MENU_QUIT, "Quit ticketd")
        .accelerator("CmdOrCtrl+Q")
        .build(app)?;

    let mut builder = MenuBuilder::new(app)
        .item(&quick_capture)
        .item(&new_ticket)
        .item(&new_document);
    #[cfg(target_os = "macos")]
    {
        builder = builder.item(&capture_screenshot);
    }
    builder = builder.item(&sep_capture);
    if let Some(status_item) = &chat_status {
        builder = builder.item(status_item);
    }
    builder
        .item(&open)
        .item(&settings)
        .item(&sep_quit)
        .item(&quit)
        .build()
}

fn handle_quick_capture(app: &AppHandle, intent: QuickCaptureIntent) {
    let _ = app.emit(QUICK_CAPTURE_EVENT, intent);
    crate::quick_capture::handle_intent(app, intent);
}

fn handle_menu_event(app: &AppHandle, id: &str) {
    match id {
        MENU_QUICK_CAPTURE => handle_quick_capture(app, QuickCaptureIntent::Toggle),
        MENU_NEW_TICKET => handle_quick_capture(app, QuickCaptureIntent::NewTicket),
        MENU_NEW_DOCUMENT => handle_quick_capture(app, QuickCaptureIntent::NewDocument),
        #[cfg(target_os = "macos")]
        MENU_CAPTURE_SCREENSHOT => {
            handle_quick_capture(app, QuickCaptureIntent::CaptureScreenshot);
        }
        MENU_CHAT_STATUS => {
            show_main_window(app);
            let _ = app.emit_to("main", OPEN_DESTINATION_EVENT, OpenDestination::Chats);
        }
        MENU_INBOX_STATUS => {
            show_main_window(app);
            let _ = app.emit_to("main", OPEN_DESTINATION_EVENT, OpenDestination::Inbox);
        }
        MENU_OPEN => show_main_window(app),
        MENU_SETTINGS => {
            show_main_window(app);
            let _ = app.emit_to(
                "main",
                OPEN_DESTINATION_EVENT,
                OpenDestination::Settings {
                    section: "quick-capture",
                },
            );
        }
        MENU_QUIT => request_quit(app),
        _ => {}
    }
}

/// Brings the main window back while keeping the always-on tray icon in place.
pub fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
    set_main_hidden(app, false, false);
}

/// Quit from the tray: brings the main window back so the existing quit confirmations
/// (running Chats, pending uploads) remain visible and guarded.
pub fn request_quit(app: &AppHandle) {
    show_main_window(app);
    app.exit(0);
}

/// Initializes the unified tray state and builds the tray icon if enabled.
pub fn start(app: &AppHandle) {
    app.manage(TrayState {
        snapshot: Mutex::new(TraySnapshot::default()),
    });
    sync(app);
}

/// Updates the tray tooltip and menu after a Chat overview change.
pub fn update_chat_overview(app: &AppHandle, overview: &Overview) {
    if let Some(state) = app.try_state::<TrayState>()
        && let Ok(mut snapshot) = state.snapshot.lock()
    {
        snapshot.overview = overview.clone();
    }
    sync(app);
}

/// Updates whether the main window is currently hidden to the tray.
pub fn set_main_hidden(app: &AppHandle, hidden: bool, chat_keeps_running: bool) {
    if let Some(state) = app.try_state::<TrayState>()
        && let Ok(mut snapshot) = state.snapshot.lock()
    {
        snapshot.main_hidden = hidden;
        if hidden {
            snapshot.chat_keeps_running = chat_keeps_running;
        } else {
            snapshot.chat_keeps_running = false;
        }
    }
    sync(app);
}

/// Updates the tray overview and marks the main window hidden in a single sync pass.
pub fn hide_main_with_overview(app: &AppHandle, overview: &Overview, chat_keeps_running: bool) {
    if let Some(state) = app.try_state::<TrayState>()
        && let Ok(mut snapshot) = state.snapshot.lock()
    {
        snapshot.overview = overview.clone();
        snapshot.main_hidden = true;
        snapshot.chat_keeps_running = chat_keeps_running;
    }
    sync(app);
}

/// Re-applies tray visibility, menu labels, and tooltip after preferences change.
pub fn apply_preferences(app: &AppHandle) {
    sync(app);
}

/// Brings the system tray icon up to date, on the main thread: async commands and tasks
/// call this too, and macOS quits an app that changes its menu bar item anywhere else.
/// Called on the main thread, it runs at once.
pub fn sync(app: &AppHandle) {
    let handle = app.clone();
    if let Err(error) = app.run_on_main_thread(move || render(&handle)) {
        tracing::warn!(%error, "could not update the system tray icon");
    }
}

/// Idempotently creates, updates, or removes the system tray icon to match current state.
fn render(app: &AppHandle) {
    let prefs = crate::quick_capture_prefs::current(app);
    let (overview, main_hidden, chat_keeps_running, last_rendered) = app
        .try_state::<TrayState>()
        .and_then(|state| {
            state.snapshot.lock().ok().map(|snap| {
                (
                    snap.overview.clone(),
                    snap.main_hidden,
                    snap.chat_keeps_running,
                    snap.last_rendered.clone(),
                )
            })
        })
        .unwrap_or_default();

    if !should_show_tray(&prefs, main_hidden, chat_keeps_running) {
        let _ = app.remove_tray_by_id(TRAY_ID);
        if let Some(state) = app.try_state::<TrayState>()
            && let Ok(mut snap) = state.snapshot.lock()
        {
            snap.last_rendered = None;
        }
        return;
    }

    let desired = RenderedTray {
        prefs: prefs.clone(),
        overview: overview.clone(),
        main_hidden,
    };
    let existing = app.tray_by_id(TRAY_ID);
    if existing.is_some() && last_rendered.as_ref() == Some(&desired) {
        return;
    }

    let tooltip = tooltip_text(&overview, main_hidden);
    let menu = match build_menu(app, &prefs, &overview) {
        Ok(menu) => menu,
        Err(error) => {
            tracing::warn!(%error, "could not build system tray menu");
            return;
        }
    };

    if let Some(existing) = existing {
        let _ = existing.set_tooltip(Some(tooltip));
        let _ = existing.set_menu(Some(menu));
        if let Some(state) = app.try_state::<TrayState>()
            && let Ok(mut snap) = state.snapshot.lock()
        {
            snap.last_rendered = Some(desired);
        }
        return;
    }

    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip(tooltip)
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| handle_menu_event(app, event.id().as_ref()))
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                handle_quick_capture(tray.app_handle(), QuickCaptureIntent::Toggle);
            }
        });

    #[cfg(target_os = "macos")]
    {
        match tauri::image::Image::from_bytes(MACOS_TRAY_TEMPLATE_PNG) {
            Ok(icon) => {
                builder = builder.icon(icon).icon_as_template(true);
            }
            Err(error) => {
                tracing::warn!(%error, "could not load macOS template tray icon; using app icon");
                if let Some(icon) = app.default_window_icon() {
                    builder = builder.icon(icon.clone());
                }
            }
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        if let Some(icon) = app.default_window_icon() {
            builder = builder.icon(icon.clone());
        }
    }

    match builder.build(app) {
        Ok(_) => {
            if let Some(state) = app.try_state::<TrayState>()
                && let Ok(mut snap) = state.snapshot.lock()
            {
                snap.last_rendered = Some(desired);
            }
        }
        Err(error) => {
            tracing::warn!(%error, "could not build system tray icon");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prefs(tray_enabled: bool, keep_in_tray_on_close: bool) -> QuickCaptureSettings {
        QuickCaptureSettings {
            tray_enabled,
            keep_in_tray_on_close,
            shortcut: Some("Alt+Shift+T".to_owned()),
        }
    }

    #[test]
    fn close_decision_matrix_respects_preferences_chats_and_confirmed_quit() {
        // Default: tray on + keep in tray on close -> hides even without Chats.
        assert_eq!(
            close_decision(&prefs(true, true), CloseAction::Exit, false),
            CloseDecision::HideToTray
        );
        // Confirmed Quit always exits, even with tray and Chats active.
        assert_eq!(
            close_decision(&prefs(true, true), CloseAction::KeepRunning, true),
            CloseDecision::Quit
        );
        // User turned off keep-in-tray-on-close, no active Chats -> quits.
        assert_eq!(
            close_decision(&prefs(true, false), CloseAction::Exit, false),
            CloseDecision::Quit
        );
        // User turned off tray completely, no active Chats -> quits.
        assert_eq!(
            close_decision(&prefs(false, true), CloseAction::Exit, false),
            CloseDecision::Quit
        );
        // Safety rule: active Chats/Automations ALWAYS hide to tray even if user turned
        // off tray and keep-in-tray-on-close.
        assert_eq!(
            close_decision(&prefs(false, false), CloseAction::KeepRunning, false),
            CloseDecision::HideToTray
        );
        assert_eq!(
            close_decision(&prefs(true, false), CloseAction::KeepRunning, false),
            CloseDecision::HideToTray
        );
    }

    #[test]
    fn tray_visibility_stays_on_when_enabled_or_when_hidden_for_chats() {
        assert!(should_show_tray(&prefs(true, true), false, false));
        assert!(should_show_tray(&prefs(true, false), false, false));
        assert!(!should_show_tray(&prefs(false, false), false, false));
        // Even with tray disabled in prefs, hiding the main window for active Chats shows the tray.
        assert!(should_show_tray(&prefs(false, false), true, true));
        assert!(!should_show_tray(&prefs(false, false), true, false));
    }

    #[test]
    fn tooltip_reflects_idle_hidden_and_active_chats() {
        let idle = Overview::default();
        assert_eq!(tooltip_text(&idle, false), "ticketd");
        assert_eq!(
            tooltip_text(&idle, true),
            "ticketd is running in the background"
        );
        let working = Overview {
            working: 2,
            ..Overview::default()
        };
        assert_eq!(
            tooltip_text(&working, false),
            "ticketd: Chats are still working"
        );
        let needs_you = Overview {
            needs_you: 1,
            working: 1,
            ..Overview::default()
        };
        assert_eq!(tooltip_text(&needs_you, false), "ticketd: 1 Chat needs you");
    }

    #[test]
    fn chat_status_menu_label_prioritizes_needs_you_before_working() {
        assert_eq!(chat_status_label(&Overview::default()), None);
        assert_eq!(
            chat_status_label(&Overview {
                working: 1,
                ..Overview::default()
            })
            .as_deref(),
            Some("1 Chat working · Open Chats")
        );
        assert_eq!(
            chat_status_label(&Overview {
                working: 3,
                ..Overview::default()
            })
            .as_deref(),
            Some("3 Chats working · Open Chats")
        );
        assert_eq!(
            chat_status_label(&Overview {
                needs_you: 1,
                working: 2,
                ..Overview::default()
            })
            .as_deref(),
            Some("1 Chat needs you · Open Chats")
        );
        assert_eq!(
            chat_status_label(&Overview {
                needs_you: 2,
                ..Overview::default()
            })
            .as_deref(),
            Some("2 Chats need you · Open Chats")
        );
    }

    #[test]
    fn menu_accelerator_trims_and_ignores_blank_shortcuts() {
        assert_eq!(menu_accelerator(Some(" Alt+Shift+T ")), Some("Alt+Shift+T"));
        assert_eq!(menu_accelerator(Some("   ")), None);
        assert_eq!(menu_accelerator(None), None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_template_icon_decodes_cleanly() {
        let image = tauri::image::Image::from_bytes(MACOS_TRAY_TEMPLATE_PNG).unwrap();
        assert_eq!(image.width(), 44);
        assert_eq!(image.height(), 44);
    }
}
