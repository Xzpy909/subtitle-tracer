//! EBU STL, in which European broadcasters exchange subtitles (EBU Tech 3264).
//! The file has a header, and then blocks of 128 bytes with a text each.

use crate::cue::{Align, Cue, Edge, Look, Place, Span, push, trim};
use crate::encoding::iso_6937;
use crate::file::{Warning, WarningKind};
use crate::grid::PEN;
use crate::scan::SECOND;
use crate::teletext::color;
use crate::{Encoding, Options};

const HEADER: usize = 1024;

/// Rows of a Teletext page without the title.
const ROWS: u32 = 23;

/// Text goes to the middle 80 % of the picture from top to bottom, and to the
/// middle 90 % from left to right.
const MARGIN: f64 = 0.1;
const AREA: (f64, f64) = (0.05, 0.95);

pub(crate) fn is_stl(data: &[u8]) -> bool {
    data.get(3..6) == Some(b"STL") && data.get(8..11) == Some(b".01")
}

/// One subtitle, before it is clear where the rows are.
struct Subtitle {
    /// The number of its first block, from 1.
    block: usize,
    number: u16,
    /// Its place in a set of subtitles that are added to each other: first,
    /// in the middle or last. 0 is for the others.
    set: u8,
    start: [u8; 4],
    end: [u8; 4],
    row: u32,
    align: Align,
    text: Vec<u8>,
}

/// How pictures are counted: how many in a second of the file, and how long
/// that second is in milliseconds.
#[derive(Clone, Copy)]
struct Rate(i64, i64);

impl Rate {
    fn new(header: &[u8], options: &Options, warnings: &mut Vec<Warning>) -> Rate {
        match &header[6..8] {
            b"23" => Rate(24, 1001),
            b"24" => Rate(24, 1000),
            b"25" => Rate(25, 1000),
            b"30" => Rate(30, 1001),
            b"50" => Rate(50, 1000),
            _ => {
                if options.frame_rate.is_none() {
                    let kind = WarningKind::FrameRate;
                    warnings.push(Warning { line: 1, kind });
                }
                let rate = options.frame_rate.unwrap_or(25.0).clamp(1.0, 240.0);
                let count = rate.ceil();
                Rate(count as i64, (count / rate * 1000.0).round() as i64)
            }
        }
    }

    fn time(self, [hours, minutes, seconds, picture]: [u8; 4]) -> Option<i64> {
        let Rate(count, length) = self;
        let picture = i64::from(picture);
        if hours > 23 || minutes > 59 || seconds > 59 || picture >= count {
            return None;
        }
        let seconds = (i64::from(hours) * 60 + i64::from(minutes)) * 60 + i64::from(seconds);
        Some((seconds * count + picture) * (length * SECOND / 1000) / count)
    }
}

fn number(digits: &[u8]) -> Option<u8> {
    std::str::from_utf8(digits).ok()?.trim().parse().ok()
}

pub(crate) fn parse(data: &[u8], options: &Options, warnings: &mut Vec<Warning>) -> Vec<Cue> {
    let Some((header, blocks)) = data.split_at_checked(HEADER) else {
        return Vec::new();
    };
    let rate = Rate::new(header, options, warnings);
    let is_teletext = matches!(header[11], b'1' | b'2');
    let encoding = options.encoding.or(match &header[12..14] {
        b"01" => Some(Encoding::Iso8859_5),
        b"02" => Some(Encoding::Iso8859_6),
        b"03" => Some(Encoding::Iso8859_7),
        b"04" => Some(Encoding::Iso8859_8),
        _ => None,
    });
    let subtitles = subtitles(blocks);

    let lowest = subtitles.iter().map(|subtitle| subtitle.row).max();
    let lowest = lowest.unwrap_or(ROWS);
    // Some programs write 99 rows and mean those of Teletext.
    let rows = number(&header[253..255]).map(u32::from);
    let rows =
        rows.filter(|&rows| !is_teletext && rows >= lowest && (rows <= ROWS || lowest > ROWS));
    let rows = rows.unwrap_or(ROWS.max(lowest));

    let mut cues: Vec<Cue> = Vec::new();
    // Where the cues of a set begin. All stay until its end.
    let mut first = 0;
    let finish_set = |cues: &mut [Cue]| {
        let end = cues.iter().filter_map(|cue| cue.end).max();
        cues.iter_mut().for_each(|cue| cue.end = end);
    };
    for subtitle in &subtitles {
        let times = rate.time(subtitle.start).zip(rate.time(subtitle.end));
        let Some((start, end)) = times.filter(|(start, end)| start < end) else {
            let kind = WarningKind::BadTime;
            let line = subtitle.block;
            warnings.push(Warning { line, kind });
            continue;
        };
        if !matches!(subtitle.set, 2 | 3) {
            finish_set(&mut cues[first..]);
            first = cues.len();
        }
        let text = text(&subtitle.text, is_teletext, encoding);
        cues.push(Cue {
            start,
            end: Some(end),
            place: subtitle.place(rows),
            text,
            ..Cue::default()
        });
        if !matches!(subtitle.set, 1 | 2) {
            finish_set(&mut cues[first..]);
            first = cues.len();
        }
    }
    finish_set(&mut cues[first..]);

    // The clock often begins at 10 hours. The header knows.
    let begin = &header[256..264];
    let begin = begin.as_chunks::<2>().0.iter().map(|part| number(part));
    let begin = begin.collect::<Option<Vec<u8>>>();
    let begin = begin.and_then(|begin| rate.time([begin[0], begin[1], begin[2], begin[3]]));
    let begin = begin.unwrap_or(0);
    let early = cues.iter().filter(|cue| cue.start < begin).count();
    if early * 2 <= cues.len() {
        // What comes before is a message to those who work with the file.
        cues.retain(|cue| cue.start >= begin);
        for cue in &mut cues {
            cue.start -= begin;
            cue.end = cue.end.map(|end| end - begin);
        }
    }
    cues.retain(|cue| !cue.is_empty());
    cues
}

/// Puts the blocks of each subtitle together.
fn subtitles(blocks: &[u8]) -> Vec<Subtitle> {
    let mut subtitles: Vec<Subtitle> = Vec::new();
    // Whether the last one goes on.
    let mut is_open = false;
    for (i, block) in blocks.as_chunks::<128>().0.iter().enumerate() {
        let (part, is_comment) = (block[3], block[15] == 1);
        // The others have data for programs.
        if (0xf0..0xff).contains(&part) || is_comment {
            continue;
        }
        let number = u16::from_le_bytes([block[1], block[2]]);
        let text = &block[16..];
        let end = text.iter().position(|&byte| byte == 0x8f);
        let text = &text[..end.unwrap_or(text.len())];
        match subtitles.last_mut() {
            Some(last) if is_open && last.number == number => last.text.extend(text),
            _ => subtitles.push(Subtitle {
                block: i + 1,
                number,
                set: block[4],
                start: [block[5], block[6], block[7], block[8]],
                end: [block[9], block[10], block[11], block[12]],
                row: u32::from(block[13]).clamp(1, 99),
                align: match block[14] {
                    1 => Align::Left,
                    3 => Align::Right,
                    _ => Align::Center,
                },
                text: text.to_vec(),
            }),
        }
        is_open = part != 0xff;
    }
    subtitles
}

const NEW_LINE: u8 = 0x8a;

impl Subtitle {
    fn is_double(&self) -> bool {
        self.text.contains(&0x0d)
    }

    fn place(&self, rows: u32) -> Place {
        // Lines of double height are usually two rows apart, but not in all files.
        let is_text = |byte: &u8| *byte > b' ' && !(0x80..0xa0).contains(byte);
        let end = self.text.iter().rposition(is_text).unwrap_or(0);
        let text = &self.text[..end];
        let mut count = 1;
        let mut has_two = false;
        for (i, _) in text.iter().enumerate().filter(|line| *line.1 == NEW_LINE) {
            has_two = self.is_double() && !has_two && i > 0 && text[i - 1] == NEW_LINE;
            count += u32::from(!has_two);
        }
        let height = if self.is_double() { 2 } else { 1 };
        let (edge, row) = if self.row < rows / 2 {
            (Edge::Top, self.row - 1)
        } else {
            (Edge::Bottom, (self.row - 1 + count * height).min(rows))
        };
        let y = MARGIN + f64::from(row) / f64::from(rows) * (1.0 - 2.0 * MARGIN);
        Place {
            align: self.align,
            edge,
            y: Some(y),
            area: Some(AREA),
            ..Place::default()
        }
    }
}

fn text(data: &[u8], is_teletext: bool, encoding: Option<Encoding>) -> Vec<Span> {
    let mut spans = Vec::new();
    let mut pen = PEN;
    let mut look = Look::default();
    // Whether there is a letter in this line, and what comes before the next.
    let (mut has_text, mut space, mut line) = (false, false, false);
    let is_letter = |byte: &u8| matches!(byte, 0x20..=0x7f | 0xa0..);
    let mut parts = data.chunk_by(|a, b| is_letter(a) && is_letter(b));
    for part in &mut parts {
        match part[0] {
            byte @ 0..=7 => pen.color = color(byte),
            0x1c => pen.background = color(0),
            0x1d => pen.background = pen.color,
            0x80 | 0x81 => look.italic = part[0] == 0x80,
            0x82 | 0x83 => look.underline = part[0] == 0x82,
            NEW_LINE => {
                line |= !spans.is_empty();
                (has_text, space) = (false, false);
                if is_teletext {
                    pen = PEN;
                    look = Look::default();
                }
            }
            _ => {}
        }
        // Codes of Teletext take the place of a letter.
        space |= part[0] < 0x20;
        if !is_letter(&part[0]) {
            continue;
        }
        let part = match encoding {
            Some(encoding) => encoding.decode(part),
            None => iso_6937(part),
        };
        if part.trim().is_empty() {
            space = true;
            continue;
        }
        if line {
            push(&mut spans, "\n", &look);
            line = false;
        }
        let colors = pen.look();
        (look.color, look.background) = (colors.color, colors.background);
        if has_text && space && !part.starts_with(' ') {
            push(&mut spans, " ", &look);
        }
        let end = part.trim_end();
        push(
            &mut spans,
            if has_text { end } else { end.trim_start() },
            &look,
        );
        (has_text, space) = (true, end.len() < part.len());
    }
    trim(&mut spans);
    spans
}
