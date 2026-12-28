use crate::captions::{self, Channel};
use crate::files::{self, Input};
use crate::{
    Cue, Encoding, Error, Format, Result, dcsubtitle, ebu_stl, encoding, srt, textst, ttml, usf,
    webvtt, xml,
};

/// What a file with text does not tell about itself.
///
/// Later versions can have more fields, so start from the default:
///
/// ```
/// use subtitle_tracer::Options;
///
/// let mut options = Options::default();
/// options.frame_rate = Some(25.0);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct Options {
    /// The character set if it is not Unicode, which is recognized. Without it,
    /// such a file is taken for a Western European one.
    pub encoding: Option<Encoding>,
    /// Pictures per second of the video. Some formats count in pictures. Without
    /// it, 23.976 is used unless the file has it.
    pub frame_rate: Option<f64>,
    /// Which captions to read from an SCC or MCC file. Without it, the first ones
    /// in [`TextFile::channels`] are read. Others often have the same text.
    pub channel: Option<Channel>,
}

/// A file with text subtitles.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct TextFile {
    /// What kind of file it is.
    pub format: Format,
    /// The subtitles, in the order of their start.
    pub cues: Vec<Cue>,
    /// The channels that have text, in an SCC or MCC file.
    pub channels: Vec<Channel>,
    /// What could not be read.
    pub warnings: Vec<Warning>,
}

/// Something in a file that could not be read. It was skipped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Warning {
    /// The line in the file, where 1 is the first. In EBU STL and TextST, it is the
    /// number of a block of text.
    pub line: usize,
    /// What is wrong there.
    pub kind: WarningKind,
}

/// What can be wrong in a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum WarningKind {
    /// The character set is a guess, or there are broken characters. An
    /// [`Encoding`] can help.
    Encoding,
    /// The file counts in pictures, and how many there are in a second is a
    /// guess. [`Options::frame_rate`] can help.
    FrameRate,
    /// The times of a cue make no sense.
    BadTime,
    /// There are pictures, which are not in the result. The ones inside of a TTML
    /// file can be read with [`read_ttml_pictures`](crate::read_ttml_pictures).
    Picture,
    /// The file has too much at the same time, and the rest of it was left out.
    TooComplex,
    /// The line does not belong to anything.
    UnknownLine,
}

impl TextFile {
    /// Reads a file.
    ///
    /// Fails only if the format is unknown or not a text format.
    pub fn parse(data: &[u8], options: &Options) -> Result<TextFile> {
        let format = Format::detect(data).ok_or(Error::UnknownFormat)?;
        let mut warnings = Vec::new();
        if let Format::EbuStl | Format::TextSt = format {
            let mut cues = match format {
                Format::EbuStl => ebu_stl::parse(data, options, &mut warnings),
                _ => textst::parse(data, options, &mut warnings),
            };
            cues.sort_by_key(|cue| cue.start);
            return Ok(TextFile {
                format,
                cues,
                channels: Vec::new(),
                warnings,
            });
        }
        // XML files can say which character set they have.
        let named = || Encoding::from_name(&xml::encoding(data)?);
        let encoding = options.encoding.or_else(named);
        let (text, is_certain) = encoding::decode(data, encoding);
        if !is_certain {
            warnings.push(Warning {
                line: 1,
                kind: WarningKind::Encoding,
            });
        }
        let mut channels = Vec::new();
        let mut cues = match format {
            Format::Srt => srt::parse(&text, &mut warnings),
            Format::WebVtt => webvtt::parse(&text, &mut warnings),
            Format::Ttml => ttml::parse(&text, options.into(), &mut warnings),
            Format::DcSubtitle => dcsubtitle::parse(&text, &mut warnings),
            Format::Usf => usf::parse(&text, &mut warnings),
            Format::Scc | Format::Mcc => {
                let read = if format == Format::Scc {
                    captions::scc
                } else {
                    captions::mcc
                };
                let all = read(&text, &mut warnings);
                channels = all.keys().copied().collect();
                let wanted = options.channel.or(channels.first().copied());
                let cues = all.into_iter().find(|entry| Some(entry.0) == wanted);
                cues.map(|entry| entry.1).unwrap_or_default()
            }
            _ => {
                let mut input = Input {
                    text: &text,
                    options,
                    warnings,
                };
                let cues = files::parse(format, &mut input);
                warnings = input.warnings;
                cues.ok_or(Error::Unsupported("this is not a text format"))?
            }
        };
        cues.sort_by_key(|cue| cue.start);
        Ok(TextFile {
            format,
            cues,
            channels,
            warnings,
        })
    }
}

/// A piece of a subtitle track.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Packet {
    /// When it takes effect, in nanoseconds.
    pub start: i64,
    /// How long it lasts, in nanoseconds, if that is known.
    pub duration: Option<i64>,
    /// Its contents.
    pub data: Vec<u8>,
}

/// A subtitle track from a file that has nothing else. It works like one from a
/// video.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Track {
    /// What the packets contain.
    pub format: Format,
    /// The configuration for [`Decoder::new`](crate::Decoder::new).
    pub config: Vec<u8>,
    /// The language, usually as two letters.
    pub language: Option<String>,
    /// The name of the track.
    pub name: Option<String>,
    /// The packets in the order of the file.
    pub packets: Vec<Packet>,
}

/// Goes through the lines of a text. All three kinds of line ends count.
pub(crate) fn lines(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = Some(text);
    std::iter::from_fn(move || {
        let text = rest?;
        let Some(end) = text.find(['\r', '\n']) else {
            rest = None;
            return Some(text);
        };
        let after = &text[end..];
        let length = if after.starts_with("\r\n") { 2 } else { 1 };
        rest = Some(&after[length..]);
        Some(&text[..end])
    })
}
