//! RealText, which looks like HTML.

use super::{Input, close};
use crate::cue::{Align, Cue, trim};
use crate::markup::{self, Flow};
use crate::scan::{Scan, whole_seconds};

pub(super) fn is_start(line: &str) -> bool {
    line.get(..7)
        .is_some_and(|start| start.eq_ignore_ascii_case("<window"))
}

pub(super) fn parse(input: &mut Input) -> Vec<Cue> {
    let mut cues = Vec::new();
    let mut flow = Flow::default();
    let mut current = Cue::default();
    let mut is_centered = false;
    let mut rest = input.text;
    let mut finish = |flow: &mut Flow, current: &Cue, is_centered: bool| {
        let mut text = std::mem::take(flow).finish();
        trim(&mut text);
        let mut cue = Cue {
            text,
            ..current.clone()
        };
        if !is_centered {
            cue.place.align = Align::Left;
        }
        cues.push(cue);
    };
    while let Some(at) = rest.find('<') {
        flow.words(&rest[..at]);
        let Some((tag, after)) = rest[at + 1..].split_once('>') else {
            rest = &rest[at..];
            break;
        };
        rest = after;
        // Comments and the like have no name.
        let name_end = tag.find(|c: char| c.is_whitespace() || c == '/');
        let (name, attributes) = tag.split_at(name_end.filter(|end| *end > 0).unwrap_or(tag.len()));
        match name.to_ascii_lowercase().as_str() {
            "time" => {
                finish(&mut flow, &current, is_centered);
                let value = |name| time(markup::attribute(attributes, name)?.trim());
                let start = value("begin").unwrap_or(current.start);
                current.start = start;
                current.end = value("end").filter(|end| *end > start);
            }
            "center" => is_centered = true,
            "/center" => is_centered = false,
            "p" => flow.tag("br"),
            _ => flow.tag(tag),
        }
    }
    if !rest.starts_with('<') {
        flow.words(rest);
    }
    finish(&mut flow, &current, is_centered);
    close(cues, false)
}

/// Reads `days:hours:minutes:seconds.part`, where parts in front can be missing.
fn time(text: &str) -> Option<i64> {
    let mut scan = Scan(text);
    let mut seconds = scan.number()?;
    let mut scales = [60, 60, 24].into_iter();
    let mut parts = vec![seconds];
    while parts.len() < 4 && scan.text(":").is_some() {
        parts.push(scan.number()?);
    }
    let mut scale = 1;
    seconds = 0;
    for part in parts.into_iter().rev() {
        seconds += part * scale;
        scale *= scales.next().unwrap_or(1);
    }
    let part = match scan.text(".") {
        Some(()) => scan.fraction()?,
        None => 0,
    };
    Some(whole_seconds(seconds)? + part)
}
