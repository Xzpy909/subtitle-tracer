//! A small XML reader. It goes on after mistakes, and looks at names without
//! their prefix, because the formats here have no two names that differ only in
//! that.

use std::borrow::Cow;

use crate::cue::{Look, Span, push, trim, trim_lines};
use crate::webvtt::text::entity;

/// Elements that are nested deeper are left out.
const MAX_DEPTH: usize = 64;

/// An element with everything inside of it.
#[derive(Debug, Default)]
pub(crate) struct Element<'a> {
    pub name: &'a str,
    /// The line in the file, where 1 is the first.
    pub line: usize,
    attributes: Vec<(&'a str, Cow<'a, str>)>,
    pub children: Vec<Node<'a>>,
}

#[derive(Debug)]
pub(crate) enum Node<'a> {
    Element(Element<'a>),
    Text(Cow<'a, str>),
}

impl<'a> Element<'a> {
    pub fn attributes(&self) -> impl Iterator<Item = (&'a str, &str)> {
        let attributes = self.attributes.iter();
        attributes.map(|(name, value)| (*name, value.as_ref()))
    }

    /// Finds an attribute. Capital letters do not matter, since the versions of
    /// some formats differ in that.
    pub fn get(&self, name: &str) -> Option<&str> {
        let mut all = self.attributes();
        all.find(|entry| entry.0.eq_ignore_ascii_case(name))
            .map(|entry| entry.1)
    }

    pub fn elements(&self) -> impl Iterator<Item = &Element<'a>> {
        self.children.iter().filter_map(|child| match child {
            Node::Element(element) => Some(element),
            Node::Text(_) => None,
        })
    }

    /// Finds the first element with one of these names at any depth, with this
    /// one included.
    pub fn find(&self, names: &[&str]) -> Option<&Element<'a>> {
        if names.contains(&self.name) {
            return Some(self);
        }
        self.elements().find_map(|child| child.find(names))
    }

    /// Calls a function for this element and all that are inside.
    pub fn each<'b>(&'b self, call: &mut impl FnMut(&'b Element<'a>)) {
        call(self);
        self.elements().for_each(|child| child.each(call));
    }

    /// The text directly in this element.
    pub fn text(&self) -> String {
        let text = self.children.iter().map(|child| match child {
            Node::Text(text) => text.as_ref(),
            Node::Element(_) => "",
        });
        text.collect()
    }
}

/// The name of the first element, for recognizing a file.
pub(crate) fn root_name(text: &str) -> Option<&str> {
    let mut rest = text.trim_start();
    while rest.starts_with("<!") || rest.starts_with("<?") {
        rest = skip(rest).trim_start();
    }
    let name = start_tag(rest)?.0;
    Some(name)
}

/// The character set that the file says it has.
pub(crate) fn encoding(data: &[u8]) -> Option<String> {
    let start = &data[..data.len().min(200)];
    let start = String::from_utf8_lossy(start.strip_prefix(b"<?xml")?);
    let (declaration, _) = start.split_once("?>")?;
    let value = crate::markup::attribute(declaration, "encoding")?;
    Some(value.to_ascii_lowercase())
}

/// Skips a comment or something else that is not an element.
fn skip(text: &str) -> &str {
    let after = |end: &str| text.split_once(end).map_or("", |parts| parts.1);
    if text.starts_with("<!--") {
        return after("-->");
    }
    if text.starts_with("<?") {
        return after("?>");
    }
    // A document type can have declarations in brackets.
    let end = text.find('>').unwrap_or(text.len());
    match text[..end].contains('[') {
        true => {
            let inside = text.split_once(']').map_or("", |parts| parts.1);
            inside.split_once('>').map_or("", |parts| parts.1)
        }
        false => text.get(end + 1..).unwrap_or_default(),
    }
}

/// The start of an element: its name, attributes, whether it is also the end,
/// and what follows.
type Tag<'a> = (&'a str, Vec<(&'a str, Cow<'a, str>)>, bool, &'a str);

fn local(name: &str) -> &str {
    name.rsplit_once(':').map_or(name, |parts| parts.1)
}

fn start_tag(text: &str) -> Option<Tag<'_>> {
    let rest = text.strip_prefix('<')?;
    if !rest.starts_with(|c: char| c.is_alphabetic() || c == '_') {
        return None;
    }
    let is_end = |c: char| c.is_whitespace() || matches!(c, '>' | '/' | '=' | '<');
    let end = rest.find(is_end)?;
    let (name, mut rest) = rest.split_at(end);
    let mut attributes = Vec::new();
    loop {
        rest = rest.trim_start();
        if let Some(rest) = rest.strip_prefix('>') {
            return Some((local(name), attributes, false, rest));
        }
        if let Some(rest) = rest.strip_prefix("/>") {
            return Some((local(name), attributes, true, rest));
        }
        if rest.starts_with('<') {
            // The end of the tag is missing.
            return Some((local(name), attributes, false, rest));
        }
        let end = rest.find(is_end)?;
        let (name, after) = rest.split_at(end);
        let after = after.trim_start();
        let Some(after) = after.strip_prefix('=').filter(|_| !name.is_empty()) else {
            // Not an attribute, so only one character is skipped for sure.
            let first = rest.chars().next()?.len_utf8();
            rest = &rest[end.max(first)..];
            continue;
        };
        let after = after.trim_start();
        let quote = after.chars().next().filter(|c| matches!(c, '"' | '\''));
        let (value, after) = match quote {
            Some(quote) => after[1..].split_once(quote)?,
            None => after.split_at(after.find(is_end)?),
        };
        rest = after;
        // Declarations of prefixes are not needed.
        if name != "xmlns" && !name.starts_with("xmlns:") {
            attributes.push((local(name), decode(value)));
        }
    }
}

fn decode(text: &str) -> Cow<'_, str> {
    if !text.contains('&') {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let (character, length) = entity(rest).unwrap_or(('&', 1));
        out.push(character);
        rest = &rest[length..];
    }
    out.push_str(rest);
    Cow::Owned(out)
}

fn text_node<'a>(open: &mut [Element<'a>], excess: usize, text: Cow<'a, str>) {
    if let Some(last) = open.last_mut()
        && excess == 0
        && !text.is_empty()
    {
        last.children.push(Node::Text(text));
    }
}

/// Reads a file, or a piece of one. The result has no name, and contains all
/// elements that are in no other.
pub(crate) fn parse(text: &str) -> Element<'_> {
    let mut open = vec![Element::default()];
    // How many elements are open beyond the limit.
    let mut excess = 0;
    let mut rest = text;
    let mut line = 1;
    let mut counted = text;
    let close = |open: &mut Vec<Element>| {
        if open.len() > 1
            && let Some(done) = open.pop()
            && let Some(last) = open.last_mut()
        {
            last.children.push(Node::Element(done));
        }
    };
    loop {
        let at = rest.find('<').unwrap_or(rest.len());
        text_node(&mut open, excess, decode(&rest[..at]));
        rest = &rest[at..];
        if rest.is_empty() {
            break;
        }
        let passed = &counted[..counted.len() - rest.len()];
        line += passed.bytes().filter(|&byte| byte == b'\n').count();
        counted = rest;
        if let Some(after) = rest.strip_prefix("<![CDATA[") {
            let (contents, after) = after.split_once("]]>").unwrap_or((after, ""));
            text_node(&mut open, excess, Cow::Borrowed(contents));
            rest = after;
        } else if rest.starts_with("<!") || rest.starts_with("<?") {
            rest = skip(rest);
        } else if let Some(after) = rest.strip_prefix("</") {
            let (name, after) = after.split_once('>').unwrap_or((after, ""));
            rest = after;
            if excess > 0 {
                excess -= 1;
                continue;
            }
            let name = local(name.trim());
            // An end without a start does nothing.
            if let Some(at) = open.iter().skip(1).rposition(|e| e.name == name) {
                while open.len() > at + 1 {
                    close(&mut open);
                }
            }
        } else if let Some((name, attributes, is_end, after)) = start_tag(rest) {
            rest = after;
            if excess > 0 || open.len() > MAX_DEPTH {
                excess += usize::from(!is_end);
                continue;
            }
            open.push(Element {
                name,
                line,
                attributes,
                children: Vec::new(),
            });
            if is_end {
                close(&mut open);
            }
        } else {
            text_node(&mut open, excess, Cow::Borrowed("<"));
            rest = &rest[1..];
        }
    }
    while open.len() > 1 {
        close(&mut open);
    }
    open.pop().unwrap_or_default()
}

/// Collects text in which white space is a single space, unless it is to be
/// kept.
#[derive(Default)]
pub(crate) struct Lines {
    spans: Vec<Span>,
    is_after_text: bool,
}

impl Lines {
    pub fn text(&mut self, text: &str, look: &Look, keeps_space: bool) {
        let is_space = |c: char| matches!(c, ' ' | '\t' | '\r' | '\n');
        if keeps_space {
            let text = text.replace("\r\n", "\n").replace(['\r', '\t'], " ");
            push(&mut self.spans, &text, look);
            self.is_after_text = !text.ends_with(is_space);
            return;
        }
        let mut rest = text;
        while !rest.is_empty() {
            let end = rest.find(is_space).unwrap_or(rest.len());
            push(&mut self.spans, &rest[..end], look);
            self.is_after_text |= end > 0;
            let after = rest[end..].trim_start_matches(is_space);
            if after.len() < rest.len() - end && self.is_after_text {
                push(&mut self.spans, " ", look);
                self.is_after_text = false;
            }
            rest = after;
        }
    }

    pub fn new_line(&mut self, look: &Look) {
        push(&mut self.spans, "\n", look);
        self.is_after_text = false;
    }

    pub fn finish(mut self) -> Vec<Span> {
        trim(&mut self.spans);
        trim_lines(&mut self.spans);
        self.spans
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elements() {
        let text = "<?xml version='1.0'?>\n<!DOCTYPE a [<!ENTITY x 'y'>]><!-- <b> -->\n\
                    <x:a one = \"1 &amp; &#x41;\" y:two='<2>'>R&D &lt;<b/>\n<![CDATA[<c>]]></x:a>";
        assert_eq!(root_name(text), Some("a"));
        let root = parse(text);
        let a = root.find(&["a"]).unwrap();
        assert_eq!(a.line, 3);
        assert_eq!(a.get("ONE"), Some("1 & A"));
        assert_eq!(a.get("two"), Some("<2>"));
        assert_eq!(a.text(), "R&D <\n<c>");
        assert_eq!(a.elements().next().unwrap().name, "b");
    }

    #[test]
    fn mistakes() {
        let root = parse("<a><b>1</a>2</c><d x=1 y><e z='3'");
        let names: Vec<_> = root.elements().map(|e| e.name).collect();
        assert_eq!(names, ["a", "d"]);
        assert_eq!(root.find(&["b"]).unwrap().text(), "1");
        assert_eq!(root.find(&["d"]).unwrap().get("x"), Some("1"));
        assert_eq!(parse("1 < 2").text(), "1 < 2");
        // Too deep, but the end tags still fit.
        let text = format!("{}x{}<b/>", "<a>".repeat(200), "</a>".repeat(200));
        assert_eq!(parse(&text).elements().count(), 2);
    }

    #[test]
    fn white_space() {
        let look = Look::default();
        let mut lines = Lines::default();
        lines.text("\n  one ", &look, false);
        lines.text("  two  ", &look, false);
        lines.new_line(&look);
        lines.text("  three\nfour ", &look, false);
        assert_eq!(lines.finish()[0].text, "one two\nthree four");
        let mut lines = Lines::default();
        lines.text("one\n  two   three", &look, true);
        assert_eq!(lines.finish()[0].text, "one\n  two   three");
    }
}
