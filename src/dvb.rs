//! Subtitles of European digital television.
//!
//! Specified in ETSI EN 300 743.

use std::collections::{HashMap, VecDeque};

use crate::bytes::Bytes;
use crate::picture::{Matrix, premultiply};
use crate::{Error, Item, Part, Picture, Result, inflate, png};

const PAGE: u8 = 0x10;
const REGION: u8 = 0x11;
const COLORS: u8 = 0x12;
const OBJECT: u8 = 0x13;
const DISPLAY: u8 = 0x14;
const END: u8 = 0x80;

/// Pixels of all regions that are kept. A receiver has much less memory.
const MAX_PIXELS: usize = 1 << 24;

/// How many pixels a packet can change or show.
const MAX_WORK: usize = 1 << 24;

const TOO_MUCH: Error = Error::Damaged("a packet has too many objects");

#[derive(Debug)]
pub(crate) struct Decoder {
    /// Only what belongs to these pages counts. A stream can have several
    /// languages.
    pages: Option<[u16; 2]>,
    /// Left, top, width and height of the screen.
    display: [u32; 4],
    /// Nothing can be shown before a page that does not need earlier ones.
    has_start: bool,
    page: Page,
    regions: HashMap<u8, Region>,
    colors: HashMap<u8, Box<Colors>>,
}

/// What is on the screen.
#[derive(Debug, Default)]
struct Page {
    /// Seconds until it disappears if nothing else comes.
    time_out: u8,
    /// The regions, and where they are.
    regions: Vec<(u8, u16, u16)>,
}

/// A rectangle that objects are drawn into. It keeps its contents until they are
/// changed.
#[derive(Debug, Default)]
struct Region {
    width: usize,
    height: usize,
    depth: Depth,
    colors: u8,
    /// An entry of the palette for each pixel.
    pixels: Vec<u8>,
    objects: Vec<Reference>,
}

/// Where an object is within a region.
#[derive(Clone, Copy, Debug)]
struct Reference {
    object: u16,
    x: usize,
    y: usize,
}

/// How many colors there are: 4, 16 or 256.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Depth {
    Two,
    #[default]
    Four,
    Eight,
}

impl Depth {
    /// The largest number of a color.
    fn mask(self) -> u8 {
        match self {
            Depth::Two => 3,
            Depth::Four => 15,
            Depth::Eight => 255,
        }
    }
}

/// Palettes for each depth, in premultiplied RGBA.
#[derive(Clone, Debug)]
struct Colors {
    two: [[u8; 4]; 4],
    four: [[u8; 4]; 16],
    eight: [[u8; 4]; 256],
}

/// A piece of the data.
struct Segment<'a> {
    kind: u8,
    page: u16,
    contents: Bytes<'a>,
}

/// Goes through the segments of a packet.
fn segments(data: &[u8]) -> impl Iterator<Item = Result<Segment<'_>>> {
    // What transport streams have in front. Other files leave it out.
    let mut data = Bytes(data.strip_prefix(&[0x20, 0]).unwrap_or(data));
    std::iter::from_fn(move || {
        // Anything else marks the end.
        if data.0.first() != Some(&0x0f) {
            return None;
        }
        let mut read = || {
            data.u8()?;
            let (kind, page, length) = (data.u8()?, data.u16()?, data.u16()?);
            let contents = Bytes(data.take(length.into())?);
            Ok(Segment {
                kind,
                page,
                contents,
            })
        };
        let segment = read();
        if segment.is_err() {
            data = Bytes(&[]);
        }
        Some(segment)
    })
}

/// The state of a page says whether earlier ones matter.
fn is_start(state: u8) -> bool {
    matches!(state >> 2 & 3, 1 | 2)
}

pub(crate) fn is_key(packet: &[u8]) -> bool {
    segments(packet).flatten().any(|segment| {
        segment.kind == PAGE && segment.contents.0.get(1).is_some_and(|&s| is_start(s))
    })
}

impl Decoder {
    /// `config` has the numbers of the two pages.
    pub fn new(config: &[u8]) -> Decoder {
        let mut config = Bytes(config);
        Decoder {
            pages: config.u16().and_then(|a| Ok([a, config.u16()?])).ok(),
            display: [0, 0, 720, 576],
            has_start: false,
            page: Page::default(),
            regions: HashMap::new(),
            colors: HashMap::new(),
        }
    }

    /// Forgets everything but the configuration.
    pub fn reset(&mut self) {
        *self = Decoder {
            pages: self.pages,
            ..Decoder::new(&[])
        };
    }

    pub fn decode(
        &mut self,
        data: &[u8],
        start: i64,
        end: Option<i64>,
        items: &mut VecDeque<Item>,
    ) -> Result<()> {
        // There are files in which an unknown duration is written as 0.
        let end = end.filter(|&end| end > start);
        let mut result = Ok(());
        let mut work = MAX_WORK;
        // Some streams leave out the segment for the end.
        let mut is_open = false;
        for segment in segments(data) {
            let read = segment.and_then(|segment| {
                let Segment {
                    kind,
                    page,
                    mut contents,
                } = segment;
                if self.pages.is_some_and(|pages| !pages.contains(&page)) {
                    return Ok(());
                }
                match kind {
                    PAGE => {
                        is_open = true;
                        self.page(&mut contents)
                    }
                    REGION => self.region(&mut contents, &mut work),
                    COLORS => self.colors(&mut contents),
                    OBJECT => self.object(&mut contents, &mut work),
                    DISPLAY => self.display(&mut contents),
                    END => {
                        is_open = false;
                        self.show(start, end, &mut work, items)
                    }
                    // Depth for 3D screens, and colors for HDR.
                    _ => Ok(()),
                }
            });
            result = result.and(read);
        }
        if is_open {
            result = result.and(self.show(start, end, &mut work, items));
        }
        result
    }

    fn display(&mut self, data: &mut Bytes) -> Result<()> {
        let has_window = data.u8()? & 8 != 0;
        let (width, height) = (data.u16()?, data.u16()?);
        let (mut left, mut top) = (0, 0);
        if has_window {
            left = data.u16()?;
            data.u16()?;
            top = data.u16()?;
        }
        self.display = [
            left.into(),
            top.into(),
            u32::from(width) + 1,
            u32::from(height) + 1,
        ];
        Ok(())
    }

    fn page(&mut self, data: &mut Bytes) -> Result<()> {
        let (time_out, state) = (data.u8()?, data.u8()?);
        // A page of the kind 1 repeats what is there, for those who join now.
        if state >> 2 & 3 == 2 || is_start(state) && !self.has_start {
            self.has_start = true;
            self.regions.clear();
            self.colors.clear();
        }
        self.page = Page {
            time_out,
            regions: Vec::new(),
        };
        while !data.is_empty() {
            let id = data.u8()?;
            data.u8()?;
            self.page.regions.push((id, data.u16()?, data.u16()?));
        }
        Ok(())
    }

    fn region(&mut self, data: &mut Bytes, work: &mut usize) -> Result<()> {
        // That is normal after a seek.
        if !self.has_start {
            return Ok(());
        }
        let id = data.u8()?;
        let is_filled = data.u8()? & 8 != 0;
        let (width, height) = (data.u16()?.into(), data.u16()?.into());
        let depth = match data.u8()? >> 2 & 7 {
            1 => Depth::Two,
            2 => Depth::Four,
            3 => Depth::Eight,
            _ => return Err(Error::Damaged("the number of colors")),
        };
        let colors = data.u8()?;
        let [eight, others] = data.array()?;
        let background = match depth {
            Depth::Two => others >> 2 & 3,
            Depth::Four => others >> 4,
            Depth::Eight => eight,
        };
        let others = self.regions.iter().filter(|(other, _)| **other != id);
        let used: usize = others.map(|(_, region)| region.pixels.len()).sum();
        let size = width * height;
        if used + size > MAX_PIXELS {
            return Err(Error::Damaged("a region is too large"));
        }
        let region = self.regions.entry(id).or_default();
        region.colors = colors;
        region.objects.clear();
        let is_same = (region.width, region.height, region.depth) == (width, height, depth);
        if is_filled || !is_same {
            *work = work.checked_sub(size).ok_or(TOO_MUCH)?;
            (region.width, region.height, region.depth) = (width, height, depth);
            region.pixels.clear();
            region.pixels.resize(size, background);
        }
        while !data.is_empty() {
            let object = data.u16()?;
            let (x, y) = (data.u16()?, data.u16()?);
            // Characters have colors here.
            if matches!(x >> 14, 1 | 2) {
                data.u16()?;
            }
            region.objects.push(Reference {
                object,
                x: usize::from(x & 0xfff),
                y: usize::from(y & 0xfff),
            });
        }
        Ok(())
    }

    fn colors(&mut self, data: &mut Bytes) -> Result<()> {
        let id = data.u8()?;
        data.u8()?;
        let colors = self.colors.entry(id);
        let colors = colors.or_insert_with(|| Box::new(Colors::standard()));
        while !data.is_empty() {
            let (index, flags) = (usize::from(data.u8()?), data.u8()?);
            let [y, cr, cb, transparency] = match flags & 1 {
                0 => {
                    let value = data.u16()?;
                    let bits = |shift: u32, mask: u16| ((value >> shift & mask) << 4) as u8;
                    let y = (value >> 8) as u8 & 0xfc;
                    [y, bits(6, 15), bits(2, 15), (value << 6) as u8]
                }
                _ => data.array()?,
            };
            let color = match y {
                0 => [0; 4],
                _ => premultiply(Matrix::Television.rgba([y, cb, cr, 255 - transparency])),
            };
            if let (true, Some(entry)) = (flags & 0x80 != 0, colors.two.get_mut(index)) {
                *entry = color;
            }
            if let (true, Some(entry)) = (flags & 0x40 != 0, colors.four.get_mut(index)) {
                *entry = color;
            }
            if flags & 0x20 != 0 {
                colors.eight[index] = color;
            }
        }
        Ok(())
    }

    /// Draws an object into all regions that have it.
    fn object(&mut self, data: &mut Bytes, work: &mut usize) -> Result<()> {
        if !self.has_start {
            return Ok(());
        }
        let id = data.u16()?;
        let flags = data.u8()?;
        let has_holes = flags & 2 != 0;
        let bitmap;
        let [top, bottom] = match flags >> 2 & 3 {
            0 => {
                let (top, bottom) = (data.u16()?, data.u16()?);
                let top = data.take(top.into())?;
                match bottom {
                    // Both are the same.
                    0 => [top, top],
                    _ => [top, data.take(bottom.into())?],
                }
            }
            1 => return Err(Error::Unsupported("characters in DVB subtitles")),
            2 => {
                bitmap = Bitmap::read(data, work)?;
                for (region, reference) in self.places(id, work)? {
                    let Some(region) = self.regions.get_mut(&region) else {
                        continue;
                    };
                    let mask = region.depth.mask();
                    let mut target = Target::new(region, reference, has_holes);
                    for row in bitmap.pixels.chunks_exact(bitmap.width.max(1)) {
                        *work = work.checked_sub(row.len()).ok_or(TOO_MUCH)?;
                        for &pixel in row {
                            target.put(pixel, pixel & mask, 1);
                        }
                        target.next_row(1);
                    }
                }
                return Ok(());
            }
            _ => return Err(Error::Damaged("the kind of an object")),
        };
        let mut result = Ok(());
        for (region, reference) in self.places(id, work)? {
            let Some(region) = self.regions.get_mut(&region) else {
                continue;
            };
            let mut maps = Maps::default();
            for (field, data) in [top, bottom].into_iter().enumerate() {
                *work = work.checked_sub(data.len()).ok_or(TOO_MUCH)?;
                let mut target = Target::new(region, reference, has_holes);
                target.next_row(field);
                result = result.and(target.draw(data, &mut maps, work));
            }
        }
        result
    }

    /// The regions that have an object, and where.
    fn places(&self, id: u16, work: &mut usize) -> Result<Vec<(u8, Reference)>> {
        let count: usize = self.regions.values().map(|r| r.objects.len() + 1).sum();
        *work = work.checked_sub(count).ok_or(TOO_MUCH)?;
        let all = self.regions.iter().flat_map(|(&region, contents)| {
            let objects = contents.objects.iter();
            objects.map(move |&reference| (region, reference))
        });
        Ok(all.filter(|(_, r)| r.object == id).collect())
    }

    /// Gives what is on the screen now, even if something is missing.
    fn show(
        &mut self,
        start: i64,
        end: Option<i64>,
        work: &mut usize,
        items: &mut VecDeque<Item>,
    ) -> Result<()> {
        if !self.has_start {
            return Ok(());
        }
        let mut result = Ok(());
        let [left, top, width, height] = self.display;
        let mut parts = Vec::new();
        let standard = Colors::standard();
        for &(id, x, y) in &self.page.regions {
            let Some(region) = self.regions.get(&id) else {
                result = Err(Error::Damaged("a region is missing"));
                continue;
            };
            if region.pixels.is_empty() {
                continue;
            }
            *work = work.checked_sub(region.pixels.len()).ok_or(TOO_MUCH)?;
            let colors = self.colors.get(&region.colors);
            let colors = colors.map_or(&standard, |colors| colors);
            let colors = match region.depth {
                Depth::Two => &colors.two[..],
                Depth::Four => &colors.four,
                Depth::Eight => &colors.eight,
            };
            let pixels = region.pixels.iter();
            parts.push(Part {
                x: left + u32::from(x),
                y: top + u32::from(y),
                width: region.width as u32,
                height: region.height as u32,
                pixels: pixels
                    .flat_map(|&index| colors[usize::from(index)])
                    .collect(),
                is_forced: false,
            });
        }
        let limit = match self.page.time_out {
            0 => None,
            seconds => Some(start.saturating_add(i64::from(seconds) * 1_000_000_000)),
        };
        items.push_back(Item::Picture(Picture {
            start,
            end: end.into_iter().chain(limit).min(),
            width,
            height,
            parts,
        }));
        result
    }
}

impl Colors {
    /// The colors that count until others are sent.
    fn standard() -> Colors {
        let bit = |index: usize, bit: usize, value: u8| if index & bit != 0 { value } else { 0 };
        let rgb = |index: usize, value: u8| [1, 2, 4].map(|b| bit(index, b, value));
        let with_alpha = |[r, g, b]: [u8; 3], alpha| premultiply([r, g, b, alpha]);
        let four = |index: usize| match index {
            0 => [0; 4],
            1..8 => with_alpha(rgb(index, 255), 255),
            _ => with_alpha(rgb(index, 127), 255),
        };
        let eight = |index: usize| {
            let mix = |base: u8, low: u8, high: u8| {
                let (low, high) = (rgb(index, low), rgb(index >> 4, high));
                [0, 1, 2].map(|i| base + low[i] + high[i])
            };
            match (index, index & 0x88) {
                (0, _) => [0; 4],
                (1..8, _) => with_alpha(rgb(index, 255), 63),
                (_, 0) => with_alpha(mix(0, 85, 170), 255),
                (_, 0x08) => with_alpha(mix(0, 85, 170), 127),
                (_, 0x80) => with_alpha(mix(127, 43, 85), 255),
                _ => with_alpha(mix(0, 43, 85), 255),
            }
        };
        Colors {
            two: [[0; 4], [255; 4], [0, 0, 0, 255], [127, 127, 127, 255]],
            four: std::array::from_fn(four),
            eight: std::array::from_fn(eight),
        }
    }
}

/// An object that is compressed in the way of PNG files.
struct Bitmap {
    width: usize,
    pixels: Vec<u8>,
}

impl Bitmap {
    fn read(data: &mut Bytes, work: &mut usize) -> Result<Bitmap> {
        let (width, height) = (usize::from(data.u16()?), usize::from(data.u16()?));
        let length = data.u16()?;
        let size = (width + 1) * height;
        *work = work.checked_sub(size).ok_or(TOO_MUCH)?;
        let rows = inflate::zlib(data.take(length.into())?, size)?;
        let mut before = vec![0; width];
        let mut pixels = Vec::with_capacity(width * height);
        for row in rows.chunks_exact(width + 1) {
            let mut line = row[1..].to_vec();
            png::unfilter(row[0], &mut line, &before, 1)?;
            pixels.extend(&line);
            before = line;
        }
        Ok(Bitmap { width, pixels })
    }
}

/// Where the pixels of an object go.
struct Target<'a> {
    region: &'a mut Region,
    left: usize,
    x: usize,
    y: usize,
    /// Color 1 leaves what is below.
    has_holes: bool,
}

impl<'a> Target<'a> {
    fn new(region: &'a mut Region, reference: Reference, has_holes: bool) -> Target<'a> {
        Target {
            region,
            left: reference.x,
            x: reference.x,
            y: reference.y,
            has_holes,
        }
    }

    fn next_row(&mut self, count: usize) {
        self.x = self.left;
        self.y += count;
    }

    /// Draws some pixels of the same color. What is outside of the region is left
    /// out. `original` is the color before it was changed for the region.
    fn put(&mut self, original: u8, color: u8, count: usize) {
        let width = self.region.width;
        let (start, end) = (self.x.min(width), (self.x + count).min(width));
        self.x = end;
        if self.y < self.region.height && !(self.has_holes && original == 1) {
            let row = self.y * width;
            self.region.pixels[row + start..row + end].fill(color);
        }
    }

    /// Draws every second row.
    fn draw(&mut self, data: &[u8], maps: &mut Maps, work: &mut usize) -> Result<()> {
        let mut data = Bytes(data);
        while !data.is_empty() {
            let depth = match data.u8()? {
                0x10 => Depth::Two,
                0x11 => Depth::Four,
                0x12 => Depth::Eight,
                0x20 => {
                    let [a, b] = data.array()?;
                    maps.two_to_four = [a >> 4, a & 15, b >> 4, b & 15];
                    continue;
                }
                0x21 => {
                    maps.two_to_eight = data.array()?;
                    continue;
                }
                0x22 => {
                    maps.four_to_eight = data.array()?;
                    continue;
                }
                0xf0 => {
                    self.next_row(2);
                    continue;
                }
                _ => return Err(Error::Damaged("the pixels of an object")),
            };
            let mut bits = Bits { data, used: 0 };
            loop {
                let (color, count) = bits.run(depth)?;
                if count == 0 {
                    break;
                }
                *work = work.checked_sub(count).ok_or(TOO_MUCH)?;
                self.put(color, maps.convert(color, depth, self.region.depth), count);
            }
            data = bits.data;
        }
        Ok(())
    }
}

/// How to turn colors into those of a region with more of them.
struct Maps {
    two_to_four: [u8; 4],
    two_to_eight: [u8; 4],
    four_to_eight: [u8; 16],
}

impl Default for Maps {
    fn default() -> Maps {
        Maps {
            two_to_four: [0, 7, 8, 15],
            two_to_eight: [0, 0x77, 0x88, 0xff],
            four_to_eight: std::array::from_fn(|i| i as u8 * 0x11),
        }
    }
}

impl Maps {
    fn convert(&self, color: u8, from: Depth, to: Depth) -> u8 {
        let index = usize::from(color);
        // The first of the four bits stays, and one stands for the others.
        let reduce = |color: u8| color >> 3 << 1 | u8::from(color & 7 != 0);
        match (from, to) {
            (Depth::Two, Depth::Four) => self.two_to_four[index],
            (Depth::Two, Depth::Eight) => self.two_to_eight[index],
            (Depth::Four, Depth::Eight) => self.four_to_eight[index],
            (Depth::Four, Depth::Two) => reduce(color),
            (Depth::Eight, Depth::Two) => reduce(color >> 4),
            (Depth::Eight, Depth::Four) => color >> 4,
            _ => color,
        }
    }
}

/// Reads single bits.
struct Bits<'a> {
    data: Bytes<'a>,
    /// Bits of the first byte that were read.
    used: u32,
}

impl Bits<'_> {
    fn take(&mut self, count: u32) -> Result<u8> {
        let mut value = 0;
        for _ in 0..count {
            let byte = self.data.0.first();
            let byte = byte.ok_or(Error::Damaged("the data ends too early"))?;
            value = value << 1 | byte >> (7 - self.used) & 1;
            self.used += 1;
            if self.used == 8 {
                self.data.take(1)?;
                self.used = 0;
            }
        }
        Ok(value)
    }

    /// Reads a color and how often it comes. At the end it does not come, and
    /// the rest of the byte is skipped.
    fn run(&mut self, depth: Depth) -> Result<(u8, usize)> {
        let size = match depth {
            Depth::Two => 2,
            Depth::Four => 4,
            Depth::Eight => 8,
        };
        let color = self.take(size)?;
        if color != 0 {
            return Ok((color, 1));
        }
        // How many bits the number of pixels has, what is added to it, and
        // whether a color follows.
        let (bits, more, has_color) = match depth {
            Depth::Two => match self.take(1)? {
                1 => (3, 3, true),
                _ => match self.take(1)? {
                    1 => (0, 1, false),
                    _ => match self.take(2)? {
                        0 => (0, 0, false),
                        1 => (0, 2, false),
                        2 => (4, 12, true),
                        _ => (8, 29, true),
                    },
                },
            },
            Depth::Four => match self.take(1)? {
                0 => match self.take(3)? {
                    0 => (0, 0, false),
                    count => (0, usize::from(count) + 2, false),
                },
                _ => match self.take(1)? {
                    0 => (2, 4, true),
                    _ => match self.take(2)? {
                        0 => (0, 1, false),
                        1 => (0, 2, false),
                        2 => (4, 9, true),
                        _ => (8, 25, true),
                    },
                },
            },
            Depth::Eight => {
                let has_color = self.take(1)? == 1;
                (7, 0, has_color)
            }
        };
        let count = usize::from(self.take(bits)?) + more;
        let color = if has_color { self.take(size)? } else { 0 };
        if count == 0 && self.used > 0 {
            self.data.take(1)?;
            self.used = 0;
        }
        Ok((color, count))
    }
}
