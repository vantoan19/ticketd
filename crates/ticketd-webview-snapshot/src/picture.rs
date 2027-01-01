//! A window that is never seen, which draws pages and takes their pictures.
//!
//! The system must count the window as visible, or its pages do not draw (ADR 0080).
//! On macOS it is fully transparent, on the screen, and ignores the mouse. On
//! Windows it stands far off the screen. Neither takes the focus. The pages come
//! from a loopback preview and reach no other address and no part of ticketd.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

#[cfg(windows)]
use tauri::Manager;
use tauri::{AppHandle, Runtime, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

use crate::{Reply, SNAPSHOT_TIMEOUT};

const SCRIPT: &str = include_str!("picture.js");
/// How long a page may take to draw before its picture is refused.
const DRAW_TIMEOUT: Duration = Duration::from_secs(8);
const DRAW_POLL: Duration = Duration::from_millis(20);
/// How long one question to the page may go unanswered before it is asked again: a
/// question put while the document is being replaced may never be answered.
const ANSWER_TIMEOUT: Duration = Duration::from_millis(500);
/// A page that has said nothing for this long hangs its own thread.
const HUNG_AFTER: Duration = Duration::from_secs(3);
const BLANK: &str = "about:blank";
/// A window can drop an address it is sent to while it is still leaving a page, and
/// the next document can keep the old theme. What has not arrived by now is sent again.
const SEND_AGAIN: Duration = Duration::from_secs(2);

/// Where the window may go, and what the page being drawn did about it.
#[derive(Default)]
struct Gate {
    /// The only address prefix the window may go to: the current page's origin.
    origin: String,
    /// The address of the page being drawn.
    page: String,
    /// How often the window was sent to `page`, and how often it went there.
    sent: u32,
    went: u32,
    /// The page tried to go to a website.
    elsewhere: bool,
}

impl Gate {
    /// Whether the window may go there, noting what the page does on its own.
    fn asks(&mut self, url: &Url) -> bool {
        let allowed = may_go(url, &self.origin);
        if url.as_str() == self.page {
            self.went += 1;
        } else if !allowed && matches!(url.scheme(), "http" | "https") {
            self.elsewhere = true;
        }
        allowed
    }

    /// Whether the page reloaded itself or set out for a website.
    fn left(&self) -> bool {
        self.elsewhere || self.went > self.sent
    }
}

/// One picture to take.
pub struct Shot {
    /// The page, on a loopback origin.
    pub url: Url,
    /// The size the page is laid out in, in CSS pixels.
    pub viewport: (u32, u32),
    /// The width of the picture in pixels. Its height follows the viewport.
    pub width: u32,
    pub dark: bool,
    /// A question for the drawn page of a look, in place of what is wrong with it.
    pub read: Option<String>,
}

/// A picture, and what the page said about itself as it was taken.
pub struct Looked {
    pub png: Vec<u8>,
    /// The page's own words about its faults, as JSON. Nothing in it is to be trusted.
    pub report: String,
    /// The picture is one color all over.
    pub one_color: bool,
}

/// Why there is no picture. Nothing is kept in either case.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Missed {
    /// The page did not finish drawing in time, and how far it had got.
    NotDrawn(&'static str),
    /// The page drawn before would not leave the window, so this one was never asked for.
    Occupied,
    /// The preview server did not answer with the page, so what was drawn is something else.
    Refused,
    /// The window made a picture of another size than asked, as a cut one.
    WrongSize,
    Failed(String),
}

impl std::fmt::Display for Missed {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotDrawn(stage) => {
                write!(formatter, "The page did not draw in time ({stage}).")
            }
            Self::Occupied => formatter.write_str("The page drawn before would not leave."),
            Self::Refused => formatter.write_str("The preview did not give the page."),
            Self::WrongSize => formatter.write_str("The picture did not have the size asked for."),
            Self::Failed(reason) => formatter.write_str(reason),
        }
    }
}

/// Where the window may go. WebView2 asks this for the top document only; WKWebView
/// asks for frames too and does not say which, so there a page's own `data:` and
/// `blob:` frames pass, under the policy of the page that made them.
fn may_go(url: &Url, origin: &str) -> bool {
    match url.scheme() {
        "about" => matches!(url.as_str(), BLANK | "about:srcdoc"),
        "data" | "blob" => cfg!(target_os = "macos"),
        _ => !origin.is_empty() && url.as_str().starts_with(origin),
    }
}

/// The unseen window. Dropping it closes it.
pub struct PictureWindow<R: Runtime> {
    window: WebviewWindow<R>,
    gate: Arc<Mutex<Gate>>,
    /// The last page asked for did not draw, so it may still be running.
    unfinished: AtomicBool,
    #[cfg(windows)]
    clean: tokio::sync::OnceCell<()>,
}

impl<R: Runtime> Drop for PictureWindow<R> {
    fn drop(&mut self) {
        // A page that hangs or keeps reloading outlives its window: WebKit keeps its
        // process while a question to it waits for an answer, and gives the next
        // window for that address the same process, which then never answers.
        if self.unfinished.load(Ordering::Relaxed)
            && let Err(error) = platform::end_page_process(&self.window)
        {
            tracing::debug!(%error, "could not end the picture window's page");
        }
        if let Err(error) = self.window.destroy() {
            tracing::debug!(%error, "could not close the picture window");
        }
    }
}

impl<R: Runtime> PictureWindow<R> {
    /// Opens the window. `label` must be one that no capability names.
    pub fn open(app: &AppHandle<R>, label: &str) -> Result<Self, String> {
        let gate = Arc::new(Mutex::new(Gate::default()));
        let asked = Arc::clone(&gate);
        let blank: Url = BLANK.parse().map_err(|_| "No blank page.".to_owned())?;
        let builder = WebviewWindowBuilder::new(app, label, WebviewUrl::External(blank))
            .title("ticketd pictures")
            .decorations(false)
            .focused(false)
            .skip_taskbar(true)
            .incognito(true)
            .initialization_script_for_all_frames(SCRIPT)
            // A Design's page is given no camera, microphone or anything else.
            .on_permission_request(|_, _| tauri::webview::PermissionResponse::Deny)
            .on_navigation(move |url| {
                asked
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .asks(url)
            })
            .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny)
            .on_download(|_, _| false);
        // macOS orders it in itself, transparent first, so it is never seen.
        #[cfg(target_os = "macos")]
        let builder = builder.visible(false);
        #[cfg(windows)]
        let builder = {
            let data = app
                .path()
                .app_cache_dir()
                .map_err(|error| error.to_string())?
                .join("picture-webview");
            builder
                .visible(true)
                .focusable(false)
                .shadow(false)
                .position(-32_000.0, -32_000.0)
                .data_directory(data)
                // Wry's default options, which setting any replaces, and no
                // pausing of pages for a window that is off the screen.
                .additional_browser_args(
                    "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,\
                     CalculateNativeWinOcclusion --autoplay-policy=user-gesture-required",
                )
        };
        let window = builder.build().map_err(|error| error.to_string())?;
        let picture = Self {
            window,
            gate,
            unfinished: AtomicBool::new(false),
            #[cfg(windows)]
            clean: tokio::sync::OnceCell::new(),
        };
        platform::prepare(&picture.window)?;
        Ok(picture)
    }

    /// Loads the page afresh, waits until it has drawn, and returns its PNG.
    pub async fn picture(&self, shot: &Shot) -> Result<Vec<u8>, Missed> {
        self.draw(shot).await?;
        self.snapshot(shot).await
    }

    /// The same, and asks the drawn page what is wrong with it.
    pub async fn look(&self, shot: &Shot) -> Result<Looked, Missed> {
        self.draw(shot).await?;
        // A page that will not say keeps its picture.
        let report = self
            .ask(
                shot.read
                    .as_deref()
                    .unwrap_or("window.__ticketdFaults?.() ?? null"),
                ANSWER_TIMEOUT,
            )
            .await?
            .unwrap_or_default();
        let png = self.snapshot(shot).await?;
        let one_color = one_color(&png);
        Ok(Looked {
            png,
            report,
            one_color,
        })
    }

    fn gate(&self) -> MutexGuard<'_, Gate> {
        self.gate.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn draw(&self, shot: &Shot) -> Result<(), Missed> {
        self.unfinished.store(true, Ordering::Relaxed);
        let drawn = self.load(shot).await;
        match drawn {
            // WebView2 can finish drawing the old page after a navigation was
            // denied. Its pixels no longer represent what the page asked for.
            Ok(()) | Err(Missed::NotDrawn(_)) if self.gate().left() => {
                Err(Missed::NotDrawn("left"))
            }
            Ok(()) => {
                self.unfinished.store(false, Ordering::Relaxed);
                Ok(())
            }
            Err(missed) => Err(missed),
        }
    }

    async fn load(&self, shot: &Shot) -> Result<(), Missed> {
        #[cfg(windows)]
        self.clean
            .get_or_try_init(|| platform::clear_profile(&self.window))
            .await
            .map_err(Missed::Failed)?;
        let started = Instant::now();
        // What the page before still does is not this page's.
        *self.gate() = Gate::default();
        self.leave(shot, started)
            .await
            .map_err(|_| Missed::Occupied)?;
        platform::frame(&self.window, shot).map_err(Missed::Failed)?;
        let origin = shot.url.origin().ascii_serialization();
        *self.gate() = Gate {
            origin: format!("{origin}/"),
            page: shot.url.as_str().to_owned(),
            ..Gate::default()
        };
        self.go(shot.url.as_str())?;
        // A page that sent itself to a `data:` or `blob:` document is not pictured.
        let drawn = format!(
            "location.origin !== '{origin}' ? '' : (window.__ticketdDrawn?.({}) ?? '')",
            shot.dark
        );
        self.wait_for(&drawn, "drawn", (shot.url.as_str(), shot), started)
            .await
    }

    /// Leaves the page drawn before.
    async fn leave(&self, shot: &Shot, started: Instant) -> Result<(), Missed> {
        self.go(BLANK)?;
        self.wait_for(
            "location.href === 'about:blank' ? 'ok' : ''",
            "ok",
            (BLANK, shot),
            started,
        )
        .await
    }

    async fn snapshot(&self, shot: &Shot) -> Result<Vec<u8>, Missed> {
        let (sender, receiver) = tokio::sync::oneshot::channel();
        let reply: Reply = Arc::new(Mutex::new(Some(sender)));
        platform::snapshot(&self.window, shot, reply).map_err(Missed::Failed)?;
        match tokio::time::timeout(SNAPSHOT_TIMEOUT, receiver).await {
            Ok(Ok(result)) => {
                let png = result.map_err(Missed::Failed)?;
                if right_size(&png, shot) {
                    Ok(png)
                } else {
                    Err(Missed::WrongSize)
                }
            }
            Ok(Err(_)) | Err(_) => {
                self.unfinished.store(true, Ordering::Relaxed);
                Err(Missed::NotDrawn("no snapshot"))
            }
        }
    }

    fn go(&self, url: &str) -> Result<(), Missed> {
        {
            let mut gate = self.gate();
            if url == gate.page {
                gate.sent += 1;
            }
        }
        let url = url
            .parse()
            .map_err(|_| Missed::Failed("The page address is invalid.".to_owned()))?;
        self.window
            .navigate(url)
            .map_err(|error| Missed::Failed(error.to_string()))
    }

    /// One question to the page. None when it does not answer within `patience`.
    async fn ask(&self, script: &str, patience: Duration) -> Result<Option<String>, Missed> {
        let (sender, receiver) = tokio::sync::oneshot::channel();
        let sender = Mutex::new(Some(sender));
        self.window
            .eval_with_callback(script, move |answer| {
                if let Some(sender) = sender.lock().unwrap_or_else(PoisonError::into_inner).take() {
                    let _ = sender.send(answer);
                }
            })
            .map_err(|error| Missed::Failed(error.to_string()))?;
        let answer = tokio::time::timeout(patience, receiver)
            .await
            .ok()
            .and_then(Result::ok);
        Ok(answer)
    }

    /// Asks the page until it answers `wanted`, or the time is up. An empty answer
    /// means the window is not at `address` yet, and "theme" that it does not show
    /// the shot's theme.
    async fn wait_for(
        &self,
        script: &str,
        wanted: &str,
        (address, shot): (&str, &Shot),
        started: Instant,
    ) -> Result<(), Missed> {
        let wanted = format!("\"{wanted}\"");
        let mut stage = "no answer";
        let mut sent = Instant::now();
        let mut heard = Instant::now();
        loop {
            // A page that hangs its own thread never answers.
            let left = DRAW_TIMEOUT.saturating_sub(started.elapsed());
            if let Some(answer) = self.ask(script, left.min(ANSWER_TIMEOUT)).await? {
                heard = Instant::now();
                if answer == wanted {
                    return Ok(());
                }
                stage = stage_named(&answer);
                if matches!(stage, "blank" | "theme") && sent.elapsed() >= SEND_AGAIN {
                    tracing::debug!(stage, "the picture window is sent to its page again");
                    if stage == "theme" {
                        platform::frame(&self.window, shot).map_err(Missed::Failed)?;
                    }
                    self.go(address)?;
                    sent = Instant::now();
                }
            }
            if started.elapsed() >= DRAW_TIMEOUT {
                // Also one that answered while it loaded and then stopped answering.
                if heard.elapsed() >= HUNG_AFTER {
                    stage = "no answer";
                }
                return Err(Missed::NotDrawn(stage));
            }
            tokio::time::sleep(DRAW_POLL).await;
        }
    }
}

/// Whether the PNG has the pixels asked for. The engine may round a side by a pixel or
/// two; a window the system cut is short by far more.
fn right_size(png: &[u8], shot: &Shot) -> bool {
    // The width and height of a PNG stand at its start, in the IHDR chunk.
    let side = |at: usize| {
        png.get(at..at + 4)
            .and_then(|bytes| bytes.try_into().ok())
            .map(u32::from_be_bytes)
            .map(u64::from)
    };
    let (Some(width), Some(height)) = (side(16), side(20)) else {
        return false;
    };
    let asked = u64::from(shot.width);
    let (viewport_width, viewport_height) = shot.viewport;
    let viewport_width = u64::from(viewport_width.max(1));
    width.abs_diff(asked) <= 2
        && (height * viewport_width).abs_diff(asked * u64::from(viewport_height))
            <= 2 * viewport_width
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_that_was_cut_is_not_the_size_asked_for() {
        let png = |width: u32, height: u32| {
            let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
            png.extend_from_slice(&width.to_be_bytes());
            png.extend_from_slice(&height.to_be_bytes());
            png
        };
        let Ok(url) = Url::parse("http://127.0.0.1:1/p") else {
            unreachable!("a valid address");
        };
        let shot = Shot {
            url,
            viewport: (390, 844),
            width: 800,
            dark: false,
            read: None,
        };
        // 800 * 844 / 390 is 1731.3, whichever way the engine rounds it.
        for (width, height) in [(800, 1731), (800, 1732), (801, 1731)] {
            assert!(right_size(&png(width, height), &shot), "{width}x{height}");
        }
        for (width, height) in [(800, 1040), (640, 1731), (0, 0)] {
            assert!(!right_size(&png(width, height), &shot), "{width}x{height}");
        }
        assert!(!right_size(b"not a picture", &shot));
    }
}

fn one_color(png: &[u8]) -> bool {
    tauri::image::Image::from_bytes(png).is_ok_and(|picture| {
        let (pixels, _) = picture.rgba().as_chunks::<4>();
        pixels
            .split_first()
            .is_some_and(|(first, rest)| rest.iter().all(|pixel| pixel == first))
    })
}

/// A page's answer as one of the known stages: what a page says is never passed on.
fn stage_named(answer: &str) -> &'static str {
    match answer.trim_matches('"') {
        "loading" => "loading",
        "drawing" => "drawing",
        "theme" => "theme",
        "hidden" => "hidden",
        _ => "blank",
    }
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod platform {
    use std::sync::Arc;

    use block2::RcBlock;
    use objc2::runtime::NSObjectProtocol;
    use objc2::{MainThreadMarker, msg_send, sel};
    use objc2_app_kit::{
        NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua,
        NSFloatingWindowLevel, NSImage, NSWindow, NSWindowCollectionBehavior,
    };
    use objc2_foundation::{NSError, NSNumber};
    use objc2_web_kit::{WKSnapshotConfiguration, WKWebView};
    use tauri::{Runtime, WebviewWindow};

    use super::Shot;
    use crate::{Reply, png_from_image, send};

    /// Ends the process that runs the page, which the window takes with it no other
    /// way when the page hangs. WebKit has no public call for this; where the private
    /// one is gone, the process stays until ticketd quits.
    pub(super) fn end_page_process<R: Runtime>(window: &WebviewWindow<R>) -> Result<(), String> {
        window
            .with_webview(|platform| {
                // SAFETY: `inner()` is this live window's WKWebView, used on the main
                // thread. The selector takes and returns nothing, and is sent only
                // to a view that answers to it.
                unsafe {
                    let view: &WKWebView = &*platform.inner().cast::<WKWebView>();
                    if view.respondsToSelector(sel!(_killWebContentProcessAndResetState)) {
                        let () = msg_send![view, _killWebContentProcessAndResetState];
                    }
                }
            })
            .map_err(|error| error.to_string())
    }

    /// Turns WebRTC off in the engine: removing its constructors from a document does
    /// not reach the window of a frame that a page makes and asks at once. WebKit has
    /// no public call for this; where the private one is gone, the script's removal is
    /// all there is.
    fn close_webrtc(view: &WKWebView) {
        // SAFETY: a live view's preferences, read on the main thread. The selector
        // takes one BOOL, and is sent only to an object that answers to it.
        unsafe {
            let preferences = view.configuration().preferences();
            if preferences.respondsToSelector(sel!(_setPeerConnectionEnabled:)) {
                let () = msg_send![&preferences, _setPeerConnectionEnabled: false];
            } else {
                tracing::warn!("could not turn WebRTC off in the picture window");
            }
        }
    }

    /// Makes the window fully transparent, lets the mouse through, and orders it in
    /// without activating ticketd.
    pub(super) fn prepare<R: Runtime>(window: &WebviewWindow<R>) -> Result<(), String> {
        window
            .with_webview(|platform| {
                // SAFETY: `ns_window()` is this live window's NSWindow, and
                // `with_webview` runs on the main thread, as AppKit requires.
                let window: &NSWindow = unsafe { &*platform.ns_window().cast::<NSWindow>() };
                window.setAlphaValue(0.0);
                window.setOpaque(false);
                window.setHasShadow(false);
                window.setIgnoresMouseEvents(true);
                // Above other windows, so nothing covers it and the system keeps
                // drawing it; on every Space, and not hidden with ticketd.
                window.setLevel(NSFloatingWindowLevel);
                window.setCanHide(false);
                window.setExcludedFromWindowsMenu(true);
                window.setCollectionBehavior(
                    NSWindowCollectionBehavior::CanJoinAllSpaces
                        | NSWindowCollectionBehavior::Stationary
                        | NSWindowCollectionBehavior::IgnoresCycle
                        | NSWindowCollectionBehavior::FullScreenAuxiliary,
                );
                window.orderFrontRegardless();
                // SAFETY: `inner()` is this live window's WKWebView, on the main thread.
                close_webrtc(unsafe { &*platform.inner().cast::<WKWebView>() });
            })
            .map_err(|error| error.to_string())
    }

    /// Sizes the window to the viewport and sets the theme its pages see.
    pub(super) fn frame<R: Runtime>(window: &WebviewWindow<R>, shot: &Shot) -> Result<(), String> {
        window
            .set_size(tauri::LogicalSize::new(shot.viewport.0, shot.viewport.1))
            .map_err(|error| error.to_string())?;
        let dark = shot.dark;
        window
            .with_webview(move |platform| {
                // SAFETY: as in `prepare`; the appearance names are constants.
                let window: &NSWindow = unsafe { &*platform.ns_window().cast::<NSWindow>() };
                let name = unsafe {
                    if dark {
                        NSAppearanceNameDarkAqua
                    } else {
                        NSAppearanceNameAqua
                    }
                };
                window.setAppearance(NSAppearance::appearanceNamed(name).as_deref());
            })
            .map_err(|error| error.to_string())
    }

    pub(super) fn snapshot<R: Runtime>(
        window: &WebviewWindow<R>,
        shot: &Shot,
        reply: Reply,
    ) -> Result<(), String> {
        let width = f64::from(shot.width);
        window
            .with_webview(move |platform| {
                let Some(thread) = MainThreadMarker::new() else {
                    return send(&reply, Err("Not on the main thread.".to_owned()));
                };
                let done = Arc::clone(&reply);
                let block = RcBlock::new(move |image: *mut NSImage, _error: *mut NSError| {
                    // SAFETY: WebKit passes either null or a valid NSImage for the call.
                    let result = match unsafe { image.as_ref() } {
                        Some(image) => png_from_image(image),
                        None => Err("WebKit returned no page snapshot.".to_owned()),
                    };
                    send(&done, result);
                });
                // SAFETY: `inner()` and `ns_window()` are this live window's
                // WKWebView and NSWindow, used on the main thread.
                unsafe {
                    let view: &WKWebView = &*platform.inner().cast::<WKWebView>();
                    let window: &NSWindow = &*platform.ns_window().cast::<NSWindow>();
                    let configuration = WKSnapshotConfiguration::new(thread);
                    // The width is in points, and a picture has the screen's pixels.
                    let points = width / window.backingScaleFactor();
                    configuration.setSnapshotWidth(Some(&NSNumber::new_f64(points)));
                    view.takeSnapshotWithConfiguration_completionHandler(
                        Some(&configuration),
                        &block,
                    );
                }
            })
            .map_err(|error| error.to_string())
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod platform {
    use tauri::{Runtime, WebviewWindow};
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_8, ICoreWebView2_13, ICoreWebView2Profile2,
    };
    use webview2_com::{
        CallDevToolsProtocolMethodCompletedHandler, ClearBrowsingDataCompletedHandler,
    };
    use windows::core::{HSTRING, Interface};

    use super::Shot;
    use crate::{Reply, send};

    /// Closing a WebView2 ends a renderer that does not answer.
    pub(super) fn end_page_process<R: Runtime>(_window: &WebviewWindow<R>) -> Result<(), String> {
        Ok(())
    }

    /// Windows share an InPrivate profile while any one of them is open. Tauri's
    /// clear_all_browsing_data returns when the clear starts. The first navigation
    /// must wait for WebView2 to finish, even while a second window stays open.
    pub(super) async fn clear_profile<R: Runtime>(window: &WebviewWindow<R>) -> Result<(), String> {
        let (sender, receiver) = tokio::sync::oneshot::channel();
        window
            .with_webview(move |platform| {
                let done = ClearBrowsingDataCompletedHandler::create(Box::new(
                    move |result: windows::core::Result<()>| {
                        let _ = sender.send(result.map_err(|error| error.to_string()));
                        Ok(())
                    },
                ));
                // SAFETY: the controller and its profile are used on their UI
                // thread. Only the completion result crosses back to the caller.
                let started = (|| -> windows::core::Result<()> {
                    unsafe {
                        platform
                            .controller()
                            .CoreWebView2()?
                            .cast::<ICoreWebView2_13>()?
                            .Profile()?
                            .cast::<ICoreWebView2Profile2>()?
                            .ClearBrowsingDataAll(&done)
                    }
                })();
                if let Err(error) = started {
                    tracing::warn!(%error, "could not clear the picture window's profile");
                }
            })
            .map_err(|error| error.to_string())?;
        tokio::time::timeout(super::DRAW_TIMEOUT, receiver)
            .await
            .map_err(|_| "Clearing the picture window timed out.".to_owned())?
            .map_err(|_| "The picture window could not be cleared.".to_owned())?
    }

    /// Mutes the view and stops the engine from showing its own dialogs.
    pub(super) fn prepare<R: Runtime>(window: &WebviewWindow<R>) -> Result<(), String> {
        window
            .with_webview(|platform| {
                let quiet = (|| -> windows::core::Result<()> {
                    // SAFETY: `with_webview` runs on the WebView2 UI thread that
                    // owns the controller.
                    unsafe {
                        let core = platform.controller().CoreWebView2()?;
                        core.Settings()?.SetAreDefaultScriptDialogsEnabled(false)?;
                        core.cast::<ICoreWebView2_8>()?.SetIsMuted(true)
                    }
                })();
                if let Err(error) = quiet {
                    tracing::warn!(%error, "could not quiet the picture window");
                }
            })
            .map_err(|error| error.to_string())
    }

    /// CapturePreview returns the view's pixels, so the view is as large as the
    /// picture, zoomed so that the page is still laid out in its viewport.
    pub(super) fn frame<R: Runtime>(window: &WebviewWindow<R>, shot: &Shot) -> Result<(), String> {
        let (viewport_width, viewport_height) = shot.viewport;
        let height =
            u64::from(shot.width) * u64::from(viewport_height) / u64::from(viewport_width.max(1));
        window
            .set_size(tauri::PhysicalSize::new(
                shot.width,
                u32::try_from(height).unwrap_or(u32::MAX),
            ))
            .map_err(|error| error.to_string())?;
        let scale = window.scale_factor().map_err(|error| error.to_string())?;
        window
            .set_zoom(f64::from(shot.width) / (f64::from(viewport_width.max(1)) * scale))
            .map_err(|error| error.to_string())?;
        // The profile's preferred color scheme never reached the pages of this private
        // window, so the engine is told to emulate it.
        let scheme = if shot.dark { "dark" } else { "light" };
        let media =
            format!(r#"{{"features":[{{"name":"prefers-color-scheme","value":"{scheme}"}}]}}"#);
        window
            .with_webview(move |platform| {
                let done = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(
                    |result: windows::core::Result<()>, _| {
                        if let Err(error) = result {
                            tracing::warn!(%error, "could not set the picture window's theme");
                        }
                        Ok(())
                    },
                ));
                // SAFETY: as in `prepare`; both strings outlive the call, which
                // copies them.
                let themed = unsafe {
                    platform.controller().CoreWebView2().and_then(|core| {
                        core.CallDevToolsProtocolMethod(
                            &HSTRING::from("Emulation.setEmulatedMedia"),
                            &HSTRING::from(media),
                            &done,
                        )
                    })
                };
                if let Err(error) = themed {
                    tracing::warn!(%error, "could not set the picture window's theme");
                }
            })
            .map_err(|error| error.to_string())
    }

    pub(super) fn snapshot<R: Runtime>(
        window: &WebviewWindow<R>,
        _shot: &Shot,
        reply: Reply,
    ) -> Result<(), String> {
        let failed = std::sync::Arc::clone(&reply);
        crate::request(window.as_ref(), reply)
            .inspect_err(|error| send(&failed, Err(error.clone())))
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod platform {
    use tauri::{Runtime, WebviewWindow};

    use super::Shot;
    use crate::Reply;

    const UNAVAILABLE: &str = "Pictures of Designs aren't available on this platform.";

    pub(super) fn prepare<R: Runtime>(_window: &WebviewWindow<R>) -> Result<(), String> {
        Err(UNAVAILABLE.to_owned())
    }

    pub(super) fn end_page_process<R: Runtime>(_window: &WebviewWindow<R>) -> Result<(), String> {
        Ok(())
    }

    pub(super) fn frame<R: Runtime>(
        _window: &WebviewWindow<R>,
        _shot: &Shot,
    ) -> Result<(), String> {
        Err(UNAVAILABLE.to_owned())
    }

    pub(super) fn snapshot<R: Runtime>(
        _window: &WebviewWindow<R>,
        _shot: &Shot,
        _reply: Reply,
    ) -> Result<(), String> {
        Err(UNAVAILABLE.to_owned())
    }
}
