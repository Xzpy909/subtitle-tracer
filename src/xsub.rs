//! Subtitles of DivX files, which are AVI files.
//!
//! There is no public specification. The structure is known from what FFmpeg
//! reads and writes.

use std::collections::VecDeque;

use crate::bytes::Bytes;
use crate::picture::{Size, premultiply};
use crate::vobsub::Nibbles;
use crate::{Error, Item, Part, Picture, Result};

const MAX_PIXELS: usize = 1 << 22;

#[derive(Debug)]
pub(crate) struct Decoder {
    pub size: Size,
    /// The newer kind has an opacity for each color.
    has_alpha: bool,
}

impl Decoder {
    /// `config` is the name of the format in the file.
    pub fn new(config: &[u8]) -> Decoder {
        Decoder {
            size: Size::default(),
            has_alpha: config.eq_ignore_ascii_case(b"DXSA"),
        }
    }

    pub fn decode(
        &self,
        data: &[u8],
        start: i64,
        end: Option<i64>,
        items: &mut VecDeque<Item>,
    ) -> Result<()> {
        let mut data = Bytes(data);
        // The times are in front, such as `[00:00:01.000-00:00:02.500]`.
        let times = data.take(27)?;
        let [b'[', times @ .., b']'] = times else {
            return Err(Error::Damaged("the times of a picture"));
        };
        let (start, end) = match (time(&times[..12]), time(&times[13..])) {
            (Some(start), Some(end)) => (start, Some(end.max(start))),
            _ => (start, end),
        };
        let mut word = || data.array().map(u16::from_le_bytes);
        let (width, height) = (usize::from(word()?), usize::from(word()?));
        let (x, y) = (word()?.into(), word()?.into());
        // The opposite corner, and where the second half of the rows starts, which
        // is wrong in some files.
        data.take(6)?;
        let mut colors = [[0; 4]; 4];
        for (i, color) in colors.iter_mut().enumerate() {
            let [r, g, b] = data.array()?;
            *color = [r, g, b, if i == 0 { 0 } else { 255 }];
        }
        if self.has_alpha {
            for color in &mut colors {
                color[3] = data.u8()?;
            }
        }
        if width * height > MAX_PIXELS {
            return Err(Error::Damaged("a picture is too large"));
        }
        let colors = colors.map(premultiply);
        let mut pixels = vec![0; width * height * 4];
        let result = draw(&mut pixels, width, colors, data.0);
        let mut parts = Vec::new();
        if !pixels.is_empty() {
            parts.push(Part {
                x,
                y,
                width: width as u32,
                height: height as u32,
                pixels,
                is_forced: false,
            });
        }
        items.push_back(Item::Picture(Picture {
            start,
            end,
            width: self.size.0,
            height: self.size.1,
            parts,
        }));
        result
    }
}

/// First come the even rows, then the odd ones.
fn draw(pixels: &mut [u8], width: usize, colors: [[u8; 4]; 4], data: &[u8]) -> Result<()> {
    let mut nibbles = Nibbles { data, at: 0 };
    for field in 0..2 {
        let rows = pixels.chunks_exact_mut(width.max(1) * 4);
        for row in rows.skip(field).step_by(2) {
            let mut row = row.as_chunks_mut().0.iter_mut();
            while row.len() > 0 {
                let run = nibbles.run();
                let (value, length) = run.ok_or(Error::Damaged("the pixels of a picture"))?;
                let length = if length == 0 { row.len() } else { length };
                for pixel in row.by_ref().take(length) {
                    *pixel = colors[value];
                }
            }
            nibbles.align();
        }
    }
    Ok(())
}

/// Reads `hours:minutes:seconds.thousandths`.
fn time(text: &[u8]) -> Option<i64> {
    let mut total = 0;
    // The value of each digit in thousandths of a second.
    let values = [
        36_000_000, 3_600_000, 0, 600_000, 60_000, 0, 10_000, 1000, 0, 100, 10, 1,
    ];
    for (&letter, value) in text.iter().zip(values) {
        match (letter, value) {
            (b':' | b'.', 0) => {}
            (b'0'..=b'9', 1..) => total += i64::from(letter - b'0') * value,
            _ => return None,
        }
    }
    Some(total * 1_000_000)
}
