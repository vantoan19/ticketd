//! Hands GTK's clipboard snapshots to a composer paste WebKit has redacted.

use std::{cell::Cell, rc::Rc};

use gtk::prelude::{ObjectExt, WidgetExt};
use webkit2gtk::{FileChooserRequest, FileChooserRequestExt, WebView, WebViewExt};

const CLIPBOARD_PICKER_PREFIX: &str = "application/x-ticketd-clipboard-";

pub(crate) fn initialization_script(key: uuid::Uuid, dev_url: Option<&tauri::Url>) -> String {
    let key = serde_json::json!(key.simple().to_string());
    let dev_origin = serde_json::json!(dev_url.map(|url| url.origin().ascii_serialization()));
    // This script runs in the main frame. Also verify its origin before issuing
    // a grant, because a WebView can navigate after it has been created.
    format!(
        concat!(
            "if (window === window.top && ",
            "((location.protocol === 'tauri:' && location.host === 'localhost') || ",
            "location.origin === {0})) {{ ",
            "Object.defineProperty(window, '__TICKETD_LINUX_CLIPBOARD__', {{ value: {1} }}); }}"
        ),
        dev_origin, key,
    )
}

#[derive(Debug, PartialEq, Eq)]
enum ClipboardPicker {
    Files,
    Image(uuid::Uuid),
}

fn granted_picker<'a>(
    types: impl IntoIterator<Item = &'a str>,
    file_picker: &str,
) -> Option<ClipboardPicker> {
    types
        .into_iter()
        .find_map(|kind| match kind.strip_prefix(file_picker)? {
            "" => Some(ClipboardPicker::Files),
            suffix => suffix
                .strip_prefix("-image-")
                .and_then(|id| uuid::Uuid::parse_str(id).ok())
                .map(ClipboardPicker::Image),
        })
}

fn app_page(view: &WebView, dev_url: Option<&tauri::Url>) -> Option<tauri::Url> {
    view.uri()
        .and_then(|uri| tauri::Url::parse(&uri).ok())
        .filter(|url| {
            (url.scheme() == "tauri" && url.host_str() == Some("localhost"))
                || dev_url.is_some_and(|dev| url.origin() == dev.origin())
        })
}

fn clipboard_image(
    view: &WebView,
    request: &FileChooserRequest,
    page: &tauri::Url,
    id: uuid::Uuid,
) {
    let clipboard = gtk::Clipboard::default(&view.display());
    let request = request.clone();
    let view = view.clone();
    let page = page.to_string();
    let finish = move |result: Result<
        Option<ticketd_core::ChatAttachmentContent>,
        ticketd_core::Error,
    >| {
        let payload = match result {
            Ok(Some(file)) => serde_json::json!({
                "id": id,
                "attachment": { "name": file.name(), "dataUrl": file.data_url() },
            }),
            Ok(None) => serde_json::json!({ "id": id }),
            Err(error) => serde_json::json!({ "id": id, "error": error.to_string() }),
        };
        // The chooser and the reply both belong to the app page. Compare the
        // protocol and host explicitly because a custom URL has an opaque origin.
        let page = serde_json::json!(page);
        let script = format!(
            concat!(
                "if (location.protocol === new URL({0}).protocol && location.host === new URL({0}).host) ",
                "window.dispatchEvent(new CustomEvent('ticketd-clipboard-image', {{ detail: {1} }}));"
            ),
            page, payload,
        );
        view.evaluate_javascript(&script, None, None, None::<&gtk::gio::Cancellable>, |_| {});
        request.cancel();
    };
    let Some(clipboard) = clipboard else {
        finish(Ok(None));
        return;
    };
    // Bind the paste to this owner while the limit is loaded.
    let owner_changed = Rc::new(Cell::new(false));
    let owner_change_handler = clipboard.connect_local("owner-change", false, {
        let owner_changed = owner_changed.clone();
        move |_| {
            owner_changed.set(true);
            None
        }
    });
    let finish = {
        let clipboard = clipboard.clone();
        move |result| {
            clipboard.disconnect(owner_change_handler);
            finish(result);
        }
    };
    let png = gtk::gdk::Atom::intern("image/png");
    clipboard.request_contents(
        &gtk::gdk::Atom::intern("TARGETS"),
        move |clipboard, selection| {
            if owner_changed.get()
                || !selection
                    .targets()
                    .is_some_and(|targets| targets.contains(&png))
            {
                finish(Ok(None));
                return;
            }

            let clipboard = clipboard.clone();
            gtk::glib::MainContext::default().spawn_local(async move {
                let limit = tauri::async_runtime::spawn_blocking(|| {
                    crate::open_workspace()?.attachment_upload_limit()
                })
                .await
                .unwrap_or_else(|error| Err(ticketd_core::Error::Attachment(error.to_string())));
                if owner_changed.get() {
                    finish(Ok(None));
                    return;
                }
                let limit = match limit {
                    Ok(limit) => limit,
                    Err(error) => {
                        finish(Err(error));
                        return;
                    }
                };
                clipboard.request_contents(&png, move |_, selection| {
                    let length = selection.length();
                    if owner_changed.get() || length <= 0 || selection.data_type() != png {
                        finish(Ok(None));
                        return;
                    }
                    if length as u64 > limit {
                        finish(Err(ticketd_core::Error::UploadLimit { limit }));
                        return;
                    }
                    // GTK owns the selection only during this callback.
                    let bytes = selection.data();
                    gtk::glib::MainContext::default().spawn_local(async move {
                        let result = tauri::async_runtime::spawn_blocking(move || {
                            ticketd_core::ChatAttachmentContent::from_clipboard_png(bytes, limit)
                                .map(Some)
                        })
                        .await
                        .unwrap_or_else(|error| {
                            Err(ticketd_core::Error::Attachment(error.to_string()))
                        });
                        finish(result);
                    });
                });
            });
        },
    );
}

pub(crate) fn install(view: &WebView, dev_url: Option<tauri::Url>, key: uuid::Uuid) {
    let file_picker = format!("{CLIPBOARD_PICKER_PREFIX}{}", key.simple());
    view.connect_run_file_chooser(move |view, request| {
        if !request.selects_multiple() {
            return false;
        }
        // The chooser belongs to the specific frame that asked for it.
        // WebView::uri only tells us where to send a reply to the app.
        let types = request.mime_types();
        let Some(picker) = granted_picker(types.iter().map(|kind| kind.as_str()), &file_picker)
        else {
            return false;
        };
        let Some(page) = app_page(view, dev_url.as_ref()) else {
            return false;
        };
        if let ClipboardPicker::Image(id) = picker {
            clipboard_image(view, request, &page, id);
            return true;
        }
        let Some(clipboard) = gtk::Clipboard::default(&view.display()) else {
            request.cancel();
            return true;
        };

        let request = request.clone();
        clipboard.request_uris(move |_, uris| {
            let paths: Vec<_> = uris
                .iter()
                .filter_map(|uri| gtk::glib::filename_from_uri(uri).ok())
                .filter(|(_, host)| {
                    host.as_ref()
                        .is_none_or(|host| host.eq_ignore_ascii_case("localhost"))
                })
                .map(|(path, _)| path)
                .collect();
            let files: Vec<_> = paths.iter().filter_map(|path| path.to_str()).collect();
            if files.is_empty() {
                request.cancel();
            } else {
                request.select_files(&files);
            }
        });
        true
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clipboard_chooser_requires_the_grant_issued_to_this_webview() {
        let file_picker = format!("{CLIPBOARD_PICKER_PREFIX}{}", uuid::Uuid::new_v4().simple());
        let other_picker = format!("{CLIPBOARD_PICKER_PREFIX}{}", uuid::Uuid::new_v4().simple());
        let paste = uuid::Uuid::new_v4();
        let image_picker = format!("{file_picker}-image-{paste}");
        let invalid_image_picker = format!("{file_picker}-image-invalid");

        assert_eq!(granted_picker([other_picker.as_str()], &file_picker), None);
        assert_eq!(
            granted_picker([invalid_image_picker.as_str()], &file_picker),
            None
        );
        assert_eq!(
            granted_picker([file_picker.as_str()], &file_picker),
            Some(ClipboardPicker::Files)
        );
        assert_eq!(
            granted_picker([image_picker.as_str()], &file_picker),
            Some(ClipboardPicker::Image(paste))
        );
    }
}
