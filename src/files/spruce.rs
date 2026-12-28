//! The STL files of Spruce and DVD Studio Pro. Those of the EBU are something
//! else.

use super::{Input, cue};
use crate::cue::{Align, Cue, Edge, Look, Place, push, trim};
use crate::file::{WarningKind, lines};
use crate::scan::{SECOND, Scan};

pub(super) fn is_line(line: &str) -> bool {
    times(&mut Scan(line)).is_some()
}

/// Whole seconds in nanoseconds, and the picture within the second.
type Time = (i64, i64);

fn times(line: &mut Scan) -> Option<(Time, Time)> {
    let time = |line: &mut Scan| {
        let seconds = line.spaces().clock()?;
        // A semicolon tells that some numbers are left out, which keeps the
        // seconds right.
        line.one_of(":;.")?;
        let frame = line.number()?;
        line.spaces().text(",")?;
        Some((seconds, frame))
    };
    Some((time(line)?, time(line)?))
}

pub(super) fn parse(input: &mut Input) -> Vec<Cue> {
    let mut look = Look::default();
    let mut place = Place::default();
    let mut found = Vec::new();
    for (i, line) in lines(input.text).enumerate() {
        let line = line.trim();
        if let Some(command) = line.strip_prefix('$') {
            if let Some((name, value)) = command.split_once('=') {
                set(name.trim(), value.trim(), &mut look, &mut place);
            }
            continue;
        }
        let mut scan = Scan(line);
        match times(&mut scan) {
            Some((start, end)) if start > end => input.warn(i, WarningKind::BadTime),
            Some((start, end)) => {
                let text = text(scan.0, &look);
                found.push((start, end, text, place.clone()));
            }
            None if line.is_empty() || line.starts_with("//") => {}
            None => input.warn(i, WarningKind::UnknownLine),
        }
    }
    // The file does not tell how many pictures there are in a second. If the
    // app does not either, the largest number shows it.
    let largest = found
        .iter()
        .map(|(start, end, ..)| start.1.max(end.1))
        .max();
    let per_second = match (largest.unwrap_or(0), input.options.frame_rate) {
        (largest, Some(rate)) if (largest as f64) < rate.round() && rate < 1000.0 => {
            rate.round() as i64
        }
        (..25, _) => 25,
        (..30, _) => 30,
        (..60, _) => 60,
        // Some programs write hundredths.
        _ => 100,
    };
    let time = |(seconds, frame): Time| seconds + frame * SECOND / per_second;
    let cues = found.into_iter().map(|(start, end, text, place)| Cue {
        place,
        ..cue(time(start), Some(time(end)), text)
    });
    cues.filter(|cue| !cue.is_empty()).collect()
}

fn set(name: &str, value: &str, look: &mut Look, place: &mut Place) {
    let is_on = value.eq_ignore_ascii_case("true");
    match (
        name.to_ascii_lowercase().as_str(),
        value.to_ascii_lowercase().as_str(),
    ) {
        ("fontname", _) => look.font = Some(value.to_owned()).filter(|name| !name.is_empty()),
        ("bold", _) => look.bold = is_on,
        ("italic", _) => look.italic = is_on,
        ("underlined", _) => look.underline = is_on,
        ("horzalign", "left") => place.align = Align::Left,
        ("horzalign", "center") => place.align = Align::Center,
        ("horzalign", "right") => place.align = Align::Right,
        ("vertalign", "top") => place.edge = Edge::Top,
        ("vertalign", "center") => place.edge = Edge::Middle,
        ("vertalign", "bottom") => place.edge = Edge::Bottom,
        _ => {}
    }
}

/// `^B`, `^I` and `^U` turn something on or off.
fn text(line: &str, look: &Look) -> Vec<crate::Span> {
    let mut look = look.clone();
    let mut spans = Vec::new();
    let mut parts = line.split('^');
    let add = |spans: &mut _, text: &str, look: &Look| {
        push(spans, &text.replace('|', "\n"), look);
    };
    add(&mut spans, parts.next().unwrap_or_default(), &look);
    for part in parts {
        match part.as_bytes().first() {
            Some(b'B' | b'b') => look.bold = !look.bold,
            Some(b'I' | b'i') => look.italic = !look.italic,
            Some(b'U' | b'u') => look.underline = !look.underline,
            _ => {
                add(&mut spans, "^", &look);
                add(&mut spans, part, &look);
                continue;
            }
        }
        add(&mut spans, &part[1..], &look);
    }
    trim(&mut spans);
    spans
}
