use std::collections::VecDeque;

use crate::captions::{Captions, Codec, Screen, Video};
use crate::picture::Size;
use crate::{
    Cue, Error, Format, Picture, Result, arib, dvb, encoding, pgs, png, srt, teletext, textst,
    ttml, tx3g, usf, vcd, vobsub, webvtt, xsub,
};

/// What a [`Decoder`] gives.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Item {
    /// Text. Several can be visible at the same time.
    Text(Cue),
    /// A picture, which replaces the one before.
    Picture(Picture),
    /// Captions, which replace those before of the same channel.
    Screen(Screen),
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
    /// The format is one of the two for text.
    Ttml(Format, ttml::Video),
    TtmlPictures,
    Usf(usf::Styles),
    Pgs(pgs::Decoder),
    TextSt(textst::Decoder),
    VobSub(vobsub::Decoder),
    DvbSub(dvb::Decoder),
    Xsub(xsub::Decoder),
    Svcd(vcd::Svcd),
    Cvd(vcd::Cvd),
    Teletext(Box<teletext::Decoder>),
    Arib(Box<arib::Decoder>),
    /// A track that has only captions.
    Captions(Box<Captions>),
    VideoCaptions(Video, Box<Captions>),
}

impl Decoder {
    /// Creates a decoder. `config` is empty if there is none, and otherwise:
    ///
    /// | | |
    /// |---|---|
    /// | WebVTT, VobSub, USF, DVB, TextST | `CodecPrivate` of the Matroska track |
    /// | WebVTT in MP4 | Contents of the `vttC` box |
    /// | tx3g | Sample description without the box header and the 8 bytes that all descriptions start with |
    /// | Captions in a video | `CodecPrivate` of the Matroska track, or contents of the `avcC` or `hvcC` box. Without it, the video is taken for one that has start codes |
    /// | Teletext | Contents of the `teletext_descriptor` of the program, which tells the languages |
    /// | XSUB | The four letters of the format in the AVI file, `DXSB` or `DXSA` |
    ///
    /// A damaged configuration is used as far as possible.
    pub fn new(format: Format, config: &[u8]) -> Result<Decoder> {
        let video = |codec| Kind::VideoCaptions(Video::new(codec, config), Box::default());
        let kind = match format {
            Format::Srt => Kind::Srt,
            Format::WebVtt => Kind::WebVtt(webvtt::Header::parse(config)),
            Format::WebVttWebm => Kind::WebVttWebm(webvtt::Header::default()),
            Format::WebVttMp4 => Kind::WebVttMp4(webvtt::Header::parse(config)),
            Format::Tx3g => Kind::Tx3g(tx3g::Decoder::new(config)),
            Format::Ttml | Format::TtmlSmooth => Kind::Ttml(format, ttml::Video::default()),
            Format::TtmlPictures => Kind::TtmlPictures,
            Format::Usf => Kind::Usf(usf::Styles::parse(&encoding::decode_packet(config))),
            Format::Pgs => Kind::Pgs(pgs::Decoder::default()),
            Format::TextSt => Kind::TextSt(textst::Decoder::new(config)),
            Format::VobSub => Kind::VobSub(vobsub::Decoder::new(config)),
            Format::DvbSub => Kind::DvbSub(dvb::Decoder::new(config)),
            Format::Xsub => Kind::Xsub(xsub::Decoder::new(config)),
            Format::Svcd => Kind::Svcd(vcd::Svcd::default()),
            Format::Cvd => Kind::Cvd(vcd::Cvd::default()),
            Format::Teletext => Kind::Teletext(Box::new(teletext::Decoder::new(config))),
            Format::Arib => Kind::Arib(Box::default()),
            Format::Cea608Mp4 | Format::Cea708Mp4 => Kind::Captions(Box::default()),
            Format::H264Captions => video(Codec::H264),
            Format::HevcCaptions => video(Codec::Hevc),
            Format::Mpeg2Captions => video(Codec::Mpeg2),
            _ => return Err(Error::Unsupported("this format only exists as files")),
        };
        Ok(Decoder {
            kind,
            items: VecDeque::new(),
        })
    }

    /// Tells the size of the track in an MP4 file, or else that of the video.
    /// Only tx3g, TTML, XSUB, SVCD, CVD, TextST and captions need it. Without it,
    /// TextST is taken for that of a video with 1920 × 1080 pixels, pictures
    /// of XSUB, SVCD and CVD are taken for ones of a DVD, 720 × 576, and captions
    /// for those of a wide video.
    pub fn set_size(&mut self, width: u32, height: u32) {
        match &mut self.kind {
            Kind::Tx3g(decoder) => decoder.set_size(width, height),
            Kind::TextSt(decoder) => decoder.set_size(width, height),
            Kind::Ttml(_, video) => video.size = Some((width, height)),
            Kind::Xsub(decoder) => decoder.size = Size(width, height),
            Kind::Svcd(decoder) => decoder.size = Size(width, height),
            Kind::Cvd(decoder) => decoder.size = Size(width, height),
            Kind::Captions(captions) | Kind::VideoCaptions(_, captions) => {
                captions.set_size(width, height);
            }
            _ => {}
        }
    }

    /// Reads a packet. Times are in nanoseconds. `addition` is the block
    /// addition with the ID 1 of a Matroska file, which WebVTT uses.
    ///
    /// In SVCD and CVD, a picture can be spread over several packets, which all
    /// get the time of the first one.
    ///
    /// For captions in a video, give all packets of the video, in the order of the
    /// file. Pictures are not always stored in the order in which they are shown,
    /// so results can be up to 16 packets late, but much less if each packet comes
    /// with its duration.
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
        let mut screens = Vec::new();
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
            Kind::Ttml(format, video) => {
                // Pictures can follow the document.
                let at = data.windows(8).position(|part| part == png::SIGNATURE);
                let (text, attached) = data.split_at(at.unwrap_or(data.len()));
                let text = encoding::decode_packet(text);
                // The times are in the document.
                let cues = ttml::packet_cues(&text, *format, *video, start, end);
                self.items.extend(cues.into_iter().map(Item::Text));
                let pictures = ttml::decode_pictures(&text, attached, *format, *video, start, end);
                pictures.map(|pictures| {
                    self.items.extend(pictures.into_iter().map(Item::Picture));
                })
            }
            Kind::TtmlPictures => ttml::decode_picture(data, start, end)
                .map(|picture| self.items.push_back(Item::Picture(picture))),
            Kind::Usf(styles) => {
                cues.extend(styles.packet_cues(&encoding::decode_packet(data)));
                Ok(())
            }
            Kind::Pgs(decoder) => decoder.decode(data, start, end, &mut self.items),
            Kind::TextSt(decoder) => {
                let mut cues = Vec::new();
                let result = decoder.decode(data, start, end, &mut cues);
                self.items.extend(cues.into_iter().map(Item::Text));
                result
            }
            Kind::VobSub(decoder) => decoder.decode(data, start, end, &mut self.items),
            Kind::DvbSub(decoder) => decoder.decode(data, start, end, &mut self.items),
            Kind::Xsub(decoder) => decoder.decode(data, start, end, &mut self.items),
            Kind::Svcd(decoder) => decoder.decode(data, start, end, &mut self.items),
            Kind::Cvd(decoder) => decoder.decode(data, start, end, &mut self.items),
            Kind::Teletext(decoder) => decoder.read(data, start, &mut screens),
            Kind::Arib(decoder) => decoder.read(data, start, &mut screens),
            Kind::Captions(captions) => captions.read_mp4(data, start, duration, &mut screens),
            Kind::VideoCaptions(video, captions) => {
                video.read(data, start, end, captions, &mut screens);
                Ok(())
            }
        };
        self.items.extend(screens.into_iter().map(Item::Screen));
        for cue in cues.into_iter().filter(|cue| !cue.is_empty()) {
            self.items.push_back(Item::Text(Cue { start, end, ..cue }));
        }
        result
    }

    /// Tells that the track has ended, which gives the last captions of a video and
    /// the last page of Teletext.
    pub fn finish(&mut self) {
        let mut screens = Vec::new();
        match &mut self.kind {
            Kind::VideoCaptions(video, captions) => video.finish(captions, &mut screens),
            Kind::Teletext(decoder) => decoder.finish(&mut screens),
            _ => {}
        }
        self.items.extend(screens.into_iter().map(Item::Screen));
    }

    /// Takes the next result, until there is none left.
    pub fn next_item(&mut self) -> Option<Item> {
        self.items.pop_front()
    }

    /// Forgets everything that came from earlier packets, for a seek.
    pub fn reset(&mut self) {
        self.items.clear();
        match &mut self.kind {
            Kind::Pgs(decoder) => *decoder = pgs::Decoder::default(),
            Kind::DvbSub(decoder) => decoder.reset(),
            Kind::Svcd(decoder) => decoder.reset(),
            Kind::Cvd(decoder) => decoder.reset(),
            Kind::Teletext(decoder) => decoder.reset(),
            Kind::Arib(decoder) => decoder.reset(),
            Kind::Captions(captions) => captions.reset(),
            Kind::VideoCaptions(video, captions) => {
                video.reset();
                captions.reset();
            }
            _ => {}
        }
    }
}
