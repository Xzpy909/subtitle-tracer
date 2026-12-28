//! The text of cues.

use super::css::{Element, Rule};
use super::entities::html_entity;
use crate::Color;
use crate::cue::{Look, Span, push};

/// Classes with a meaning of their own, and with `bg_` also for the background.
const COLORS: [(&str, Color); 8] = [
    ("white", Color::rgb(255, 255, 255)),
    ("lime", Color::rgb(0, 255, 0)),
    ("cyan", Color::rgb(0, 255, 255)),
    ("red", Color::rgb(255, 0, 0)),
    ("yellow", Color::rgb(255, 255, 0)),
    ("magenta", Color::rgb(255, 0, 255)),
    ("blue", Color::rgb(0, 0, 255)),
    ("black", Color::rgb(0, 0, 0)),
];

const TAGS: [&str; 8] = ["c", "i", "b", "u", "ruby", "rt", "v", "lang"];

pub(super) fn parse(text: &str, rules: &[Rule], id: &str) -> Vec<Span> {
    let mut spans = Vec::new();
    let mut look = Look::default();
    let whole = Element {
        id,
        ..Element::default()
    };
    for rule in rules {
        rule.apply(&whole, &mut look);
    }
    // The open tags, with the look outside of each.
    let mut open: Vec<(&str, Look)> = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find(['<', '&']) {
        push(&mut spans, &rest[..at], &look);
        rest = &rest[at..];
        if rest.starts_with('&') {
            let (character, length) = html_entity(rest).unwrap_or(('&', 1));
            push(&mut spans, character.encode_utf8(&mut [0; 4]), &look);
            rest = &rest[length..];
            continue;
        }
        let (tag, after) = rest[1..].split_once('>').unwrap_or((&rest[1..], ""));
        rest = after;
        if let Some(name) = tag.strip_prefix('/') {
            let is_last = |open: &[(&str, Look)]| open.last().is_some_and(|last| last.0 == name);
            // `rt` ends together with `ruby`.
            if name == "ruby" && open.last().is_some_and(|last| last.0 == "rt") {
                push(&mut spans, ")", &look);
                look = open.pop().map_or(look, |(_, look)| look);
            }
            if is_last(&open) {
                if name == "rt" {
                    push(&mut spans, ")", &look);
                }
                look = open.pop().map_or(look, |(_, look)| look);
            }
            continue;
        }
        let Some(element) = element(tag) else {
            continue;
        };
        // Readings have no place above the text yet.
        let is_reading = element.tag == "rt";
        if is_reading && open.last().is_none_or(|last| last.0 != "ruby") || open.len() >= 64 {
            continue;
        }
        open.push((element.tag, look.clone()));
        restyle(&element, rules, &mut look);
        if is_reading {
            push(&mut spans, "(", &look);
        }
    }
    push(&mut spans, rest, &look);
    // A reading can stay open because of another tag in it.
    for _ in open.iter().filter(|tag| tag.0 == "rt") {
        push(&mut spans, ")", &look);
    }
    spans
}

/// Reads a start tag. `None` for times and unknown tags.
fn element(tag: &str) -> Option<Element<'_>> {
    let (name, annotation) = tag.split_once([' ', '\t', '\n']).unwrap_or((tag, ""));
    let mut parts = name.split('.');
    let name = parts.next()?;
    TAGS.contains(&name).then(|| Element {
        tag: name,
        classes: parts.filter(|class| !class.is_empty()).collect(),
        annotation: annotation.trim(),
        id: "",
    })
}

fn restyle(element: &Element, rules: &[Rule], look: &mut Look) {
    match element.tag {
        "b" => look.bold = true,
        "i" => look.italic = true,
        "u" => look.underline = true,
        _ => {}
    }
    for class in &element.classes {
        let (name, target) = match class.strip_prefix("bg_") {
            Some(name) => (name, &mut look.background),
            None => (*class, &mut look.color),
        };
        if let Some((_, color)) = COLORS.iter().find(|color| color.0 == name) {
            *target = Some(*color);
        }
    }
    for rule in rules {
        rule.apply(element, look);
    }
}

/// Reads a character reference that XML has too, and tells its length.
pub(crate) fn entity(text: &str) -> Option<(char, usize)> {
    let end = text.bytes().take(12).position(|byte| byte == b';')?;
    let name = &text[1..end];
    let character = match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "nbsp" => '\u{a0}',
        "lrm" => '\u{200e}',
        "rlm" => '\u{200f}',
        "quot" => '"',
        "apos" => '\'',
        _ => {
            let number = name.strip_prefix('#')?;
            let code = match number.strip_prefix(['x', 'X']) {
                Some(digits) => u32::from_str_radix(digits, 16),
                None => number.parse(),
            };
            char::from_u32(code.ok()?).filter(|character| *character != '\0')?
        }
    };
    Some((character, end + 1))
}

/// Whether the first letter with a direction is Hebrew, Arabic or similar.
pub(super) fn is_right_to_left(spans: &[Span]) -> bool {
    let is_right = |c: &char| matches!(c, '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{feff}' | '\u{200f}');
    let mut characters = spans.iter().flat_map(|span| span.text.chars());
    characters
        .find(|c| c.is_alphabetic() || matches!(c, '\u{200e}' | '\u{200f}'))
        .is_some_and(|c| is_right(&c))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(text: &str) -> String {
        let spans = parse(text, &[], "");
        spans.into_iter().map(|span| span.text).collect()
    }

    #[test]
    fn tags() {
        let spans = parse("<v.lime Calypso>a<b>b</b></v><c.bg_red>c", &[], "");
        assert_eq!(spans[0].look.color, Some(COLORS[1].1));
        assert!(spans[1].look.bold && spans[1].look.color == Some(COLORS[1].1));
        assert_eq!(spans[2].look.background, Some(COLORS[3].1));
        assert_eq!(spans[2].look.color, None);
        // Only the innermost tag can be closed.
        let spans = parse("<b><i>a</b>b", &[], "");
        assert_eq!(spans.len(), 1);
    }

    #[test]
    fn special_characters() {
        assert_eq!(
            plain("a &lt;b&gt; &amp;&#65;&#x42; &x; & <00:01.000>c<x>d"),
            "a <b> &AB &x; & cd"
        );
        assert_eq!(plain("a<b"), "a");
        assert_eq!(
            plain("<ruby>月<rt>つき</rt>火<rt>ひ</ruby>"),
            "月(つき)火(ひ)"
        );
        assert_eq!(plain("<ruby>月<rt><b>つき</rt></ruby>"), "月(つき)");
        assert_eq!(plain("caf&eacute; &copy &hellip;"), "café © …");
    }
}
