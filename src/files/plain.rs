//! Formats with little more than times and text.

use super::{Input, close, cue, piped};
use crate::cue::{Cue, Look, push};
use crate::file::{WarningKind, lines};
use crate::scan::{SECOND, Scan, whole_seconds};
use crate::{Color, markup};

/// Reads a file in which each line stands for itself.
fn by_line(input: &mut Input, read: impl Fn(&str) -> Option<Cue>) -> Vec<Cue> {
    let mut cues = Vec::new();
    for (i, line) in lines(input.text).enumerate() {
        let line = line.trim();
        match read(line) {
            Some(cue) if cue.end.is_some_and(|end| end < cue.start) => {
                input.warn(i, WarningKind::BadTime);
            }
            Some(cue) => cues.push(cue),
            None if line.is_empty() => {}
            None => input.warn(i, WarningKind::UnknownLine),
        }
    }
    cues
}

/// Text with the formatting of SRT files, which some programs use everywhere.
fn marked(start: i64, end: Option<i64>, text: &str) -> Cue {
    Cue {
        start,
        end,
        ..markup::parse(text)
    }
}

// MPL2: `[start][end]text`, in tenths of a second.

pub(super) fn is_mpl2(line: &str) -> bool {
    tenths(&mut Scan(line)).is_some()
}

fn tenths(line: &mut Scan) -> Option<(i64, Option<i64>)> {
    line.text("[")?;
    let start = line.number()? * SECOND / 10;
    line.text("][")?;
    if line.text("]").is_some() {
        return Some((start, None));
    }
    let end = line.number()? * SECOND / 10;
    line.text("]")?;
    Some((start, Some(end)))
}

pub(super) fn mpl2(input: &mut Input) -> Vec<Cue> {
    let read = |line: &str| {
        let mut line = Scan(line);
        let (start, end) = tenths(&mut line)?;
        let mut spans = Vec::new();
        for (i, line) in line.spaces().0.split('|').enumerate() {
            if i > 0 {
                push(&mut spans, "\n", &Look::default());
            }
            let text = line.trim_start_matches(['/', '\\', '_']);
            let marks = &line[..line.len() - text.len()];
            let look = Look {
                italic: marks.contains('/'),
                bold: marks.contains('\\'),
                underline: marks.contains('_'),
                ..Look::default()
            };
            push(&mut spans, text, &look);
        }
        Some(cue(start, end, spans))
    };
    let cues = by_line(input, read);
    close(cues, true)
}

// PJS: `start,end,"text"`, also in tenths of a second.

pub(super) fn is_pjs(line: &str) -> bool {
    pjs_line(line).is_some()
}

fn pjs_line(line: &str) -> Option<Cue> {
    let mut line = Scan(line);
    let start = line.spaces().number()?;
    line.spaces().text(",")?;
    let end = line.spaces().number()?;
    line.spaces().text(",")?;
    line.spaces().text("\"")?;
    let (text, _) = line.0.rsplit_once('"')?;
    let tenth = SECOND / 10;
    Some(cue(start * tenth, Some(end * tenth), piped(text)))
}

pub(super) fn pjs(input: &mut Input) -> Vec<Cue> {
    by_line(input, pjs_line)
}

// VPlayer: `hours:minutes:seconds.hundredths:text`. TMPlayer: the same without
// hundredths. A second line can come on its own, with `,2` after the time.

pub(super) fn is_vplayer(line: &str) -> bool {
    clock_line(line).is_some_and(|line| line.is_exact)
}

pub(super) fn is_tmplayer(line: &str) -> bool {
    clock_line(line).is_some()
}

struct ClockLine<'a> {
    start: i64,
    is_exact: bool,
    /// Counted from 1.
    number: i64,
    text: &'a str,
}

fn clock_line(line: &str) -> Option<ClockLine<'_>> {
    let mut line = Scan(line);
    let mut start = line.clock()?;
    let mut number = 1;
    let is_exact = line.text(".").is_some();
    if is_exact {
        start += line.fraction()?;
    } else if line.text(",").is_some() {
        number = line.number()?;
    }
    line.one_of(": =")?;
    Some(ClockLine {
        start,
        is_exact,
        number,
        text: line.0.trim(),
    })
}

pub(super) fn clocks(input: &mut Input) -> Vec<Cue> {
    let mut found: Vec<(i64, String)> = Vec::new();
    for (i, line) in lines(input.text).enumerate() {
        match (clock_line(line.trim()), found.last_mut()) {
            (Some(line), Some((start, text))) if line.number > 1 && *start == line.start => {
                if !line.text.is_empty() {
                    text.push('\n');
                    text.push_str(line.text);
                }
            }
            (Some(line), _) => found.push((line.start, line.text.replace('|', "\n"))),
            (None, _) if line.trim().is_empty() => {}
            (None, _) => input.warn(i, WarningKind::UnknownLine),
        }
    }
    let cues = found.iter().map(|(start, text)| marked(*start, None, text));
    close(cues.collect(), true)
}

// LRC: `[minutes:seconds.hundredths]text`, with several times for lines that
// are repeated.

pub(super) fn is_lrc(line: &str) -> bool {
    lrc_time(&mut Scan(line), "[", "]").is_some()
}

/// Takes a time, or nothing if there is none.
fn lrc_time(line: &mut Scan, open: &str, close: &str) -> Option<i64> {
    let mut rest = Scan(line.0);
    rest.text(open)?;
    let minutes = rest.number()?;
    rest.text(":")?;
    let mut time = whole_seconds(minutes * 60 + rest.number()?)?;
    if rest.one_of(".:").is_some() {
        time += rest.fraction()?;
    }
    rest.text(close)?;
    line.0 = rest.0;
    Some(time)
}

pub(super) fn lrc(input: &mut Input) -> Vec<Cue> {
    let mut offset = 0;
    let mut cues = Vec::new();
    for (i, line) in lines(input.text).enumerate() {
        let mut line = Scan(line.trim());
        let mut times = Vec::new();
        while let Some(time) = lrc_time(&mut line, "[", "]") {
            times.push(time);
            line.spaces();
        }
        if times.is_empty() {
            // Titles and the like are in brackets too.
            let tag = line.0.strip_prefix('[').and_then(|tag| tag.split_once(':'));
            match tag {
                Some((name, value)) if name.trim().eq_ignore_ascii_case("offset") => {
                    let value = value.trim_end_matches(']').trim().trim_start_matches('+');
                    offset = value.parse::<i32>().map_or(offset, i64::from);
                }
                None if !line.0.is_empty() => input.warn(i, WarningKind::UnknownLine),
                _ => {}
            }
            continue;
        }
        // Some files have a time in front of each word.
        let mut text = String::new();
        while let Some(at) = line.0.find('<') {
            text.push_str(&line.0[..at]);
            line.0 = &line.0[at..];
            let mut after = line;
            if lrc_time(&mut after, "<", ">").is_some() {
                line = after;
            } else {
                text.push('<');
                line.0 = &line.0[1..];
            }
        }
        text.push_str(line.0);
        let mut spans = Vec::new();
        push(&mut spans, text.trim(), &Look::default());
        cues.extend(times.into_iter().map(|time| cue(time, None, spans.clone())));
    }
    for cue in &mut cues {
        // A positive offset means that the text comes earlier.
        cue.start = (cue.start - offset * 1_000_000).max(0);
    }
    close(cues, false)
}

// AQTitle: `-->> picture`, and text in the lines below. Without text it is the
// end of what came before.

pub(super) fn is_aqtitle(line: &str) -> bool {
    aqtitle_frame(line).is_some()
}

fn aqtitle_frame(line: &str) -> Option<i64> {
    let mut line = Scan(line);
    line.text("-->>")?;
    line.spaces().number()
}

pub(super) fn aqtitle(input: &mut Input) -> Vec<Cue> {
    let rate = input.frame_rate();
    let mut found: Vec<(i64, Vec<&str>)> = Vec::new();
    for (i, line) in lines(input.text).enumerate() {
        let line = line.trim();
        match (aqtitle_frame(line), found.last_mut()) {
            (Some(frame), _) => {
                let time = frame as f64 / rate * SECOND as f64;
                found.push((time.round() as i64, Vec::new()));
            }
            (None, _) if line.is_empty() => {}
            (None, Some((_, text))) => text.push(line),
            (None, None) => input.warn(i, WarningKind::UnknownLine),
        }
    }
    let cues = found.into_iter();
    let cues = cues.map(|(start, text)| marked(start, None, &text.join("\n")));
    close(cues.collect(), false)
}

// MPSub: two numbers, for the time since the end of the subtitle before and the
// duration. The text follows, up to an empty line.

pub(super) fn is_mpsub(line: &str) -> bool {
    line.starts_with("FORMAT=")
}

pub(super) fn mpsub(input: &mut Input) -> Vec<Cue> {
    let numbers = |line: &str| {
        let mut numbers = line.split_whitespace().map(|text| {
            let value = text.parse::<f64>().ok();
            value.filter(|value| value.abs() < 1e6)
        });
        let pair = (numbers.next()??, numbers.next()??);
        numbers.next().is_none().then_some(pair)
    };
    let mut rate = 1.0;
    let mut cues = Vec::new();
    // In the unit of the file, to keep small errors from adding up.
    let mut now = 0.0;
    let mut lines = lines(input.text).enumerate();
    while let Some((i, line)) = lines.next() {
        let line = line.trim();
        if let Some(format) = line.strip_prefix("FORMAT=") {
            // Otherwise it says TIME.
            let value = format.trim().parse::<f64>().ok();
            rate = value
                .filter(|value| (3.0..100.0).contains(value))
                .unwrap_or(1.0);
        } else if let Some((gap, duration)) = numbers(line) {
            let text: Vec<&str> = lines
                .by_ref()
                .map(|(_, line)| line.trim())
                .take_while(|line| !line.is_empty())
                .collect();
            let time = |value: f64| (value / rate * SECOND as f64).round() as i64;
            let start = now + gap;
            if duration < 0.0 || start < 0.0 {
                input.warn(i, WarningKind::BadTime);
                continue;
            }
            now = start + duration;
            cues.push(marked(time(start), Some(time(now)), &text.join("\n")));
        } else if !line.is_empty() && !line.contains('=') && !line.starts_with('#') {
            input.warn(i, WarningKind::UnknownLine);
        }
    }
    cues.retain(|cue| !cue.is_empty());
    cues
}

// SubViewer 2: `start,end`, and text in the lines below with `[br]` in between.
// SubViewer 1: `[time]`, and below it the text, or nothing at its end.

pub(super) fn is_subviewer(line: &str) -> bool {
    subviewer_times(line).is_some()
}

pub(super) fn is_old_subviewer(lines: &[&str]) -> bool {
    let is_script = |line: &&str| line.contains("* START SCRIPT *");
    let is_time = |line: &str| old_subviewer_time(line).is_some();
    lines.iter().any(is_script)
        || lines
            .windows(2)
            .any(|pair| is_time(pair[0]) && !pair[1].is_empty() && !pair[1].starts_with('['))
}

fn subviewer_times(line: &str) -> Option<(i64, i64)> {
    let mut line = Scan(line);
    let start = line.exact_clock()?;
    line.text(",")?;
    let end = line.exact_clock()?;
    line.0.trim().is_empty().then_some((start, end))
}

fn old_subviewer_time(line: &str) -> Option<i64> {
    let mut line = Scan(line);
    line.text("[")?;
    let time = line.clock()?;
    line.text("]")?;
    line.0.trim().is_empty().then_some(time)
}

pub(super) fn subviewer(input: &mut Input) -> Vec<Cue> {
    let mut look = Look::default();
    let mut delay = 0;
    let mut cues: Vec<(i64, Option<i64>, Vec<&str>, Look)> = Vec::new();
    let mut is_open = false;
    let mut all = lines(input.text).enumerate();
    while let Some((i, line)) = all.next() {
        let line = line.trim();
        let old = old_subviewer_time(line).map(|start| (start.saturating_add(delay), None));
        let times = subviewer_times(line).map(|(start, end)| (start, Some(end)));
        if let Some((start, end)) = times.or(old) {
            is_open = end.is_none_or(|end| end >= start);
            if is_open {
                cues.push((start, end, Vec::new(), look.clone()));
            } else {
                input.warn(i, WarningKind::BadTime);
            }
        } else if line.starts_with('[') && !line.starts_with("[br]") {
            if let Some(value) = line.strip_prefix("[DELAY]") {
                // It is behind the name or in the next line, in seconds.
                let value = match value.trim() {
                    "" => all.next().map_or("", |(_, line)| line.trim()),
                    value => value,
                };
                delay = value.parse::<i32>().map_or(0, i64::from) * SECOND;
            }
            subviewer_look(line, &mut look);
        } else if line.is_empty() {
        } else if let Some(cue) = cues.last_mut().filter(|_| is_open) {
            cue.2.push(line);
        } else if !line.starts_with('*') && !cues.is_empty() {
            input.warn(i, WarningKind::UnknownLine);
        }
    }
    let read = |(start, end, text, look): (i64, Option<i64>, Vec<&str>, Look)| {
        let text = text.join("\n").replace("[br]", "\n").replace('|', "\n");
        let mut cue = marked(start, end, &text);
        for span in &mut cue.text {
            let own = &mut span.look;
            own.bold |= look.bold;
            own.italic |= look.italic;
            own.underline |= look.underline;
            own.color = own.color.or(look.color);
            own.font = own.font.take().or_else(|| look.font.clone());
        }
        cue
    };
    close(cues.into_iter().map(read).collect(), false)
}

/// Reads a line such as `[COLF]&HFFFFFF,[STYLE]bd,[SIZE]18,[FONT]Arial`.
fn subviewer_look(line: &str, look: &mut Look) {
    for setting in line.split(",[") {
        let Some((name, value)) = setting.trim_start_matches('[').split_once(']') else {
            continue;
        };
        let value = value.trim();
        match name {
            "COLF" => {
                let digits = value.trim_matches(['&', 'H', 'h']);
                if let Ok(color) = u32::from_str_radix(digits, 16) {
                    let [_, b, g, r] = color.to_be_bytes();
                    look.color = Some(Color::rgb(r, g, b));
                }
            }
            "STYLE" => {
                look.bold = value.contains('b');
                look.italic = value.contains('i');
                look.underline = value.contains('u');
            }
            "FONT" => look.font = Some(value.to_owned()).filter(|name| !name.is_empty()),
            _ => {}
        }
    }
}
