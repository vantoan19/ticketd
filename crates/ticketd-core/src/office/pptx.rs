//! A PPTX deck as a viewer draws it: each slide's text, pictures, simple shapes and
//! background at their places, with placeholders resolved through the layout, the master
//! and the theme. What it cannot draw is named on the slide, never left out silently.
//!
//! Lengths are CSS pixels (96 per inch). Colors are `#rrggbb` or `#rrggbbaa`.

use std::{collections::HashMap, rc::Rc};

use base64::Engine as _;
use serde::Serialize;

use super::{
    Unreadable,
    package::{DAMAGED, Node, Package, Relationship, TOO_LARGE},
};

const SLIDES: usize = 500;
const SHAPES_PER_SLIDE: usize = 500;
const SHAPES: usize = 20_000;
const TEXT_BYTES: usize = 8 * 1024 * 1024;
/// What a paragraph or a run counts for besides its letters. A layout's text is drawn again
/// on every slide.
const TEXT_PIECE: usize = 64;
const GROUP_DEPTH: usize = 8;
const PICTURE_BYTES: u64 = 8 * 1024 * 1024;
const PICTURES_BYTES: u64 = 24 * 1024 * 1024;
const EMU_PER_PIXEL: f64 = 9_525.0;
/// Font sizes are hundredths of a point.
const PIXELS_PER_POINT: f64 = 96.0 / 72.0;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
pub struct Deck {
    pub width: f64,
    pub height: f64,
    pub slides: Vec<DeckSlide>,
    /// The pictures the slides draw, as `data:` URLs.
    pub pictures: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
pub struct DeckSlide {
    /// The deck's own ID of the slide, which stays when slides are reordered.
    pub id: u32,
    pub background: Option<DeckFill>,
    pub shapes: Vec<DeckShape>,
    /// What this slide holds that is not drawn, such as `a chart`.
    pub missing: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DeckFill {
    Solid {
        color: String,
    },
    /// `angle` in degrees, clockwise from left to right.
    Gradient {
        angle: f64,
        stops: Vec<DeckStop>,
    },
    Picture {
        picture: u32,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
pub struct DeckStop {
    pub at: f64,
    pub color: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
pub struct DeckLine {
    pub color: String,
    pub width: f64,
}

/// The parts of a picture cut away on each side, as fractions of it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
pub struct DeckCrop {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
pub struct DeckPicture {
    pub picture: u32,
    pub crop: DeckCrop,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
pub struct DeckShape {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    /// Degrees clockwise.
    pub rotation: f64,
    pub flip_h: bool,
    pub flip_v: bool,
    #[cfg_attr(
        feature = "desktop-bindings",
        ts(type = "\"rect\" | \"round_rect\" | \"ellipse\" | \"line\"")
    )]
    pub geometry: &'static str,
    pub fill: Option<DeckFill>,
    pub line: Option<DeckLine>,
    pub picture: Option<DeckPicture>,
    pub text: Option<DeckText>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
pub struct DeckText {
    /// Where the text sits in its box.
    #[cfg_attr(
        feature = "desktop-bindings",
        ts(type = "\"top\" | \"middle\" | \"bottom\"")
    )]
    pub anchor: &'static str,
    /// Left, top, right and bottom.
    pub inset: [f64; 4],
    pub wrap: bool,
    pub paragraphs: Vec<DeckParagraph>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
pub struct DeckParagraph {
    #[cfg_attr(
        feature = "desktop-bindings",
        ts(type = "\"left\" | \"center\" | \"right\" | \"justify\"")
    )]
    pub align: &'static str,
    /// A multiple of the font's line height.
    pub line_spacing: f64,
    pub space_before: f64,
    pub margin_left: f64,
    pub indent: f64,
    pub bullet: Option<String>,
    /// The size of an empty paragraph's line.
    pub size: f64,
    pub runs: Vec<DeckRun>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
pub struct DeckRun {
    /// A line break inside a paragraph is `\n`.
    pub text: String,
    pub size: f64,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    /// Space added after each letter; negative draws them closer.
    pub spacing: f64,
    pub color: String,
    pub font: Option<String>,
}

pub(super) fn read(bytes: Vec<u8>) -> Result<Deck, Unreadable> {
    let mut package = Package::open(bytes)?;
    let presentation = package.xml("ppt/presentation.xml")?.ok_or(DAMAGED)?;
    let relationships = package.relationships("ppt/presentation.xml")?;
    let size = presentation.child("sldSz").ok_or(DAMAGED)?;
    let (width, height) = (
        size.number("cx").ok_or(DAMAGED)? / EMU_PER_PIXEL,
        size.number("cy").ok_or(DAMAGED)? / EMU_PER_PIXEL,
    );
    if !(16.0..=16_000.0).contains(&width) || !(16.0..=16_000.0).contains(&height) {
        return Err(DAMAGED);
    }
    let listed: Vec<(u32, String)> = presentation
        .child("sldIdLst")
        .into_iter()
        .flat_map(|list| list.all("sldId"))
        .map(|slide| {
            let id = slide.attr("id").and_then(|id| id.parse().ok());
            let target = slide
                .rel("id")
                .and_then(|id| relationships.get(id))
                .map(|relationship| relationship.target.clone());
            id.zip(target).ok_or(DAMAGED)
        })
        .collect::<Result<_, _>>()?;
    if listed.is_empty() {
        return Err(Unreadable("This presentation has no slides."));
    }
    if listed.len() > SLIDES {
        return Err(TOO_LARGE);
    }
    let mut reader = Reader {
        package,
        default_text: presentation
            .child("defaultTextStyle")
            .map(|node| Rc::new(node.clone())),
        parts: HashMap::new(),
        themes: HashMap::new(),
        pictures: Vec::new(),
        picture_index: HashMap::new(),
        picture_bytes: 0,
        shapes: 0,
        text_bytes: 0,
    };
    let mut slides = Vec::with_capacity(listed.len());
    for (number, (id, part)) in listed.into_iter().enumerate() {
        slides.push(reader.slide(id, number + 1, &part)?);
    }
    Ok(Deck {
        width,
        height,
        slides,
        pictures: reader.pictures,
    })
}

/// One slide, layout or master part, with what it refers to.
struct Part {
    root: Node,
    relationships: HashMap<String, Relationship>,
}

impl Part {
    fn related(&self, kind: &str) -> Option<String> {
        self.relationships
            .values()
            .find(|relationship| relationship.kind == kind)
            .map(|relationship| relationship.target.clone())
    }

    fn tree(&self) -> Option<&Node> {
        self.root.path(&["cSld", "spTree"])
    }
}

/// The theme's colors and fonts, and the master's mapping of names onto them.
#[derive(Default)]
struct Theme {
    colors: HashMap<String, [u8; 3]>,
    map: HashMap<String, String>,
    major: Option<String>,
    minor: Option<String>,
}

struct Reader {
    package: Package,
    default_text: Option<Rc<Node>>,
    /// Layouts and masters.
    parts: HashMap<String, Rc<Part>>,
    /// By master part.
    themes: HashMap<String, Rc<Theme>>,
    pictures: Vec<String>,
    /// `None` for one that is missing or too large, so it is read once.
    picture_index: HashMap<String, Option<u32>>,
    picture_bytes: u64,
    shapes: usize,
    text_bytes: usize,
}

/// The layout, master and theme a slide draws with.
struct Context {
    layout: Option<Rc<Part>>,
    master: Option<Rc<Part>>,
    theme: Rc<Theme>,
    number: usize,
}

/// Where a group puts its children: child coordinates to slide pixels.
#[derive(Clone, Copy)]
struct Space {
    x: f64,
    y: f64,
    scale_x: f64,
    scale_y: f64,
}

impl Space {
    const SLIDE: Self = Self {
        x: 0.0,
        y: 0.0,
        scale_x: 1.0 / EMU_PER_PIXEL,
        scale_y: 1.0 / EMU_PER_PIXEL,
    };
}

#[derive(Clone, Copy)]
struct Frame {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    rotation: f64,
    flip_h: bool,
    flip_v: bool,
}

fn frame(transform: &Node, space: Space) -> Option<Frame> {
    let offset = transform.child("off")?;
    let extent = transform.child("ext")?;
    let flag = |name| matches!(transform.attr(name), Some("1" | "true"));
    Some(Frame {
        x: space.x + offset.number("x")? * space.scale_x,
        y: space.y + offset.number("y")? * space.scale_y,
        width: extent.number("cx")? * space.scale_x,
        height: extent.number("cy")? * space.scale_y,
        rotation: transform.number("rot").unwrap_or(0.0) / 60_000.0,
        flip_h: flag("flipH"),
        flip_v: flag("flipV"),
    })
}

fn note(missing: &mut Vec<String>, what: &str) {
    if !missing.iter().any(|known| known == what) {
        missing.push(what.to_owned());
    }
}

/// The placeholder a shape stands in, as (type, index).
fn placeholder(shape: &Node) -> Option<(&str, Option<&str>)> {
    let properties = shape
        .children
        .iter()
        .find_map(|child| child.path(&["nvPr", "ph"]))?;
    Some((
        properties.attr("type").unwrap_or("body"),
        properties.attr("idx"),
    ))
}

/// The same placeholder in a layout or master tree: by index first, then by type.
fn inherited<'a>(part: Option<&'a Part>, kind: &str, index: Option<&str>) -> Option<&'a Node> {
    let tree = part?.tree()?;
    let family = |kind: &str| {
        match kind {
            "ctrTitle" => "title",
            "subTitle" | "obj" => "body",
            other => other,
        }
        .to_owned()
    };
    index
        .and_then(|index| {
            tree.all("sp")
                .find(|shape| placeholder(shape).is_some_and(|(_, other)| other == Some(index)))
        })
        .or_else(|| {
            tree.all("sp").find(|shape| {
                placeholder(shape).is_some_and(|(other, _)| family(other) == family(kind))
            })
        })
}

fn hex(value: &str) -> Option<[u8; 3]> {
    if value.len() != 6 || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let part = |at: usize| u8::from_str_radix(&value[at..at + 2], 16).ok();
    Some([part(0)?, part(2)?, part(4)?])
}

impl Theme {
    /// The color an element such as `solidFill` holds. `placeholder` is what `phClr` means.
    fn color(&self, holder: &Node, placeholder: Option<[u8; 3]>) -> Option<String> {
        let (rgb, alpha) = self.rgba(holder, placeholder)?;
        let [r, g, b] = rgb;
        Some(if alpha >= 0.999 {
            format!("#{r:02x}{g:02x}{b:02x}")
        } else {
            let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
            format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
        })
    }

    fn rgba(&self, holder: &Node, placeholder: Option<[u8; 3]>) -> Option<([u8; 3], f64)> {
        let color = holder.children.iter().find(|child| {
            matches!(
                child.name.as_str(),
                "srgbClr" | "schemeClr" | "sysClr" | "prstClr"
            )
        })?;
        let value = color.attr("val");
        let mut rgb = match color.name.as_str() {
            "srgbClr" => hex(value?)?,
            "sysClr" => hex(color.attr("lastClr")?)?,
            "prstClr" => match value? {
                "black" => [0, 0, 0],
                "white" => [255, 255, 255],
                "red" => [255, 0, 0],
                "green" => [0, 128, 0],
                "blue" => [0, 0, 255],
                "yellow" => [255, 255, 0],
                "gray" | "grey" => [128, 128, 128],
                _ => return None,
            },
            _ => {
                let name = value?;
                if name == "phClr" {
                    placeholder?
                } else {
                    let name = self.map.get(name).map_or(name, String::as_str);
                    *self.colors.get(name)?
                }
            }
        };
        let mut alpha = 1.0;
        for change in &color.children {
            let amount = change.number("val").unwrap_or(100_000.0) / 100_000.0;
            let apply = |rgb: [u8; 3], f: &dyn Fn(f64) -> f64| {
                rgb.map(|c| f(f64::from(c)).clamp(0.0, 255.0).round() as u8)
            };
            match change.name.as_str() {
                "alpha" => alpha = amount,
                // Close enough to the office suites' HSL luminance for flat fills.
                "lumMod" | "shade" => rgb = apply(rgb, &|c| c * amount),
                "lumOff" => rgb = apply(rgb, &|c| c + 255.0 * amount),
                "tint" => rgb = apply(rgb, &|c| 255.0 - (255.0 - c) * amount),
                _ => {}
            }
        }
        Some((rgb, alpha))
    }
}

/// Character properties gathered down the chain of styles; a later value wins.
#[derive(Clone, Default)]
struct RunStyle {
    size: Option<f64>,
    bold: Option<bool>,
    italic: Option<bool>,
    underline: Option<bool>,
    spacing: Option<f64>,
    color: Option<String>,
    font: Option<String>,
}

impl RunStyle {
    fn apply(&mut self, properties: &Node, theme: &Theme) {
        if let Some(size) = properties.number("sz") {
            self.size = Some(size / 100.0 * PIXELS_PER_POINT);
        }
        if let Some(spacing) = properties.number("spc") {
            self.spacing = Some(spacing / 100.0 * PIXELS_PER_POINT);
        }
        let flag = |name| properties.attr(name).map(|v| v == "1" || v == "true");
        self.bold = flag("b").or(self.bold);
        self.italic = flag("i").or(self.italic);
        if let Some(underline) = properties.attr("u") {
            self.underline = Some(underline != "none");
        }
        if let Some(color) = properties
            .child("solidFill")
            .and_then(|fill| theme.color(fill, None))
        {
            self.color = Some(color);
        }
        if let Some(face) = properties
            .child("latin")
            .and_then(|latin| latin.attr("typeface"))
        {
            self.font = match face {
                "+mj-lt" => theme.major.clone(),
                "+mn-lt" => theme.minor.clone(),
                face => Some(face.to_owned()),
            };
        }
    }
}

#[derive(Clone)]
struct ParagraphStyle {
    align: &'static str,
    line_spacing: f64,
    space_before: f64,
    margin_left: f64,
    indent: f64,
    bullet: Option<String>,
    run: RunStyle,
}

impl ParagraphStyle {
    fn apply(&mut self, properties: &Node, theme: &Theme) {
        self.align = match properties.attr("algn") {
            Some("ctr") => "center",
            Some("r") => "right",
            Some("just" | "dist") => "justify",
            Some("l") => "left",
            _ => self.align,
        };
        if let Some(margin) = properties.number("marL") {
            self.margin_left = margin / EMU_PER_PIXEL;
        }
        if let Some(indent) = properties.number("indent") {
            self.indent = indent / EMU_PER_PIXEL;
        }
        if let Some(percent) = properties
            .path(&["lnSpc", "spcPct"])
            .and_then(|spacing| spacing.number("val"))
        {
            self.line_spacing = percent / 100_000.0;
        }
        if let Some(points) = properties
            .path(&["spcBef", "spcPts"])
            .and_then(|spacing| spacing.number("val"))
        {
            self.space_before = points / 100.0 * PIXELS_PER_POINT;
        }
        if properties.child("buNone").is_some() {
            self.bullet = None;
        } else if let Some(character) = properties.child("buChar").and_then(|b| b.attr("char")) {
            self.bullet = Some(character.chars().take(4).collect());
        } else if properties.child("buAutoNum").is_some() {
            self.bullet = Some("#".into());
        }
        if let Some(run) = properties.child("defRPr") {
            self.run.apply(run, theme);
        }
    }
}

/// The level styles of a list style: the default, then the paragraph's own level.
fn apply_levels(style: &mut ParagraphStyle, list: &Node, level: usize, theme: &Theme) {
    if let Some(all) = list.child("defPPr") {
        style.apply(all, theme);
    }
    if let Some(own) = list.child(&format!("lvl{}pPr", level + 1)) {
        style.apply(own, theme);
    }
}

impl Reader {
    fn part(&mut self, name: &str) -> Result<Rc<Part>, Unreadable> {
        if let Some(part) = self.parts.get(name) {
            return Ok(part.clone());
        }
        // Layouts and masters are few; a deck that names thousands is not one.
        if self.parts.len() > SLIDES * 2 {
            return Err(TOO_LARGE);
        }
        let part = Rc::new(self.read_part(name)?);
        self.parts.insert(name.to_owned(), part.clone());
        Ok(part)
    }

    fn read_part(&mut self, name: &str) -> Result<Part, Unreadable> {
        Ok(Part {
            root: self.package.xml(name)?.ok_or(DAMAGED)?,
            relationships: self.package.relationships(name)?,
        })
    }

    fn theme(&mut self, master: &Part) -> Result<Theme, Unreadable> {
        let mut theme = Theme::default();
        if let Some(map) = master.root.child("clrMap") {
            for name in [
                "bg1", "tx1", "bg2", "tx2", "accent1", "accent2", "accent3", "accent4", "accent5",
                "accent6", "hlink", "folHlink",
            ] {
                if let Some(value) = map.attr(name) {
                    theme.map.insert(name.to_owned(), value.to_owned());
                }
            }
        }
        let Some(target) = master.related("theme") else {
            return Ok(theme);
        };
        let Some(root) = self.package.xml(&target)? else {
            return Ok(theme);
        };
        let Some(elements) = root.child("themeElements") else {
            return Ok(theme);
        };
        for color in elements
            .child("clrScheme")
            .into_iter()
            .flat_map(|scheme| &scheme.children)
        {
            if let Some((rgb, _)) = Theme::default().rgba(color, None) {
                theme.colors.insert(color.name.clone(), rgb);
            }
        }
        let face = |name: &str| {
            elements
                .path(&["fontScheme", name, "latin"])
                .and_then(|latin| latin.attr("typeface"))
                .map(str::to_owned)
        };
        theme.major = face("majorFont");
        theme.minor = face("minorFont");
        Ok(theme)
    }

    fn slide(&mut self, id: u32, number: usize, name: &str) -> Result<DeckSlide, Unreadable> {
        let slide = self.read_part(name)?;
        let layout = slide
            .related("slideLayout")
            .map(|target| self.part(&target))
            .transpose()?;
        let (master, theme) = match layout
            .as_ref()
            .and_then(|layout| layout.related("slideMaster"))
        {
            Some(target) => {
                let master = self.part(&target)?;
                let theme = match self.themes.get(&target) {
                    Some(theme) => theme.clone(),
                    None => {
                        let theme = Rc::new(self.theme(&master)?);
                        self.themes.insert(target, theme.clone());
                        theme
                    }
                };
                (Some(master), theme)
            }
            None => (None, Rc::default()),
        };
        let context = Context {
            layout,
            master,
            theme,
            number,
        };
        let mut drawn = DeckSlide {
            id,
            background: None,
            shapes: Vec::new(),
            missing: Vec::new(),
        };
        for part in [
            Some(&slide),
            context.layout.as_deref(),
            context.master.as_deref(),
        ]
        .into_iter()
        .flatten()
        {
            if let Some(background) = part.root.path(&["cSld", "bg"]) {
                drawn.background =
                    self.background(&context, part, background, &mut drawn.missing)?;
                break;
            }
        }
        // The master's and layout's own shapes lie under the slide's; their placeholders
        // are only the places the slide's content inherits.
        let hides = |part: &Part| matches!(part.root.attr("showMasterSp"), Some("0" | "false"));
        if !hides(&slide) {
            let layout_hides = context.layout.as_deref().is_some_and(hides);
            let under = [
                context.master.as_ref().filter(|_| !layout_hides),
                context.layout.as_ref(),
            ];
            for part in under.into_iter().flatten() {
                if let Some(tree) = part.tree() {
                    self.tree(&context, part, tree, Space::SLIDE, false, 0, &mut drawn)?;
                }
            }
        }
        if let Some(tree) = slide.tree() {
            self.tree(&context, &slide, tree, Space::SLIDE, true, 0, &mut drawn)?;
        }
        Ok(drawn)
    }

    fn background(
        &mut self,
        context: &Context,
        part: &Part,
        background: &Node,
        missing: &mut Vec<String>,
    ) -> Result<Option<DeckFill>, Unreadable> {
        if let Some(properties) = background.child("bgPr") {
            let fill = self.fill(context, part, properties, None, missing)?;
            return Ok(fill.flatten());
        }
        Ok(background
            .child("bgRef")
            .and_then(|reference| context.theme.color(reference, None))
            .map(|color| DeckFill::Solid { color }))
    }

    /// The fill a properties element states: `None` when it states none, `Some(None)` for
    /// "no fill".
    fn fill(
        &mut self,
        context: &Context,
        part: &Part,
        properties: &Node,
        placeholder: Option<[u8; 3]>,
        missing: &mut Vec<String>,
    ) -> Result<Option<Option<DeckFill>>, Unreadable> {
        for child in &properties.children {
            return Ok(Some(match child.name.as_str() {
                "noFill" => None,
                "solidFill" => context
                    .theme
                    .color(child, placeholder)
                    .map(|color| DeckFill::Solid { color }),
                "gradFill" => {
                    let stops: Vec<DeckStop> = child
                        .child("gsLst")
                        .into_iter()
                        .flat_map(|list| list.all("gs"))
                        .take(16)
                        .filter_map(|stop| {
                            Some(DeckStop {
                                at: stop.number("pos")? / 100_000.0,
                                color: context.theme.color(stop, placeholder)?,
                            })
                        })
                        .collect();
                    let angle = child
                        .child("lin")
                        .and_then(|line| line.number("ang"))
                        .unwrap_or(0.0)
                        / 60_000.0;
                    (stops.len() > 1).then_some(DeckFill::Gradient { angle, stops })
                }
                "blipFill" => self
                    .picture(part, child, missing)?
                    .map(|picture| DeckFill::Picture { picture }),
                "pattFill" => {
                    note(missing, "a pattern fill");
                    None
                }
                _ => continue,
            }));
        }
        Ok(None)
    }

    /// The picture a `blipFill` embeds, kept once however many slides draw it.
    fn picture(
        &mut self,
        part: &Part,
        fill: &Node,
        missing: &mut Vec<String>,
    ) -> Result<Option<u32>, Unreadable> {
        let Some(blip) = fill.child("blip") else {
            return Ok(None);
        };
        let Some(target) = blip
            .rel("embed")
            .and_then(|id| part.relationships.get(id))
            .map(|relationship| relationship.target.clone())
        else {
            // A linked picture lives outside the file and is never fetched.
            note(missing, "a linked picture");
            return Ok(None);
        };
        if let Some(known) = self.picture_index.get(&target) {
            if known.is_none() {
                note(missing, "a picture that is missing or too large");
            }
            return Ok(*known);
        }
        let kind = match target
            .rsplit_once('.')
            .map(|(_, extension)| extension.to_ascii_lowercase())
            .as_deref()
        {
            Some("png") => "image/png",
            Some("jpg" | "jpeg") => "image/jpeg",
            Some("gif") => "image/gif",
            Some("svg") => "image/svg+xml",
            _ => {
                note(missing, "a picture in a format ticketd cannot show");
                return Ok(None);
            }
        };
        let bytes = match self.package.part(&target, PICTURE_BYTES) {
            Ok(Some(bytes)) => bytes,
            _ => {
                note(missing, "a picture that is missing or too large");
                self.picture_index.insert(target, None);
                return Ok(None);
            }
        };
        if self.picture_bytes + bytes.len() as u64 > PICTURES_BYTES {
            note(missing, "a picture that is missing or too large");
            self.picture_index.insert(target, None);
            return Ok(None);
        }
        self.picture_bytes += bytes.len() as u64;
        let index = self.pictures.len() as u32;
        self.pictures.push(format!(
            "data:{kind};base64,{}",
            base64::engine::general_purpose::STANDARD.encode(bytes)
        ));
        self.picture_index.insert(target, Some(index));
        Ok(Some(index))
    }

    #[allow(clippy::too_many_arguments)]
    fn tree(
        &mut self,
        context: &Context,
        part: &Part,
        tree: &Node,
        space: Space,
        placeholders: bool,
        depth: usize,
        slide: &mut DeckSlide,
    ) -> Result<(), Unreadable> {
        for node in &tree.children {
            if slide.shapes.len() >= SHAPES_PER_SLIDE || self.shapes >= SHAPES {
                note(&mut slide.missing, "some of its many shapes");
                break;
            }
            let hidden = node
                .children
                .iter()
                .find_map(|child| child.child("cNvPr"))
                .is_some_and(|properties| matches!(properties.attr("hidden"), Some("1" | "true")));
            if hidden || (!placeholders && placeholder(node).is_some()) {
                continue;
            }
            match node.name.as_str() {
                "sp" | "cxnSp" => self.shape(context, part, node, space, slide)?,
                "pic" => self.pic(context, part, node, space, slide)?,
                "grpSp" => {
                    if depth >= GROUP_DEPTH {
                        note(&mut slide.missing, "a deeply nested group");
                        continue;
                    }
                    let Some(inner) = group_space(node, space) else {
                        note(&mut slide.missing, "a group of shapes");
                        continue;
                    };
                    if node
                        .path(&["grpSpPr", "xfrm"])
                        .and_then(|t| t.number("rot"))
                        .is_some_and(|rotation| rotation != 0.0)
                    {
                        note(&mut slide.missing, "the rotation of a group");
                    }
                    self.tree(context, part, node, inner, placeholders, depth + 1, slide)?;
                }
                "graphicFrame" => {
                    let uri = node
                        .path(&["graphic", "graphicData"])
                        .and_then(|data| data.attr("uri"))
                        .unwrap_or_default();
                    let what = if uri.ends_with("/table") {
                        "a table"
                    } else if uri.ends_with("/chart") {
                        "a chart"
                    } else if uri.ends_with("/diagram") {
                        "a diagram"
                    } else {
                        "an embedded object"
                    };
                    note(&mut slide.missing, what);
                }
                "AlternateContent" => {
                    note(&mut slide.missing, "newer content, such as an equation")
                }
                "contentPart" => note(&mut slide.missing, "ink"),
                _ => {}
            }
        }
        Ok(())
    }

    fn pic(
        &mut self,
        context: &Context,
        part: &Part,
        node: &Node,
        space: Space,
        slide: &mut DeckSlide,
    ) -> Result<(), Unreadable> {
        if node
            .path(&["nvPicPr", "nvPr"])
            .is_some_and(|p| p.child("videoFile").is_some() || p.child("audioFile").is_some())
        {
            note(&mut slide.missing, "video or audio");
        }
        let properties = node.child("spPr");
        let own = properties.and_then(|p| p.child("xfrm"));
        let inherited_transform = placeholder(node).and_then(|(kind, index)| {
            [context.layout.as_deref(), context.master.as_deref()]
                .into_iter()
                .find_map(|part| inherited(part, kind, index)?.path(&["spPr", "xfrm"]))
        });
        let Some(place) = own.or(inherited_transform).and_then(|t| frame(t, space)) else {
            return Ok(());
        };
        let Some(fill) = node.child("blipFill") else {
            return Ok(());
        };
        let Some(picture) = self.picture(part, fill, &mut slide.missing)? else {
            return Ok(());
        };
        let crop = fill.child("srcRect");
        let cut = |side| {
            crop.and_then(|c| c.number(side))
                .map_or(0.0, |value| (value / 100_000.0).clamp(0.0, 0.99))
        };
        let description = node
            .path(&["nvPicPr", "cNvPr"])
            .and_then(|p| p.attr("descr"))
            .unwrap_or_default()
            .chars()
            .take(500)
            .collect();
        self.shapes += 1;
        slide.shapes.push(DeckShape {
            x: place.x,
            y: place.y,
            width: place.width,
            height: place.height,
            rotation: place.rotation,
            flip_h: place.flip_h,
            flip_v: place.flip_v,
            geometry: geometry(properties).unwrap_or("rect"),
            fill: None,
            line: None,
            picture: Some(DeckPicture {
                picture,
                crop: DeckCrop {
                    left: cut("l"),
                    top: cut("t"),
                    right: cut("r"),
                    bottom: cut("b"),
                },
                description,
            }),
            text: None,
        });
        Ok(())
    }

    fn shape(
        &mut self,
        context: &Context,
        part: &Part,
        node: &Node,
        space: Space,
        slide: &mut DeckSlide,
    ) -> Result<(), Unreadable> {
        let stands_in = placeholder(node);
        // Nearest first: the shape, then its layout and master placeholders.
        let mut chain: Vec<&Node> = vec![node];
        if let Some((kind, index)) = stands_in {
            for part in [context.layout.as_deref(), context.master.as_deref()] {
                chain.extend(inherited(part, kind, index));
            }
        }
        let Some(place) = chain
            .iter()
            .find_map(|shape| shape.path(&["spPr", "xfrm"]))
            .and_then(|transform| frame(transform, space))
        else {
            return Ok(());
        };
        let properties: Vec<&Node> = chain.iter().filter_map(|s| s.child("spPr")).collect();
        let style = node.child("style");
        let reference = |name: &str| {
            style
                .and_then(|style| style.child(name))
                .filter(|reference| reference.attr("idx") != Some("0"))
                .and_then(|reference| context.theme.rgba(reference, None))
                .map(|(rgb, _)| rgb)
        };
        let fill_reference = reference("fillRef");
        let mut fill = None;
        for properties in &properties {
            if let Some(stated) = self.fill(
                context,
                part,
                properties,
                fill_reference,
                &mut slide.missing,
            )? {
                fill = Some(stated);
                break;
            }
        }
        let fill = fill.unwrap_or_else(|| {
            fill_reference.map(|[r, g, b]| DeckFill::Solid {
                color: format!("#{r:02x}{g:02x}{b:02x}"),
            })
        });
        let outline = properties.iter().find_map(|p| p.child("ln"));
        let line_reference = reference("lnRef");
        let line = match outline {
            Some(line) if line.child("noFill").is_some() => None,
            _ => outline
                .and_then(|line| line.child("solidFill"))
                .and_then(|fill| context.theme.color(fill, line_reference))
                .or_else(|| line_reference.map(|[r, g, b]| format!("#{r:02x}{g:02x}{b:02x}")))
                .map(|color| DeckLine {
                    color,
                    width: outline.and_then(|line| line.number("w")).unwrap_or(9_525.0)
                        / EMU_PER_PIXEL,
                }),
        };
        let shaped = properties
            .iter()
            .find(|p| p.child("prstGeom").is_some() || p.child("custGeom").is_some());
        let geometry = if node.name == "cxnSp" {
            Some("line")
        } else {
            shaped.map_or(Some("rect"), |p| geometry(Some(p)))
        };
        let text = self.text(context, &chain, stands_in.map(|(kind, _)| kind), node)?;
        // A shape that draws nothing and says nothing is not one the person misses.
        if geometry.is_none() && (fill.is_some() || line.is_some()) {
            note(&mut slide.missing, "a drawn shape");
        }
        let (fill, line) = match geometry {
            Some(_) => (fill, line),
            None => (None, None),
        };
        if fill.is_none() && line.is_none() && text.is_none() {
            return Ok(());
        }
        self.shapes += 1;
        slide.shapes.push(DeckShape {
            x: place.x,
            y: place.y,
            width: place.width,
            height: place.height,
            rotation: place.rotation,
            flip_h: place.flip_h,
            flip_v: place.flip_v,
            geometry: geometry.unwrap_or("rect"),
            fill,
            line,
            picture: None,
            text,
        });
        Ok(())
    }

    /// Count one paragraph or run against the deck's limit.
    fn count_text(&mut self, letters: usize) -> Result<(), Unreadable> {
        self.text_bytes += letters + TEXT_PIECE;
        if self.text_bytes > TEXT_BYTES {
            return Err(TOO_LARGE);
        }
        Ok(())
    }

    fn text(
        &mut self,
        context: &Context,
        chain: &[&Node],
        kind: Option<&str>,
        node: &Node,
    ) -> Result<Option<DeckText>, Unreadable> {
        let Some(body) = node.child("txBody") else {
            return Ok(None);
        };
        let bodies: Vec<&Node> = chain
            .iter()
            .filter_map(|shape| shape.path(&["txBody", "bodyPr"]))
            .collect();
        let attribute = |name: &str| bodies.iter().find_map(|b| b.attr(name));
        let inset = |name: &str, default: f64| {
            bodies
                .iter()
                .find_map(|b| b.number(name))
                .unwrap_or(default)
                / EMU_PER_PIXEL
        };
        let shrink = bodies
            .iter()
            .find_map(|b| b.child("normAutofit"))
            .and_then(|fit| fit.number("fontScale"))
            .map_or(1.0, |scale| (scale / 100_000.0).clamp(0.1, 1.0));
        let master = context.master.as_deref();
        let master_style = match kind {
            Some("title" | "ctrTitle") => Some("titleStyle"),
            Some("body" | "subTitle" | "obj") => Some("bodyStyle"),
            _ => Some("otherStyle"),
        }
        .and_then(|name| master?.root.path(&["txStyles", name]));
        let font_reference = node
            .path(&["style", "fontRef"])
            .and_then(|reference| context.theme.color(reference, None));
        let number = context.number.to_string();
        let default_text = self.default_text.clone();
        let mut paragraphs = Vec::new();
        let mut numbered = 0;
        let mut any_text = false;
        for paragraph in body.all("p") {
            self.count_text(0)?;
            let own = paragraph.child("pPr");
            let level = own
                .and_then(|p| p.number("lvl"))
                .map_or(0, |level| (level as usize).min(8));
            let mut style = ParagraphStyle {
                align: "left",
                line_spacing: 1.0,
                space_before: 0.0,
                margin_left: 0.0,
                indent: 0.0,
                bullet: None,
                run: RunStyle {
                    font: match kind {
                        Some("title" | "ctrTitle") => context.theme.major.clone(),
                        _ => context.theme.minor.clone(),
                    },
                    color: context.theme.color(&scheme("tx1"), None),
                    ..RunStyle::default()
                },
            };
            if let Some(list) = &default_text {
                apply_levels(&mut style, list, level, &context.theme);
            }
            if let Some(list) = master_style {
                apply_levels(&mut style, list, level, &context.theme);
            }
            if let Some(color) = &font_reference {
                style.run.color = Some(color.clone());
            }
            for shape in chain.iter().rev() {
                if let Some(list) = shape.path(&["txBody", "lstStyle"]) {
                    apply_levels(&mut style, list, level, &context.theme);
                }
            }
            if let Some(own) = own {
                style.apply(own, &context.theme);
            }
            let mut runs = Vec::new();
            for child in &paragraph.children {
                let text = match child.name.as_str() {
                    "br" => "\n".to_owned(),
                    "r" => child.child("t").map(|t| t.text.clone()).unwrap_or_default(),
                    "fld" if child.attr("type") == Some("slidenum") => number.clone(),
                    "fld" => child.child("t").map(|t| t.text.clone()).unwrap_or_default(),
                    _ => continue,
                };
                if text.is_empty() {
                    continue;
                }
                self.count_text(text.len())?;
                let mut run = style.run.clone();
                if let Some(properties) = child.child("rPr") {
                    run.apply(properties, &context.theme);
                }
                any_text = true;
                runs.push(drawn_run(text, &run, shrink));
            }
            let mut size = style.run.clone();
            if let Some(end) = paragraph.child("endParaRPr") {
                size.apply(end, &context.theme);
            }
            let bullet = match style.bullet {
                Some(bullet) if !runs.is_empty() => {
                    if bullet == "#" {
                        numbered += 1;
                        Some(format!("{numbered}."))
                    } else {
                        Some(bullet)
                    }
                }
                _ => None,
            };
            paragraphs.push(DeckParagraph {
                align: style.align,
                line_spacing: style.line_spacing,
                space_before: style.space_before,
                margin_left: style.margin_left,
                indent: style.indent,
                bullet,
                size: size.size.unwrap_or(18.0 * PIXELS_PER_POINT) * shrink,
                runs,
            });
        }
        Ok(any_text.then(|| DeckText {
            anchor: match attribute("anchor") {
                Some("ctr") => "middle",
                Some("b") => "bottom",
                _ => "top",
            },
            inset: [
                inset("lIns", 91_440.0),
                inset("tIns", 45_720.0),
                inset("rIns", 91_440.0),
                inset("bIns", 45_720.0),
            ],
            wrap: attribute("wrap") != Some("none"),
            paragraphs,
        }))
    }
}

fn scheme(name: &str) -> Node {
    let mut color = Node::new("schemeClr");
    color.set("val", name);
    let mut fill = Node::new("solidFill");
    fill.children.push(color);
    fill
}

fn drawn_run(text: String, style: &RunStyle, shrink: f64) -> DeckRun {
    DeckRun {
        text,
        size: style.size.unwrap_or(18.0 * PIXELS_PER_POINT) * shrink,
        bold: style.bold.unwrap_or(false),
        italic: style.italic.unwrap_or(false),
        underline: style.underline.unwrap_or(false),
        spacing: style.spacing.unwrap_or(0.0) * shrink,
        color: style.color.clone().unwrap_or_else(|| "#000000".into()),
        font: style.font.clone(),
    }
}

/// The shapes drawn here; `None` for any other.
fn geometry(properties: Option<&Node>) -> Option<&'static str> {
    let properties = properties?;
    match properties.child("prstGeom").and_then(|g| g.attr("prst")) {
        Some("rect") => Some("rect"),
        Some("roundRect") => Some("round_rect"),
        Some("ellipse") => Some("ellipse"),
        Some("line" | "straightConnector1") => Some("line"),
        Some(_) => None,
        None => properties.child("custGeom").is_none().then_some("rect"),
    }
}

/// The coordinates inside a group, from its own place and its children's extent.
fn group_space(group: &Node, outer: Space) -> Option<Space> {
    let transform = group.path(&["grpSpPr", "xfrm"])?;
    let place = frame(transform, outer)?;
    let offset = transform.child("chOff")?;
    let extent = transform.child("chExt")?;
    let (width, height) = (extent.number("cx")?, extent.number("cy")?);
    let scale_x = if width == 0.0 {
        0.0
    } else {
        place.width / width
    };
    let scale_y = if height == 0.0 {
        0.0
    } else {
        place.height / height
    };
    Some(Space {
        x: place.x - offset.number("x")? * scale_x,
        y: place.y - offset.number("y")? * scale_y,
        scale_x,
        scale_y,
    })
}
