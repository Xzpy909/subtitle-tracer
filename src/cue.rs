//! Text subtitles.

use crate::Color;

/// A piece of text that is shown for some time.
///
/// Later versions can have more fields. To make one, start from the default:
///
/// ```
/// use subtitle_tracer::{AssWriter, Cue, Span};
///
/// let mut span = Span::default();
/// span.text = "Hello".to_owned();
/// span.look.italic = true;
/// let mut cue = Cue::default();
/// cue.end = Some(1_000_000_000);
/// cue.text.push(span);
///
/// let writer = AssWriter::new(1920, 1080);
/// assert_eq!(writer.packet(&cue, 0), r"0,0,Default,,0,0,0,,{\i1}Hello");
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct Cue {
    /// When it appears, in nanoseconds.
    pub start: i64,
    /// When it disappears, in nanoseconds. Without this, it stays until the next
    /// one.
    pub end: Option<i64>,
    /// The name or number that the file gives it.
    pub id: Option<String>,
    /// Where it goes.
    pub place: Place,
    /// The text, in pieces that look the same. Lines end with `\n`.
    pub text: Vec<Span>,
    /// The language, for files that have several. It is what the file says, such
    /// as `en-US`.
    pub language: Option<String>,
    /// Whether it is to be shown even if subtitles are off.
    pub is_forced: bool,
}

/// Text that looks the same.
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct Span {
    /// The characters, which can include line breaks.
    pub text: String,
    /// How to draw them.
    pub look: Look,
}

/// How text looks. What is `None` is up to the player.
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct Look {
    /// Whether it is bold.
    pub bold: bool,
    /// Whether it is slanted.
    pub italic: bool,
    /// Whether it is underlined.
    pub underline: bool,
    /// Whether it is struck out.
    pub strike_out: bool,
    /// Color of the letters.
    pub color: Option<Color>,
    /// Color of a box behind the text.
    pub background: Option<Color>,
    /// Name of the font family.
    pub font: Option<String>,
    /// Font size as a part of the height of the video.
    pub size: Option<f64>,
}

/// Where the text goes. Lengths are parts of the width or height of the video,
/// from 0 to 1, and positions are measured from the top left.
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct Place {
    /// The side of its area that lines touch.
    pub align: Align,
    /// The edge of the text that stays in place when there are more lines.
    pub edge: Edge,
    /// Where that edge is. Without this, it is near the edge of the picture.
    pub y: Option<f64>,
    /// Where the area for the text begins and ends from left to right. Longer
    /// lines are broken.
    pub area: Option<(f64, f64)>,
    /// The direction of the letters. If it is not the usual one, the other
    /// fields only tell where the text would go if it were.
    pub writing: Writing,
}

/// Where lines are in the area for the text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[allow(missing_docs)]
pub enum Align {
    Left,
    #[default]
    Center,
    Right,
}

/// An edge of the text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[allow(missing_docs)]
pub enum Edge {
    Top,
    Middle,
    #[default]
    Bottom,
}

/// In which direction text is written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Writing {
    /// In horizontal lines.
    #[default]
    Horizontal,
    /// From top to bottom, with the first line on the right.
    VerticalFromRight,
    /// From top to bottom, with the first line on the left.
    VerticalFromLeft,
}

impl Cue {
    /// The text without its looks.
    pub fn plain_text(&self) -> String {
        self.text.iter().map(|span| span.text.as_str()).collect()
    }

    /// Whether there is nothing to see.
    pub fn is_empty(&self) -> bool {
        self.text.iter().all(|span| span.text.trim().is_empty())
    }
}

/// Adds text to the last span if the look is the same.
pub(crate) fn push(spans: &mut Vec<Span>, text: &str, look: &Look) {
    match spans.last_mut() {
        _ if text.is_empty() => {}
        Some(last) if last.look == *look => last.text.push_str(text),
        _ => spans.push(Span {
            text: text.to_owned(),
            look: look.clone(),
        }),
    }
}

/// Removes white space from both ends.
pub(crate) fn trim(spans: &mut Vec<Span>) {
    while let Some(last) = spans.last_mut() {
        last.text.truncate(last.text.trim_end().len());
        if !last.text.is_empty() {
            break;
        }
        spans.pop();
    }
    while let Some(first) = spans.first_mut() {
        let start = first.text.len() - first.text.trim_start().len();
        first.text.drain(..start);
        if !first.text.is_empty() {
            break;
        }
        spans.remove(0);
    }
}

/// Removes spaces at the end of lines, which matter when lines are not on the
/// left.
pub(crate) fn trim_lines(spans: &mut Vec<Span>) {
    for i in 0..spans.len() {
        let next = spans.get(i + 1);
        let is_end = next.is_some_and(|next| next.text.starts_with('\n'));
        let text = &mut spans[i].text;
        if text.contains(" \n") {
            let (lines, last) = text.rsplit_once('\n').unwrap_or_default();
            let lines: String = lines
                .split('\n')
                .flat_map(|line| [line.trim_end_matches(' '), "\n"])
                .collect();
            *text = lines + last;
        }
        if is_end {
            text.truncate(text.trim_end_matches(' ').len());
        }
    }
    spans.retain(|span| !span.text.is_empty());
}
