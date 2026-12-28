//! Formats that only exist as text files.

mod samples;

use subtitle_tracer::{
    Align, Color, Cue, Decoder, Edge, Format, Look, Options, TextFile, WarningKind,
};

fn at(frame_rate: Option<f64>) -> Options {
    let mut options = Options::default();
    options.frame_rate = frame_rate;
    options
}

fn read(text: &str) -> TextFile {
    TextFile::parse(text.as_bytes(), &at(Some(25.0))).unwrap()
}

fn sample(format: Format) -> Vec<Cue> {
    let sample = samples::ALL.iter().find(|sample| sample.0 == format);
    read(sample.unwrap().1).cues
}

#[test]
fn times_and_text() {
    for (format, text, expected) in samples::ALL {
        for text in [text.to_owned(), text.replace('\n', "\r\n")] {
            assert_eq!(Format::detect(text.as_bytes()), Some(format), "{text}");
            let file = read(&text);
            assert_eq!(file.format, format);
            let cues: Vec<_> = file
                .cues
                .iter()
                .map(|cue| {
                    (
                        cue.start / 1_000_000,
                        cue.end.unwrap() / 1_000_000,
                        cue.plain_text(),
                    )
                })
                .collect();
            let expected = expected
                .iter()
                .map(|&(start, end, text)| (start, end, text.to_owned()));
            assert_eq!(cues, expected.collect::<Vec<_>>(), "{format:?}");
            assert_eq!(file.warnings, [], "{format:?}");
            assert!(Decoder::new(format, b"").is_err());
        }
    }
}

fn looks(cue: &Cue) -> Vec<(&str, &Look)> {
    cue.text
        .iter()
        .map(|span| (span.text.trim(), &span.look))
        .collect()
}

#[test]
fn microdvd_codes() {
    let cues = sample(Format::MicroDvd);
    let first = looks(&cues[0]);
    assert!(first[0].1.italic);
    assert_eq!(first[0].1.color, Some(Color::rgb(255, 0, 0)));
    // The second line has what the start of the file says.
    let two = first.last().unwrap();
    assert!(!two.1.italic);
    assert_eq!(two.1.color, Some(Color::rgb(255, 255, 0)));
    let second = looks(&cues[1]);
    assert!(second[0].1.italic && second[0].1.bold);
    let four = second.last().unwrap();
    assert!(!four.1.italic && four.1.bold);
    assert_eq!(
        (cues[0].place.edge, cues[1].place.edge),
        (Edge::Bottom, Edge::Top)
    );
}

#[test]
fn unknown_frame_rate() {
    let text = "{24}{48}One\n";
    let file = TextFile::parse(text.as_bytes(), &Options::default()).unwrap();
    assert_eq!(file.cues[0].start, 1_001_000_000);
    assert_eq!(file.warnings[0].kind, WarningKind::FrameRate);
    let known = "{1}{1}24\n{24}{48}One\n";
    let file = TextFile::parse(known.as_bytes(), &at(Some(25.0))).unwrap();
    assert_eq!(
        (file.cues[0].start, file.warnings.len()),
        (1_000_000_000, 0)
    );
}

#[test]
fn looks_of_others() {
    let cues = sample(Format::SubViewer);
    assert!(cues[0].text[0].look.bold);
    assert_eq!(cues[0].text[0].look.color, Some(Color::rgb(255, 255, 0)));
    assert_eq!(cues[0].text[0].look.font.as_deref(), Some("Calypso Sans"));

    let cues = sample(Format::Mpl2);
    let first = looks(&cues[0]);
    assert!(first[0].1.italic && !first[0].1.bold);
    assert!(
        first
            .iter()
            .any(|(text, look)| *text == "two" && look.bold && !look.italic)
    );
    assert!(
        first
            .iter()
            .any(|(text, look)| *text == "three" && look.underline)
    );

    let cues = sample(Format::SpruceStl);
    assert_eq!(
        (cues[0].place.align, cues[0].place.edge),
        (Align::Left, Edge::Top)
    );
    let first = looks(&cues[0]);
    assert!(first[0].1.italic && !first[1].1.italic && !first[0].1.bold);
    assert!(cues[1].text[0].look.bold);

    let cues = sample(Format::JacoSub);
    assert_eq!(
        (cues[0].place.align, cues[0].place.edge),
        (Align::Left, Edge::Top)
    );
    assert_eq!(
        (cues[2].place.align, cues[2].place.edge),
        (Align::Right, Edge::Bottom)
    );
    let second = looks(&cues[1]);
    assert!(second[0].1.bold && !second[1].1.bold);

    assert_eq!(sample(Format::RealText)[0].place.align, Align::Left);
}

#[test]
fn sami_languages() {
    let cues = sample(Format::Sami);
    let languages: Vec<_> = cues.iter().map(|cue| cue.language.as_deref()).collect();
    assert_eq!(languages, [Some("en-US"), Some("de-DE"), Some("en-US")]);
    let text = "<sami><body><sync start='500'><p id=Source>Calypso<p>Hello\n\
                <sync start=900><p>again<sync start=x><p>lost";
    let file = read(text);
    let texts: Vec<_> = file.cues.iter().map(Cue::plain_text).collect();
    assert_eq!(texts, ["Calypso\nHello", "Calypso\nagain"]);
    assert!(file.cues[0].text[0].look.italic);
    let warnings: Vec<_> = file.warnings.iter().map(|w| (w.line, w.kind)).collect();
    assert_eq!(warnings, [(2, WarningKind::BadTime)]);
}

#[test]
fn jacosub_text_without_directives() {
    let file = read("0:00:01.00 0:00:02.00 Hello there\n0:00:03.00 0:00:04.00 I am\n");
    let texts: Vec<_> = file.cues.iter().map(Cue::plain_text).collect();
    assert_eq!(texts, ["Hello there", "I am"]);
}

#[test]
fn spruce_with_other_rates() {
    let start = |text: &str, frame_rate| {
        TextFile::parse(text.as_bytes(), &at(frame_rate))
            .unwrap()
            .cues[0]
            .start
            / 1_000_000
    };
    assert_eq!(start("00:00:01:12 , 00:00:02:00 , a", Some(23.976)), 1500);
    assert_eq!(start("00:00:01:15 , 00:00:02:29 , a", None), 1500);
    assert_eq!(start("00:00:01:50 , 00:00:02:99 , a", Some(25.0)), 1500);
}

#[test]
fn warnings() {
    let cases = [
        ("{10}{20}a\nb\n{30}{20}c\n", [(2, true), (3, false)]),
        ("[10][20]a\nb\n[30][20]c\n", [(2, true), (3, false)]),
        ("1,2,\"a\"\nb\n3,2,\"c\"\n", [(2, true), (3, false)]),
    ];
    for (text, expected) in cases {
        let file = read(text);
        assert_eq!(file.cues.len(), 1);
        let warnings = file
            .warnings
            .iter()
            .filter(|w| w.kind != WarningKind::FrameRate);
        let warnings: Vec<_> = warnings
            .map(|w| (w.line, w.kind == WarningKind::UnknownLine))
            .collect();
        assert_eq!(warnings, expected, "{text}");
    }
}
