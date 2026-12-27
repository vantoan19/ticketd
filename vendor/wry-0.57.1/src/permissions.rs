/// Permission types that can be requested by the webview.
///
/// See [`crate::WebViewBuilder::with_permission_handler`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PermissionKind {
  /// Microphone access permission.
  Microphone,
  /// Camera access permission.
  Camera,
  /// Geolocation access permission.
  ///
  /// ## Platform-specific
  ///
  /// - **Windows**: Supported via `COREWEBVIEW2_PERMISSION_KIND_GEOLOCATION`.
  /// - **Linux**: Supported via `GeolocationPermissionRequest`.
  /// - **Android**: Supported via `WebChromeClient.onGeolocationPermissionsShowPrompt`.
  /// - **macOS / iOS**: Not yet supported by platform backends.
  Geolocation,
  /// Notifications permission.
  ///
  /// ## Platform-specific
  ///
  /// - **Windows**: Supported via `COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS`.
  /// - **Linux**: Supported via `NotificationPermissionRequest`.
  /// - **macOS / Android / iOS**: Not yet supported by platform backends.
  Notifications,
  /// Clipboard read permission.
  ///
  /// ## Platform-specific
  ///
  /// - **Windows**: Supported via `COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ`.
  /// - **macOS / Linux / Android / iOS**: Not yet supported by platform backends.
  ClipboardRead,
  /// Display capture permission (for getDisplayMedia).
  DisplayCapture,
  /// Midi access permission.
  ///
  /// ## Platform-specific
  ///
  /// - **Windows**: Supported via `COREWEBVIEW2_PERMISSION_KIND_MIDI_SYSTEM_EXCLUSIVE_MESSAGES`.
  /// - **Android**: Supported via `android.webkit.resource.MIDI_SYSEX`.
  /// - **macOS / Linux / iOS**: Not yet supported by platform backends.
  Midi,
  /// Sensors (accelerometer, gyroscope, etc.) access permission.
  ///
  /// ## Platform-specific
  ///
  /// - **Windows**: Supported via `COREWEBVIEW2_PERMISSION_KIND_OTHER_SENSORS`.
  /// - **macOS / Linux / Android / iOS**: Not yet supported by platform backends.
  Sensors,
  /// Media key system access permission.
  ///
  /// ## Platform-specific
  ///
  /// - **Android**: Supported via `android.webkit.resource.PROTECTED_MEDIA_ID`.
  /// - **Windows / macOS / Linux / iOS**: Not yet supported by platform backends.
  MediaKeySystemAccess,
  /// Local fonts access permission.
  ///
  /// ## Platform-specific
  ///
  /// - **Windows**: Supported via `COREWEBVIEW2_PERMISSION_KIND_LOCAL_FONTS`.
  /// - **macOS / Linux / Android / iOS**: Not yet supported by platform backends.
  LocalFonts,
  /// Window management permission.
  ///
  /// ## Platform-specific
  ///
  /// - **Windows**: Supported via `COREWEBVIEW2_PERMISSION_KIND_WINDOW_MANAGEMENT`.
  /// - **macOS / Linux / Android / iOS**: Not yet supported by platform backends.
  WindowManagement,
  /// Pointer lock permission.
  ///
  /// ## Platform-specific
  ///
  /// - **Linux**: Supported via `PointerLockPermissionRequest`.
  /// - **Windows / macOS / Android / iOS**: Not yet supported by platform backends.
  PointerLock,
  /// Automatic downloads permission (multiple downloads without user interaction).
  ///
  /// ## Platform-specific
  ///
  /// - **Windows**: Supported via `COREWEBVIEW2_PERMISSION_KIND_MULTIPLE_AUTOMATIC_DOWNLOADS`.
  /// - **macOS / Linux / Android / iOS**: Not yet supported by platform backends.
  AutomaticDownloads,
  /// File system access permission (read/write via File System Access API).
  ///
  /// ## Platform-specific
  ///
  /// - **Windows**: Supported via `COREWEBVIEW2_PERMISSION_KIND_FILE_READ_WRITE`.
  /// - **macOS / Linux / Android / iOS**: Not yet supported by platform backends.
  FileSystemAccess,
  /// Media autoplay permission.
  ///
  /// ## Platform-specific
  ///
  /// - **Windows**: Supported via `COREWEBVIEW2_PERMISSION_KIND_AUTOPLAY`.
  /// - **macOS / Linux / Android / iOS**: Not yet supported by platform backends.
  Autoplay,
  /// Other unrecognized permission type.
  Other,
}

impl std::fmt::Display for PermissionKind {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      Self::Microphone => write!(f, "microphone"),
      Self::Camera => write!(f, "camera"),
      Self::Geolocation => write!(f, "geolocation"),
      Self::Notifications => write!(f, "notifications"),
      Self::ClipboardRead => write!(f, "clipboard-read"),
      Self::DisplayCapture => write!(f, "display-capture"),
      Self::Midi => write!(f, "midi"),
      Self::Sensors => write!(f, "sensors"),
      Self::MediaKeySystemAccess => write!(f, "media-key-system-access"),
      Self::LocalFonts => write!(f, "local-fonts"),
      Self::WindowManagement => write!(f, "window-management"),
      Self::PointerLock => write!(f, "pointer-lock"),
      Self::AutomaticDownloads => write!(f, "automatic-downloads"),
      Self::FileSystemAccess => write!(f, "file-system-access"),
      Self::Autoplay => write!(f, "autoplay"),
      Self::Other => write!(f, "other"),
    }
  }
}

/// Response for permission requests.
///
/// See [`crate::WebViewBuilder::with_permission_handler`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PermissionResponse {
  /// Grant the permission.
  ///
  /// ## Platform-specific
  ///
  /// - **Android**: Not supported for runtime permissions; the normal Android
  ///   permission flow is used instead.
  Allow,
  /// Deny the permission.
  Deny,
  /// Use the platform or browser default behavior.
  ///
  /// ## Platform-specific
  ///
  /// - **Windows / macOS / Android**: The default behavior is to continue the
  ///   platform or browser permission flow.
  /// - **Linux**: The default behavior is [`Self::Deny`]
  #[default]
  Default,
}

impl std::fmt::Display for PermissionResponse {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      Self::Allow => write!(f, "allow"),
      Self::Deny => write!(f, "deny"),
      Self::Default => write!(f, "default"),
    }
  }
}

/// Hands one answer back to the platform.
type Answer = Box<dyn FnOnce(bool) + Send + 'static>;

/// ticketd backport: answers one permission request that the permission handler
/// left on [`PermissionResponse::Default`] while a deferral hook is set.
///
/// The responder is `Send`: it hands the answer back to the thread that the
/// platform needs (the main or UI thread). Dropping it without answering
/// denies the request, so a request never stays open.
#[must_use = "dropping a PermissionResponder denies the request"]
pub struct PermissionResponder {
  answer: Option<Answer>,
}

impl PermissionResponder {
  #[cfg(any(target_vendor = "apple", target_os = "windows", test))]
  pub(crate) fn new(answer: impl FnOnce(bool) + Send + 'static) -> Self {
    Self {
      answer: Some(Box::new(answer)),
    }
  }

  /// Grants the permission.
  pub fn allow(mut self) {
    self.finish(true);
  }

  /// Denies the permission.
  pub fn deny(mut self) {
    self.finish(false);
  }

  fn finish(&mut self, allow: bool) {
    if let Some(answer) = self.answer.take() {
      answer(allow);
    }
  }
}

impl Drop for PermissionResponder {
  fn drop(&mut self) {
    self.finish(false);
  }
}

impl std::fmt::Debug for PermissionResponder {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("PermissionResponder")
      .field("answered", &self.answer.is_none())
      .finish()
  }
}

/// The hook receives the permissions the handler left undecided, the origin of
/// the page that asked when the platform reports it, and the responder.
///
/// It runs synchronously on the thread that called the permission handler, right
/// after that call, so it can read state the handler left in a thread-local.
pub type PermissionDeferralHook =
  dyn Fn(Vec<PermissionKind>, Option<String>, PermissionResponder) + Send + Sync;

static DEFERRAL_HOOK: std::sync::RwLock<Option<std::sync::Arc<PermissionDeferralHook>>> =
  std::sync::RwLock::new(None);

/// ticketd backport: when set, a permission request whose handler returns
/// [`PermissionResponse::Default`] stays open and goes to `hook`, instead of
/// the platform's own prompt. The hook must answer through the responder.
///
/// Process-global. Supported on macOS (camera and microphone) and Windows (every
/// permission kind WebView2 reports); other platforms ignore it.
pub fn set_permission_deferral_hook(hook: Option<Box<PermissionDeferralHook>>) {
  let mut slot = DEFERRAL_HOOK
    .write()
    .unwrap_or_else(std::sync::PoisonError::into_inner);
  *slot = hook.map(std::sync::Arc::from);
}

#[cfg(any(target_vendor = "apple", target_os = "windows"))]
pub(crate) fn permission_deferral_hook() -> Option<std::sync::Arc<PermissionDeferralHook>> {
  DEFERRAL_HOOK
    .read()
    .unwrap_or_else(std::sync::PoisonError::into_inner)
    .clone()
}

#[cfg(test)]
mod tests {
  use std::sync::{Arc, Mutex};

  use super::*;

  fn recording() -> (PermissionResponder, Arc<Mutex<Vec<bool>>>) {
    let answers = Arc::new(Mutex::new(Vec::new()));
    let sink = answers.clone();
    let responder = PermissionResponder::new(move |allow| sink.lock().unwrap().push(allow));
    (responder, answers)
  }

  #[test]
  fn allow_and_deny_answer_once() {
    let (responder, answers) = recording();
    responder.allow();
    let (responder, other) = recording();
    responder.deny();
    assert_eq!(*answers.lock().unwrap(), vec![true]);
    assert_eq!(*other.lock().unwrap(), vec![false]);
  }

  #[test]
  fn dropping_unanswered_denies() {
    let (responder, answers) = recording();
    drop(responder);
    assert_eq!(*answers.lock().unwrap(), vec![false]);
  }

  #[test]
  fn responder_answers_from_another_thread() {
    let (responder, answers) = recording();
    std::thread::spawn(move || responder.allow()).join().unwrap();
    assert_eq!(*answers.lock().unwrap(), vec![true]);
  }
}
