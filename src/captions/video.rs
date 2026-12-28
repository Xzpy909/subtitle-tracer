//! Captions inside of the packets of a video.

use super::{Captions, FRAME, Screen};

/// The kinds of video that captions are found in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Codec {
    H264,
    Hevc,
    Mpeg2,
}

/// No picture is shown later than this many others that come after it.
const REORDER: usize = 16;

/// Finds captions, and puts them in the order in which pictures are shown.
#[derive(Debug)]
pub(crate) struct Video {
    codec: Codec,
    /// How many bytes the size of a unit has. 0 if units begin with a code
    /// instead.
    length_size: usize,
    /// The pictures that have not been shown yet, in their order: when they
    /// appear and disappear.
    pictures: Vec<(i64, Option<i64>)>,
    /// The end of the last one that has been shown.
    end: Option<i64>,
    /// Captions with their time, in the same order.
    captions: Vec<(i64, Vec<u8>)>,
}

impl Video {
    /// `config` is what Matroska and MP4 files have.
    pub fn new(codec: Codec, config: &[u8]) -> Video {
        let at = match codec {
            Codec::H264 => 4,
            Codec::Hevc => 21,
            Codec::Mpeg2 => usize::MAX,
        };
        let has_codes = config.starts_with(&[0, 0, 0, 1]) || config.starts_with(&[0, 0, 1]);
        let size = config.get(at).filter(|_| !has_codes);
        Video {
            codec,
            length_size: size.map_or(0, |byte| usize::from(byte & 3) + 1),
            pictures: Vec::new(),
            end: None,
            captions: Vec::new(),
        }
    }

    pub fn reset(&mut self) {
        self.pictures.clear();
        self.captions.clear();
        self.end = None;
    }

    /// Reads the packet of a picture. Packets come in the order in which they
    /// are decoded.
    pub fn read(
        &mut self,
        data: &[u8],
        start: i64,
        end: Option<i64>,
        captions: &mut Captions,
        screens: &mut Vec<Screen>,
    ) {
        let at = self.pictures.partition_point(|other| other.0 <= start);
        self.pictures.insert(at, (start, end));
        self.find(data, start);
        while let Some(&(start, end)) = self.pictures.first() {
            // Nothing can come before the picture that follows on the last one.
            let is_next = self.end.is_some_and(|last| {
                let length = end.map_or(0, |end| end.saturating_sub(start));
                start <= last.saturating_add(length / 2)
            });
            if !is_next && self.pictures.len() <= REORDER {
                break;
            }
            self.pictures.remove(0);
            self.end = end;
            self.release(start, captions, screens);
        }
    }

    /// Reads all that is left at the end of the video.
    pub fn finish(&mut self, captions: &mut Captions, screens: &mut Vec<Screen>) {
        self.pictures.clear();
        self.release(i64::MAX, captions, screens);
    }

    fn release(&mut self, until: i64, captions: &mut Captions, screens: &mut Vec<Screen>) {
        let count = self.captions.partition_point(|group| group.0 <= until);
        for (time, groups) in self.captions.drain(..count) {
            captions.read(&groups, time, screens);
        }
        if until < i64::MAX {
            captions.read(&[], until, screens);
        }
    }

    fn add(&mut self, time: i64, groups: Vec<u8>) {
        let at = self.captions.partition_point(|other| other.0 <= time);
        self.captions.insert(at, (time, groups));
    }

    fn find(&mut self, data: &[u8], time: i64) {
        if self.length_size == 0 {
            // The first part is what comes before the first unit.
            for unit in units(data).skip(1) {
                self.read_unit(unit, time);
            }
            return;
        }
        let mut rest = data;
        while let Some((size, after)) = rest.split_at_checked(self.length_size) {
            let size = size
                .iter()
                .fold(0, |size, &byte| size << 8 | usize::from(byte));
            let (unit, after) = after.split_at(size.min(after.len()));
            self.read_unit(unit, time);
            rest = after;
        }
    }

    fn read_unit(&mut self, unit: &[u8], time: i64) {
        let messages = match (self.codec, unit) {
            (Codec::H264, [header, rest @ ..]) if header & 31 == 6 => rest,
            (Codec::Hevc, [header, _, rest @ ..]) if matches!(header >> 1 & 63, 39 | 40) => rest,
            (Codec::Mpeg2, [0xb2, rest @ ..]) => {
                match rest {
                    [b'G', b'A', b'9', b'4', 3, rest @ ..] => self.add(time, groups(rest)),
                    [b'C', b'C', 1, _, flags, rest @ ..] => self.read_dvd(*flags, rest, time),
                    _ => {}
                }
                return;
            }
            _ => return,
        };
        let messages = unescape(messages);
        let mut rest = messages.as_slice();
        while rest.len() > 2 {
            let kind = number(&mut rest);
            let size = number(&mut rest).min(rest.len());
            let (message, after) = rest.split_at(size);
            rest = after;
            match message {
                _ if kind != 4 => {}
                [0xb5, 0, 0x31, b'G', b'A', b'9', b'4', 3, data @ ..]
                // The way of DirecTV, with a size in between.
                | [0xb5, 0, 0x2f, 3, _, data @ ..] => self.add(time, groups(data)),
                _ => {}
            }
        }
    }

    /// On DVDs, the first picture of a group has the captions of all. The count
    /// that is written there is often wrong.
    fn read_dvd(&mut self, flags: u8, data: &[u8], time: i64) {
        let is_group = |group: &&[u8; 3]| group[0] & 0xfe == 0xfe;
        let fields = if flags & 0x80 != 0 { [4, 5] } else { [5, 4] };
        let pictures = data.as_chunks::<3>().0.iter().take_while(is_group);
        let pictures: Vec<u8> = pictures
            .zip(fields.into_iter().cycle())
            .flat_map(|(group, field)| [field, group[1], group[2]])
            .collect();
        for (i, groups) in pictures.chunks(6).enumerate() {
            self.add(time.saturating_add(FRAME * i as i64), groups.to_vec());
        }
    }
}

/// The groups of three bytes after the head of their list.
fn groups(data: &[u8]) -> Vec<u8> {
    match data {
        [flags, _, groups @ ..] if flags & 0x40 != 0 => {
            let size = usize::from(flags & 31) * 3;
            groups[..size.min(groups.len())].to_vec()
        }
        _ => Vec::new(),
    }
}

/// Splits data at the codes in front of units.
fn units(data: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut rest = Some(data);
    std::iter::from_fn(move || {
        let data = rest?;
        let end = data.windows(3).position(|part| part == [0, 0, 1]);
        rest = end.map(|end| &data[end + 3..]);
        Some(&data[..end.unwrap_or(data.len())])
    })
}

/// Removes the bytes that keep data from looking like the code before a unit.
fn unescape(data: &[u8]) -> Vec<u8> {
    let mut result = Vec::with_capacity(data.len());
    let mut zeros = 0;
    for &byte in data {
        if byte == 3 && zeros >= 2 {
            zeros = 0;
            continue;
        }
        zeros = if byte == 0 { zeros + 1 } else { 0 };
        result.push(byte);
    }
    result
}

/// A number that is the sum of its bytes. The first one below 255 is the last.
fn number(data: &mut &[u8]) -> usize {
    let mut number = 0;
    while let [byte, rest @ ..] = *data {
        *data = rest;
        number += usize::from(*byte);
        if *byte < 255 {
            break;
        }
    }
    number
}
