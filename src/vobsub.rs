//! Subtitles of DVDs.
//!
//! Written from the notes about sub-pictures at dvd.sourceforge.net.

use std::collections::VecDeque;

use crate::bytes::Bytes;
use crate::file::lines;
use crate::picture::premultiply;
use crate::{Color, Error, Format, Item, Packet, Part, Picture, Result, Track, encoding};

/// Pixels of all versions of a picture. Usually only a fade has more than one.
const MAX_PIXELS: usize = 1 << 26;

/// How far the parts of a picture can be spread in a file.
const MAX_DISTANCE: usize = 1 << 20;

#[derive(Debug)]
pub(crate) struct Decoder {
    width: u32,
    height: u32,
    palette: Option<[Color; 16]>,
}

impl Decoder {
    /// `config` is the start of an `.idx` file.
    pub fn new(config: &[u8]) -> Decoder {
        let mut decoder = Decoder {
            width: 720,
            height: 576,
            palette: None,
        };
        for line in lines(&encoding::decode(config, None).0) {
            decoder.line(line);
        }
        decoder
    }

    fn line(&mut self, line: &str) -> Option<()> {
        let (name, value) = line.split_once(':')?;
        match name.trim() {
            "size" => {
                let (width, height) = value.trim().split_once('x')?;
                let size = |text: &str| {
                    text.trim()
                        .parse()
                        .ok()
                        .filter(|v| (1..=1 << 14).contains(v))
                };
                (self.width, self.height) = (size(width)?, size(height)?);
            }
            "palette" => {
                let colors = value.split([',', ' ']).filter(|text| !text.is_empty());
                let mut palette = [Color::rgb(0, 0, 0); 16];
                for (entry, text) in palette.iter_mut().zip(colors) {
                    let value = u32::from_str_radix(text.trim(), 16).ok()?;
                    let [_, r, g, b] = value.to_be_bytes();
                    *entry = Color::rgb(r, g, b);
                }
                self.palette = Some(palette);
            }
            _ => {}
        }
        Some(())
    }

    pub fn decode(
        &self,
        data: &[u8],
        start: i64,
        end: Option<i64>,
        items: &mut VecDeque<Item>,
    ) -> Result<()> {
        let mut state = State::default();
        let header = [data.first(), data.get(1), data.get(2), data.get(3)];
        let [Some(&a), Some(&b), Some(&c), Some(&d)] = header else {
            return Err(Error::Damaged("the data ends too early"));
        };
        let size = usize::from(u16::from_be_bytes([a, b]));
        let data = &data[..size.clamp(4, data.len())];
        let mut at = usize::from(u16::from_be_bytes([c, d]));
        let mut result = Ok(());
        let mut last: Option<Vec<Part>> = None;
        let mut budget = MAX_PIXELS;
        loop {
            let mut control = Bytes(data.get(at..).unwrap_or_default());
            let header = (control.u16(), control.u16());
            let (Ok(delay), Ok(next)) = header else {
                result = Err(Error::Damaged("the commands of a picture"));
                break;
            };
            result = result.and(state.run(&mut control));
            let time = start.saturating_add(i64::from(delay) * 1024 * 100_000 / 9);
            let parts = match state.is_visible {
                true => match state.draw(data, self.palette.as_ref(), &mut budget) {
                    Ok(part) => vec![part],
                    Err(error) => {
                        result = result.and(Err(error));
                        Vec::new()
                    }
                },
                false => Vec::new(),
            };
            // Commands that change nothing are frequent.
            if last.as_ref().unwrap_or(&Vec::new()) != &parts {
                if last.as_ref().is_some_and(|parts| !parts.is_empty())
                    && let Some(Item::Picture(before)) = items.back_mut()
                {
                    before.end = Some(time);
                }
                // An end is enough. An empty picture at that time could come
                // after the start of the next packet.
                if !parts.is_empty() {
                    items.push_back(Item::Picture(Picture {
                        start: time,
                        end: None,
                        width: self.width,
                        height: self.height,
                        parts: parts.clone(),
                    }));
                }
                last = Some(parts);
            }
            // The last commands refer to themselves.
            let next = usize::from(next);
            if next <= at {
                break;
            }
            at = next;
        }
        // Many discs leave out the end, and rely on the next picture.
        if let (Some(end), Some(true), Some(Item::Picture(picture))) =
            (end, last.map(|parts| !parts.is_empty()), items.back_mut())
        {
            picture.end = Some(end.max(picture.start));
        }
        result
    }
}

/// What the commands have set so far.
#[derive(Debug, Default)]
struct State {
    is_visible: bool,
    is_forced: bool,
    /// For each of the four pixel values, an entry of the palette.
    colors: [u8; 4],
    /// Opacity of each, from 0 to 15.
    alphas: [u8; 4],
    /// Left, right, top and bottom, all of them inside.
    area: [usize; 4],
    /// Where the pixels of the even and odd rows are.
    offsets: Option<[u16; 2]>,
}

impl State {
    fn run(&mut self, data: &mut Bytes) -> Result<()> {
        let nibbles = |[high, low]: [u8; 2]| [low & 15, low >> 4, high & 15, high >> 4];
        loop {
            match data.u8()? {
                0 => {
                    self.is_forced = true;
                    self.is_visible = true;
                }
                1 => self.is_visible = true,
                2 => self.is_visible = false,
                3 => self.colors = nibbles(data.array()?),
                4 => self.alphas = nibbles(data.array()?),
                5 => {
                    let [a, b, c, d, e, f] = data.array()?.map(usize::from);
                    self.area = [
                        a << 4 | b >> 4,
                        (b & 15) << 8 | c,
                        d << 4 | e >> 4,
                        (e & 15) << 8 | f,
                    ];
                }
                6 => self.offsets = Some([data.u16()?, data.u16()?]),
                // Changes of colors within the picture, which are for menus.
                7 => {
                    let length = data.u16()?;
                    data.take(usize::from(length).saturating_sub(2))?;
                }
                0xff => return Ok(()),
                _ => return Err(Error::Unsupported("a command of a DVD picture")),
            }
        }
    }

    fn draw(&self, data: &[u8], palette: Option<&[Color; 16]>, budget: &mut usize) -> Result<Part> {
        let [left, right, top, bottom] = self.area;
        let offsets = self
            .offsets
            .ok_or(Error::Damaged("a picture has no pixels"))?;
        if right < left || bottom < top {
            return Err(Error::Damaged("the area of a picture"));
        }
        let (width, height) = (right - left + 1, bottom - top + 1);
        *budget = budget
            .checked_sub(width * height)
            .ok_or(Error::Damaged("a picture has too many versions"))?;
        let color = |value: usize| {
            let Color { r, g, b, .. } = match palette {
                Some(palette) => palette[usize::from(self.colors[value])],
                // A guess that is readable: white letters with a dark outline.
                None => [
                    Color::rgb(0, 0, 0),
                    Color::rgb(255, 255, 255),
                    Color::rgb(0, 0, 0),
                    Color::rgb(128, 128, 128),
                ][value],
            };
            premultiply([r, g, b, self.alphas[value] * 17])
        };
        let colors = [color(0), color(1), color(2), color(3)];
        let mut rows = offsets.map(|offset| Nibbles {
            data,
            at: usize::from(offset) * 2,
        });
        let mut pixels = Vec::with_capacity(width * height * 4);
        for y in 0..height {
            let nibbles = &mut rows[y % 2];
            let mut x = 0;
            while x < width {
                let (value, length) = nibbles
                    .run()
                    .ok_or(Error::Damaged("the pixels of a picture"))?;
                let length = match length {
                    0 => width - x,
                    _ => length.min(width - x),
                };
                pixels.extend(std::iter::repeat_n(colors[value], length).flatten());
                x += length;
            }
            nibbles.align();
        }
        Ok(Part {
            x: left as u32,
            y: top as u32,
            width: width as u32,
            height: height as u32,
            pixels,
            is_forced: self.is_forced,
        })
    }
}

/// Reads half bytes.
pub(crate) struct Nibbles<'a> {
    pub data: &'a [u8],
    pub at: usize,
}

impl Nibbles<'_> {
    pub fn next(&mut self) -> Option<usize> {
        let byte = usize::from(*self.data.get(self.at / 2)?);
        let shift = if self.at.is_multiple_of(2) { 4 } else { 0 };
        self.at += 1;
        Some(byte >> shift & 15)
    }

    /// Goes on at a whole byte, where rows start.
    pub fn align(&mut self) {
        self.at = self.at.next_multiple_of(2);
    }

    /// Reads a pixel value and how often it comes. 0 stands for the rest of the
    /// row.
    pub fn run(&mut self) -> Option<(usize, usize)> {
        let mut code = self.next()?;
        // The number of zeros in front tells how long the code is.
        for limit in [0x4, 0x10, 0x40] {
            if code >= limit {
                break;
            }
            code = code << 4 | self.next()?;
        }
        Some((code & 3, code >> 2))
    }
}

/// Reads a pair of `.idx` and `.sub` files. There can be several tracks.
///
/// Subtitles whose data is missing or damaged are left out.
pub fn read_vobsub(index: &[u8], data: &[u8]) -> Result<Vec<Track>> {
    let (index, _) = encoding::decode(index, None);
    let mut config = String::new();
    let mut tracks: Vec<(Track, u8)> = Vec::new();
    let mut delay = 0;
    for line in lines(&index) {
        let line = line.trim();
        let Some((name, value)) = line.split_once(':').filter(|_| !line.starts_with('#')) else {
            // The names of tracks can be in comments.
            continue;
        };
        let value = value.trim();
        match name.trim() {
            "id" => {
                let (language, rest) = value.split_once(',').unwrap_or((value, ""));
                let number = rest
                    .split_once(':')
                    .and_then(|(_, n)| n.trim().parse().ok());
                let language = language.trim();
                let track = Track {
                    format: Format::VobSub,
                    config: Vec::new(),
                    language: Some(language.to_owned()).filter(|l| !l.is_empty() && l != "--"),
                    name: None,
                    packets: Vec::new(),
                };
                tracks.push((track, number.unwrap_or(tracks.len() as u8)));
                delay = 0;
            }
            "alt" => {
                if let Some((track, _)) = tracks.last_mut() {
                    track.name = Some(value.to_owned());
                }
            }
            "delay" => delay = time(value).unwrap_or(0).saturating_add(delay),
            "timestamp" => {
                let Some((track, number)) = tracks.last_mut() else {
                    continue;
                };
                let entry = value.split_once(',').and_then(|(start, position)| {
                    let (_, position) = position.split_once(':')?;
                    let position = usize::from_str_radix(position.trim(), 16).ok()?;
                    Some((time(start)?, position))
                });
                let packet = entry.and_then(|(start, position)| {
                    Some(Packet {
                        start: start.saturating_add(delay).max(0),
                        duration: None,
                        data: packet(data.get(position..)?, *number)?,
                    })
                });
                track.packets.extend(packet);
            }
            "size" | "palette" => {
                config.push_str(line);
                config.push('\n');
            }
            _ => {}
        }
    }
    if tracks.is_empty() {
        return Err(Error::UnknownFormat);
    }
    let finish = |(track, _)| Track {
        config: config.clone().into_bytes(),
        ..track
    };
    Ok(tracks.into_iter().map(finish).collect())
}

/// Reads `hours:minutes:seconds:thousandths`, maybe with a sign.
fn time(text: &str) -> Option<i64> {
    let text = text.trim();
    let digits = text.trim_start_matches(['+', '-']);
    let mut parts = digits.split(':').map(|part| part.trim().parse::<u32>());
    let mut next = || Some(i64::from(parts.next()?.ok()?));
    let (hours, minutes, seconds, thousandths) = (next()?, next()?, next()?, next()?);
    let total = ((hours * 60 + minutes) * 60 + seconds) * 1000 + thousandths;
    let sign = if text.starts_with('-') { -1 } else { 1 };
    total.checked_mul(sign * 1_000_000)
}

/// Collects a picture from an MPEG program stream. It can be spread over
/// several packets, with those of other tracks in between.
fn packet(data: &[u8], track: u8) -> Option<Vec<u8>> {
    let mut data = Bytes(&data[..data.len().min(MAX_DISTANCE)]);
    let mut picture: Vec<u8> = Vec::new();
    loop {
        let [0, 0, 1, kind] = data.array().ok()? else {
            return None;
        };
        // Start of a pack, with up to 7 bytes at its end that mean nothing.
        if kind == 0xba {
            let header = data.take(10).ok()?;
            data.take(usize::from(header[9] & 7)).ok()?;
            continue;
        }
        let length = data.u16().ok()?;
        let mut contents = Bytes(data.take(length.into()).ok()?);
        // Private stream 1. Others are padding, sound or pictures.
        if kind != 0xbd {
            continue;
        }
        contents.take(2).ok()?;
        let header = contents.u8().ok()?;
        contents.take(header.into()).ok()?;
        if contents.u8().ok()? != 0x20 | track & 0x1f {
            continue;
        }
        picture.extend(contents.0);
        if let [a, b, ..] = picture[..] {
            let size = usize::from(u16::from_be_bytes([a, b]));
            if size < 4 {
                return None;
            }
            if picture.len() >= size {
                picture.truncate(size);
                return Some(picture);
            }
        }
    }
}
