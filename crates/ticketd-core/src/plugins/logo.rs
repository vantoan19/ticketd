//! A plugin's own logo. The file is untrusted input: it is read only from the
//! plugin folder that ticketd is inspecting (the approved copy), checked by
//! its bytes, and handed to the window as a data URL that only an image
//! element draws, so nothing inside it runs or loads anything.

use std::{
    fs,
    io::{Cursor, Read},
    path::Path,
};

use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Folder, ServerEntry, paths};

const LIMIT: u64 = 64 * 1024;
const SIDE: u32 = 512;
const PNG_MAGIC: &[u8] = b"\x89PNG\r\n\x1a\n";

const MISSING: &str = "The file is missing.";
const LARGE: &str = "It is larger than 64 KB.";
const NOT_AN_IMAGE: &str = "Use a PNG or SVG image.";
const BIG_PICTURE: &str = "Use an image of at most 512 by 512 pixels.";
const OUTSIDE: &str = "Use a path inside the plugin.";
const ALONE: &str = "Use it together with a logo.";

/// Where a plugin or one of its servers keeps its images, relative to the
/// plugin. Only paths are stored and printed, never the image.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogoFiles {
    pub light: String,
    pub dark: Option<String>,
}

/// An image ready to draw: data URLs of a PNG or SVG.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Logo {
    pub light: String,
    pub dark: Option<String>,
}

/// The images of one plugin, read from its approved copy. A server without
/// its own logo is not listed: it uses the plugin's.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct PluginLogos {
    pub plugin: Option<Logo>,
    pub servers: std::collections::BTreeMap<String, Logo>,
}

impl PluginLogos {
    /// The logo a connector shows: its own, else the plugin's.
    pub fn connector(&self, server: &str) -> Option<&Logo> {
        self.servers.get(server).or(self.plugin.as_ref())
    }
}

/// Reads the `logo` and `logoDark` of one `dev.ticketd` object. A bad file
/// costs only the image: it becomes a warning and the plugin keeps what it
/// shows today.
pub(super) fn declared(root: &Path, own: &Value, warnings: &mut Vec<String>) -> Option<LogoFiles> {
    let mut check = |key: &str| -> Option<Option<String>> {
        let value = own.get(key)?;
        let path = value.as_str().unwrap_or_default();
        let shown = value
            .as_str()
            .map_or_else(|| value.to_string(), str::to_owned);
        Some(match url(root, path) {
            Ok(_) => Some(path.to_owned()),
            Err(reason) => {
                warnings.push(format!("Skipped logo {shown:?}. {reason}"));
                None
            }
        })
    };
    let light = check("logo");
    let dark_named = own.get("logoDark");
    let Some(Some(light)) = light else {
        if let Some(value) = dark_named {
            let shown = value
                .as_str()
                .map_or_else(|| value.to_string(), str::to_owned);
            warnings.push(format!("Skipped logo {shown:?}. {ALONE}"));
        }
        return None;
    };
    let dark = check("logoDark").flatten();
    Some(LogoFiles { light, dark })
}

/// The images, or nothing when the files are gone or broken by now.
pub(super) fn images(root: &Path, files: Option<&LogoFiles>) -> Option<Logo> {
    let files = files?;
    Some(Logo {
        light: url(root, &files.light).ok()?,
        dark: files.dark.as_ref().and_then(|path| url(root, path).ok()),
    })
}

pub(super) fn of_folder(root: &Path, folder: &Folder) -> PluginLogos {
    PluginLogos {
        plugin: images(root, folder.logo.as_ref()),
        servers: folder
            .servers
            .iter()
            .filter_map(|server| Some((server.name.clone(), server_images(root, server)?)))
            .collect(),
    }
}

pub(super) fn server_images(root: &Path, server: &ServerEntry) -> Option<Logo> {
    images(root, server.logo.as_ref())
}

fn url(root: &Path, path: &str) -> Result<String, &'static str> {
    let bytes = read(root, path)?;
    let mime = if bytes.starts_with(PNG_MAGIC) {
        png_fits(&bytes)?;
        "image/png"
    } else if svg(&bytes) {
        "image/svg+xml"
    } else {
        return Err(NOT_AN_IMAGE);
    };
    Ok(format!("data:{mime};base64,{}", STANDARD.encode(bytes)))
}

fn read(root: &Path, path: &str) -> Result<Vec<u8>, &'static str> {
    // `./logo.svg` is `logo.svg`, as in the paths around it.
    let path = path.strip_prefix("./").unwrap_or(path);
    let mut parts = path.split('/');
    if path.is_empty() || !paths::relative(path) || parts.clone().any(|part| part.starts_with('.'))
    {
        return Err(OUTSIDE);
    }
    // The approved copy leaves these out.
    if parts.next() == Some("skills") || path == "hooks.json" {
        return Err(MISSING);
    }
    let resolved = paths::inside(root, Path::new(path)).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            MISSING
        } else {
            OUTSIDE
        }
    })?;
    let meta = resolved.metadata().map_err(|_| MISSING)?;
    if !meta.is_file() {
        return Err(NOT_AN_IMAGE);
    }
    if meta.len() > LIMIT {
        return Err(LARGE);
    }
    let mut bytes = Vec::new();
    fs::File::open(resolved)
        .and_then(|file| file.take(LIMIT + 1).read_to_end(&mut bytes))
        .map_err(|_| MISSING)?;
    if bytes.len() as u64 > LIMIT {
        return Err(LARGE);
    }
    Ok(bytes)
}

fn png_fits(bytes: &[u8]) -> Result<(), &'static str> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    let info = decoder.read_header_info().map_err(|_| NOT_AN_IMAGE)?;
    if info.width > SIDE || info.height > SIDE {
        return Err(BIG_PICTURE);
    }
    Ok(())
}

/// UTF-8 with an `svg` root and no internal DTD subset, which is how an XML
/// file defines entities.
fn svg(bytes: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return false;
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let lower = text.to_ascii_lowercase();
    if lower.contains("<!entity") {
        return false;
    }
    if let Some(start) = lower.find("<!doctype")
        && lower[start..]
            .split('>')
            .next()
            .is_some_and(|declaration| declaration.contains('['))
    {
        return false;
    }
    crate::chats::attachments::is_svg(text) && names_the_svg_namespace(text)
}

/// An image element draws an SVG only when its root says which language it is.
fn names_the_svg_namespace(text: &str) -> bool {
    let mut reader = quick_xml::Reader::from_str(text);
    loop {
        match reader.read_event() {
            Ok(quick_xml::events::Event::Start(root) | quick_xml::events::Event::Empty(root)) => {
                return root.attributes().flatten().any(|attribute| {
                    attribute.key.as_ref() == "xmlns"
                        && attribute.value.as_ref() == "http://www.w3.org/2000/svg"
                });
            }
            Ok(quick_xml::events::Event::Eof) | Err(_) => return false,
            Ok(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 8"><rect width="8" height="8"/></svg>"#;

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, width, height);
        encoder.set_color(png::ColorType::Grayscale);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&vec![0; (width * height) as usize])
            .unwrap();
        bytes
    }

    fn folder() -> tempfile::TempDir {
        let folder = tempfile::tempdir().unwrap();
        fs::create_dir(folder.path().join("assets")).unwrap();
        folder
    }

    fn put(folder: &tempfile::TempDir, path: &str, bytes: impl AsRef<[u8]>) {
        let path = folder.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    fn check(folder: &tempfile::TempDir, own: Value) -> (Option<LogoFiles>, Vec<String>) {
        let root = folder.path().canonicalize().unwrap();
        let mut warnings = Vec::new();
        (declared(&root, &own, &mut warnings), warnings)
    }

    #[test]
    fn a_png_and_an_svg_become_data_urls_in_light_and_dark() {
        let folder = folder();
        put(&folder, "assets/logo.png", png(512, 512));
        put(&folder, "assets/dark.svg", SVG);
        let (files, warnings) = check(
            &folder,
            json!({ "logo": "assets/logo.png", "logoDark": "assets/dark.svg" }),
        );
        assert!(warnings.is_empty(), "{warnings:?}");
        let root = folder.path().canonicalize().unwrap();
        let logo = images(&root, files.as_ref()).unwrap();
        assert!(logo.light.starts_with("data:image/png;base64,"));
        assert!(logo.dark.unwrap().starts_with("data:image/svg+xml;base64,"));
    }

    #[test]
    fn the_bytes_decide_not_the_extension() {
        let folder = folder();
        put(&folder, "assets/a.svg", png(8, 8));
        put(&folder, "assets/b.png", SVG);
        put(&folder, "assets/c.png", "<html></html>");
        let (files, warnings) = check(&folder, json!({ "logo": "assets/a.svg" }));
        assert!(files.is_some() && warnings.is_empty());
        let (files, warnings) = check(&folder, json!({ "logo": "assets/b.png" }));
        assert!(files.is_some() && warnings.is_empty());
        let (files, warnings) = check(&folder, json!({ "logo": "assets/c.png" }));
        assert!(files.is_none());
        assert_eq!(
            warnings,
            [r#"Skipped logo "assets/c.png". Use a PNG or SVG image."#]
        );
    }

    #[test]
    fn a_leading_dot_slash_is_the_same_path() {
        let folder = folder();
        put(&folder, "assets/logo.svg", SVG);
        let (files, warnings) = check(&folder, json!({ "logo": "./assets/logo.svg" }));
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(files.unwrap().light, "./assets/logo.svg");
        let (files, warnings) = check(&folder, json!({ "logo": "./../logo.svg" }));
        assert!(files.is_none());
        assert_eq!(
            warnings,
            [r#"Skipped logo "./../logo.svg". Use a path inside the plugin."#]
        );
        let (files, _) = check(&folder, json!({ "logo": "././assets/logo.svg" }));
        assert!(files.is_none());
    }

    #[test]
    fn an_svg_without_its_namespace_is_not_an_image() {
        let folder = folder();
        put(&folder, "assets/bare.svg", r#"<svg viewBox="0 0 8 8"/>"#);
        let (files, warnings) = check(&folder, json!({ "logo": "assets/bare.svg" }));
        assert!(files.is_none());
        assert_eq!(
            warnings,
            [r#"Skipped logo "assets/bare.svg". Use a PNG or SVG image."#]
        );
    }

    #[test]
    fn a_bad_logo_is_skipped_with_its_reason() {
        let folder = folder();
        put(
            &folder,
            "assets/large.svg",
            SVG.replace("<rect", &format!("<!--{}--><rect", "x".repeat(70_000))),
        );
        put(&folder, "assets/wide.png", png(513, 4));
        put(
            &folder,
            "assets/entity.svg",
            format!("<!DOCTYPE svg [<!ENTITY a \"b\">]>{SVG}"),
        );
        put(
            &folder,
            "assets/doctype.svg",
            format!("<!DOCTYPE svg [ ]>{SVG}"),
        );
        put(&folder, "assets/text.svg", b"\xff\xfe");
        fs::create_dir(folder.path().join("assets/folder.svg")).unwrap();
        for (path, reason) in [
            ("assets/missing.svg", "The file is missing."),
            ("assets/large.svg", "It is larger than 64 KB."),
            (
                "assets/wide.png",
                "Use an image of at most 512 by 512 pixels.",
            ),
            ("assets/entity.svg", "Use a PNG or SVG image."),
            ("assets/doctype.svg", "Use a PNG or SVG image."),
            ("assets/text.svg", "Use a PNG or SVG image."),
            ("assets/folder.svg", "Use a PNG or SVG image."),
            ("../logo.svg", "Use a path inside the plugin."),
            ("/etc/logo.svg", "Use a path inside the plugin."),
            (
                "https://example.com/logo.svg",
                "Use a path inside the plugin.",
            ),
            ("assets\\logo.svg", "Use a path inside the plugin."),
            (".hidden/logo.svg", "Use a path inside the plugin."),
            ("assets/.logo.svg", "Use a path inside the plugin."),
            ("", "Use a path inside the plugin."),
            ("skills/logo.svg", "The file is missing."),
        ] {
            let (files, warnings) = check(&folder, json!({ "logo": path }));
            assert!(files.is_none(), "{path}");
            assert_eq!(
                warnings,
                [format!("Skipped logo {path:?}. {reason}")],
                "{path}"
            );
        }
        let (files, warnings) = check(&folder, json!({ "logo": 7 }));
        assert!(files.is_none());
        assert_eq!(
            warnings,
            [r#"Skipped logo "7". Use a path inside the plugin."#]
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_link_out_of_the_plugin_is_refused() {
        let folder = folder();
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("logo.svg"), SVG).unwrap();
        std::os::unix::fs::symlink(
            outside.path().join("logo.svg"),
            folder.path().join("assets/link.svg"),
        )
        .unwrap();
        let (files, warnings) = check(&folder, json!({ "logo": "assets/link.svg" }));
        assert!(files.is_none());
        assert_eq!(
            warnings,
            [r#"Skipped logo "assets/link.svg". Use a path inside the plugin."#]
        );
    }

    #[test]
    fn a_bad_dark_logo_keeps_the_normal_one_and_a_lone_dark_one_is_skipped() {
        let folder = folder();
        put(&folder, "assets/logo.svg", SVG);
        put(&folder, "assets/dark.svg", SVG);
        let (files, warnings) = check(
            &folder,
            json!({ "logo": "assets/logo.svg", "logoDark": "assets/none.svg" }),
        );
        assert_eq!(
            files,
            Some(LogoFiles {
                light: "assets/logo.svg".into(),
                dark: None
            })
        );
        assert_eq!(
            warnings,
            [r#"Skipped logo "assets/none.svg". The file is missing."#]
        );
        let (files, warnings) = check(&folder, json!({ "logoDark": "assets/dark.svg" }));
        assert!(files.is_none());
        assert_eq!(
            warnings,
            [r#"Skipped logo "assets/dark.svg". Use it together with a logo."#]
        );
        let (files, _) = check(
            &folder,
            json!({ "logo": "assets/none.svg", "logoDark": "assets/dark.svg" }),
        );
        assert!(files.is_none());
    }

    #[test]
    fn an_image_that_is_gone_later_is_simply_not_shown() {
        let folder = folder();
        put(&folder, "assets/logo.svg", SVG);
        let (files, _) = check(&folder, json!({ "logo": "assets/logo.svg" }));
        fs::remove_file(folder.path().join("assets/logo.svg")).unwrap();
        let root = folder.path().canonicalize().unwrap();
        assert_eq!(images(&root, files.as_ref()), None);
    }
}
