use serde_json::{Value, json};

use crate::ProviderDetail;
use crate::step_pictures::{DETAIL_FIELD, SessionPictures, StepPicture, StepPictureKind};

/// Read only picture evidence carried by the completed item. Neither a path nor
/// a provider file ID authorizes ticketd to reopen the original.
pub(super) fn evidence(
    item: &Value,
    kind: &str,
    succeeded: bool,
    cache: Option<&SessionPictures>,
) -> Option<(Option<String>, ProviderDetail)> {
    let tool = item["tool"].as_str().unwrap_or_default();
    let content = item["result"]["content"].as_array();
    let is_screenshot = matches!(
        tool,
        "take_screenshot" | "browser_take_screenshot" | "screenshot"
    );
    let picture_kind = match kind {
        "imageView" => StepPictureKind::OpenedImage,
        "imageGeneration" => StepPictureKind::GeneratedImage,
        "mcpToolCall" if is_screenshot => StepPictureKind::Screenshot,
        "mcpToolCall" if content.is_some_and(|parts| parts.iter().any(is_image)) => match tool {
            "view_image" | "open_image" | "read_image" => StepPictureKind::OpenedImage,
            _ => StepPictureKind::ToolImage,
        },
        _ => return None,
    };
    let mut output = None;
    let mut pictures = Vec::new();
    if let Some(cache) = cache.filter(|_| succeeded) {
        match kind {
            "imageView" => pictures.push(StepPicture::unverified_file(picture_kind)),
            "imageGeneration" => {
                let data = item["result"].as_str().filter(|data| !data.is_empty());
                if data.is_none() && (item["savedPath"].is_string() || item["fileId"].is_string()) {
                    pictures.push(StepPicture::unverified_file(picture_kind));
                } else {
                    pictures = cache.record(picture_kind, std::iter::once(data));
                }
            }
            _ => {
                let parts = content.into_iter().flatten().filter(|part| is_image(part));
                pictures = cache.record(
                    picture_kind,
                    parts.map(|part| {
                        (part["mimeType"] == "image/png")
                            .then(|| part["data"].as_str())
                            .flatten()
                    }),
                );
                if pictures.is_empty() {
                    output = Some("Codex did not provide a verified image preview.".to_owned());
                }
            }
        }
    }
    // Don't serialize native picture arguments, results, paths or failure metadata,
    // even when a provider sends them in a start event or an invalid completion.
    let detail = ProviderDetail::new(
        kind,
        &json!({ "type": kind, DETAIL_FIELD: pictures }).to_string(),
    );
    Some((output, detail))
}

fn is_image(part: &Value) -> bool {
    part["type"] == "image"
}
