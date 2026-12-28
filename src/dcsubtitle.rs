//! The subtitles of digital cinema: DCSubtitle by Texas Instruments
//! ("Interop") and what SMPTE made of it.
//!
//! Written from SMPTE ST 428-7.

use crate::Color;
use crate::cue::{Align, Cue, Edge, Look, Place, Writing};
use crate::file::{Warning, WarningKind};
use crate::scan::{SECOND, Scan};
use crate::ttml::join;
use crate::xml::{self, Element, Lines, Node};

/// Letters go this far below their base line, as a part of their size.
const DESCENT: f64 = 0.21;

/// The size of letters in points if there is none, and the height of a picture.
const SIZE: f64 = 42.0;
const HEIGHT: f64 = 792.0;

struct Reader<'a> {
    is_smpte: bool,
    /// The number of pictures in the times, and how long each is.
    per_second: i64,
    picture: f64,
    start: i64,
    warnings: &'a mut Vec<Warning>,
    cues: Vec<Cue>,
}

/// A line of text with its position.
struct Line {
    align: Align,
    x: f64,
    edge: Edge,
    y: f64,
    size: f64,
    cue: Cue,
}

pub(crate) fn parse(text: &str, warnings: &mut Vec<Warning>) -> Vec<Cue> {
    let file = xml::parse(text);
    let Some(root) = file.find(&["DCSubtitle", "SubtitleReel"]) else {
        return Vec::new();
    };
    let value = |name| Some(root.elements().find(|e| e.name == name)?.text());
    let rate = value("TimeCodeRate").and_then(|text| text.trim().parse::<i64>().ok());
    let rate = rate.filter(|rate| (1..=1000).contains(rate)).unwrap_or(24);
    let edit_rate = value("EditRate").and_then(|text| {
        let mut numbers = text.split_whitespace().map(|n| n.parse::<f64>().ok());
        let rate = numbers.next()?? / numbers.next()??;
        Some(rate).filter(|rate| (1.0..=1000.0).contains(rate))
    });
    let mut reader = Reader {
        is_smpte: root.name == "SubtitleReel",
        per_second: rate,
        picture: 1.0 / edit_rate.unwrap_or(rate as f64),
        start: 0,
        warnings,
        cues: Vec::new(),
    };
    if reader.is_smpte {
        reader.start = match value("StartTime") {
            Some(text) => reader.time(&text).unwrap_or(0),
            None => {
                // It is one hour then. Files that start at 0 are wrong, but
                // there is no other way to read them.
                let hour = reader.time("01:00:00:00").unwrap_or(0);
                let mut is_later = true;
                root.each(&mut |element| {
                    let time = element.get("TimeIn").and_then(|time| reader.time(time));
                    is_later &= time.is_none_or(|time| time >= hour);
                });
                if is_later { hour } else { 0 }
            }
        };
    }
    reader.read(root, &Look::default());
    reader.cues
}

impl Reader<'_> {
    fn time(&self, text: &str) -> Option<i64> {
        let mut scan = Scan(text.trim());
        let seconds = scan.clock()?;
        let time = if scan.text(".").is_some() {
            seconds + scan.fraction()?
        } else {
            scan.text(":")?;
            let rest = scan.number()?;
            if self.is_smpte {
                let count = (seconds / SECOND * self.per_second + rest) as f64;
                (count * self.picture * SECOND as f64).round() as i64
            } else {
                seconds + rest * SECOND / 250
            }
        };
        scan.0.is_empty().then_some(time)
    }

    fn warn(&mut self, element: &Element, kind: WarningKind) {
        self.warnings.push(Warning {
            line: element.line,
            kind,
        });
    }

    /// Reads everything outside of the subtitles.
    fn read(&mut self, element: &Element, look: &Look) {
        let look = font(element, look);
        for child in element.elements() {
            if child.name != "Subtitle" {
                self.read(child, &look);
                continue;
            }
            let time = |name| self.time(child.get(name)?);
            let (Some(start), Some(end)) = (time("TimeIn"), time("TimeOut")) else {
                self.warn(child, WarningKind::BadTime);
                continue;
            };
            let (start, end) = (start - self.start, end - self.start);
            if end <= start || start < 0 {
                self.warn(child, WarningKind::BadTime);
                continue;
            }
            let mut lines = Vec::new();
            self.lines(child, &look, &mut lines);
            for cue in place(lines) {
                self.cues.push(Cue {
                    start,
                    end: Some(end),
                    id: child.get("SpotNumber").map(str::to_owned),
                    ..cue
                });
            }
        }
    }

    /// Reads the lines of a subtitle.
    fn lines(&mut self, element: &Element, look: &Look, lines: &mut Vec<Line>) {
        for child in element.elements() {
            match child.name {
                "Font" => self.lines(child, &font(child, look), lines),
                "Image" => self.warn(child, WarningKind::Picture),
                "Text" => {
                    let mut text = Lines::default();
                    write(child, look, &mut text);
                    let text = text.finish();
                    if !text.is_empty() {
                        lines.push(self.line(child, look, text));
                    }
                }
                _ => {}
            }
        }
    }

    fn line(&self, element: &Element, look: &Look, text: Vec<crate::Span>) -> Line {
        let part = |name| {
            let value = element.get(name)?.trim().parse::<f64>().ok()?;
            Some((value / 100.0).clamp(-1.0, 1.0))
        };
        let size = look.size.unwrap_or(SIZE / HEIGHT);
        let y = part("VPosition").unwrap_or(0.0);
        let edge = match element.get("VAlign") {
            Some("top") => Edge::Top,
            Some("bottom") => Edge::Bottom,
            _ => Edge::Middle,
        };
        // SMPTE measures to the base line of the text.
        let y = match (edge, self.is_smpte) {
            (Edge::Top, false) => y,
            (Edge::Top, true) => y - size * (1.0 - DESCENT),
            (Edge::Middle, false) => 0.5 + y,
            (Edge::Middle, true) => 0.5 + y - size * (0.5 - DESCENT),
            (Edge::Bottom, false) => 1.0 - y,
            (Edge::Bottom, true) => 1.0 - y + size * DESCENT,
        };
        let writing = match element.get("Direction") {
            Some("ttb" | "btt") => Writing::VerticalFromRight,
            _ => Writing::Horizontal,
        };
        Line {
            align: match element.get("HAlign") {
                Some("left") => Align::Left,
                Some("right") => Align::Right,
                _ => Align::Center,
            },
            x: part("HPosition").unwrap_or(0.0),
            edge,
            y,
            size,
            cue: Cue {
                text,
                place: Place {
                    writing,
                    ..Place::default()
                },
                ..Cue::default()
            },
        }
    }
}

/// Reads the attributes of a `Font` element, or nothing from others.
fn font(element: &Element, look: &Look) -> Look {
    let mut look = look.clone();
    if element.name != "Font" {
        return look;
    }
    let is = |name, wanted: &str| element.get(name).map(|value| value == wanted);
    look.italic = element
        .get("Italic")
        .map_or(look.italic, |value| value != "no");
    look.bold = is("Weight", "bold").unwrap_or(look.bold);
    look.underline = is("Underline", "yes")
        .or(is("Underlined", "yes"))
        .unwrap_or(look.underline);
    let size = element
        .get("Size")
        .and_then(|size| size.trim().parse().ok());
    look.size = size
        .map(|size: f64| (size / HEIGHT).clamp(0.001, 1.0))
        .or(look.size);
    let color = element.get("Color").and_then(|color| {
        let color = u32::from_str_radix(color.trim(), 16).ok()?;
        let [a, r, g, b] = color.to_be_bytes();
        Some(Color { r, g, b, a })
    });
    look.color = color.or(look.color);
    look
}

fn write(element: &Element, look: &Look, lines: &mut Lines) {
    for child in &element.children {
        match child {
            Node::Text(text) => lines.text(text, look, false),
            Node::Element(child) => match child.name {
                "Space" => lines.text(" ", look, true),
                // The reading of difficult characters goes behind them.
                "Rt" => {
                    lines.text("(", look, true);
                    write(child, look, lines);
                    lines.text(")", look, true);
                }
                _ => write(child, &font(child, look), lines),
            },
        }
    }
}

/// Turns lines that belong together into one cue.
fn place(mut lines: Vec<Line>) -> Vec<Cue> {
    lines.sort_by(|a, b| a.y.total_cmp(&b.y));
    // The cues with the first and the last of their lines.
    let mut groups: Vec<(Line, f64)> = Vec::new();
    for line in lines {
        let fits = |(first, last): &&mut (Line, f64)| {
            let distance = line.y - *last;
            first.align == line.align
                && first.edge == line.edge
                && first.x == line.x
                && first.cue.place.writing == line.cue.place.writing
                && (line.size * 0.5..line.size * 2.2).contains(&distance)
        };
        match groups.iter_mut().rev().take(10).find(fits) {
            Some((first, last)) => {
                join(&mut first.cue.text, &line.cue.text);
                *last = line.y;
            }
            None => {
                let y = line.y;
                groups.push((line, y));
            }
        }
    }
    let cue = |(first, last): (Line, f64)| {
        let mut cue = first.cue;
        let x = first.x;
        cue.place.align = first.align;
        cue.place.edge = first.edge;
        let y = match first.edge {
            Edge::Top => first.y,
            Edge::Middle => (first.y + last) / 2.0,
            Edge::Bottom => last,
        };
        cue.place.y = Some(y.clamp(0.0, 1.0));
        cue.place.area = match first.align {
            _ if x == 0.0 => None,
            Align::Left => Some((x.max(0.0), 1.0)),
            Align::Right => Some((0.0, 1.0 - x.max(0.0))),
            Align::Center => {
                let x = (0.5 + x).clamp(0.0, 1.0);
                let half = x.min(1.0 - x);
                Some((x - half, x + half))
            }
        };
        cue
    };
    groups.into_iter().map(cue).collect()
}
