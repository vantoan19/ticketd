# Wry desktop IPC backports

`wry-0.57.1` contains the build sources, examples, documentation entry point,
and licenses from the [Wry 0.57.1 crate](https://crates.io/crates/wry/0.57.1).
The source archive SHA-256 is
`759c50ddad0ef9913bb5496cb9d509a50433a3b78cb0238d61105526589cf0e9`.

WebView2 registers document-start scripts in every frame. The local Windows
backport limits Wry's IPC helper and initialization scripts registered for the
main frame to that frame. See the [upstream Wry discussion](https://github.com/tauri-apps/wry/pull/1874).

On macOS, the native message delegate checks WebKit's frame metadata before
processing an IPC message. Messages from subframes stop at the delegate.

On WebKitGTK, the native message handler lives in a named script world.
A main-frame-only script relays string IPC messages from the desktop document
through a DOM event. The page world keeps Tauri's fallback transport through
`window.ipc` in the main frame.

On WebView2, the new-window handler reads `IsUserInitiated` and exposes it to
the handler through `wry::new_window_request_user_initiated()`, so ticketd can
block pop-ups that a script opened without a person's click.

Once upstream ships equivalent desktop behavior, remove the path override and
vendor directory, update `Cargo.lock`, and rerun the native checks. Package with
`target=native-smoke` checks both report frames and a Workspace read on Linux and
Windows, including the Linux fallback transport.
