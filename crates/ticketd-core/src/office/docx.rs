use std::collections::HashMap;

use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Serialize;

use crate::attachment_previews::{bounded_picture_size, classify};

use super::{
    FILE_BYTES, Unreadable,
    package::{DAMAGED, Node, Package, Relationship, TOO_LARGE},
};

const DOCUMENT: &str = "word/document.xml";
const PICTURE_BYTES: u64 = 8 * 1024 * 1024;
const TOTAL_PICTURE_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WordPage {
    blocks: Vec<Block>,
    pictures: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Block {
    Paragraph {
        heading: u8,
        content: Vec<Inline>,
    },
    List {
        ordered: bool,
        items: Vec<Vec<Inline>>,
    },
    Table {
        rows: Vec<Vec<Vec<Inline>>>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Inline {
    Text { text: String },
    Picture { index: usize, alt: String },
}

pub(super) fn read(bytes: Vec<u8>) -> Result<WordPage, Unreadable> {
    if bytes.len() as u64 > FILE_BYTES {
        return Err(TOO_LARGE);
    }
    let mut package = Package::open(bytes)?;
    let document = package.xml(DOCUMENT)?.ok_or(DAMAGED)?;
    let body = document.child("body").ok_or(DAMAGED)?;
    let relationships = package.relationships(DOCUMENT)?;
    let numbering = package.xml("word/numbering.xml")?;
    let lists = numbering
        .as_ref()
        .map(ListFormats::read)
        .unwrap_or_default();
    let styles = package.xml("word/styles.xml")?;
    let styles = styles
        .iter()
        .flat_map(|root| root.all("style"))
        .filter_map(|node| Some((node.rel("styleId")?, node)))
        .collect();
    let mut reader = WordReader {
        package,
        relationships,
        pictures: Vec::new(),
        indices: HashMap::new(),
        picture_bytes: 0,
    };
    let mut blocks = Vec::new();
    let mut previous_list = None;
    for node in contents(body) {
        match node.name.as_str() {
            "p" => {
                let content = reader.inlines(node)?;
                let list = paragraph_list(node, &styles).filter(|&key| lists.format(key) != "none");
                if let Some(list) = list {
                    let ordered = lists.format(list) != "bullet";
                    if previous_list == Some(list)
                        && let Some(Block::List { items, .. }) = blocks.last_mut()
                    {
                        items.push(content);
                    } else {
                        blocks.push(Block::List {
                            ordered,
                            items: vec![content],
                        });
                    }
                } else {
                    blocks.push(Block::Paragraph {
                        heading: heading(node, &styles),
                        content,
                    });
                }
                previous_list = list;
            }
            "tbl" => {
                let mut rows = Vec::new();
                for row in contents(node).filter(|child| child.name == "tr") {
                    let mut cells = Vec::new();
                    for cell in contents(row).filter(|child| child.name == "tc") {
                        let mut content = Vec::new();
                        for paragraph in contents(cell).filter(|child| child.name == "p") {
                            if !content.is_empty() {
                                content.push(newline());
                            }
                            reader.collect(paragraph, &mut content)?;
                        }
                        cells.push(content);
                    }
                    rows.push(cells);
                }
                blocks.push(Block::Table { rows });
                previous_list = None;
            }
            _ => {}
        }
    }
    Ok(WordPage {
        blocks,
        pictures: reader.pictures,
    })
}

// Content controls can wrap blocks, table rows and inline runs. Never include their metadata.
fn contents(node: &Node) -> impl Iterator<Item = &Node> {
    let mut pending: Vec<_> = node.children.iter().rev().collect();
    std::iter::from_fn(move || {
        loop {
            let child = pending.pop()?;
            let wrapped = match child.name.as_str() {
                "sdt" => child.child("sdtContent"),
                "AlternateContent" => child.child("Choice").or_else(|| child.child("Fallback")),
                _ => return Some(child),
            };
            if let Some(wrapped) = wrapped {
                pending.extend(wrapped.children.iter().rev());
            }
        }
    })
}

fn value(node: &Node, key: &str) -> Option<u32> {
    node.rel(key).or_else(|| node.attr(key))?.parse().ok()
}

fn heading(node: &Node, styles: &HashMap<&str, &Node>) -> u8 {
    let props = node.child("pPr");
    let style = props
        .and_then(|props| props.child("pStyle"))
        .and_then(|style| style.rel("val"));
    let style_node = style.and_then(|style| styles.get(style));
    props
        .and_then(|props| props.child("outlineLvl"))
        .or_else(|| style_node?.path(&["pPr", "outlineLvl"]))
        .and_then(|outline| value(outline, "val"))
        .filter(|level| *level < 6)
        .map(|level| level as u8 + 1)
        .or_else(|| {
            style?
                .to_ascii_lowercase()
                .strip_prefix("heading")?
                .trim()
                .parse::<u8>()
                .ok()
                .filter(|level| (1..=6).contains(level))
        })
        .unwrap_or(0)
}

fn paragraph_list(node: &Node, styles: &HashMap<&str, &Node>) -> Option<(u32, u32)> {
    let props = node.child("pPr")?;
    let numbering = props.child("numPr").or_else(|| {
        let style = props.child("pStyle")?.rel("val")?;
        styles.get(style)?.path(&["pPr", "numPr"])
    })?;
    let id = value(numbering.child("numId")?, "val")?;
    let level = numbering
        .child("ilvl")
        .and_then(|node| value(node, "val"))
        .unwrap_or(0);
    (id != 0).then_some((id, level))
}

#[derive(Default)]
struct ListFormats<'a> {
    templates: HashMap<u32, u32>,
    levels: HashMap<(u32, u32), &'a str>,
}

impl<'a> ListFormats<'a> {
    fn read(numbering: &'a Node) -> Self {
        let templates = numbering
            .all("num")
            .filter_map(|node| {
                Some((
                    value(node, "numId")?,
                    value(node.child("abstractNumId")?, "val")?,
                ))
            })
            .collect();
        let levels = numbering
            .all("abstractNum")
            .filter_map(|node| Some((value(node, "abstractNumId")?, node)))
            .flat_map(|(id, template)| {
                template.all("lvl").filter_map(move |level| {
                    Some((
                        (id, value(level, "ilvl")?),
                        level.child("numFmt")?.rel("val")?,
                    ))
                })
            })
            .collect();
        Self { templates, levels }
    }

    fn format(&self, (id, level): (u32, u32)) -> &str {
        self.templates
            .get(&id)
            .and_then(|template| self.levels.get(&(*template, level)))
            .copied()
            .unwrap_or("bullet")
    }
}

fn newline() -> Inline {
    Inline::Text { text: "\n".into() }
}

struct WordReader {
    package: Package,
    relationships: HashMap<String, Relationship>,
    pictures: Vec<String>,
    indices: HashMap<String, Option<usize>>,
    picture_bytes: u64,
}

impl WordReader {
    fn inlines(&mut self, node: &Node) -> Result<Vec<Inline>, Unreadable> {
        let mut content = Vec::new();
        self.collect(node, &mut content)?;
        Ok(content)
    }

    fn collect(&mut self, node: &Node, content: &mut Vec<Inline>) -> Result<(), Unreadable> {
        match node.name.as_str() {
            "t" if !node.text.is_empty() => content.push(Inline::Text {
                text: node.text.clone(),
            }),
            "tab" => content.push(Inline::Text { text: "\t".into() }),
            "br" | "cr" => content.push(newline()),
            "drawing" => {
                let anchor = node.child("inline").or_else(|| node.child("anchor"));
                if let Some(anchor) = anchor
                    && let Some(id) = anchor
                        .path(&["graphic", "graphicData", "pic", "blipFill", "blip"])
                        .and_then(|blip| blip.rel("embed"))
                    && let Some(index) = self.picture(id)?
                {
                    let alt = anchor
                        .child("docPr")
                        .and_then(|props| props.attr("descr").or_else(|| props.attr("name")))
                        .filter(|alt| !alt.is_empty())
                        .unwrap_or("Embedded picture");
                    content.push(Inline::Picture {
                        index,
                        alt: alt.to_owned(),
                    });
                }
            }
            "p" | "r" | "hyperlink" | "smartTag" | "ins" | "fldSimple" => {
                for child in contents(node) {
                    self.collect(child, content)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn picture(&mut self, id: &str) -> Result<Option<usize>, Unreadable> {
        let Some(target) = self
            .relationships
            .get(id)
            .filter(|rel| rel.kind == "image")
            .map(|rel| &rel.target)
        else {
            return Ok(None);
        };
        if let Some(index) = self.indices.get(target) {
            return Ok(*index);
        }
        let bytes = self.package.part(target, PICTURE_BYTES)?;
        let index = bytes.and_then(|bytes| {
            let mime = classify(&bytes[..bytes.len().min(16)])?;
            if !matches!(mime, "image/png" | "image/jpeg") {
                return None;
            }
            bounded_picture_size(&bytes, mime)?;
            self.picture_bytes += bytes.len() as u64;
            if self.picture_bytes > TOTAL_PICTURE_BYTES {
                return None;
            }
            let index = self.pictures.len();
            self.pictures
                .push(format!("data:{mime};base64,{}", STANDARD.encode(bytes)));
            Some(index)
        });
        self.indices.insert(target.to_owned(), index);
        Ok(index)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};

    #[test]
    fn a_word_page_keeps_inert_structure_and_discards_external_resources() {
        let mut file = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let parts = [
            (
                DOCUMENT,
                r#"<w:document xmlns:w="word" xmlns:r="relationships"><w:body><w:sdt><w:sdtPr><w:t>Hidden control properties</w:t></w:sdtPr><w:sdtContent>
                <w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Field report</w:t></w:r></w:p>
                <w:p><w:pPr><w:numPr><w:numId w:val="7"/></w:numPr></w:pPr><w:r><w:t>Read</w:t></w:r></w:p>
                <w:p><w:pPr><w:numPr><w:numId w:val="7"/></w:numPr></w:pPr><w:r><w:t>Verify</w:t></w:r></w:p>
                <w:tbl><w:tr><w:tc><w:p><w:sdt><w:sdtContent><w:r><w:t>Inventory</w:t></w:r></w:sdtContent></w:sdt></w:p></w:tc></w:tr></w:tbl>
                <w:p><w:r><w:drawing><inline><docPr descr="Synthetic photo"/><graphic><graphicData><pic><blipFill><blip r:embed="local"/></blipFill></pic></graphicData></graphic></inline></w:drawing></w:r></w:p>
                <w:p><w:r><w:drawing><inline><graphic><graphicData><pic><blipFill><blip r:embed="remote"/></blipFill></pic></graphicData></graphic></inline></w:drawing></w:r><w:hyperlink r:id="external"><w:r><w:t>Visible words</w:t></w:r></w:hyperlink></w:p>
                <w:altChunk r:id="external"/></w:sdtContent></w:sdt></w:body></w:document>"#,
            ),
            (
                "word/styles.xml",
                r#"<w:styles xmlns:w="word"><w:style w:styleId="Heading1"><w:pPr><w:numPr><w:numId w:val="1"/></w:numPr><w:outlineLvl w:val="0"/></w:pPr></w:style></w:styles>"#,
            ),
            (
                "word/numbering.xml",
                r#"<w:numbering xmlns:w="word"><w:abstractNum w:abstractNumId="3"><w:lvl w:ilvl="0"><w:numFmt w:val="none"/></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="3"/></w:num></w:numbering>"#,
            ),
            (
                "word/_rels/document.xml.rels",
                r#"<Relationships>
                <Relationship Id="local" Type="rels/image" Target="media/picture.png"/>
                <Relationship Id="remote" Type="rels/image" Target="https://example.test/picture.png" TargetMode="External"/>
                <Relationship Id="external" Type="rels/hyperlink" Target="https://example.test" TargetMode="External"/>
                </Relationships>"#,
            ),
        ];
        for (name, xml) in parts {
            file.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            file.write_all(xml.as_bytes()).unwrap();
        }
        file.start_file(
            "word/media/picture.png",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        {
            let mut encoder = png::Encoder::new(&mut file, 1, 1);
            encoder.set_color(png::ColorType::Rgb);
            encoder
                .write_header()
                .unwrap()
                .write_image_data(&[0, 0, 0])
                .unwrap();
        }
        let bytes = file.finish().unwrap().into_inner();
        let page = crate::read_word(bytes).unwrap();
        assert_eq!(
            serde_json::to_value(&page).unwrap()["blocks"],
            serde_json::json!([
                {"kind": "paragraph", "heading": 1, "content": [{"kind": "text", "text": "Field report"}]},
                {"kind": "list", "ordered": false, "items": [[{"kind": "text", "text": "Read"}], [{"kind": "text", "text": "Verify"}]]},
                {"kind": "table", "rows": [[[{"kind": "text", "text": "Inventory"}]]]},
                {"kind": "paragraph", "heading": 0, "content": [{"kind": "picture", "index": 0, "alt": "Synthetic photo"}]},
                {"kind": "paragraph", "heading": 0, "content": [{"kind": "text", "text": "Visible words"}]}
            ])
        );
        assert_eq!(page.pictures.len(), 1);
        assert!(page.pictures[0].starts_with("data:image/png;base64,"));
    }
}
