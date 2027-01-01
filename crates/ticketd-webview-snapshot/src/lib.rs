//! Takes a picture of a Browser tab's page from the web engine itself.
//!
//! The crate also owns the unseen window that pictures a Design's screens
//! (`picture`, ADR 0080).
//!
//! The picture stands in for the live page while a menu or dialog covers it. Asking
//! the engine (WKWebView on macOS, WebView2 on Windows) needs no Screen Recording
//! permission and never includes other apps' windows, unlike capturing the screen.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use tauri::{Runtime, Webview};

mod picture;

pub use picture::{Looked, Missed, PictureWindow, Shot};

/// How long to wait for the engine before showing a neutral backdrop instead.
const SNAPSHOT_TIMEOUT: Duration = Duration::from_secs(3);

type Reply = Arc<Mutex<Option<tokio::sync::oneshot::Sender<Result<Vec<u8>, String>>>>>;

#[cfg(any(target_os = "macos", windows))]
fn send(reply: &Reply, result: Result<Vec<u8>, String>) {
    if let Some(sender) = reply
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take()
    {
        let _ = sender.send(result);
    }
}

/// PNG bytes of what the tab's page shows now.
pub async fn page_png<R: Runtime>(webview: &Webview<R>) -> Result<Vec<u8>, String> {
    let (sender, receiver) = tokio::sync::oneshot::channel();
    let reply: Reply = Arc::new(Mutex::new(Some(sender)));
    request(webview, Arc::clone(&reply))?;
    match tokio::time::timeout(SNAPSHOT_TIMEOUT, receiver).await {
        Ok(Ok(result)) => result,
        Ok(Err(_)) => Err("The page snapshot was dropped.".to_owned()),
        Err(_) => Err("The page snapshot took too long.".to_owned()),
    }
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
fn request<R: Runtime>(webview: &Webview<R>, reply: Reply) -> Result<(), String> {
    webview
        .with_webview(move |platform| {
            use block2::RcBlock;
            use objc2_app_kit::NSImage;
            use objc2_foundation::NSError;
            use objc2_web_kit::WKWebView;

            let done = Arc::clone(&reply);
            let block = RcBlock::new(move |image: *mut NSImage, _error: *mut NSError| {
                // SAFETY: WebKit passes either null or a valid NSImage for the call.
                let result = match unsafe { image.as_ref() } {
                    Some(image) => png_from_image(image),
                    None => Err("WebKit returned no page snapshot.".to_owned()),
                };
                send(&done, result);
            });
            // SAFETY: on macOS `inner()` is the tab's live WKWebView, and `with_webview`
            // runs this closure on the main thread, as WebKit requires.
            let view: &WKWebView = unsafe { &*platform.inner().cast::<WKWebView>() };
            unsafe { view.takeSnapshotWithConfiguration_completionHandler(None, &block) };
        })
        .map_err(|error| error.to_string())
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
fn png_from_image(image: &objc2_app_kit::NSImage) -> Result<Vec<u8>, String> {
    use objc2::runtime::AnyObject;
    use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSBitmapImageRepPropertyKey};
    use objc2_foundation::NSDictionary;

    let tiff = image
        .TIFFRepresentation()
        .ok_or("The page snapshot had no image data.")?;
    let bitmap =
        NSBitmapImageRep::imageRepWithData(&tiff).ok_or("The page snapshot could not be read.")?;
    let properties = NSDictionary::<NSBitmapImageRepPropertyKey, AnyObject>::new();
    // SAFETY: an empty properties dictionary is valid for PNG output.
    let png = unsafe {
        bitmap.representationUsingType_properties(NSBitmapImageFileType::PNG, &properties)
    }
    .ok_or("The page snapshot could not be saved as PNG.")?;
    Ok(png.to_vec())
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn request<R: Runtime>(webview: &Webview<R>, reply: Reply) -> Result<(), String> {
    webview
        .with_webview(move |platform| {
            use webview2_com::CapturePreviewCompletedHandler;
            use webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG;
            use windows::Win32::Foundation::HGLOBAL;
            use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;

            let done = Arc::clone(&reply);
            let started = (|| -> windows::core::Result<()> {
                // SAFETY: `with_webview` runs on the WebView2 UI thread that owns the controller.
                let core = unsafe { platform.controller().CoreWebView2()? };
                let stream = unsafe { CreateStreamOnHGlobal(HGLOBAL::default(), true)? };
                let filled = stream.clone();
                let handler = CapturePreviewCompletedHandler::create(Box::new(
                    move |error_code: windows::core::Result<()>| {
                        let result = error_code
                            .map_err(|error| error.message())
                            .and_then(|()| stream_bytes(&filled));
                        send(&done, result);
                        Ok(())
                    },
                ));
                unsafe {
                    core.CapturePreview(COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG, &stream, &handler)
                }
            })();
            if let Err(error) = started {
                send(&reply, Err(error.message()));
            }
        })
        .map_err(|error| error.to_string())
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn stream_bytes(stream: &windows::Win32::System::Com::IStream) -> Result<Vec<u8>, String> {
    use windows::Win32::System::Com::STREAM_SEEK_CUR;
    use windows::Win32::System::Com::StructuredStorage::GetHGlobalFromStream;
    use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};

    // SAFETY: the stream was created over an HGLOBAL that it owns; the lock is
    // released before the bytes are returned.
    unsafe {
        // WebView2 leaves the stream at the end of the PNG; the HGLOBAL can be larger.
        let mut written = 0u64;
        stream
            .Seek(0, STREAM_SEEK_CUR, Some(&mut written))
            .map_err(|error| error.message())?;
        let memory = GetHGlobalFromStream(stream).map_err(|error| error.message())?;
        let size = GlobalSize(memory).min(usize::try_from(written).unwrap_or(usize::MAX));
        let data = GlobalLock(memory);
        if data.is_null() || size == 0 {
            let _ = GlobalUnlock(memory);
            return Err("WebView2 returned an empty page snapshot.".to_owned());
        }
        let bytes = std::slice::from_raw_parts(data.cast::<u8>(), size).to_vec();
        let _ = GlobalUnlock(memory);
        Ok(bytes)
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
fn request<R: Runtime>(_webview: &Webview<R>, _reply: Reply) -> Result<(), String> {
    Err("The Browser isn't available on this platform.".to_owned())
}
