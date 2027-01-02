//! Owns temporary Step pictures for live Harness sessions.

use std::collections::{HashMap, VecDeque};
use std::io::Cursor;
use std::num::NonZeroU16;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use image::codecs::png::PngDecoder;
use image::{DynamicImage, ImageDecoder, ImageFormat, Limits};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use ticketd_core::chat_turn_screenshots::{TurnScreenshot, TurnScreenshotStep, turn_screenshots};
use ticketd_core::{ChatFilePreviewReceipt, ChatFileRefreshError, ChatTool, ChatToolState};

use crate::{FileTargets, StepAction, StepOutcomeOverride, ToolEvidence, read_tool_steps};
use uuid::Uuid;

const MAX_ENCODED_BYTES: usize = 4 * 1024 * 1024;
const MAX_CACHED_BYTES: usize = 24 * 1024 * 1024;
const MAX_CACHED_PICTURES: usize = 200;
const MAX_RESULT_PICTURES: usize = 16;
const MAX_DIMENSION: u32 = 4096;
const MAX_PIXELS: u32 = 8 * 1024 * 1024;
const MAX_CAPTURE_TIME_MS: u64 = 8_640_000_000_000_000;
// At most twice the width of an ordinary inline tile for a typical wide screenshot.
const THUMBNAIL_EDGE: u32 = 600;
pub(crate) const DETAIL_FIELD: &str = "ticketd_step_pictures";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepPictureKind {
    Screenshot,
    OpenedImage,
    GeneratedImage,
    ToolImage,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepPictureSource {
    #[default]
    Inline,
    VerifiedFile,
    UnverifiedFile,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepPicture {
    pub id: String,
    pub kind: StepPictureKind,
    pub width: Option<u32>,
    pub height: Option<u32>,
    #[serde(default)]
    pub source: StepPictureSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capture: Option<StepPictureCapture>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepPictureCapture {
    #[serde(skip_serializing_if = "Option::is_none")]
    page_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    viewport: Option<StepPictureViewport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    captured_at_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    theme: Option<StepPictureTheme>,
}

impl StepPicture {
    pub(crate) fn set_capture(&mut self, value: &Value) {
        self.capture = StepPictureCapture::deserialize(value)
            .ok()
            .filter(|capture| {
                capture
                    .captured_at_ms
                    .is_none_or(|ms| ms <= MAX_CAPTURE_TIME_MS)
                    && capture.page_id.as_ref().is_none_or(|page| {
                        Uuid::parse_str(page).is_ok_and(|id| id.to_string() == *page)
                    })
            });
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct StepPictureViewport {
    width: NonZeroU16,
    height: NonZeroU16,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum StepPictureTheme {
    Light,
    Dark,
}

/// Saved records carry safe metadata and an opaque instance-local ID.
pub fn read_step_pictures(input: &str) -> Vec<StepPicture> {
    if !input.contains(DETAIL_FIELD) {
        return Vec::new();
    }
    #[derive(Deserialize)]
    struct Detail {
        ticketd_step_pictures: Vec<Value>,
    }
    serde_json::from_str::<Detail>(input).map_or_else(
        |_| Vec::new(),
        |detail| {
            detail
                .ticketd_step_pictures
                .into_iter()
                .take(MAX_RESULT_PICTURES)
                .filter_map(|mut value| {
                    let capture = value.as_object_mut()?.remove("capture");
                    let mut picture: StepPicture = serde_json::from_value(value).ok()?;
                    if picture.kind == StepPictureKind::Screenshot
                        && let Some(capture) = capture.as_ref()
                    {
                        picture.set_capture(capture);
                    }
                    Some(picture)
                })
                .filter(|picture| {
                    Uuid::parse_str(&picture.id).is_ok_and(|id| id.to_string() == picture.id)
                        && match (picture.width, picture.height) {
                            (Some(width), Some(height)) => {
                                picture.source != StepPictureSource::UnverifiedFile
                                    && (1..=MAX_DIMENSION).contains(&width)
                                    && (1..=MAX_DIMENSION).contains(&height)
                                    && width * height <= MAX_PIXELS
                            }
                            (None, None) => true,
                            _ => false,
                        }
                })
                .collect()
        },
    )
}

impl StepPicture {
    pub(crate) fn unverified_file(kind: StepPictureKind) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            kind,
            width: None,
            height: None,
            source: StepPictureSource::UnverifiedFile,
            capture: None,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct TurnScreenshotView {
    pub pictures: Vec<StepPicture>,
    pub before: Option<StepPicture>,
    pub after: StepPicture,
    pub changed_since: usize,
}

/// Translate typed Harness evidence for the core policy. No file bytes are read here.
pub fn read_turn_screenshots(
    harness: &str,
    folder: &str,
    tools: &[ChatTool],
) -> Option<TurnScreenshotView> {
    let mut pictures = HashMap::new();
    let mut steps = Vec::new();
    for tool in tools {
        let completed = tool.state == ChatToolState::Completed;
        let mut step = TurnScreenshotStep::default();
        if completed {
            for picture in read_step_pictures(&tool.input)
                .into_iter()
                .filter(|picture| picture.kind == StepPictureKind::Screenshot)
            {
                let capture = picture.capture.as_ref();
                step.screenshots.push(TurnScreenshot {
                    id: picture.id.clone(),
                    observed: picture.width.is_some() && picture.height.is_some(),
                    page_id: capture.and_then(|capture| capture.page_id.clone()),
                    viewport: capture.and_then(|capture| {
                        let viewport = capture.viewport.as_ref()?;
                        Some([viewport.width.get(), viewport.height.get()])
                    }),
                    theme: capture.and_then(|capture| match capture.theme.as_ref()? {
                        StepPictureTheme::Light => Some("light".to_owned()),
                        StepPictureTheme::Dark => Some("dark".to_owned()),
                    }),
                    captured_at_ms: capture
                        .and_then(|capture| i64::try_from(capture.captured_at_ms?).ok()),
                });
                pictures.entry(picture.id.clone()).or_insert(picture);
            }
        }
        let (started_at, _) = TurnScreenshotStep::edit_time(tool.started_at.as_deref(), None);
        step.started_at = started_at;
        for action in read_tool_steps(
            harness,
            ToolEvidence {
                name: &tool.name,
                input: &tool.input,
                output: tool.output.as_deref(),
                state: tool.state,
                working_directory: folder,
            },
        ) {
            if action.outcome == Some(StepOutcomeOverride::Declined)
                || (!completed && action.outcome != Some(StepOutcomeOverride::Completed))
                || action
                    .command
                    .as_ref()
                    .and_then(|command| command.exit_code)
                    .is_some_and(|code| code != 0)
            {
                continue;
            }
            let files = match action.action {
                StepAction::Edit {
                    targets: FileTargets::Paths(files),
                    ..
                }
                | StepAction::Create {
                    targets: FileTargets::Paths(files),
                    ..
                }
                | StepAction::Delete { paths: files, .. } => files,
                _ => continue,
            };
            if !files.is_empty() {
                // An unknown duration in any reported edit leaves this call's end unknown.
                let (_, end) = TurnScreenshotStep::edit_time(
                    tool.started_at.as_deref(),
                    action
                        .command
                        .as_ref()
                        .and_then(|command| command.duration_ms),
                );
                step.ended_at = if step.edited_files.is_empty() {
                    end
                } else {
                    step.ended_at.zip(end).map(|(left, right)| left.max(right))
                };
                step.edited_files.extend(files.into_iter().map(|path| {
                    let folder = action
                        .command
                        .as_ref()
                        .and_then(|command| command.working_directory.as_deref())
                        .unwrap_or(folder);
                    ticketd_core::chat_changes::absolute(&path, folder)
                }));
            }
        }
        steps.push(step);
    }
    let report = turn_screenshots(folder, &steps)?;
    let before = report
        .before
        .as_ref()
        .and_then(|id| pictures.get(id))
        .cloned();
    let after = pictures.get(&report.after)?.clone();
    Some(TurnScreenshotView {
        pictures: report
            .pictures
            .into_iter()
            .filter_map(|id| pictures.remove(&id))
            .collect(),
        before,
        after,
        changed_since: report.changed_since,
    })
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum StepPictureAvailability {
    Available(String),
    Lost { id: String, status: StepPictureLoss },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StepPictureLoss {
    Gone,
    Changed,
    Unavailable,
}

#[derive(Clone, Default)]
pub(super) struct Pictures(Arc<Mutex<Cache>>);

impl std::fmt::Debug for Pictures {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Pictures")
    }
}

#[derive(Default)]
struct Cache {
    items: VecDeque<Entry>,
    bytes: usize,
}

struct Entry {
    session: Uuid,
    chat_id: String,
    id: String,
    source: PictureContent,
}

enum PictureContent {
    Inline(DecodedPicture),
    Local(Arc<ChatFilePreviewReceipt>),
    Lost(StepPictureLoss),
}

impl Entry {
    fn bytes(&self) -> usize {
        match &self.source {
            PictureContent::Inline(decoded) => {
                decoded.png.len() + decoded.thumbnail.as_ref().map_or(0, Vec::len)
            }
            PictureContent::Local(_) | PictureContent::Lost(_) => 0,
        }
    }
}

pub(super) struct SessionPictures {
    pictures: Pictures,
    chat_id: String,
    session: Uuid,
    execution_folder: Option<PathBuf>,
}

impl std::fmt::Debug for SessionPictures {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("SessionPictures")
    }
}

impl Pictures {
    pub(super) fn session(&self, chat_id: String) -> SessionPictures {
        SessionPictures {
            pictures: self.clone(),
            chat_id,
            session: Uuid::new_v4(),
            execution_folder: None,
        }
    }

    pub(super) fn read(&self, chat_id: &str, id: &str, original: bool) -> Option<Vec<u8>> {
        let receipt = {
            let cache = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            let entry = cache
                .items
                .iter()
                .find(|entry| entry.chat_id == chat_id && entry.id == id)?;
            match &entry.source {
                PictureContent::Inline(decoded) => {
                    return Some(if original {
                        decoded.png.clone()
                    } else {
                        decoded.thumbnail.as_ref().unwrap_or(&decoded.png).clone()
                    });
                }
                PictureContent::Local(receipt) => receipt.clone(),
                PictureContent::Lost(_) => return None,
            }
        };
        let bytes = self.read_local(id, &receipt).ok()?;
        if original {
            return Some(bytes);
        }
        let decoded = decode_png(bytes)?;
        Some(decoded.thumbnail.unwrap_or(decoded.png))
    }

    pub(super) fn available(&self, chat_id: &str) -> Vec<StepPictureAvailability> {
        use StepPictureAvailability::{Available, Lost};
        let entries: Vec<_> = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .items
            .iter()
            .filter(|entry| entry.chat_id == chat_id)
            .map(|entry| {
                let source = match &entry.source {
                    PictureContent::Inline(_) => Ok(None),
                    PictureContent::Local(receipt) => Ok(Some(receipt.clone())),
                    PictureContent::Lost(status) => Err(*status),
                };
                (entry.id.clone(), source)
            })
            .collect();
        entries
            .into_iter()
            .map(|(id, source)| {
                match source.and_then(|receipt| {
                    if let Some(receipt) = receipt {
                        self.read_local(&id, &receipt)?;
                    }
                    Ok(())
                }) {
                    Ok(()) => Available(id),
                    Err(status) => Lost { id, status },
                }
            })
            .collect()
    }

    fn read_local(
        &self,
        id: &str,
        receipt: &ChatFilePreviewReceipt,
    ) -> Result<Vec<u8>, StepPictureLoss> {
        let result = receipt
            .read_unchanged_checked()
            .map_err(|error| match error {
                ChatFileRefreshError::Gone => StepPictureLoss::Gone,
                ChatFileRefreshError::Changed | ChatFileRefreshError::Replaced => {
                    StepPictureLoss::Changed
                }
                ChatFileRefreshError::Unavailable(_) => StepPictureLoss::Unavailable,
            });
        let mut cache = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        // Session shutdown or eviction can revoke the grant during the read.
        let entry = cache
            .items
            .iter_mut()
            .find(|entry| entry.id == id)
            .ok_or(StepPictureLoss::Unavailable)?;
        if let PictureContent::Lost(status) = entry.source {
            return Err(status);
        }
        if let Err(status) = result {
            entry.source = PictureContent::Lost(status);
        }
        result
    }
}

impl Drop for SessionPictures {
    fn drop(&mut self) {
        self.clear();
    }
}

impl SessionPictures {
    pub(super) fn in_folder(mut self, folder: PathBuf) -> Self {
        self.execution_folder = Some(folder);
        self
    }

    pub(super) fn clear(&self) {
        let mut cache = self
            .pictures
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        cache.items.retain(|entry| entry.session != self.session);
        cache.bytes = cache.items.iter().map(Entry::bytes).sum();
    }

    pub(super) fn record_native_file(
        &self,
        kind: StepPictureKind,
        data: Option<&str>,
        path: &Path,
    ) -> Vec<StepPicture> {
        let decoded = data
            .filter(|data| data.len() <= MAX_ENCODED_BYTES)
            .and_then(decode);
        let Some(decoded) = decoded else {
            return vec![StepPicture::unverified_file(kind)];
        };
        let id = Uuid::new_v4().to_string();
        let (width, height) = decoded.dimensions;
        let receipt = self
            .execution_folder
            .as_deref()
            .filter(|_| path.is_absolute())
            .and_then(|folder| {
                ChatFilePreviewReceipt::capture_matching(folder, path, &decoded.png)
            });
        let (source, content) = match receipt {
            Some(receipt) => (
                StepPictureSource::VerifiedFile,
                PictureContent::Local(Arc::new(receipt)),
            ),
            None => (StepPictureSource::Inline, PictureContent::Inline(decoded)),
        };
        self.store(id.clone(), content);
        vec![StepPicture {
            id,
            kind,
            width: Some(width),
            height: Some(height),
            source,
            capture: None,
        }]
    }

    fn store(&self, id: String, source: PictureContent) {
        let entry = Entry {
            session: self.session,
            chat_id: self.chat_id.clone(),
            id,
            source,
        };
        let mut cache = self
            .pictures
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let bytes = entry.bytes();
        while cache.bytes + bytes > MAX_CACHED_BYTES || cache.items.len() >= MAX_CACHED_PICTURES {
            let Some(oldest) = cache.items.pop_front() else {
                return;
            };
            cache.bytes -= oldest.bytes();
        }
        cache.items.push_back(entry);
        cache.bytes += bytes;
    }

    pub(super) fn record<'a>(
        &self,
        kind: StepPictureKind,
        inputs: impl DoubleEndedIterator<Item = Option<&'a str>>,
    ) -> Vec<StepPicture> {
        let inputs = inputs.rev().take(MAX_RESULT_PICTURES).collect::<Vec<_>>();
        let mut remaining = MAX_ENCODED_BYTES;
        inputs
            .into_iter()
            .rev()
            .map(|input| {
                let id = Uuid::new_v4().to_string();
                let dimensions = input.and_then(|data| {
                    remaining = remaining.checked_sub(data.len())?;
                    let decoded = decode(data)?;
                    let dimensions = decoded.dimensions;
                    self.store(id.clone(), PictureContent::Inline(decoded));
                    Some(dimensions)
                });
                StepPicture {
                    id,
                    kind,
                    width: dimensions.map(|(width, _)| width),
                    height: dimensions.map(|(_, height)| height),
                    source: StepPictureSource::Inline,
                    capture: None,
                }
            })
            .collect()
    }
}

struct DecodedPicture {
    png: Vec<u8>,
    thumbnail: Option<Vec<u8>>,
    dimensions: (u32, u32),
}

fn decode(data: &str) -> Option<DecodedPicture> {
    decode_png(STANDARD.decode(data).ok()?)
}

fn decode_image(png: &[u8]) -> Option<DynamicImage> {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_DIMENSION);
    limits.max_image_height = Some(MAX_DIMENSION);
    limits.max_alloc = Some(64 * 1024 * 1024);
    let decoder = PngDecoder::with_limits(Cursor::new(png), limits).ok()?;
    let (width, height) = decoder.dimensions();
    if width.checked_mul(height)? > MAX_PIXELS || decoder.is_apng().ok()? {
        return None;
    }
    DynamicImage::from_decoder(decoder).ok()
}

fn decode_png(png: Vec<u8>) -> Option<DecodedPicture> {
    let image = decode_image(&png)?;
    let (width, height) = (image.width(), image.height());
    let thumbnail = if width > THUMBNAIL_EDGE || height > THUMBNAIL_EDGE {
        let mut buffer = Cursor::new(Vec::new());
        image
            .thumbnail(THUMBNAIL_EDGE, THUMBNAIL_EDGE)
            .write_to(&mut buffer, ImageFormat::Png)
            .ok()?;
        Some(buffer.into_inner())
    } else {
        None
    };
    Some(DecodedPicture {
        png,
        thumbnail,
        dimensions: (width, height),
    })
}

#[derive(Serialize)]
pub struct PictureComparison {
    pub same: bool,
    /// The pixel rectangle enclosing changes, when the originals have the same dimensions.
    pub region: Option<[u32; 4]>,
}

pub(crate) fn compare_pixels(before: &[u8], after: &[u8]) -> Option<PictureComparison> {
    let mut before = decode_image(before)?;
    let mut after = decode_image(after)?;
    let (width, height) = (before.width(), before.height());
    if (width, height) != (after.width(), after.height()) {
        return Some(PictureComparison {
            same: false,
            region: None,
        });
    }
    if before.color() != after.color() {
        before = DynamicImage::ImageRgba16(before.into_rgba16());
        after = DynamicImage::ImageRgba16(after.into_rgba16());
    }
    let stride = usize::from(before.color().bytes_per_pixel());
    let mut left = width;
    let mut right = 0;
    let mut top = height;
    let mut bottom = 0;
    for (index, (before, after)) in before
        .as_bytes()
        .chunks_exact(stride)
        .zip(after.as_bytes().chunks_exact(stride))
        .enumerate()
    {
        if before != after {
            let index = u32::try_from(index).ok()?;
            let (x, y) = (index % width, index / width);
            left = left.min(x);
            right = right.max(x);
            top = top.min(y);
            bottom = bottom.max(y);
        }
    }
    let same = left == width;
    Some(PictureComparison {
        same,
        region: (!same).then(|| [left, top, right - left + 1, bottom - top + 1]),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turn_screenshot_view_reads_codex_steps_and_keeps_the_report_order() {
        let tool = |position, name: &str, input: Value| ChatTool {
            id: format!("step-{position}"),
            position,
            turn_id: Some("turn".to_owned()),
            owner: ticketd_core::ChatOwner::Main,
            name: name.to_owned(),
            input: input.to_string(),
            state: ChatToolState::Completed,
            output: None,
            output_truncated: false,
            started_at: None,
        };
        let look = |position, id| {
            tool(
                position,
                "take_screenshot",
                serde_json::json!({
                    "ticketd_step_pictures": [{
                        "id": id, "kind": "screenshot", "width": 640, "height": 360,
                        "capture": {
                            "page_id": "00000000-0000-4000-8000-000000000010",
                            "viewport": {"width": 640, "height": 360}, "theme": "light",
                        },
                    }],
                }),
            )
        };
        let edit = |position, path| {
            tool(
                position,
                "Edit",
                serde_json::json!({
                    "type": "fileChange", "changes": [{"path": path, "kind": {"type": "update"}}],
                }),
            )
        };
        let before = "00000000-0000-4000-8000-000000000001";
        let after = "00000000-0000-4000-8000-000000000002";
        let view = read_turn_screenshots(
            ticketd_core::harnesses::CODEX.key.as_str(),
            "/project",
            &[
                look(1, before),
                edit(2, "app.ts"),
                look(3, after),
                edit(4, "src/new.ts"),
                edit(5, "src/./new.ts"),
            ],
        )
        .unwrap();
        assert_eq!(view.before.unwrap().id, before);
        assert_eq!(view.after.id, after);
        assert_eq!(view.changed_since, 1);
        assert_eq!(
            view.pictures
                .iter()
                .map(|picture| picture.id.as_str())
                .collect::<Vec<_>>(),
            [before, after]
        );
    }

    #[test]
    fn comparison_uses_full_depth_and_pixel_coordinates() {
        let png = |value| {
            let mut image = image::ImageBuffer::from_pixel(2, 2, image::Luma([100u16]));
            image.put_pixel(1, 0, image::Luma([value]));
            let mut output = Cursor::new(Vec::new());
            DynamicImage::ImageLuma16(image)
                .write_to(&mut output, ImageFormat::Png)
                .unwrap();
            output.into_inner()
        };
        let before = png(100);
        let same = compare_pixels(&before, &before).unwrap();
        assert!(same.same);
        assert!(same.region.is_none());
        let changed = compare_pixels(&before, &png(101)).unwrap();
        assert!(!changed.same);
        assert_eq!(changed.region, Some([1, 0, 1, 1]));
        assert!(compare_pixels(&before, b"not a PNG").is_none());
    }

    #[test]
    fn an_older_inline_picture_survives_invalid_neighbor_metadata() {
        let id = "00000000-0000-4000-8000-000000000001";
        let record = serde_json::json!({
            DETAIL_FIELD: [
                {"id": id, "kind":"screenshot", "width":320, "height":200, "source":"file", "path":"../private.png"},
                {"id": "broken", "kind":"opened_image", "width":320, "height":200},
                {"id": id, "kind":"opened_image", "width":320, "height":200}
            ]
        });
        let pictures = read_step_pictures(&record.to_string());
        assert_eq!(pictures.len(), 1);
        assert_eq!(pictures[0].id, id);
        assert_eq!(pictures[0].source, StepPictureSource::Inline);
    }

    #[test]
    fn step_picture_capture_retains_only_typed_metadata() {
        let first = "00000000-0000-4000-8000-000000000001";
        let second = "00000000-0000-4000-8000-000000000002";
        let record = serde_json::json!({
            DETAIL_FIELD: [
                {"id": first, "kind": "screenshot", "capture": {
                    "viewport": {"width": 640, "height": 480}, "captured_at_ms": 123456789,
                    "theme": "dark", "page": "https://example.invalid/?token=secret"
                }},
                {"id": second, "kind": "screenshot", "capture": {
                    "viewport": {"width": 0, "height": 480},
                    "captured_at_ms": "https://example.invalid/?token=secret"
                }}
            ]
        });
        let pictures = read_step_pictures(&record.to_string());
        assert_eq!(pictures.len(), 2);
        assert_eq!(
            serde_json::to_value(&pictures[0]).unwrap()["capture"],
            serde_json::json!({
                "viewport": {"width": 640, "height": 480},
                "captured_at_ms": 123456789, "theme": "dark"
            })
        );
        assert!(pictures[1].capture.is_none());
    }

    #[test]
    fn compressed_preview_memory_is_bounded_and_released_across_ten_synthetic_chats() {
        // Two 1280 × 720 captures per Chat, with gradients and deterministic noise.
        let image = image::RgbImage::from_fn(1280, 720, |x, y| {
            let noise = (x.wrapping_mul(13171) ^ y.wrapping_mul(77213)).rotate_left((x + y) % 32);
            image::Rgb([noise as u8, (noise >> 8) as u8, ((x + y) / 9) as u8])
        });
        let mut png = Cursor::new(Vec::new());
        DynamicImage::ImageRgb8(image)
            .write_to(&mut png, ImageFormat::Png)
            .unwrap();
        let original_bytes = png.get_ref().len();
        let encoded = STANDARD.encode(png.into_inner());
        let pictures = Pictures::default();
        let mut sessions = Vec::new();
        let mut ids = Vec::new();
        let mut peak = 0;
        for index in 0..10 {
            let chat = format!("synthetic-chat-{index}");
            let session = pictures.session(chat.clone());
            let first = session.record(
                StepPictureKind::Screenshot,
                std::iter::once(Some(encoded.as_str())),
            );
            let second = session.record(
                StepPictureKind::Screenshot,
                std::iter::once(Some(encoded.as_str())),
            );
            let original = pictures.read(&chat, &second[0].id, true).unwrap();
            let thumbnail = pictures.read(&chat, &second[0].id, false).unwrap();
            assert_eq!(original.len(), original_bytes);
            assert!(thumbnail.len() < original.len());
            ids.push((chat, first[0].id.clone()));
            sessions.push(session);
            let bytes = pictures.0.lock().unwrap().bytes;
            peak = peak.max(bytes);
            assert!(bytes <= MAX_CACHED_BYTES);
        }
        let evicted = ids
            .iter()
            .filter(|(chat, id)| pictures.read(chat, id, true).is_none())
            .count();
        assert!(evicted > 0);
        for (chat, id) in &ids {
            assert_eq!(
                pictures
                    .available(chat)
                    .contains(&StepPictureAvailability::Available(id.clone())),
                pictures.read(chat, id, false).is_some(),
            );
        }
        drop(sessions);
        let remaining = pictures.0.lock().unwrap().bytes;
        assert_eq!(remaining, 0);
        assert!(
            ids.iter()
                .all(|(chat, _)| pictures.available(chat).is_empty())
        );
        println!(
            "10 synthetic Chats, 20 PNGs, {original_bytes} bytes each, {peak} peak cached bytes, {evicted} first pictures evicted, {remaining} cached bytes after close"
        );
    }
}
