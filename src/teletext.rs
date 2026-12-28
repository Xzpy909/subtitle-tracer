//! Teletext subtitles of European television: pages of 25 rows with 40 letters
//! each (ETSI EN 300 706), in the packets of digital television (EN 300 472 and
//! EN 301 775).

mod letters;

use std::collections::BTreeMap;

use crate::captions::{Channel, Screen};
use crate::cue::{Cue, Edge};
use crate::encoding::accented;
use crate::grid::{self, Cell, Pen, Row, arrange, cue, extent};
use crate::{Color, Error, Result};
use letters::{Letters, PLAIN};

const COLUMNS: usize = 40;
/// The first row has the title and the time. The last one is for navigation.
const ROWS: usize = 25;

/// The rows after the title are in the middle 80 % of the picture.
const MARGIN: f64 = 0.1;
const ROW: f64 = 0.8 / 23.0;

/// Packets with additions that a page can have.
const MAX_ADDITIONS: usize = 16 * 13;

pub(crate) fn color(number: u8) -> Color {
    let part = |bit: u8| if number & bit != 0 { 255 } else { 0 };
    Color::rgb(part(1), part(2), part(4))
}

/// Whether a letter is not damaged. One bit makes the number of bits odd.
fn is_odd(byte: u8) -> bool {
    byte.count_ones() % 2 == 1
}

/// Reads 4 bits that are sent as 8, and corrects one that is wrong.
fn four_bits(byte: u8) -> Option<u8> {
    const CODES: [u8; 16] = [
        0x15, 0x02, 0x49, 0x5e, 0x64, 0x73, 0x38, 0x2f, 0xd0, 0xc7, 0x8c, 0x9b, 0xa1, 0xb6, 0xfd,
        0xea,
    ];
    let is_close = |code: &u8| (code ^ byte).count_ones() <= 1;
    CODES.iter().position(is_close).map(|value| value as u8)
}

/// Reads two times 4 bits, with the lower ones first.
fn eight_bits(bytes: &[u8]) -> Option<u8> {
    Some(four_bits(bytes[0])? | four_bits(bytes[1])? << 4)
}

/// Reads 18 bits that are sent as 24, and corrects one that is wrong.
fn eighteen_bits([a, b, c]: [u8; 3]) -> Option<u32> {
    let mut bits = u32::from_le_bytes([a, b, c, 0]);
    let places = (1..24).filter(|place| bits >> (place - 1) & 1 == 1);
    // This is the place of the wrong bit, or 0.
    let wrong = places.fold(31, |sum, place| sum ^ place);
    if wrong != 0 {
        if bits.count_ones() % 2 == 1 || wrong > 23 {
            return None;
        }
        bits ^= 1 << (wrong - 1);
    }
    Some(bits >> 2 & 1 | bits >> 3 & 0xe | bits >> 4 & 0x7f0 | bits >> 5 & 0x3f800)
}

/// A letter that is not in the row itself.
#[derive(Clone, Copy, Debug)]
struct Addition {
    address: u8,
    mode: u8,
    data: u8,
}

#[derive(Clone, Debug)]
struct Page {
    number: u16,
    start: i64,
    rows: [Option<[u8; COLUMNS]>; ROWS],
    /// Whether something came after the title.
    has_rows: bool,
    additions: Vec<Addition>,
    /// Whether the additions are from this time that the page was sent.
    has_additions: bool,
    /// The numbers of the two sets of letters, if the page has its own.
    letters: Option<[u8; 2]>,
    /// The language in the region that these numbers are for.
    language: u8,
    /// Whether the page is not to be shown.
    is_hidden: bool,
}

/// Pages with the same first digit are sent one after the other.
#[derive(Clone, Debug, Default)]
struct Magazine {
    open: Option<Page>,
    letters: Option<[u8; 2]>,
}

/// Reads all pages that have subtitles.
#[derive(Debug, Default)]
pub(crate) struct Decoder {
    /// The pages that are known to have subtitles, with their region.
    known: Vec<(u16, u8)>,
    magazines: [Magazine; 8],
    /// Pages that can get more rows.
    pages: BTreeMap<u16, Page>,
    shown: BTreeMap<u16, Vec<Cue>>,
    /// Whether the end of a page is marked by the start of another one that has
    /// no subtitles.
    has_others: bool,
}

impl Decoder {
    /// Takes what the program says about the pages: 5 bytes for each, which are
    /// the language, the kind and the number.
    pub fn new(config: &[u8]) -> Decoder {
        let pages = config.as_chunks::<5>().0.iter();
        let known = pages.filter_map(|&[a, b, c, kind, number]| {
            // Subtitles, and those for people who do not hear well.
            let is_subtitle = matches!(kind >> 3, 2 | 5);
            let region = Letters::region(&[a, b, c].map(|letter| letter.to_ascii_lowercase()));
            is_subtitle.then_some((page_number(kind & 7, number)?, region))
        });
        Decoder {
            known: known.collect(),
            ..Decoder::default()
        }
    }

    pub fn reset(&mut self) {
        *self = Decoder {
            known: std::mem::take(&mut self.known),
            ..Decoder::default()
        };
    }

    pub fn read(&mut self, data: &[u8], time: i64, screens: &mut Vec<Screen>) -> Result<()> {
        let Some((0x10..=0x1f, mut units)) = data.split_first() else {
            return Err(Error::Damaged("this is not a packet of Teletext"));
        };
        while let [kind, length, rest @ ..] = units {
            let Some((unit, rest)) = rest.split_at_checked(usize::from(*length)) else {
                return Err(Error::Damaged("the data ends too early"));
            };
            units = rest;
            // The line of the picture and a fixed byte come before the packet.
            if let (2 | 3, [_, _, packet @ ..]) = (kind, unit)
                && let Some(packet) = packet.first_chunk::<42>()
            {
                self.packet(&packet.map(u8::reverse_bits), time, screens);
            }
        }
        // Most pages are complete now. If more rows come, they are shown again.
        for magazine in 0..8 {
            let page = self.magazines[magazine].open.as_ref();
            if let Some(page) = page.filter(|page| page.has_rows || !self.has_others) {
                let page = page.clone();
                self.show(magazine, &page, screens);
            }
        }
        Ok(())
    }

    /// Shows what is not complete.
    pub fn finish(&mut self, screens: &mut Vec<Screen>) {
        (0..8).for_each(|magazine| self.close(magazine, screens));
    }

    fn packet(&mut self, packet: &[u8; 42], time: i64, screens: &mut Vec<Screen>) {
        let Some(address) = eight_bits(&packet[..2]) else {
            return;
        };
        let magazine = usize::from(address & 7);
        let row = usize::from(address >> 3);
        let data = &packet[2..];
        if row == 0 {
            self.title(magazine, data, time, screens);
            return;
        }
        let letters = |triplet: u32| {
            let numbers = [triplet >> 7, triplet >> 14].map(|number| (number & 0x7f) as u8);
            [numbers[0], numbers[1]]
        };
        // The numbers go over the end of the first 18 bits.
        let numbers = || {
            let (parts, _) = data[1..].as_chunks::<3>();
            let (first, second) = (eighteen_bits(parts[0])?, eighteen_bits(parts[1])?);
            let is_page = matches!(four_bits(data[0])?, 0 | 4) && first & 15 == 0;
            is_page.then(|| letters(first | second << 18))
        };
        if row == 29 {
            let magazine = &mut self.magazines[magazine];
            magazine.letters = numbers().or(magazine.letters);
            return;
        }
        let Some(page) = &mut self.magazines[magazine].open else {
            return;
        };
        match row {
            1..=24 => {
                let mut new = [0; COLUMNS];
                new.copy_from_slice(data);
                if let Some(old) = &page.rows[row] {
                    // Letters that were damaged on the way may have come before.
                    for (new, &old) in new.iter_mut().zip(old).filter(|new| !is_odd(*new.0)) {
                        *new = old;
                    }
                }
                page.rows[row] = Some(new);
                page.has_rows = true;
            }
            26 => {
                if !page.has_additions {
                    page.additions.clear();
                    page.has_additions = true;
                }
                for &bytes in data[1..].as_chunks::<3>().0 {
                    if let Some(bits) = eighteen_bits(bytes)
                        && page.additions.len() < MAX_ADDITIONS
                    {
                        page.additions.push(Addition {
                            address: (bits & 0x3f) as u8,
                            mode: (bits >> 6 & 0x1f) as u8,
                            data: (bits >> 11) as u8,
                        });
                    }
                }
            }
            28 => page.letters = numbers().or(page.letters),
            _ => {}
        }
    }

    /// The first row of a page, which ends the one before.
    fn title(&mut self, magazine: usize, data: &[u8], time: i64, screens: &mut Vec<Screen>) {
        let flags = |at: usize| four_bits(data[at]);
        // Whether pages come one after the other, and not one for each magazine.
        let is_serial = flags(7).is_some_and(|flags| flags & 1 != 0);
        if is_serial {
            self.finish(screens);
        } else {
            self.close(magazine, screens);
        }
        let number = eight_bits(data);
        let number = number.and_then(|number| page_number(magazine as u8, number));
        let all = (flags(3), flags(5), flags(6), flags(7));
        let (Some(number), (Some(erase), Some(kind), Some(control), Some(language))) =
            (number, all)
        else {
            // This is what comes after the last page.
            self.has_others = true;
            return;
        };
        // News and subtitles.
        let is_subtitle = kind & 0b1100 != 0;
        if !is_subtitle && !self.known.iter().any(|known| known.0 == number) {
            self.has_others = true;
            return;
        }
        let page = self.pages.remove(&number).filter(|_| erase & 8 == 0);
        let old = page.unwrap_or(Page {
            number,
            start: time,
            rows: [None; ROWS],
            has_rows: false,
            additions: Vec::new(),
            has_additions: false,
            letters: None,
            language: 0,
            is_hidden: false,
        });
        self.magazines[magazine].open = Some(Page {
            start: time,
            has_rows: false,
            has_additions: false,
            // The first of these bits is the highest one.
            language: (language >> 1).reverse_bits() >> 5,
            is_hidden: control & 8 != 0,
            ..old
        });
    }

    fn close(&mut self, magazine: usize, screens: &mut Vec<Screen>) {
        if let Some(page) = self.magazines[magazine].open.take() {
            self.show(magazine, &page, screens);
            self.pages.insert(page.number, page);
        }
    }

    fn show(&mut self, magazine: usize, page: &Page, screens: &mut Vec<Screen>) {
        let known = self.known.iter().find(|known| known.0 == page.number);
        let region = known.map_or(0, |known| known.1 << 3);
        let numbers = page.letters.or(self.magazines[magazine].letters);
        let letters = match numbers {
            Some(numbers) => numbers.map(|number| {
                let own = Letters::new(number & !7 | page.language);
                own.or(Letters::new(number)).unwrap_or(PLAIN)
            }),
            None => {
                let numbers = [region | page.language, page.language];
                numbers.map(|number| Letters::new(number).unwrap_or(PLAIN))
            }
        };
        let cues = page.cues(letters);
        let shown = self.shown.entry(page.number).or_default();
        if *shown == cues {
            return;
        }
        shown.clone_from(&cues);
        let start = page.start;
        let screen = Screen {
            start,
            channel: Channel::Teletext(page.number),
            cues: cues.into_iter().map(|cue| Cue { start, ..cue }).collect(),
        };
        let is_same = |other: &&mut Screen| other.channel == screen.channel && other.start == start;
        match screens.iter_mut().find(is_same) {
            Some(last) => *last = screen,
            None => screens.push(screen),
        }
    }
}

/// The number of a page as it is shown. Other pages, which have letters in their
/// number, are not for viewers.
fn page_number(magazine: u8, number: u8) -> Option<u16> {
    let (tens, ones) = (number >> 4, number & 15);
    let first = if magazine == 0 {
        8
    } else {
        u16::from(magazine)
    };
    (tens < 10 && ones < 10).then(|| first * 100 + u16::from(tens) * 10 + u16::from(ones))
}

impl Page {
    fn cues(&self, letters: [Letters; 2]) -> Vec<Cue> {
        let mut cues = Vec::new();
        if self.is_hidden {
            return cues;
        }
        // The rows that belong together, and the number of the first one and of
        // the one after the last.
        let mut group = Vec::new();
        let (mut first, mut next) = (0, 0);
        let mut finish = |group: &mut Vec<Row>, first: usize, next: usize| {
            if !group.is_empty() {
                cues.push(block(group, first, next));
                group.clear();
            }
        };
        let mut number = 1;
        while number < ROWS {
            let (row, is_double) = self.row(number, letters);
            let end = number + if is_double { 2 } else { 1 };
            if extent(&row).is_some() {
                if number != next {
                    finish(&mut group, first, next);
                    first = number;
                }
                group.push(row);
                next = end;
            }
            number = end;
        }
        finish(&mut group, first, next);
        cues
    }

    /// Reads a row, which can cover the one below it.
    fn row(&self, number: usize, letters: [Letters; 2]) -> (Row, bool) {
        let mut row = vec![None; COLUMNS];
        let Some(data) = &self.rows[number] else {
            return (row, false);
        };
        let single = Pen {
            size: ROW,
            ..grid::PEN
        };
        let mut pen = single;
        let mut is_boxed = false;
        // Whether the next letters are pictures.
        let mut is_mosaic = false;
        let mut is_concealed = false;
        let mut is_wide = false;
        let mut is_double = false;
        // Whether the letter before covers this place, if it is one that is seen.
        let mut was_wide = false;
        let mut is_covered = false;
        let mut set = 0;
        for column in 0..COLUMNS {
            let byte = Some(data[column]).filter(|&byte| is_odd(byte));
            let byte = byte.map_or(b' ', |byte| byte & 0x7f);
            let is_letter = byte >= 0x20 && !(is_mosaic && byte & 0x20 != 0);
            match byte {
                0x0c => (pen.size, is_wide) = (ROW, false),
                0x18 => is_concealed = true,
                0x1c => pen.background = grid::BLACK,
                0x1d => pen.background = pen.color,
                _ => {}
            }
            is_covered = !is_covered && was_wide;
            was_wide = is_wide;
            if is_boxed && !is_covered && !is_concealed {
                let letter = if is_letter {
                    letters[set].letter(byte)
                } else {
                    ' '
                };
                row[column] = Some((letter, pen));
            }
            match byte {
                0..=7 | 0x10..=0x17 => {
                    pen.color = color(byte & 7);
                    is_mosaic = byte >= 0x10;
                    is_concealed = false;
                }
                0x0a => is_boxed = false,
                0x0b => is_boxed = true,
                0x0d if number < 23 => (pen.size, is_wide, is_double) = (ROW * 2.0, false, true),
                0x0e => (pen.size, is_wide) = (ROW, true),
                0x0f if number < 23 => (pen.size, is_wide, is_double) = (ROW * 2.0, true, true),
                0x1b => set ^= 1,
                _ => {}
            }
        }
        self.add(number, &mut row, letters[0]);
        if letters.contains(&Letters::Hebrew) {
            reverse(&mut row);
        }
        (row, is_double)
    }

    /// Puts in the letters that need more than a byte.
    fn add(&self, number: usize, row: &mut Row, letters: Letters) {
        let mut current = 0;
        for &Addition {
            address,
            mode,
            data,
        } in &self.additions
        {
            if address >= 40 {
                match mode {
                    1 | 4 => {
                        current = if address == 40 {
                            24
                        } else {
                            usize::from(address) - 40
                        }
                    }
                    7 => current = 0,
                    // The rest is for other pages.
                    0x15..=0x17 | 0x1f => break,
                    _ => {}
                }
                continue;
            }
            let Some(Some((letter, _))) = row.get_mut(usize::from(address)) else {
                continue;
            };
            if current != number || data < 0x20 {
                continue;
            }
            match mode {
                0x09 => *letter = letters.letter(data),
                0x0f => *letter = letters.special(data),
                // An asterisk stands for a letter that has this place in ASCII.
                0x10 if data == b'*' => *letter = '@',
                0x10..=0x1f => {
                    let mut text = String::new();
                    accented(mode & 15, PLAIN.letter(data), &mut text);
                    *letter = text.chars().next().unwrap_or(' ');
                }
                _ => {}
            }
        }
    }
}

fn block(rows: &[Row], first: usize, next: usize) -> Cue {
    let (align, column, text) = arrange(rows, COLUMNS);
    let x = MARGIN + 0.8 * column / COLUMNS as f64;
    let y = |row: usize| MARGIN + ROW * (row - 1) as f64;
    if first < ROWS / 2 {
        cue(text, align, x, Edge::Top, y(first))
    } else {
        cue(text, align, x, Edge::Bottom, y(next))
    }
}

/// Rows with Hebrew letters are sent as they are seen, from left to right.
/// Everywhere else, text is in the order in which it is read.
fn reverse(row: &mut Row) {
    let is_hebrew =
        |cell: &Cell| cell.is_some_and(|cell| ('\u{5d0}'..='\u{5ea}').contains(&cell.0));
    let Some((start, end)) = extent(row).filter(|_| row.iter().any(is_hebrew)) else {
        return;
    };
    let row = &mut row[start..end];
    row.reverse();
    for (letter, _) in row.iter_mut().flatten() {
        *letter = match *letter {
            '(' => ')',
            ')' => '(',
            '[' => ']',
            ']' => '[',
            '<' => '>',
            '>' => '<',
            other => other,
        };
    }
    // Numbers and other languages still have their usual order.
    let is_other = |cell: &Cell| cell.is_some_and(|cell| cell.0.is_ascii_alphanumeric());
    let mut at = 0;
    while let Some(start) = row[at..].iter().position(is_other) {
        let start = at + start;
        let mut end = start + 1;
        while let Some(next) = row[end..].iter().position(is_other) {
            // A point can be in a number, and a space between words.
            if next > 1 {
                break;
            }
            end += next + 1;
        }
        row[start..end].reverse();
        at = end;
    }
}
