//! SAMI, which looks like HTML and can have several languages.

use std::collections::HashMap;

use super::{Input, close};
use crate::cue::{Cue, Look, push, trim};
use crate::file::WarningKind;
use crate::markup::{self, Flow};
use crate::scan::Scan;

pub(super) fn is_start(line: &str) -> bool {
    line.get(..5)
        .is_some_and(|start| start.eq_ignore_ascii_case("<sami"))
}

pub(super) fn parse(input: &mut Input) -> Vec<Cue> {
    let text = input.text;
    let mut languages = HashMap::new();
    let mut cues: Vec<Cue> = Vec::new();
    // The name of the speaker stays until there is another.
    let mut source = String::new();
    let mut state = State::default();
    let mut flow = Flow::default();
    // The line at a place of the text, for warnings.
    let (mut line, mut counted) = (0, 0);
    let mut rest = text;
    while !rest.is_empty() {
        let (words, after) = rest.split_at(rest.find('<').unwrap_or(rest.len()));
        if state.time.is_some() {
            flow.words(words);
        }
        rest = after;
        // Style sheets are inside of a comment.
        if let Some(comment) = rest.strip_prefix("<!--") {
            let (comment, after) = comment.split_once("-->").unwrap_or((comment, ""));
            if state.time.is_none() {
                read_languages(comment, &mut languages);
            }
            rest = after;
            continue;
        }
        if rest.is_empty() {
            break;
        }
        let Some((tag, after)) = rest[1..].split_once('>') else {
            break;
        };
        let name_end = tag.find(|c: char| c.is_whitespace()).unwrap_or(tag.len());
        let (name, attributes) = tag.split_at(name_end);
        match name.to_ascii_lowercase().as_str() {
            "sync" => {
                state.finish(&mut flow, &mut source, &languages, &mut cues);
                let number = |name| {
                    let value = markup::attribute(attributes, name)?;
                    Scan(value.trim()).number()
                };
                state = State {
                    time: number("start").map(|time| time * 1_000_000),
                    end: number("end").map(|time| time * 1_000_000),
                    ..State::default()
                };
                if state.time.is_none() {
                    let place = text.len() - rest.len();
                    line += text[counted..place].matches('\n').count();
                    counted = place;
                    input.warn(line, WarningKind::BadTime);
                }
            }
            "p" => {
                state.finish(&mut flow, &mut source, &languages, &mut cues);
                let value = |name| markup::attribute(attributes, name).unwrap_or_default();
                state.class = value("class").to_ascii_lowercase();
                state.is_source = value("id").eq_ignore_ascii_case("source");
            }
            "/body" | "/sami" => break,
            _ => flow.tag(tag),
        }
        rest = after;
    }
    state.finish(&mut flow, &mut source, &languages, &mut cues);

    // Each language only ends itself.
    let mut by_language: Vec<(Option<String>, Vec<Cue>)> = Vec::new();
    for cue in cues {
        let known = by_language.iter().position(|entry| entry.0 == cue.language);
        match known {
            Some(at) => by_language[at].1.push(cue),
            // More would only come from damage.
            None if by_language.len() < 100 => {
                by_language.push((cue.language.clone(), vec![cue]));
            }
            None => {}
        }
    }
    by_language
        .into_iter()
        .flat_map(|(_, cues)| close(cues, false))
        .collect()
}

/// Finds the classes in a style sheet that have a language.
fn read_languages(sheet: &str, languages: &mut HashMap<String, String>) {
    for rule in sheet.split('}') {
        let Some((selector, declarations)) = rule.split_once('{') else {
            continue;
        };
        let Some((_, class)) = selector.trim().rsplit_once('.') else {
            continue;
        };
        for declaration in declarations.split(';') {
            if let Some((name, value)) = declaration.split_once(':')
                && name.trim().eq_ignore_ascii_case("lang")
            {
                let value = value.trim().trim_matches(['"', '\'']).to_owned();
                languages.insert(class.trim().to_ascii_lowercase(), value);
            }
        }
    }
}

/// The paragraph that is being read.
#[derive(Default)]
struct State {
    time: Option<i64>,
    end: Option<i64>,
    class: String,
    is_source: bool,
}

impl State {
    fn finish(
        &self,
        flow: &mut Flow,
        source: &mut String,
        languages: &HashMap<String, String>,
        cues: &mut Vec<Cue>,
    ) {
        // What is in between of tags is not a paragraph.
        let is_paragraph = flow.has_words();
        let mut text = std::mem::take(flow).finish();
        let Some(start) = self.time.filter(|_| is_paragraph) else {
            return;
        };
        trim(&mut text);
        if self.is_source {
            let name = text.iter().flat_map(|span| span.text.chars());
            *source = name.take(200).collect();
            return;
        }
        if !text.is_empty() && !source.is_empty() {
            let look = Look {
                italic: true,
                ..Look::default()
            };
            let mut all = Vec::new();
            push(&mut all, source, &look);
            push(&mut all, "\n", &Look::default());
            for span in text {
                push(&mut all, &span.text, &span.look);
            }
            text = all;
        }
        let known = languages.get(&self.class).cloned();
        cues.push(Cue {
            start,
            end: self.end.filter(|end| *end >= start),
            text,
            // The name of an unknown class still tells the languages apart.
            language: known.or_else(|| Some(self.class.clone()).filter(|c| !c.is_empty())),
            ..Cue::default()
        });
    }
}
