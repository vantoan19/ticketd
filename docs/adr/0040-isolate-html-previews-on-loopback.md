# Isolate live HTML previews on per-session loopback origins

HTML Attachments include web apps that need scripts, a stable browser origin
for relative resources and history, and HTTPS for hosted fonts and libraries.
Give each preview its own loopback port and a revocable capability for one
checked local Attachment. Keep the preview in a sandboxed cross-origin frame
and allow interactive content and HTTPS resources there by default.

## Considered options

- **Inline `srcdoc`.** Its opaque sandbox origin and inherited desktop policy
  are suitable for static card stills. Live apps need working relative
  assets and origin-dependent browser APIs, and require a policy of their own.
- **A registered Tauri scheme.** Tauri treats registered custom schemes as
  local origins for IPC. Ordinary loopback HTTP stays outside that trust
  boundary.
- **One loopback port for every preview.** Tokens would separate server reads
  while all previews shared a browser origin. A distinct port also separates
  origin-scoped browser state.

## Consequences

The listener registry must bound and revoke capabilities and avoid reusing
previous preview origins within the process. CSP permits HTTPS by scheme, which
includes private HTTPS destinations. The port and token restrict access to
Attachment bytes.

The iframe sandbox limits what authored pages can do. Main-frame protection
also depends on WebView behavior. WebView2 and WebKitGTK expose frame-specific
hooks at different stages. WebView2 registers initialization scripts in every frame.
The [local Wry backport](../../vendor/README.md) checks the frame at document start
so Tauri initializes only in the main frame. On macOS, a WKWebView probe showed
that returning 204 for a top-level document fetch preserves the desktop page.
The backend keeps the same capability checks on all three engines.

The iframe navigation response gives the bridge a separate link proof. The
bridge uses it for genuine link activations, and the viewer checks it before
displaying the normalized HTTPS or mailto destination. The system handler opens
only after **Open link** in trusted viewer chrome. Approval binds to the
destination shown for the active preview.
