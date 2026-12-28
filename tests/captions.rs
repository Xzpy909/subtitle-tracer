//! The captions of American television.

mod common;

use common::captions::*;
use subtitle_tracer::{
    Align, AssWriter, Channel, Color, Cue, Decoder, Edge, Format, Item, Options, Screen, TextFile,
    Writing,
};

const MS: i64 = 1_000_000;
const FRAME: i64 = 1001 * MS / 30;

fn boxed(kind: &[u8; 4], contents: &[u8]) -> Vec<u8> {
    let size = contents.len() as u32 + 8;
    [&size.to_be_bytes()[..], kind, contents].concat()
}

fn screens(decoder: &mut Decoder) -> Vec<Screen> {
    let items = std::iter::from_fn(|| decoder.next_item());
    let screens = items.map(|item| match item {
        Item::Screen(screen) => screen,
        other => panic!("{other:?}"),
    });
    screens.collect()
}

fn bytes(pairs: &[[u8; 2]]) -> Vec<u8> {
    pairs.iter().copied().flat_map(odd).collect()
}

/// Reads pairs that all come with one packet.
fn read(decoder: &mut Decoder, pairs: &[[u8; 2]]) -> Vec<Screen> {
    let data = boxed(b"cdat", &bytes(pairs));
    decoder.push(&data, None, 0, None).unwrap();
    screens(decoder)
}

fn old() -> Decoder {
    Decoder::new(Format::Cea608Mp4, b"").unwrap()
}

/// What can be seen after some pairs.
fn show(pairs: &[[u8; 2]]) -> Vec<Cue> {
    let screens = read(&mut old(), pairs);
    screens.into_iter().last().map_or(vec![], |last| last.cues)
}

fn texts(cues: &[Cue]) -> Vec<String> {
    let text = |cue: &Cue| cue.plain_text().replace('\u{a0}', " ");
    cues.iter().map(text).collect()
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

#[test]
fn text_that_is_prepared() {
    let cues = show(&pop_on(&[
        (0, 0, "Up"),
        (13, 4, "Moonforge"),
        (14, 4, "it is"),
    ]));
    assert_eq!(texts(&cues), ["Up", "Moonforge\nit is"]);
    let (up, down) = (&cues[0].place, &cues[1].place);
    assert_eq!((up.edge, up.align), (Edge::Top, Align::Left));
    assert!(near(up.y.unwrap(), 0.1) && near(up.area.unwrap().0, 0.1));
    assert_eq!((down.edge, down.align), (Edge::Bottom, Align::Left));
    assert!(near(down.y.unwrap(), 0.9) && near(down.area.unwrap().0, 0.2));
    // White text and the black background are up to the player.
    let look = &cues[0].text[0].look;
    assert_eq!((look.color, look.background), (None, None));
    assert!(near(look.size.unwrap(), 0.8 / 15.0));
}

#[test]
fn which_side_is_even() {
    let align = |rows: &[(u8, u8, &str)]| show(&pop_on(rows))[0].place.align;
    assert_eq!(align(&[(14, 8, "sixteen letters!")]), Align::Center);
    assert_eq!(
        align(&[(13, 0, "twelve chars"), (14, 4, "four")]),
        Align::Center
    );
    assert_eq!(align(&[(13, 0, "eight ch"), (14, 4, "four")]), Align::Right);
    assert_eq!(align(&[(13, 0, "a"), (14, 0, "many letters")]), Align::Left);
    // Otherwise, the columns are kept.
    let rows = [(13, 0, "twelve chars"), (14, 8, "a longer line")];
    let cues = show(&pop_on(&rows));
    assert_eq!(cues[0].place.align, Align::Left);
    assert_eq!(texts(&cues), ["twelve chars\n        a longer line"]);
}

#[test]
fn letters_and_looks() {
    let mut pairs = vec![POP_ON, address(14, 0)];
    pairs.extend(letters("a*\\ e"));
    pairs.extend([
        // A letter that replaces the one before, twice.
        [0x12, 0x21],
        [0x12, 0x21],
        // A note, sent twice.
        [0x11, 0x37],
        [0x11, 0x37],
        // Red and underlined, then italic, which stays red.
        [0x11, 0x29],
    ]);
    pairs.extend(letters("red "));
    pairs.push([0x11, 0x2e]);
    pairs.extend(letters("it "));
    // Half transparent blue behind the text, in place of the space before.
    pairs.push([0x10, 0x25]);
    pairs.extend(letters("on"));
    pairs.push(SHOW);
    let cues = show(&pairs);
    assert_eq!(texts(&cues), ["aáé É♪ red  it on"]);
    let look = |text: &str| {
        let mut spans = cues[0].text.iter();
        let span = spans.find(|span| span.text.contains(text)).unwrap();
        span.look.clone()
    };
    let red = Some(Color::rgb(255, 0, 0));
    assert!(look("red").underline && !look("red").italic && look("red").color == red);
    assert!(!look("it").underline && look("it").italic && look("it").color == red);
    let blue = Color {
        a: 128,
        ..Color::rgb(0, 0, 255)
    };
    assert_eq!(look("on").background, Some(blue));
}

#[test]
fn corrections() {
    let mut pairs = vec![POP_ON, address(14, 0)];
    pairs.extend(letters("One wrong"));
    // Back by one letter, twice, because nothing comes twice in between.
    pairs.extend([[0x14, 0x21], [0x14, 0x21], [0, 0], [0x14, 0x21]]);
    pairs.extend(letters("te"));
    // Delete the rest from here on.
    pairs.extend([address(14, 4), [0x14, 0x24]]);
    pairs.extend([address(13, 0), [0x17, 0x22]]);
    // The last column is written again and again.
    pairs.extend(letters("0123456789012345678901234567890123456789"));
    pairs.push(SHOW);
    let expected = "  01234567890123456789012345678\u{39}\nOne";
    assert_eq!(texts(&show(&pairs)), [expected]);
}

#[test]
fn text_that_moves_up() {
    let mut decoder = old();
    let mut line = |text: &str| {
        let mut pairs = vec![[0x14, 0x25], NEW_LINE, address(14, 0)];
        pairs.extend(letters(text));
        let screens = read(&mut decoder, &pairs);
        assert_eq!(screens.len(), 1);
        screens[0].cues[0].clone()
    };
    assert_eq!(line("One").plain_text(), "One");
    let two = line("two");
    assert_eq!(two.plain_text(), "One\ntwo");
    assert!(near(two.place.y.unwrap(), 0.1 + 0.8 / 15.0 * 13.0));
    assert_eq!(two.place.edge, Edge::Top);
    assert_eq!(line("three").plain_text(), "two\nthree");
    // Another row moves everything there, and fewer or more rows are possible.
    let cues = |screens: Vec<Screen>| screens.last().unwrap().cues.clone();
    let moved = cues(read(&mut decoder, &[address(4, 0)]));
    assert_eq!(texts(&moved), ["two\nthree"]);
    assert!(near(moved[0].place.y.unwrap(), 0.1 + 0.8 / 15.0 * 3.0));
    let more = [[0x14, 0x27], address(0, 0), NEW_LINE, [0x2d, 0x2d]];
    assert_eq!(texts(&cues(read(&mut decoder, &more))), ["two\nthree\n--"]);
    let fewer = cues(read(&mut decoder, &[[0x14, 0x25]]));
    assert_eq!(texts(&fewer), ["three\n--"]);
    // Text that is prepared does not touch it before it is shown.
    let pairs = pop_on(&[(14, 0, "end")]);
    assert_eq!(read(&mut decoder, &pairs[..pairs.len() - 1]), []);
    assert_eq!(texts(&cues(read(&mut decoder, &[SHOW]))), ["end"]);
}

#[test]
fn text_that_appears_as_it_is_written() {
    let mut decoder = old();
    let first = read(&mut decoder, &[PAINT_ON, address(2, 0), *b"On"]);
    assert_eq!(texts(&first[0].cues), ["On"]);
    let second = read(&mut decoder, &[[b'e', 0]]);
    assert_eq!(texts(&second[0].cues), ["One"]);
    assert_eq!(first[0].cues[0].place, second[0].cues[0].place);
    let cleared = read(&mut decoder, &[ERASE]);
    assert_eq!(cleared[0].cues, []);
    // Nothing changes when there was nothing.
    assert_eq!(read(&mut decoder, &[[0, 0], ERASE]), []);
}

#[test]
fn channels() {
    let mut decoder = old();
    let second = |pair: [u8; 2]| {
        if pair[0] < 0x20 {
            [pair[0] | 8, pair[1]]
        } else {
            pair
        }
    };
    let mut pairs = pop_on(&[(14, 0, "One")]);
    pairs.extend(pop_on(&[(14, 0, "Two")]).into_iter().map(second));
    // Data about the program, and text for a page of its own.
    pairs.extend([[1, 3], *b"XY", [15, 0x2a]]);
    pairs.extend([[0x14, 0x2b], *b"XY", NEW_LINE]);
    let mut data = boxed(b"cdat", &bytes(&pairs));
    let third = bytes(&pop_on(&[(14, 0, "Three")]));
    data.extend(boxed(b"cdt2", &third));
    decoder.push(&data, None, 0, None).unwrap();
    let shown: Vec<_> = screens(&mut decoder)
        .iter()
        .map(|screen| (screen.channel, texts(&screen.cues).concat()))
        .collect();
    let expected = [(1, "One"), (2, "Two"), (3, "Three")];
    assert_eq!(
        shown,
        expected.map(|(n, text)| (Channel::Cea608(n), text.to_owned()))
    );
}

#[test]
fn times_in_a_sample() {
    let mut decoder = old();
    let mut pairs = pop_on(&[(14, 0, "ab")]);
    pairs.extend([[0, 0], ERASE]);
    let data = boxed(b"cdat", &bytes(&pairs));
    decoder.push(&data, None, 0, Some(20 * FRAME)).unwrap();
    let starts: Vec<_> = screens(&mut decoder).iter().map(|s| s.start).collect();
    assert_eq!(starts, [4 * FRAME, 6 * FRAME]);
    // They come faster if there is no time.
    decoder.reset();
    decoder.push(&data, None, 0, Some(7000)).unwrap();
    let starts: Vec<_> = screens(&mut decoder).iter().map(|s| s.start).collect();
    assert_eq!(starts, [4000, 6000]);
    assert!(decoder.push(b"Moonforge", None, 0, None).is_err());
}

fn new() -> Decoder {
    Decoder::new(Format::Cea708Mp4, b"").unwrap()
}

/// Reads one packet of a service at a time in thousandths of a second.
fn push(decoder: &mut Decoder, number: u8, time: i64, data: &[u8]) -> Vec<Screen> {
    let packet = distribution_packet(&service(number, 1, data));
    decoder
        .push(&boxed(b"ccdp", &packet), None, time * MS, None)
        .unwrap();
    screens(decoder)
}

fn last(screens: &[Screen]) -> &[Cue] {
    &screens.last().unwrap().cues
}

#[test]
fn windows() {
    let mut decoder = new();
    // At the bottom in the middle, and centered.
    let data = [window(1, [105, 75], 7, 2, 20, 3), b"One\rtwo".to_vec()].concat();
    let first = push(&mut decoder, 0, 0, &data);
    assert_eq!(first[0].channel, Channel::Cea708(1));
    let cue = &last(&first)[0];
    assert_eq!(cue.plain_text(), "One\ntwo");
    assert_eq!(
        (cue.place.align, cue.place.edge),
        (Align::Center, Edge::Top)
    );
    let area = cue.place.area.unwrap();
    assert!(near(area.0 + area.1, 1.0));
    assert!(near(cue.place.y.unwrap(), 0.9 - 1.6 / 15.0));
    // A new line moves the others up. A second window is above.
    let data = [
        b"\rthree".to_vec(),
        window(2, [0, 0], 0, 1, 20, 1),
        b"Up".to_vec(),
    ]
    .concat();
    let second = push(&mut decoder, 1, 1000, &data);
    assert_eq!(texts(last(&second)), ["two\nthree", "Up"]);
    // Hide the first, show it again, and delete the second.
    assert_eq!(
        texts(last(&push(&mut decoder, 2, 2000, &[0x8a, 2]))),
        ["Up"]
    );
    let both = push(&mut decoder, 3, 3000, &[0x8b, 2, 0x8c, 4]);
    assert_eq!(texts(last(&both)), ["two\nthree"]);
    // Text for a window that does not exist is lost.
    assert_eq!(push(&mut decoder, 0, 4000, b"lost"), []);
    // Back to the first one, whose text is cleared.
    let data = [&[0x81, 0x88, 2][..], b"ab\x08c"].concat();
    assert_eq!(texts(last(&push(&mut decoder, 1, 5000, &data))), ["ac"]);
    assert_eq!(last(&push(&mut decoder, 2, 6000, &[0x8f])), []);
}

#[test]
fn looks_of_windows() {
    let mut decoder = new();
    let mut data = window(0, [0, 0], 0, 3, 30, 1);
    data.extend([0x90, 0x04, 0xc0]); // Small, italic, underlined
    data.extend([0x91, 0x3c, 0x80 | 1, 0]); // Yellow on half transparent dark blue
    data.push(b'a');
    data.extend([0x90, 0x05, 0, 0x91, 0x3f, 0xc0, 0]); // Normal, no background
    data.extend([0x92, 2, 4]);
    data.extend([0xe9, 0x10, 0x39, 0x7f, 0x18, 0x30, 0x42]);
    data.extend([0x97, 0x20, 0, 0x0c, 0]); // The window is red.
    let shown = push(&mut decoder, 0, 0, &data);
    let cue = &last(&shown)[0];
    assert_eq!(texts(last(&shown)), ["a\n\n    é™♪あ"]);
    let (first, other) = (&cue.text[0].look, &cue.text.last().unwrap().look);
    assert!(first.italic && first.underline);
    assert_eq!(first.color, Some(Color::rgb(255, 255, 0)));
    let background = Color {
        r: 0,
        g: 0,
        b: 85,
        a: 128,
    };
    assert_eq!(first.background, Some(background));
    assert!(near(first.size.unwrap(), 0.8 / 15.0 * 0.7));
    assert_eq!((other.color, other.italic), (None, false));
    assert_eq!(other.background, Some(Color::rgb(255, 0, 0)));
}

#[test]
fn long_lines_and_directions() {
    let mut decoder = new();
    // Style 4 breaks lines.
    let data = [window(0, [0, 0], 0, 2, 8, 4), b"One of two lines".to_vec()].concat();
    let shown = push(&mut decoder, 0, 0, &data);
    assert_eq!(texts(last(&shown)), ["two\nlines"]);
    // From top to bottom, with new lines on the left.
    let mut data = window(0, [0, 0], 0, 2, 8, 1);
    data.extend([0x0c, 0x97, 0, 0, 0x20, 0]);
    data.extend(b"a\rb");
    let shown = push(&mut decoder, 1, 0, &data);
    assert_eq!(last(&shown)[0].place.writing, Writing::VerticalFromRight);
    // Text moves down, so new lines are on top.
    let mut data = vec![0x0c, 0x97, 0, 0, 0x08, 0];
    data.extend(b"a\rb");
    assert_eq!(texts(last(&push(&mut decoder, 2, 0, &data))), ["b\na"]);
}

#[test]
fn waiting() {
    let mut decoder = new();
    let start = window(0, [0, 0], 0, 1, 30, 1);
    // One second before the next letter.
    let data = [&start[..], b"a\x8d\x0ab"].concat();
    assert_eq!(texts(last(&push(&mut decoder, 0, 0, &data))), ["a"]);
    assert_eq!(push(&mut decoder, 1, 900, b"c"), []);
    assert_eq!(texts(last(&push(&mut decoder, 2, 1000, b""))), ["abc"]);
    // A code ends it. It is not one inside of another code.
    assert_eq!(push(&mut decoder, 3, 2000, b"\x8d\x32d\x92\x00\x8e"), []);
    let shown = push(&mut decoder, 0, 2100, b"\x8e");
    assert_eq!(texts(last(&shown)), ["abcd"]);
}

#[test]
fn split_codes() {
    // A code that goes on in the next packet, and one of which the rest is lost.
    let mut decoder = new();
    let start = window(0, [0, 0], 0, 1, 30, 1);
    assert_eq!(push(&mut decoder, 0, 0, &start[..3]), []);
    let rest = [&start[3..], b"a\x91\x3f"].concat();
    assert_eq!(texts(last(&push(&mut decoder, 1, 0, &rest))), ["a"]);
    assert_eq!(texts(last(&push(&mut decoder, 3, 0, b"b"))), ["ab"]);
}

/// Packets of a video in the order of the file, with the time of their picture.
fn video(format: Format, groups_of: &dyn Fn(i64) -> Vec<u8>) -> Vec<(i64, Vec<u8>)> {
    // I, P, B, B, P, B, B…
    let order = (0..60).map(|i| match i % 3 {
        _ if i == 0 => 0,
        1 => i + 2,
        _ => i - 1,
    });
    let packet = |time: i64| {
        let groups = groups_of(time);
        let with_size = |unit: Vec<u8>| [&(unit.len() as u32).to_be_bytes(), &unit[..]].concat();
        let picture = vec![0x02, 1, 1, 1];
        match format {
            Format::H264Captions => {
                let unit = [vec![6], message(&groups)].concat();
                [with_size(unit), with_size(picture)].concat()
            }
            Format::HevcCaptions => {
                let unit = [vec![39 << 1, 1], message(&groups)].concat();
                [&[0, 0, 0, 1], &unit[..], &[0, 0, 1], &picture].concat()
            }
            _ => {
                let count = 0x40 | (groups.len() / 3) as u8;
                let head = [0, 0, 1, 0, 9, 0, 0, 1, 0xb2, b'G', b'A', b'9', b'4', 3];
                [&head[..], &[count, 255], &groups, &[255, 0, 0, 1, 1, 9]].concat()
            }
        }
    };
    order.map(|time| (time, packet(time))).collect()
}

#[test]
fn captions_in_videos() {
    // One pair for each picture.
    let mut pairs = pop_on(&[(13, 0, "Moonforge"), (14, 0, "is open")]);
    pairs.extend([[0, 0]; 9]);
    pairs.extend([ERASE, POP_ON, address(14, 0), *b"ok", SHOW]);
    let groups_of = |time: i64| {
        let pair = *pairs.get(time as usize).unwrap_or(&[0, 0]);
        let service_data = match time {
            5 => window(0, [0, 0], 0, 1, 30, 1),
            6 => b"New".to_vec(),
            _ => vec![],
        };
        [groups(&[pair]), service(time as u8 & 3, 1, &service_data)].concat()
    };
    let show = pairs.iter().position(|pair| *pair == SHOW).unwrap() as i64;
    let config = [1, 100, 0, 30, 0xff];
    for (format, config) in [
        (Format::H264Captions, &config[..]),
        (Format::HevcCaptions, b""),
        (Format::Mpeg2Captions, b""),
    ] {
        for duration in [None, Some(FRAME)] {
            let mut decoder = Decoder::new(format, config).unwrap();
            let mut late = 0;
            let mut all = Vec::new();
            for (i, (time, data)) in video(format, &groups_of).iter().enumerate() {
                decoder.push(data, None, time * FRAME, duration).unwrap();
                for screen in screens(&mut decoder) {
                    late = late.max(i as i64 - screen.start / FRAME);
                    all.push(screen);
                }
            }
            let is_exact = duration.is_some();
            assert!(late <= if is_exact { 14 } else { 17 }, "{late}");
            decoder.finish();
            all.extend(screens(&mut decoder));
            let of = |channel| {
                let screens = all.iter().filter(move |screen| screen.channel == channel);
                screens
                    .map(|screen| (screen.start / FRAME, texts(&screen.cues).concat()))
                    .collect::<Vec<_>>()
            };
            let expected = [
                (show, "Moonforge\nis open"),
                (show + 10, ""),
                (show + 14, "ok"),
            ];
            let expected = expected.map(|(time, text)| (time, text.to_owned()));
            assert_eq!(of(Channel::Cea608(1)), expected, "{format:?}");
            assert_eq!(of(Channel::Cea708(1)), [(6, "New".to_owned())]);
        }
    }
}

#[test]
fn captions_of_dvds() {
    let mut decoder = Decoder::new(Format::Mpeg2Captions, b"").unwrap();
    let pairs = [&pop_on(&[(14, 0, "Disc")])[..], &[[0, 0]; 4]].concat();
    let mut data = vec![0, 0, 1, 0xb2, b'C', b'C', 1, 0xf8, 0x9e];
    for pair in &pairs {
        // The second field says that it is the first one too.
        let ([a, b], [c, d]) = (odd(*pair), odd([0, 0]));
        data.extend([0xff, a, b, 0xff, c, d]);
    }
    data.extend([0, 0, 0, 1, 0]);
    decoder.push(&data, None, 0, None).unwrap();
    assert_eq!(decoder.next_item(), None);
    decoder.finish();
    let screens = screens(&mut decoder);
    assert_eq!(screens.len(), 1);
    assert_eq!(texts(&screens[0].cues), ["Disc"]);
    assert_eq!(screens[0].start, 5 * FRAME);
}

/// After a seek, nothing is shown that would look different otherwise.
#[test]
fn seeking() {
    let mut pairs = Vec::new();
    for text in ["One", "Two!", "Three", "Four"] {
        let mut caption = pop_on(&[(13, 0, text), (14, 0, "more")]);
        // Not everyone clears the hidden screen, but then the other one.
        if text == "Three" {
            caption.remove(0);
            caption.insert(caption.len() - 1, ERASE);
        }
        pairs.extend(caption);
    }
    let run = |decoder: &mut Decoder, from: usize| {
        let mut screens_of = Vec::new();
        for (i, &pair) in pairs.iter().enumerate().skip(from) {
            let data = boxed(b"cdat", &odd(pair));
            decoder.push(&data, None, i as i64, None).unwrap();
            screens_of.extend(screens(decoder));
        }
        screens_of
    };
    let mut decoder = old();
    let all = run(&mut decoder, 0);
    assert_eq!(all.len(), 5);
    for from in 1..pairs.len() {
        decoder.reset();
        for screen in run(&mut decoder, from) {
            assert!(all.contains(&screen), "{from}: {screen:?}");
        }
        if from < 10 {
            decoder.reset();
            assert_eq!(run(&mut decoder, from)[0], all[1]);
        }
    }
}

fn parse(text: &str, channel: Option<Channel>) -> TextFile {
    let options = Options {
        channel,
        ..Options::default()
    };
    let file = TextFile::parse(text.as_bytes(), &options).unwrap();
    assert_eq!(file.warnings, []);
    file
}

fn frames(file: &TextFile) -> Vec<(i64, i64, String)> {
    let cues = file.cues.iter().map(|cue| {
        let frame = |time: i64| (time + 1) / FRAME;
        (frame(cue.start), frame(cue.end.unwrap()), cue.plain_text())
    });
    cues.collect()
}

#[test]
fn scc_files() {
    let file = parse(&scc(), None);
    assert_eq!(
        (file.format, &file.channels[..]),
        (Format::Scc, &[Channel::Cea608(1)][..])
    );
    let expected = [
        (47, 90, "Moonforge\nis open"),
        (126, 182, "One"),
        (182, 242, "One\ntwo"),
        (242, 300, "two\nthree"),
        (334, 390, "slowly"),
    ];
    let ours = frames(&file);
    let ours: Vec<_> = ours
        .iter()
        .map(|(a, b, text)| (*a, *b, &text[..]))
        .collect();
    assert_eq!(ours, expected);
    let script = AssWriter::new(1920, 1080).script(&file.cues);
    assert!(script.contains("Dialogue: 0,0:00:01.56,0:00:03.00,Default,,384,1,108,,{\\an1\\fs57.60}Moonforge\\Nis open"), "{script}");
}

#[test]
fn times_of_scc_files() {
    let start = |time: &str| {
        let line = scc_line(time, &[PAINT_ON, address(14, 0), *b"ab"]);
        let file = parse(&format!("Scenarist_SCC V1.0\n\n{line}"), None);
        file.cues[0].start - 4 * FRAME
    };
    // Counting on is slower than the clock. Some numbers are skipped for that.
    assert!((start("01:00:00:00") - 3_603_600 * MS).abs() < 10);
    assert!((start("01:00:00;00") - 3_599_996_400_000).abs() < 10);
    assert!((start("00:01:00;02") - 1800 * 100_100_000 / 3).abs() < 10);
    // A line begins before the one before is over.
    let lines = [
        scc_line("00:00:01:00", &pop_on(&[(14, 0, "Moonforge")])),
        scc_line("00:00:01:02", &[ERASE]),
    ];
    let file = parse(&format!("Scenarist_SCC V1.0\n\n{}", lines.concat()), None);
    assert_eq!(frames(&file), [(41, 43, "Moonforge".to_owned())]);
}

#[test]
fn mcc_files() {
    let file = parse(&mcc(), None);
    assert_eq!(file.format, Format::Mcc);
    assert_eq!(file.channels, [Channel::Cea608(1), Channel::Cea708(1)]);
    assert_eq!(frames(&file), [(30, 1800, "Old".to_owned())]);
    let file = parse(&mcc(), Some(Channel::Cea708(1)));
    assert_eq!(frames(&file), [(30, 1800, "New".to_owned())]);
    assert_eq!(parse(&mcc(), Some(Channel::Cea708(2))).cues, []);
    // Letters stand for frequent bytes. Newer files have the field and line.
    let text = "File Format=MacCaption_MCC V2.0\n\nTime Code Rate=30\n\n\
                00:00:01:00.1,9\tT17S174F43000172E4FC9429FC9470FCC162G74000100\n\
                00:00:02:00\t6102038000942C\n00:00:02:00\tx\n";
    let file = TextFile::parse(text.as_bytes(), &Options::default()).unwrap();
    assert_eq!(file.warnings.len(), 1);
    assert_eq!(frames(&file)[0].2, "Ab");
}
