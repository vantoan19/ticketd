# Wry WebView2 backport

`wry-0.57.1` contains the build sources, examples, documentation entry point,
and licenses from the [Wry 0.57.1 crate](https://crates.io/crates/wry/0.57.1).
The source archive SHA-256 is
`759c50ddad0ef9913bb5496cb9d509a50433a3b78cb0238d61105526589cf0e9`.

WebView2 registers document-start scripts in every frame. The local Windows
backport limits Wry's IPC helper and initialization scripts registered for the
main frame to that frame. See the [upstream Wry discussion](https://github.com/tauri-apps/wry/pull/1874).

Once upstream ships equivalent Windows behavior, remove the path override and
vendor directory, update `Cargo.lock`, and rerun Package with `target=native-smoke`.
The WebView2 smoke checks both report frames and a Workspace read from the desktop shell.
