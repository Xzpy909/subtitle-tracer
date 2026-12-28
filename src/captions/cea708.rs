//! CEA-708, the captions of digital television. The rules are those of 47 CFR
//! 79.102.

use std::collections::BTreeMap;

use super::{MARGIN, PEN, ROW};
use crate::Color;
use crate::cue::{Align, Cue, Edge, Writing};
use crate::grid::{BLACK, Cell, Pen, Row, cue, extent, put, text};
use crate::scan::SECOND;

/// A window cannot be wider than this.
const COLUMNS: usize = 64;

/// Takes packets apart, which are spread over several pictures.
#[derive(Debug)]
pub(super) struct Decoder {
    packet: Vec<u8>,
    /// How long the packet is going to be.
    size: usize,
    /// The number of the last packet, from 0 to 3.
    number: Option<u8>,
    services: BTreeMap<u8, Service>,
    /// Whether the video is wider than 4:3.
    pub is_wide: bool,
}

impl Default for Decoder {
    fn default() -> Decoder {
        Decoder {
            packet: Vec::new(),
            size: 0,
            number: None,
            services: BTreeMap::new(),
            is_wide: true,
        }
    }
}

impl Decoder {
    pub fn read_pair(&mut self, is_start: bool, pair: [u8; 2], time: i64) {
        if is_start {
            self.packet.clear();
            self.size = match pair[0] & 63 {
                0 => 128,
                size => usize::from(size) * 2,
            };
        }
        if self.packet.len() < self.size {
            self.packet.extend(pair);
            if self.packet.len() == self.size {
                let packet = std::mem::take(&mut self.packet);
                self.size = 0;
                self.read_packet(&packet, time);
            }
        }
    }

    fn read_packet(&mut self, packet: &[u8], time: i64) {
        let number = packet[0] >> 6;
        if self.number.is_some_and(|last| (last + 1) & 3 != number) {
            // Something is missing, so what is there does not go on here.
            for service in self.services.values_mut() {
                service.input.clear();
            }
        }
        self.number = Some(number);
        let mut rest = &packet[1..];
        while let [header, blocks @ ..] = rest {
            let size = usize::from(header & 31);
            let mut number = header >> 5;
            rest = blocks;
            if number == 0 || size == 0 {
                break;
            }
            if number == 7 {
                let [extended, blocks @ ..] = rest else { break };
                number = extended & 63;
                rest = blocks;
            }
            let Some((block, blocks)) = rest.split_at_checked(size) else {
                break;
            };
            rest = blocks;
            if number > 0 {
                let service = self.services.entry(number).or_default();
                service.push(block);
                service.run(time);
            }
        }
    }

    /// Goes on with services that were waiting. Gives the text of all that
    /// changed.
    pub fn run(&mut self, time: i64) -> Vec<(u8, Vec<Cue>)> {
        let is_wide = self.is_wide;
        let changed = self.services.iter_mut().filter_map(|(&number, service)| {
            service.run(time);
            let is_changed = std::mem::take(&mut service.is_changed);
            is_changed.then(|| (number, service.cues(is_wide)))
        });
        changed.collect()
    }
}

/// Captions of one kind, with up to eight windows.
#[derive(Debug, Default)]
struct Service {
    windows: [Option<Window>; 8],
    current: usize,
    /// What could not be read yet, because the rest is missing or it is not time
    /// yet.
    input: Vec<u8>,
    /// When to go on.
    wait: Option<i64>,
    is_changed: bool,
}

/// How many bytes a code consists of. `None` if that cannot be known yet.
fn length(input: &[u8]) -> Option<usize> {
    Some(match *input.first()? {
        0x10 => match *input.get(1)? {
            0x08..=0x0f => 3,
            0x10..=0x17 => 4,
            0x18..=0x1f => 5,
            0x80..=0x87 => 6,
            0x88..=0x8f => 7,
            0x90..=0x9f => 3 + usize::from(*input.get(2)? & 31),
            _ => 2,
        },
        0x11..=0x17 => 2,
        0x18..=0x1f => 3,
        0x88..=0x8d => 2,
        0x90 | 0x92 => 3,
        0x91 => 4,
        0x97 => 5,
        0x98..=0x9f => 7,
        _ => 1,
    })
}

impl Service {
    fn push(&mut self, block: &[u8]) {
        self.input.extend(block);
        if self.wait.is_none() {
            return;
        }
        // Too much text, and codes for this, end the waiting.
        let mut at = 0;
        while let Some(length) = self.input.get(at..).and_then(length) {
            if matches!(self.input[at], 0x8e | 0x8f) {
                self.wait = None;
            }
            at += length;
        }
        if self.input.len() >= 128 {
            self.wait = None;
        }
    }

    fn run(&mut self, time: i64) {
        let input = std::mem::take(&mut self.input);
        let mut rest = input.as_slice();
        while self.wait.is_none_or(|end| time >= end) {
            self.wait = None;
            let Some(length) = length(rest).filter(|&length| length <= rest.len()) else {
                break;
            };
            let (code, after) = rest.split_at(length);
            rest = after;
            self.code(code, time);
        }
        self.input = rest.to_vec();
    }

    fn code(&mut self, code: &[u8], time: i64) {
        match *code {
            [0x8d, tenths] => {
                self.wait = Some(time.saturating_add(i64::from(tenths) * SECOND / 10));
            }
            [0x8f] => {
                self.windows = Default::default();
                self.is_changed = true;
            }
            [number @ 0x80..=0x87] => {
                let number = usize::from(number & 7);
                if self.windows[number].is_some() {
                    self.current = number;
                }
            }
            [action @ 0x88..=0x8c, windows] => {
                for (i, window) in self.windows.iter_mut().enumerate() {
                    if windows >> i & 1 == 0 {
                        continue;
                    }
                    if action == 0x8c {
                        *window = None;
                    } else if let Some(window) = window {
                        match action {
                            0x88 => window.rows.fill(Row::new()),
                            0x89 => window.is_visible = true,
                            0x8a => window.is_visible = false,
                            _ => window.is_visible ^= true,
                        }
                    }
                }
                self.is_changed = true;
            }
            [number @ 0x98..=0x9f, a, b, c, d, e, f] => {
                self.current = usize::from(number & 7);
                let window = &mut self.windows[self.current];
                window
                    .get_or_insert_with(Window::default)
                    .define([a, b, c, d, e, f]);
                self.is_changed = true;
            }
            _ => {
                if let Some(window) = &mut self.windows[self.current] {
                    window.code(code);
                    self.is_changed |= window.is_visible;
                }
            }
        }
    }

    fn cues(&self, is_wide: bool) -> Vec<Cue> {
        let windows = self.windows.iter().flatten();
        windows.filter_map(|window| window.cue(is_wide)).collect()
    }
}

#[derive(Debug)]
struct Window {
    is_visible: bool,
    /// Where it is, in percent or in cells of the picture.
    is_relative: bool,
    x: u8,
    y: u8,
    /// The point of the window that is there, from the top left to the bottom
    /// right.
    anchor: u8,
    columns: usize,
    rows: Vec<Row>,
    row: usize,
    column: usize,
    pen: Pen,
    align: Align,
    is_vertical: bool,
    /// Where text moves for a new line: right, left, down or up.
    scroll: u8,
    wraps: bool,
    fill: Color,
}

impl Default for Window {
    fn default() -> Window {
        let mut window = Window {
            is_visible: false,
            is_relative: false,
            x: 0,
            y: 0,
            anchor: 0,
            columns: 1,
            rows: vec![Row::new()],
            row: 0,
            column: 0,
            pen: PEN,
            align: Align::Left,
            is_vertical: false,
            scroll: 3,
            wraps: false,
            fill: BLACK,
        };
        window.set_style(1);
        window
    }
}

/// Two bits for the opacity, and two for each color. Captions for devices with
/// few colors have 2 as the largest number, so that is full brightness as well.
fn color(byte: u8) -> Color {
    let part = |shift: u8| [0, 85, 255, 255][usize::from(byte >> shift & 3)];
    let a = match byte >> 6 {
        2 => 128,
        3 => 0,
        // The other one blinks.
        _ => 255,
    };
    Color {
        r: part(4),
        g: part(2),
        b: part(0),
        a,
    }
}

impl Window {
    /// Creates or changes a window. Its text stays.
    fn define(&mut self, [flags, y, x, anchor, columns, styles]: [u8; 6]) {
        self.is_visible = flags & 0x20 != 0;
        self.is_relative = y & 0x80 != 0;
        self.y = y & 127;
        self.x = x;
        self.anchor = anchor >> 4;
        self.rows.resize(usize::from(anchor & 15) + 1, Row::new());
        self.row = self.row.min(self.rows.len() - 1);
        self.columns = usize::from(columns & 63) + 1;
        self.set_style(styles >> 3 & 7);
        match styles & 7 {
            0 => {}
            // Text without a background, and an outline instead.
            6 | 7 => {
                self.pen = Pen {
                    background: Color { a: 0, ..BLACK },
                    ..PEN
                }
            }
            _ => self.pen = PEN,
        }
    }

    /// Sets one of the styles that have a number. 0 changes nothing.
    fn set_style(&mut self, style: u8) {
        if style == 0 {
            return;
        }
        self.align = if matches!(style, 3 | 6) {
            Align::Center
        } else {
            Align::Left
        };
        self.wraps = matches!(style, 4..=6);
        self.is_vertical = style == 7;
        self.scroll = if style == 7 { 1 } else { 3 };
        let a = if matches!(style, 2 | 5) { 0 } else { 255 };
        self.fill = Color { a, ..BLACK };
    }

    fn code(&mut self, code: &[u8]) {
        match *code {
            [0x08] => {
                self.column = self.column.saturating_sub(1);
                if let Some(cell) = self.rows[self.row].get_mut(self.column) {
                    *cell = None;
                }
            }
            [0x0c] => {
                self.rows.fill(Row::new());
                self.row = 0;
                self.column = 0;
            }
            [0x0d] => self.start_line(),
            [0x0e] => {
                self.rows[self.row].clear();
                self.column = 0;
            }
            [0x18, a, b] => {
                let letter = char::from_u32(u32::from(a) << 8 | u32::from(b));
                self.write(letter.filter(|letter| !letter.is_control()).unwrap_or('_'));
            }
            [0x90, size, style] => {
                let size = match size & 3 {
                    0 => 0.7,
                    2 => 1.3,
                    _ => 1.0,
                };
                self.pen.size = ROW * size;
                self.pen.italic = style & 0x80 != 0;
                self.pen.underline = style & 0x40 != 0;
            }
            [0x91, letters, background, _] => {
                self.pen.color = color(letters);
                self.pen.background = color(background);
            }
            [0x92, row, column] => {
                self.row = usize::from(row & 15).min(self.rows.len() - 1);
                self.column = usize::from(column & 63);
            }
            [0x97, fill, _, layout, _] => {
                self.fill = color(fill);
                self.wraps = layout & 0x40 != 0;
                self.is_vertical = layout & 0x20 != 0;
                self.scroll = layout >> 2 & 3;
                self.align = match layout & 3 {
                    1 => Align::Right,
                    2 => Align::Center,
                    _ => Align::Left,
                };
            }
            // A transparent space, also one that does not break lines.
            [0x10, 0x20 | 0x21] => self.write_cell(None),
            [0x10, other @ (0x20..=0x7f | 0xa0..)] => self.write(extended(other)),
            [0x7f] => self.write('♪'),
            [letter @ (0x20..=0x7e | 0xa0..)] => self.write(letter.into()),
            _ => {}
        }
    }

    fn write(&mut self, letter: char) {
        if self.column >= self.columns && self.wraps {
            if letter == ' ' {
                self.start_line();
                return;
            }
            // The last word moves along.
            let row = &mut self.rows[self.row];
            let is_space = |cell: &Cell| cell.is_none_or(|(letter, _)| letter == ' ');
            let word = match row.iter().rposition(is_space) {
                Some(space) => row.split_off(space + 1),
                None => Row::new(),
            };
            self.start_line();
            self.column = word.len();
            self.rows[self.row] = word;
        }
        self.write_cell(Some((letter, self.pen)));
    }

    fn write_cell(&mut self, cell: Cell) {
        if self.column < COLUMNS {
            put(&mut self.rows[self.row], self.column, cell);
            self.column += 1;
        }
    }

    /// Goes to a new line, for which others can have to move.
    fn start_line(&mut self) {
        self.column = 0;
        let is_down = self.scroll == 2 && !self.is_vertical;
        let last = if is_down { 0 } else { self.rows.len() - 1 };
        if self.row != last {
            self.row = if is_down { self.row - 1 } else { self.row + 1 };
            return;
        }
        if is_down {
            self.rows.rotate_right(1);
        } else {
            self.rows.rotate_left(1);
        }
        self.rows[self.row].clear();
    }

    fn cue(&self, is_wide: bool) -> Option<Cue> {
        if !self.is_visible {
            return None;
        }
        let first = self.rows.iter().position(|row| extent(row).is_some())?;
        let last = self.rows.iter().rposition(|row| extent(row).is_some())?;
        // What is behind the text is what is behind the letters or the window.
        let mut rows = self.rows[first..=last].to_vec();
        let mut size: f64 = 0.0;
        for (_, pen) in rows.iter_mut().flatten().flatten() {
            if pen.background.a == 0 {
                pen.background = self.fill;
            }
            size = size.max(pen.size);
        }
        let lefts = rows.iter().filter_map(|row| Some(extent(row)?.0));
        let left = lefts.min().unwrap_or(0);
        let (cells, columns) = if is_wide {
            (210.0, 42.0)
        } else {
            (160.0, 32.0)
        };
        let position = |value: u8, cells: f64| {
            let whole = if self.is_relative { 100.0 } else { cells };
            MARGIN + 0.8 * f64::from(value) / whole
        };
        // Which part of the window is in front of the anchor.
        let (column, row) = (self.anchor.min(8) % 3, self.anchor.min(8) / 3);
        let width = 0.8 / columns * self.columns as f64;
        let x = position(self.x, cells) - width * f64::from(column) / 2.0;
        let y = position(self.y, 75.0) - size * self.rows.len() as f64 * f64::from(row) / 2.0;
        let y = y.max(0.0) + size * first as f64;
        let mut cue = match self.align {
            Align::Left => {
                let x = x.max(0.0) + 0.8 / columns * left as f64;
                cue(text(&rows, Some(left)), Align::Left, x, Edge::Top, y)
            }
            Align::Center => {
                let x = x + width / 2.0;
                cue(text(&rows, None), Align::Center, x, Edge::Top, y)
            }
            Align::Right => cue(text(&rows, None), Align::Right, x + width, Edge::Top, y),
        };
        if self.is_vertical {
            // New lines are on the side that text moves away from.
            cue.place.writing = if self.scroll == 0 {
                Writing::VerticalFromRight
            } else {
                Writing::VerticalFromLeft
            };
        }
        Some(cue)
    }
}

/// The letters after the code for an extension.
fn extended(code: u8) -> char {
    match code {
        0x25 => '…',
        0x2a => 'Š',
        0x2c => 'Œ',
        0x30 => '█',
        0x31 => '‘',
        0x32 => '’',
        0x33 => '“',
        0x34 => '”',
        0x35 => '•',
        0x39 => '™',
        0x3a => 'š',
        0x3c => 'œ',
        0x3d => '℠',
        0x3f => 'Ÿ',
        0x76 => '⅛',
        0x77 => '⅜',
        0x78 => '⅝',
        0x79 => '⅞',
        0x7a => '│',
        0x7b => '┐',
        0x7c => '└',
        0x7d => '─',
        0x7e => '┘',
        0x7f => '┌',
        // The sign for captions. This one looks like it.
        0xa0 => '㏄',
        _ => '_',
    }
}
