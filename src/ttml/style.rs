//! The styles of TTML, and the places of its regions.

use std::collections::HashMap;

use crate::cue::{Align, Edge, Look, Place, Writing};
use crate::xml::Element;
use crate::{Color, Options};

/// Attributes with their values, each at most once.
pub(super) type Pairs<'a> = Vec<(&'a str, &'a str)>;

/// The styles that have an effect here.
const NAMES: [&str; 23] = [
    "backgroundColor",
    "backgroundImage",
    "backgroundImageHorizontal",
    "backgroundImageVertical",
    "color",
    "direction",
    "display",
    "displayAlign",
    "extent",
    "fontFamily",
    "fontSize",
    "fontStyle",
    "fontWeight",
    "forcedDisplay",
    "opacity",
    "origin",
    "padding",
    "position",
    "ruby",
    "textAlign",
    "textDecoration",
    "visibility",
    "writingMode",
];

pub(super) fn set<'a>(pairs: &mut Pairs<'a>, name: &'a str, value: &'a str) {
    match pairs.iter_mut().find(|pair| pair.0 == name) {
        Some(pair) => pair.1 = value,
        None => pairs.push((name, value)),
    }
}

pub(super) fn get<'a>(pairs: &Pairs<'a>, name: &str) -> Option<&'a str> {
    pairs.iter().find(|pair| pair.0 == name).map(|pair| pair.1)
}

/// The named styles of a document.
pub(super) struct Sheet<'a> {
    elements: HashMap<&'a str, &'a Element<'a>>,
    /// Those that are already put together. One that refers to itself is empty.
    done: HashMap<&'a str, Pairs<'a>>,
    pub initial: Pairs<'a>,
}

impl<'a> Sheet<'a> {
    pub fn new(head: Option<&'a Element<'a>>) -> Sheet<'a> {
        let mut sheet = Sheet {
            elements: HashMap::new(),
            done: HashMap::new(),
            initial: Pairs::new(),
        };
        if let Some(head) = head {
            head.each(&mut |element| match (element.name, element.get("id")) {
                ("style", Some(id)) => {
                    sheet.elements.entry(id).or_insert(element);
                }
                ("initial", _) => own(element, &mut sheet.initial),
                _ => {}
            });
        }
        sheet
    }

    /// All styles that an element has itself or refers to.
    pub fn pairs(&mut self, element: &'a Element<'a>) -> Pairs<'a> {
        self.nested_pairs(element, 0)
    }

    fn nested_pairs(&mut self, element: &'a Element<'a>, depth: usize) -> Pairs<'a> {
        let mut pairs = Pairs::new();
        let references = element.get("style").unwrap_or_default();
        for id in references.split_whitespace().take(100) {
            if !self.done.contains_key(id)
                && let Some((&id, &style)) = self.elements.get_key_value(id)
                && depth < 50
            {
                self.done.insert(id, Pairs::new());
                let found = self.nested_pairs(style, depth + 1);
                self.done.insert(id, found);
            }
            for (name, value) in self.done.get(id).into_iter().flatten() {
                set(&mut pairs, name, value);
            }
        }
        // Regions have styles as elements inside.
        if element.name == "region" {
            for style in element.elements().filter(|e| e.name == "style").take(1000) {
                for (name, value) in self.nested_pairs(style, depth + 1) {
                    set(&mut pairs, name, value);
                }
            }
        }
        own(element, &mut pairs);
        pairs
    }
}

fn own<'a>(element: &'a Element<'a>, pairs: &mut Pairs<'a>) {
    for (name, value) in element.attributes() {
        if NAMES.contains(&name) {
            set(pairs, name, value.trim());
        }
    }
}

/// The measures that lengths refer to.
#[derive(Clone, Copy, Debug)]
pub(super) struct Screen {
    pub width: f64,
    pub height: f64,
    columns: f64,
    rows: f64,
    /// Whether the document gives the number of columns and rows.
    has_cells: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Axis {
    X,
    Y,
}

impl Screen {
    /// `size` is that of the video, if it is known.
    pub fn new(root: &Element, size: Option<(u32, u32)>) -> Screen {
        let pair = |name| {
            let mut numbers = root.get(name)?.split_whitespace();
            let mut next = || {
                let number = numbers.next()?.trim_end_matches("px").parse::<f64>().ok();
                number.filter(|number| (1.0..=100_000.0).contains(number))
            };
            Some((next()?, next()?))
        };
        let cells = pair("cellResolution");
        let (columns, rows) = cells.unwrap_or((32.0, 15.0));
        let size = size.map(|(width, height)| (width.max(1).into(), height.max(1).into()));
        let (width, height) = pair("extent").or(size).unwrap_or_else(|| guess_size(root));
        Screen {
            width,
            height,
            columns,
            rows,
            has_cells: cells.is_some(),
        }
    }

    /// Reads a length as a part of the width or height of the screen. `whole`
    /// is what percentages refer to, and `size` is the size of the font.
    pub fn length(&self, text: &str, axis: Axis, whole: f64, size: f64) -> Option<f64> {
        let end = text.find(|c: char| c.is_ascii_alphabetic() || c == '%')?;
        let (number, unit) = text.split_at(end);
        let number = number.parse::<f64>().ok()?;
        let number = Some(number).filter(|number| number.abs() < 1e6)?;
        let (this, cells) = match axis {
            Axis::X => (self.width, self.columns),
            Axis::Y => (self.height, self.rows),
        };
        Some(match unit {
            "%" => number / 100.0 * whole,
            "px" => number / this,
            "c" => number / cells,
            "em" => number * size * self.height / this,
            "rh" | "vh" => number / 100.0 * self.height / this,
            "rw" | "vw" => number / 100.0 * self.width / this,
            _ => return None,
        })
    }
}

/// Finds a usual video size for a document that has pixels but does not say how
/// many the screen has.
fn guess_size(root: &Element) -> (f64, f64) {
    let (mut right, mut bottom) = (0f64, 0f64);
    root.each(&mut |element| {
        let pair = |name| {
            let mut numbers = element.get(name).unwrap_or_default().split_whitespace();
            let mut next = || {
                let number = numbers.next()?.strip_suffix("px")?.parse::<f64>().ok();
                number.filter(|number| (0.0..=100_000.0).contains(number))
            };
            (next().unwrap_or(0.0), next().unwrap_or(0.0))
        };
        let ((x, y), (width, height)) = (pair("origin"), pair("extent"));
        right = right.max(x + width);
        bottom = bottom.max(y + height);
    });
    let sizes = [(640.0, 480.0), (1280.0, 720.0), (1920.0, 1080.0)];
    let fits = |size: &&(f64, f64)| right <= size.0 && bottom <= size.1;
    match sizes.iter().find(fits) {
        _ if right == 0.0 => sizes[2],
        Some(size) => *size,
        None => (3840.0, 2160.0),
    }
}

/// What text gets from the elements around it.
#[derive(Clone, Debug)]
pub(super) struct Style {
    pub look: Look,
    pub align: Option<Align>,
    is_right_to_left: bool,
    /// `start` and `end` depend on the direction, which can change later.
    is_logical: bool,
    pub is_visible: bool,
    pub is_displayed: bool,
    pub is_forced: bool,
    opacity: f64,
}

impl Style {
    pub fn new(screen: &Screen) -> Style {
        let mut look = Look::default();
        if screen.has_cells {
            look.size = Some(1.0 / screen.rows).filter(|size| (0.001..=1.0).contains(size));
        }
        Style {
            look,
            align: None,
            is_right_to_left: false,
            is_logical: false,
            is_visible: true,
            is_displayed: true,
            is_forced: false,
            opacity: 1.0,
        }
    }

    pub fn size(&self, screen: &Screen) -> f64 {
        self.look.size.unwrap_or(1.0 / screen.rows)
    }

    pub fn apply(&mut self, pairs: &Pairs, screen: &Screen) {
        for &(name, value) in pairs {
            let look = &mut self.look;
            match name {
                "color" => look.color = color(value).or(look.color),
                // Of several backgrounds, only the innermost one is drawn.
                "backgroundColor" => {
                    let color = color(value).filter(|color| color.a > 0);
                    look.background = color.or(look.background);
                }
                "fontStyle" => look.italic = matches!(value, "italic" | "oblique"),
                "fontWeight" => look.bold = value == "bold",
                "fontFamily" => look.font = font(value),
                "fontSize" => {
                    // A second value is the height.
                    let value = value.split_whitespace().last().unwrap_or_default();
                    let size = look.size.unwrap_or(1.0 / screen.rows);
                    let size = screen.length(value, Axis::Y, size, size);
                    look.size = size.map(|size| size.clamp(0.001, 1.0)).or(look.size);
                }
                "textDecoration" => {
                    for value in value.split_whitespace() {
                        match value {
                            "none" => (look.underline, look.strike_out) = (false, false),
                            "underline" => look.underline = true,
                            "noUnderline" => look.underline = false,
                            "lineThrough" => look.strike_out = true,
                            "noLineThrough" => look.strike_out = false,
                            _ => {}
                        }
                    }
                }
                "textAlign" => {
                    self.is_logical = matches!(value, "start" | "end");
                    self.align = match value {
                        "left" | "start" | "justify" => Some(Align::Left),
                        "center" => Some(Align::Center),
                        "right" | "end" => Some(Align::Right),
                        _ => self.align,
                    };
                }
                "direction" => self.is_right_to_left = value == "rtl",
                "writingMode" => self.is_right_to_left = matches!(value, "rl" | "rltb"),
                "visibility" => self.is_visible = value != "hidden",
                "display" => self.is_displayed &= value != "none",
                "forcedDisplay" => self.is_forced = value == "true",
                "opacity" => {
                    let value = value.parse::<f64>().ok();
                    self.opacity *= value.map_or(1.0, |value| value.clamp(0.0, 1.0));
                }
                _ => {}
            }
        }
    }

    pub fn align(&self) -> Option<Align> {
        match self.align {
            Some(Align::Left) if self.is_logical && self.is_right_to_left => Some(Align::Right),
            Some(Align::Right) if self.is_logical && self.is_right_to_left => Some(Align::Left),
            None if self.is_right_to_left => Some(Align::Right),
            align => align,
        }
    }

    /// The look with the opacity, or nothing if the text is invisible.
    pub fn visible_look(&self) -> Option<Look> {
        if !self.is_visible || !self.is_displayed || self.opacity == 0.0 {
            return None;
        }
        let mut look = self.look.clone();
        if self.opacity < 1.0 {
            let fade = |color: Color| Color {
                a: (f64::from(color.a) * self.opacity).round() as u8,
                ..color
            };
            look.color = Some(fade(look.color.unwrap_or(Color::rgb(255, 255, 255))));
            look.background = look.background.map(fade);
        }
        Some(look)
    }
}

/// Reads a color. Unlike in CSS, the opacity goes up to 255.
fn color(text: &str) -> Option<Color> {
    let Some(values) = text.strip_prefix("rgba(") else {
        return Color::parse(text);
    };
    let mut values = values.trim_end_matches(')').split(',').map(|value| {
        let value = value.trim().parse::<f64>().ok()?;
        Some(value.round().clamp(0.0, 255.0) as u8)
    });
    let mut next = || values.next()?;
    Some(Color::from_rgba([next()?, next()?, next()?, next()?]))
}

/// Takes the first of the fonts. Some names only stand for a kind of font.
fn font(list: &str) -> Option<String> {
    let name = list.split(',').next()?.trim().trim_matches(['"', '\'']);
    let name = match name {
        "" | "default" | "sansSerif" | "proportionalSansSerif" => return None,
        "monospace" | "monospaceSansSerif" | "monospaceSerif" => "Courier New",
        "serif" | "proportionalSerif" => "Times New Roman",
        _ => name,
    };
    Some(name.to_owned())
}

/// The area of a region, as parts of the screen.
#[derive(Clone, Copy, Debug)]
pub(super) struct Area {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Finds the area of a region. `None` if it has none, which is the whole screen.
pub(super) fn area(pairs: &Pairs, screen: &Screen, size: f64) -> Option<Area> {
    let two = |text: &str| {
        let mut values = text.split_whitespace();
        let x = screen.length(values.next()?, Axis::X, 1.0, size)?;
        let y = screen.length(values.next()?, Axis::Y, 1.0, size)?;
        Some((x, y))
    };
    let extent = get(pairs, "extent").and_then(two);
    let extent = extent.map(|(width, height)| (width.clamp(0.0, 1.0), height.clamp(0.0, 1.0)));
    let room = extent.unwrap_or((1.0, 1.0));
    let origin = get(pairs, "origin").and_then(two).or_else(|| {
        let text = get(pairs, "position")?;
        position(text, room, screen, size)
    });
    if extent.is_none() && origin.is_none() {
        return None;
    }
    let (x, y) = origin.unwrap_or((0.0, 0.0));
    let (x, y) = (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0));
    Some(Area {
        x,
        y,
        width: room.0.min(1.0 - x),
        height: room.1.min(1.0 - y),
    })
}

/// Reads a position as in CSS, such as `center` or `left 10% bottom 5%`.
fn position(text: &str, room: (f64, f64), screen: &Screen, size: f64) -> Option<(f64, f64)> {
    let words: Vec<&str> = text.split_whitespace().take(5).collect();
    let is_edge = |word: &str| matches!(word, "left" | "right" | "top" | "bottom" | "center");
    let free = (1.0 - room.0, 1.0 - room.1);
    let offset = |word: &str, axis| {
        let free = if axis == Axis::X { free.0 } else { free.1 };
        screen.length(word, axis, free, size)
    };
    let (mut x, mut y) = (None, None);
    let mut at = 0;
    while let Some(&word) = words.get(at) {
        at += 1;
        // With three or four words, an offset follows its edge.
        let next = words.get(at).filter(|next| !is_edge(next));
        let next = next.filter(|_| words.len() > 2 && is_edge(word) && word != "center");
        at += usize::from(next.is_some());
        let from = |axis| next.map_or(Some(0.0), |next| offset(next, axis));
        match word {
            "left" => x = Some(from(Axis::X)?),
            "right" => x = Some(free.0 - from(Axis::X)?),
            "top" => y = Some(from(Axis::Y)?),
            "bottom" => y = Some(free.1 - from(Axis::Y)?),
            "center" => {}
            _ if at == 1 => x = Some(offset(word, Axis::X)?),
            _ => y = Some(offset(word, Axis::Y)?),
        }
    }
    Some((x.unwrap_or(free.0 / 2.0), y.unwrap_or(free.1 / 2.0)))
}

/// Finds the place for the text of a region. `align` is that of the paragraph.
pub(super) fn place(pairs: &Pairs, screen: &Screen, style: &Style, align: Option<Align>) -> Place {
    let size = style.size(screen);
    let area = area(pairs, screen, size);
    let writing = match get(pairs, "writingMode") {
        Some("tb" | "tbrl") => Writing::VerticalFromRight,
        Some("tblr") => Writing::VerticalFromLeft,
        _ => Writing::Horizontal,
    };
    let edge = match get(pairs, "displayAlign") {
        Some("before") => Some(Edge::Top),
        Some("center") => Some(Edge::Middle),
        Some("after") => Some(Edge::Bottom),
        // The standard says that it is the top. But documents that say nothing
        // about places at all are made for players that use the bottom.
        _ => area.map(|_| Edge::Top),
    };
    let Some(Area {
        x,
        y,
        width,
        height,
    }) = area
    else {
        return Place {
            align: align.unwrap_or_default(),
            edge: edge.unwrap_or_default(),
            writing,
            ..Place::default()
        };
    };
    let padding = get(pairs, "padding").unwrap_or_default();
    let sides: Vec<&str> = padding.split_whitespace().take(4).collect();
    // From the top, clockwise. Fewer values stand for several sides.
    let side = |i: usize, axis, whole| {
        let index = [[0, 0, 0, 0], [0, 1, 0, 1], [0, 1, 2, 1], [0, 1, 2, 3]];
        let index = index.get(sides.len().checked_sub(1)?)?[i];
        screen.length(sides[index], axis, whole, size)
    };
    let side = |i, axis, whole: f64| side(i, axis, whole).unwrap_or(0.0).clamp(0.0, whole / 2.0);
    let (left, right) = (
        x + side(3, Axis::X, width),
        x + width - side(1, Axis::X, width),
    );
    let (top, bottom) = (
        y + side(0, Axis::Y, height),
        y + height - side(2, Axis::Y, height),
    );
    let edge = edge.unwrap_or_default();
    let y = match edge {
        Edge::Top => top,
        Edge::Middle => (top + bottom) / 2.0,
        Edge::Bottom => bottom,
    };
    // At the very edge, the player keeps its usual distance.
    let is_inside = |value: f64| value > 0.001 && value < 0.999;
    Place {
        align: align.unwrap_or(Align::Left),
        edge,
        y: Some(y).filter(|y| is_inside(*y)),
        area: (is_inside(left) || is_inside(right)).then_some((left, right)),
        writing,
    }
}

/// The settings of the app that matter for a document.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Video {
    pub frame_rate: Option<f64>,
    pub size: Option<(u32, u32)>,
}

impl From<&Options> for Video {
    fn from(options: &Options) -> Video {
        Video {
            frame_rate: options.frame_rate,
            size: None,
        }
    }
}
