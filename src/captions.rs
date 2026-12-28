//! The captions of American television. Data comes in pairs of bytes, of which
//! each picture of the video has a few.

mod cea608;
mod cea708;
mod files;
mod video;

use std::collections::BTreeMap;

use crate::bytes::Bytes;
use crate::cue::Cue;
use crate::grid::{self, Pen};
use crate::{Error, Result};

pub(crate) use files::{mcc, scc};
pub(crate) use video::{Codec, Video};

/// One of the captions that a video or a track can have at the same time, for
/// example for another language.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum Channel {
    /// CEA-608, from 1 to 4. They are called CC1 to CC4. Usually, 1 has the
    /// language of the video, and 3 another one.
    Cea608(u8),
    /// A service of CEA-708, from 1 to 63. Usually, 1 has the language of the
    /// video.
    Cea708(u8),
    /// A page of Teletext, from 100 to 899. Usually, each language has its own.
    Teletext(u16),
    /// The Japanese and Brazilian captions, from 1 to 8 for each language.
    Arib(u8),
    /// Announcements in the way of [`Channel::Arib`], which are shown over the
    /// video at any time.
    AribNotice(u8),
}

/// All that a channel shows from some time on. It replaces what the same channel
/// showed before.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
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

const PEN: Pen = Pen {
    size: ROW,
    ..grid::PEN
};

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
