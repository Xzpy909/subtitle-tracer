//! The text subtitles of Blu-ray discs (HDMV TextST). A segment with styles comes
//! first, and then each text has a segment of its own. The rules are those that
//! libbluray and MKVToolNix follow.

use std::collections::HashMap;

use crate::bytes::Bytes;
use crate::cue::{Align, Cue, Edge, Look, Place, Writing, push, trim};
use crate::file::{Warning, WarningKind};
use crate::pgs::segments;
use crate::picture::Matrix;
use crate::{Color, Error, Options, Result, encoding};

const STYLES: u8 = 0x81;
const TEXT: u8 = 0x82;

/// What `.textst` files of MKVToolNix start with.
const MAGIC: &[u8] = b"TextST";

/// Colors by their number. Those that are missing are up to the player.
type Palette = [Option<[u8; 4]>; 256];

#[derive(Debug)]
pub(crate) struct Decoder {
    /// The size of the video, in which positions are measured.
    size: (u32, u32),
    styles: HashMap<u8, Style>,
    palette: Box<Palette>,
}

#[derive(Clone, Debug, Default)]
struct Style {
    /// Left, top, width and height of the box for the text, in pixels.
    area: [u32; 4],
    flow: u8,
    align: Align,
    edge: Edge,
    letters: Letters,
    background: u8,
}

/// What can change within a text.
#[derive(Clone, Copy, Debug, Default)]
struct Letters {
    /// Bits for bold and italic.
    style: u8,
    size: u8,
    color: u8,
}

/// A text with its own times in units of 1/90000 second.
struct Dialog {
    start: i64,
    end: i64,
    cues: Vec<Cue>,
}

impl Decoder {
    /// Takes the segment with the styles. Damage in it only costs what follows.
    pub fn new(config: &[u8]) -> Decoder {
        let mut decoder = Decoder {
            size: (1920, 1080),
            styles: HashMap::new(),
            palette: Box::new([None; 256]),
        };
        let config = match config {
            // Old files of MakeMKV have the language first.
            [1..=15, rest @ ..] if rest.first() == Some(&STYLES) => rest,
            _ => config,
        };
        let _ = if config.first() == Some(&STYLES) {
            let mut all = segments(config).flatten();
            all.next()
                .map_or(Ok(()), |(_, mut styles)| decoder.set_styles(&mut styles))
        } else {
            decoder.set_styles(&mut Bytes(config))
        };
        decoder
    }

    pub fn set_size(&mut self, width: u32, height: u32) {
        self.size = (width.max(1), height.max(1));
    }

    /// Reads a packet, which can have styles too. Its own times count only if it
    /// comes without an end.
    pub fn decode(
        &mut self,
        data: &[u8],
        start: i64,
        end: Option<i64>,
        cues: &mut Vec<Cue>,
    ) -> Result<()> {
        let mut read = |decoder: &mut Decoder, data: &mut Bytes| {
            let (dialog, result) = decoder.dialog(data, &mut encoding::decode_packet)?;
            let length = (dialog.end - dialog.start).max(0) * 100_000 / 9;
            let end = end.unwrap_or(start.saturating_add(length));
            cues.extend(dialog.cues.into_iter().map(|cue| Cue {
                start,
                end: Some(end),
                ..cue
            }));
            result
        };
        // Without the start of a segment, the first byte has only the highest bit
        // of the time.
        if data.first().is_some_and(|&first| first < 2) {
            return read(self, &mut Bytes(data));
        }
        let mut result = Ok(());
        for segment in segments(data) {
            result = result.and(match segment {
                Ok((STYLES, mut styles)) => self.set_styles(&mut styles),
                Ok((TEXT, mut text)) => read(self, &mut text),
                Ok(_) => Err(Error::Damaged("an unknown kind of segment")),
                Err(error) => Err(error),
            });
        }
        result
    }

    fn set_styles(&mut self, data: &mut Bytes) -> Result<()> {
        self.styles.clear();
        self.palette.fill(None);
        // Whether the player may use styles of its own.
        data.take(2)?;
        let (count, user_count) = (data.u8()?, data.u8()?);
        for _ in 0..count {
            let id = data.u8()?;
            let style = Style::read(data)?;
            self.styles.entry(id).or_insert(style);
        }
        // Changes that the viewer can choose: larger letters or other places.
        data.take(usize::from(user_count) * 15)?;
        read_palette(data, &mut self.palette)
    }

    /// Reads a text. If something in it is damaged, the rest is given.
    fn dialog(
        &self,
        data: &mut Bytes,
        decode: &mut dyn FnMut(&[u8]) -> String,
    ) -> Result<(Dialog, Result<()>)> {
        let mut time = || -> Result<i64> {
            let high = i64::from(data.u8()? & 1);
            Ok(high << 32 | i64::from(data.u32()?))
        };
        let mut dialog = Dialog {
            start: time()?,
            end: time()?,
            cues: Vec::new(),
        };
        let mut palette = None;
        if data.u8()? & 0x80 != 0 {
            // These colors are only for this text.
            let changed = palette.insert(self.palette.clone());
            read_palette(data, changed)?;
        }
        let palette = palette.as_ref().unwrap_or(&self.palette);
        let mut result = Ok(());
        for _ in 0..data.u8()? {
            match self.region(data, palette, decode) {
                Ok((cue, read)) => {
                    result = result.and(read);
                    if !cue.is_empty() {
                        dialog.cues.push(cue);
                    }
                }
                Err(error) => {
                    result = Err(error);
                    break;
                }
            }
        }
        Ok((dialog, result))
    }

    fn region(
        &self,
        data: &mut Bytes,
        palette: &Palette,
        decode: &mut dyn FnMut(&[u8]) -> String,
    ) -> Result<(Cue, Result<()>)> {
        // The first bit tells whether the text before goes on without a gap.
        let flags = data.u8()?;
        let id = data.u8()?;
        let length = data.u16()?;
        let mut result = Ok(());
        let mut data = Bytes(match data.take(length.into()) {
            Ok(text) => text,
            Err(error) => {
                result = Err(error);
                std::mem::take(&mut data.0)
            }
        });
        let style = self.styles.get(&id);
        if style.is_none() {
            result = Err(Error::Damaged("a style is missing"));
        }
        let look = |letters: Letters| {
            let Some(style) = style else {
                return Look::default();
            };
            let color = |number: u8| palette[usize::from(number)].map(|color| self.color(color));
            Look {
                bold: letters.style & 1 != 0,
                italic: letters.style & 2 != 0,
                color: color(letters.color),
                background: color(style.background).filter(|color| color.a != 0),
                size: (letters.size != 0).then(|| f64::from(letters.size) / f64::from(self.size.1)),
                ..Look::default()
            }
        };
        let first = style.map_or(Letters::default(), |style| style.letters);
        let mut letters = first;
        let mut text = Vec::new();
        while !data.is_empty() {
            let read = read_piece(&mut data, &mut letters, first);
            match read {
                Ok(Piece::Text(words)) => push(&mut text, &decode(words), &look(letters)),
                Ok(Piece::Line) => push(&mut text, "\n", &look(letters)),
                Ok(Piece::Other) => {}
                Err(error) => {
                    result = Err(error);
                    break;
                }
            }
        }
        trim(&mut text);
        let cue = Cue {
            text,
            place: style.map_or(Place::default(), |style| style.place(self.size)),
            is_forced: flags & 0x40 != 0,
            ..Cue::default()
        };
        Ok((cue, result))
    }

    /// Small videos have the colors of standard television.
    fn color(&self, color: [u8; 4]) -> Color {
        let matrix = match self.size.1 {
            0..=576 => Matrix::Television,
            _ => Matrix::Hd,
        };
        Color::from_rgba(matrix.rgba(color))
    }
}

impl Style {
    fn read(data: &mut Bytes) -> Result<Style> {
        let area = |data: &mut Bytes| -> Result<[u32; 4]> {
            Ok([data.u16()?, data.u16()?, data.u16()?, data.u16()?].map(u32::from))
        };
        let [left, top, _, _] = area(data)?;
        let [background, _] = data.array()?;
        // The box for the text is inside of the region.
        let [x, y, width, height] = area(data)?;
        let [flow, align, edge, _line_space, _font] = data.array()?;
        let [style, size, color, _outline_color, _outline_width] = data.array()?;
        Ok(Style {
            area: [left + x, top + y, width, height],
            flow,
            align: match align {
                1 => Align::Left,
                3 => Align::Right,
                _ => Align::Center,
            },
            edge: match edge {
                1 => Edge::Top,
                2 => Edge::Middle,
                _ => Edge::Bottom,
            },
            letters: Letters { style, size, color },
            background,
        })
    }

    fn place(&self, (width, height): (u32, u32)) -> Place {
        let [x, y, w, h] = self.area;
        let part = |value: u32, whole: u32| (f64::from(value) / f64::from(whole)).min(1.0);
        let (left, right) = (part(x, width), part(x + w, width));
        let (top, bottom) = (part(y, height), part(y + h, height));
        Place {
            align: self.align,
            edge: self.edge,
            y: Some(match self.edge {
                Edge::Top => top,
                Edge::Middle => (top + bottom) / 2.0,
                Edge::Bottom => bottom,
            }),
            area: (left < right).then_some((left, right)),
            writing: match self.flow {
                3 => Writing::VerticalFromRight,
                _ => Writing::Horizontal,
            },
        }
    }
}

enum Piece<'a> {
    Text(&'a [u8]),
    Line,
    Other,
}

/// Reads one piece of a text, which is letters or a change of how they look.
/// `first` is how the text starts.
fn read_piece<'a>(
    data: &mut Bytes<'a>,
    letters: &mut Letters,
    first: Letters,
) -> Result<Piece<'a>> {
    if data.u8()? != 0x1b {
        // What is between the pieces has no meaning.
        return Ok(Piece::Other);
    }
    let kind = data.u8()?;
    let length = data.u8()?;
    let mut contents = Bytes(data.take(length.into())?);
    match kind {
        1 => return Ok(Piece::Text(contents.0)),
        // The color and width of the outline follow.
        3 => letters.style = contents.u8()?,
        4 => letters.size = contents.u8()?,
        5 => letters.color = contents.u8()?,
        0x0a => return Ok(Piece::Line),
        0x0b => *letters = first,
        // The number of a font, which is a file on the disc.
        _ => {}
    }
    Ok(Piece::Other)
}

fn read_palette(data: &mut Bytes, palette: &mut Palette) -> Result<()> {
    let length = data.u16()?;
    let colors = data.take(length.into())?;
    for &[number, y, cr, cb, alpha] in colors.as_chunks().0 {
        palette[usize::from(number)] = Some([y, cb, cr, alpha]);
    }
    Ok(())
}

pub(crate) fn is_file(data: &[u8]) -> bool {
    data.starts_with(MAGIC)
}

/// Reads a file: the styles, how many texts there are, and the texts.
pub(crate) fn parse(data: &[u8], options: &Options, warnings: &mut Vec<Warning>) -> Vec<Cue> {
    let mut warn = |line, kind| warnings.push(Warning { line, kind });
    let data = data.strip_prefix(MAGIC).unwrap_or(data);
    let decoder = Decoder::new(data);
    let length = data.get(1..3).and_then(|length| Bytes(length).u16().ok());
    let texts = data.get(usize::from(length.unwrap_or(0)) + 5..);
    let mut cues = Vec::new();
    for (line, segment) in (1..).zip(segments(texts.unwrap_or_default())) {
        let mut is_certain = true;
        let mut decode = |bytes: &[u8]| {
            let (text, is_sure) = encoding::decode(bytes, options.encoding);
            is_certain &= is_sure;
            text
        };
        let dialog = segment.and_then(|(kind, mut contents)| match kind {
            TEXT => decoder.dialog(&mut contents, &mut decode),
            _ => Err(Error::Damaged("an unknown kind of segment")),
        });
        let Ok((dialog, result)) = dialog else {
            warn(line, WarningKind::UnknownLine);
            continue;
        };
        if result.is_err() {
            warn(line, WarningKind::UnknownLine);
        }
        if !is_certain {
            warn(line, WarningKind::Encoding);
        }
        if dialog.end <= dialog.start {
            warn(line, WarningKind::BadTime);
            continue;
        }
        let [start, end] = [dialog.start, dialog.end].map(|time| time * 100_000 / 9);
        cues.extend(dialog.cues.into_iter().map(|cue| Cue {
            start,
            end: Some(end),
            ..cue
        }));
    }
    cues
}
