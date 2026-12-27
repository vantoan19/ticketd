fn main() -> Result<(), Box<dyn std::error::Error>> {
    stamp_commit();
    let attributes = tauri_build::Attributes::new();
    let attributes = if std::env::var("TARGET")
        .is_ok_and(|target| target.ends_with("-windows-msvc"))
    {
        // Tauri's resource manifest is linked only into binaries. Let MSVC embed
        // the same dependency for both the desktop and the library test executable.
        println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg=/MANIFESTUAC:NO");
        println!(
            "cargo:rustc-link-arg=/MANIFESTDEPENDENCY:type='win32' name='Microsoft.Windows.Common-Controls' version='6.0.0.0' processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'"
        );
        attributes.windows_attributes(tauri_build::WindowsAttributes::new_without_app_manifest())
    } else {
        attributes
    };
    Ok(tauri_build::try_build(attributes)?)
}

/// Puts the short commit hash in `TICKETD_COMMIT`, for the diagnostics summary. A build
/// outside a checkout, or without the tool, stamps nothing and the summary says `unknown`.
fn stamp_commit() {
    use std::process::Command;
    println!("cargo:rerun-if-env-changed=TICKETD_COMMIT");
    if let Some(commit) = std::env::var_os("TICKETD_COMMIT") {
        println!(
            "cargo:rustc-env=TICKETD_COMMIT={}",
            commit.to_string_lossy()
        );
        return;
    }
    let run = |args: &[&str]| {
        let output = Command::new("git").args(args).output().ok()?;
        let text = String::from_utf8(output.stdout).ok()?;
        (output.status.success() && !text.trim().is_empty()).then(|| text.trim().to_string())
    };
    // HEAD's log grows with every commit; HEAD itself does not change on a branch.
    if let Some(log) = run(&["rev-parse", "--git-path", "logs/HEAD"]) {
        println!("cargo:rerun-if-changed={log}");
    }
    if let Some(commit) = run(&["rev-parse", "--short=10", "HEAD"]) {
        println!("cargo:rustc-env=TICKETD_COMMIT={commit}");
    }
}
