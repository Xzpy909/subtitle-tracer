//! MicroDVD, which counts in pictures of the video.

use super::{Input, close, cue};
use crate::Color;
use crate::cue::{Cue, Edge, Look, push};
use crate::file::{WarningKind, lines};
use crate::scan::{SECOND, Scan};

/// Font sizes are taken for those on a screen with this height.
const HEIGHT: f64 = 288.0;

pub(super) fn is_line(line: &str) -> bool {
    frames(&mut Scan(line)).is_some()
}

/// Takes the first and the last picture.
fn frames(line: &mut Scan) -> Option<(i64, Option<i64>)> {
    line.text("{")?;
    let start = line.number()?;
    line.text("}{")?;
    let end = match line.text("}") {
        Some(()) => return Some((start, None)),
        None => line.number()?,
    };
    line.text("}")?;
    Some((start, Some(end)))
}

pub(super) fn parse(input: &mut Input) -> Vec<Cue> {
    let mut rate = None;
    let mut default = Look::default();
    let mut found = Vec::new();
    for (i, line) in lines(input.text).enumerate() {
        let line = line.trim_start();
        if let Some(codes) = line.strip_prefix("{DEFAULT}{}") {
            let mut state = State {
                line: default.clone(),
                cue: default,
                ..State::default()
            };
            state.codes(codes);
            default = state.line;
            continue;
        }
        let mut scan = Scan(line);
        let Some((start, end)) = frames(&mut scan) else {
            if !line.is_empty() {
                input.warn(i, WarningKind::UnknownLine);
            }
            continue;
        };
        // The first line can have the number of pictures per second as its text.
        if found.is_empty() && start <= 1 && rate.is_none() {
            let value = scan.0.trim().replace(',', ".").parse::<f64>().ok();
            rate = value.filter(|value| (3.0..100.0).contains(value));
            if rate.is_some() {
                continue;
            }
        }
        if end.is_some_and(|end| end < start) {
            input.warn(i, WarningKind::BadTime);
            continue;
        }
        found.push((start, end, scan.0));
    }
    let rate = match rate {
        Some(rate) => rate,
        None => input.frame_rate(),
    };
    let time = |frame: i64| (frame as f64 / rate * SECOND as f64).round() as i64;
    let read = |&(start, end, line): &(i64, Option<i64>, &str)| {
        let mut state = State {
            cue: default.clone(),
            ..State::default()
        };
        let mut spans = Vec::new();
        for (i, line) in line.split('|').enumerate() {
            if i > 0 {
                push(&mut spans, "\n", &state.cue);
            }
            state.line = state.cue.clone();
            let line = state.codes(line);
            push(&mut spans, line, &state.line);
        }
        let mut cue = cue(time(start), end.map(time), spans);
        if state.is_top {
            cue.place.edge = Edge::Top;
        }
        cue
    };
    close(found.iter().map(read).collect(), true)
}

#[derive(Default)]
struct State {
    /// For the whole cue, from here on.
    cue: Look,
    /// Only for this line.
    line: Look,
    is_top: bool,
}

impl State {
    /// Reads the codes at the start of a line, and returns its text.
    fn codes<'a>(&mut self, mut line: &'a str) -> &'a str {
        loop {
            // A slash is a short way to write `{y:i}`.
            if let Some(rest) = line.strip_prefix('/') {
                self.line.italic = true;
                line = rest;
            }
            let Some((code, rest)) = line.strip_prefix('{').and_then(|l| l.split_once('}')) else {
                return line;
            };
            let Some((name, value)) = code.split_once(':') else {
                return line;
            };
            if self.code(name, value.trim()).is_none() {
                return line;
            }
            line = rest;
        }
    }

    /// Codes with a capital letter are for all lines. `None` if it is not one.
    fn code(&mut self, name: &str, value: &str) -> Option<()> {
        let is_for_all = name.starts_with(|c: char| c.is_ascii_uppercase());
        let change: &dyn Fn(&mut Look) = match name {
            "y" | "Y" => &|look| {
                look.italic |= value.contains('i');
                look.bold |= value.contains('b');
                look.underline |= value.contains('u');
                look.strike_out |= value.contains('s');
            },
            "c" | "C" => {
                let digits = value.trim_start_matches(['$', '#']);
                let color = u32::from_str_radix(digits, 16).ok()?;
                let [_, b, g, r] = color.to_be_bytes();
                &move |look| look.color = Some(Color::rgb(r, g, b))
            }
            "f" | "F" => &|look| look.font = Some(value.to_owned()).filter(|f| !f.is_empty()),
            "s" | "S" => {
                let size = value.parse::<u16>().ok()?;
                let size = Some(f64::from(size) / HEIGHT).filter(|s| (0.001..=1.0).contains(s));
                &move |look| look.size = size
            }
            "P" | "p" => {
                self.is_top = value == "0";
                return Some(());
            }
            // The character set, and a position on a screen of unknown size.
            "H" | "h" | "o" | "O" => return Some(()),
            _ => return None,
        };
        change(&mut self.line);
        if is_for_all {
            change(&mut self.cue);
        }
        Some(())
    }
}
