const HTML_CSP: &str = concat!(
    "default-src 'self' https: data: blob:; ",
    "script-src 'self' https: data: blob: 'unsafe-inline' 'unsafe-eval'; ",
    "style-src 'self' https: data: blob: 'unsafe-inline'; ",
    "frame-src 'self' https: data: blob: about:; ",
    "worker-src blob:; ",
    "object-src 'none'; base-uri 'self'; form-action 'self' https:; ",
    "sandbox allow-scripts allow-same-origin allow-forms allow-modals; ",
);

const PASSIVE_DOCUMENT_CSP: &str = "default-src 'none'; style-src 'unsafe-inline'; sandbox;";
const BRIDGE: &str = include_str!("bridge.js");
const FAILURE_BRIDGE: &str = r#"({ parentOrigin, scope, nonce }) => {
  if (parent === self || parent !== top || !location.pathname.startsWith(scope)) return;
  const path = decodeURIComponent(location.pathname.slice(scope.length));
  parent.postMessage({ type: "page-failed", status: "unavailable", nonce, path }, parentOrigin);
}"#;

pub(super) struct HtmlResponse {
    csp: String,
    script: String,
    unavailable_csp: String,
    unavailable_document: String,
}

impl HtmlResponse {
    pub(super) fn new(parent_origin: &str, token: &str, nonce: &str) -> Self {
        let config = serde_json::json!({
            "parentOrigin": parent_origin,
            "scope": format!("/p/{token}/"),
            "nonce": nonce,
        })
        .to_string()
        .replace('<', r"\u003c");

        Self {
            csp: format!("{HTML_CSP}frame-ancestors 'self' {parent_origin};"),
            script: format!("<script>({BRIDGE})({config});</script>"),
            unavailable_csp: format!(
                "default-src 'none'; script-src 'unsafe-inline'; sandbox allow-scripts allow-same-origin; frame-ancestors {parent_origin};"
            ),
            unavailable_document: format!(
                "<!doctype html><meta charset=utf-8><title>Preview page unavailable</title><script>({FAILURE_BRIDGE})({config});</script>"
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
    ) -> (Option<&'a str>, [&'a [u8]; 3]) {
        let mime = media_type.split(';').next().unwrap_or_default().trim();
        if mime.eq_ignore_ascii_case("text/html") {
            let (before, after) = bytes.split_at(script_offset(bytes));
            (Some(&self.csp), [before, self.script.as_bytes(), after])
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
    for tag in [b"<!doctype".as_slice(), b"<html", b"<head"] {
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

fn skip_preamble(mut bytes: &[u8]) -> &[u8] {
    loop {
        let first = bytes
            .iter()
            .position(|&byte| !html_space(byte))
            .unwrap_or(bytes.len());
        bytes = &bytes[first..];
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

fn tag_length(bytes: &[u8], tag: &[u8]) -> Option<usize> {
    if !bytes.get(..tag.len())?.eq_ignore_ascii_case(tag)
        || !bytes
            .get(tag.len())
            .is_some_and(|&next| html_space(next) || next == b'>')
    {
        return None;
    }

    let mut quote = None;
    for (index, &byte) in bytes.iter().enumerate().skip(tag.len()) {
        match (quote, byte) {
            (Some(delimiter), _) if byte == delimiter => quote = None,
            (None, b'\'' | b'"') => quote = Some(byte),
            (None, b'>') => return Some(index + 1),
            _ => {}
        }
    }
    None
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
        let response = HtmlResponse::new("tauri://localhost", "token", "session-nonce");

        let (csp, parts) = response.prepare("text/html; charset=utf-8", original.as_bytes());
        let rendered = String::from_utf8(parts.concat()).unwrap();
        let script = rendered
            .strip_prefix(preamble)
            .unwrap()
            .strip_suffix(body)
            .unwrap();

        assert!(script.starts_with("<script>"));
        assert!(script.ends_with("</script>"));
        assert!(script.contains("\"parentOrigin\":\"tauri://localhost\""));
        assert!(script.contains("\"nonce\":\"session-nonce\""));
        assert!(
            csp.unwrap()
                .contains("frame-ancestors 'self' tauri://localhost;")
        );
    }

    #[test]
    fn the_html_bridge_keeps_the_doctype_after_abrupt_comment_endings() {
        let response = HtmlResponse::new("tauri://localhost", "token", "session-nonce");
        for comment in ["<!-->", "<!--->", "<!-- header --!>"] {
            let doctype = format!("{comment}<!doctype html>");
            let body = "<p>Original report";
            let original = format!("{doctype}{body}");
            let (_, parts) = response.prepare("text/html", original.as_bytes());
            assert_eq!(parts[0], doctype.as_bytes());
            assert!(parts[1].starts_with(b"<script>"));
            assert_eq!(parts[2], body.as_bytes());
        }
    }

    #[test]
    fn non_html_responses_keep_their_original_bytes() {
        let response = HtmlResponse::new("tauri://localhost", "token", "session-nonce");
        let asset = b"\x89PNG\x00\xffsynthetic asset";
        for media_type in [
            "application/javascript",
            "text/css",
            "image/png",
            "font/woff2",
        ] {
            let (csp, parts) = response.prepare(media_type, asset);
            assert_eq!(parts.concat(), asset);
            assert!(csp.is_none());
        }
        for media_type in ["image/svg+xml", "application/xml", "text/xml"] {
            let (csp, parts) = response.prepare(media_type, asset);
            assert_eq!(parts.concat(), asset);
            assert!(csp.unwrap().contains("sandbox;"));
        }
    }
}
