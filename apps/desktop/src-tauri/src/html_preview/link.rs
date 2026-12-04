pub(super) fn preview_link(target: &str) -> Option<tauri::Url> {
    if target.len() > 8192
        || target.contains('\\')
        || target
            .chars()
            .any(|ch| ch.is_control() || ch.is_whitespace())
        || target.as_bytes().iter().enumerate().any(|(index, byte)| {
            *byte == b'%'
                && !target
                    .as_bytes()
                    .get(index + 1..index + 3)
                    .is_some_and(|digits| digits.iter().all(u8::is_ascii_hexdigit))
        })
    {
        return None;
    }

    let (_, suffix) = target.split_once(':')?;
    let url = tauri::Url::parse(target).ok()?;
    // The trusted confirmation shows the exact destination passed to the opener.
    if url.as_str() != target {
        return None;
    }
    let allowed = match url.scheme() {
        "https" => {
            suffix
                .strip_prefix("//")
                .is_some_and(|authority| !authority.starts_with('/'))
                && url.has_host()
                && url.username().is_empty()
                && url.password().is_none()
        }
        "mailto" => {
            url.cannot_be_a_base()
                && (!url.path().is_empty() || url.query().is_some_and(|query| !query.is_empty()))
        }
        _ => false,
    };
    allowed.then_some(url)
}

#[cfg(test)]
mod tests {
    use super::preview_link;

    #[test]
    fn external_preview_links_require_the_serialized_destination() {
        for (original, confirmed) in [
            (
                "HTTPS://Example.test:443/group/../report",
                "https://example.test/report",
            ),
            (
                "https://café.test/résumé",
                "https://xn--caf-dma.test/r%C3%A9sum%C3%A9",
            ),
            (
                "MAILTO:reader@example.test?subject=Résumé",
                "mailto:reader@example.test?subject=R%C3%A9sum%C3%A9",
            ),
        ] {
            assert!(
                preview_link(original).is_none(),
                "accepted an unnormalized destination: {original}"
            );
            assert_eq!(
                preview_link(confirmed).as_ref().map(tauri::Url::as_str),
                Some(confirmed)
            );
        }
    }

    #[test]
    fn external_preview_links_accept_only_valid_https_and_mailto_targets() {
        for url in [
            "https://example.test/reference?view=all#report",
            "mailto:reader@example.test?subject=Report",
            "mailto:?subject=Report",
        ] {
            assert_eq!(
                preview_link(url).as_ref().map(tauri::Url::as_str),
                Some(url)
            );
        }

        for url in [
            "",
            "example.test",
            "http://example.test/reference",
            "javascript:void(0)",
            "tauri://localhost",
            "file:///synthetic",
            "https:",
            "https:example.test",
            "https:///example.test",
            "https://user:password@example.test",
            "https://example.test:invalid",
            "https://exa mple.test/",
            "https://example.test/%not-escaped",
            " https://example.test/",
            "mail\tto:reader@example.test",
            "mailto:",
            "mailto://example.test",
        ] {
            assert!(preview_link(url).is_none(), "accepted {url}");
        }
    }
}
