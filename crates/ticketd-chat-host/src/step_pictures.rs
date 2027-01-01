//! Owns the working bytes of inline Step pictures for live Harness sessions.

use std::collections::VecDeque;
use std::io::Cursor;
use std::sync::{Arc, Mutex, PoisonError};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use image::codecs::png::PngDecoder;
use image::{DynamicImage, ImageDecoder, ImageFormat, Limits};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

const MAX_ENCODED_BYTES: usize = 4 * 1024 * 1024;
const MAX_CACHED_BYTES: usize = 24 * 1024 * 1024;
const MAX_CACHED_PICTURES: usize = 200;
const MAX_RESULT_PICTURES: usize = 16;
const MAX_DIMENSION: u32 = 4096;
const MAX_PIXELS: u32 = 8 * 1024 * 1024;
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
}

/// Saved records carry only the dimensions, kind and an opaque instance-local ID.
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
                .filter_map(|value| serde_json::from_value::<StepPicture>(value).ok())
                .filter(|picture| {
                    Uuid::parse_str(&picture.id).is_ok_and(|id| id.to_string() == picture.id)
                        && match (picture.width, picture.height) {
                            (Some(width), Some(height)) => {
                                picture.source == StepPictureSource::Inline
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
        }
    }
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
    png: Vec<u8>,
    thumbnail: Option<Vec<u8>>,
}

impl Entry {
    fn bytes(&self) -> usize {
        self.png.len() + self.thumbnail.as_ref().map_or(0, Vec::len)
    }
}

pub(super) struct SessionPictures {
    pictures: Pictures,
    chat_id: String,
    session: Uuid,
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
        }
    }

    pub(super) fn read(&self, chat_id: &str, id: &str, original: bool) -> Option<Vec<u8>> {
        let cache = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let entry = cache
            .items
            .iter()
            .find(|entry| entry.chat_id == chat_id && entry.id == id)?;
        Some(if original {
            entry.png.clone()
        } else {
            entry.thumbnail.as_ref().unwrap_or(&entry.png).clone()
        })
    }

    pub(super) fn available(&self, chat_id: &str) -> Vec<String> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .items
            .iter()
            .filter(|entry| entry.chat_id == chat_id)
            .map(|entry| entry.id.clone())
            .collect()
    }
}

impl Drop for SessionPictures {
    fn drop(&mut self) {
        self.clear();
    }
}

impl SessionPictures {
    pub(super) fn clear(&self) {
        let mut cache = self
            .pictures
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        cache.items.retain(|entry| entry.session != self.session);
        cache.bytes = cache.items.iter().map(Entry::bytes).sum();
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
                    let entry = Entry {
                        session: self.session,
                        chat_id: self.chat_id.clone(),
                        id: id.clone(),
                        png: decoded.png,
                        thumbnail: decoded.thumbnail,
                    };
                    let mut cache = self
                        .pictures
                        .0
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner);
                    let bytes = entry.bytes();
                    while cache.bytes + bytes > MAX_CACHED_BYTES
                        || cache.items.len() >= MAX_CACHED_PICTURES
                    {
                        cache.bytes -= cache.items.pop_front()?.bytes();
                    }
                    cache.items.push_back(entry);
                    cache.bytes += bytes;
                    Some(decoded.dimensions)
                });
                StepPicture {
                    id,
                    kind,
                    width: dimensions.map(|(width, _)| width),
                    height: dimensions.map(|(_, height)| height),
                    source: StepPictureSource::Inline,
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
    let png = STANDARD.decode(data).ok()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_DIMENSION);
    limits.max_image_height = Some(MAX_DIMENSION);
    limits.max_alloc = Some(64 * 1024 * 1024);
    let decoder = PngDecoder::with_limits(Cursor::new(&png), limits).ok()?;
    let (width, height) = decoder.dimensions();
    if width.checked_mul(height)? > MAX_PIXELS || decoder.is_apng().ok()? {
        return None;
    }
    let image = DynamicImage::from_decoder(decoder).ok()?;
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

#[cfg(test)]
mod tests {
    use super::*;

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
                pictures.available(chat).contains(id),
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
