//! Taking a line apart from its start.

/// What is left of a line. Everything here returns `None` if something else
/// comes next, and it can then be tried in another way with a copy.
#[derive(Clone, Copy)]
pub(crate) struct Scan<'a>(pub &'a str);

impl<'a> Scan<'a> {
    /// Takes a character that is one of these.
    pub fn one_of(&mut self, characters: &str) -> Option<char> {
        let next = self.0.chars().next().filter(|&c| characters.contains(c))?;
        self.0 = &self.0[next.len_utf8()..];
        Some(next)
    }

    pub fn text(&mut self, text: &str) -> Option<()> {
        self.0 = self.0.strip_prefix(text)?;
        Some(())
    }

    pub fn spaces(&mut self) -> &mut Self {
        self.0 = self.0.trim_start_matches([' ', '\t']);
        self
    }

    /// Takes the digits of a number.
    pub fn digits(&mut self) -> Option<&'a str> {
        let is_other = |c: char| !c.is_ascii_digit();
        let end = self.0.find(is_other).unwrap_or(self.0.len());
        let (digits, rest) = self.0.split_at(end);
        self.0 = rest;
        (1..=9).contains(&end).then_some(digits)
    }

    pub fn number(&mut self) -> Option<i64> {
        self.digits()?.parse().ok()
    }

    /// Takes digits as the part of a second after the point.
    pub fn fraction(&mut self) -> Option<i64> {
        let digits = self.digits()?;
        Some(digits.parse::<i64>().ok()? * 10i64.pow(9 - digits.len() as u32))
    }

    /// Takes `hours:minutes:seconds`, in nanoseconds.
    pub fn clock(&mut self) -> Option<i64> {
        let hours = self.number()?;
        self.text(":")?;
        let minutes = self.number()?;
        self.text(":")?;
        let seconds = self.number()?;
        Some(((hours * 60 + minutes) * 60 + seconds) * SECOND)
    }

    /// The same with a point or comma and a part of a second.
    pub fn exact_clock(&mut self) -> Option<i64> {
        let seconds = self.clock()?;
        self.one_of(".,")?;
        Some(seconds + self.fraction()?)
    }
}

/// In nanoseconds.
pub(crate) const SECOND: i64 = 1_000_000_000;
