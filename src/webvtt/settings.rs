//! Where cues go.

use crate::ass::FONT_SIZE;
use crate::cue::{Align, Edge, Place, Writing};

/// Space between the lines that cues count.
const LINE: f64 = FONT_SIZE;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Line {
    /// Counted from the top, or from the bottom if negative.
    Number(f64),
    Part(f64),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum TextAlign {
    Start,
    Center,
    End,
    Left,
    Right,
}

/// The settings of a cue.
#[derive(Debug)]
pub(super) struct Settings<'a> {
    writing: Writing,
    line: Option<Line>,
    line_align: Edge,
    position: Option<f64>,
    position_align: Option<Align>,
    size: f64,
    align: TextAlign,
    region: &'a str,
}

/// A part of the picture for some cues.
#[derive(Debug)]
pub(super) struct Region {
    pub id: String,
    width: f64,
    lines: f64,
    /// The point of the region that is at `viewport_anchor`.
    anchor: (f64, f64),
    viewport_anchor: (f64, f64),
}

/// Splits settings into names and values, of which neither can be empty.
fn pairs(text: &str) -> impl Iterator<Item = (&str, &str)> {
    let pairs = text
        .split_ascii_whitespace()
        .filter_map(|setting| setting.split_once(':'));
    pairs.filter(|(name, value)| !name.is_empty() && !value.is_empty())
}

/// Reads digits, which can have a dot in between.
fn number(text: &str) -> Option<f64> {
    let is_number = text.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        && !text.starts_with('.')
        && !text.ends_with('.');
    let value = text.parse::<f64>().ok().filter(|_| is_number)?;
    value.is_finite().then_some(value)
}

fn percentage(text: &str) -> Option<f64> {
    let value = number(text.strip_suffix('%')?)?;
    (value <= 100.0).then_some(value / 100.0)
}

fn line_number(text: &str) -> Option<f64> {
    match text.strip_prefix('-') {
        Some(text) => number(text).map(|number| -number),
        None => number(text),
    }
}

impl<'a> Settings<'a> {
    pub fn parse(text: &'a str) -> Settings<'a> {
        let mut settings = Settings {
            writing: Writing::Horizontal,
            line: None,
            line_align: Edge::Top,
            position: None,
            position_align: None,
            size: 1.0,
            align: TextAlign::Center,
            region: "",
        };
        for (name, value) in pairs(text) {
            // One that makes no sense is left out.
            let _ = settings.set(name, value);
        }
        settings
    }

    fn set(&mut self, name: &str, value: &'a str) -> Option<()> {
        let (first, second) = match value.split_once(',') {
            Some((first, second)) => (first, Some(second)),
            None => (value, None),
        };
        match name {
            "vertical" => {
                self.writing = match value {
                    "rl" => Writing::VerticalFromRight,
                    "lr" => Writing::VerticalFromLeft,
                    _ => return None,
                }
            }
            "line" => {
                let align = match second {
                    None => self.line_align,
                    Some("start") => Edge::Top,
                    Some("center") => Edge::Middle,
                    Some("end") => Edge::Bottom,
                    Some(_) => return None,
                };
                let line = match percentage(first) {
                    Some(part) => Line::Part(part),
                    None => Line::Number(line_number(first)?),
                };
                self.line = Some(line);
                self.line_align = align;
            }
            "position" => {
                let align = match second {
                    None => self.position_align,
                    Some("line-left" | "start") => Some(Align::Left),
                    Some("center" | "middle") => Some(Align::Center),
                    Some("line-right" | "end") => Some(Align::Right),
                    Some(_) => return None,
                };
                self.position = Some(percentage(first)?);
                self.position_align = align;
            }
            "size" => self.size = percentage(value)?,
            "align" => {
                self.align = match value {
                    "start" => TextAlign::Start,
                    // The second one is from an old version.
                    "center" | "middle" => TextAlign::Center,
                    "end" => TextAlign::End,
                    "left" => TextAlign::Left,
                    "right" => TextAlign::Right,
                    _ => return None,
                }
            }
            "region" => self.region = value,
            _ => {}
        }
        Some(())
    }

    pub fn place(&self, regions: &[Region], is_right_to_left: bool) -> Place {
        let align = match (self.align, is_right_to_left) {
            (TextAlign::Left, _) | (TextAlign::Start, false) | (TextAlign::End, true) => {
                Align::Left
            }
            (TextAlign::Right, _) | (TextAlign::End, false) | (TextAlign::Start, true) => {
                Align::Right
            }
            (TextAlign::Center, _) => Align::Center,
        };
        let position = self.position.unwrap_or(match align {
            Align::Left => 0.0,
            Align::Center => 0.5,
            Align::Right => 1.0,
        });
        let position_align = self.position_align.unwrap_or(align);
        let room = match position_align {
            Align::Left => 1.0 - position,
            Align::Center => position.min(1.0 - position) * 2.0,
            Align::Right => position,
        };
        let size = self.size.min(room);
        let start = match position_align {
            Align::Left => position,
            Align::Center => position - size / 2.0,
            Align::Right => position - size,
        };
        let mut place = Place {
            align,
            // The whole width is what the player chooses, with a small margin.
            area: (size < 1.0).then_some((start, start + size)),
            writing: self.writing,
            ..Place::default()
        };

        let is_horizontal = self.writing == Writing::Horizontal;
        let region = regions
            .iter()
            .find(|region| !region.id.is_empty() && region.id == self.region);
        // These settings take a cue out of its region.
        let region = region.filter(|_| is_horizontal && self.line.is_none() && self.size == 1.0);
        if let Some(region) = region {
            let left = region.viewport_anchor.0 - region.anchor.0 * region.width;
            let inside = |part: f64| (left + part * region.width).clamp(0.0, 1.0);
            place.area = Some((inside(start), inside(start + size)));
            let height = region.lines * LINE;
            let top = region.viewport_anchor.1 - region.anchor.1 * height;
            // Regions fill up from below.
            place.y = Some((top + height).clamp(0.0, 1.0));
            return place;
        }
        if !is_horizontal {
            // Here the settings are about the other directions.
            return Place {
                writing: self.writing,
                ..Place::default()
            };
        }
        match self.line {
            None => {}
            Some(Line::Part(part)) => {
                place.edge = self.line_align;
                place.y = Some(part);
            }
            Some(Line::Number(number)) if number >= 0.0 => {
                place.edge = Edge::Top;
                place.y = Some((number * LINE).min(1.0 - LINE));
            }
            Some(Line::Number(number)) => {
                place.y = Some((1.0 + (number + 1.0) * LINE).max(LINE));
            }
        }
        place
    }
}

impl Region {
    /// Reads the settings of a region, which can be on several lines.
    pub fn parse(lines: &[&str]) -> Region {
        let mut region = Region {
            id: String::new(),
            width: 1.0,
            lines: 3.0,
            anchor: (0.0, 1.0),
            viewport_anchor: (0.0, 1.0),
        };
        let pair = |text: &str| {
            let (x, y) = text.split_once(',')?;
            Some((percentage(x)?, percentage(y)?))
        };
        for (name, value) in lines.iter().flat_map(|line| pairs(line)) {
            match name {
                "id" => region.id = value.to_owned(),
                "width" => region.width = percentage(value).unwrap_or(region.width),
                "lines" => {
                    let is_whole = value.bytes().all(|b| b.is_ascii_digit());
                    let lines = number(value).filter(|_| is_whole);
                    region.lines = lines.map_or(region.lines, |lines| lines.min(u32::MAX.into()));
                }
                "regionanchor" => region.anchor = pair(value).unwrap_or(region.anchor),
                "viewportanchor" => {
                    region.viewport_anchor = pair(value).unwrap_or(region.viewport_anchor);
                }
                _ => {}
            }
        }
        region
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(text: &str) -> Place {
        Settings::parse(text).place(&[], false)
    }

    #[test]
    fn areas() {
        assert_eq!(place("").area, None);
        assert_eq!(place("size:50%").area, Some((0.25, 0.75)));
        assert_eq!(place("position:20%").area, Some((0.0, 0.4)));
        assert_eq!(place("position:20% align:start").area, Some((0.2, 1.0)));
        assert_eq!(
            place("position:80%,line-right size:50%").area,
            Some((0.8 - 0.5, 0.8))
        );
        assert_eq!(place("position:120% size:x").area, None);
    }

    #[test]
    fn line_numbers() {
        assert_eq!((place("").edge, place("").y), (Edge::Bottom, None));
        let second = place("line:1");
        assert_eq!((second.edge, second.y), (Edge::Top, Some(LINE)));
        let last = place("line:-1");
        assert_eq!((last.edge, last.y), (Edge::Bottom, Some(1.0)));
        let part = place("line:40%,center");
        assert_eq!((part.edge, part.y), (Edge::Middle, Some(0.4)));
        assert_eq!(place("line:1.5").y, Some(1.5 * LINE));
        assert_eq!(place("line:99999999999").y, Some(1.0 - LINE));
        for text in ["5x", "1.", ".5", "1..5", "--1", "1e2", "101%", "-0%"] {
            assert_eq!(place(&format!("line:{text}")).y, None, "{text}");
        }
    }

    #[test]
    fn right_to_left() {
        let settings = Settings::parse("align:start");
        assert_eq!(settings.place(&[], true).align, Align::Right);
    }
}
