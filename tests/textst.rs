//! The text subtitles of Blu-ray discs.

mod common;

use common::textst::*;
use subtitle_tracer::{
    Align, AssWriter, Color, Cue, Decoder, Edge, Format, Item, Options, TextFile, WarningKind,
};

const SECOND: i64 = 1_000_000_000;

fn near(a: Option<f64>, b: f64) -> bool {
    a.is_some_and(|a| (a - b).abs() < 1e-9)
}

fn read(decoder: &mut Decoder, packet: &[u8], end: Option<i64>) -> Vec<Cue> {
    decoder.push(packet, None, 10 * SECOND, end).unwrap();
    cues(decoder)
}

fn cues(decoder: &mut Decoder) -> Vec<Cue> {
    let items = std::iter::from_fn(|| decoder.next_item());
    let cues = items.map(|item| match item {
        Item::Text(cue) => cue,
        other => panic!("{other:?}"),
    });
    cues.collect()
}

fn short(cues: &[Cue]) -> Vec<(i64, i64, String)> {
    let cues = cues.iter();
    cues.map(|cue| {
        let (start, end) = (cue.start / SECOND, cue.end.unwrap() / SECOND);
        (start, end, cue.plain_text())
    })
    .collect()
}

#[test]
fn text_and_looks() {
    let data = file(&dialogs());
    assert_eq!(Format::detect(&data), Some(Format::TextSt));
    let file = TextFile::parse(&data, &Options::default()).unwrap();
    assert_eq!((file.format, file.warnings.len()), (Format::TextSt, 0));
    let text = |start, end, text: &str| (start, end, text.to_owned());
    let expected = [
        text(1, 3, "Moonforge is\nöffen!"),
        text(4, 5, "Whiplash"),
        text(4, 5, "Calypso"),
        text(5, 6, "red"),
    ];
    assert_eq!(short(&file.cues), expected);

    let [first, bottom, top, red] = &file.cues[..] else {
        panic!()
    };
    let white = Some(Color::rgb(255, 255, 255));
    let [name, is, open, mark] = [0, 1, 2, 3].map(|i| &first.text[i]);
    assert_eq!((name.look.color, name.look.background), (white, None));
    assert!(near(name.look.size, 0.05) && near(mark.look.size, 0.025));
    let yellow = is.look.color.unwrap();
    assert!(
        yellow.r > 250 && yellow.g > 220 && yellow.b < 10,
        "{yellow:?}"
    );
    assert!(is.look.italic && !name.look.italic);
    // The look is the first one again.
    assert_eq!((open.look.italic, open.look.color), (false, white));
    assert!(red.text[0].look.color.unwrap().g < 10);

    let place = &bottom.place;
    assert_eq!((place.align, place.edge), (Align::Center, Edge::Bottom));
    assert!(near(place.y, 1020.0 / 1080.0));
    assert!(near(place.area.map(|area| area.0), 160.0 / 1920.0));
    assert!(near(place.area.map(|area| area.1), 1760.0 / 1920.0));
    let place = &top.place;
    assert_eq!((place.align, place.edge), (Align::Left, Edge::Top));
    assert!(near(place.y, 0.05));
    let look = &top.text[0].look;
    let half = Color {
        a: 128,
        ..Color::rgb(0, 0, 0)
    };
    assert_eq!((look.bold, look.background), (true, Some(half)));
    assert!(top.is_forced && !bottom.is_forced);

    let packet = AssWriter::new(1920, 1080).packet(bottom, 0);
    assert!(packet.starts_with("0,0,Default,,160,160,60,,"), "{packet}");
}

#[test]
fn packets() {
    let format = Format::from_matroska("S_HDMV/TEXTST").unwrap();
    let styles = styles();
    let with_head = segment(0x81, &styles);
    // Old files of MakeMKV have a language before and a number after the styles.
    let old = [&[1], &with_head[..], &[0, 3]].concat();
    let [first, _, red] = dialogs();
    let packet = segment(0x82, &first);
    let mut results = Vec::new();
    for config in [&styles, &with_head, &old] {
        for packet in [&first, &packet] {
            let mut decoder = Decoder::new(format, config).unwrap();
            // These colors do not stay.
            read(&mut decoder, &red, None);
            results.push(read(&mut decoder, packet, None));
        }
    }
    // A transport stream has everything in its packets.
    let mut decoder = Decoder::new(format, b"").unwrap();
    assert_eq!(read(&mut decoder, &with_head, None), []);
    results.push(read(&mut decoder, &packet, None));
    // Its own end only counts if nothing else tells it.
    let text = "Moonforge is\nöffen!".to_owned();
    assert_eq!(short(&results[0]), [(10, 12, text.clone())]);
    assert!(results.iter().all(|result| *result == results[0]));
    let longer = read(&mut decoder, &packet, Some(5 * SECOND));
    assert_eq!(short(&longer), [(10, 15, text)]);

    // Positions are pixels of the video.
    decoder.set_size(3840, 2160);
    let cues = read(&mut decoder, &packet, None);
    assert!(near(cues[0].place.y, 1020.0 / 2160.0));
    assert!(near(cues[0].text[0].look.size, 0.025));
}

#[test]
fn damaged() {
    let [first, second, _] = dialogs();
    let text = |style, end| dialog([1, end], &[], &[(0, style, piece(1, b"Calypso"))]);
    let strange = dialog([7, 8], &[], &[(0, 0, piece(1, b"d\xe9j\xe0"))]);
    let mut data = file(&[text(7, 2), text(0, 1), strange, second, first]);
    data.truncate(data.len() - 4);
    let file = TextFile::parse(&data, &Options::default()).unwrap();
    let warnings: Vec<_> = file.warnings.iter().map(|w| (w.line, w.kind)).collect();
    let expected = [
        (1, WarningKind::UnknownLine),
        (2, WarningKind::BadTime),
        (3, WarningKind::Encoding),
        (5, WarningKind::UnknownLine),
    ];
    assert_eq!(warnings, expected);
    // A text without its style is still shown.
    let texts: Vec<_> = file.cues.iter().map(Cue::plain_text).collect();
    assert_eq!(texts, ["Calypso", "Whiplash", "Calypso", "déjà"]);

    let mut decoder = Decoder::new(Format::TextSt, &styles()).unwrap();
    let mut cut = dialogs()[0].clone();
    cut.truncate(cut.len() - 4);
    assert!(decoder.push(&cut, None, 0, None).is_err());
    assert_eq!(cues(&mut decoder)[0].plain_text(), "Moonforge is\nöffen");
    assert!(decoder.push(b"Moonforge", None, 0, None).is_err());
}
