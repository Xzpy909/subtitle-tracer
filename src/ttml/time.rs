//! The times of TTML.

use crate::scan::{SECOND, Scan};
use crate::xml::Element;

/// How a document counts time.
#[derive(Debug)]
pub(super) struct Clock {
    /// Pictures per second in the numbers.
    nominal: f64,
    /// Pictures per second in reality.
    pub rate: f64,
    parts: f64,
    ticks: f64,
    /// Whether the time is that of a tape, which only counts pictures.
    is_smpte: bool,
    drop: Drop,
    /// The time at which the video starts.
    pub start: i64,
    /// Whether the document leaves the number of pictures open.
    pub is_guess: bool,
}

#[derive(Debug, PartialEq)]
enum Drop {
    None,
    Ntsc,
    Pal,
}

impl Clock {
    pub fn new(root: &Element, video_rate: Option<f64>) -> Clock {
        let is_rate = |rate: &f64| (1.0..=1000.0).contains(rate);
        let number = |name| {
            let value = root.get(name)?.trim().parse::<f64>().ok();
            value.filter(|value| (0.001..=1e10).contains(value))
        };
        let given = number("frameRate").filter(is_rate);
        let multiplier = root.get("frameRateMultiplier").and_then(|text| {
            let mut numbers = text.split([' ', ':']).filter_map(|n| n.parse::<f64>().ok());
            let value = numbers.next()? / numbers.next().unwrap_or(1.0);
            Some(value).filter(|value| (0.1..=10.0).contains(value))
        });
        let (nominal, rate) = match (given, video_rate.filter(is_rate)) {
            (None, Some(rate)) => (rate.round(), rate),
            _ => {
                let nominal = given.unwrap_or(30.0);
                (nominal, nominal * multiplier.unwrap_or(1.0))
            }
        };
        let parts = number("subFrameRate").unwrap_or(1.0);
        let mut clock = Clock {
            nominal,
            rate,
            parts,
            ticks: number("tickRate").unwrap_or(given.map_or(1.0, |rate| rate * parts)),
            is_smpte: root.get("timeBase") == Some("smpte"),
            drop: match root.get("dropMode") {
                Some("dropNTSC") => Drop::Ntsc,
                Some("dropPAL") => Drop::Pal,
                _ => Drop::None,
            },
            start: 0,
            is_guess: given.is_none() && video_rate.is_none(),
        };
        if clock.is_smpte
            && let Some(start) = root.find(&["documentStartOfProgramme"])
        {
            clock.start = clock.time(&start.text()).unwrap_or(0);
        }
        clock
    }

    /// Reads a time, in nanoseconds.
    pub fn time(&self, text: &str) -> Option<i64> {
        let text = text.trim();
        let mut scan = Scan(text);
        let Some(seconds) = scan.clock() else {
            return self.offset(text);
        };
        let whole = (seconds / SECOND) as f64;
        let mut pictures = 0.0;
        if scan.text(".").is_some() {
            let digits = scan.all_digits()?;
            let part = format!("0.{digits}").parse::<f64>().ok()?;
            if !self.is_smpte && scan.0.is_empty() {
                return Some(seconds + nanoseconds(part));
            }
            pictures = part * self.nominal;
        } else if scan.one_of(":;").is_some() {
            pictures = scan.number()? as f64;
            if scan.text(".").is_some() {
                pictures += scan.number()? as f64 / self.parts;
            }
        }
        if !scan.0.is_empty() {
            return None;
        }
        if !self.is_smpte {
            return Some(nanoseconds(whole + pictures / self.rate));
        }
        let minutes = (seconds / SECOND / 60) as f64;
        let dropped = match self.drop {
            Drop::None => 0.0,
            Drop::Ntsc => 2.0 * (minutes - (minutes / 10.0).floor()),
            Drop::Pal => 4.0 * ((minutes / 2.0).floor() - (minutes / 20.0).floor()),
        };
        let count = whole * self.nominal + pictures - dropped;
        Some(nanoseconds(count / self.rate))
    }

    /// Reads a number with its unit.
    fn offset(&self, text: &str) -> Option<i64> {
        let end = text.find(|c: char| !c.is_ascii_digit() && c != '.')?;
        let (number, unit) = text.split_at(end);
        let number = number.parse::<f64>().ok()?;
        Some(nanoseconds(match unit {
            "h" => number * 3600.0,
            "m" => number * 60.0,
            "s" => number,
            "ms" => number / 1000.0,
            "f" => number / self.rate,
            "t" => number / self.ticks,
            _ => return None,
        }))
    }
}

fn nanoseconds(seconds: f64) -> i64 {
    (seconds * SECOND as f64).round() as i64
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml;

    fn times(attributes: &str, texts: &[&str]) -> Vec<Option<i64>> {
        let text = format!("<tt {attributes}/>");
        let root = xml::parse(&text);
        let clock = Clock::new(root.find(&["tt"]).unwrap(), None);
        let times = texts.iter().map(|text| clock.time(text));
        times.map(|time| Some(time? / 1_000_000)).collect()
    }

    #[test]
    fn units() {
        let texts = [
            "00:01:02.5",
            "01:00:00:15",
            "1.5h",
            "2m",
            "3s",
            "40ms",
            "15f",
            "7t",
        ];
        let expected = [62_500, 3_600_500, 5_400_000, 120_000, 3000, 40, 500, 233];
        assert_eq!(times("frameRate='30'", &texts), expected.map(Some));
        let texts = [
            "",
            "1",
            "x",
            "00:01",
            "00:00:01x",
            "1.2.3s",
            "00:00:01.",
            "é",
        ];
        assert_eq!(times("", &texts), [None; 8]);
        assert_eq!(
            times("ttp:tickRate='10000000'", &["15000000t"]),
            [Some(1500)]
        );
        let ntsc = "frameRate='24' frameRateMultiplier='1000 1001'";
        assert_eq!(
            times(ntsc, &["00:00:01:12", "24f"]),
            [Some(1500), Some(1001)]
        );
    }

    #[test]
    fn tape() {
        let base = "timeBase='smpte' frameRate='30' frameRateMultiplier='1000 1001'";
        assert_eq!(times(base, &["01:00:00:00"]), [Some(3_603_600)]);
        let drop = format!("{base} dropMode='dropNTSC'");
        assert_eq!(times(&drop, &["01:00:00:00"]), [Some(3_599_996)]);
    }
}
