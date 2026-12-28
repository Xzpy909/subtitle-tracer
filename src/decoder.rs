use std::collections::VecDeque;

use crate::{Cue, Error, Format, Picture, Result, encoding, pgs, srt, tx3g, vobsub, webvtt};

/// What a [`Decoder`] gives.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    /// Text. Several can be visible at the same time.
    Text(Cue),
    /// A picture, which replaces the one before.
    Picture(Picture),
}

/// Reads the packets of a subtitle track.
///
/// ```
/// use subtitle_tracer::{Decoder, Format, Item};
///
/// let mut decoder = Decoder::new(Format::Srt, b"")?;
/// decoder.push(b"Hello", None, 1_000_000_000, Some(500_000_000))?;
/// let Some(Item::Text(cue)) = decoder.next_item() else { panic!() };
/// assert_eq!(cue.end, Some(1_500_000_000));
/// # Ok::<(), subtitle_tracer::Error>(())
/// ```
#[derive(Debug)]
pub struct Decoder {
    kind: Kind,
    items: VecDeque<Item>,
}

#[derive(Debug)]
enum Kind {
    Srt,
    WebVtt(webvtt::Header),
    WebVttWebm(webvtt::Header),
    WebVttMp4(webvtt::Header),
    Tx3g(tx3g::Decoder),
    Pgs(pgs::Decoder),
    VobSub(vobsub::Decoder),
}

impl Decoder {
    /// Creates a decoder. `config` is empty if there is none, and otherwise:
    ///
    /// | | |
    /// |---|---|
    /// | WebVTT, VobSub | `CodecPrivate` of the Matroska track |
    /// | WebVTT in MP4 | Contents of the `vttC` box |
    /// | tx3g | Sample description without the box header and the 8 bytes that all descriptions start with |
    ///
    /// A damaged configuration is used as far as possible.
    pub fn new(format: Format, config: &[u8]) -> Result<Decoder> {
        let kind = match format {
            Format::Srt => Kind::Srt,
            Format::WebVtt => Kind::WebVtt(webvtt::Header::parse(config)),
            Format::WebVttWebm => Kind::WebVttWebm(webvtt::Header::default()),
            Format::WebVttMp4 => Kind::WebVttMp4(webvtt::Header::parse(config)),
            Format::Tx3g => Kind::Tx3g(tx3g::Decoder::new(config)),
            Format::Pgs => Kind::Pgs(pgs::Decoder::default()),
            Format::VobSub => Kind::VobSub(vobsub::Decoder::new(config)),
            _ => return Err(Error::Unsupported("this format only exists as files")),
        };
        Ok(Decoder {
            kind,
            items: VecDeque::new(),
        })
    }

    /// Tells the size of the track in an MP4 file, or else that of the video.
    /// Only tx3g needs it, for the size and place of its text.
    pub fn set_size(&mut self, width: u32, height: u32) {
        if let Kind::Tx3g(decoder) = &mut self.kind {
            decoder.set_size(width, height);
        }
    }

    /// Reads a packet. Times are in nanoseconds. `addition` is the block
    /// addition with the ID 1 of a Matroska file, which WebVTT uses.
    ///
    /// After an error, go on with the next packet.
    pub fn push(
        &mut self,
        data: &[u8],
        addition: Option<&[u8]>,
        start: i64,
        duration: Option<i64>,
    ) -> Result<()> {
        let end = duration.map(|duration| start.saturating_add(duration.max(0)));
        let mut cues = Vec::new();
        let result = match &mut self.kind {
            Kind::Srt => {
                cues.push(srt::cue(&encoding::decode_packet(data)));
                Ok(())
            }
            Kind::WebVtt(header) => {
                cues.push(header.matroska_cue(data, addition.unwrap_or_default(), start));
                Ok(())
            }
            Kind::WebVttWebm(header) => {
                cues.push(header.webm_cue(data, start));
                Ok(())
            }
            Kind::WebVttMp4(header) => header.mp4_cues(data, &mut cues),
            Kind::Tx3g(decoder) => decoder.decode(data, &mut cues),
            Kind::Pgs(decoder) => decoder.decode(data, start, end, &mut self.items),
            Kind::VobSub(decoder) => decoder.decode(data, start, end, &mut self.items),
        };
        for cue in cues.into_iter().filter(|cue| !cue.is_empty()) {
            self.items.push_back(Item::Text(Cue { start, end, ..cue }));
        }
        result
    }

    /// Takes the next result, until there is none left.
    pub fn next_item(&mut self) -> Option<Item> {
        self.items.pop_front()
    }

    /// Forgets everything that came from earlier packets, for a seek.
    pub fn reset(&mut self) {
        self.items.clear();
        if let Kind::Pgs(decoder) = &mut self.kind {
            *decoder = pgs::Decoder::default();
        }
    }
}
