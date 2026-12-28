//! The captions of Japanese and Brazilian television (ARIB STD-B24, volume 1).
//! Letters have an exact place, and codes between them change how they look.

mod letters;

use crate::bytes::Bytes;
use crate::captions::{Channel, Screen};
use crate::cue::{Align, Cue, Edge, Look, Writing, push, trim};
use crate::grid::{BLACK, WHITE, alignment, cue};
use crate::scan::SECOND;
use crate::{Color, Error, Result, Span};
use letters::{Set, narrow, wide};

/// Letters that a screen can have. More are left out.
const MAX_LETTERS: usize = 1000;

/// Changes of the screen that a packet can have. More happen all at once.
const MAX_CHANGES: usize = 100;

/// The colors by their number. The first ones are those of Teletext, a
/// transparent one, and darker ones. Then come all others that can be made of
/// four levels, and at last most of them again, half transparent.
fn color(number: u8) -> Color {
    let bit = |bit: u8, value: u8| if number & bit != 0 { value } else { 0 };
    let level = |value: usize| (value & 3) as u8 * 85;
    match number {
        0..=7 => Color::rgb(bit(1, 255), bit(2, 255), bit(4, 255)),
        8 => Color::from_rgba([0; 4]),
        9..=15 => Color::rgb(bit(1, 170), bit(2, 170), bit(4, 170)),
        16..=64 => {
            // Those that have a second level, which the first ones do not.
            let all = (0..64).map(|i| [level(i >> 4), level(i >> 2), level(i)]);
            let is_new = |levels: &[u8; 3]| {
                let has = |level: u8| levels.contains(&level);
                has(85) || has(170) && has(255)
            };
            let [r, g, b] = all
                .filter(is_new)
                .nth(usize::from(number) - 16)
                .unwrap_or_default();
            Color::rgb(r, g, b)
        }
        _ => {
            let number = number & 127;
            let number = number - if number < 73 { 65 } else { 64 };
            Color {
                a: 128,
                ..color(number)
            }
        }
    }
}

/// A letter at its place. Positions are parts of the width and height of the
/// video.
#[derive(Clone, Debug, PartialEq)]
struct Letter {
    letter: char,
    left: f64,
    right: f64,
    /// The bottom of the letter.
    bottom: f64,
    /// The distance to the next line.
    height: f64,
    look: Look,
    /// Whether the program says where it goes.
    has_place: bool,
    is_vertical: bool,
}

/// What the codes change. It starts anew with each text.
#[derive(Clone, Debug)]
struct State {
    /// Sets that can be chosen, and the ones for the lower and upper half of the
    /// bytes.
    sets: [Set; 4],
    lower: usize,
    upper: usize,
    /// Width and height of the screen, then of the part of it for text.
    plane: [f64; 2],
    area: [f64; 2],
    /// The top left corner of that part.
    origin: [f64; 2],
    /// Width and height of a letter, then the space between letters and lines.
    letter: [f64; 2],
    space: [f64; 2],
    scale: [f64; 2],
    /// The bottom left corner of the next letter.
    position: Option<[f64; 2]>,
    palette: u8,
    color: u8,
    background: u8,
    is_underlined: bool,
    has_place: bool,
    is_vertical: bool,
    /// Whether letters are never as wide as Japanese ones.
    is_latin: bool,
    /// How often the next letter comes.
    count: u8,
}

impl State {
    fn new(is_latin: bool) -> State {
        let sets = if is_latin {
            [Set::Alphabet, Set::Alphabet, Set::Latin, Set::Special]
        } else {
            [Set::Kanji, Set::Alphabet, Set::Hiragana, Set::Macros]
        };
        State {
            sets,
            lower: 0,
            upper: 2,
            plane: [960.0, 540.0],
            area: [960.0, 540.0],
            origin: [0.0, 0.0],
            letter: [36.0, 36.0],
            space: [4.0, 24.0],
            scale: [if is_latin { 0.5 } else { 1.0 }, 1.0],
            position: None,
            palette: 0,
            color: 7,
            background: 8,
            is_underlined: false,
            has_place: false,
            is_vertical: false,
            is_latin,
            count: 1,
        }
    }

    /// The width and height that a letter takes up.
    fn cell(&self) -> [f64; 2] {
        [0, 1].map(|i| ((self.letter[i] + self.space[i]) * self.scale[i]).floor())
    }

    fn position(&mut self) -> [f64; 2] {
        let first = [self.origin[0], self.origin[1] + self.cell()[1]];
        *self.position.get_or_insert(first)
    }

    /// Moves by a number of letters and lines. At the end of a line, it goes on
    /// with the next one, and after the last line with the first one.
    fn go(&mut self, letters: f64, mut lines: f64) {
        let cell = self.cell();
        let [mut x, mut y] = self.position();
        // How often this goes over the end in the direction of the movement.
        let times = |distance: f64, length: f64, direction: f64| {
            let times = if length > 0.0 {
                (distance / length).floor()
            } else {
                0.0
            };
            if times * direction > 0.0 { times } else { 0.0 }
        };
        x += cell[0] * letters;
        let over = times(x - self.origin[0], self.area[0], letters);
        x -= over * self.area[0];
        lines += over;
        y += cell[1] * lines;
        // The lowest line of dots is still inside.
        y -= times(y - 1.0 - self.origin[1], self.area[1], lines) * self.area[1];
        self.position = Some([x, y]);
    }

    fn set_place(&mut self, position: [f64; 2]) {
        self.position = Some(position);
        self.has_place = true;
    }

    /// Makes a letter for the current position, and goes to the next one.
    fn write(&mut self, letter: char) -> Letter {
        let [x, y] = self.position();
        let [width, height] = self.cell();
        let is_narrow = self.is_latin || self.scale[0] < self.scale[1];
        let background = color(self.background);
        let is_black = Color {
            a: 255,
            ..background
        } == BLACK;
        let look = Look {
            underline: self.is_underlined,
            color: Some(color(self.color)).filter(|&color| color != WHITE),
            background: Some(background).filter(|color| color.a > 0 && !is_black),
            // A letter fills its place, so that lines get the intended width.
            size: self
                .has_place
                .then(|| (self.letter[0] + self.space[0]) * self.scale[1] / self.plane[1]),
            ..Look::default()
        };
        self.go(1.0, 0.0);
        Letter {
            letter: if is_narrow {
                narrow(letter)
            } else {
                wide(letter)
            },
            left: x / self.plane[0],
            right: (x + width) / self.plane[0],
            bottom: (y - (self.space[1] * self.scale[1] / 2.0).floor()) / self.plane[1],
            height: height / self.plane[1],
            look,
            has_place: self.has_place,
            is_vertical: self.is_vertical,
        }
    }

    /// Reads a code that has numbers.
    fn control(&mut self, code: u8, numbers: &[u16]) {
        let number = |i: usize| f64::from(numbers.get(i).copied().unwrap_or(0));
        let pair = [number(0), number(1)];
        match code {
            b'S' => {
                let format = numbers.first().copied().unwrap_or(0);
                self.plane = match format {
                    5 | 6 => [1920.0, 1080.0],
                    7 | 8 => [960.0, 540.0],
                    9 | 10 => [720.0, 480.0],
                    11 | 12 => [1280.0, 720.0],
                    _ => self.plane,
                };
                self.is_vertical = matches!(format, 1 | 3 | 6 | 8 | 10 | 12);
                self.area = self.plane;
                self.origin = [0.0, 0.0];
            }
            b'V' => self.area = pair,
            b'_' => {
                self.origin = pair;
                self.has_place = true;
            }
            b'W' => self.letter = pair,
            b'X' => self.space[0] = number(0),
            b'Y' => self.space[1] = number(0),
            b'a' => self.set_place([number(0), number(1) + 1.0]),
            _ => {}
        }
    }
}

/// What one language shows.
#[derive(Debug, Default)]
struct Language {
    name: Option<String>,
    letters: Vec<Letter>,
    /// The same as it was last given out.
    shown: Vec<Cue>,
}

#[derive(Debug, Default)]
pub(crate) struct Decoder {
    /// Captions and announcements, with 8 languages each.
    languages: [[Language; 8]; 2],
    /// Which of two groups is sent. The other one means that everything starts
    /// anew.
    group: Option<bool>,
}

impl Decoder {
    pub fn reset(&mut self) {
        *self = Decoder::default();
    }

    pub fn read(&mut self, data: &[u8], time: i64, screens: &mut Vec<Screen>) -> Result<()> {
        let mut bytes = Bytes(data);
        let mut is_notice = false;
        if let [kind @ (0x80 | 0x81), 0xff, ..] = data {
            is_notice = *kind == 0x81;
            bytes.take(2)?;
            let length = bytes.u8()? & 15;
            bytes.take(length.into())?;
        }
        let id = bytes.u8()? >> 2;
        bytes.take(2)?;
        let size = bytes.u16()?;
        let mut bytes = Bytes(bytes.take(size.into())?);
        match id & 31 {
            0 => self.read_management(is_notice, id & 32 != 0, bytes, time, screens),
            number @ 1..=8 => {
                // How the time is meant, and in two cases a clock.
                if matches!(bytes.u8()? >> 6, 1 | 2) {
                    bytes.take(5)?;
                }
                let number = number - 1;
                let language = &mut self.languages[usize::from(is_notice)][usize::from(number)];
                let channel = if is_notice {
                    Channel::AribNotice(number + 1)
                } else {
                    Channel::Arib(number + 1)
                };
                language.read(bytes, channel, time, screens)
            }
            _ => Err(Error::Damaged("this is not a caption packet")),
        }
    }

    /// Reads which languages there are.
    fn read_management(
        &mut self,
        is_notice: bool,
        group: bool,
        mut bytes: Bytes,
        time: i64,
        screens: &mut Vec<Screen>,
    ) -> Result<()> {
        if bytes.u8()? >> 6 == 2 {
            bytes.take(5)?;
        }
        if !is_notice && self.group.replace(group).is_some_and(|old| old != group) {
            for (number, language) in (1..).zip(&mut self.languages[0]) {
                language.letters.clear();
                language.show(Channel::Arib(number), time, screens);
            }
        }
        for _ in 0..bytes.u8()? {
            let tag = bytes.u8()?;
            if matches!(tag & 15, 12..=14) {
                bytes.u8()?;
            }
            let name = String::from_utf8_lossy(bytes.take(3)?).into_owned();
            bytes.u8()?;
            self.languages[usize::from(is_notice)][usize::from(tag >> 5)].name = Some(name);
        }
        Ok(())
    }
}

impl Language {
    fn read(
        &mut self,
        mut bytes: Bytes,
        channel: Channel,
        start: i64,
        screens: &mut Vec<Screen>,
    ) -> Result<()> {
        let size = bytes.u24()? as usize;
        let mut units = Bytes(bytes.take(size)?);
        let is_latin = matches!(self.name.as_deref(), Some("por" | "spa"));
        let mut state = State::new(is_latin);
        let mut time = start;
        while !units.is_empty() {
            if units.u8()? != 0x1f {
                return Err(Error::Damaged("there is no unit where one should be"));
            }
            let kind = units.u8()?;
            let size = units.u24()? as usize;
            let unit = units.take(size)?;
            // The others have letters and pictures that the program brings along.
            if kind == 0x20 {
                self.text(&mut Bytes(unit), &mut state, &mut |language, wait| {
                    if screens.len() < MAX_CHANGES {
                        language.show(channel, time, screens);
                    }
                    time = time.saturating_add(wait);
                });
            }
        }
        self.show(channel, time, screens);
        Ok(())
    }

    /// Reads text until its end. What is cut off is left out. `wait` is called
    /// for a pause.
    fn text(
        &mut self,
        bytes: &mut Bytes,
        state: &mut State,
        wait: &mut dyn FnMut(&mut Language, i64),
    ) {
        while let Ok(byte) = bytes.u8() {
            if self.code(byte, bytes, state, wait).is_err() {
                break;
            }
        }
    }

    fn code(
        &mut self,
        byte: u8,
        bytes: &mut Bytes,
        state: &mut State,
        wait: &mut dyn FnMut(&mut Language, i64),
    ) -> Result<()> {
        let mut set = None;
        match byte {
            0x21..=0x7e => set = Some((state.sets[state.lower], byte)),
            0xa1..=0xfe => set = Some((state.sets[state.upper], byte & 127)),
            0x08 => state.go(-1.0, 0.0),
            0x09 => state.go(1.0, 0.0),
            0x0a => state.go(0.0, 1.0),
            0x0b => state.go(0.0, -1.0),
            0x0c => self.letters.clear(),
            0x0d => {
                let [_, y] = state.position();
                state.position = Some([state.origin[0], y]);
                state.go(0.0, 1.0);
            }
            0x0e => state.lower = 1,
            0x0f => state.lower = 0,
            0x16 => state.go((bytes.u8()? & 63).into(), 0.0),
            0x19 | 0x1d => {
                let set_number = if byte == 0x19 { 2 } else { 3 };
                set = Some((state.sets[set_number], bytes.u8()? & 127));
            }
            0x1b => escape(bytes, state)?,
            0x1c => {
                let [row, column] = bytes.array()?.map(|byte: u8| f64::from(byte & 63));
                let ([width, height], [x, y]) = (state.cell(), state.origin);
                state.set_place([x + column * width, y + (row + 1.0) * height]);
            }
            0x20 | 0xa0 => self.write(' ', state),
            0x80..=0x87 => state.color = state.palette << 4 | byte & 7,
            0x88 => state.scale = [0.5, 0.5],
            0x89 => state.scale = [0.5, 1.0],
            0x8a => state.scale = [1.0, 1.0],
            0x8b => {
                state.scale = match bytes.u8()? {
                    0x60 => [0.25, 1.0 / 6.0],
                    0x41 => [1.0, 2.0],
                    0x44 => [2.0, 1.0],
                    0x45 => [2.0, 2.0],
                    _ => state.scale,
                }
            }
            0x90 => {
                let value = bytes.u8()?;
                let number = state.palette << 4 | value & 15;
                match value >> 4 {
                    2 => state.palette = bytes.u8()? & 7,
                    4 => state.color = number,
                    5 => state.background = number,
                    _ => {}
                }
            }
            // Blinking, polarity, how letters are put over others, and frames.
            0x91 | 0x93 | 0x94 | 0x97 => drop(bytes.u8()?),
            0x92 => {
                if bytes.u8()? == 0x20 {
                    bytes.u8()?;
                }
            }
            0x95 => {
                // Codes for later use, up to another such code.
                let end = bytes.0.windows(2).position(|pair| pair == [0x95, 0x4f]);
                bytes.take(end.map_or(bytes.0.len(), |end| end + 2))?;
            }
            0x98 => state.count = (bytes.u8()? & 63).max(1),
            0x99 => state.is_underlined = false,
            0x9a => state.is_underlined = true,
            0x9b => {
                let mut numbers = vec![0u16];
                let code = loop {
                    match bytes.u8()? {
                        b' ' => {}
                        b';' => numbers.push(0),
                        digit @ b'0'..=b'9' => {
                            if let Some(number) = numbers.last_mut() {
                                let digit = u16::from(digit - b'0');
                                *number = number.saturating_mul(10).saturating_add(digit);
                            }
                        }
                        code => break code,
                    }
                };
                state.control(code, &numbers);
            }
            0x9d => match bytes.u8()? {
                0x20 => {
                    let tenths = i64::from(bytes.u8()? & 63);
                    wait(self, tenths * SECOND / 10);
                }
                0x28 => drop(bytes.u8()?),
                _ => {}
            },
            _ => {}
        }
        let Some((set, first)) = set else {
            return Ok(());
        };
        let second = if set.is_wide() { bytes.u8()? & 127 } else { 0 };
        if set == Set::Macros {
            if let Some(codes) = built_in(first) {
                self.text(&mut Bytes(&codes), state, wait);
            }
        } else if let Some(letter) = set.letter(first, second) {
            self.write(letter, state);
        }
        Ok(())
    }

    fn write(&mut self, letter: char, state: &mut State) {
        for _ in 0..std::mem::replace(&mut state.count, 1) {
            if self.letters.len() >= MAX_LETTERS {
                break;
            }
            self.letters.push(state.write(letter));
        }
    }

    /// Gives what can be seen now, if it is something new.
    fn show(&mut self, channel: Channel, time: i64, screens: &mut Vec<Screen>) {
        let cues = cues(&self.letters);
        if self.shown == cues {
            return;
        }
        self.shown.clone_from(&cues);
        let language = &self.name;
        let start = |cue| Cue {
            start: time,
            language: language.clone(),
            ..cue
        };
        let screen = Screen {
            start: time,
            channel,
            cues: cues.into_iter().map(start).collect(),
        };
        match screens.last_mut() {
            Some(last) if last.start == time && last.channel == channel => *last = screen,
            _ => screens.push(screen),
        }
    }
}

/// Chooses sets of letters.
fn escape(bytes: &mut Bytes, state: &mut State) -> Result<()> {
    let mut code = bytes.u8()?;
    match code {
        0x6e => state.lower = 2,
        0x6f => state.lower = 3,
        0x7e => state.upper = 1,
        0x7d => state.upper = 2,
        0x7c => state.upper = 3,
        _ => {}
    }
    let is_wide = code == 0x24;
    if is_wide {
        code = bytes.u8()?;
    }
    let target = match code {
        0x28..=0x2b => {
            let target = usize::from(code - 0x28);
            code = bytes.u8()?;
            target
        }
        _ if is_wide => 0,
        _ => return Ok(()),
    };
    let set = if code == 0x20 {
        Set::own(bytes.u8()?, is_wide)
    } else {
        Set::new(code, is_wide)
    };
    if let Some(set) = set {
        state.sets[target] = set;
    }
    Ok(())
}

/// The codes that some letters stand for from the start. Each of them chooses
/// four sets, and then the first and third one.
fn built_in(letter: u8) -> Option<Vec<u8>> {
    let sets: [&[u8]; 3] = match letter {
        0x60 => [b"$B", b")J", b"*0"],
        0x61 => [b"$B", b")1", b"*0"],
        0x62 => [b"$B", b") A", b"*0"],
        0x63 => [b"(2", b")4", b"*5"],
        0x64 => [b"(2", b")3", b"*5"],
        0x65 => [b"(2", b") A", b"*5"],
        0x66 => [b"( A", b") B", b"* C"],
        0x67 => [b"( D", b") E", b"* F"],
        0x68 => [b"( G", b") H", b"* I"],
        0x69 => [b"( J", b") K", b"* L"],
        0x6a => [b"( M", b") N", b"* O"],
        0x6b => [b"$B", b") B", b"*0"],
        0x6c => [b"$B", b") C", b"*0"],
        0x6d => [b"$B", b") D", b"*0"],
        0x6e => [b"(1", b")0", b"*J"],
        0x6f => [b"(J", b")2", b"* A"],
        _ => return None,
    };
    let mut codes = Vec::new();
    for set in sets.into_iter().chain([&b"+ p"[..]]) {
        codes.push(0x1b);
        codes.extend(set);
    }
    codes.extend([0x0f, 0x1b, 0x7d]);
    Some(codes)
}

/// Letters next to each other.
struct Line<'a>(&'a [Letter]);

impl Line<'_> {
    fn first(&self) -> &Letter {
        &self.0[0]
    }

    fn extent(&self) -> (f64, f64) {
        (self.0[0].left, self.0[self.0.len() - 1].right)
    }

    fn text(&self, spans: &mut Vec<Span>) {
        if !spans.is_empty() {
            push(spans, "\n", &self.first().look);
        }
        for Letter { letter, look, .. } in self.0 {
            push(spans, letter.encode_utf8(&mut [0; 4]), look);
        }
    }

    /// Whether the other line is the one that comes next.
    fn is_before(&self, other: &Line) -> bool {
        let (a, b) = (self.first(), other.first());
        let ((left, right), (start, end)) = (self.extent(), other.extent());
        let distance = b.bottom - a.bottom - b.height;
        a.height == b.height && distance.abs() < 0.001 && start < right && left < end
    }
}

fn lines(letters: &[Letter]) -> Vec<Line<'_>> {
    let is_same = |a: &Letter, b: &Letter| {
        let is_next = (b.left - a.right).abs() < 0.0001 && a.bottom == b.bottom;
        is_next && a.height == b.height && a.has_place == b.has_place
    };
    let is_space = |letter: &Letter| letter.letter.is_whitespace();
    let mut lines = Vec::new();
    for line in letters.chunk_by(is_same) {
        let start = line.iter().position(|letter| !is_space(letter));
        let end = line.iter().rposition(|letter| !is_space(letter));
        if let (Some(start), Some(end)) = (start, end) {
            lines.push(Line(&line[start..=end]));
        }
    }
    lines
}

fn cues(letters: &[Letter]) -> Vec<Cue> {
    let lines = lines(letters);
    let mut cues = Vec::new();
    // Readings of words are small letters between the lines, which must not move.
    let is_mixed = lines
        .iter()
        .any(|line| line.first().height != lines[0].first().height);
    for lines in lines.chunk_by(|a, b| {
        let is_free = |line: &Line| !line.first().has_place;
        is_free(a) && is_free(b) || a.is_before(b)
    }) {
        let first = lines[0].first();
        if !first.has_place || first.is_vertical {
            // This is up to the player.
            let mut text = Vec::new();
            lines.iter().for_each(|line| line.text(&mut text));
            trim(&mut text);
            let mut cue = Cue {
                text,
                ..Cue::default()
            };
            if first.is_vertical {
                cue.place.writing = Writing::VerticalFromRight;
            }
            cues.push(cue);
            continue;
        }
        let extents: Vec<_> = lines.iter().map(Line::extent).collect();
        let width = first.right - first.left;
        let (align, x) = alignment(&extents, 0.5, width * 0.75);
        let count = if is_mixed { 1 } else { lines.len() };
        for lines in lines.chunks(count) {
            cues.push(place(lines, align, x));
        }
    }
    cues
}

fn place(lines: &[Line], align: Align, x: f64) -> Cue {
    let mut text = Vec::new();
    for line in lines {
        let first = line.first();
        let mut spans = Vec::new();
        if align == Align::Left {
            // Lines that start later than the others.
            let spaces = (line.extent().0 - x) / (first.right - first.left);
            let look = Look {
                underline: false,
                ..first.look.clone()
            };
            let space = if first.letter.is_ascii() {
                "\u{a0}"
            } else {
                "\u{3000}"
            };
            push(
                &mut spans,
                &space.repeat(spaces.round().clamp(0.0, 100.0) as usize),
                &look,
            );
        }
        for Letter { letter, look, .. } in line.0 {
            push(&mut spans, letter.encode_utf8(&mut [0; 4]), look);
        }
        if !text.is_empty() {
            push(&mut text, "\n", &first.look);
        }
        for span in spans {
            push(&mut text, &span.text, &span.look);
        }
    }
    let (first, last) = (lines[0].first(), lines[lines.len() - 1].first());
    let size = first.look.size.unwrap_or(0.0);
    let middle = (first.bottom - size + last.bottom) / 2.0;
    if middle < 0.5 {
        cue(text, align, x, Edge::Top, first.bottom - size)
    } else {
        cue(text, align, x, Edge::Bottom, last.bottom)
    }
}
