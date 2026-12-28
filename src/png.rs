//! Reading PNG pictures, which some XML subtitles contain.

use crate::bytes::Bytes;
use crate::inflate::zlib;
use crate::picture::premultiply;
use crate::{Error, Result};

pub(crate) const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

const DAMAGED: Error = Error::Damaged("a PNG picture");

/// More would not fit on any screen.
const MAX_SIDE: u32 = 8192;

/// A picture with premultiplied RGBA pixels.
pub(crate) struct Png {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

struct Reader<'a> {
    color_type: u8,
    depth: usize,
    palette: &'a [u8],
    transparency: &'a [u8],
}

/// Takes the PNG file at the start of the data.
pub(crate) fn take_file<'a>(data: &mut &'a [u8]) -> Option<&'a [u8]> {
    let whole = *data;
    let mut rest = Bytes(whole.strip_prefix(SIGNATURE)?);
    loop {
        let (kind, _) = chunk(&mut rest).ok()?;
        if &kind == b"IEND" {
            let (file, after) = whole.split_at(whole.len() - rest.0.len());
            *data = after;
            return Some(file);
        }
    }
}

fn chunk<'a>(data: &mut Bytes<'a>) -> Result<([u8; 4], &'a [u8])> {
    let length = data.u32()? as usize;
    let kind = data.array()?;
    let contents = data.take(length)?;
    data.take(4)?;
    Ok((kind, contents))
}

/// Reads the width and height.
pub(crate) fn size(data: &[u8]) -> Result<(u32, u32)> {
    let mut data = Bytes(data.strip_prefix(SIGNATURE).ok_or(DAMAGED)?);
    let (kind, header) = chunk(&mut data)?;
    let mut header = Bytes(header);
    let (width, height) = (header.u32()?, header.u32()?);
    let is_good = |side| (1..=MAX_SIDE).contains(&side);
    match &kind == b"IHDR" && is_good(width) && is_good(height) {
        true => Ok((width, height)),
        false => Err(DAMAGED),
    }
}

pub(crate) fn decode(data: &[u8]) -> Result<Png> {
    let (width, height) = size(data)?;
    let mut chunks = Bytes(&data[SIGNATURE.len()..]);
    let (_, header) = chunk(&mut chunks)?;
    let &[depth, color_type, 0, 0, interlace] = &header[8..] else {
        return Err(DAMAGED);
    };
    let mut reader = Reader {
        color_type,
        depth: depth.into(),
        palette: &[],
        transparency: &[],
    };
    let mut compressed = Vec::new();
    while let Ok((kind, contents)) = chunk(&mut chunks) {
        match &kind {
            b"PLTE" => reader.palette = contents,
            b"tRNS" => reader.transparency = contents,
            b"IDAT" => compressed.extend_from_slice(contents),
            b"IEND" => break,
            _ => {}
        }
    }
    let channels = match (color_type, depth) {
        (0, 1 | 2 | 4 | 8 | 16) | (3, 1 | 2 | 4 | 8) => 1,
        (2, 8 | 16) => 3,
        (4, 8 | 16) => 2,
        (6, 8 | 16) => 4,
        _ => return Err(DAMAGED),
    };
    let bits = channels * reader.depth;
    // The start and distance of the pixels in each pass, across and down.
    let passes: &[[usize; 4]] = match interlace {
        0 => &[[0, 1, 0, 1]],
        1 => &[
            [0, 8, 0, 8],
            [4, 8, 0, 8],
            [0, 4, 4, 8],
            [2, 4, 0, 4],
            [0, 2, 2, 4],
            [1, 2, 0, 2],
            [0, 1, 1, 2],
        ],
        _ => return Err(DAMAGED),
    };
    let (width_now, height_now) = (width as usize, height as usize);
    let sizes = passes.iter().map(|&[x, step_x, y, step_y]| {
        let columns = width_now.saturating_sub(x).div_ceil(step_x);
        let rows = height_now.saturating_sub(y).div_ceil(step_y);
        (columns, if columns == 0 { 0 } else { rows })
    });
    let row_size = |columns: usize| (columns * bits).div_ceil(8);
    let total = sizes
        .clone()
        .map(|(columns, rows)| (row_size(columns) + 1) * rows);
    let raw = zlib(&compressed, total.sum())?;
    let mut raw = Bytes(&raw);
    let mut pixels = vec![0; width_now * height_now * 4];
    for ((columns, rows), &[x, step_x, y, step_y]) in sizes.zip(passes) {
        let mut before = vec![0; row_size(columns)];
        for row in 0..rows {
            let filter = raw.u8()?;
            let mut line = raw.take(row_size(columns))?.to_vec();
            unfilter(filter, &mut line, &before, bits.div_ceil(8))?;
            for column in 0..columns {
                let at = ((y + row * step_y) * width_now + x + column * step_x) * 4;
                let color = reader.pixel(&line, column);
                pixels[at..at + 4].copy_from_slice(&premultiply(color));
            }
            before = line;
        }
    }
    Ok(Png {
        width,
        height,
        pixels,
    })
}

/// Restores a row. `distance` is the number of bytes of a pixel.
pub(crate) fn unfilter(filter: u8, line: &mut [u8], before: &[u8], distance: usize) -> Result<()> {
    for i in 0..line.len() {
        let above = before[i];
        let (left, corner) = match i.checked_sub(distance) {
            Some(at) => (line[at], before[at]),
            None => (0, 0),
        };
        let guess = match filter {
            0 => 0,
            1 => left,
            2 => above,
            3 => ((u16::from(left) + u16::from(above)) / 2) as u8,
            4 => {
                let (a, b, c) = (i16::from(left), i16::from(above), i16::from(corner));
                let all = [(left, b - c), (above, a - c), (corner, a + b - 2 * c)];
                // The first of the closest ones counts.
                let best = all.into_iter().min_by_key(|(_, distance)| distance.abs());
                best.map_or(0, |best| best.0)
            }
            _ => return Err(DAMAGED),
        };
        line[i] = line[i].wrapping_add(guess);
    }
    Ok(())
}

impl Reader<'_> {
    fn pixel(&self, line: &[u8], column: usize) -> [u8; 4] {
        // Only the upper half of 16 bits is used.
        let bytes = self.depth.div_ceil(8);
        let sample = |channels: usize, i: usize| line[(column * channels + i) * bytes];
        // The color that is transparent has 16 bits for each part.
        let is_transparent = |channels: usize| {
            let start = column * channels * bytes;
            let parts = line[start..start + channels * bytes].chunks(bytes);
            let mut wanted = self.transparency.chunks(2);
            self.transparency.len() == channels * 2
                && parts.into_iter().all(|part| {
                    let wanted = wanted.next().unwrap_or_default();
                    wanted.ends_with(part)
                })
        };
        match self.color_type {
            0 | 3 => {
                let value = match self.depth {
                    8 | 16 => sample(1, 0),
                    depth => {
                        let shift = 8 - depth - column * depth % 8;
                        line[column * depth / 8] >> shift & ((1 << depth) - 1)
                    }
                };
                if self.color_type == 3 {
                    let entry = self.palette.as_chunks::<3>().0.get(usize::from(value));
                    let entry = entry.unwrap_or(&[0; 3]);
                    let alpha = self.transparency.get(usize::from(value));
                    return [entry[0], entry[1], entry[2], *alpha.unwrap_or(&255)];
                }
                let is_clear = match self.depth {
                    8 | 16 => is_transparent(1),
                    _ => self.transparency == [0, value],
                };
                let gray = match self.depth {
                    8 | 16 => value,
                    depth => value * (255 / ((1 << depth) - 1)),
                };
                [gray, gray, gray, if is_clear { 0 } else { 255 }]
            }
            2 => {
                let alpha = if is_transparent(3) { 0 } else { 255 };
                [sample(3, 0), sample(3, 1), sample(3, 2), alpha]
            }
            4 => [sample(2, 0), sample(2, 0), sample(2, 0), sample(2, 1)],
            _ => [sample(4, 0), sample(4, 1), sample(4, 2), sample(4, 3)],
        }
    }
}
