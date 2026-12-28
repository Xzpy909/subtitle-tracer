//! Subtitles of Super Video CDs and of their relative, the China Video Disc.
//!
//! There is no public specification. The structure is known from descriptions in
//! the source code of VLC.

use std::collections::VecDeque;

use crate::bytes::Bytes;
use crate::picture::{Matrix, Size, premultiply};
use crate::vobsub::Nibbles;
use crate::{Error, Item, Part, Picture, Result};

const MAX_PIXELS: usize = 1 << 22;

/// The length of a picture has 16 bits.
const MAX_LENGTH: usize = 1 << 17;

const NO_START: Error = Error::Damaged("the start of a picture is missing");
const BAD_PIXELS: Error = Error::Damaged("the pixels of a picture");

/// Super Video CD.
#[derive(Debug, Default)]
pub(crate) struct Svcd {
    pub size: Size,
    open: Option<Open>,
}

/// A picture that is not complete yet.
#[derive(Debug)]
struct Open {
    start: i64,
    end: Option<i64>,
    /// Its number, and that of its last packet.
    image: u16,
    packet: u8,
    data: Vec<u8>,
}

impl Svcd {
    pub fn reset(&mut self) {
        self.open = None;
    }

    pub fn decode(
        &mut self,
        data: &[u8],
        start: i64,
        end: Option<i64>,
        items: &mut VecDeque<Item>,
    ) -> Result<()> {
        let mut data = Bytes(data);
        // The kind of stream (0x70) and the number of the track.
        data.take(2)?;
        let number = data.u8()?;
        let (is_last, packet) = (number & 0x80 != 0, number & 0x7f);
        let image = data.u16()?;
        let before = self.open.take();
        let mut open = match packet {
            0 => Open {
                start,
                end,
                image,
                packet,
                data: Vec::new(),
            },
            _ => before
                .filter(|open| open.image == image && open.packet + 1 == packet)
                .ok_or(NO_START)?,
        };
        open.packet = packet;
        open.data.extend(data.0);
        if open.data.len() > MAX_LENGTH {
            return Err(Error::Damaged("a picture is too large"));
        }
        if !is_last {
            self.open = Some(open);
            return Ok(());
        }
        let data = &open.data[..];
        let mut header = Bytes(data);
        let size = usize::from(header.u16()?);
        let data = &data[..size.clamp(2, data.len())];
        let mut header = Bytes(&data[2..]);
        let options = header.u8()?;
        header.u8()?;
        let duration = match options & 8 {
            0 => None,
            _ => Some(header.u32()?),
        };
        let mut picture = Image::default();
        for value in &mut picture.area {
            *value = header.u16()?.into();
        }
        for color in &mut picture.colors {
            let [y, cr, cb, alpha] = header.array()?;
            *color = [y, cb, cr, alpha];
        }
        // Movement, which nobody seems to know more about.
        if header.u8()? != 0 {
            header.u32()?;
        }
        let second = usize::from(header.u16()?);
        let pixels = header.0;
        let fields = [pixels, pixels.get(second..).unwrap_or_default()];
        let mut rows = fields.map(|data| Nibbles { data, at: 0 });
        let draw = |row: &mut [u8], y: usize| {
            let nibbles = &mut rows[y % 2];
            // Each half byte is one or two pixels, so one can be left.
            let mut left = None;
            let mut next = || match left.take() {
                Some(value) => Some(value),
                None => {
                    let nibble = nibbles.next()?;
                    left = Some(nibble & 3);
                    Some(nibble >> 2)
                }
            };
            let mut x = 0;
            while x < row.len() {
                let value = next()?;
                let count = match value {
                    0 => next()? + 1,
                    _ => 1,
                };
                let end = (x + count).min(row.len());
                row[x..end].fill(value as u8);
                x = end;
            }
            nibbles.align();
            Some(())
        };
        let (start, end) = (open.start, end_of(open.start, open.end, duration));
        picture.finish(draw, self.size, start, end, items)
    }
}

/// China Video Disc.
#[derive(Debug, Default)]
pub(crate) struct Cvd {
    pub size: Size,
    open: Option<(i64, Vec<u8>)>,
}

impl Cvd {
    pub fn reset(&mut self) {
        self.open = None;
    }

    pub fn decode(
        &mut self,
        data: &[u8],
        start: i64,
        end: Option<i64>,
        items: &mut VecDeque<Item>,
    ) -> Result<()> {
        // The number of the track is in front.
        let mut part = Bytes(data);
        part.u8()?;
        let before = self.open.take().filter(|(time, _)| *time == start);
        let mut data = before.map_or_else(Vec::new, |(_, data)| data);
        data.extend(part.0);
        let mut header = Bytes(&data);
        let size = usize::from(header.u16()?);
        // Pictures can be up to four bytes longer than they say.
        if data.len() < size {
            self.open = Some((start, data));
            return Ok(());
        }
        let commands = usize::from(header.u16()?);
        let mut picture = Image::default();
        let mut duration = None;
        let mut offsets = [4, 0];
        let mut corner = [0; 2];
        let list = data.get(commands..).filter(|_| commands >= 4);
        for command in list.ok_or(NO_START)?.as_chunks().0 {
            let &[kind, a, b, c] = command;
            let place = [
                usize::from(a & 15) << 6 | usize::from(b >> 2),
                usize::from(b & 3) << 8 | usize::from(c),
            ];
            let offset = usize::from(u16::from_be_bytes([b, c]));
            match kind {
                0x04 => duration = Some(u32::from_be_bytes([0, a, b, c])),
                0x17 => [picture.area[0], picture.area[1]] = place,
                0x1f => corner = place,
                0x24..=0x27 => {
                    let color = &mut picture.colors[usize::from(kind - 0x24)];
                    *color = [a, c, b, color[3]];
                }
                0x37 => {
                    let alphas = [c & 15, c >> 4, b & 15, b >> 4];
                    for (color, alpha) in picture.colors.iter_mut().zip(alphas) {
                        color[3] = alpha * 17;
                    }
                }
                0x47 => offsets[0] = offset,
                0x4f => offsets[1] = offset,
                // The others are for menus, or not known.
                _ => {}
            }
        }
        let [left, top, width, height] = &mut picture.area;
        if corner[0] < *left || corner[1] < *top {
            return Err(Error::Damaged("the area of a picture"));
        }
        (*width, *height) = (corner[0] - *left + 1, corner[1] - *top + 1);
        let mut rows = offsets.map(|offset| Nibbles {
            data: &data[..commands],
            at: offset * 2,
        });
        let draw = |row: &mut [u8], y: usize| {
            // Without a place of their own, the odd rows follow the even ones.
            if y == 1 && offsets[1] < 4 {
                rows[1].at = rows[0].at;
            }
            let nibbles = &mut rows[y % 2];
            let mut x = 0;
            while x < row.len() {
                let nibble = nibbles.next()?;
                let (value, count) = match nibble {
                    // The rest of the row.
                    0 => (nibbles.next()? & 3, row.len()),
                    _ => (nibble & 3, nibble >> 2),
                };
                let end = (x + count).min(row.len());
                row[x..end].fill(value as u8);
                x = end;
            }
            nibbles.align();
            Some(())
        };
        let end = end_of(start, end, duration);
        picture.finish(draw, self.size, start, end, items)
    }
}

/// The end of a picture, whose own duration is in 90,000ths of a second. It
/// counts more than that of the packet.
fn end_of(start: i64, end: Option<i64>, duration: Option<u32>) -> Option<i64> {
    match duration {
        None | Some(0) => end,
        Some(duration) => Some(start.saturating_add(i64::from(duration) * 100_000 / 9)),
    }
}

/// A picture of four colors.
#[derive(Default)]
struct Image {
    /// Left, top, width and height.
    area: [usize; 4],
    /// Y, Cb, Cr and alpha.
    colors: [[u8; 4]; 4],
}

impl Image {
    /// `draw` fills a row with the numbers of colors, and gives `None` if the data
    /// ends. It is called for all even rows, and then for the odd ones. What is
    /// there is shown.
    fn finish(
        self,
        mut draw: impl FnMut(&mut [u8], usize) -> Option<()>,
        size: Size,
        start: i64,
        end: Option<i64>,
        items: &mut VecDeque<Item>,
    ) -> Result<()> {
        let [x, y, width, height] = self.area;
        if width * height > MAX_PIXELS {
            return Err(Error::Damaged("a picture is too large"));
        }
        let colors = self.colors.map(|c| premultiply(Matrix::Television.rgba(c)));
        let mut result = Ok(());
        let mut rows = vec![0; width * height];
        for y in (0..height).step_by(2).chain((1..height).step_by(2)) {
            if draw(&mut rows[y * width..][..width], y).is_none() {
                result = Err(BAD_PIXELS);
            }
        }
        let pixels: Vec<u8> = rows
            .iter()
            .flat_map(|&value| colors[usize::from(value)])
            .collect();
        let mut parts = Vec::new();
        if !pixels.is_empty() {
            parts.push(Part {
                x: x as u32,
                y: y as u32,
                width: width as u32,
                height: height as u32,
                pixels,
                is_forced: false,
            });
        }
        items.push_back(Item::Picture(Picture {
            start,
            end,
            width: size.0,
            height: size.1,
            parts,
        }));
        result
    }
}
