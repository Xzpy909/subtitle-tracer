//! CEA-608, the captions of analog television. The rules are those of 47 CFR
//! 79.101.

use super::{BLACK, Cell, MARGIN, PEN, Pen, ROW, Row, cue, extent, put, text};
use crate::cue::{Align, Cue, Edge};
use crate::{Color, Span};

const ROWS: usize = 15;
const COLUMNS: usize = 32;

/// The colors in the order of their codes. The last one is only for backgrounds,
/// because letters have italics there.
const COLORS: [Color; 8] = [
    Color::rgb(255, 255, 255),
    Color::rgb(0, 255, 0),
    Color::rgb(0, 0, 255),
    Color::rgb(0, 255, 255),
    Color::rgb(255, 0, 0),
    Color::rgb(255, 255, 0),
    Color::rgb(255, 0, 255),
    BLACK,
];

/// One of the two fields of the picture. Each has two channels, which take
/// turns.
#[derive(Debug, Default)]
pub(super) struct Field {
    channels: [Screens; 2],
    /// The channel that text belongs to.
    current: usize,
    /// Whether there is data about the program at the moment.
    is_data: bool,
    /// The code before, because codes are sent twice.
    last: Option<[u8; 2]>,
}

impl Field {
    pub fn after_seek() -> Field {
        let mut field = Field::default();
        for channel in &mut field.channels {
            channel.hidden.is_partial = true;
        }
        field
    }

    /// Reads two bytes. If this can have changed the screen, gives the number of
    /// the channel and all its text.
    pub fn read(&mut self, pair: [u8; 2]) -> Option<(u8, Vec<Cue>)> {
        let is_odd = |byte: u8| byte.count_ones() % 2 == 1;
        // Bytes have an odd number of bits. A block stands for a broken one.
        if !is_odd(pair[1]) {
            return None;
        }
        let first = if is_odd(pair[0]) { pair[0] & 127 } else { 127 };
        let pair = [first, pair[1] & 127];
        let last = self.last.take();
        match first {
            0x01..=0x0f => self.is_data = true,
            0x10..=0x1f => {
                if last == Some(pair) {
                    return None;
                }
                self.last = Some(pair);
                self.is_data = false;
                self.current = usize::from(first >> 3 & 1);
                self.channels[self.current].code(first & !8, pair[1]);
            }
            0x20.. if !self.is_data => {
                let channel = &mut self.channels[self.current];
                for byte in pair.into_iter().filter(|&byte| byte >= 0x20) {
                    channel.write(basic(byte));
                }
            }
            _ => return None,
        }
        let channel = &mut self.channels[self.current];
        let cues = std::mem::take(&mut channel.is_changed).then(|| channel.cues())?;
        Some((self.current as u8, cues))
    }
}

/// How text gets on the screen.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Mode {
    /// Nothing has been said yet.
    #[default]
    None,
    /// It is prepared where nobody sees it.
    PopOn,
    /// It is written directly to the screen.
    PaintOn,
    /// The same, and lines move up. This is the number of rows.
    RollUp(usize),
}

#[derive(Clone, Debug, Default)]
struct Memory {
    rows: [Row; ROWS],
    /// Whether some of its text may be missing, because it was sent before a
    /// seek.
    is_partial: bool,
}

/// The two screens of a channel, of which one is hidden.
#[derive(Debug)]
struct Screens {
    shown: Memory,
    hidden: Memory,
    mode: Mode,
    /// Whether text is meant for a page of its own, without the video.
    is_page: bool,
    /// Whether the text was written while it could be seen.
    is_live: bool,
    row: usize,
    /// Goes up to the number of columns after a full row.
    column: usize,
    pen: Pen,
    is_changed: bool,
}

impl Default for Screens {
    fn default() -> Screens {
        Screens {
            shown: Memory::default(),
            hidden: Memory::default(),
            mode: Mode::None,
            is_page: false,
            is_live: false,
            row: ROWS - 1,
            column: 0,
            pen: PEN,
            is_changed: false,
        }
    }
}

impl Screens {
    /// The row that text goes to. `None` if text is to be ignored.
    fn target(&mut self) -> Option<&mut Row> {
        match self.mode {
            _ if self.is_page => None,
            Mode::None => None,
            Mode::PopOn => Some(&mut self.hidden.rows[self.row]),
            Mode::PaintOn | Mode::RollUp(_) => {
                self.is_changed = true;
                self.is_live = true;
                Some(&mut self.shown.rows[self.row])
            }
        }
    }

    fn write(&mut self, letter: char) {
        self.write_cell(Some((letter, self.pen)));
    }

    fn write_cell(&mut self, cell: Cell) {
        // Text that is too long replaces the last letter.
        let column = self.column.min(COLUMNS - 1);
        if let Some(row) = self.target() {
            put(row, column, cell);
            self.column = column + 1;
        }
    }

    /// A code that takes the place of a letter.
    fn write_space(&mut self) {
        let pen = Pen {
            underline: false,
            ..self.pen
        };
        self.write_cell(Some((' ', pen)));
    }

    fn step_back(&mut self) {
        let Some(column) = self.column.checked_sub(1) else {
            return;
        };
        if let Some(row) = self.target() {
            if let Some(cell) = row.get_mut(column) {
                *cell = None;
            }
            self.column = column;
        }
    }

    /// Codes for the background come after a space, which they replace. It is
    /// for old devices that do not know them.
    fn replace_space(&mut self) {
        let before = self.column.checked_sub(1);
        let is_space = self.target().is_some_and(|row| {
            let cell = before.and_then(|column| *row.get(column)?);
            cell.is_some_and(|(letter, _)| letter == ' ')
        });
        if is_space {
            self.step_back();
        }
    }

    /// The first byte is that of the first channel.
    fn code(&mut self, first: u8, second: u8) {
        let low = usize::from(second & 15);
        let underline = second & 1 == 1;
        match (first, second) {
            (_, 0x40..) => self.address(first, second),
            (0x10, 0x20..=0x2f) => {
                self.replace_space();
                let a = if underline { 128 } else { 255 };
                self.pen.background = Color {
                    a,
                    ..COLORS[low / 2]
                };
                self.write_space();
            }
            (0x11, 0x20..=0x2f) => {
                self.write_space();
                self.set_look(low / 2, underline);
            }
            (0x11, 0x30..=0x3f) => match SPECIAL[low] {
                ' ' => self.write_cell(None),
                letter => self.write(letter),
            },
            // These follow a similar letter for old devices.
            (0x12, 0x20..=0x3f) => self.replace(WESTERN[usize::from(second - 0x20)]),
            (0x13, 0x20..=0x3f) => self.replace(CENTRAL[usize::from(second - 0x20)]),
            (0x14 | 0x15, 0x20..=0x2f) => self.command(second),
            (0x17, 0x21..=0x23) => self.column = (self.column + low).min(COLUMNS - 1),
            (0x17, 0x2d) => {
                self.replace_space();
                self.pen.background = Color { a: 0, ..BLACK };
                self.write_space();
            }
            (0x17, 0x2e | 0x2f) => {
                self.replace_space();
                self.pen.color = BLACK;
                self.pen.italic = false;
                self.pen.underline = underline;
                self.write_space();
            }
            _ => {}
        }
    }

    fn replace(&mut self, letter: char) {
        self.step_back();
        self.write(letter);
    }

    fn set_look(&mut self, color: usize, underline: bool) {
        // Italics keep the color, and a color ends italics.
        self.pen.italic = color == 7;
        if color != 7 {
            self.pen.color = COLORS[color];
        }
        self.pen.underline = underline;
    }

    /// Goes to a row, and to a column or color.
    fn address(&mut self, first: u8, second: u8) {
        let row = match (first & 7, second & 0x20 != 0) {
            (0, false) => 10,
            (0, true) => return,
            (1, low) => usize::from(low),
            (2, low) => 2 + usize::from(low),
            (3, low) => 11 + usize::from(low),
            (4, low) => 13 + usize::from(low),
            (5, low) => 4 + usize::from(low),
            (6, low) => 6 + usize::from(low),
            (_, low) => 8 + usize::from(low),
        };
        if self.is_page {
            return;
        }
        self.pen = PEN;
        self.column = 0;
        let low = usize::from(second & 0x1e) / 2;
        self.set_look(if low < 8 { low } else { 0 }, second & 1 == 1);
        if low >= 8 {
            self.column = (low - 8) * 4;
        }
        if let Mode::RollUp(depth) = self.mode {
            // All rows move along.
            let row = row.max(depth - 1);
            if row != self.row {
                let rows = &mut self.shown.rows;
                let moved: Vec<Row> = (self.row + 1 - depth..=self.row)
                    .map(|row| std::mem::take(&mut rows[row]))
                    .collect();
                rows[row + 1 - depth..=row].clone_from_slice(&moved);
                self.is_changed = true;
            }
            self.row = row;
            return;
        }
        self.row = row;
    }

    fn command(&mut self, code: u8) {
        self.is_page = match code {
            0x20 | 0x25..=0x27 | 0x29 | 0x2f => false,
            0x2a | 0x2b => true,
            _ => self.is_page,
        };
        match code {
            0x20 => self.mode = Mode::PopOn,
            0x21 => self.step_back(),
            0x24 => {
                let column = self.column;
                if let Some(row) = self.target() {
                    row.truncate(column);
                }
            }
            0x25..=0x27 => self.roll_up(usize::from(code - 0x23)),
            // Blinking, which takes up a space.
            0x28 => self.write_space(),
            0x29 => self.mode = Mode::PaintOn,
            0x2c => {
                self.shown = Memory::default();
                self.is_changed = true;
            }
            0x2d if !self.is_page => {
                if let Mode::RollUp(depth) = self.mode {
                    self.shown.rows[self.row + 1 - depth..=self.row].rotate_left(1);
                    self.shown.rows[self.row].clear();
                    self.column = 0;
                    self.pen = PEN;
                    self.is_changed = true;
                }
            }
            0x2e => self.hidden = Memory::default(),
            0x2f => {
                std::mem::swap(&mut self.shown, &mut self.hidden);
                self.mode = Mode::PopOn;
                self.is_live = false;
                self.is_changed = true;
            }
            _ => {}
        }
    }

    fn roll_up(&mut self, depth: usize) {
        if let Mode::RollUp(_) = self.mode {
            // It can become smaller, and cannot be outside of the screen.
            let row = self.row.max(depth - 1);
            self.shown.rows[..=self.row].rotate_right(row - self.row);
            self.row = row;
            for row in &mut self.shown.rows[..row + 1 - depth] {
                row.clear();
            }
        } else {
            self.shown = Memory::default();
            self.hidden = Memory::default();
            self.row = ROWS - 1;
            self.column = 0;
            self.pen = PEN;
        }
        self.mode = Mode::RollUp(depth);
        self.is_changed = true;
    }

    /// The text on the screen. Rows without a gap between them belong together.
    fn cues(&self) -> Vec<Cue> {
        if self.shown.is_partial {
            return Vec::new();
        }
        let mut cues = Vec::new();
        let mut rows = self.shown.rows.as_slice();
        while let Some(start) = rows.iter().position(|row| extent(row).is_some()) {
            rows = &rows[start..];
            let end = rows.iter().position(|row| extent(row).is_none());
            let (block, rest) = rows.split_at(end.unwrap_or(rows.len()));
            let first = ROWS - rows.len();
            cues.push(self.block(first, block));
            rows = rest;
        }
        cues
    }

    fn block(&self, first: usize, rows: &[Row]) -> Cue {
        let extents: Vec<_> = rows.iter().filter_map(extent).collect();
        let left = extents.iter().map(|extent| extent.0).min().unwrap_or(0);
        let right = extents.iter().map(|extent| extent.1).max().unwrap_or(0);
        let x = |column: f64| MARGIN + 0.8 * column / COLUMNS as f64;
        let y = |row: usize| MARGIN + ROW * row as f64;
        let place = |text: Vec<Span>, align, column| {
            // Text that grows must not move.
            if self.is_live || first < ROWS / 2 {
                cue(text, align, x(column), Edge::Top, y(first))
            } else {
                cue(text, align, x(column), Edge::Bottom, y(first + rows.len()))
            }
        };
        let from_left = || place(text(rows, Some(left)), Align::Left, left as f64);
        if self.is_live {
            return from_left();
        }
        // Another font has letters of other widths, so it matters which side of
        // the lines was meant to be even.
        let is_centered = |middle: f64| {
            let distance = |&(start, end): &(usize, usize)| (start + end) as f64 / 2.0 - middle;
            extents.iter().all(|extent| distance(extent).abs() <= 1.0)
        };
        let half = COLUMNS as f64 / 2.0;
        let middle = (left + right) as f64 / 2.0;
        if is_centered(half) {
            place(text(rows, None), Align::Center, half)
        } else if extents.iter().all(|extent| extent.0 == left) {
            from_left()
        } else if is_centered(middle) {
            place(text(rows, None), Align::Center, middle)
        } else if extents.iter().all(|extent| extent.1 == right) {
            place(text(rows, None), Align::Right, right as f64)
        } else {
            from_left()
        }
    }
}

/// The letters that are not those of ASCII.
fn basic(byte: u8) -> char {
    match byte {
        0x27 => '’',
        0x2a => 'á',
        0x5c => 'é',
        0x5e => 'í',
        0x5f => 'ó',
        0x60 => 'ú',
        0x7b => 'ç',
        0x7c => '÷',
        0x7d => 'Ñ',
        0x7e => 'ñ',
        0x7f => '█',
        _ => byte.into(),
    }
}

/// The space is a transparent one.
const SPECIAL: [char; 16] = [
    '®', '°', '½', '¿', '™', '¢', '£', '♪', 'à', ' ', 'è', 'â', 'ê', 'î', 'ô', 'û',
];

/// Spanish and French.
const WESTERN: [char; 32] = [
    'Á', 'É', 'Ó', 'Ú', 'Ü', 'ü', '‘', '¡', '*', '\'', '—', '©', '℠', '•', '“', '”', //
    'À', 'Â', 'Ç', 'È', 'Ê', 'Ë', 'ë', 'Î', 'Ï', 'ï', 'Ô', 'Ù', 'ù', 'Û', '«', '»',
];

/// Portuguese, German and Danish.
const CENTRAL: [char; 32] = [
    'Ã', 'ã', 'Í', 'Ì', 'ì', 'Ò', 'ò', 'Õ', 'õ', '{', '}', '\\', '^', '_', '|', '~', //
    'Ä', 'ä', 'Ö', 'ö', 'ß', '¥', '¤', '¦', 'Å', 'å', 'Ø', 'ø', '┌', '┐', '└', '┘',
];
