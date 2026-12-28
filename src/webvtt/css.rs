//! The part of CSS that matters to cues.

use crate::ass::FONT_SIZE;
use crate::{Color, Look};

/// A selector with its declarations.
#[derive(Clone, Debug)]
pub(super) struct Rule {
    selector: Selector,
    changes: Vec<Change>,
    /// How specific the selector is.
    pub weight: (usize, usize, usize),
}

/// What is inside of `::cue(…)`. An empty one is for the whole cue.
#[derive(Clone, Debug, Default, PartialEq)]
struct Selector {
    tag: String,
    classes: Vec<String>,
    id: String,
    /// The name of a speaker or language.
    annotation: Option<String>,
}

#[derive(Clone, Debug)]
enum Change {
    Bold(bool),
    Italic(bool),
    Lines {
        underline: bool,
        strike_out: bool,
    },
    Color(Color),
    Background(Color),
    Font(String),
    /// In relation to the size around it.
    RelativeSize(f64),
    /// As a part of the height of the video.
    Size(f64),
}

/// A tag in the text of a cue, or the cue itself if it has no name.
#[derive(Debug, Default)]
pub(super) struct Element<'a> {
    pub tag: &'a str,
    pub classes: Vec<&'a str>,
    pub annotation: &'a str,
    pub id: &'a str,
}

impl Rule {
    /// Changes the look if the rule is for this element.
    pub fn apply(&self, element: &Element, look: &mut Look) {
        let selector = &self.selector;
        let is_whole = element.tag.is_empty();
        let has_class = |class: &String| element.classes.contains(&class.as_str());
        let is_match = (selector.tag.is_empty() || selector.tag == element.tag)
            && selector.classes.iter().all(has_class)
            && (selector.id.is_empty() || selector.id == element.id)
            && selector.annotation.as_deref().is_none_or(|wanted| wanted == element.annotation)
            // `::cue` is for the cue, and anything more for what is inside.
            && (*selector == Selector::default() || !selector.id.is_empty()) == is_whole;
        if !is_match {
            return;
        }
        for change in &self.changes {
            match change {
                Change::Bold(value) => look.bold = *value,
                Change::Italic(value) => look.italic = *value,
                Change::Lines {
                    underline,
                    strike_out,
                } => {
                    look.underline = *underline;
                    look.strike_out = *strike_out;
                }
                Change::Color(color) => look.color = Some(*color),
                Change::Background(color) => look.background = Some(*color),
                Change::Font(name) => look.font = Some(name.clone()),
                Change::RelativeSize(by) => {
                    let size = look.size.unwrap_or(FONT_SIZE) * by;
                    look.size = Some(size.clamp(0.001, 1.0));
                }
                Change::Size(size) => look.size = Some(size.clamp(0.001, 1.0)),
            }
        }
    }
}

pub(super) fn parse(text: &str, rules: &mut Vec<Rule>) {
    let text = without_comments(text);
    let mut rest = text.as_str();
    while let Some((selectors, after)) = rest.split_once('{') {
        let (declarations, after) = after.split_once('}').unwrap_or((after, ""));
        rest = after;
        let changes: Vec<Change> = declarations.split(';').filter_map(change).collect();
        if changes.is_empty() {
            continue;
        }
        for selector in split_list(selectors) {
            if let Some(selector) = Selector::parse(selector.trim()) {
                rules.push(Rule {
                    weight: (
                        usize::from(!selector.id.is_empty()),
                        selector.classes.len() + usize::from(selector.annotation.is_some()),
                        usize::from(!selector.tag.is_empty()),
                    ),
                    selector,
                    changes: changes.clone(),
                });
            }
            if rules.len() > super::MAX_RULES {
                return;
            }
        }
    }
}

fn without_comments(text: &str) -> String {
    let mut result = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("/*") {
        result.push_str(before);
        rest = after.split_once("*/").map_or("", |(_, rest)| rest);
    }
    result + rest
}

/// Splits at the commas outside of parentheses.
fn split_list(text: &str) -> Vec<&str> {
    let mut depth = 0;
    text.split(|character| {
        match character {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        character == ',' && depth == 0
    })
    .collect()
}

impl Selector {
    fn parse(text: &str) -> Option<Selector> {
        // Something may stand in front, usually `video`.
        let (_, inside) = text.split_once("::cue")?;
        if inside.is_empty() {
            return Some(Selector::default());
        }
        let mut rest = inside.strip_prefix('(')?.strip_suffix(')')?.trim();
        let mut selector = Selector::default();
        while !rest.is_empty() {
            if let Some(attribute) = rest.strip_prefix('[') {
                let (attribute, after) = attribute.split_once(']')?;
                let (name, value) = attribute.split_once('=')?;
                if !matches!(name.trim(), "voice" | "lang") {
                    return None;
                }
                let value = value.trim().trim_matches(['"', '\'']);
                selector.annotation = Some(value.to_owned());
                rest = after;
                continue;
            }
            let start = usize::from(rest.starts_with(['.', '#']));
            let (name, after) = name(&rest[start..]);
            // What is left are selectors for several elements and states.
            if name.is_empty() {
                return None;
            }
            match &rest[..start] {
                "." => selector.classes.push(name),
                "#" => selector.id = name,
                _ => selector.tag = name,
            }
            rest = after;
        }
        Some(selector)
    }
}

/// Takes a name, in which a backslash can stand before other characters.
fn name(text: &str) -> (String, &str) {
    let mut name = String::new();
    let mut characters = text.char_indices();
    while let Some((at, character)) = characters.next() {
        match character {
            '\\' => name.extend(characters.next().map(|(_, character)| character)),
            '-' | '_' => name.push(character),
            _ if character.is_alphanumeric() => name.push(character),
            _ => return (name, &text[at..]),
        }
    }
    (name, "")
}

fn change(declaration: &str) -> Option<Change> {
    let (name, value) = declaration.split_once(':')?;
    let value = value.trim().trim_end_matches("!important").trim_end();
    let lower = value.to_ascii_lowercase();
    Some(match name.trim().to_ascii_lowercase().as_str() {
        "color" => Change::Color(Color::parse(value)?),
        "background-color" | "background" => Change::Background(Color::parse(value)?),
        "font-style" => Change::Italic(matches!(lower.as_str(), "italic" | "oblique")),
        "font-weight" => Change::Bold(match lower.as_str() {
            "bold" | "bolder" => true,
            _ => lower.parse::<u16>().is_ok_and(|weight| weight >= 600),
        }),
        "text-decoration" | "text-decoration-line" => Change::Lines {
            underline: lower.contains("underline"),
            strike_out: lower.contains("line-through"),
        },
        "font-family" => {
            let first = value.split(',').next()?;
            let first = first.trim().trim_matches(['"', '\'']);
            let is_generic = matches!(
                first,
                "" | "serif" | "sans-serif" | "monospace" | "cursive" | "fantasy" | "system-ui"
            );
            Change::Font((!is_generic).then(|| first.to_owned())?)
        }
        "font-size" => {
            let number_end = lower.find(|c: char| !c.is_ascii_digit() && c != '.')?;
            let (number, unit) = lower.split_at(number_end);
            let number = number.parse::<f64>().ok().filter(|number| *number > 0.0)?;
            match unit {
                "%" => Change::RelativeSize(number / 100.0),
                "em" | "rem" => Change::RelativeSize(number),
                "vh" => Change::Size(number / 100.0),
                _ => return None,
            }
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selectors() {
        let selector = Selector::parse("video::cue(v.loud[voice=\"Whiplash\"])").unwrap();
        assert_eq!(selector.tag, "v");
        assert_eq!(selector.classes, ["loud"]);
        assert_eq!(selector.annotation.as_deref(), Some("Whiplash"));
        assert_eq!(Selector::parse("::cue"), Some(Selector::default()));
        assert_eq!(Selector::parse("::cue(#a\\.b)").unwrap().id, "a.b");
        for text in ["p", "::cue(b i)", "::cue(:past)", "::cue-region", "::cue("] {
            assert_eq!(Selector::parse(text), None, "{text}");
        }
    }

    #[test]
    fn declarations() {
        let mut rules = Vec::new();
        let text = "/* { */ ::cue(b), ::cue(.a) { color: rgb(1,2,3); font-size: 200%; x: y }";
        parse(text, &mut rules);
        assert_eq!(rules.len(), 2);
        let mut look = Look::default();
        let element = Element {
            tag: "b",
            ..Element::default()
        };
        rules[0].apply(&element, &mut look);
        assert_eq!(look.color, Some(Color::rgb(1, 2, 3)));
        assert_eq!(look.size, Some(FONT_SIZE * 2.0));
        let before = look.clone();
        rules[1].apply(&element, &mut look);
        assert_eq!(look, before);
    }
}
