//! The Universal Subtitle Format, as a file and in Matroska.
//!
//! Written from its specification, version 1.1, which was never finished.

use std::collections::HashMap;

use crate::Color;
use crate::cue::{Align, Cue, Edge, Look, Place};
use crate::file::{Warning, WarningKind};
use crate::scan::{SECOND, Scan, whole_seconds};
use crate::ttml::join;
use crate::xml::{self, Element, Lines, Node};

/// The screen that sizes in pixels are taken for, because files do not say it.
const WIDTH: f64 = 640.0;
const HEIGHT: f64 = 480.0;

/// How text looks, and where it is.
#[derive(Clone, Debug, Default)]
struct Style {
    look: Look,
    align: Align,
    edge: Edge,
    margins: (Option<f64>, Option<f64>),
}

/// The styles of a file or track.
#[derive(Debug, Default)]
pub(crate) struct Styles(HashMap<String, Style>);

impl Styles {
    /// Reads the configuration of a track, which is a file without subtitles.
    pub fn parse(config: &str) -> Styles {
        Styles::read(&xml::parse(config))
    }

    fn read(file: &Element) -> Styles {
        let mut styles = HashMap::new();
        let mut elements = Vec::new();
        if let Some(parent) = file.find(&["styles"]) {
            elements.extend(parent.elements().filter(|e| e.name == "style"));
        }
        // All others start from this one, wherever it is.
        let name = |element: &Element| element.get("name").unwrap_or_default().to_owned();
        elements.sort_by_key(|element| name(element) != "Default");
        for element in elements {
            let mut style: Style = styles.get("Default").cloned().unwrap_or_default();
            for child in element.elements() {
                match child.name {
                    "fontstyle" => font(child, &mut style.look),
                    "position" => style.place(child),
                    _ => {}
                }
            }
            styles.entry(name(element)).or_insert(style);
        }
        Styles(styles)
    }

    fn get(&self, name: Option<&str>) -> Style {
        let default = || self.0.get("Default").cloned();
        let named = name.and_then(|name| self.0.get(name).cloned());
        named.or_else(default).unwrap_or_default()
    }

    /// Reads what is in a packet: the contents of a `subtitle` element.
    pub fn packet_cues(&self, text: &str) -> Vec<Cue> {
        let file = xml::parse(text);
        let element = file.find(&["subtitle"]).unwrap_or(&file);
        self.cues(element, &mut Vec::new())
    }

    fn cues(&self, element: &Element, warnings: &mut Vec<Warning>) -> Vec<Cue> {
        let mut cues: Vec<Cue> = Vec::new();
        for child in element.elements() {
            match child.name {
                "text" | "karaoke" => {
                    let mut style = self.get(child.get("style"));
                    style.place(child);
                    let mut lines = Lines::default();
                    let keeps_space = child.get("space") == Some("preserve");
                    self.write(child, &style.look, keeps_space, &mut lines);
                    let text = lines.finish();
                    if text.is_empty() {
                        continue;
                    }
                    let place = style.finish();
                    match cues.last_mut().filter(|cue| cue.place == place) {
                        Some(cue) => join(&mut cue.text, &text),
                        None => cues.push(Cue {
                            place,
                            text,
                            ..Cue::default()
                        }),
                    }
                }
                "image" | "shape" => warnings.push(Warning {
                    line: child.line,
                    kind: WarningKind::Picture,
                }),
                _ => {}
            }
        }
        cues
    }

    fn write(&self, element: &Element, look: &Look, keeps_space: bool, lines: &mut Lines) {
        for child in &element.children {
            let child = match child {
                Node::Text(text) => {
                    lines.text(text, look, keeps_space);
                    continue;
                }
                Node::Element(child) => child,
            };
            let mut look = look.clone();
            match child.name {
                "br" => lines.new_line(&look),
                "i" => look.italic = true,
                "b" => look.bold = true,
                "u" => look.underline = true,
                "s" => look.strike_out = true,
                "font" => font(child, &mut look),
                "style" => look = self.get(child.get("name")).look,
                _ => {}
            }
            self.write(child, &look, keeps_space, lines);
        }
    }
}

impl Style {
    fn place(&mut self, element: &Element) {
        if let Some(value) = element.get("alignment") {
            self.align = match value {
                _ if value.ends_with("Left") => Align::Left,
                _ if value.ends_with("Right") => Align::Right,
                _ => Align::Center,
            };
            self.edge = match value {
                _ if value.starts_with("Top") => Edge::Top,
                _ if value.starts_with("Middle") => Edge::Middle,
                _ => Edge::Bottom,
            };
        }
        let margin = |name, whole| {
            let value = element.get(name)?.trim();
            let part = match value.strip_suffix('%') {
                Some(percent) => percent.parse::<f64>().ok()? / 100.0,
                None => value.trim_end_matches("px").parse::<f64>().ok()? / whole,
            };
            Some(part).filter(|part| (0.0..=1.0).contains(part))
        };
        let (x, y) = self.margins;
        self.margins = (
            margin("horizontal-margin", WIDTH).or(x),
            margin("vertical-margin", HEIGHT).or(y),
        );
    }

    fn finish(&self) -> Place {
        let (x, y) = self.margins;
        Place {
            align: self.align,
            edge: self.edge,
            // Margins do not matter in the middle.
            y: y.filter(|y| *y > 0.0).and_then(|y| match self.edge {
                Edge::Top => Some(y),
                Edge::Middle => None,
                Edge::Bottom => Some(1.0 - y),
            }),
            area: x.filter(|x| *x > 0.0).and_then(|x| match self.align {
                Align::Left => Some((x, 1.0)),
                Align::Center => None,
                Align::Right => Some((0.0, 1.0 - x)),
            }),
            ..Place::default()
        }
    }
}

/// Reads the attributes of `font` and `fontstyle`.
fn font(element: &Element, look: &mut Look) {
    let flag = |name, old| element.get(name).map_or(old, |value| value == "yes");
    look.italic = flag("italic", look.italic);
    look.underline = flag("underline", look.underline);
    if let Some(weight) = element.get("weight") {
        let number = weight.parse::<u32>();
        look.bold = number.map_or(weight.starts_with("bold"), |weight| weight >= 600);
    }
    let face = element.get("face").map(str::trim);
    look.font = face
        .filter(|face| !face.is_empty())
        .map(str::to_owned)
        .or(look.font.take());
    if let Some(size) = element.get("size") {
        let number = size.trim().parse::<f64>().ok();
        let size = match size.starts_with(['+', '-']) {
            // Each step is a tenth.
            true => {
                let old = look.size.unwrap_or(crate::ass::FONT_SIZE);
                number.map(|steps| old * (1.0 + steps / 10.0))
            }
            false => number.map(|size| size / HEIGHT),
        };
        look.size = size
            .filter(|size| *size > 0.0)
            .map(|size| size.clamp(0.001, 1.0))
            .or(look.size);
    }
    look.color = element.get("color").and_then(color).or(look.color);
    let alpha = element
        .get("alpha")
        .and_then(|text| text.trim().parse().ok());
    if let Some(alpha) = alpha.filter(|alpha: &f64| (0.0..=100.0).contains(alpha)) {
        // It is how transparent the text is.
        let color = look.color.unwrap_or(Color::rgb(255, 255, 255));
        let a = (255.0 - alpha * 2.55).round() as u8;
        look.color = Some(Color { a, ..color });
    }
}

/// Reads a color. If it has eight digits, the first two tell how transparent it
/// is.
fn color(text: &str) -> Option<Color> {
    let digits = text.trim().strip_prefix('#')?;
    if digits.len() != 8 {
        return Color::parse(text);
    }
    let [a, r, g, b] = u32::from_str_radix(digits, 16).ok()?.to_be_bytes();
    Some(Color {
        r,
        g,
        b,
        a: 255 - a,
    })
}

/// Reads `hours:minutes:seconds.part`, where parts in front can be missing.
fn time(text: &str) -> Option<i64> {
    let mut scan = Scan(text.trim());
    let mut seconds = scan.number()?;
    for _ in 0..2 {
        if scan.text(":").is_some() {
            seconds = seconds * 60 + scan.number()?;
        }
    }
    let part = match scan.one_of(".,") {
        Some(_) => scan.fraction()?,
        None => 0,
    };
    scan.0.is_empty().then_some(whole_seconds(seconds)? + part)
}

pub(crate) fn parse(text: &str, warnings: &mut Vec<Warning>) -> Vec<Cue> {
    let file = xml::parse(text);
    let styles = Styles::read(&file);
    let mut cues = Vec::new();
    let mut read = |element: &Element, language: Option<&str>| {
        let value = |name| time(element.get(name)?);
        let start = value("start");
        let duration = value("duration");
        let end = value("stop").or_else(|| Some(start? + duration?));
        let Some((start, end)) = start.zip(end).filter(|(start, end)| end > start) else {
            warnings.push(Warning {
                line: element.line,
                kind: WarningKind::BadTime,
            });
            return;
        };
        for cue in styles.cues(element, warnings) {
            cues.push(Cue {
                start,
                end: Some(end.min(1_000_000_000 * SECOND)),
                language: language.map(str::to_owned),
                ..cue
            });
        }
    };
    file.each(&mut |list| {
        if list.name == "subtitles" {
            let language = list.elements().find(|child| child.name == "language");
            let language = language.and_then(|language| language.get("code"));
            for element in list.elements().filter(|child| child.name == "subtitle") {
                read(element, language);
            }
        }
    });
    cues
}
