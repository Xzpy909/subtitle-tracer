//! WebVTT, from files, Matroska and MP4.
//!
//! Written from the W3C specification "WebVTT: The Web Video Text Tracks
//! Format".

mod css;
pub(crate) mod entities;
mod settings;
pub(crate) mod text;

use crate::bytes::Bytes;
use crate::cue::{Cue, trim};
use crate::encoding;
use crate::file::{Warning, WarningKind, lines};
use crate::scan::whole_seconds;
use crate::{Error, Result};
use css::Rule;
use settings::{Region, Settings};

/// What a file or track says before its first cue.
#[derive(Debug, Default)]
pub(crate) struct Header {
    rules: Vec<Rule>,
    regions: Vec<Region>,
}

/// More would only slow down the cues.
const MAX_RULES: usize = 1000;

/// Lines with nothing in between, and the number of the first.
type Block<'a> = (usize, Vec<&'a str>);

fn blocks(text: &str) -> Vec<Block<'_>> {
    let mut blocks: Vec<Block> = Vec::new();
    let mut is_open = false;
    for (i, line) in lines(text).enumerate() {
        // Times start a new cue even without an empty line.
        let is_timing = line.contains("-->");
        let has_timing = |block: &Block| block.1.iter().any(|line| line.contains("-->"));
        if line.is_empty() {
            is_open = false;
        } else if is_open
            && let Some(block) = blocks.last_mut()
            && !(is_timing && has_timing(block))
        {
            block.1.push(line);
        } else {
            blocks.push((i, vec![line]));
            is_open = true;
        }
    }
    blocks
}

pub(crate) fn parse(text: &str, warnings: &mut Vec<Warning>) -> Vec<Cue> {
    let text = text.replace('\0', "\u{fffd}");
    let mut header = Header::default();
    let mut cues = Vec::new();
    for (first, block) in blocks(&text) {
        let Some(at) = block.iter().position(|line| line.contains("-->")) else {
            let is_known = first == 0 || header.read_block(&block);
            if !is_known && !block[0].starts_with("NOTE") {
                warnings.push(Warning {
                    line: first + 1,
                    kind: WarningKind::UnknownLine,
                });
            }
            continue;
        };
        let Some((start, end, settings)) = timing(block[at]).filter(|time| time.1 > time.0) else {
            warnings.push(Warning {
                line: first + at + 1,
                kind: WarningKind::BadTime,
            });
            continue;
        };
        // Only a single line can be the identifier. The first block starts with the
        // line that says WEBVTT.
        let id = if first > 0 && at == 1 { block[0] } else { "" };
        let mut cue = header.cue(&block[at + 1..].join("\n"), settings, id, start);
        cue.end = Some(end);
        if !cue.is_empty() {
            cues.push(cue);
        }
    }
    cues
}

impl Header {
    /// Reads the configuration of a track, which is the start of a file.
    pub fn parse(data: &[u8]) -> Header {
        let mut header = Header::default();
        for (_, block) in blocks(&encoding::decode_packet(data)) {
            header.read_block(&block);
        }
        header
    }

    /// Reads styles or a region. Returns whether the block is one of these.
    fn read_block(&mut self, block: &[&str]) -> bool {
        match block[0].trim_end() {
            "STYLE" => {
                css::parse(&block[1..].join("\n"), &mut self.rules);
                self.rules.truncate(MAX_RULES);
                // Later rules win if they are equally specific.
                self.rules.sort_by_key(|rule| rule.weight);
            }
            "REGION" => {
                let region = Region::parse(&block[1..]);
                self.regions.retain(|other| other.id != region.id);
                if self.regions.len() < MAX_RULES {
                    self.regions.push(region);
                }
            }
            _ => return false,
        }
        true
    }

    fn cue(&self, text: &str, settings: &str, id: &str, start: i64) -> Cue {
        let mut spans = text::parse(text, &self.rules, id);
        trim(&mut spans);
        let is_right_to_left = text::is_right_to_left(&spans);
        let place = Settings::parse(settings).place(&self.regions, is_right_to_left);
        Cue {
            start,
            place,
            id: Some(id.to_owned()).filter(|id| !id.is_empty()),
            text: spans,
            ..Cue::default()
        }
    }

    /// Reads a Matroska block. Its addition has the settings in the first line
    /// and the identifier in the second.
    pub fn matroska_cue(&self, data: &[u8], addition: &[u8], start: i64) -> Cue {
        let addition = encoding::decode_packet(addition);
        let mut lines = lines(&addition);
        let settings = lines.next().unwrap_or_default();
        let id = lines.next().unwrap_or_default();
        let text = lines_joined(&encoding::decode_packet(data));
        self.cue(&text, settings, id, start)
    }

    /// Reads a block of a WebM file, which starts with a line for the identifier
    /// and one for the settings.
    pub fn webm_cue(&self, data: &[u8], start: i64) -> Cue {
        let text = lines_joined(&encoding::decode_packet(data));
        let mut parts = text.splitn(3, '\n');
        let mut next = || parts.next().unwrap_or_default();
        let (id, settings, text) = (next(), next(), next());
        self.cue(text, settings, id, start)
    }

    /// Reads a sample of an MP4 file (ISO/IEC 14496-30), which is a list of
    /// boxes.
    pub fn mp4_cues(&self, data: &[u8], cues: &mut Vec<Cue>) -> Result<()> {
        let mut data = Bytes(data);
        while let Some((kind, mut contents)) = data.mp4_box() {
            // `vtte` stands for no cues, and `vtta` holds comments.
            if &kind != b"vttc" {
                continue;
            }
            let (mut text, mut settings, mut id) = <(String, String, String)>::default();
            while let Some((kind, contents)) = contents.mp4_box() {
                let value = || encoding::decode_packet(contents.0);
                match &kind {
                    b"payl" => text = value(),
                    b"sttg" => settings = value(),
                    b"iden" => id = value(),
                    _ => {}
                }
            }
            cues.push(self.cue(&lines_joined(&text), &settings, id.trim(), 0));
        }
        match data.is_empty() {
            true => Ok(()),
            false => Err(Error::Damaged("a box in a WebVTT sample")),
        }
    }
}

fn lines_joined(text: &str) -> String {
    lines(text).collect::<Vec<_>>().join("\n")
}

/// Reads the times of a cue. What follows are its settings.
fn timing(line: &str) -> Option<(i64, i64, &str)> {
    let (start, rest) = line.split_once("-->")?;
    let rest = rest.trim_ascii_start();
    // The settings can follow without a space.
    let is_time = |c: char| c.is_ascii_digit() || matches!(c, ':' | '.');
    let end = rest.find(|c| !is_time(c)).unwrap_or(rest.len());
    let (end, settings) = rest.split_at(end);
    Some((time(start.trim_ascii())?, time(end)?, settings))
}

/// Reads `hours:minutes:seconds.thousandths`, where the hours can be missing.
fn time(text: &str) -> Option<i64> {
    let (whole, fraction) = text.split_once('.')?;
    let number = |text: &str, digits: std::ops::RangeInclusive<usize>| {
        let is_number = digits.contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit());
        is_number.then(|| text.parse::<i64>().ok()).flatten()
    };
    let mut parts = whole.rsplit(':');
    let seconds = number(parts.next()?, 2..=2)?;
    let minutes = number(parts.next()?, 2..=2)?;
    let hours = parts.next().map_or(Some(0), |hours| number(hours, 1..=6))?;
    if parts.next().is_some() || seconds > 59 || minutes > 59 {
        return None;
    }
    let seconds = whole_seconds(hours * 3600 + minutes * 60 + seconds)?;
    Some(seconds + number(fraction, 3..=3)? * 1_000_000)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Align, Color, Edge};

    #[test]
    fn times() {
        assert_eq!(time("00:01.500"), Some(1_500_000_000));
        assert_eq!(time("100:00:01.500"), Some(360_001_500_000_000));
        for text in ["1.500", "00:01,500", "00:01.5", "00:61.000", "0:01.000", ""] {
            assert_eq!(time(text), None, "{text}");
        }
    }

    #[test]
    fn whole_file() {
        let text = "WEBVTT - Moonforge\nKind: captions\n\nNOTE\nnothing\n\n\
                    STYLE\n::cue(.loud) { color: red }\n\n\
                    REGION\nid:r\nwidth:50%\nregionanchor:0%,100%\nviewportanchor:10%,90%\n\n\
                    first\n00:01.000 --> 00:02.000 align:left line:0\n<c.loud>One</c>\n\
                    00:02.000 --> 00:03.000 region:r\nTwo\n\n\
                    00:05.000 --> 00:04.000\nThree\n\nleftover\n";
        let mut warnings = Vec::new();
        let cues = parse(text, &mut warnings);
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[0].id.as_deref(), Some("first"));
        assert_eq!(cues[0].text[0].look.color, Some(Color::rgb(255, 0, 0)));
        assert_eq!(cues[0].place.align, Align::Left);
        assert_eq!(
            (cues[0].place.edge, cues[0].place.y),
            (Edge::Top, Some(0.0))
        );
        assert_eq!(cues[1].place.area, Some((0.1, 0.6)));
        assert_eq!(cues[1].place.y, Some(0.9));
        let lines: Vec<_> = warnings.iter().map(|w| (w.line, w.kind)).collect();
        let expected = [(22, WarningKind::BadTime), (25, WarningKind::UnknownLine)];
        assert_eq!(lines, expected);
    }

    #[test]
    fn unusual_files() {
        let text = "WEBVTT\nKind: captions\n00:01.000 --> 00:02.000align:end\nOne\0\n\n\
                    stray\nlines\n\u{c}00:02.000\u{c}-->\u{c}00:03.000\u{c}line:0\nTwo\n\n\
                    00:03.000 -->\u{b}00:04.000\nThree\n";
        let mut warnings = Vec::new();
        let cues = parse(text, &mut warnings);
        assert_eq!(cues.len(), 2);
        assert_eq!((&cues[0].id, &cues[1].id), (&None, &None));
        assert_eq!(cues[0].plain_text(), "One\u{fffd}");
        assert_eq!(cues[0].place.align, Align::Right);
        assert_eq!(cues[1].place.edge, Edge::Top);
        assert_eq!(warnings.len(), 1);
    }

    #[test]
    fn regions_without_a_name() {
        let text = "WEBVTT\n\nREGION\nwidth:10%\n\nREGION\nid:r\nid: x\nwidth:50%\nlines:70000\n\n\
                    00:01.000 --> 00:02.000\nOne\n\n\
                    00:02.000 --> 00:03.000 region:r region:\nTwo\n";
        let cues = parse(text, &mut Vec::new());
        assert_eq!(cues[0].place, crate::Place::default());
        assert_eq!(cues[1].place.area, Some((0.0, 0.5)));
    }

    #[test]
    fn matroska_blocks() {
        let header = Header::parse(b"WEBVTT\n\nSTYLE\n::cue(#one) { color: red }\n");
        let cue = header.matroska_cue(b"a\r\nb", b"line:0\none\n\nNOTE x", 5);
        assert_eq!((cue.plain_text().as_str(), cue.start), ("a\nb", 5));
        assert_eq!(cue.place.edge, Edge::Top);
        assert_eq!(cue.id.as_deref(), Some("one"));
        assert_eq!(cue.text[0].look.color, Some(Color::rgb(255, 0, 0)));
        let same = header.webm_cue(b"one\nline:0\na\nb", 5);
        assert_eq!(same, cue);
        assert_eq!(header.matroska_cue(b"a", b"", 0).id, None);
    }

    #[test]
    fn mp4_sample() {
        let mut inner = b"\0\0\0\x0asttgx:".to_vec();
        inner.extend(b"\0\0\0\x0fpayl<b>a</b>"[..].iter().take(15));
        let mut sample = ((inner.len() + 8) as u32).to_be_bytes().to_vec();
        sample.extend(b"vttc");
        sample.extend(inner);
        sample.extend(b"\0\0\0\x08vtte");
        let mut cues = Vec::new();
        Header::default().mp4_cues(&sample, &mut cues).unwrap();
        assert_eq!(cues.len(), 1);
        assert_eq!(cues[0].plain_text(), "a");
        assert!(cues[0].text[0].look.bold);
        assert!(Header::default().mp4_cues(b"\0\0\0", &mut cues).is_err());
    }
}
