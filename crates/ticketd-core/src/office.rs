//! Reading Office files: DOCX pages, XLSX and CSV workbooks, and PPTX decks.
//!
//! The files are untrusted. Only the zip entries a viewer draws are read, each under a byte
//! limit; XML is bounded in size, node count and depth; a document type declaration is
//! refused; external relationships are never followed; and macros are never read. A file
//! outside those limits is `Unreadable`, and the person is offered the original.

mod docx;
mod format;
mod package;
mod pptx;
mod xlsx;

use serde::Serialize;

use crate::{ArtifactMember, Error, Workspace};

pub use docx::WordPage;
pub use pptx::{
    Deck, DeckCrop, DeckFill, DeckLine, DeckParagraph, DeckPicture, DeckRun, DeckShape, DeckSlide,
    DeckStop, DeckText,
};
pub use xlsx::Sheet;

/// The largest file a viewer reads.
pub(crate) const FILE_BYTES: u64 = 50 * 1024 * 1024;

/// A file a viewer cannot read, and why in words a person can act on.
#[derive(Debug)]
pub(crate) struct Unreadable(pub &'static str);

/// What a Spreadsheet member holds.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SpreadsheetContent {
    Workbook {
        sheets: Vec<Sheet>,
    },
    /// A comma, semicolon or tab separated file, as written.
    Text {
        text: String,
    },
    Unreadable {
        reason: String,
    },
}

/// What a Presentation member holds.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PresentationContent {
    Deck { deck: Deck },
    Unreadable { reason: String },
}

/// Read a DOCX as passive page content. No document markup or links reach the viewer.
pub fn read_word(bytes: Vec<u8>) -> Result<WordPage, &'static str> {
    docx::read(bytes).map_err(|Unreadable(reason)| reason)
}

/// Read a spreadsheet from its bytes; the filename says whether it is text or XLSX.
pub fn read_spreadsheet(filename: &str, bytes: Vec<u8>) -> SpreadsheetContent {
    let extension = filename
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase())
        .unwrap_or_default();
    let read = match extension.as_str() {
        "csv" | "tsv" => String::from_utf8(bytes)
            .map(|text| SpreadsheetContent::Text { text })
            .map_err(|_| Unreadable("This file is not UTF-8 text.")),
        "xlsx" | "xlsm" => xlsx::read(bytes).map(|sheets| SpreadsheetContent::Workbook { sheets }),
        _ => Err(Unreadable("ticketd reads XLSX and CSV spreadsheets.")),
    };
    read.unwrap_or_else(|Unreadable(reason)| SpreadsheetContent::Unreadable {
        reason: reason.to_owned(),
    })
}

/// Read a PPTX deck from its bytes.
pub fn read_presentation(filename: &str, bytes: Vec<u8>) -> PresentationContent {
    let lower = filename.to_ascii_lowercase();
    let read = if lower.ends_with(".pptx") || lower.ends_with(".pptm") {
        pptx::read(bytes)
    } else {
        Err(Unreadable("ticketd reads PPTX presentations."))
    };
    match read {
        Ok(deck) => PresentationContent::Deck { deck },
        Err(Unreadable(reason)) => PresentationContent::Unreadable {
            reason: reason.to_owned(),
        },
    }
}

impl Workspace {
    /// The exact stored bytes of one member of one version, or `None` when the file is too
    /// large to read here.
    fn office_member(
        &self,
        id: &str,
        version_id: &str,
        member: &str,
    ) -> Result<(String, Option<Vec<u8>>), Error> {
        let artifact = self.artifact(id, Some(version_id))?;
        let member: &ArtifactMember = artifact
            .version
            .members
            .iter()
            .find(|candidate| candidate.name == member)
            .ok_or_else(|| {
                Error::Artifact(format!("this version has no member named '{member}'"))
            })?;
        if member.size_bytes > FILE_BYTES {
            return Ok((member.filename.clone(), None));
        }
        let mut file = self.open_member(member)?;
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut std::io::Read::take(&mut file, FILE_BYTES), &mut bytes)?;
        Ok((member.filename.clone(), Some(bytes)))
    }

    /// The sheets of a Spreadsheet member, from the exact bytes of that version.
    pub fn artifact_spreadsheet(
        &self,
        id: &str,
        version_id: &str,
        member: &str,
    ) -> Result<SpreadsheetContent, Error> {
        Ok(match self.office_member(id, version_id, member)? {
            (filename, Some(bytes)) => read_spreadsheet(&filename, bytes),
            (_, None) => SpreadsheetContent::Unreadable {
                reason: "This file is too large to show here.".into(),
            },
        })
    }

    /// The slides of a Presentation member, from the exact bytes of that version.
    pub fn artifact_presentation(
        &self,
        id: &str,
        version_id: &str,
        member: &str,
    ) -> Result<PresentationContent, Error> {
        Ok(match self.office_member(id, version_id, member)? {
            (filename, Some(bytes)) => read_presentation(&filename, bytes),
            (_, None) => PresentationContent::Unreadable {
                reason: "This file is too large to show here.".into(),
            },
        })
    }
}
