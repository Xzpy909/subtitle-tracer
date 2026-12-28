//! Reading subtitle formats.
//!
//! Text comes out as [`Cue`]s, which [`AssWriter`] turns into events for
//! ass-tracer or any other ASS renderer. Formats that consist of pictures come
//! out as [`Picture`]s, ready to be laid over the video. Captions of
//! television and Teletext are text, but come as [`Screen`]s, because the end of a
//! text is not known when it starts.
//!
//! - [`TextFile::parse`] reads a whole file of text subtitles.
//! - [`Decoder`] reads the packets of a subtitle track in a video.
//! - [`read_sup`] and [`read_vobsub`] take files with pictures apart into
//!   packets for the decoder.
//!
//! All times are in nanoseconds.
//!
//! ```
//! use subtitle_tracer::{AssWriter, Options, TextFile};
//!
//! let data = b"1\n00:00:01,000 --> 00:00:02,500\n<i>Hello</i>\n";
//! let file = TextFile::parse(data, &Options::default())?;
//! let cue = &file.cues[0];
//! assert_eq!((cue.start, cue.end), (1_000_000_000, Some(2_500_000_000)));
//! assert_eq!(cue.plain_text(), "Hello");
//!
//! let writer = AssWriter::new(1920, 1080);
//! assert_eq!(writer.packet(cue, 0), r"0,0,Default,,0,0,0,,{\i1}Hello");
//! # Ok::<(), subtitle_tracer::Error>(())
//! ```

mod arib;
mod ass;
mod bytes;
mod captions;
mod color;
mod cue;
mod dcsubtitle;
mod decoder;
mod dvb;
mod ebu_stl;
mod encoding;
mod error;
mod file;
mod files;
mod format;
mod grid;
mod inflate;
mod markup;
mod pgs;
mod picture;
mod png;
mod scan;
mod srt;
mod teletext;
mod textst;
mod ttml;
mod tx3g;
mod usf;
mod vcd;
mod vobsub;
mod webvtt;
mod xml;
mod xsub;

pub use ass::AssWriter;
pub use captions::{Channel, Screen};
pub use color::Color;
pub use cue::{Align, Cue, Edge, Look, Place, Span, Writing};
pub use decoder::{Decoder, Item};
pub use encoding::Encoding;
pub use error::{Error, Result};
pub use file::{Options, Packet, TextFile, Track, Warning, WarningKind};
pub use format::Format;
pub use pgs::read_sup;
pub use picture::{Part, Picture};
pub use ttml::read_ttml_pictures;
pub use vobsub::read_vobsub;
