//! The real-window test is a program of its own, and on Windows a Tauri program
//! needs the Common Controls manifest that applications get from `tauri-build`.

fn main() {
    if std::env::var("TARGET").is_ok_and(|target| target.ends_with("-windows-msvc")) {
        println!("cargo:rustc-link-arg-tests=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg-tests=/MANIFESTUAC:NO");
        println!(
            "cargo:rustc-link-arg-tests=/MANIFESTDEPENDENCY:type='win32' name='Microsoft.Windows.Common-Controls' version='6.0.0.0' processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'"
        );
    }
}
