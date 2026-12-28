//! Text on a screen that is divided into places for letters, as in captions and
//! Teletext.

use crate::cue::{Align, Cue, Edge, Look, Place, push};
use crate::{Color, Span};

/// How a letter looks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Pen {
    pub italic: bool,
    pub underline: bool,
    pub color: Color,
    pub background: Color,
    /// Height as a part of that of the video.
    pub size: f64,
}

pub(crate) const WHITE: Color = Color::rgb(255, 255, 255);
pub(crate) const BLACK: Color = Color::rgb(0, 0, 0);

pub(crate) const PEN: Pen = Pen {
    italic: false,
    underline: false,
    color: WHITE,
    background: BLACK,
    size: 0.0,
};

impl Pen {
    /// White on black is what all text is unless they say something else,
    /// so that is left to the player. So is the background of text without one,
    /// because it needs an outline then.
    pub fn look(&self) -> Look {
        Look {
            italic: self.italic,
            underline: self.underline,
            color: Some(self.color).filter(|&color| color != WHITE),
            background: Some(self.background).filter(|color| color.a > 0 && *color != BLACK),
            size: Some(self.size),
            ..Look::default()
        }
    }
}

/// A place for a letter. Without one, the video can be seen.
pub(crate) type Cell = Option<(char, Pen)>;
pub(crate) type Row = Vec<Cell>;

/// Writes to a place in a row that may not be there yet.
pub(crate) fn put(row: &mut Row, column: usize, cell: Cell) {
    if row.len() <= column {
        row.resize(column + 1, None);
    }
    row[column] = cell;
}

/// The first column of a row that has text, and the one after the last.
pub(crate) fn extent(row: &Row) -> Option<(usize, usize)> {
    let is_text = |cell: &Cell| cell.is_some_and(|(letter, _)| !letter.is_whitespace());
    let start = row.iter().position(is_text)?;
    let end = row.iter().rposition(is_text)?;
    Some((start, end + 1))
}

/// The text of some rows. Those that begin after the column `indent` get spaces
/// in front.
pub(crate) fn text(rows: &[Row], indent: Option<usize>) -> Vec<Span> {
    let mut spans = Vec::new();
    let mut look = Look::default();
    for (i, row) in rows.iter().enumerate() {
        if i > 0 {
            push(&mut spans, "\n", &look);
        }
        let Some((start, end)) = extent(row) else {
            continue;
        };
        for (column, cell) in row[..end].iter().enumerate().skip(start) {
            let (letter, pen) = cell.unwrap_or((' ', PEN));
            look = pen.look();
            if column == start {
                let spaces = start - indent.unwrap_or(start).min(start);
                let look = Look {
                    underline: false,
                    ..look.clone()
                };
                push(&mut spans, &"\u{a0}".repeat(spaces), &look);
            }
            push(&mut spans, letter.encode_utf8(&mut [0; 4]), &look);
        }
    }
    spans
}

/// Text at a position from 0 to 1. Lines are not to be broken, so the area for
/// them is as wide as it can be.
pub(crate) fn cue(text: Vec<Span>, align: Align, x: f64, edge: Edge, y: f64) -> Cue {
    let x = x.clamp(0.0, 1.0);
    let area = match align {
        Align::Left => (x, 1.0),
        Align::Center => (x - x.min(1.0 - x), x + x.min(1.0 - x)),
        Align::Right => (0.0, x),
    };
    let place = Place {
        align,
        edge,
        y: Some(y.clamp(0.0, 1.0)),
        area: Some(area),
        ..Place::default()
    };
    Cue {
        place,
        text,
        ..Cue::default()
    }
}

/// Finds out how lines were meant to be aligned, because another font has letters
/// of other widths. Gives that and the position it applies to. The lines are given
/// by where they start and end. `tolerance` is how far their middle can be off,
/// and `half` the middle of the screen.
pub(crate) fn alignment(lines: &[(f64, f64)], half: f64, tolerance: f64) -> (Align, f64) {
    let left = lines
        .iter()
        .map(|line| line.0)
        .fold(f64::INFINITY, f64::min);
    let right = lines.iter().map(|line| line.1).fold(0.0, f64::max);
    let is_centered = |middle: f64| {
        let distance = |line: &(f64, f64)| (line.0 + line.1) / 2.0 - middle;
        lines.iter().all(|line| distance(line).abs() <= tolerance)
    };
    let middle = (left + right) / 2.0;
    if is_centered(half) {
        (Align::Center, half)
    } else if lines.iter().all(|line| line.0 == left) {
        (Align::Left, left)
    } else if is_centered(middle) {
        (Align::Center, middle)
    } else if lines.iter().all(|line| line.1 == right) {
        (Align::Right, right)
    } else {
        (Align::Left, left)
    }
}

/// The same for the text of some rows, which comes as with [`text`].
pub(crate) fn arrange(rows: &[Row], columns: usize) -> (Align, f64, Vec<Span>) {
    let lines = rows.iter().filter_map(extent);
    let lines: Vec<_> = lines
        .map(|(start, end)| (start as f64, end as f64))
        .collect();
    let (align, column) = alignment(&lines, columns as f64 / 2.0, 1.0);
    let indent = (align == Align::Left).then_some(column as usize);
    (align, column, text(rows, indent))
}

/// Goes through the rows that have text. Those without a gap between them belong
/// together. Each group comes with the number of its first row.
pub(crate) fn groups(rows: &[Row]) -> impl Iterator<Item = (usize, &[Row])> {
    let mut at = 0;
    std::iter::from_fn(move || {
        let is_text = |row: &Row| extent(row).is_some();
        at += rows[at..].iter().position(is_text)?;
        let count = rows[at..].iter().position(|row| !is_text(row));
        let first = at;
        at += count.unwrap_or(rows.len() - at);
        Some((first, &rows[first..at]))
    })
}
