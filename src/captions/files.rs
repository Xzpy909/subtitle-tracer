//! Files that have nothing but captions.

use std::collections::BTreeMap;

use super::{Captions, Channel, Screen, distribution_packet};
use crate::cue::Cue;
use crate::file::{Warning, WarningKind, lines};
use crate::files::reading_time;
use crate::scan::{SECOND, Scan};

/// Text that is written letter by letter within this time appears at once.
/// Otherwise, there would be a cue for every two letters.
const STEP: i64 = SECOND / 2;

/// The text that all cues together can have.
const MAX_TEXT: usize = 1 << 25;

/// Turns what can be seen at some time into what can be seen for how long.
#[derive(Default)]
struct Cues {
    done: BTreeMap<Channel, Vec<Cue>>,
    /// What can be seen now.
    shown: BTreeMap<Channel, Vec<Cue>>,
    size: usize,
}

/// Whether one is the other with more text at the end.
fn is_longer(old: &Cue, new: &Cue) -> bool {
    let Some((last, before)) = old.text.split_last() else {
        return true;
    };
    let next = new.text.get(before.len());
    new.text.starts_with(before)
        && next.is_some_and(|next| next.look == last.look && next.text.starts_with(&last.text))
}

impl Cues {
    fn add(&mut self, screen: Screen) {
        let shown = self.shown.entry(screen.channel).or_default();
        let mut before = std::mem::take(shown);
        for cue in screen.cues {
            let goes_on = |old: &Cue| {
                let is_new = screen.start.saturating_sub(old.start) < STEP;
                old.place == cue.place && (old.text == cue.text || is_new && is_longer(old, &cue))
            };
            match before.iter().position(goes_on) {
                Some(at) => {
                    let start = before.swap_remove(at).start;
                    shown.push(Cue { start, ..cue });
                }
                None => shown.push(cue),
            }
        }
        let done = self.done.entry(screen.channel).or_default();
        for mut cue in before {
            if cue.start < screen.start {
                self.size += cue.text.iter().map(|span| span.text.len()).sum::<usize>();
                cue.end = Some(screen.start);
                done.push(cue);
            }
        }
    }

    fn finish(mut self) -> BTreeMap<Channel, Vec<Cue>> {
        for (channel, cues) in self.shown {
            let done = self.done.entry(channel).or_default();
            for mut cue in cues {
                cue.end = Some(cue.start.saturating_add(reading_time(&cue)));
                done.push(cue);
            }
        }
        self.done.retain(|_, cues| !cues.is_empty());
        self.done
    }
}

/// How a file counts pictures.
#[derive(Clone, Copy)]
struct Rate {
    /// Pictures in a second of the file.
    count: i64,
    /// Whether a second of the file is a bit longer than a real one.
    is_slow: bool,
    /// Whether some numbers are left out to make up for that.
    skips: bool,
}

impl Rate {
    /// The number of a picture, from the start of `hours:minutes:seconds:picture`.
    fn picture(self, scan: &mut Scan) -> Option<i64> {
        let seconds = scan.clock()? / SECOND;
        let is_skipping = scan.one_of(":;")? == ';';
        let picture = scan.number()?;
        let mut number = seconds * self.count + picture;
        if self.skips || is_skipping && self.is_slow {
            let minutes = seconds / 60;
            // All minutes but each tenth begin later.
            number -= (minutes - minutes / 10) * (self.count / 15);
        }
        Some(number)
    }

    fn time(self, picture: i64) -> i64 {
        let (length, count) = if self.is_slow { (1001, 1000) } else { (1, 1) };
        let time = i128::from(picture) * i128::from(SECOND) * length;
        (time / i128::from(self.count * count)) as i64
    }
}

/// Reads the digits of bytes.
fn byte(digits: &str) -> Option<u8> {
    let is_hex = digits.len() == 2 && digits.bytes().all(|digit| digit.is_ascii_hexdigit());
    u8::from_str_radix(digits, 16).ok().filter(|_| is_hex)
}

/// Goes through the lines of a file after the first. `read` gives nothing for a
/// line that makes no sense.
fn read_lines(
    text: &str,
    warnings: &mut Vec<Warning>,
    mut read: impl FnMut(&str, &mut Vec<Screen>) -> Option<()>,
) -> BTreeMap<Channel, Vec<Cue>> {
    let mut cues = Cues::default();
    let mut screens = Vec::new();
    let first = lines(text).position(|line| !line.trim().is_empty());
    for (i, line) in lines(text).enumerate().skip(first.unwrap_or(0) + 1) {
        let line = line.trim();
        let mut warn = |kind| warnings.push(Warning { line: i + 1, kind });
        if !line.is_empty() && read(line, &mut screens).is_none() {
            warn(WarningKind::UnknownLine);
        }
        screens.drain(..).for_each(|screen| cues.add(screen));
        if cues.size > MAX_TEXT {
            warn(WarningKind::TooComplex);
            break;
        }
    }
    cues.finish()
}

/// Scenarist: a time, and what is sent from then on, two bytes for each picture.
pub(crate) fn scc(text: &str, warnings: &mut Vec<Warning>) -> BTreeMap<Channel, Vec<Cue>> {
    let rate = Rate {
        count: 30,
        is_slow: true,
        skips: false,
    };
    let mut captions = Captions::default();
    // The picture after the last pair.
    let mut next = 0;
    read_lines(text, warnings, |line, screens| {
        let mut scan = Scan(line);
        let start = rate.picture(&mut scan)?;
        // Some programs start a line before the one before is over.
        if !(start..start + 10 * rate.count).contains(&next) {
            next = start;
        }
        let mut is_good = true;
        for pair in scan.0.split_whitespace() {
            let halves = pair.split_at_checked(2);
            let bytes = halves.and_then(|(a, b)| Some([byte(a)?, byte(b)?]));
            let Some(bytes) = bytes else {
                is_good = false;
                continue;
            };
            // Not all programs write the bit that makes the number of bits odd.
            let bytes = bytes.map(|byte| {
                let byte = byte & 127;
                byte | u8::from(byte.count_ones() % 2 == 0) << 7
            });
            captions.read_pair(0, bytes, rate.time(next), screens);
            next += 1;
        }
        is_good.then_some(())
    })
}

/// MacCaption: a time, and all that is sent with a picture. Letters after F stand
/// for frequent bytes.
pub(crate) fn mcc(text: &str, warnings: &mut Vec<Warning>) -> BTreeMap<Channel, Vec<Cue>> {
    let mut rate = Rate {
        count: 30,
        is_slow: false,
        skips: false,
    };
    let mut captions = Captions::default();
    let mut data = Vec::new();
    read_lines(text, warnings, |line, screens| {
        if line.starts_with("//") {
            return Some(());
        }
        if let Some(value) = line.strip_prefix("Time Code Rate=") {
            let value = value.trim();
            let count = value.trim_end_matches("DF");
            rate.skips = count != value;
            rate.count = count
                .parse()
                .ok()
                .filter(|count| (1..=240).contains(count))?;
            rate.is_slow = rate.skips;
            return Some(());
        }
        if line.contains('=') && !line.starts_with(|c: char| c.is_ascii_digit()) {
            // The program and the time of its making.
            return Some(());
        }
        let mut scan = Scan(line);
        let picture = rate.picture(&mut scan)?;
        // The field and line of the picture can follow.
        let (_, digits) = scan.0.split_once(char::is_whitespace)?;
        data.clear();
        expand(digits.trim(), &mut data)?;
        match data.as_slice() {
            [0x61, 1, _, packet @ ..] => {
                // The packet knows whether 30 pictures are meant or 29.97.
                if let Some(code) = packet.get(3) {
                    rate.is_slow = rate.skips || matches!(code >> 4, 1 | 4 | 7);
                }
                let time = rate.time(picture);
                captions.read(distribution_packet(packet).ok()?, time, screens);
            }
            // Only a pair of CEA-608.
            [0x61, 2, _, field, a, b, ..] => {
                let field = u8::from(field & 0x80 == 0);
                captions.read_pair(field, [*a, *b], rate.time(picture), screens);
            }
            _ => {}
        }
        Some(())
    })
}

fn expand(digits: &str, data: &mut Vec<u8>) -> Option<()> {
    let mut rest = digits;
    while let Some(first) = rest.chars().next() {
        let known: &[u8] = match first.to_ascii_uppercase() {
            letter @ 'G'..='O' => {
                for _ in 'G'..=letter {
                    data.extend([0xfa, 0, 0]);
                }
                &[]
            }
            'P' => &[0xfb, 0x80, 0x80],
            'Q' => &[0xfc, 0x80, 0x80],
            'R' => &[0xfd, 0x80, 0x80],
            'S' => &[0x96, 0x69],
            'T' => &[0x61, 1],
            'U' => &[0xe1, 0, 0, 0],
            'Z' => &[0],
            _ => {
                let (pair, after) = rest.split_at_checked(2)?;
                data.push(byte(pair)?);
                rest = after;
                continue;
            }
        };
        data.extend(known);
        rest = &rest[1..];
    }
    Some(())
}
