use crate::{Cue, Encoding, Error, Format, Result, encoding, srt, webvtt};

/// A file with text subtitles.
#[derive(Clone, Debug, PartialEq)]
pub struct TextFile {
    /// What kind of file it is.
    pub format: Format,
    /// The subtitles, in the order of their start.
    pub cues: Vec<Cue>,
    /// What could not be read.
    pub warnings: Vec<Warning>,
}

/// Something in a file that could not be read. It was skipped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Warning {
    /// The line in the file, where 1 is the first.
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
    /// The times of a cue make no sense.
    BadTime,
    /// The line does not belong to anything.
    UnknownLine,
}

impl TextFile {
    /// Reads a file. `encoding` is its character set if it is not Unicode,
    /// which is recognized.
    ///
    /// Fails only if the format is unknown or not a text format.
    pub fn parse(data: &[u8], encoding: Option<Encoding>) -> Result<TextFile> {
        let format = Format::detect(data).ok_or(Error::UnknownFormat)?;
        let (text, is_certain) = encoding::decode(data, encoding);
        let mut warnings = Vec::new();
        if !is_certain {
            warnings.push(Warning {
                line: 1,
                kind: WarningKind::Encoding,
            });
        }
        let mut cues = match format {
            Format::Srt => srt::parse(&text, &mut warnings),
            Format::WebVtt => webvtt::parse(&text, &mut warnings),
            _ => return Err(Error::Unsupported("this is not a text format")),
        };
        cues.sort_by_key(|cue| cue.start);
        Ok(TextFile {
            format,
            cues,
            warnings,
        })
    }
}

/// A piece of a subtitle track.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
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
