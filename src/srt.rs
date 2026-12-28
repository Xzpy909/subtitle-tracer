//! SubRip.

use crate::cue::Cue;
use crate::file::{Warning, WarningKind, lines};
use crate::markup;
use crate::scan::whole_seconds;

pub(crate) fn is_srt(text: &str) -> bool {
    lines(text).any(|line| timing(line).is_some())
}

pub(crate) fn parse(text: &str, warnings: &mut Vec<Warning>) -> Vec<Cue> {
    let lines: Vec<&str> = lines(text).collect();
    let timings = lines.iter().enumerate();
    let timings: Vec<_> = timings
        .filter_map(|(i, line)| Some((i, timing(line)?)))
        .collect();
    let number = |i: usize| {
        let line = lines.get(i)?.trim();
        let is_number = !line.is_empty() && line.bytes().all(|byte| byte.is_ascii_digit());
        is_number.then(|| line.to_owned())
    };
    let mut warn = |line: usize, kind| {
        warnings.push(Warning {
            line: line + 1,
            kind,
        });
    };

    let first = timings.first().map_or(lines.len(), |(line, _)| *line);
    for (i, line) in lines[..first].iter().enumerate() {
        if !line.trim().is_empty() && !(i + 1 == first && number(i).is_some()) {
            warn(i, WarningKind::UnknownLine);
        }
    }
    let mut cues = Vec::new();
    for (at, &(line, (start, end))) in timings.iter().enumerate() {
        let mut last = timings.get(at + 1).map_or(lines.len(), |(next, _)| *next);
        // The number of the next cue is not text.
        if last < lines.len() && last > line + 1 && number(last - 1).is_some() {
            last -= 1;
        }
        if end < start {
            warn(line, WarningKind::BadTime);
            continue;
        }
        let mut cue = cue(&lines[line + 1..last].join("\n"));
        cue.start = start;
        cue.end = Some(end);
        cue.id = line.checked_sub(1).and_then(number);
        if !cue.is_empty() {
            cues.push(cue);
        }
    }
    cues
}

/// Reads the text of a cue, which is all that Matroska stores.
pub(crate) fn cue(text: &str) -> Cue {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    markup::parse(text.trim_end_matches('\0'))
}

/// Reads the line with the times. Coordinates after them are ignored, as in
/// most players.
fn timing(line: &str) -> Option<(i64, i64)> {
    let (start, rest) = line.split_once("-->")?;
    let end = rest.split_whitespace();
    // Some files have spaces inside of the times.
    let end: String = end
        .take_while(|part| !part.starts_with(['X', 'Y', 'x', 'y']))
        .collect();
    Some((time(start)?, time(&end)?))
}

fn time(text: &str) -> Option<i64> {
    let text: String = text.split_whitespace().collect();
    let (is_negative, text) = match text.strip_prefix('-') {
        Some(text) => (true, text),
        None => (false, text.as_str()),
    };
    let (whole, fraction) = text.split_once([',', '.']).unwrap_or((text, "0"));
    let number = |text: &str| {
        let is_number = (1..=9).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit());
        is_number.then(|| text.parse::<i64>().ok()).flatten()
    };
    let mut parts = whole.rsplit(':');
    let seconds = number(parts.next()?)?;
    let minutes = number(parts.next()?)?;
    let hours = parts.next().map_or(Some(0), number)?;
    if parts.next().is_some() {
        return None;
    }
    let scale = 10i64.pow(9 - fraction.len().min(9) as u32);
    let total = whole_seconds(hours * 3600 + minutes * 60 + seconds)? + number(fraction)? * scale;
    // Nothing is visible before the video starts.
    Some(if is_negative { 0 } else { total })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> (Vec<(i64, i64, String)>, Vec<Warning>) {
        let mut warnings = Vec::new();
        let cues = parse(text, &mut warnings);
        let short = |cue: Cue| {
            let end = cue.end.unwrap();
            (cue.start / 1_000_000, end / 1_000_000, cue.plain_text())
        };
        (cues.into_iter().map(short).collect(), warnings)
    }

    #[test]
    fn times() {
        assert_eq!(time("00:00:01,000"), Some(1_000_000_000));
        assert_eq!(time("1:02:03.5"), Some(3_723_500_000_000));
        assert_eq!(time("02:03,04"), Some(123_040_000_000));
        assert_eq!(time("00: 00: 01,000"), Some(1_000_000_000));
        assert_eq!(time("-00:00:01,000"), Some(0));
        for text in ["", "1", "a:b:c", "1:2:3:4", "00:00:01,", "00:00:+1,000"] {
            assert_eq!(time(text), None, "{text}");
        }
    }

    #[test]
    fn untidy_files() {
        let text = "1\r\n00:00:01,000 --> 00:00:02,000 X1:10 X2:20\r\nOne\r\n\r\nstill one\r\n\r\n\
                    2\r\n00:00:03,000 --> 00:00:04,000\r\nTwo\r\n3\r\n\
                    00:00:05,000 --> 00:00:06,000\r\n4\r\n\r\n00:00:07,000 --> 00:00:08,000\r\n42";
        let (cues, warnings) = read(text);
        let expected = [
            (1000, 2000, "One\n\nstill one"),
            (3000, 4000, "Two"),
            (5000, 6000, "4"),
            (7000, 8000, "42"),
        ];
        let expected = expected.map(|(start, end, text)| (start, end, text.to_owned()));
        assert_eq!(cues, expected);
        assert_eq!(warnings, []);
    }

    #[test]
    fn warns() {
        let text = "Made by nobody\n\n1\n00:00:02,000 --> 00:00:01,000\nOne\n";
        let (cues, warnings) = read(text);
        assert_eq!(cues, []);
        let expected = [
            Warning {
                line: 1,
                kind: WarningKind::UnknownLine,
            },
            Warning {
                line: 4,
                kind: WarningKind::BadTime,
            },
        ];
        assert_eq!(warnings, expected);
    }
}
