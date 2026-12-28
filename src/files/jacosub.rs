//! JACOsub, a program for the Amiga.

use super::{Input, cue};
use crate::cue::{Align, Cue, Edge, Look, Place, Span, push, trim};
use crate::file::{WarningKind, lines};
use crate::scan::{SECOND, Scan};

pub(super) fn is_line(line: &str) -> bool {
    times(&mut Scan(line)).is_some()
}

/// A time in seconds, and in units of which the file tells the length.
#[derive(Clone, Copy, PartialEq, PartialOrd)]
struct Time(i64, i64);

fn times(line: &mut Scan) -> Option<(Time, Time)> {
    let time = |line: &mut Scan| {
        if line.text("@").is_some() {
            return Some(Time(0, line.number()?));
        }
        let seconds = line.clock()? / SECOND;
        line.text(".")?;
        Some(Time(seconds, line.number()?))
    };
    let start = time(line)?;
    line.one_of(" \t")?;
    let end = time(line.spaces())?;
    line.one_of(" \t")?;
    Some((start, end))
}

pub(super) fn parse(input: &mut Input) -> Vec<Cue> {
    let mut units = 30;
    let mut shift = None;
    let mut found = Vec::new();
    let mut lines = lines(input.text).enumerate();
    while let Some((i, line)) = lines.next() {
        let line = line.trim_start();
        if let Some(command) = line.strip_prefix('#') {
            let name_end = command.find(|c: char| !c.is_ascii_alphabetic());
            let (name, value) = command.split_at(name_end.unwrap_or(command.len()));
            match name.to_ascii_uppercase().as_str() {
                "T" | "TIMERES" => {
                    let value = Scan(value).spaces().number();
                    units = value.filter(|value| *value > 0).unwrap_or(30);
                }
                // Only the first one counts.
                "S" | "SHIFT" if shift.is_none() => shift = shift_of(value.trim()),
                _ => {}
            }
            continue;
        }
        let mut scan = Scan(line);
        let Some((start, end)) = times(&mut scan) else {
            // Everything that has no time is a comment.
            continue;
        };
        let mut text = scan.0.to_owned();
        // A backslash at the end joins the next line.
        while text.ends_with('\\') {
            text.pop();
            let Some((_, line)) = lines.next() else {
                break;
            };
            text.push_str(line.trim_start());
        }
        if end < start {
            input.warn(i, WarningKind::BadTime);
        } else {
            found.push((start, end, text));
        }
    }
    let shift = shift.unwrap_or(Time(0, 0));
    let time = |Time(seconds, rest): Time| {
        let time = seconds.saturating_add(shift.0).saturating_mul(SECOND);
        let time = time.saturating_add((rest + shift.1) * SECOND / units);
        time.max(0)
    };
    let read = |(start, end, line): &(Time, Time, String)| {
        let (place, line) = directives(line);
        Cue {
            place,
            ..cue(time(*start), Some(time(*end)), text(line))
        }
    };
    let cues = found.iter().map(read);
    cues.filter(|cue| !cue.is_empty()).collect()
}

/// Reads `hours:minutes:seconds.units` with a sign, where parts in front can be
/// missing.
fn shift_of(value: &str) -> Option<Time> {
    let sign = if value.starts_with('-') { -1 } else { 1 };
    let mut scan = Scan(value.trim_start_matches(['+', '-']));
    let mut parts = vec![scan.number()?];
    while parts.len() < 4 && scan.one_of(":.").is_some() {
        parts.push(scan.number()?);
    }
    let units = parts.pop()?;
    let seconds = parts.iter().fold(0, |sum, part| sum * 60 + part);
    Some(Time(sign * seconds, sign * units))
}

/// Reads the word in front of the text that tells the position and more. Text
/// that starts with a letter needs one, but some files leave it out.
fn directives(line: &str) -> (Place, &str) {
    let line = line.trim_start_matches([' ', '\t']);
    let end = line.find([' ', '\t']).unwrap_or(line.len());
    let (word, rest) = line.split_at(end);
    let is_directive = (word.len() > 1 || word == "D")
        && word.starts_with(|c: char| c.is_ascii_uppercase() || c == '[')
        && word
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b"[]:.+-_,".contains(&b))
        && !word.ends_with([',', '.', ':']);
    if !is_directive {
        return (Place::default(), line);
    }
    let edges = [
        ("VB", Edge::Bottom),
        ("VM", Edge::Middle),
        ("VT", Edge::Top),
    ];
    let sides = [
        ("JC", Align::Center),
        ("JL", Align::Left),
        ("JR", Align::Right),
    ];
    let edge = edges.iter().find(|(name, _)| word.contains(name));
    let side = sides.iter().find(|(name, _)| word.contains(name));
    let place = Place {
        edge: edge.map_or(Edge::Bottom, |edge| edge.1),
        align: side.map_or(Align::Center, |side| side.1),
        ..Place::default()
    };
    (place, rest.trim_start_matches([' ', '\t']))
}

fn text(line: &str) -> Vec<Span> {
    let mut spans = Vec::new();
    let mut look = Look::default();
    let mut characters = line.chars();
    let mut buffer = [0; 4];
    // Comments in braces can contain others.
    let mut depth = 0;
    while let Some(character) = characters.next() {
        let character = match character {
            '{' => {
                depth += 1;
                continue;
            }
            '}' if depth > 0 => {
                depth -= 1;
                continue;
            }
            _ if depth > 0 => continue,
            '~' => '\u{a0}',
            '\\' => match characters.next() {
                Some('n') => '\n',
                Some('N') => {
                    look = Look::default();
                    continue;
                }
                Some(code @ ('B' | 'b')) => {
                    look.bold = code == 'B';
                    continue;
                }
                Some(code @ ('I' | 'i')) => {
                    look.italic = code == 'I';
                    continue;
                }
                Some(code @ ('U' | 'u')) => {
                    look.underline = code == 'U';
                    continue;
                }
                // A color or font of the settings, with its number.
                Some('C' | 'F') => {
                    characters.next();
                    continue;
                }
                // The date and time of today.
                Some('D' | 'T') | None => continue,
                Some(other) => other,
            },
            other => other,
        };
        push(&mut spans, character.encode_utf8(&mut buffer), &look);
    }
    trim(&mut spans);
    spans
}
