//! EBU STL, Teletext, and the captions of Japan and Brazil.

mod common;

use common::broadcast::*;
use subtitle_tracer::{
    Align, AssWriter, Channel, Color, Cue, Decoder, Edge, Encoding, Format, Item, Options, Screen,
    TextFile, WarningKind, Writing,
};

const MS: i64 = 1_000_000;

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

fn screens(decoder: &mut Decoder) -> Vec<Screen> {
    let items = std::iter::from_fn(|| decoder.next_item());
    let screens = items.map(|item| match item {
        Item::Screen(screen) => screen,
        other => panic!("{other:?}"),
    });
    screens.collect()
}

fn read(decoder: &mut Decoder, packet: &[u8], start: i64) -> Vec<Screen> {
    decoder.push(packet, None, start * MS, None).unwrap();
    screens(decoder)
}

fn texts(cues: &[Cue]) -> Vec<String> {
    cues.iter().map(Cue::plain_text).collect()
}

/// The time in milliseconds, and the texts.
fn short(screens: &[Screen]) -> Vec<(i64, Vec<String>)> {
    let short = |screen: &Screen| (screen.start / MS, texts(&screen.cues));
    screens.iter().map(short).collect()
}

const BLOCK: Block = Block {
    number: 0,
    set: 0,
    start: 25,
    end: 60,
    row: 20,
    align: 2,
    text: b"Moonforge",
};

fn stl_file(header: Vec<u8>, blocks: &[Block]) -> TextFile {
    let mut data = header;
    data.extend(blocks.iter().flat_map(Block::bytes));
    assert_eq!(Format::detect(&data), Some(Format::EbuStl));
    TextFile::parse(&data, &Options::default()).unwrap()
}

#[test]
fn stl_text() {
    let long = [b"\x80Whip\x81lash ", &[b'a'; 200][..]].concat();
    let blocks = [
        BLOCK,
        Block {
            number: 1,
            start: 100,
            end: 130,
            align: 3,
            text: b"H\xcdo \xd5\x8a \x8a\x82c\xcaa\x83d",
            ..BLOCK
        },
        Block {
            number: 2,
            start: 150,
            end: 175,
            text: &long,
            ..BLOCK
        },
    ];
    let file = stl_file(stl_header(b'0', "00", "00000000"), &blocks);
    assert_eq!((file.format, file.warnings.len()), (Format::EbuStl, 0));
    let times: Vec<_> = file.cues.iter().map(|cue| (cue.start, cue.end)).collect();
    let time = |start, end| (start * MS, Some(end * MS));
    assert_eq!(
        times,
        [time(1000, 2400), time(4000, 5200), time(6000, 7000)]
    );
    let expected = format!("Whiplash {}", "a".repeat(200));
    assert_eq!(texts(&file.cues), ["Moonforge", "Hő ♪\ncåd", &expected]);
    assert_eq!(file.cues[1].place.align, Align::Right);
    assert!(file.cues[1].text[1].look.underline && !file.cues[1].text[2].look.underline);
    assert!(file.cues[2].text[0].look.italic && !file.cues[2].text[1].look.italic);
}

#[test]
fn stl_for_teletext() {
    let text = b"\x0d\x03\x0b\x0bMoonforge\x07is\x0a\x0a\x8a\x8a\x0d\x0b\x0bopen\x0a\x0a";
    let blocks = [
        Block { text, ..BLOCK },
        Block {
            text: b"\x0b\x0bup",
            row: 1,
            ..BLOCK
        },
    ];
    let file = stl_file(stl_header(b'1', "00", "00000000"), &blocks);
    assert_eq!(texts(&file.cues), ["Moonforge is\nopen", "up"]);
    let [cue, up] = &file.cues[..] else { panic!() };
    assert_eq!(cue.text[0].look.color, Some(Color::rgb(255, 255, 0)));
    // The color ends with its line.
    assert_eq!(cue.text[1].look.color, None);
    // Two lines of double height, from row 20 to 23.
    assert_eq!(cue.place.edge, Edge::Bottom);
    assert!(near(cue.place.y.unwrap(), 0.9));
    assert_eq!(up.place.edge, Edge::Top);
    assert!(near(up.place.y.unwrap(), 0.1));
}

#[test]
fn stl_letters() {
    let blocks = [Block {
        text: b"\xbc\xde\xdd",
        ..BLOCK
    }];
    let text = |letters| texts(&stl_file(stl_header(b'0', letters, "00000000"), &blocks).cues);
    assert_eq!(text("01"), ["Мон"]);
    let mut data = stl_header(b'0', "00", "00000000");
    data.extend(blocks[0].bytes());
    // The file can be wrong about it.
    let options = Options {
        encoding: Some(Encoding::Iso8859_5),
        ..Options::default()
    };
    let file = TextFile::parse(&data, &options).unwrap();
    assert_eq!(texts(&file.cues), ["Мон"]);
}

#[test]
fn stl_sets_and_start() {
    let hour = 90_000;
    let cue = |set, start: u32, end: u32, row| Block {
        number: start as u16,
        set,
        start: 10 * hour + start,
        end: 10 * hour + end,
        row,
        ..BLOCK
    };
    let message = Block {
        start: 0,
        end: 50,
        ..BLOCK
    };
    let blocks = [
        message,
        cue(1, 25, 50, 18),
        cue(2, 50, 75, 20),
        cue(3, 75, 100, 22),
        cue(0, 125, 150, 22),
        cue(0, 200, 200, 22),
    ];
    let file = stl_file(stl_header(b'0', "00", "10000000"), &blocks);
    let times = file.cues.iter();
    let times: Vec<_> = times
        .map(|cue| (cue.start / MS, cue.end.unwrap() / MS))
        .collect();
    // The program starts at 10 hours, and the parts of a set stay until its end.
    assert_eq!(
        times,
        [(1000, 4000), (2000, 4000), (3000, 4000), (5000, 6000)]
    );
    let [warning] = file.warnings[..] else {
        panic!()
    };
    assert_eq!((warning.line, warning.kind), (6, WarningKind::BadTime));
}

fn page_decoder() -> Decoder {
    // An English page, and a Polish one.
    Decoder::new(Format::Teletext, b"eng\x10\x88pol\x10\x89").unwrap()
}

#[test]
fn teletext_pages() {
    let mut decoder = page_decoder();
    let first = [
        title(888, true, 0),
        row(888, 20, 10, b"\x0d\x0b\x0b\x03Moonforge\x07is\x0a\x0a"),
        row(888, 22, 14, b"\x0d\x0b\x0bopen #\x0a\x0a"),
        title(889, true, 0),
        row(889, 2, 5, b"\x0b\x0b[ycie\x0a\x0a"),
        title(800, true, 0),
    ];
    let shown = read(&mut decoder, &teletext(&first), 1000);
    assert_eq!(shown.len(), 2);
    let [screen, polish] = &shown[..] else {
        panic!()
    };
    assert_eq!(screen.channel, Channel::Teletext(888));
    assert_eq!(texts(&screen.cues), ["Moonforge is\nopen £"]);
    let cue = &screen.cues[0];
    assert_eq!((cue.start, cue.end), (1000 * MS, None));
    assert_eq!(
        (cue.place.align, cue.place.edge),
        (Align::Center, Edge::Bottom)
    );
    assert!(near(cue.place.y.unwrap(), 0.9));
    assert_eq!(cue.text[0].look.color, Some(Color::rgb(255, 255, 0)));
    assert!(near(cue.text[0].look.size.unwrap(), 1.6 / 23.0));
    assert_eq!(polish.channel, Channel::Teletext(889));
    assert_eq!(texts(&polish.cues), ["Życie"]);
    let place = &polish.cues[0].place;
    assert_eq!((place.align, place.edge), (Align::Left, Edge::Top));
    assert!(near(place.area.unwrap().0, 0.1 + 0.8 * 7.0 / 40.0));

    // Pages come again and again.
    assert_eq!(read(&mut decoder, &teletext(&first), 1500), []);
    // More text without erasing, and then nothing.
    let more = [
        title(888, false, 0),
        row(888, 22, 14, b"\x0d\x0b\x0bshut\x0a\x0a"),
        title(800, true, 0),
    ];
    let shown = read(&mut decoder, &teletext(&more), 2000);
    assert_eq!(
        short(&shown),
        [(2000, vec!["Moonforge is\nshut".to_owned()])]
    );
    let end = [title(888, true, 0), title(800, true, 0)];
    let shown = read(&mut decoder, &teletext(&end), 3000);
    assert_eq!(short(&shown), [(3000, vec![])]);
}

#[test]
fn teletext_over_several_packets() {
    let mut decoder = page_decoder();
    let mut packets = vec![
        teletext(&[title(800, true, 0), title(888, true, 0)]),
        teletext(&[row(888, 20, 9, b"\x0b\x0bWhiplash")]),
        teletext(&[row(888, 21, 9, b"\x0b\x0band Calypso"), title(888, true, 0)]),
    ];
    let mut shown = Vec::new();
    for (i, packet) in (0..).zip(&packets) {
        shown.extend(read(&mut decoder, packet, i * 40));
    }
    // The page belongs to the time of its title.
    let expected = [
        (0, vec!["Whiplash".to_owned()]),
        (0, vec!["Whiplash\nand Calypso".to_owned()]),
    ];
    assert_eq!(short(&shown), expected);
    // Nothing tells yet whether the page is empty.
    decoder.finish();
    assert_eq!(short(&screens(&mut decoder)), [(80, vec![])]);
    // After a seek, a page without its title is left out.
    packets.remove(0);
    decoder.reset();
    assert_eq!(read(&mut decoder, &packets[0], 0), []);
}

#[test]
fn teletext_letters() {
    let show = |lines: &[Vec<u8>]| {
        let lines = [&[title(888, true, 0)], lines, &[title(800, true, 0)]].concat();
        let shown = read(&mut page_decoder(), &teletext(&lines), 0);
        texts(&shown.last().unwrap().cues)
    };
    let text = |text: &[u8]| row(888, 21, 10, &[b"\x0b\x0b", text].concat());
    // An accent, a note and an at sign.
    let more = [
        (61, 4, 0),
        (12, 0x12, b'e'.into()),
        (14, 15, 0x55),
        (15, 16, 42),
    ];
    let lines = [additions(888, &more), text(b"e #*")];
    assert_eq!(show(&lines), ["é ♪@"]);
    // Russian, for this page or for all.
    let russian = [choose_letters(888, 28, 36), text(b"moonforge")];
    assert_eq!(show(&russian), ["моонфорге"]);
    let russian = [choose_letters(888, 29, 36), text(b"moonforge")];
    assert_eq!(show(&russian), ["моонфорге"]);
    // Hebrew is sent from left to right.
    let hebrew = [choose_letters(888, 28, 85), text(b"(42 xz`)")];
    assert_eq!(show(&hebrew), ["(\u{5d0}\u{5ea}\u{5e8} 42)"]);
    // Hidden text, pictures, and what is outside of the box.
    let hidden = [text(b"a\x18bc\x07d\x11xy\x07e\x0a\x0af")];
    assert_eq!(show(&hidden), ["a    d    e"]);
    // One wrong bit in an address and one in a letter.
    let mut broken = text(b"Calypso");
    broken[0] ^= 4;
    broken[16] ^= 1;
    assert_eq!(show(&[broken]), ["Ca ypso"]);
}

#[test]
fn not_teletext() {
    let mut decoder = page_decoder();
    assert!(decoder.push(b"Moonforge", None, 0, None).is_err());
    assert!(decoder.push(&[0x10, 3, 44, 0], None, 0, None).is_err());
}

fn arib_decoder() -> Decoder {
    let mut decoder = Decoder::new(Format::Arib, b"").unwrap();
    assert_eq!(read(&mut decoder, &arib_language(0, b"jpn"), 0), []);
    decoder
}

fn arib_cues(text: &[u8]) -> Vec<Cue> {
    let text = [ARIB_START, text].concat();
    let shown = read(&mut arib_decoder(), &arib(0x80, &text), 0);
    shown.into_iter().last().unwrap().cues
}

#[test]
fn arib_text() {
    // Row 6 and column 4, yellow, hiragana, a kanji, and katakana.
    let cues = arib_cues(b"\x1c\x46\x44\x83\xc4\xad\x37\x6e\x87\x1b\x29\x31\x0e\x22\x79\x0f");
    assert_eq!(texts(&cues), ["つき月アー"]);
    let cue = &cues[0];
    assert_eq!(cue.language.as_deref(), Some("jpn"));
    assert_eq!(cue.text[0].look.color, Some(Color::rgb(255, 255, 0)));
    assert_eq!(cue.text[1].look.color, None);
    assert!(near(cue.text[0].look.size.unwrap(), 40.0 / 540.0));
    assert_eq!(
        (cue.place.align, cue.place.edge),
        (Align::Left, Edge::Bottom)
    );
    // Each letter takes up 40 × 60.
    let start = (170.0 + 4.0 * 40.0) / 960.0;
    assert!(near(cue.place.area.unwrap().0, start));
    let bottom = (30.0 + 7.0 * 60.0 - 12.0) / 540.0;
    assert!(near(cue.place.y.unwrap(), bottom));
}

#[test]
fn arib_lines() {
    // Two lines in the middle of the screen.
    let cues = arib_cues(b"\x1c\x45\x46\xa2\xa4\xa6\x0d\x1c\x46\x45\xa2\xa4\xa6\xa8\xaa");
    assert_eq!(texts(&cues), ["あいう\nあいうえお"]);
    assert_eq!(cues[0].place.align, Align::Center);
    // A reading above a word stays above it.
    let cues = arib_cues(b"\x9b330;380 a\x88\xc4\xad\x8a\x9b330;420 a\x37\x6e\x37\x6e");
    assert_eq!(texts(&cues), ["つき", "月月"]);
    let y: Vec<_> = cues.iter().map(|cue| cue.place.y.unwrap()).collect();
    assert!(near(y[0], 375.0 / 540.0) && near(y[1], 409.0 / 540.0));
    assert!(near(cues[0].text[0].look.size.unwrap(), 20.0 / 540.0));
}

#[test]
fn arib_letters() {
    // Narrow and wide letters of the alphabet, and those of the program.
    let cues = arib_cues(b"\x1c\x41\x41\x0eab\x89cd\x0f\x23\x41 \x23\x42\x1b\x2a\x20\x41\xa1");
    assert_eq!(texts(&cues), ["ａｂcdA B〓"]);
    // The sets that a short code chooses.
    let cues = arib_cues(b"\x1c\x41\x41\x1d\x6e\x22\x7a\x89\xb1");
    assert_eq!(texts(&cues), ["ア。1"]);
    // Symbols of television, the last of which has no letter in Unicode.
    let cues = arib_cues(b"\x1c\x41\x41\x7a\x56\x7c\x3a\x7c\x3f\x7c\x58");
    assert_eq!(texts(&cues), ["🈑氏新〓"]);
    // A dark box, then a red one, a line, and a letter that comes three times.
    let cues = arib_cues(b"\x1c\x41\x41\x90\x20\x44\x90\x51\xa4\x90\x52\x9a\x98\x43\xa2");
    assert_eq!(texts(&cues), ["いあああ"]);
    let [dark, red] = &cues[0].text[..] else {
        panic!()
    };
    assert_eq!((dark.look.background, dark.look.underline), (None, false));
    let half = Color {
        a: 128,
        ..Color::rgb(255, 0, 0)
    };
    assert_eq!(
        (red.look.background, red.look.underline),
        (Some(half), true)
    );
}

#[test]
fn arib_times() {
    let mut decoder = arib_decoder();
    let text = [
        ARIB_START,
        b"\x1c\x46\x44\xa2\x9d\x20\x4a\xa4\x9d\x20\x54\x0c",
    ]
    .concat();
    let shown = read(&mut decoder, &arib(0x80, &text), 1000);
    let one = |text: &str| vec![text.to_owned()];
    assert_eq!(
        short(&shown),
        [(1000, one("あ")), (2000, one("あい")), (4000, vec![])]
    );
    assert_eq!(shown[0].channel, Channel::Arib(1));

    // Announcements have a screen of their own.
    let shown = read(&mut decoder, &arib(0x81, b"\x0c\xa2"), 5000);
    assert_eq!(shown[0].channel, Channel::AribNotice(1));
    let shown = read(&mut decoder, &arib(0x80, b"\x0c\xa6"), 5000);
    // Without a place, it is up to the player.
    assert_eq!(
        (shown[0].cues[0].place.y, shown[0].cues[0].text[0].look.size),
        (None, None)
    );
    // The next program starts with an empty screen.
    assert_eq!(read(&mut decoder, &arib_language(0, b"jpn"), 6000), []);
    let shown = read(&mut decoder, &arib_language(1, b"jpn"), 7000);
    assert_eq!(short(&shown), [(7000, vec![])]);
}

#[test]
fn arib_vertical() {
    let shown = read(&mut arib_decoder(), &arib(0x80, b"\x0c\x9b8 S\xa2\xa4"), 0);
    let cue = &shown[0].cues[0];
    assert_eq!(cue.place.writing, Writing::VerticalFromRight);
    assert_eq!(cue.plain_text(), "あい");
}

#[test]
fn brazilian() {
    let mut decoder = Decoder::new(Format::from_matroska("S_ARIBSUB").unwrap(), b"").unwrap();
    read(&mut decoder, &arib_language(0, b"por"), 0);
    let text = [ARIB_START, b"\x1c\x46\x44Can\xe7\xe3o \x1d\x21"].concat();
    let shown = read(&mut decoder, &arib(0x80, &text), 0);
    assert_eq!(texts(&shown[0].cues), ["Canção ♪"]);
    let packet = AssWriter::new(1920, 1080).packet(&shown[0].cues[0], 0);
    assert!(packet.ends_with("Canção ♪"), "{packet}");
}
