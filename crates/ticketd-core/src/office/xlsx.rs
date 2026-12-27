//! The visible sheets of an XLSX workbook, each cell as the file shows it.

use std::collections::HashMap;

use serde::Serialize;

use super::{
    Unreadable, format,
    package::{DAMAGED, Item, Node, PART_BYTES, Package, walk},
};

const SHEETS: usize = 100;
const ROWS: usize = 100_000;
const COLUMNS: usize = 500;
/// Cells across the whole workbook, empty ones included.
const CELLS: usize = 1_000_000;
const STRINGS: usize = 500_000;
/// Text of one cell, in characters.
const CELL_TEXT: usize = 2_000;
/// Text of the whole workbook as sent to the viewer, in bytes.
const TEXT_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
pub struct Sheet {
    /// The workbook's own ID for the sheet, which a rename keeps.
    pub id: u32,
    pub name: String,
    /// Rows from the first one; a row ends at its last cell with a value.
    pub rows: Vec<Vec<String>>,
    /// The sheet goes on past what is shown here.
    pub truncated: bool,
    /// The sheet has charts or pictures, which are not shown.
    pub drawings: bool,
}

struct Budget {
    cells: usize,
    bytes: usize,
}

pub(super) fn read(bytes: Vec<u8>) -> Result<Vec<Sheet>, Unreadable> {
    let mut package = Package::open(bytes)?;
    let workbook = package.xml("xl/workbook.xml")?.ok_or(DAMAGED)?;
    let relationships = package.relationships("xl/workbook.xml")?;
    let date1904 = workbook
        .child("workbookPr")
        .and_then(|properties| properties.attr("date1904"))
        .is_some_and(|value| value == "1" || value == "true");
    let strings = shared_strings(&mut package)?;
    let formats = cell_formats(&mut package)?;

    let listed: Vec<&Node> = workbook
        .child("sheets")
        .ok_or(DAMAGED)?
        .all("sheet")
        .collect();
    let hidden = |node: &Node| matches!(node.attr("state"), Some("hidden" | "veryHidden"));
    let mut budget = Budget {
        cells: CELLS,
        bytes: TEXT_BYTES,
    };
    let mut sheets = Vec::new();
    for node in listed.iter().filter(|node| !hidden(node)).take(SHEETS) {
        let name = node.attr("name").ok_or(DAMAGED)?.to_owned();
        let id = node
            .attr("sheetId")
            .and_then(|id| id.parse().ok())
            .unwrap_or_default();
        let Some(target) = node
            .rel("id")
            .and_then(|id| relationships.get(id))
            .filter(|relationship| relationship.kind == "worksheet")
            .map(|relationship| relationship.target.clone())
        else {
            // A chart sheet has no cells.
            sheets.push(Sheet {
                id,
                name,
                rows: Vec::new(),
                truncated: false,
                drawings: true,
            });
            continue;
        };
        let part = package.part(&target, PART_BYTES)?.ok_or(DAMAGED)?;
        sheets.push(sheet(
            id,
            name,
            &part,
            &strings,
            &formats,
            date1904,
            &mut budget,
        )?);
    }
    if sheets.is_empty() {
        return Err(Unreadable("This workbook has no sheet to show."));
    }
    Ok(sheets)
}

/// The text of a shared or inline string: its runs, without the phonetic guide.
fn rich_text(node: &Node, into: &mut String) {
    for child in &node.children {
        match child.name.as_str() {
            "t" => into.push_str(&child.text),
            "r" => rich_text(child, into),
            _ => {}
        }
    }
}

fn shared_strings(package: &mut Package) -> Result<Vec<String>, Unreadable> {
    let Some(root) = package.xml("xl/sharedStrings.xml")? else {
        return Ok(Vec::new());
    };
    Ok(root
        .all("si")
        .take(STRINGS)
        .map(|item| {
            let mut text = String::new();
            rich_text(item, &mut text);
            // Cut once here: any number of cells may repeat it.
            cut(&mut text);
            text
        })
        .collect())
}

/// Limit the text of one cell. Cutting twice changes nothing more.
fn cut(text: &mut String) {
    if let Some((end, _)) = text.char_indices().nth(CELL_TEXT)
        && text[end..] != *"…"
    {
        text.truncate(end);
        text.push('…');
    }
}

/// The number format code of each cell style index.
fn cell_formats(package: &mut Package) -> Result<Vec<String>, Unreadable> {
    let Some(root) = package.xml("xl/styles.xml")? else {
        return Ok(Vec::new());
    };
    let custom: HashMap<u32, &str> = root
        .child("numFmts")
        .into_iter()
        .flat_map(|formats| formats.all("numFmt"))
        .filter_map(|format| {
            Some((
                format.attr("numFmtId")?.parse().ok()?,
                format.attr("formatCode")?,
            ))
        })
        .collect();
    Ok(root
        .child("cellXfs")
        .into_iter()
        .flat_map(|styles| styles.all("xf"))
        .map(|style| {
            let id = style
                .attr("numFmtId")
                .and_then(|id| id.parse().ok())
                .unwrap_or(0);
            custom
                .get(&id)
                .map_or_else(|| format::builtin(id), |code| *code)
                .to_owned()
        })
        .collect())
}

/// `C7` as (column 2, row 6).
fn position(reference: &str) -> Option<(usize, usize)> {
    let letters = reference.bytes().take_while(u8::is_ascii_uppercase).count();
    if letters == 0 || letters > 3 {
        return None;
    }
    let column = reference[..letters]
        .bytes()
        .fold(0_usize, |n, letter| n * 26 + usize::from(letter - b'A') + 1);
    let row: usize = reference[letters..].parse().ok()?;
    Some((column - 1, row.checked_sub(1)?))
}

#[derive(Default)]
struct Cell {
    at: Option<(usize, usize)>,
    kind: String,
    style: usize,
    value: Option<String>,
    formula: String,
    inline: String,
}

fn sheet(
    id: u32,
    name: String,
    bytes: &[u8],
    strings: &[String],
    formats: &[String],
    date1904: bool,
    budget: &mut Budget,
) -> Result<Sheet, Unreadable> {
    let mut sheet = Sheet {
        id,
        name,
        rows: Vec::new(),
        truncated: false,
        drawings: false,
    };
    let mut path: Vec<String> = Vec::new();
    let mut cell: Option<Cell> = None;
    // Where a cell without a reference goes: after the previous one.
    let (mut row, mut column) = (0_usize, 0_usize);
    let mut next_row = 0_usize;
    walk(bytes, |item| {
        match item {
            Item::Open { node, empty } => {
                match node.name.as_str() {
                    "row" => {
                        row = node
                            .attr("r")
                            .and_then(|r| r.parse::<usize>().ok())
                            .and_then(|r| r.checked_sub(1))
                            .unwrap_or(next_row);
                        next_row = row.saturating_add(1);
                        column = 0;
                    }
                    "c" => {
                        let at = node.attr("r").and_then(position).unwrap_or((column, row));
                        column = at.0.saturating_add(1);
                        if !empty {
                            cell = Some(Cell {
                                at: Some(at),
                                kind: node.attr("t").unwrap_or("n").to_owned(),
                                style: node.attr("s").and_then(|s| s.parse().ok()).unwrap_or(0),
                                ..Cell::default()
                            });
                        }
                    }
                    "v" => {
                        if let Some(cell) = cell.as_mut() {
                            cell.value = Some(String::new());
                        }
                    }
                    "drawing" | "legacyDrawingHF" | "picture" => sheet.drawings = true,
                    _ => {}
                }
                if !empty {
                    path.push(node.name);
                }
            }
            Item::Text(text) => {
                if let Some(cell) = cell.as_mut() {
                    match path.last().map(String::as_str) {
                        Some("v") => cell.value.get_or_insert_default().push_str(&text),
                        Some("f") => cell.formula.push_str(&text),
                        // Inline strings, but not their phonetic guide.
                        Some("t") if !path.iter().any(|name| name == "rPh") => {
                            cell.inline.push_str(&text);
                        }
                        _ => {}
                    }
                }
            }
            Item::Close => {
                if path.pop().as_deref() == Some("c")
                    && let Some(finished) = cell.take()
                {
                    place(&mut sheet, finished, strings, formats, date1904, budget);
                }
            }
        }
        Ok(())
    })?;
    Ok(sheet)
}

fn place(
    sheet: &mut Sheet,
    cell: Cell,
    strings: &[String],
    formats: &[String],
    date1904: bool,
    budget: &mut Budget,
) {
    let value = cell.value.unwrap_or_default();
    let mut text = match cell.kind.as_str() {
        "s" => value
            .parse::<usize>()
            .ok()
            .and_then(|index| strings.get(index))
            .cloned()
            .unwrap_or_default(),
        "inlineStr" => cell.inline,
        "b" => if value == "1" { "TRUE" } else { "FALSE" }.to_owned(),
        "str" | "e" | "d" => value,
        _ => match value.parse::<f64>() {
            Ok(number) if number.is_finite() => format::apply(
                formats.get(cell.style).map_or("General", String::as_str),
                number,
                date1904,
            ),
            _ => value,
        },
    };
    // A formula nothing has calculated yet shows as written, not as an empty cell.
    if text.is_empty() && !cell.formula.is_empty() {
        text = format!("={}", cell.formula);
    }
    let Some((column, row)) = cell.at else {
        return;
    };
    if text.is_empty() {
        return;
    }
    cut(&mut text);
    if row >= ROWS || column >= COLUMNS {
        sheet.truncated = true;
        return;
    }
    let rows = (row + 1).saturating_sub(sheet.rows.len());
    let width = sheet.rows.get(row).map_or(0, Vec::len);
    let cells = rows + (column + 1).saturating_sub(width);
    if cells > budget.cells || text.len() > budget.bytes {
        sheet.truncated = true;
        return;
    }
    budget.cells -= cells;
    budget.bytes -= text.len();
    if row >= sheet.rows.len() {
        sheet.rows.resize_with(row + 1, Vec::new);
    }
    let cells = &mut sheet.rows[row];
    if column >= cells.len() {
        cells.resize(column + 1, String::new());
    }
    cells[column] = text;
}
