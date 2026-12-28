//! Presentation graphics of Blu-ray discs.
//!
//! There is no public specification. The structure is known from descriptions
//! by others and from patents.

use std::collections::{HashMap, VecDeque};

use crate::bytes::Bytes;
use crate::picture::premultiply;
use crate::{Error, Format, Item, Packet, Part, Picture, Result, Track};

const PALETTE: u8 = 0x14;
const OBJECT: u8 = 0x15;
const COMPOSITION: u8 = 0x16;
const END: u8 = 0x80;

/// Pixels of all objects that are kept. A disc has much less memory for them.
const MAX_PIXELS: usize = 1 << 25;

type Palette = [[u8; 4]; 256];

#[derive(Debug, Default)]
pub(crate) struct Decoder {
    palettes: HashMap<u8, Box<[[u8; 4]; 256]>>,
    objects: HashMap<u16, Object>,
    /// The object whose data is not complete, and how much is missing.
    open: Option<(u16, usize)>,
    /// What to show when the display set ends.
    composition: Option<Composition>,
    /// Nothing can be shown before the first complete display set.
    has_start: bool,
}

#[derive(Debug, Default)]
struct Object {
    width: usize,
    height: usize,
    data: Vec<u8>,
}

#[derive(Debug)]
struct Composition {
    start: i64,
    end: Option<i64>,
    width: u16,
    height: u16,
    palette: u8,
    parts: Vec<Reference>,
}

/// An object on the screen.
#[derive(Debug)]
struct Reference {
    object: u16,
    x: u16,
    y: u16,
    is_forced: bool,
    /// Left, top, width and height of what is visible.
    crop: Option<[u16; 4]>,
}

/// Goes through the segments of a packet: their types and contents.
fn segments(data: &[u8]) -> impl Iterator<Item = Result<(u8, Bytes<'_>)>> {
    let mut data = Bytes(data);
    std::iter::from_fn(move || {
        if data.is_empty() {
            return None;
        }
        let mut read = || {
            let kind = data.u8()?;
            let length = data.u16()?;
            Ok((kind, Bytes(data.take(length.into())?)))
        };
        let segment = read();
        if segment.is_err() {
            data = Bytes(&[]);
        }
        Some(segment)
    })
}

/// The state of a composition says whether earlier ones matter.
fn is_start(state: u8) -> bool {
    state & 0xc0 != 0
}

pub(crate) fn is_key(packet: &[u8]) -> bool {
    segments(packet).flatten().any(|(kind, contents)| {
        kind == COMPOSITION && contents.0.get(7).is_some_and(|&state| is_start(state))
    })
}

impl Decoder {
    pub fn decode(
        &mut self,
        data: &[u8],
        start: i64,
        end: Option<i64>,
        items: &mut VecDeque<Item>,
    ) -> Result<()> {
        let mut result = Ok(());
        for segment in segments(data) {
            let read = segment.and_then(|(kind, mut contents)| match kind {
                PALETTE => self.palette(&mut contents),
                OBJECT => self.object(&mut contents),
                COMPOSITION => self.composition(&mut contents, start, end),
                END => match self.composition.take() {
                    Some(composition) => {
                        let (picture, result) = self.draw(&composition);
                        items.push_back(Item::Picture(picture));
                        result
                    }
                    None => Ok(()),
                },
                // Windows only help players to reserve memory.
                _ => Ok(()),
            });
            result = result.and(read);
        }
        result
    }

    fn palette(&mut self, data: &mut Bytes) -> Result<()> {
        let id = data.u8()?;
        data.u8()?;
        // Colors that are not in the segment stay as they were.
        let palette = self.palettes.entry(id);
        let palette = palette.or_insert_with(|| Box::new([[0; 4]; 256]));
        while !data.is_empty() {
            let [index, y, cr, cb, alpha] = data.array()?;
            palette[usize::from(index)] = [y, cb, cr, alpha];
        }
        Ok(())
    }

    fn object(&mut self, data: &mut Bytes) -> Result<()> {
        let id = data.u16()?;
        data.u8()?;
        let is_first = data.u8()? & 0x80 != 0;
        if is_first {
            self.open = None;
            self.objects.remove(&id);
            let length = data.u24()? as usize;
            let (width, height) = (data.u16()?.into(), data.u16()?.into());
            let used: usize = self.objects.values().map(|o| o.width * o.height).sum();
            if used + width * height > MAX_PIXELS {
                return Err(Error::Damaged("an object is too large"));
            }
            let missing = length
                .checked_sub(4)
                .ok_or(Error::Damaged("the length of an object"))?;
            let object = Object {
                width,
                height,
                data: Vec::new(),
            };
            self.objects.insert(id, object);
            self.open = Some((id, missing));
        }
        let (Some((open, missing)), Some(object)) = (&mut self.open, self.objects.get_mut(&id))
        else {
            return Err(Error::Damaged("the start of an object is missing"));
        };
        if *open != id {
            return Err(Error::Damaged("the start of an object is missing"));
        }
        let part = &data.0[..data.0.len().min(*missing)];
        object.data.extend(part);
        *missing -= part.len();
        Ok(())
    }

    fn composition(&mut self, data: &mut Bytes, start: i64, end: Option<i64>) -> Result<()> {
        self.composition = None;
        let (width, height) = (data.u16()?, data.u16()?);
        data.take(3)?;
        let state = data.u8()?;
        if is_start(state) {
            self.has_start = true;
            self.palettes.clear();
            self.objects.clear();
            self.open = None;
        } else if !self.has_start {
            // That is normal after a seek.
            return Ok(());
        }
        // The next field tells whether only the palette changes.
        data.u8()?;
        let palette = data.u8()?;
        let mut parts = Vec::new();
        for _ in 0..data.u8()? {
            let object = data.u16()?;
            data.u8()?;
            let flags = data.u8()?;
            let (x, y) = (data.u16()?, data.u16()?);
            let crop = match flags & 0x80 {
                0 => None,
                _ => Some([data.u16()?, data.u16()?, data.u16()?, data.u16()?]),
            };
            parts.push(Reference {
                object,
                x,
                y,
                is_forced: flags & 0x40 != 0,
                crop,
            });
        }
        self.composition = Some(Composition {
            start,
            end,
            width,
            height,
            palette,
            parts,
        });
        Ok(())
    }

    /// Draws what is there, even if something is missing.
    fn draw(&self, composition: &Composition) -> (Picture, Result<()>) {
        let mut result = Ok(());
        let mut parts = Vec::new();
        let mut budget = MAX_PIXELS;
        let palette = self.palettes.get(&composition.palette);
        let colors = palette.map(|palette| colors(palette, composition.height));
        for reference in &composition.parts {
            let object = self.objects.get(&reference.object);
            let (Some(object), Some(colors)) = (object, &colors) else {
                result = Err(Error::Damaged("a palette or object is missing"));
                continue;
            };
            let size = object.width * object.height;
            if size > budget {
                result = Err(Error::Damaged("too many objects"));
                break;
            }
            budget -= size;
            let (indexes, is_complete) = object.unpack();
            if !is_complete {
                result = Err(Error::Damaged("the pixels of an object"));
            }
            let [left, top, width, height] = match reference.crop {
                None => [0, 0, object.width, object.height],
                Some(crop) => {
                    let [left, top, width, height] = crop.map(usize::from);
                    let (left, top) = (left.min(object.width), top.min(object.height));
                    let width = width.min(object.width - left);
                    [left, top, width, height.min(object.height - top)]
                }
            };
            if width == 0 || height == 0 {
                continue;
            }
            let rows = indexes.chunks_exact(object.width).skip(top).take(height);
            let pixels = rows
                .flat_map(|row| &row[left..left + width])
                .flat_map(|&index| colors[usize::from(index)])
                .collect();
            parts.push(Part {
                x: reference.x.into(),
                y: reference.y.into(),
                width: width as u32,
                height: height as u32,
                pixels,
                is_forced: reference.is_forced,
            });
        }
        let picture = Picture {
            start: composition.start,
            end: composition.end,
            width: composition.width.into(),
            height: composition.height.into(),
            parts,
        };
        (picture, result)
    }
}

impl Object {
    /// Gives the palette index of each pixel, and whether the data was right.
    fn unpack(&self) -> (Vec<u8>, bool) {
        let mut pixels = vec![0; self.width * self.height];
        let mut data = Bytes(&self.data);
        let mut is_complete = true;
        for row in pixels.chunks_exact_mut(self.width.max(1)) {
            let mut x = 0;
            loop {
                let Ok((color, length)) = run(&mut data) else {
                    return (pixels, false);
                };
                if length == 0 {
                    break;
                }
                let end = (x + length).min(row.len());
                is_complete &= x + length <= row.len();
                row[x..end].fill(color);
                x = end;
            }
        }
        (pixels, is_complete)
    }
}

/// Reads a color and how often it comes. At the end of a row it does not come.
fn run(data: &mut Bytes) -> Result<(u8, usize)> {
    let first = data.u8()?;
    if first != 0 {
        return Ok((first, 1));
    }
    let flags = data.u8()?;
    let mut length = usize::from(flags & 0x3f);
    if flags & 0x40 != 0 {
        length = length << 8 | usize::from(data.u8()?);
    }
    let color = match flags & 0x80 {
        0 => 0,
        _ => data.u8()?,
    };
    Ok((color, length))
}

/// Turns a palette into premultiplied RGBA. Small videos have the colors of
/// standard television, and others those of HDTV.
fn colors(palette: &Palette, height: u16) -> Palette {
    let (kr, kb) = match height {
        0..=576 => (0.299, 0.114),
        _ => (0.2126, 0.0722),
    };
    let kg = 1.0 - kr - kb;
    palette.map(|[y, cb, cr, alpha]| {
        let y = (f64::from(y) - 16.0) / 219.0;
        let cb = (f64::from(cb) - 128.0) / 112.0 * (1.0 - kb);
        let cr = (f64::from(cr) - 128.0) / 112.0 * (1.0 - kr);
        let byte = |value: f64| (value * 255.0).round().clamp(0.0, 255.0) as u8;
        let g = y - (cb * kb + cr * kr) / kg;
        premultiply([byte(y + cr), byte(g), byte(y + cb), alpha])
    })
}

/// Reads a `.sup` file. Each packet is what changes at one moment.
///
/// A file that is damaged or cut short gives the packets that could be read.
pub fn read_sup(data: &[u8]) -> Result<Track> {
    if Format::detect(data) != Some(Format::Pgs) {
        return Err(Error::UnknownFormat);
    }
    let mut packets: Vec<Packet> = Vec::new();
    let mut is_open = false;
    let mut data = Bytes(data);
    let mut segment = || {
        let magic = data.array()?;
        let time = data.u32()?;
        data.u32()?;
        let mut rest = data;
        let kind = rest.u8()?;
        let length = rest.u16()?;
        let segment = data.take(usize::from(length) + 3)?;
        match &magic {
            b"PG" => Ok((time, kind, segment)),
            _ => Err(Error::Damaged("the header of a segment")),
        }
    };
    // Times have 32 bits, which is enough for 13 hours.
    while let Ok((time, kind, segment)) = segment() {
        if !is_open || kind == COMPOSITION {
            packets.push(Packet {
                start: i64::from(time) * 100_000 / 9,
                ..Packet::default()
            });
        }
        if let Some(packet) = packets.last_mut() {
            packet.data.extend(segment);
        }
        is_open = kind != END;
    }
    Ok(Track {
        format: Format::Pgs,
        config: Vec::new(),
        language: None,
        name: None,
        packets,
    })
}
