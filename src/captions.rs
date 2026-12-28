//! The captions of American television. Data comes in pairs of bytes, of which
//! each picture of the video has a few.

mod cea608;
mod cea708;
mod files;
mod video;

use std::collections::BTreeMap;

use crate::bytes::Bytes;
use crate::cue::{Align, Cue, Edge, Look, Place, push};
use crate::{Color, Error, Result, Span};

pub(crate) use files::{mcc, scc};
pub(crate) use video::{Codec, Video};

/// One of the captions that a video can have at the same time, for example for
/// another language.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Channel {
    /// CEA-608, from 1 to 4. They are called CC1 to CC4. Usually, 1 has the
    /// language of the video, and 3 another one.
    Cea608(u8),
    /// A service of CEA-708, from 1 to 63. Usually, 1 has the language of the
    /// video.
    Cea708(u8),
}

/// All that a channel shows from some time on. It replaces what the same channel
/// showed before.
#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    /// When it appears, in nanoseconds.
    pub start: i64,
    /// Whose text this is.
    pub channel: Channel,
    /// The text, in one or more places. Nothing means that the screen is empty.
    pub cues: Vec<Cue>,
}

/// The time between two pictures of American television, in nanoseconds.
const FRAME: i64 = 1_001_000_000 / 30;

/// Text goes to the middle 80 % of the picture.
const MARGIN: f64 = 0.1;
/// There are 15 rows in there.
const ROW: f64 = 0.8 / 15.0;

/// How a letter looks.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pen {
    italic: bool,
    underline: bool,
    color: Color,
    background: Color,
    /// Height in relation to that of a row.
    size: f64,
}

const WHITE: Color = Color::rgb(255, 255, 255);
const BLACK: Color = Color::rgb(0, 0, 0);

const PEN: Pen = Pen {
    italic: false,
    underline: false,
    color: WHITE,
    background: BLACK,
    size: 1.0,
};

impl Pen {
    /// White on black is what all captions are unless they say something else,
    /// so that is left to the player. So is the background of text without one,
    /// because it needs an outline then.
    fn look(&self) -> Look {
        Look {
            italic: self.italic,
            underline: self.underline,
            color: Some(self.color).filter(|&color| color != WHITE),
            background: Some(self.background).filter(|color| color.a > 0 && *color != BLACK),
            size: Some(ROW * self.size),
            ..Look::default()
        }
    }
}

/// A place for a letter. Without one, the video can be seen.
type Cell = Option<(char, Pen)>;
type Row = Vec<Cell>;

/// Writes to a place in a row that may not be there yet.
fn put(row: &mut Row, column: usize, cell: Cell) {
    if row.len() <= column {
        row.resize(column + 1, None);
    }
    row[column] = cell;
}

/// The first column of a row that has text, and the one after the last.
fn extent(row: &Row) -> Option<(usize, usize)> {
    let is_text = |cell: &Cell| cell.is_some_and(|(letter, _)| !letter.is_whitespace());
    let start = row.iter().position(is_text)?;
    let end = row.iter().rposition(is_text)?;
    Some((start, end + 1))
}

/// The text of some rows. Those that begin after the column `indent` get spaces
/// in front.
fn text(rows: &[Row], indent: Option<usize>) -> Vec<Span> {
    let mut spans = Vec::new();
    let mut look = Look::default();
    for (i, row) in rows.iter().enumerate() {
        if i > 0 {
            push(&mut spans, "\n", &look);
        }
        let Some((start, end)) = extent(row) else {
            continue;
        };
        for (column, cell) in row[..end].iter().enumerate().skip(start) {
            let (letter, pen) = cell.unwrap_or((' ', PEN));
            look = pen.look();
            if column == start {
                let spaces = start - indent.unwrap_or(start).min(start);
                let look = Look {
                    underline: false,
                    ..look.clone()
                };
                push(&mut spans, &"\u{a0}".repeat(spaces), &look);
            }
            push(&mut spans, letter.encode_utf8(&mut [0; 4]), &look);
        }
    }
    spans
}

/// Text at a position from 0 to 1. Lines are not to be broken, so the area for
/// them is as wide as it can be.
fn cue(text: Vec<Span>, align: Align, x: f64, edge: Edge, y: f64) -> Cue {
    let x = x.clamp(0.0, 1.0);
    let area = match align {
        Align::Left => (x, 1.0),
        Align::Center => (x - x.min(1.0 - x), x + x.min(1.0 - x)),
        Align::Right => (0.0, x),
    };
    let place = Place {
        align,
        edge,
        y: Some(y.clamp(0.0, 1.0)),
        area: Some(area),
        ..Place::default()
    };
    Cue {
        place,
        text,
        ..Cue::default()
    }
}

/// Reads all channels.
#[derive(Debug, Default)]
pub(crate) struct Captions {
    fields: [cea608::Field; 2],
    television: cea708::Decoder,
    /// What each channel shows.
    shown: BTreeMap<Channel, Vec<Cue>>,
}

impl Captions {
    /// Forgets everything, and does not take for complete what comes next.
    pub fn reset(&mut self) {
        let is_wide = self.television.is_wide;
        *self = Captions {
            fields: std::array::from_fn(|_| cea608::Field::after_seek()),
            ..Captions::default()
        };
        self.television.is_wide = is_wide;
    }

    pub fn set_size(&mut self, width: u32, height: u32) {
        self.television.is_wide = f64::from(width) > f64::from(height) * 1.55;
    }

    /// Reads groups of three bytes: what kind of data it is, and two bytes of
    /// it.
    pub fn read(&mut self, groups: &[u8], time: i64, screens: &mut Vec<Screen>) {
        for &[kind, a, b] in groups.as_chunks().0 {
            // Whether it is valid.
            if kind & 4 != 0 {
                self.read_pair(kind & 3, [a, b], time, screens);
            }
        }
        self.read_waiting(time, screens);
    }

    fn read_pair(&mut self, kind: u8, pair: [u8; 2], time: i64, screens: &mut Vec<Screen>) {
        if let Some(field) = self.fields.get_mut(usize::from(kind)) {
            if let Some((channel, cues)) = field.read(pair) {
                let channel = Channel::Cea608(kind * 2 + channel + 1);
                self.show(channel, cues, time, screens);
            }
        } else {
            self.television.read_pair(kind == 3, pair, time);
        }
    }

    /// Goes on with the services of CEA-708.
    fn read_waiting(&mut self, time: i64, screens: &mut Vec<Screen>) {
        for (service, cues) in self.television.run(time) {
            self.show(Channel::Cea708(service), cues, time, screens);
        }
    }

    fn show(&mut self, channel: Channel, cues: Vec<Cue>, time: i64, screens: &mut Vec<Screen>) {
        let shown = self.shown.entry(channel).or_default();
        if *shown == cues {
            return;
        }
        shown.clone_from(&cues);
        let start = |cue| Cue { start: time, ..cue };
        let screen = Screen {
            start: time,
            channel,
            cues: cues.into_iter().map(start).collect(),
        };
        // Several changes at the same time are one.
        let is_same = |other: &&mut Screen| other.channel == channel && other.start == time;
        match screens.iter_mut().rev().take(4).find(is_same) {
            Some(last) => *last = screen,
            None => screens.push(screen),
        }
    }

    /// Reads a sample of a caption track in an MP4 or MOV file.
    pub fn read_mp4(
        &mut self,
        data: &[u8],
        start: i64,
        duration: Option<i64>,
        screens: &mut Vec<Screen>,
    ) -> Result<()> {
        let mut boxes = Bytes(data);
        let mut is_known = data.is_empty();
        while let Some((kind, Bytes(contents))) = boxes.mp4_box() {
            // The pairs of a sample belong to one picture after the other.
            let time = |i: usize, count: usize| {
                let step = duration.unwrap_or(0).max(0) / count.max(1) as i64;
                start.saturating_add(step.min(FRAME) * i as i64)
            };
            is_known |= matches!(&kind, b"cdat" | b"cdt2" | b"ccdp");
            match &kind {
                b"cdat" | b"cdt2" => {
                    let field = u8::from(kind == *b"cdt2");
                    let (pairs, _) = contents.as_chunks();
                    for (i, &pair) in pairs.iter().enumerate() {
                        self.read_pair(field, pair, time(i, pairs.len()), screens);
                    }
                }
                b"ccdp" => self.read(distribution_packet(contents)?, start, screens),
                _ => {}
            }
        }
        if !is_known {
            return Err(Error::Damaged("there are no captions in this packet"));
        }
        // The two fields come one after the other, but happen at the same time.
        screens.sort_by_key(|screen| screen.start);
        Ok(())
    }
}

/// Finds the groups of three bytes in a "caption distribution packet".
fn distribution_packet(data: &[u8]) -> Result<&[u8]> {
    let mut bytes = Bytes(data);
    if bytes.u16()? != 0x9669 {
        return Err(Error::Damaged("this is not a caption packet"));
    }
    // Its length, the frame rate, what is in there, and a number.
    bytes.take(5)?;
    let mut section = bytes.u8()?;
    if section == 0x71 {
        // A time code.
        bytes.take(4)?;
        section = bytes.u8()?;
    }
    if section != 0x72 {
        return Ok(&[]);
    }
    let count = usize::from(bytes.u8()? & 31);
    bytes.take(count * 3)
}
