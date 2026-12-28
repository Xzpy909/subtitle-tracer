//! TTML with its profiles: DFXP, IMSC, EBU-TT and SMPTE-TT.
//!
//! Written from the W3C specifications "Timed Text Markup Language 2" and "TTML
//! Profiles for Internet Media Subtitles and Captions".

mod images;
mod style;
mod time;

use std::collections::BTreeMap;

use crate::cue::{Cue, Span, push};
use crate::file::{Warning, WarningKind};
use crate::xml::{Element, Lines, Node};
use crate::{Format, xml};
pub use images::read_ttml_pictures;
pub(crate) use images::{decode_picture, decode_pictures};
pub(crate) use style::Video;
use style::{Pairs, Screen, Sheet, Style};
use time::Clock;

/// A time that never comes.
const NEVER: i64 = i64::MAX;

/// How many elements are looked at for all moments of a document together. Only
/// a damaged document needs more.
const MAX_WORK: usize = 3_000_000;

/// What an element is good for.
#[derive(Clone, Copy, PartialEq)]
enum Kind<'a> {
    /// `body`, `div` and `span`.
    Group,
    Paragraph,
    Text(&'a str),
    Break,
    /// A picture with the address of its data.
    Image(&'a str),
}

/// An element of the body with its time.
struct Block<'a> {
    kind: Kind<'a>,
    begin: i64,
    end: i64,
    pairs: Pairs<'a>,
    /// Styles that only count for some time.
    sets: Vec<(i64, i64, Pairs<'a>)>,
    region: Option<usize>,
    language: Option<&'a str>,
    keeps_space: bool,
    parent: Option<usize>,
    children: Vec<usize>,
}

/// A region with its styles. The first one stands for text without a region.
struct Region<'a> {
    pairs: Pairs<'a>,
    sets: Vec<(i64, i64, Pairs<'a>)>,
}

struct Document<'a> {
    screen: Screen,
    clock: Clock,
    sheet: Sheet<'a>,
    regions: Vec<Region<'a>>,
    region_names: BTreeMap<&'a str, usize>,
    /// Each is after the one it is in.
    blocks: Vec<Block<'a>>,
    warnings: Vec<Warning>,
    used_guess: bool,
}

/// What is known about an element before it is read.
#[derive(Clone, Copy)]
struct Context<'a> {
    parent: Option<usize>,
    /// What times refer to.
    reference: i64,
    begin: i64,
    end: i64,
    region: Option<usize>,
    language: Option<&'a str>,
    keeps_space: bool,
}

impl<'a> Document<'a> {
    /// Prepares a document. `None` if it is not one.
    fn new(file: &'a Element<'a>, video: Video) -> Option<Document<'a>> {
        let root = file.find(&["tt"])?;
        let child = |name| root.elements().find(|element| element.name == name);
        let mut document = Document {
            screen: Screen::new(root, video.size),
            clock: Clock::new(root, video.frame_rate),
            sheet: Sheet::new(child("head")),
            regions: vec![Region {
                pairs: Pairs::new(),
                sets: Vec::new(),
            }],
            region_names: BTreeMap::new(),
            blocks: Vec::new(),
            warnings: Vec::new(),
            used_guess: false,
        };
        let head = child("head");
        let layout = head.and_then(|head| head.elements().find(|e| e.name == "layout"));
        for region in layout.iter().flat_map(|layout| layout.elements()) {
            document.add_region(region, 0);
        }
        if let Some(body) = child("body") {
            let start = -document.clock.start;
            let context = Context {
                parent: None,
                reference: start,
                begin: start,
                end: NEVER,
                region: None,
                language: root.get("lang").filter(|language| !language.is_empty()),
                keeps_space: root.get("space") == Some("preserve"),
            };
            document.add(body, context);
        }
        Some(document)
    }

    fn add_region(&mut self, element: &'a Element<'a>, begin: i64) -> Option<usize> {
        if element.name != "region" {
            return None;
        }
        let region = Region {
            pairs: self.sheet.pairs(element),
            sets: self.sets(element, begin, NEVER),
        };
        let index = self.regions.len();
        self.regions.push(region);
        if let Some(id) = element.get("id") {
            self.region_names.entry(id).or_insert(index);
        }
        Some(index)
    }

    /// Reads a time that is an attribute.
    fn time(&mut self, element: &Element, name: &str) -> Option<i64> {
        let text = element.get(name)?;
        let time = self.clock.time(text);
        if time.is_none() {
            self.warn(element, WarningKind::BadTime);
        }
        let counts_pictures = text.ends_with('f') || text.matches(':').count() == 3;
        self.used_guess |= self.clock.is_guess && counts_pictures;
        time
    }

    fn warn(&mut self, element: &Element, kind: WarningKind) {
        self.warnings.push(Warning {
            line: element.line,
            kind,
        });
    }

    /// Finds when an element begins, and when it ends if it says so.
    fn interval(&mut self, element: &Element, reference: i64, limit: i64) -> (i64, Option<i64>) {
        let begin = self.time(element, "begin").unwrap_or(0);
        let begin = reference.saturating_add(begin);
        let end = self.time(element, "end");
        let end = end.map(|end| reference.saturating_add(end));
        let duration = self.time(element, "dur");
        let after = duration.map(|duration| begin.saturating_add(duration));
        let given = end.into_iter().chain(after).min();
        if given.is_some_and(|end| end <= begin) {
            self.warn(element, WarningKind::BadTime);
        }
        (begin, given.map(|end| end.min(limit)))
    }

    fn sets(
        &mut self,
        element: &'a Element<'a>,
        begin: i64,
        end: i64,
    ) -> Vec<(i64, i64, Pairs<'a>)> {
        let mut sets = Vec::new();
        for set in element.elements().filter(|child| child.name == "set") {
            let (from, to) = self.interval(set, begin, end);
            sets.push((from, to.unwrap_or(end), self.sheet.pairs(set)));
        }
        sets
    }

    /// Adds an element of the body with everything inside, and returns when it
    /// ends.
    fn add(&mut self, element: &'a Element<'a>, context: Context<'a>) -> i64 {
        let kind = match element.name {
            "body" | "div" | "span" => Kind::Group,
            "p" => Kind::Paragraph,
            "br" => Kind::Break,
            "image" => Kind::Image(images::source(element)),
            _ => return context.begin,
        };
        let (begin, given) = self.interval(element, context.reference, context.end);
        let mut end = given.unwrap_or(context.end);
        let is_sequence = element.get("timeContainer") == Some("seq");
        let named = element
            .get("region")
            .and_then(|id| self.region_names.get(id));
        let mut region = named.copied().or(context.region);
        for inline in element.elements().filter(|child| child.name == "region") {
            region = self.add_region(inline, begin).or(region);
        }
        let keeps_space = match element.get("space") {
            Some(value) => value == "preserve",
            None => context.keeps_space,
        };
        let language = element.get("lang").filter(|language| !language.is_empty());
        let index = self.blocks.len();
        let pairs = self.sheet.pairs(element);
        let image = style::get(&pairs, "backgroundImage").filter(|image| *image != "none");
        let sets = self.sets(element, begin, end);
        self.blocks.push(Block {
            kind,
            begin: begin.max(0),
            end,
            pairs,
            sets,
            region,
            language: language.or(context.language),
            keeps_space,
            parent: context.parent,
            children: Vec::new(),
        });
        let mut inner = Context {
            parent: Some(index),
            reference: begin,
            begin,
            end,
            region,
            language: language.or(context.language),
            keeps_space,
        };
        if let Some(image) = image {
            self.add_leaf(Kind::Image(image), inner);
        }
        let mut last = begin;
        // Text and pictures stay as long as they can.
        let mut is_open = image.is_some() || matches!(kind, Kind::Break | Kind::Image(_));
        let holds_text = matches!(element.name, "p" | "span");
        for child in &element.children {
            match child {
                Node::Element(child) => {
                    let end = self.add(child, inner);
                    last = last.max(end);
                    if is_sequence {
                        inner.reference = end;
                        inner.begin = end;
                    }
                }
                Node::Text(text) => {
                    self.add_leaf(Kind::Text(text), inner);
                    is_open |= holds_text || !text.trim().is_empty();
                }
            }
        }
        // Without an end of its own, an element is as long as what is inside.
        if given.is_none() && !is_open {
            end = last.min(end);
            self.blocks[index].end = end;
        }
        // Text in a region of its own takes the whole paragraph there.
        if element.name == "p" && region.is_none() {
            let children = &self.blocks[index].children;
            let found = children.iter().find_map(|&child| self.blocks[child].region);
            self.blocks[index].region = found;
        }
        if let Some(parent) = context.parent {
            self.blocks[parent].children.push(index);
        }
        end
    }

    fn add_leaf(&mut self, kind: Kind<'a>, context: Context<'a>) {
        let index = self.blocks.len();
        self.blocks.push(Block {
            kind,
            begin: context.begin.max(0),
            end: context.end,
            pairs: Pairs::new(),
            sets: Vec::new(),
            region: context.region,
            language: context.language,
            keeps_space: context.keeps_space,
            parent: context.parent,
            children: Vec::new(),
        });
        if let Some(parent) = context.parent {
            self.blocks[parent].children.push(index);
        }
    }

    /// The blocks around one, from the outside.
    fn ancestors(&self, index: usize) -> Vec<usize> {
        let parent = |&index: &usize| self.blocks[index].parent;
        let mut ancestors: Vec<_> = std::iter::successors(parent(&index), parent).collect();
        ancestors.reverse();
        ancestors
    }

    /// The styles of a region at a moment.
    fn region_pairs(&self, region: usize, now: i64) -> Pairs<'a> {
        let region = &self.regions[region];
        let mut pairs = region.pairs.clone();
        apply_sets(&mut pairs, &region.sets, now);
        pairs
    }

    fn apply(&self, style: &mut Style, index: usize, now: i64) {
        let block = &self.blocks[index];
        style.apply(&block.pairs, &self.screen);
        for (_, _, pairs) in active(&block.sets, now) {
            style.apply(pairs, &self.screen);
        }
    }

    /// The style and place of everything around a block at a moment.
    fn surroundings(&self, index: usize, now: i64) -> (Style, Pairs<'a>) {
        let region = self.blocks[index].region.unwrap_or(0);
        let mut place = self.region_pairs(region, now);
        let mut style = Style::new(&self.screen);
        style.apply(&self.sheet.initial, &self.screen);
        style.apply(&place, &self.screen);
        for ancestor in self.ancestors(index) {
            self.apply(&mut style, ancestor, now);
        }
        // Old documents have the place at the paragraph.
        let pairs = &self.blocks[index].pairs;
        if style::get(pairs, "origin").is_some() || style::get(pairs, "extent").is_some() {
            for name in ["origin", "extent", "displayAlign"] {
                if let Some(value) = style::get(pairs, name) {
                    style::set(&mut place, name, value);
                }
            }
        }
        (style, place)
    }

    /// Collects the moments at which a block or something inside changes.
    fn moments(&self, index: usize, moments: &mut Vec<i64>) {
        let block = &self.blocks[index];
        if block.begin >= block.end {
            return;
        }
        moments.extend([block.begin, block.end]);
        moments.extend(block.sets.iter().flat_map(|set| [set.0, set.1]));
        for &child in &block.children {
            self.moments(child, moments);
        }
    }

    /// Writes the text of a block at a moment.
    fn write(
        &self,
        index: usize,
        outer: &Style,
        now: i64,
        lines: &mut Lines,
        is_forced: &mut bool,
    ) {
        let block = &self.blocks[index];
        if now < block.begin || now >= block.end {
            return;
        }
        match block.kind {
            Kind::Text(text) => {
                if let Some(look) = outer.visible_look() {
                    lines.text(text, &look, block.keeps_space);
                    *is_forced |= outer.is_forced && !text.trim().is_empty();
                }
            }
            Kind::Break => lines.new_line(&outer.look),
            Kind::Image(_) => {}
            Kind::Group | Kind::Paragraph => {
                let mut style = outer.clone();
                self.apply(&mut style, index, now);
                if !style.is_displayed {
                    return;
                }
                // The reading of difficult characters goes behind them.
                let ruby = style::get(&block.pairs, "ruby");
                if ruby == Some("delimiter") {
                    return;
                }
                if ruby == Some("text") {
                    lines.text("(", &style.look, true);
                }
                for &child in &block.children {
                    self.write(child, &style, now, lines, is_forced);
                }
                if ruby == Some("text") {
                    lines.text(")", &style.look, true);
                }
            }
        }
    }

    /// Counts the elements in a block.
    fn count(&self, index: usize) -> usize {
        let block = &self.blocks[index];
        let children = block.children.iter();
        1 + block.sets.len() + children.map(|&child| self.count(child)).sum::<usize>()
    }

    fn cues(&mut self) -> Vec<Cue> {
        // Paragraphs in the same region at the same time are below each other.
        // Those in different languages are not meant to be shown together.
        let mut groups: BTreeMap<(usize, Option<&str>), Vec<usize>> = BTreeMap::new();
        for (index, block) in self.blocks.iter().enumerate() {
            if block.kind == Kind::Paragraph && block.begin < block.end {
                let key = (block.region.unwrap_or(0), block.language);
                groups.entry(key).or_default().push(index);
            }
        }
        let mut cues = Vec::new();
        let mut work = 0;
        for ((region, language), paragraphs) in groups {
            let mut moments = Vec::new();
            for &index in &paragraphs {
                self.moments(index, &mut moments);
                for ancestor in self.ancestors(index) {
                    let sets = &self.blocks[ancestor].sets;
                    moments.extend(sets.iter().flat_map(|set| [set.0, set.1]));
                }
            }
            moments.extend(
                self.regions[region]
                    .sets
                    .iter()
                    .flat_map(|set| [set.0, set.1]),
            );
            let paragraphs: Vec<_> = paragraphs
                .into_iter()
                .map(|index| {
                    let block = &self.blocks[index];
                    let around = self.ancestors(index).into_iter();
                    let sets: usize = around.map(|index| self.blocks[index].sets.len()).sum();
                    let cost = self.count(index) + 10 + sets + self.regions[region].sets.len();
                    (block.begin, block.end, (index, cost))
                })
                .collect();
            let is_complete = sweep(moments, paragraphs, |start, end, paragraphs| {
                work += paragraphs.iter().map(|(_, cost)| cost).sum::<usize>();
                for cue in self.moment(paragraphs, start) {
                    let cue = Cue {
                        start,
                        end: Some(end).filter(|end| *end != NEVER),
                        language: language.map(str::to_owned),
                        ..cue
                    };
                    extend(&mut cues, cue);
                }
                work < MAX_WORK
            });
            if !is_complete {
                self.warnings.push(Warning {
                    line: 1,
                    kind: WarningKind::TooComplex,
                });
                break;
            }
        }
        cues
    }

    /// The text of these paragraphs at a moment, in as few cues as possible.
    fn moment(&self, paragraphs: &[(usize, usize)], now: i64) -> Vec<Cue> {
        let mut cues: Vec<Cue> = Vec::new();
        for &(index, _) in paragraphs {
            let (outer, pairs) = self.surroundings(index, now);
            let mut lines = Lines::default();
            let mut is_forced = false;
            self.write(index, &outer, now, &mut lines, &mut is_forced);
            let text = lines.finish();
            if text.iter().all(|span| span.text.trim().is_empty()) {
                continue;
            }
            let mut style = outer;
            self.apply(&mut style, index, now);
            let place = style::place(&pairs, &self.screen, &style, style.align());
            match cues.last_mut().filter(|cue| cue.place == place) {
                Some(cue) => {
                    join(&mut cue.text, &text);
                    cue.is_forced |= is_forced;
                }
                None => cues.push(Cue {
                    place,
                    text,
                    is_forced,
                    ..Cue::default()
                }),
            }
        }
        cues
    }
}

/// Adds text below other text.
pub(crate) fn join(text: &mut Vec<Span>, more: &[Span]) {
    if let Some(last) = text.last() {
        let look = last.look.clone();
        push(text, "\n", &look);
    }
    for span in more {
        push(text, &span.text, &span.look);
    }
}

fn active<'b, 'a>(
    sets: &'b [(i64, i64, Pairs<'a>)],
    now: i64,
) -> impl Iterator<Item = &'b (i64, i64, Pairs<'a>)> {
    sets.iter().filter(move |set| (set.0..set.1).contains(&now))
}

fn apply_sets<'a>(pairs: &mut Pairs<'a>, sets: &[(i64, i64, Pairs<'a>)], now: i64) {
    for (_, _, changes) in active(sets, now) {
        for (name, value) in changes {
            style::set(pairs, name, value);
        }
    }
}

/// Makes the last cue longer if this one looks the same and follows directly.
fn extend(cues: &mut Vec<Cue>, cue: Cue) {
    for last in cues.iter_mut().rev().take(4) {
        if last.end == Some(cue.start)
            && last.text == cue.text
            && last.place == cue.place
            && last.language == cue.language
            && last.is_forced == cue.is_forced
        {
            last.end = cue.end;
            return;
        }
    }
    cues.push(cue);
}

/// Goes through all times between two moments, and tells what is there at each.
/// Items come with their begin and end. Stops when the function returns false,
/// and returns false then too.
fn sweep<T: Copy + Ord>(
    mut moments: Vec<i64>,
    mut items: Vec<(i64, i64, T)>,
    mut show: impl FnMut(i64, i64, &[T]) -> bool,
) -> bool {
    moments.sort_unstable();
    moments.dedup();
    items.sort_by_key(|item| item.0);
    let mut items = items.into_iter().peekable();
    let mut visible: Vec<(T, i64)> = Vec::new();
    for pair in moments.windows(2) {
        let (start, end) = (pair[0], pair[1]);
        visible.retain(|item| item.1 > start);
        while let Some((_, until, item)) = items.next_if(|item| item.0 <= start) {
            if until > start {
                visible.push((item, until));
            }
        }
        if visible.is_empty() {
            continue;
        }
        visible.sort_unstable_by_key(|item| item.0);
        let now: Vec<T> = visible.iter().map(|item| item.0).collect();
        if !show(start, end, &now) {
            return false;
        }
    }
    true
}

/// Reads the text of a document. If there are pictures, a warning says so.
pub(crate) fn parse(text: &str, video: Video, warnings: &mut Vec<Warning>) -> Vec<Cue> {
    let file = xml::parse(text);
    let Some(mut document) = Document::new(&file, video) else {
        return Vec::new();
    };
    let cues = document.cues();
    let is_image = |block: &Block| matches!(block.kind, Kind::Image(_));
    let mut warn = |kind| warnings.push(Warning { line: 1, kind });
    if document.used_guess {
        warn(WarningKind::FrameRate);
    }
    if document.blocks.iter().any(is_image) {
        warn(WarningKind::Picture);
    }
    warnings.append(&mut document.warnings);
    cues
}

/// Reads the document in a packet, whose times are those of the track, or count
/// from the start of the packet.
pub(crate) fn packet_cues(
    text: &str,
    format: Format,
    video: Video,
    start: i64,
    end: Option<i64>,
) -> Vec<Cue> {
    let mut cues = parse(text, video, &mut Vec::new());
    cues.retain_mut(|cue| clip(&mut cue.start, &mut cue.end, format, start, end));
    cues.sort_by_key(|cue| cue.start);
    cues
}

/// Limits times to those of a packet. False if nothing is left.
fn clip(
    from: &mut i64,
    to: &mut Option<i64>,
    format: Format,
    start: i64,
    end: Option<i64>,
) -> bool {
    if format == Format::TtmlSmooth {
        *from = from.saturating_add(start);
        *to = to.map(|to| to.saturating_add(start));
    }
    *from = (*from).max(start);
    *to = to.iter().copied().chain(end).min();
    to.is_none_or(|to| to > *from)
}
