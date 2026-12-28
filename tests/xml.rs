//! TTML, DCSubtitle and USF.

mod common;
mod samples;

use subtitle_tracer::{
    Align, Color, Cue, Decoder, Edge, Format, Item, Options, Picture, TextFile, WarningKind,
    read_ttml_pictures,
};

use samples::xml::{ALL, INTEROP, REEL, TTML, USF};

fn read(text: &str) -> TextFile {
    TextFile::parse(text.as_bytes(), &Options::default()).unwrap()
}

/// A document with this body, and regions in front if there are any.
fn document(attributes: &str, layout: &str, body: &str) -> String {
    format!("<tt {attributes}><head><layout>{layout}</layout></head><body>{body}</body></tt>")
}

fn times(cues: &[Cue]) -> Vec<(i64, i64, String)> {
    let part = |time: i64| time / 1_000_000;
    let cue = |cue: &Cue| (part(cue.start), cue.end.map_or(-1, part), cue.plain_text());
    cues.iter().map(cue).collect()
}

fn expect(text: &str, expected: &[(i64, i64, &str)]) {
    let expected = expected
        .iter()
        .map(|&(start, end, text)| (start, end, text.to_owned()));
    assert_eq!(times(&read(text).cues), expected.collect::<Vec<_>>());
}

#[test]
fn times_and_text() {
    for (format, text, expected) in ALL {
        assert_eq!(Format::detect(text.as_bytes()), Some(format));
        assert_eq!(read(text).warnings, [], "{format:?}");
        expect(text, expected);
        let utf16: Vec<u8> = "\u{feff}"
            .encode_utf16()
            .chain(text.encode_utf16())
            .flat_map(u16::to_le_bytes)
            .collect();
        let file = TextFile::parse(&utf16, &Options::default()).unwrap();
        assert_eq!(file.cues, read(text).cues);
    }
}

#[test]
fn ttml_styles() {
    let cues = read(TTML).cues;
    let yellow = Color::rgb(255, 255, 0);
    let first = &cues[0].text;
    assert_eq!(first[0].look.color, Some(yellow));
    let red = Color {
        a: 128,
        ..Color::rgb(255, 0, 0)
    };
    assert!(first[1].look.bold && first[1].look.color == Some(red));
    // A cell is a twentieth. The style is at two elements, and percentages
    // multiply.
    assert_eq!(first[0].look.size, Some(0.05 * 0.8));
    let size = first[1].look.size.unwrap();
    assert!((size - 0.05 * 0.8 * 0.8).abs() < 1e-9);
    assert_eq!(cues[0].language.as_deref(), Some("en"));

    let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-9, "{a} {b}");
    let low = &cues[0].place;
    assert_eq!((low.align, low.edge), (Align::Center, Edge::Bottom));
    near(low.y.unwrap(), 0.9);
    near(low.area.unwrap().0, 0.1);
    near(low.area.unwrap().1, 0.9);
    let high = &cues[3];
    assert_eq!(
        (high.place.align, high.place.edge),
        (Align::Right, Edge::Top)
    );
    near(high.place.y.unwrap(), 0.1 + 0.05 * 0.2);
    near(high.place.area.unwrap().0, 0.1 + 0.1 * 0.8);
    assert!(high.is_forced && !cues[0].is_forced);
}

#[test]
fn ttml_without_places() {
    let file = read(&document("", "", "<p begin='1s' end='2s'>a</p>"));
    assert_eq!(file.cues[0].place, Default::default());
    assert_eq!(file.cues[0].text[0].look, Default::default());
    // Only the alignment, as many programs write it.
    let layout = "<region xml:id='r' tts:displayAlign='after' tts:textAlign='left'/>";
    let file = read(&document(
        "",
        layout,
        "<p region='r' begin='1s' end='2s'>a</p>",
    ));
    assert_eq!(
        (file.cues[0].place.align, file.cues[0].place.y),
        (Align::Left, None)
    );
    // The place at the paragraph, in pixels.
    let body = "<p begin='1s' end='2s' tts:origin='192px 108px' tts:extent='960px 540px'>a</p>";
    let file = read(&document("tts:extent='1920px 1080px'", "", body));
    let place = &file.cues[0].place;
    assert_eq!(
        (place.edge, place.y, place.area),
        (Edge::Top, Some(0.1), Some((0.1, 0.6)))
    );
}

#[test]
fn ttml_positions() {
    let place = |attributes: &str| {
        let layout = format!("<region xml:id='r' tts:extent='50% 20%' {attributes}/>");
        let file = read(&document(
            "",
            &layout,
            "<p region='r' begin='1s' end='2s'>a</p>",
        ));
        let place = &file.cues[0].place;
        let round = |value: f64| (value * 1000.0).round() as i32;
        let area = place.area.map(|(left, right)| (round(left), round(right)));
        (area, place.y.map(round))
    };
    assert_eq!(
        place("tts:position='center'"),
        (Some((250, 750)), Some(400))
    );
    assert_eq!(
        place("tts:position='right 10% bottom 10%'"),
        (Some((450, 950)), Some(720))
    );
    assert_eq!(
        place("tts:position='20% 50%'"),
        (Some((100, 600)), Some(400))
    );
    assert_eq!(
        place("tts:position='bottom left'"),
        (Some((0, 500)), Some(800))
    );
    assert_eq!(
        place("tts:origin='50% 50%' tts:displayAlign='center'"),
        (Some((500, 1000)), Some(600))
    );
}

#[test]
fn ttml_timing() {
    // Text without an end, and times of the elements around.
    expect(&document("", "", "<p>a</p>"), &[(0, -1, "a")]);
    let text = "<div begin='10s' end='20s'><p begin='5s'>a</p><p begin='1s' end='99s'>b</p></div>";
    expect(
        &document("", "", text),
        &[(11000, 15000, "b"), (15000, 20000, "a\nb")],
    );
    // Parts that appear one after another.
    let text = "<p end='3s'>a<span begin='1s'> b</span><span begin='2s'> c</span></p>";
    expect(
        &document("", "", text),
        &[(0, 1000, "a"), (1000, 2000, "a b"), (2000, 3000, "a b c")],
    );
    let text =
        "<div timeContainer='seq'><p dur='1s'>a</p><p begin='1s' dur='2s'>b</p><p>c</p></div>";
    expect(
        &document("", "", text),
        &[(0, 1000, "a"), (2000, 4000, "b"), (4000, -1, "c")],
    );
    // Each part of a sequence is as long as what is inside.
    let text =
        "<div timeContainer='seq'><div><p end='1s'>a</p>\n<p end='2s'>b</p></div><p>c</p></div>";
    expect(
        &document("", "", text),
        &[(0, 1000, "a\nb"), (1000, 2000, "b"), (2000, -1, "c")],
    );
    // The start of a program on tape.
    let text = "<tt timeBase='smpte' frameRate='25'><head><metadata><documentStartOfProgramme>10:00:00:00\
                </documentStartOfProgramme></metadata></head><body><p begin='10:00:01:00' end='10:00:02:05'>a</p></body></tt>";
    expect(text, &[(1000, 2200, "a")]);
}

#[test]
fn ttml_details() {
    let text = "<p end='1s'><span tts:ruby='container'><span tts:ruby='base'>月</span>\
                <span tts:ruby='text'>つき</span></span></p>";
    expect(&document("", "", text), &[(0, 1000, "月(つき)")]);
    let text = "<p end='1s' xml:space='preserve'>a  b\n c</p><p end='1s' tts:display='none'>x</p>";
    expect(&document("", "", text), &[(0, 1000, "a  b\n c")]);
    // Languages are not mixed.
    let text =
        "<div xml:lang='en'><p end='1s'>a</p></div><div xml:lang='de'><p end='1s'>b</p></div>";
    let cues = read(&document("", "", text)).cues;
    let languages: Vec<_> = cues.iter().map(|cue| cue.language.as_deref()).collect();
    assert_eq!(languages, [Some("de"), Some("en")]);
    let fade = "<p end='1s' tts:opacity='0.5' tts:backgroundColor='rgba(0,0,0,128)'>a</p>";
    let look = &read(&document("", "", fade)).cues[0].text[0].look;
    assert_eq!(
        (look.color.unwrap().a, look.background.unwrap().a),
        (128, 64)
    );
}

#[test]
fn ttml_warnings() {
    let text = document(
        "",
        "",
        "\n<p begin='x' end='1s'>a</p>\n<p begin='2s' end='1s'>b</p>\n<p begin='1s' end='00:00:02:10'>c</p>",
    );
    let file = read(&text);
    let kinds: Vec<_> = file.warnings.iter().map(|w| (w.line, w.kind)).collect();
    let expected = [
        (1, WarningKind::FrameRate),
        (2, WarningKind::BadTime),
        (3, WarningKind::BadTime),
    ];
    assert_eq!(kinds, expected);
    assert_eq!(times(&file.cues)[1].1, 2333);
    let options = Options {
        frame_rate: Some(25.0),
        ..Options::default()
    };
    let file = TextFile::parse(text.as_bytes(), &options).unwrap();
    assert_eq!((times(&file.cues)[1].1, file.warnings.len()), (2400, 2));
}

#[test]
fn character_set_of_the_file() {
    let text =
        b"<?xml version='1.0' encoding='ISO-8859-2'?><tt><body><p end='1s'>H\xf5</p></body></tt>";
    let file = TextFile::parse(text, &Options::default()).unwrap();
    assert_eq!(
        (file.cues[0].plain_text().as_str(), file.warnings.len()),
        ("Hő", 0)
    );
}

#[test]
fn cinema() {
    let cues = read(INTEROP).cues;
    let first = &cues[0];
    assert_eq!(
        (first.place.edge, first.place.y, first.place.area),
        (Edge::Bottom, Some(0.92), None)
    );
    assert_eq!(first.text[0].look.color, Some(Color::rgb(255, 255, 0)));
    assert!(
        first
            .text
            .iter()
            .any(|span| span.look.italic && span.text == "two")
    );
    assert_eq!(first.id.as_deref(), Some("1"));
    let place = &cues[1].place;
    assert_eq!((place.align, place.edge), (Align::Left, Edge::Top));
    assert_eq!((place.y, place.area), (Some(0.1), Some((0.2, 1.0))));

    let cue = &read(REEL).cues[0];
    assert!(cue.text[0].look.bold);
    assert_eq!(cue.text[0].look.size, Some(0.05));
    // The base line is above the lower edge of the text.
    assert!((cue.place.y.unwrap() - (0.9 + 0.05 * 0.21)).abs() < 1e-9);
    assert_eq!(cue.place.area, Some((0.0, 0.8)));

    // Without a start time, it is one hour.
    let line = "  <dcst:StartTime>01:00:00:00</dcst:StartTime>\n";
    assert_eq!(read(&REEL.replace(line, "")).cues, read(REEL).cues);
    let image = INTEROP.replace(
        "<Text VAlign=\"top\"",
        "<Image>1.png</Image><Text VAlign=\"top\"",
    );
    assert_eq!(read(&image).warnings[0].kind, WarningKind::Picture);
}

#[test]
fn usf_styles() {
    let cues = read(USF).cues;
    let look = &cues[0].text[0].look;
    assert_eq!(
        (look.font.as_deref(), look.size),
        (Some("Calypso Sans"), Some(0.05))
    );
    assert_eq!(
        (cues[0].place.edge, cues[0].place.y),
        (Edge::Bottom, Some(0.9))
    );
    assert_eq!(cues[0].language.as_deref(), Some("eng"));
    let song = &cues[1];
    assert_eq!((song.place.edge, song.place.y), (Edge::Top, Some(0.1)));
    let look = &song.text[0].look;
    assert!(look.italic && look.font.as_deref() == Some("Calypso Sans"));
    assert_eq!(look.color, Some(Color::rgb(0, 0, 255)));
    assert!((look.size.unwrap() - 0.075).abs() < 1e-9);
}

fn items(decoder: &mut Decoder) -> Vec<Item> {
    std::iter::from_fn(|| decoder.next_item()).collect()
}

#[test]
fn usf_in_matroska() {
    let config = USF.split("<subtitles>").next().unwrap();
    let mut decoder = Decoder::new(Format::Usf, config.as_bytes()).unwrap();
    decoder
        .push(b"<text style='Song'>One</text>", None, 5, Some(10))
        .unwrap();
    let items = items(&mut decoder);
    let Item::Text(cue) = &items[0] else { panic!() };
    assert_eq!(
        (cue.start, cue.end, cue.plain_text().as_str()),
        (5, Some(15), "One")
    );
    assert!(cue.text[0].look.italic);
}

#[test]
fn ttml_in_mp4() {
    const SECOND: i64 = 1_000_000_000;
    let text = document(
        "",
        "",
        "<p begin='1s' end='4s'>a</p><p begin='4s' end='9s'>b</p>",
    );
    let decode = |format, start: i64| {
        let mut decoder = Decoder::new(format, b"").unwrap();
        decoder
            .push(text.as_bytes(), None, start * SECOND, Some(3 * SECOND))
            .unwrap();
        let cues = items(&mut decoder).into_iter().map(|item| match item {
            Item::Text(cue) => (
                cue.start / SECOND,
                cue.end.unwrap() / SECOND,
                cue.plain_text(),
            ),
            Item::Picture(_) => panic!(),
        });
        cues.collect::<Vec<_>>()
    };
    let cue = |start, end, text: &str| (start, end, text.to_owned());
    assert_eq!(decode(Format::Ttml, 2), [cue(2, 4, "a"), cue(4, 5, "b")]);
    assert_eq!(decode(Format::TtmlSmooth, 10), [cue(11, 13, "a")]);
}

fn check_pictures(pictures: &[Picture]) {
    assert_eq!(pictures.len(), 2);
    let times = pictures
        .iter()
        .map(|p| (p.start / 1_000_000, p.end.unwrap() / 1_000_000));
    assert_eq!(times.collect::<Vec<_>>(), [(1000, 2000), (2000, 3000)]);
    let place = |picture: &Picture| {
        let part = |part: &subtitle_tracer::Part| (part.x, part.y, part.is_forced);
        picture.parts.iter().map(part).collect::<Vec<_>>()
    };
    assert_eq!((pictures[0].width, pictures[0].height), (100, 50));
    assert_eq!(place(&pictures[0]), [(10, 20, false)]);
    assert_eq!(place(&pictures[1]), [(10, 20, false), (73, 48, true)]);
    let part = &pictures[0].parts[0];
    assert_eq!((part.width, part.height), (4, 2));
    assert_eq!(part.pixels, common::png_pixels());
}

#[test]
fn ttml_pictures() {
    let text = common::picture_document("#i");
    let file = read(&text);
    assert!(file.cues.is_empty());
    assert_eq!(file.warnings[0].kind, WarningKind::Picture);
    let track = read_ttml_pictures(text.as_bytes()).unwrap();
    let mut decoder = Decoder::new(track.format, &track.config).unwrap();
    for packet in &track.packets {
        decoder
            .push(&packet.data, None, packet.start, packet.duration)
            .unwrap();
    }
    let pictures = |items: Vec<Item>| {
        let pictures = items.into_iter().map(|item| match item {
            Item::Picture(picture) => picture,
            Item::Text(_) => panic!(),
        });
        pictures.collect::<Vec<_>>()
    };
    check_pictures(&pictures(items(&mut decoder)));

    // In an MP4 file, they can follow the document.
    let mut data = common::picture_document("urn:mpeg:14496-30:subs:2").into_bytes();
    data.extend(common::png());
    data.extend(common::png());
    let mut decoder = Decoder::new(Format::Ttml, b"").unwrap();
    decoder.push(&data, None, 0, Some(10_000_000_000)).unwrap();
    check_pictures(&pictures(items(&mut decoder)));

    assert!(
        read_ttml_pictures(TTML.as_bytes())
            .unwrap()
            .packets
            .is_empty()
    );
    assert!(read_ttml_pictures(b"x").is_err());
}
