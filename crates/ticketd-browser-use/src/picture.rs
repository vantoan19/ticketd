//! A picture of the page for its agent. ticketd takes it on its own session, blacks out in the pixels
//! what the reading would hide, and holds it back when it can't tell where that is. The page isn't changed.

use std::{collections::BTreeSet, io::Cursor, ops::Range};

use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

use crate::{
    line::LineError,
    outline::hidden_ranges,
    page::{Page, SHORTEST_SECRET, secret_fields},
    secrets::names_a_secret,
};

/// What the longer side of a picture may have at most.
pub(crate) const LONGEST_SIDE: f64 = 2000.0;

/// Around a protected place, for what a letter draws beyond its box.
const EDGE: f64 = 2.0;

/// A rectangle in CSS pixels, from the upper left corner of the view.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Area {
    pub left: i64,
    pub top: i64,
    pub right: i64,
    pub bottom: i64,
}

impl Area {
    /// The whole pixels that hold this, with `edge` more on each side.
    pub(crate) fn around(left: f64, top: f64, right: f64, bottom: f64, edge: f64) -> Self {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "places on a page are small"
        )]
        let whole = |it: f64| it as i64;
        Self {
            left: whole((left - edge).floor()),
            top: whole((top - edge).floor()),
            right: whole((right + edge).ceil()),
            bottom: whole((bottom + edge).ceil()),
        }
    }

    pub(crate) fn within(self, (width, height): (i64, i64)) -> Self {
        Self {
            left: self.left.clamp(0, width),
            top: self.top.clamp(0, height),
            right: self.right.clamp(0, width),
            bottom: self.bottom.clamp(0, height),
        }
    }

    pub(crate) fn width(self) -> i64 {
        self.right - self.left
    }

    pub(crate) fn height(self) -> i64 {
        self.bottom - self.top
    }
}

/// What the page shows now, in CSS pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct View {
    /// How far the page is scrolled.
    pub scroll: (i64, i64),
    pub size: (i64, i64),
    pub page: (i64, i64),
}

/// Where the protected places are. A picture counts only when this was the same before and after it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Places {
    pub view: View,
    address: String,
    frames: usize,
    pub areas: Vec<Area>,
}

/// A node that is laid out, with what Chromium drew of it.
struct Shown<'a> {
    node: i64,
    texts: [&'a str; 3],
}

impl Page {
    pub(crate) async fn view(&self) -> Result<View, LineError> {
        let session = self.session()?;
        let metrics = self
            .call(&session, "Page.getLayoutMetrics", json!({}))
            .await?;
        let pair = |of: &str, x: &str, y: &str| {
            let whole = |it: &Value| Area::around(0.0, 0.0, it.as_f64().unwrap_or(0.0), 0.0, 0.0);
            (whole(&metrics[of][x]).right, whole(&metrics[of][y]).right)
        };
        Ok(View {
            scroll: pair("cssVisualViewport", "pageX", "pageY"),
            size: pair("cssVisualViewport", "clientWidth", "clientHeight"),
            page: pair("cssContentSize", "width", "height"),
        })
    }

    /// Finds every place that shows a secret, and adds the secrets of fields to `secrets`. An error means
    /// that some part could not be looked at, or that a frame which runs apart shows something protected.
    pub(crate) async fn places(&self, secrets: &mut BTreeSet<String>) -> Result<Places, LineError> {
        let sessions = self.sessions()?;
        let view = self.view().await?;
        let mut snapshots = Vec::new();
        let mut fields = Vec::new();
        for session in &sessions {
            let snapshot = self
                .call(
                    session,
                    "DOMSnapshot.captureSnapshot",
                    json!({"computedStyles": []}),
                )
                .await?;
            // The same two rules as the reading: by what the field is, and by what its name says.
            let mut found = BTreeSet::new();
            for (node, value) in secret_fields(&snapshot) {
                found.insert(node);
                if value.chars().count() >= SHORTEST_SECRET {
                    secrets.insert(value);
                }
            }
            // What these draw is in the browser's own trees, which the snapshot leaves out.
            let mut drawn = Vec::new();
            for (node, placeholder) in may_hold_a_value(&snapshot) {
                let field = self
                    .call(
                        session,
                        "Accessibility.getPartialAXTree",
                        json!({"backendNodeId": node, "fetchRelatives": false}),
                    )
                    .await?;
                let word = |of: &str| field["nodes"][0][of]["value"].as_str().unwrap_or_default();
                let (name, value) = (word("name"), word("value"));
                if !value.is_empty() && names_a_secret(name) {
                    found.insert(node);
                    if value.chars().count() >= SHORTEST_SECRET {
                        secrets.insert(value.to_owned());
                    }
                }
                drawn.push((node, [name.to_owned(), value.to_owned(), placeholder]));
            }
            fields.push((found, drawn));
            snapshots.push(snapshot);
        }
        let mut areas = Vec::new();
        for ((session, snapshot), (mut found, drawn)) in sessions.iter().zip(&snapshots).zip(fields)
        {
            // Only now, when every secret is known.
            let hides = |text: &String| !hidden_ranges(text, secrets).is_empty();
            found.extend(
                drawn
                    .iter()
                    .filter(|(_, texts)| texts.iter().any(hides))
                    .map(|(node, _)| *node),
            );
            let nodes = showing_secrets(snapshot, &found, secrets);
            // Its places would have to be calculated into the page's.
            if session != &sessions[0] && !nodes.is_empty() {
                return Err(LineError::Refused(
                    "a frame that runs apart shows something protected".to_owned(),
                ));
            }
            for node in nodes {
                let answer = self
                    .call(
                        session,
                        "DOM.getContentQuads",
                        json!({"backendNodeId": node}),
                    )
                    .await?;
                areas.extend(answer["quads"].as_array().into_iter().flatten().map(area));
            }
        }
        areas.sort_unstable();
        let frames = sessions.len()
            + snapshots
                .iter()
                .map(|it| it["documents"].as_array().map_or(0, Vec::len))
                .sum::<usize>();
        let address = self.seen().borrow().address.clone();
        Ok(Places {
            view,
            address,
            frames,
            areas,
        })
    }

    /// A PNG of the view, or of `part` of it at twice the size.
    pub(crate) async fn capture(&self, twice: Option<(Area, View)>) -> Result<Vec<u8>, LineError> {
        let mut params = json!({"format": "png"});
        if let Some((part, view)) = twice {
            params["clip"] = json!({
                "x": part.left + view.scroll.0, "y": part.top + view.scroll.1,
                "width": part.width(), "height": part.height(), "scale": 2,
            });
        }
        let session = self.session()?;
        let answer = self
            .call(&session, "Page.captureScreenshot", params)
            .await?;
        answer["data"]
            .as_str()
            .and_then(|data| STANDARD.decode(data).ok())
            .ok_or_else(|| LineError::Refused("no picture".to_owned()))
    }
}

/// The bounding box of the four corners that Chromium names.
fn area(quad: &Value) -> Area {
    let at = |index: usize| quad[index].as_f64().unwrap_or(0.0);
    let span = |first: usize| {
        let all = [first, first + 2, first + 4, first + 6].map(at);
        all.into_iter()
            .fold((f64::MAX, f64::MIN), |(low, high), it| {
                (low.min(it), high.max(it))
            })
    };
    let ((left, right), (top, bottom)) = (span(0), span(1));
    Area::around(left, top, right, bottom, EDGE)
}

fn word<'a>(snapshot: &'a Value, index: &Value) -> &'a str {
    index
        .as_u64()
        .and_then(|index| snapshot["strings"][usize::try_from(index).ok()?].as_str())
        .unwrap_or_default()
}

fn list(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

/// What a sparse list of the snapshot holds for this node.
fn of_node(list_of: &Value, node: usize) -> &Value {
    let at = list(&list_of["index"]).position(|it| it.as_u64() == u64::try_from(node).ok());
    at.map_or(&Value::Null, |at| &list_of["value"][at])
}

/// Every node of a document that takes room on the page. One without is not drawn.
fn shown<'a>(snapshot: &'a Value, document: &'a Value) -> impl Iterator<Item = Shown<'a>> {
    let (nodes, layout) = (&document["nodes"], &document["layout"]);
    list(&layout["nodeIndex"])
        .enumerate()
        .filter_map(move |(at, index)| {
            let size = |side: usize| layout["bounds"][at][side].as_f64().unwrap_or(0.0);
            if size(2) <= 0.0 || size(3) <= 0.0 {
                return None;
            }
            let index = usize::try_from(index.as_u64()?).ok()?;
            Some(Shown {
                node: nodes["backendNodeId"][index].as_i64()?,
                // As drawn, which can be in capitals, as written, and what a person typed.
                texts: [
                    word(snapshot, &layout["text"][at]),
                    word(snapshot, &nodes["nodeValue"][index]),
                    word(snapshot, of_node(&nodes["inputValue"], index)),
                ],
            })
        })
}

/// The shown nodes that are `found`, or whose text shows a secret, alone or together with the texts
/// around it.
fn showing_secrets(
    snapshot: &Value,
    found: &BTreeSet<i64>,
    secrets: &BTreeSet<String>,
) -> BTreeSet<i64> {
    let mut nodes = BTreeSet::new();
    for document in list(&snapshot["documents"]) {
        let shown: Vec<Shown> = shown(snapshot, document).collect();
        nodes.extend(
            shown
                .iter()
                .filter(|it| {
                    found.contains(&it.node)
                        || it
                            .texts
                            .iter()
                            .any(|text| !hidden_ranges(text, secrets).is_empty())
                })
                .map(|it| it.node),
        );
        // A page can split a secret into several texts.
        for kind in 0..3 {
            let mut joined = String::new();
            let spans: Vec<(Range<usize>, i64)> = shown
                .iter()
                .map(|it| {
                    let start = joined.len();
                    joined.push_str(it.texts[kind]);
                    (start..joined.len(), it.node)
                })
                .collect();
            for hidden in hidden_ranges(&joined, secrets) {
                let touched = spans.iter().filter(|(span, _)| {
                    !span.is_empty() && span.start < hidden.end && hidden.start < span.end
                });
                nodes.extend(touched.map(|(_, node)| *node));
            }
        }
    }
    nodes
}

/// The roles that have a value beside their name. A page can give thousands of elements another one.
const WITH_A_VALUE: [&str; 9] = [
    "combobox",
    "listbox",
    "meter",
    "progressbar",
    "scrollbar",
    "searchbox",
    "slider",
    "spinbutton",
    "textbox",
];

/// Fields, lists, and elements that say they are one, each with its placeholder. Only these have a value
/// beside their name.
fn may_hold_a_value(snapshot: &Value) -> Vec<(i64, String)> {
    let mut found = Vec::new();
    for document in list(&snapshot["documents"]) {
        let nodes = &document["nodes"];
        for (index, node) in list(&nodes["backendNodeId"]).enumerate() {
            let typed = !of_node(&nodes["inputValue"], index).is_null()
                || !of_node(&nodes["textValue"], index).is_null();
            let attributes: Vec<&str> = list(&nodes["attributes"][index])
                .map(|it| word(snapshot, it))
                .collect();
            let control = word(snapshot, &nodes["nodeName"][index]) == "SELECT"
                || attributes.as_chunks::<2>().0.iter().any(|[name, value]| {
                    *name == "contenteditable" || *name == "role" && WITH_A_VALUE.contains(value)
                });
            if (typed || control)
                && let Some(node) = node.as_i64()
            {
                let placeholder = attributes
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .find(|[name, _]| *name == "placeholder")
                    .map_or("", |[_, value]| value);
                found.push((node, placeholder.to_owned()));
            }
        }
    }
    found
}

/// Why a picture from Chromium can't be used.
#[derive(Debug)]
pub(crate) struct Unusable;

/// Blacks out `areas` and cuts out `part`. `png` shows the area `of`, `scale` pixels for each of its own.
/// Anything but that size means the areas could land beside their places.
pub(crate) fn finish(
    png: &[u8],
    of: Area,
    scale: i64,
    areas: &[Area],
    part: Area,
) -> Result<(Vec<u8>, i64, i64), Unusable> {
    let mut decoder = png::Decoder::new(Cursor::new(png));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(|_| Unusable)?;
    let mut pixels = vec![0; reader.output_buffer_size().ok_or(Unusable)?];
    let info = reader.next_frame(&mut pixels).map_err(|_| Unusable)?;
    let (width, height) = (i64::from(info.width), i64::from(info.height));
    if (width - of.width() * scale).abs() > 1 || (height - of.height() * scale).abs() > 1 {
        return Err(Unusable);
    }
    let channels = info.color_type.samples();
    let line = info.line_size;
    // In pixels of the picture.
    let placed = |area: Area| {
        Area {
            left: (area.left - of.left) * scale,
            top: (area.top - of.top) * scale,
            right: (area.right - of.left) * scale,
            bottom: (area.bottom - of.top) * scale,
        }
        .within((width, height))
    };
    let index = |it: i64| usize::try_from(it).map_err(|_| Unusable);
    for &area in areas {
        let area = placed(area);
        for row in area.top..area.bottom {
            let row = &mut pixels[index(row)? * line..][..line];
            for pixel in row[index(area.left)? * channels..index(area.right)? * channels]
                .chunks_exact_mut(channels)
            {
                pixel.fill(0);
                // Black, not see-through.
                if matches!(
                    info.color_type,
                    png::ColorType::Rgba | png::ColorType::GrayscaleAlpha
                ) && let Some(alpha) = pixel.last_mut()
                {
                    *alpha = u8::MAX;
                }
            }
        }
    }
    let cut = placed(part);
    let mut kept = Vec::new();
    for row in cut.top..cut.bottom {
        let row = &pixels[index(row)? * line..][..line];
        kept.extend_from_slice(&row[index(cut.left)? * channels..index(cut.right)? * channels]);
    }
    let mut written = Vec::new();
    let side = |it: i64| u32::try_from(it).map_err(|_| Unusable);
    let mut encoder = png::Encoder::new(&mut written, side(cut.width())?, side(cut.height())?);
    encoder.set_color(info.color_type);
    encoder.set_depth(info.bit_depth);
    let mut writer = encoder.write_header().map_err(|_| Unusable)?;
    writer.write_image_data(&kept).map_err(|_| Unusable)?;
    writer.finish().map_err(|_| Unusable)?;
    Ok((written, cut.width(), cut.height()))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use tokio::{
        io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
        sync::watch,
    };

    use super::*;
    use crate::line::Line;

    /// A page with one frame that runs apart, as Chromium tells of it. `text` is all that the frame shows.
    /// The browser for tests keeps every frame in the page's process, so this is played.
    async fn page_with_a_frame(text: &'static str) -> (Page, Line) {
        let (ours, theirs) = tokio::io::duplex(1 << 16);
        let (read, write) = tokio::io::split(ours);
        let line = Line::new(read, write);
        tokio::spawn(async move {
            let (read, mut write) = tokio::io::split(theirs);
            let mut read = BufReader::new(read);
            let mut bytes = Vec::new();
            while read
                .read_until(0, &mut bytes)
                .await
                .is_ok_and(|size| size > 0)
            {
                bytes.pop();
                let asked: Value = serde_json::from_slice(&bytes).unwrap_or_default();
                bytes.clear();
                let words = if asked["sessionId"] == "frame" {
                    text
                } else {
                    "Title"
                };
                let attached = |by: Value, new: &str| {
                    json!({"method": "Target.attachedToTarget", "sessionId": by,
                        "params": {"sessionId": new, "targetInfo": {"targetId": new}}})
                };
                let mut said = Vec::new();
                let result = match asked["method"].as_str() {
                    Some("Target.setAutoAttach") if asked["sessionId"].is_null() => {
                        said.push(attached(Value::Null, "page"));
                        said.push(attached("page".into(), "frame"));
                        json!({})
                    }
                    Some("DOMSnapshot.captureSnapshot") => json!({
                        "strings": [words],
                        "documents": [{
                            "nodes": {"backendNodeId": [7], "nodeName": [-1], "nodeValue": [0],
                                "attributes": [[]]},
                            "layout": {"nodeIndex": [0], "text": [0], "bounds": [[0, 0, 10, 10]]},
                        }],
                    }),
                    _ => json!({}),
                };
                said.push(json!({"id": asked["id"], "result": result}));
                for message in said {
                    let mut message = message.to_string().into_bytes();
                    message.push(0);
                    if write.write_all(&message).await.is_err() {
                        return;
                    }
                }
            }
        });
        let pictures = watch::Sender::<Option<Arc<crate::page::Picture>>>::default();
        let page = Page::watch(&line, pictures).await;
        (page.unwrap(), line)
    }

    #[tokio::test]
    async fn a_frame_that_runs_apart_holds_back_only_when_it_shows_a_secret() {
        let (page, _line) = page_with_a_frame("Oak").await;
        assert!(page.places(&mut BTreeSet::new()).await.is_ok());
        let (page, _line) = page_with_a_frame("/reset?token=made-up").await;
        assert!(page.places(&mut BTreeSet::new()).await.is_err());
    }
}
