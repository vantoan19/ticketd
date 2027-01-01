const HTML_CSP: &str = concat!(
    "default-src 'self' https: data: blob:; ",
    "script-src 'self' https: data: blob: 'unsafe-inline' 'unsafe-eval'; ",
    "style-src 'self' https: data: blob: 'unsafe-inline'; ",
    "frame-src 'self' https: data: blob: about:; ",
    "worker-src blob:; ",
    "object-src 'none'; base-uri 'self'; form-action 'self' https:; ",
    "sandbox allow-scripts allow-same-origin allow-forms allow-modals; ",
);

/// A Design runs from its own version and reaches no other host (ADR 0066).
const DESIGN_CSP: &str = concat!(
    "default-src 'self' data: blob:; ",
    "script-src 'self' data: blob: 'unsafe-inline' 'unsafe-eval'; ",
    "style-src 'self' data: blob: 'unsafe-inline'; ",
    "frame-src 'self' data: blob: about:; ",
    "worker-src blob:; ",
    "object-src 'none'; base-uri 'self'; form-action 'self'; ",
    "sandbox allow-scripts allow-same-origin allow-forms allow-modals; ",
);

const PASSIVE_DOCUMENT_CSP: &str = "default-src 'none'; style-src 'unsafe-inline'; sandbox;";
const BRIDGE: &str = include_str!("bridge.js");
pub(crate) const ANCHOR: &str = include_str!("anchor.js");
const WORDS: &str = include_str!("words.js");
const VALUES: &str = include_str!("values.js");
const PARTS: &str = include_str!("parts.js");
const FAILURE_BRIDGE: &str = r#"({ parentOrigin, scope, nonce }) => {
  if (parent === self || parent !== top || !location.pathname.startsWith(scope)) return;
  const path = decodeURIComponent(location.pathname.slice(scope.length));
  parent.postMessage({ type: "page-failed", status: "unavailable", nonce, path }, parentOrigin);
}"#;

pub(super) struct HtmlResponse {
    csp: String,
    script: String,
    navigation_script: String,
    unavailable_csp: String,
    unavailable_document: String,
}

impl HtmlResponse {
    pub(super) fn new(parent_origin: &str, token: &str, nonce: &str, link_nonce: &str) -> Self {
        Self::build(parent_origin, token, nonce, Some(link_nonce))
    }

    /// A Design's pages reach only their own origin, offer no external link, and tell
    /// the viewer which destination they are at.
    pub(super) fn design(parent_origin: &str, token: &str, nonce: &str) -> Self {
        Self::build(parent_origin, token, nonce, None)
    }

    fn build(parent_origin: &str, token: &str, nonce: &str, link_nonce: Option<&str>) -> Self {
        let design = link_nonce.is_none();
        let config = serde_json::json!({
            "parentOrigin": parent_origin,
            "scope": format!("/p/{token}/"),
            "nonce": nonce,
            "destinations": design,
        });
        let script = |link_nonce: Option<&str>| {
            let mut config = config.clone();
            config["linkNonce"] = serde_json::json!(link_nonce);
            let config = config.to_string().replace('<', r"\u003c");
            // The bridge keeps its proof in a closure. Remove the source from
            // the live DOM before authored scripts can read or observe it.
            // Only a Design's pages have words and values that are changed by hand.
            let words = if design {
                format!("{WORDS};previewWords(config);{VALUES};previewValues(config);")
            } else {
                String::new()
            };
            format!(
                "<script>document.currentScript?.remove();(function(config){{{ANCHOR};{PARTS};{words}({BRIDGE})(config)}})({config});</script>"
            )
        };
        let unavailable_config = config.to_string().replace('<', r"\u003c");

        Self {
            csp: format!(
                "{}frame-ancestors 'self' {parent_origin};",
                if design { DESIGN_CSP } else { HTML_CSP }
            ),
            script: script(None),
            navigation_script: script(link_nonce),
            unavailable_csp: format!(
                "default-src 'none'; script-src 'unsafe-inline'; sandbox allow-scripts allow-same-origin; frame-ancestors {parent_origin};"
            ),
            unavailable_document: format!(
                "<!doctype html><meta charset=utf-8><title>Preview page unavailable</title><script>({FAILURE_BRIDGE})({unavailable_config});</script>"
            ),
        }
    }

    /// A checked ZIP page failed to read. Only the app's script runs here.
    pub(super) fn unavailable(&self) -> (&'static str, Option<&str>, [&[u8]; 3]) {
        (
            "text/html; charset=utf-8",
            Some(&self.unavailable_csp),
            [self.unavailable_document.as_bytes(), &[], &[]],
        )
    }

    /// Send the original bytes around the script without copying the snapshot.
    pub(super) fn prepare<'a>(
        &'a self,
        media_type: &str,
        bytes: &'a [u8],
        iframe_navigation: bool,
    ) -> (Option<&'a str>, [&'a [u8]; 3]) {
        let mime = media_type.split(';').next().unwrap_or_default().trim();
        if mime.eq_ignore_ascii_case("text/html") {
            let (before, after) = bytes.split_at(script_offset(bytes));
            let script = if iframe_navigation {
                &self.navigation_script
            } else {
                &self.script
            };
            (Some(&self.csp), [before, script.as_bytes(), after])
        } else {
            let csp = ["image/svg+xml", "application/xml", "text/xml"]
                .iter()
                .any(|&passive| mime.eq_ignore_ascii_case(passive))
                .then_some(PASSIVE_DOCUMENT_CSP);
            (csp, [bytes, &[], &[]])
        }
    }
}

fn script_offset(bytes: &[u8]) -> usize {
    // Keep the BOM, doctype, and explicit root/head tags ahead of the script so
    // the browser preserves the report's document mode and element attributes.
    let mut offset = if bytes.starts_with(b"\xEF\xBB\xBF") {
        3
    } else {
        0
    };
    let next = skip_preamble(&bytes[offset..]);
    if let Some(tail) = tag_tail(next, b"<!doctype")
        && let Some(end) = tail.iter().position(|&byte| byte == b'>')
    {
        // The first > ends a doctype even inside a quoted identifier.
        offset = bytes.len() - tail.len() + end + 1;
    }
    for tag in [b"<html".as_slice(), b"<head"] {
        let next = skip_preamble(&bytes[offset..]);
        if let Some(length) = tag_length(next, tag) {
            offset = bytes.len() - next.len() + length;
        }
    }
    offset
}

fn html_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\x09' | b'\x0A' | b'\x0C' | b'\x0D')
}

fn skip_space(bytes: &[u8]) -> &[u8] {
    let first = bytes
        .iter()
        .position(|&byte| !html_space(byte))
        .unwrap_or(bytes.len());
    &bytes[first..]
}

fn skip_preamble(mut bytes: &[u8]) -> &[u8] {
    loop {
        bytes = skip_space(bytes);
        let Some(comment) = bytes.strip_prefix(b"<!--") else {
            return bytes;
        };
        // HTML tokenization also closes empty comments at <!--> and <!--->,
        // and closes a comment ending in --!>.
        let after = comment
            .strip_prefix(b">")
            .or_else(|| comment.strip_prefix(b"->"))
            .or_else(|| {
                comment.iter().enumerate().find_map(|(index, &byte)| {
                    (byte == b'>'
                        && (comment[..index].ends_with(b"--")
                            || comment[..index].ends_with(b"--!")))
                    .then_some(&comment[index + 1..])
                })
            });
        let Some(after) = after else {
            return bytes;
        };
        bytes = after;
    }
}

fn tag_tail<'a>(bytes: &'a [u8], tag: &[u8]) -> Option<&'a [u8]> {
    let (prefix, tail) = bytes.split_at_checked(tag.len())?;
    (prefix.eq_ignore_ascii_case(tag)
        && tail
            .first()
            .is_some_and(|&next| html_space(next) || next == b'>'))
    .then_some(tail)
}

fn tag_length(bytes: &[u8], tag: &[u8]) -> Option<usize> {
    let mut tail = tag_tail(bytes, tag)?;
    loop {
        tail = skip_space(tail);
        match tail {
            [b'>', ..] => return Some(bytes.len() - tail.len() + 1),
            [b'/', b'>', ..] => return Some(bytes.len() - tail.len() + 2),
            _ => {}
        }

        // Skip only well-formed attributes. Treating a quote in a name or
        // unquoted value as an opening delimiter could skip an authored tag.
        let name_end = tail.iter().position(|&byte| {
            html_space(byte) || matches!(byte, b'=' | b'/' | b'>' | b'<' | b'"' | b'\'' | b'\0')
        })?;
        let (name, after_name) = tail.split_at(name_end);
        if name.is_empty() {
            return None;
        }
        tail = after_name;
        if let Some(value) = skip_space(tail).strip_prefix(b"=") {
            tail = after_attribute_value(skip_space(value))?;
        }
    }
}

fn after_attribute_value(bytes: &[u8]) -> Option<&[u8]> {
    if let [quote @ (b'\'' | b'"'), value @ ..] = bytes {
        let end = value.iter().position(|byte| byte == quote)?;
        let tail = &value[end + 1..];
        return tail
            .first()
            .is_some_and(|&next| html_space(next) || matches!(next, b'/' | b'>'))
            .then_some(tail);
    }

    let end = bytes
        .iter()
        .position(|&byte| html_space(byte) || byte == b'>')?;
    let (value, tail) = bytes.split_at(end);
    (!value.is_empty()
        && !value
            .iter()
            .any(|byte| matches!(byte, b'<' | b'=' | b'"' | b'\'' | b'`' | b'\0')))
    .then_some(tail)
}

#[cfg(test)]
mod tests {
    use super::HtmlResponse;

    #[test]
    fn the_html_bridge_preserves_the_document_preamble_and_explicit_head() {
        let preamble =
            "\u{feff}<!-- header -->\n<!DOCTYPE html>\n<html lang='en'><head data-test=\">\">";
        let body = "<meta charset=utf-8></head><body>Original report</body></html>";
        let original = format!("{preamble}{body}");
        let response =
            HtmlResponse::new("tauri://localhost", "token", "session-nonce", "link-nonce");

        let (csp, parts) = response.prepare("text/html; charset=utf-8", original.as_bytes(), true);
        let rendered = String::from_utf8(parts.concat()).unwrap();
        let script = rendered
            .strip_prefix(preamble)
            .unwrap()
            .strip_suffix(body)
            .unwrap();

        assert!(script.starts_with("<script>document.currentScript?.remove();"));
        assert!(script.ends_with("</script>"));
        assert!(script.contains("\"parentOrigin\":\"tauri://localhost\""));
        assert!(script.contains("\"nonce\":\"session-nonce\""));
        assert!(script.contains("\"linkNonce\":\"link-nonce\""));
        assert!(
            csp.unwrap()
                .contains("frame-ancestors 'self' tauri://localhost;")
        );
    }

    #[test]
    fn the_html_bridge_keeps_the_doctype_after_abrupt_comment_endings() {
        let response =
            HtmlResponse::new("tauri://localhost", "token", "session-nonce", "link-nonce");
        for comment in ["<!-->", "<!--->", "<!-- header --!>"] {
            let doctype = format!("{comment}<!doctype html>");
            let body = "<p>Original report";
            let original = format!("{doctype}{body}");
            let (_, parts) = response.prepare("text/html", original.as_bytes(), false);
            assert_eq!(parts[0], doctype.as_bytes());
            assert!(parts[1].starts_with(b"<script>"));
            assert_eq!(parts[2], body.as_bytes());
        }
    }

    #[test]
    fn the_html_bridge_stops_at_the_last_recognized_preamble_tag() {
        let response =
            HtmlResponse::new("tauri://localhost", "token", "session-nonce", "link-nonce");
        for preamble in [
            "<!doctype html><html>",
            "<!doctype html SYSTEM 'news><html>",
        ] {
            let body = "<head data-publisher=O'Reilly><title>News</title>";
            let original = format!("{preamble}{body}");
            let (_, parts) = response.prepare("text/html", original.as_bytes(), true);
            assert_eq!(parts[0], preamble.as_bytes());
            assert_eq!(parts[2], body.as_bytes());
        }
    }

    #[test]
    fn non_html_responses_keep_their_original_bytes() {
        let response =
            HtmlResponse::new("tauri://localhost", "token", "session-nonce", "link-nonce");
        let asset = b"\x89PNG\x00\xffsynthetic asset";
        for media_type in [
            "application/javascript",
            "text/css",
            "image/png",
            "font/woff2",
        ] {
            let (csp, parts) = response.prepare(media_type, asset, true);
            assert_eq!(parts.concat(), asset);
            assert!(csp.is_none());
        }
        for media_type in ["image/svg+xml", "application/xml", "text/xml"] {
            let (csp, parts) = response.prepare(media_type, asset, true);
            assert_eq!(parts.concat(), asset);
            assert!(csp.unwrap().contains("sandbox;"));
        }
    }

    #[test]
    fn a_design_page_reaches_no_other_host_and_offers_no_external_link() {
        let page = HtmlResponse::design("tauri://localhost", "token", "nonce");
        let (csp, parts) = page.prepare("text/html", b"<p>pay</p>", true);
        let script = String::from_utf8_lossy(parts[1]);
        assert!(!csp.unwrap_or_default().contains("https:"));
        assert!(script.contains("\"linkNonce\":null"));
        assert!(script.contains("\"destinations\":true"));
    }
}
