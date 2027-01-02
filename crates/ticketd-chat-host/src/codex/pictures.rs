use std::path::Path;

use serde_json::{Value, json};

use crate::ProviderDetail;
use crate::step_pictures::{DETAIL_FIELD, SessionPictures, StepPicture, StepPictureKind};

/// A completed native generation can bind its original when the result bytes match.
/// Paths from MCP tools and image views never authorize a filesystem read.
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
                if let Some(path) = item["savedPath"]
                    .as_str()
                    .filter(|_| item["status"] == "completed")
                {
                    pictures = cache.record_native_file(picture_kind, data, Path::new(path));
                } else if data.is_none() && item["fileId"].is_string() {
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
                if pictures.is_empty() && is_screenshot {
                    output = Some("Codex did not provide a verified image preview.".to_owned());
                    pictures = cache.record(picture_kind, std::iter::once(None));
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::step_pictures::{
        Pictures, StepPictureAvailability, StepPictureLoss, StepPictureSource, read_step_pictures,
    };
    use base64::{Engine, engine::general_purpose::STANDARD};

    #[test]
    fn codex_step_picture_reopens_only_the_exact_native_generated_file() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("private-generated.png");
        let generation = include_str!("../../tests/fixtures/codex/step_picture.jsonl")
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .map(|mut frame| frame["server"]["params"]["item"].take())
            .find(|item| item["type"] == "imageGeneration")
            .unwrap();
        let data = generation["result"].as_str().unwrap();
        let png = STANDARD.decode(data).unwrap();
        std::fs::write(&path, &png).unwrap();
        let pictures = Pictures::default();
        let session = pictures
            .session("chat".to_owned())
            .in_folder(folder.path().to_owned());
        let project = |item: Value| {
            let (_, detail) = evidence(&item, "imageGeneration", true, Some(&session)).unwrap();
            assert!(!detail.payload().contains("private-generated"));
            assert!(!detail.payload().contains(data));
            read_step_pictures(detail.payload()).remove(0)
        };
        let observed = project(json!({
            "status": "completed", "savedPath": path, "result": data,
        }));
        assert_eq!(observed.source, StepPictureSource::VerifiedFile);
        assert_eq!(observed.kind, StepPictureKind::GeneratedImage);
        assert_eq!(pictures.read("chat", &observed.id, true), Some(png.clone()));
        assert_eq!(pictures.read("other-chat", &observed.id, true), None);
        // The saved Step has no authority to reopen even an unchanged file.
        let restarted = Pictures::default();
        assert_eq!(restarted.read("chat", &observed.id, true), None);
        assert_eq!(std::fs::read(&path).unwrap(), png);

        let path_only = project(json!({ "status": "completed", "savedPath": path }));
        assert_eq!(path_only.source, StepPictureSource::UnverifiedFile);
        assert_eq!(pictures.read("chat", &path_only.id, true), None);

        let renamed = folder.path().join("moved.png");
        std::fs::rename(&path, &renamed).unwrap();
        assert_eq!(pictures.read("chat", &observed.id, true), None);
        assert_eq!(
            pictures.available("chat"),
            vec![StepPictureAvailability::Lost {
                id: observed.id.clone(),
                status: StepPictureLoss::Gone,
            }]
        );
        std::fs::rename(renamed, &path).unwrap();
        assert_eq!(pictures.read("chat", &observed.id, true), None);
        let second = project(json!({ "status": "completed", "savedPath": path, "result": data }));
        let replacement = folder.path().join("replacement.png");
        std::fs::write(&replacement, &png).unwrap();
        std::fs::remove_file(&path).unwrap();
        std::fs::rename(replacement, &path).unwrap();
        assert!(
            pictures
                .available("chat")
                .contains(&StepPictureAvailability::Lost {
                    id: second.id.clone(),
                    status: StepPictureLoss::Changed,
                })
        );
        assert_eq!(pictures.read("chat", &second.id, false), None);
        assert_eq!(pictures.read("chat", &observed.id, true), None);

        std::fs::write(&path, b"unrelated file").unwrap();
        let mismatch = project(json!({
            "status": "completed", "savedPath": path, "result": data,
        }));
        assert_eq!(mismatch.source, StepPictureSource::Inline);
        assert_eq!(pictures.read("chat", &mismatch.id, true), Some(png));
        drop(session);
        assert_eq!(std::fs::read(&path).unwrap(), b"unrelated file");
    }
}
