//! The formatting in SRT files: some HTML, and some tags of ASS. Also what
//! formats need that are made like HTML.

use crate::cue::{Align, Cue, Edge, Look, push, trim};
use crate::webvtt::text::entity as any_entity;
use crate::{Color, Span};

/// The size that ASS tags in SRT files refer to.
const HEIGHT: f64 = 288.0;
const WIDTH: f64 = 384.0;

/// Reads the text of a cue.
pub(crate) fn parse(text: &str) -> Cue {
    let mut cue = Cue::default();
    let mut spans: Vec<Span> = Vec::new();
    // The open tags, with what the text looked like before each.
    let mut open: Vec<(&'static str, Look)> = Vec::new();
    let mut look = Look::default();
    let mut rest = text;
    while let Some(at) = rest.find(['<', '{', '&']) {
        push(&mut spans, &rest[..at], &look);
        rest = &rest[at..];
        let used = match rest.as_bytes()[0] {
            b'<' => html_tag(rest, &mut look, &mut open, &mut spans),
            b'{' => ass_tags(rest, &mut look, &mut cue),
            _ => entity(rest).map(|(character, length)| {
                push(&mut spans, character, &look);
                length
            }),
        };
        let used = used.unwrap_or_else(|| {
            push(&mut spans, &rest[..1], &look);
            1
        });
        rest = &rest[used..];
    }
    push(&mut spans, rest, &look);
    trim(&mut spans);
    cue.text = spans;
    cue
}

fn entity(text: &str) -> Option<(&'static str, usize)> {
    let entities = [
        ("&amp;", "&"),
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&nbsp;", "\u{a0}"),
        ("&quot;", "\""),
    ];
    let found = entities.iter().find(|(name, _)| text.starts_with(name))?;
    Some((found.1, found.0.len()))
}

/// Reads a tag in angle brackets, and returns its length. `None` if it is just
/// text.
fn html_tag(
    text: &str,
    look: &mut Look,
    open: &mut Vec<(&'static str, Look)>,
    spans: &mut Vec<Span>,
) -> Option<usize> {
    // A tag does not go on forever, and a second `<` starts another.
    let end = text[1..].find(['>', '<'])? + 1;
    let inside = text[1..end].trim_end();
    if text.as_bytes()[end] != b'>' || text[..end].contains('\n') {
        return None;
    }
    let (is_end, inside) = match inside.strip_prefix('/') {
        Some(inside) => (true, inside.trim_start()),
        None => (false, inside.trim_end_matches('/')),
    };
    let name_end = inside
        .find(|c: char| !c.is_ascii_alphanumeric())
        .unwrap_or(inside.len());
    let (name, attributes) = inside.split_at(name_end);
    let name = ["b", "i", "u", "s", "font", "br"]
        .into_iter()
        .find(|known| name.eq_ignore_ascii_case(known))?;
    if name == "br" {
        push(spans, "\n", look);
        return Some(end + 1);
    }
    if is_end {
        // Tags are often closed in the wrong order, so only this one ends.
        if let Some(at) = open.iter().rposition(|(open, _)| *open == name) {
            let (_, before) = open.remove(at);
            // Later tags remember what this one had changed.
            for (_, later) in &mut open[at..] {
                restore(name, later, &before);
            }
            restore(name, look, &before);
        }
        return Some(end + 1);
    }
    if open.len() < 64 {
        open.push((name, look.clone()));
    }
    match name {
        "b" => look.bold = true,
        "i" => look.italic = true,
        "u" => look.underline = true,
        "s" => look.strike_out = true,
        _ => font(attributes, look),
    }
    Some(end + 1)
}

fn restore(name: &str, look: &mut Look, before: &Look) {
    match name {
        "b" => look.bold = before.bold,
        "i" => look.italic = before.italic,
        "u" => look.underline = before.underline,
        "s" => look.strike_out = before.strike_out,
        _ => {
            look.color = before.color;
            look.font.clone_from(&before.font);
            look.size = before.size;
        }
    }
}

fn font(mut attributes: &str, look: &mut Look) {
    while let Some((name, rest)) = attributes.split_once('=') {
        let rest = rest.trim_start();
        let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''));
        let (value, rest) = match quote {
            Some(quote) => rest[1..].split_once(quote).unwrap_or((&rest[1..], "")),
            None => rest.split_once(' ').unwrap_or((rest, "")),
        };
        attributes = rest;
        match name.trim().to_ascii_lowercase().as_str() {
            "color" => look.color = Color::parse(value).or(look.color),
            "face" if !value.trim().is_empty() => look.font = Some(value.trim().to_owned()),
            "size" => {
                // Small numbers are the sizes of HTML, which mean nothing here.
                let size = value.trim().trim_end_matches("px").parse::<f64>().ok();
                let size = size.filter(|size| (8.0..=HEIGHT).contains(size));
                look.size = size.map(|size| size / HEIGHT).or(look.size);
            }
            _ => {}
        }
    }
}

/// Reads tags in braces, and returns their length.
fn ass_tags(text: &str, look: &mut Look, cue: &mut Cue) -> Option<usize> {
    if !text.starts_with("{\\") {
        return None;
    }
    let end = text.bytes().take(400).position(|byte| byte == b'}')?;
    for tag in text[2..end].split('\\') {
        let tag = tag.trim();
        let after = |name: &str| tag.strip_prefix(name).map(str::trim);
        let flag = |value: &str| value.parse::<u16>().ok().map(|value| value > 0);
        if let Some(value) = after("an") {
            if let Ok(number @ 1..=9) = value.parse::<u8>() {
                cue.place.align =
                    [Align::Left, Align::Center, Align::Right][usize::from((number - 1) % 3)];
                cue.place.edge =
                    [Edge::Bottom, Edge::Middle, Edge::Top][usize::from((number - 1) / 3)];
            }
        } else if let Some(value) = after("pos(") {
            position(value.trim_end_matches(')'), cue);
        } else if let Some(name) = after("fn") {
            look.font = Some(name.to_owned()).filter(|name| !name.is_empty());
        } else if let Some(value) = after("fs") {
            if let Ok(size) = value.parse::<f64>() {
                look.size = Some(size / HEIGHT).filter(|size| (0.001..=1.0).contains(size));
            }
        } else if let Some(value) = after("1c").or_else(|| after("c")) {
            if value.is_empty() || value.starts_with('&') {
                let digits = value.trim_matches(['&', 'H', 'h']);
                let color = u32::from_str_radix(digits, 16).ok();
                look.color = color.map(|color| {
                    let [_, b, g, r] = color.to_be_bytes();
                    Color::rgb(r, g, b)
                });
            }
        } else if let Some(value) = after("b") {
            look.bold = flag(value).unwrap_or(look.bold);
        } else if let Some(value) = after("i") {
            look.italic = flag(value).unwrap_or(look.italic);
        } else if let Some(value) = after("u") {
            look.underline = flag(value).unwrap_or(look.underline);
        } else if let Some(value) = after("s") {
            look.strike_out = flag(value).unwrap_or(look.strike_out);
        } else if tag == "r" {
            *look = Look::default();
        }
    }
    Some(end + 1)
}

fn position(values: &str, cue: &mut Cue) {
    let number = |text: &str| text.trim().parse::<f64>().ok();
    let Some((x, y)) = values.split_once(',') else {
        return;
    };
    let (Some(x), Some(y)) = (number(x), number(y)) else {
        return;
    };
    let (x, y) = ((x / WIDTH).clamp(0.0, 1.0), (y / HEIGHT).clamp(0.0, 1.0));
    let half = x.min(1.0 - x);
    cue.place.y = Some(y);
    cue.place.area = Some(match cue.place.align {
        Align::Left => (x, 1.0),
        Align::Center => (x - half, x + half),
        Align::Right => (0.0, x),
    });
}

/// Finds an attribute of a tag, whose value can be in quotes.
pub(crate) fn attribute<'a>(mut attributes: &'a str, wanted: &str) -> Option<&'a str> {
    while let Some((name, rest)) = attributes.split_once('=') {
        let rest = rest.trim_start();
        let (value, rest) = match rest.as_bytes().first() {
            Some(b'"') => rest[1..].split_once('"').unwrap_or((&rest[1..], "")),
            Some(b'\'') => rest[1..].split_once('\'').unwrap_or((&rest[1..], "")),
            _ => rest.split_once(char::is_whitespace).unwrap_or((rest, "")),
        };
        if name.trim().eq_ignore_ascii_case(wanted) {
            return Some(value);
        }
        attributes = rest;
    }
    None
}

/// Collects text the way HTML does: white space is a single space, and only
/// tags start a new line.
#[derive(Default)]
pub(crate) struct Flow {
    spans: Vec<Span>,
    look: Look,
    open: Vec<(&'static str, Look)>,
    /// Whether another space would be too much.
    is_after_space: bool,
    has_words: bool,
}

impl Flow {
    /// Adds what is in between of tags.
    pub fn words(&mut self, text: &str) {
        self.has_words |= !text.trim().is_empty();
        let mut buffer = [0; 4];
        let mut at = 0;
        while let Some(mut character) = text[at..].chars().next() {
            let rest = &text[at..];
            at += character.len_utf8();
            if character == '&' {
                if let Some((found, length)) = any_entity(rest) {
                    character = found;
                    at += length - 1;
                } else if rest.starts_with("&nbsp") {
                    character = '\u{a0}';
                    at += 4;
                }
            }
            let is_space = matches!(character, ' ' | '\t' | '\r' | '\n');
            if is_space {
                if self.is_after_space {
                    continue;
                }
                character = ' ';
            }
            self.is_after_space = is_space;
            push(
                &mut self.spans,
                character.encode_utf8(&mut buffer),
                &self.look,
            );
        }
    }

    /// Reads a tag without its brackets. Unknown ones do nothing.
    pub fn tag(&mut self, tag: &str) {
        let tag = tag.replace(['\n', '\r'], " ");
        let tag = format!("<{}>", tag.trim_start());
        html_tag(&tag, &mut self.look, &mut self.open, &mut self.spans);
        if tag
            .get(1..3)
            .is_some_and(|name| name.eq_ignore_ascii_case("br"))
        {
            self.is_after_space = true;
        }
    }

    /// Whether there was anything except for tags, even if it is invisible.
    pub fn has_words(&self) -> bool {
        self.has_words
    }

    pub fn finish(mut self) -> Vec<Span> {
        // Spaces at the end of lines matter when they are not on the left.
        for i in 0..self.spans.len() {
            let ends = self
                .spans
                .get(i + 1)
                .is_some_and(|next| next.text.starts_with('\n'));
            let text = &mut self.spans[i].text;
            *text = text.replace(" \n", "\n");
            if ends && text.ends_with(' ') {
                text.pop();
            }
        }
        self.spans.retain(|span| !span.text.is_empty());
        self.spans
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn looks(text: &str) -> Vec<(String, Look)> {
        let cue = parse(text);
        cue.text.into_iter().map(|s| (s.text, s.look)).collect()
    }

    #[test]
    fn html() {
        let bold = Look {
            bold: true,
            ..Look::default()
        };
        let italic = Look {
            italic: true,
            ..Look::default()
        };
        let both = Look {
            bold: true,
            italic: true,
            ..Look::default()
        };
        // Closed in the wrong order.
        assert_eq!(
            looks("<b>a<I>b</b>c</i>"),
            [
                ("a".to_owned(), bold),
                ("b".to_owned(), both),
                ("c".to_owned(), italic)
            ]
        );
    }

    #[test]
    fn fonts() {
        let found =
            looks("<font color=\"#ff0000\" face='Calypso Sans'>a<font color=lime>b</font></font>c");
        assert_eq!(found[0].1.color, Some(Color::rgb(255, 0, 0)));
        assert_eq!(found[0].1.font.as_deref(), Some("Calypso Sans"));
        assert_eq!(found[1].1.color, Some(Color::rgb(0, 255, 0)));
        assert_eq!(found[1].1.font.as_deref(), Some("Calypso Sans"));
        assert_eq!(found[2].1, Look::default());
    }

    #[test]
    fn text_that_looks_like_tags() {
        for text in [
            "I <3 you",
            "a < b > c",
            "<Whiplash>",
            "{note}",
            "R&D",
            "<b",
            "{\\an8",
            "<é>",
        ] {
            assert_eq!(parse(text).plain_text(), text);
        }
        assert_eq!(parse("R&amp;D &lt;3").plain_text(), "R&D <3");
    }

    #[test]
    fn ass() {
        let cue = parse("{\\an8\\i1}Up{\\i0} there");
        assert_eq!(cue.plain_text(), "Up there");
        assert_eq!(
            (cue.place.edge, cue.place.align),
            (Edge::Top, Align::Center)
        );
        assert!(cue.text[0].look.italic && !cue.text[1].look.italic);
        let cue = parse("{\\an7\\pos(96,72)\\c&H0000FF&}a");
        assert_eq!(cue.place.area, Some((0.25, 1.0)));
        assert_eq!(cue.place.y, Some(0.25));
        assert_eq!(cue.text[0].look.color, Some(Color::rgb(255, 0, 0)));
    }
}
