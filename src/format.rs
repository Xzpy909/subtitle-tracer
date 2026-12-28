use crate::{encoding, files, srt, xml};

/// A subtitle format.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Format {
    /// SubRip, the most common kind of text files.
    Srt,
    /// WebVTT, as a file or in a Matroska or WebM file.
    WebVtt,
    /// WebVTT in the old way of WebM files, which FFmpeg still writes.
    WebVttWebm,
    /// WebVTT in the way of MP4 files (`wvtt`).
    WebVttMp4,
    /// The timed text of MP4 and MOV files.
    Tx3g,
    /// MicroDVD (`.sub`).
    MicroDvd,
    /// SubViewer (`.sub`), both versions.
    SubViewer,
    /// MPL2.
    Mpl2,
    /// TMPlayer.
    TmPlayer,
    /// VPlayer.
    VPlayer,
    /// SAMI (`.smi`).
    Sami,
    /// RealText (`.rt`).
    RealText,
    /// JACOsub (`.jss`).
    JacoSub,
    /// Phoenix Japanimation Society (`.pjs`).
    Pjs,
    /// MPSub (`.sub`), the own format of MPlayer.
    MpSub,
    /// AQTitle (`.aqt`).
    AqTitle,
    /// The `.stl` files of Spruce and DVD Studio Pro.
    SpruceStl,
    /// Lyrics (`.lrc`).
    Lrc,
    /// TTML, also called DFXP, with its profiles IMSC, EBU-TT and SMPTE-TT, as a
    /// file or in the way of MP4 files (`stpp`).
    Ttml,
    /// TTML in MP4 files for Smooth Streaming (`dfxp`), whose times count from
    /// the start of each packet.
    TtmlSmooth,
    /// The pictures of a TTML file, from
    /// [`read_ttml_pictures`](crate::read_ttml_pictures).
    TtmlPictures,
    /// The subtitles of digital cinema, by Texas Instruments ("Interop") and by
    /// SMPTE.
    DcSubtitle,
    /// Universal Subtitle Format, as a file or in a Matroska file.
    Usf,
    /// Presentation graphics of Blu-ray discs, also in `.sup` files.
    Pgs,
    /// Subtitles of DVDs, also in pairs of `.idx` and `.sub` files.
    VobSub,
    /// Subtitles of European digital television.
    DvbSub,
    /// The subtitles of DivX files (`DXSB`, `DXSA`).
    Xsub,
    /// Subtitles of Super Video CDs, also called OGT.
    Svcd,
    /// Subtitles of China Video Discs.
    Cvd,
}

impl Format {
    /// Recognizes the format of a file from its contents. The start of the file
    /// is enough.
    ///
    /// The name of a file is not reliable, because several formats share the
    /// extension `.sub`.
    pub fn detect(data: &[u8]) -> Option<Format> {
        if data.starts_with(b"PG") && matches!(data.get(10), Some(0x14..=0x17 | 0x80)) {
            return Some(Format::Pgs);
        }
        if data.starts_with(&[0, 0, 1, 0xba]) {
            return Some(Format::VobSub);
        }
        let start = &data[..data.len().min(1 << 16)];
        let (text, _) = encoding::decode(start, None);
        if text.starts_with("WEBVTT") {
            return Some(Format::WebVtt);
        }
        let is_index =
            |line: &str| line.starts_with("# VobSub index file") || line.starts_with("timestamp:");
        if text.lines().any(is_index) {
            return Some(Format::VobSub);
        }
        match xml::root_name(&text) {
            Some("tt") => return Some(Format::Ttml),
            Some("DCSubtitle" | "SubtitleReel") => return Some(Format::DcSubtitle),
            Some("USFSubtitles") => return Some(Format::Usf),
            _ => {}
        }
        if srt::is_srt(&text) {
            return Some(Format::Srt);
        }
        files::detect(&text)
    }

    /// The format of a Matroska track with this codec ID.
    pub fn from_matroska(codec_id: &str) -> Option<Format> {
        Some(match codec_id {
            "S_TEXT/UTF8" | "S_TEXT/ASCII" => Format::Srt,
            "S_TEXT/WEBVTT" => Format::WebVtt,
            "D_WEBVTT/SUBTITLES" | "D_WEBVTT/CAPTIONS" | "D_WEBVTT/DESCRIPTIONS" => {
                Format::WebVttWebm
            }
            "S_TEXT/USF" => Format::Usf,
            "S_HDMV/PGS" => Format::Pgs,
            "S_VOBSUB" => Format::VobSub,
            "S_DVBSUB" => Format::DvbSub,
            _ => return None,
        })
    }

    /// The format of an MP4 track with this type of sample description.
    pub fn from_mp4(kind: [u8; 4]) -> Option<Format> {
        Some(match &kind {
            b"tx3g" => Format::Tx3g,
            b"wvtt" => Format::WebVttMp4,
            b"stpp" => Format::Ttml,
            b"dfxp" => Format::TtmlSmooth,
            _ => return None,
        })
    }

    /// Whether everything on the screen can be known from this packet on. After
    /// a seek, start with such a packet at or before the new position.
    ///
    /// Text packets stand for themselves, but one that starts earlier may still
    /// be visible.
    pub fn is_key(self, packet: &[u8]) -> bool {
        match self {
            Format::Pgs => crate::pgs::is_key(packet),
            Format::DvbSub => crate::dvb::is_key(packet),
            _ => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects() {
        let detect = |text: &str| Format::detect(text.as_bytes());
        assert_eq!(detect("WEBVTT\n\n"), Some(Format::WebVtt));
        assert_eq!(detect("\u{feff}WEBVTT - x"), Some(Format::WebVtt));
        let srt = "\n1\n00:00:01,000 --> 00:00:02,000\nMoonforge\n";
        assert_eq!(detect(srt), Some(Format::Srt));
        assert_eq!(detect("# VobSub index file, v7\n"), Some(Format::VobSub));
        assert_eq!(detect("Moonforge"), None);
        assert_eq!(detect(""), None);
        assert_eq!(Format::detect(b"PG\0\0\0\0\0\0\0\0\x16"), Some(Format::Pgs));
    }
}
