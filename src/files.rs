//! Text formats that only exist as files. For most of them there is no
//! specification, so they are read the way FFmpeg and other players do it.

mod jacosub;
mod microdvd;
mod plain;
mod realtext;
mod sami;
mod spruce;

use crate::cue::{Cue, Look, push};
use crate::file::{Warning, WarningKind, lines};
use crate::scan::SECOND;
use crate::{Format, Options, Span};

/// The rate of films on television, which is the most likely one.
const FRAME_RATE: f64 = 24_000.0 / 1001.0;

/// What the readers work with.
pub(crate) struct Input<'a> {
    pub text: &'a str,
    pub options: &'a Options,
    pub warnings: Vec<Warning>,
}

impl Input<'_> {
    fn warn(&mut self, line: usize, kind: WarningKind) {
        self.warnings.push(Warning {
            line: line + 1,
            kind,
        });
    }

    /// The number of pictures per second that the app knows, or else a guess.
    fn frame_rate(&mut self) -> f64 {
        let rate = self.options.frame_rate;
        rate.filter(|rate| (1.0..=1000.0).contains(rate))
            .unwrap_or_else(|| {
                self.warn(0, WarningKind::FrameRate);
                FRAME_RATE
            })
    }
}

type Test = fn(&str) -> bool;
type Reader = fn(&mut Input) -> Vec<Cue>;

/// The formats with what recognizes one of their lines. Those that could be
/// taken for another come later.
const FORMATS: [(Format, Test, Reader); 13] = [
    (Format::Sami, sami::is_start, sami::parse),
    (Format::RealText, realtext::is_start, realtext::parse),
    (Format::AqTitle, plain::is_aqtitle, plain::aqtitle),
    (Format::MicroDvd, microdvd::is_line, microdvd::parse),
    (Format::Mpl2, plain::is_mpl2, plain::mpl2),
    (Format::MpSub, plain::is_mpsub, plain::mpsub),
    (Format::SubViewer, plain::is_subviewer, plain::subviewer),
    (Format::SpruceStl, spruce::is_line, spruce::parse),
    (Format::JacoSub, jacosub::is_line, jacosub::parse),
    (Format::Pjs, plain::is_pjs, plain::pjs),
    (Format::Lrc, plain::is_lrc, plain::lrc),
    (Format::VPlayer, plain::is_vplayer, plain::clocks),
    (Format::TmPlayer, plain::is_tmplayer, plain::clocks),
];

pub(crate) fn detect(text: &str) -> Option<Format> {
    // Before the first subtitle, there can be a header or an advertisement.
    let start: Vec<&str> = lines(text).map(str::trim_start).take(200).collect();
    let is_match = |test: Test| start.iter().any(|line| test(line));
    // Its lines are those of LRC, only without text behind.
    if plain::is_old_subviewer(&start) {
        return Some(Format::SubViewer);
    }
    let found = FORMATS.iter().find(|format| is_match(format.1));
    found.map(|format| format.0)
}

pub(crate) fn parse(format: Format, input: &mut Input) -> Option<Vec<Cue>> {
    let reader = FORMATS.iter().find(|entry| entry.0 == format)?.2;
    Some(reader(input))
}

fn cue(start: i64, end: Option<i64>, text: Vec<Span>) -> Cue {
    Cue {
        start,
        end,
        text,
        ..Cue::default()
    }
}

/// Text in which `|` separates lines.
fn piped(text: &str) -> Vec<Span> {
    let mut spans = Vec::new();
    push(&mut spans, &text.replace('|', "\n"), &Look::default());
    spans
}

/// The longest time for text whose end is unknown: what it takes to read it.
pub(crate) fn reading_time(cue: &Cue) -> i64 {
    let count: usize = cue.text.iter().map(|span| span.text.chars().count()).sum();
    (2 * SECOND).saturating_add(count as i64 * SECOND / 12)
}

/// Gives an end to the cues that have none, which is where the next one starts.
/// Cues without text do nothing else than end others, and are removed.
///
/// `is_limited` is for formats that cannot say that nothing is shown.
fn close(mut cues: Vec<Cue>, is_limited: bool) -> Vec<Cue> {
    cues.sort_by_key(|cue| cue.start);
    // The start of the cues after this one, and of those that are later.
    let mut same = None;
    let mut later = None;
    for cue in cues.iter_mut().rev() {
        if same != Some(cue.start) {
            later = same;
            same = Some(cue.start);
        }
        if cue.end.is_none() {
            let limit = cue.start.saturating_add(reading_time(cue));
            cue.end = Some(match later {
                Some(later) if is_limited => later.min(limit),
                Some(later) => later,
                None => limit,
            });
        }
    }
    cues.retain(|cue| !cue.is_empty());
    cues
}
