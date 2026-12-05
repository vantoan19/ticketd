use std::io::Cursor;

use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};

use crate::Error;

/// The stored name of a built-in glyph: snake_case, 1 to 64 characters of `[a-z0-9_]`.
///
/// Any well-formed name is accepted, including ones this version cannot draw, so a device
/// can sync a glyph that a newer version added; the desktop draws a plain tag for them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct TicketTagGlyph(String);

impl TicketTagGlyph {
    pub fn new(name: &str) -> Result<Self, Error> {
        let well_formed = (1..=64).contains(&name.len())
            && name
                .bytes()
                .all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'_'));
        if well_formed {
            Ok(Self(name.into()))
        } else {
            Err(Error::InvalidTicketTagGlyph)
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether a released ticketd could already read this glyph in a synced file.
    pub(crate) fn is_legacy(&self) -> bool {
        matches!(
            self.0.as_str(),
            "bug" | "pen_tool" | "sparkles" | "flask_conical" | "wrench"
        )
    }
}

impl TryFrom<String> for TicketTagGlyph {
    type Error = Error;

    fn try_from(name: String) -> Result<Self, Error> {
        Self::new(&name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TicketTagIcon {
    Builtin {
        glyph: TicketTagGlyph,
    },
    /// A standard-base64 encoded, static PNG thumbnail.
    Image {
        png: String,
    },
}

impl TicketTagIcon {
    /// Validate the thumbnail at the boundary of a Workspace write.
    pub fn validate(&self) -> Result<(), Error> {
        let Self::Image { png } = self else {
            return Ok(());
        };
        const SIDE: u32 = 96;
        const MAX_PNG_BYTES: usize = 48 * 1024;
        if png.len() > MAX_PNG_BYTES.div_ceil(3) * 4 {
            return Err(Error::InvalidTicketTagImage);
        }
        let bytes = STANDARD
            .decode(png)
            .map_err(|_| Error::InvalidTicketTagImage)?;
        let mut decoder =
            png::Decoder::new_with_limits(Cursor::new(bytes), png::Limits { bytes: 256 * 1024 });
        decoder.set_ignore_text_chunk(true);
        decoder.set_ignore_iccp_chunk(true);
        let info = decoder
            .read_header_info()
            .map_err(|_| Error::InvalidTicketTagImage)?;
        if info.width > SIDE || info.height > SIDE {
            return Err(Error::InvalidTicketTagImage);
        }
        let mut reader = decoder
            .read_info()
            .map_err(|_| Error::InvalidTicketTagImage)?;
        if reader.info().animation_control.is_some() {
            return Err(Error::InvalidTicketTagImage);
        }
        let size = reader
            .output_buffer_size()
            .ok_or(Error::InvalidTicketTagImage)?;
        reader
            .next_frame(&mut vec![0; size])
            .map_err(|_| Error::InvalidTicketTagImage)?;
        reader.finish().map_err(|_| Error::InvalidTicketTagImage)
    }
}
