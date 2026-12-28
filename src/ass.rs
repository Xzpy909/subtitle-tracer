//! Writing cues as ASS.

use std::fmt::Write;

use crate::cue::{Align, Cue, Edge, Look};
use crate::{Color, Span};

/// Font size without another one, as a part of the height of the video.
pub(crate) const FONT_SIZE: f64 = 1.0 / 18.0;

/// Turns [`Cue`]s into ASS, in the form that Matroska files have: a header for
/// the track, and a packet for each cue.
///
/// With ass-tracer, the header goes to `Script::parse`, and each packet to
/// `Event::from_matroska` along with its time in milliseconds. To change how
/// ordinary subtitles look, change the styles `Default` and `Box` of that
/// script. `Box` is for text with a background.
#[derive(Clone, Copy, Debug)]
pub struct AssWriter {
    width: f64,
    height: f64,
}

impl AssWriter {
    /// Creates a writer for a video of this shape. The size only matters for
    /// how exact positions are.
    pub fn new(width: u32, height: u32) -> AssWriter {
        AssWriter {
            width: width.max(1).into(),
            height: height.max(1).into(),
        }
    }

    /// The header, up to the line before the first event.
    pub fn header(&self) -> String {
        let size = self.height * FONT_SIZE;
        let (outline, shadow) = (size / 20.0, size / 40.0);
        let (side, bottom) = (self.width / 20.0, self.height / 20.0);
        let style = |name, border_style, outline_color, outline, shadow| {
            format!(
                "Style: {name},Arial,{size:.2},&H00FFFFFF,&H00FFFFFF,{outline_color},&H80000000,\
                 0,0,0,0,100,100,0,0,{border_style},{outline:.2},{shadow:.2},2,\
                 {side:.0},{side:.0},{bottom:.0},1\n"
            )
        };
        format!(
            "[Script Info]\nScriptType: v4.00+\nPlayResX: {}\nPlayResY: {}\n\
             ScaledBorderAndShadow: yes\nWrapStyle: 0\n\n[V4+ Styles]\n\
             Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, \
             BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, \
             BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n\
             {}{}\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, \
             Effect, Text\n",
            self.width,
            self.height,
            style("Default", 1, "&H00000000", outline, shadow),
            style("Box", 3, "&H00000000", outline, 0.0),
        )
    }

    /// One cue. `order` has to be different for each cue of a track, and the
    /// same when the cue comes again after a seek.
    pub fn packet(&self, cue: &Cue, order: u32) -> String {
        format!("{order},{}", self.fields(cue))
    }

    /// A whole file. Cues without an end last until the next one, or for five
    /// seconds.
    pub fn script(&self, cues: &[Cue]) -> String {
        let mut script = self.header();
        for (i, cue) in cues.iter().enumerate() {
            let next = cues[i + 1..].iter().map(|next| next.start);
            let next = next.filter(|&start| start > cue.start).min();
            let limit = cue.start.saturating_add(5_000_000_000);
            let end = cue.end.or(next).unwrap_or(limit);
            let fields = self.fields(cue);
            let (layer, rest) = fields.split_once(',').unwrap_or(("0", ""));
            let _ = writeln!(
                script,
                "Dialogue: {layer},{},{},{rest}",
                time(cue.start),
                time(end)
            );
        }
        script
    }

    /// All fields except the order and the times.
    fn fields(&self, cue: &Cue) -> String {
        let place = &cue.place;
        let has_box = cue.text.iter().any(|span| span.look.background.is_some());
        let style = if has_box { "Box" } else { "Default" };
        // 0 stands for the margin of the style.
        let margin = |part: f64, whole: f64| (part * whole).round().max(1.0) as i64;
        let (mut left, mut right, mut vertical) = (0, 0, 0);
        if let Some((start, end)) = place.area {
            left = margin(start, self.width);
            right = margin(1.0 - end, self.width);
        }
        let mut tags = String::new();
        let column = match place.align {
            Align::Left => 1,
            Align::Center => 2,
            Align::Right => 3,
        };
        let row = match place.edge {
            Edge::Bottom => 0,
            Edge::Middle => 3,
            Edge::Top => 6,
        };
        if column + row != 2 {
            let _ = write!(tags, "\\an{}", column + row);
        }
        match (place.y, place.edge) {
            (None, _) => {}
            (Some(y), Edge::Top) => vertical = margin(y, self.height),
            (Some(y), Edge::Bottom) => vertical = margin(1.0 - y, self.height),
            // Margins do not matter to text in the middle.
            (Some(y), Edge::Middle) => {
                let (start, end) = place.area.unwrap_or((0.05, 0.95));
                let x = match place.align {
                    Align::Left => start,
                    Align::Center => (start + end) / 2.0,
                    Align::Right => end,
                };
                let _ = write!(tags, "\\pos({:.1},{:.1})", x * self.width, y * self.height);
            }
        }
        let text = self.text(&cue.text, tags, has_box);
        format!("0,{style},,{left},{right},{vertical},,{text}")
    }

    fn text(&self, spans: &[Span], mut tags: String, has_box: bool) -> String {
        let mut text = String::new();
        let mut last = Look::default();
        let mut last_box = None;
        for Span { text: words, look } in spans {
            self.change(&last, look, &mut tags);
            // The style has a box, so text without one has to say so.
            let background = look.background.unwrap_or(Color::from_rgba([0; 4]));
            if has_box && last_box != Some(background) {
                put_color(&mut tags, 3, background);
                last_box = Some(background);
            }
            if !tags.is_empty() {
                let _ = write!(text, "{{{tags}}}");
                tags.clear();
            }
            escape(words, &mut text);
            last = look.clone();
        }
        text
    }

    /// Writes the tags that turn one look into another, except for the box.
    fn change(&self, from: &Look, to: &Look, tags: &mut String) {
        for (name, from, to) in [
            ("b", from.bold, to.bold),
            ("i", from.italic, to.italic),
            ("u", from.underline, to.underline),
            ("s", from.strike_out, to.strike_out),
        ] {
            if from != to {
                let _ = write!(tags, "\\{name}{}", u8::from(to));
            }
        }
        if from.font != to.font {
            let name = to.font.as_deref().unwrap_or_default();
            let is_safe = |c: &char| !matches!(c, '\\' | '{' | '}' | '(' | ')') && !c.is_control();
            let name: String = name.chars().filter(is_safe).collect();
            let _ = write!(tags, "\\fn{name}");
        }
        if from.size != to.size {
            tags.push_str("\\fs");
            if let Some(size) = to.size {
                let _ = write!(tags, "{:.2}", size * self.height);
            }
        }
        if from.color != to.color {
            match to.color {
                Some(color) => put_color(tags, 1, color),
                None => tags.push_str("\\1c\\1a"),
            }
        }
    }
}

fn put_color(tags: &mut String, which: u8, Color { r, g, b, a }: Color) {
    let _ = write!(
        tags,
        "\\{which}c&H{b:02X}{g:02X}{r:02X}&\\{which}a&H{:02X}&",
        255 - a
    );
}

fn escape(words: &str, out: &mut String) {
    for character in words.chars() {
        match character {
            '\n' => out.push_str("\\N"),
            '\r' | '\0' => {}
            '\u{a0}' => out.push_str("\\h"),
            '{' => out.push_str("\\{"),
            '}' => out.push_str("\\}"),
            // ASS cannot write a backslash in front of some letters. The
            // character after it is invisible.
            '\\' => out.push_str("\\\u{2060}"),
            _ => out.push(character),
        }
    }
}

fn time(nanoseconds: i64) -> String {
    let hundredths = nanoseconds.max(0) / 10_000_000;
    let (seconds, rest) = (hundredths / 100, hundredths % 100);
    let (hours, minutes) = (seconds / 3600, seconds / 60 % 60);
    format!("{hours}:{minutes:02}:{:02}.{rest:02}", seconds % 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cue::Place;

    fn cue(text: &str, look: Look, place: Place) -> Cue {
        let text = text.to_owned();
        Cue {
            text: vec![Span { text, look }],
            place,
            ..Cue::default()
        }
    }

    #[test]
    fn escapes() {
        let writer = AssWriter::new(1000, 500);
        let cue = cue("a{b}\nC:\\New", Look::default(), Place::default());
        let expected = "7,0,Default,,0,0,0,,a\\{b\\}\\NC:\\\u{2060}New";
        assert_eq!(writer.packet(&cue, 7), expected);
    }

    #[test]
    fn places() {
        let writer = AssWriter::new(1000, 500);
        let mut place = Place {
            align: Align::Left,
            edge: Edge::Top,
            y: Some(0.1),
            area: Some((0.2, 0.7)),
            ..Place::default()
        };
        let packet = |place: &Place| writer.packet(&cue("a", Look::default(), place.clone()), 0);
        assert_eq!(packet(&place), "0,0,Default,,200,300,50,,{\\an7}a");
        place.edge = Edge::Bottom;
        assert_eq!(packet(&place), "0,0,Default,,200,300,450,,{\\an1}a");
        place.edge = Edge::Middle;
        let expected = "0,0,Default,,200,300,0,,{\\an4\\pos(200.0,50.0)}a";
        assert_eq!(packet(&place), expected);
    }

    #[test]
    fn looks() {
        let writer = AssWriter::new(1000, 500);
        let look = Look {
            bold: true,
            color: Some(Color::rgb(1, 2, 3)),
            background: Some(Color::from_rgba([255, 0, 0, 127])),
            size: Some(0.1),
            ..Look::default()
        };
        let mut cue = cue("a", look, Place::default());
        cue.text.push(Span {
            text: "b".to_owned(),
            look: Look::default(),
        });
        let expected = "0,0,Box,,0,0,0,,{\\b1\\fs50.00\\1c&H030201&\\1a&H00&\
                        \\3c&H0000FF&\\3a&H80&}a{\\b0\\fs\\1c\\1a\\3c&H000000&\\3a&HFF&}b";
        assert_eq!(writer.packet(&cue, 0), expected);
    }
}
