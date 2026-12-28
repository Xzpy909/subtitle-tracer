//! Reads damaged subtitles, to find panics and what takes too long. Overflow is
//! checked with
//!
//! ```sh
//! cargo test --profile fuzz --test fuzz -- --ignored --nocapture
//! ```
//!
//! `SUBTITLE_ROUNDS` sets the number of rounds. The seed of one that causes a
//! panic is printed.

mod common;
mod samples;

use std::time::{Duration, Instant};
use std::{env, panic, thread};

use common::broadcast::{
    ARIB_START, additions, arib, arib_language, choose_letters, row, stl, teletext, title,
};
use common::captions::{
    ERASE, NEW_LINE, PAINT_ON, address, distribution_packet, groups, mcc, message, odd, pop_on,
    scc, service, window,
};
use common::textst;
use common::{
    Set, cvd, dvb_segment, dvb_set, idx_and_sub, pgs_packet, picture_document, png, spu, sup, svcd,
    xsub,
};
use subtitle_tracer::{
    AssWriter, Decoder, Encoding, Format, Item, Options, TextFile, read_sup, read_ttml_pictures,
    read_vobsub,
};

const SRT: &str = "1\n00:00:01,000 --> 00:00:02,500\n<i>Moonforge</i> &amp; <font color=\"red\" \
                   size='20'>Calypso</font>\n\n2\n00:00:03,000 --> 00:00:04,000 X1:1\n\
                   {\\an8\\pos(10,20)\\c&HFF&}Két\nsor\n";
const VTT: &str = "WEBVTT\n\nSTYLE\n/* x */ ::cue(b.loud), ::cue(v[voice=\"Calypso\"]) { color: \
                   rgba(1,2,3,.5); font-size: 120%; }\n\nREGION\nid:a width:40% lines:3 \
                   regionanchor:0%,100% viewportanchor:10%,90%\n\none\n00:01.000 --> 00:02.500 \
                   line:-2,end position:20%,center size:50% align:start\n<v Calypso>Hello \
                   <b.loud>there</b>&#x41;\n\n00:03.000 --> 00:04.000 region:a\n\
                   <ruby>月<rt>つき</rt></ruby>\n";

struct Random(u64);

impl Random {
    fn below(&mut self, end: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 32) as usize % end.max(1)
    }

    fn damage(&mut self, data: &mut Vec<u8>) {
        for _ in 0..=self.below(4) {
            let at = self.below(data.len());
            let count = self.below(20).min(data.len() - at);
            match self.below(8) {
                0 => data.truncate(at),
                1 => drop(data.drain(at..at + count)),
                2 => {
                    let from = self.below(data.len() - count);
                    let part = data[from..from + count].to_vec();
                    data.splice(at..at, part);
                }
                3 => data[at] = 255,
                4 => data[at..at + count].fill(0),
                5 => data[at] = self.below(256) as u8,
                6 => data[at] = b"<>{}\\&:;,.%-([\n"[self.below(15)],
                _ => data[at] ^= 1 << self.below(8),
            }
            if data.is_empty() {
                data.push(0);
            }
        }
    }
}

fn boxed(kind: &[u8; 4], contents: &[u8]) -> Vec<u8> {
    let size = contents.len() as u32 + 8;
    [&size.to_be_bytes()[..], kind, contents].concat()
}

/// A configuration and packets for each format.
fn samples() -> Vec<(Format, Vec<u8>, Vec<Vec<u8>>)> {
    let (idx, _) = idx_and_sub(&spu());
    let header = VTT.split("one\n").next().unwrap().as_bytes().to_vec();
    let text = "<v Calypso>Hello <b.loud>there</b>";
    let cue = [
        boxed(b"iden", b"one"),
        boxed(b"sttg", b"line:10% align:end"),
        boxed(b"payl", text.as_bytes()),
    ];
    let mut entry = vec![0, 4, 0, 0, 1, 255, 0, 0, 0, 9, 0, 9, 0, 9, 0, 99, 0, 99];
    entry.extend([0, 0, 0, 0, 0, 1, 0, 24, 255, 255, 255, 255]);
    entry.extend(boxed(b"ftab", b"\0\x01\0\x01\x07Calypso"));
    let mut timed = b"\0\x09Moonforge".to_vec();
    let styles =
        b"\0\x02\0\x01\0\x03\0\x01\x01\x18\xff\0\0\xff\0\x04\0\x09\0\x01\x02\x30\xff\0\0\x80";
    timed.extend(boxed(b"styl", styles));
    timed.extend(boxed(b"tbox", &[0, 1, 0, 1, 0, 50, 0, 50]));
    let mut later = Set::example(2);
    later.state = 0;
    later.crop = Some([1, 1, 20, 2]);
    let graphics = vec![pgs_packet(&Set::example(1)), pgs_packet(&later)];
    let document = picture_document("#i").into_bytes();
    let pictures = read_ttml_pictures(&document).unwrap().packets;
    let pictures = pictures.into_iter().map(|packet| packet.data).collect();
    let mut attached = picture_document("urn:mpeg:14496-30:subs:1").into_bytes();
    attached.extend(png());
    let ttml = samples::xml::TTML.as_bytes().to_vec();
    let usf = samples::xml::USF;
    let pairs = [
        pop_on(&[(13, 4, "Moonforge"), (0, 28, "Calypso")]),
        vec![ERASE, [0x14, 0x26], NEW_LINE, address(3, 0), *b"ab"],
        vec![[0x11, 0x2f], [0x12, 0x21], [0x17, 0x23], [0x10, 0x25]],
        vec![PAINT_ON, address(14, 8), *b"cd", [0x14, 0x21], [0x14, 0x24]],
    ];
    let pairs = pairs.concat();
    let old: Vec<u8> = pairs.iter().copied().flat_map(odd).collect();
    let window_codes = [
        window(1, [105, 75], 7, 2, 8, 4),
        b"Moonforge is\ropen\x08".to_vec(),
        vec![0x90, 5, 0xc0, 0x91, 0x2a, 0x95, 0, 0x92, 1, 3, 0x10, 0x39],
        vec![0x97, 0x20, 0, 0x6c, 0, 0x8d, 1, 0x88, 2, 0x8f],
    ];
    let services = window_codes.iter().enumerate();
    let services: Vec<_> = services
        .map(|(i, codes)| service(i as u8, 1, codes))
        .collect();
    let new = services.iter();
    let new = new.map(|groups| boxed(b"ccdp", &distribution_packet(groups)));
    let new = new.collect();
    let contents: Vec<_> = pairs
        .chunks(12)
        .zip(services.iter().cycle())
        .map(|(pairs, service)| [groups(pairs), service.clone()].concat())
        .collect();
    let in_unit = |start: &[u8], contents: Vec<u8>| [start, &contents].concat();
    let units = contents.iter().flat_map(|groups| {
        // One for each codec.
        let first = in_unit(&[6], message(groups));
        let other = in_unit(&[0, 0, 1, 78, 1], message(groups));
        [in_unit(&[first.len() as u8], first), other]
    });
    let units: Vec<_> = units.collect();
    let disc = in_unit(
        b"\0\0\x01\xb2CC\x01\xf8\x9e",
        groups(&pairs)
            .chunks(3)
            .flat_map(|group| [255, group[1], group[2]])
            .collect(),
    );
    let mut user_data = vec![disc];
    for groups in &contents {
        let head = b"\0\0\x01\xb2GA94\x03";
        let count = 0x40 | (groups.len() / 3) as u8;
        user_data.push([&head[..], &[count, 255], groups].concat());
    }
    let pages = [
        teletext(&[
            title(888, true, 0),
            additions(888, &[(60, 4, 0), (12, 0x12, 101), (14, 15, 0x55)]),
            row(
                888,
                20,
                9,
                b"\x0d\x0b\x0b\x03Moonforge\x0f\x1b\x1d{is\x11x\x18y",
            ),
            choose_letters(888, 28, 85),
        ]),
        teletext(&[
            choose_letters(888, 29, 36),
            row(888, 23, 1, b"\x0b\x0b(`x 42) z\x0a"),
            title(888, false, 1),
        ]),
    ];
    let japanese = b"\x1c\x46\x44\x83\xc4\xad\x37\x6e\x1d\x61\x0e\x22\x9d\x20\x4a\x0d\x88\x9a\
                     \x1b\x24\x2b\x20\x40\x1d\x21\x21\x98\x48\x8b\x45\xa2\x90\x20\x44\x90\x51\x16\x7f\
                     \x9b900;500 a\xa4\x9b5 S\xa6\x95\x40\x95\x4f\x0c\x0b\x08\x19\x22";
    let japanese = [ARIB_START, japanese].concat();
    vec![
        (Format::Teletext, b"heb\x10\x88".to_vec(), pages.to_vec()),
        (
            Format::Arib,
            vec![],
            vec![
                arib_language(0, b"jpn"),
                arib(0x80, &japanese),
                arib(0x81, &japanese),
                arib_language(1, b"por"),
                arib(0x80, &japanese),
            ],
        ),
        (
            Format::TextSt,
            textst::segment(0x81, &textst::styles()),
            textst::dialogs()
                .map(|text| textst::segment(0x82, &text))
                .to_vec(),
        ),
        (Format::Ttml, vec![], vec![ttml.clone(), document, attached]),
        (Format::TtmlSmooth, vec![], vec![ttml]),
        (Format::TtmlPictures, vec![], pictures),
        (Format::Usf, usf.into(), vec![usf.into()]),
        (Format::Srt, vec![], vec![SRT.as_bytes().to_vec()]),
        (Format::WebVtt, header, vec![text.as_bytes().to_vec()]),
        (
            Format::WebVttWebm,
            vec![],
            vec![b"one\nline:0\n<i>a</i>".to_vec()],
        ),
        (
            Format::WebVttMp4,
            vec![],
            vec![boxed(b"vttc", &cue.concat())],
        ),
        (Format::Tx3g, entry, vec![timed]),
        (Format::Pgs, vec![], graphics),
        (Format::VobSub, idx.into_bytes(), vec![spu()]),
        (
            Format::DvbSub,
            vec![0, 1, 0, 1, 0x10],
            vec![dvb_set(700), dvb_set(1)],
        ),
        (Format::Xsub, b"DXSA".to_vec(), vec![xsub(true)]),
        (Format::Svcd, vec![], svcd().to_vec()),
        (Format::Cvd, vec![], cvd().to_vec()),
        (Format::Cea608Mp4, vec![], vec![boxed(b"cdat", &old)]),
        (Format::Cea708Mp4, vec![], new),
        (Format::H264Captions, vec![1, 0, 0, 0, 0], units.clone()),
        (Format::HevcCaptions, vec![], units),
        (Format::Mpeg2Captions, vec![], user_data),
    ]
}

fn decode(format: Format, config: &[u8], packets: &[Vec<u8>], size: usize) {
    let mut decoder = Decoder::new(format, config).unwrap();
    decoder.set_size(640, size as u32);
    let writer = AssWriter::new(1920, 1080);
    for packet in packets {
        format.is_key(packet);
        let _ = decoder.push(packet, Some(packet), i64::MAX - 5, Some(10));
        let _ = decoder.push(packet, None, 0, None);
        decoder.finish();
        while let Some(item) = decoder.next_item() {
            match item {
                Item::Text(cue) => drop(writer.packet(&cue, 0)),
                Item::Screen(screen) => {
                    for cue in &screen.cues {
                        writer.packet(cue, 0);
                    }
                }
                Item::Picture(picture) => {
                    for part in picture.parts {
                        let size = part.width as usize * part.height as usize * 4;
                        assert_eq!(part.pixels.len(), size);
                    }
                }
                _ => panic!("another kind of item"),
            }
        }
    }
}

fn round(seed: u64) {
    let mut random = Random(seed.wrapping_add(1).wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    for (format, mut config, mut packets) in samples() {
        if random.below(3) == 0 && !config.is_empty() {
            random.damage(&mut config);
        }
        for packet in &mut packets {
            random.damage(packet);
        }
        decode(format, &config, &packets, random.below(1000));
    }
    let mut options = Options::default();
    options.encoding = Some(Encoding::Windows1250);
    options.frame_rate = Some(25.0);
    let others = samples::ALL.iter().chain(&samples::xml::ALL);
    let others = others.map(|sample| sample.1);
    let (scc, mcc) = (scc(), mcc());
    let texts = others.chain([SRT, VTT, &scc, &mcc]);
    for mut data in texts
        .map(|text| text.as_bytes().to_vec())
        .chain([stl(), textst::file(&textst::dialogs())])
    {
        random.damage(&mut data);
        if let Ok(file) = TextFile::parse(&data, &options) {
            AssWriter::new(640, 480).script(&file.cues);
        }
    }
    let mut data = picture_document("#i").into_bytes();
    random.damage(&mut data);
    let _ = read_ttml_pictures(&data);
    let mut data = sup(&[Set::example(1), Set::clear(2)]);
    random.damage(&mut data);
    if let Ok(track) = read_sup(&data) {
        assert!(track.packets.len() < 100);
    }
    let (index, mut data) = idx_and_sub(&spu());
    let mut index = index.into_bytes();
    random.damage(&mut index);
    random.damage(&mut data);
    let _ = read_vobsub(&index, &data);
}

#[test]
fn a_few_damaged_files() {
    (0..300).for_each(round);
}

#[test]
#[ignore = "takes a while"]
fn many_damaged_files() {
    let rounds = env::var("SUBTITLE_ROUNDS").map_or(300_000, |n| n.parse().unwrap());
    let check = |seed| {
        let start = Instant::now();
        if let Err(panic) = panic::catch_unwind(|| round(seed)) {
            println!("seed {seed}");
            panic::resume_unwind(panic);
        }
        let time = start.elapsed();
        assert!(time < Duration::from_secs(2), "seed {seed}: {time:?}");
    };
    let threads = thread::available_parallelism().map_or(1, |n| n.get() as u64);
    thread::scope(|scope| {
        for first in 0..threads {
            scope.spawn(move || (first..rounds).step_by(threads as usize).for_each(check));
        }
    });
}

/// Text that could take a very long time with careless searching.
#[test]
fn long_repetitions() {
    let pieces = [
        "[0][]",
        "{0}{}",
        "{y:i}",
        "/",
        "<br>",
        "&nbsp",
        "^",
        "<sync start=1>",
        "<",
        "<b>",
        "{\\",
        "&",
        "<b",
        "{",
        "<ruby><rt>",
        "/*",
        "::cue(",
        "-->",
        "\n",
    ];
    let check = |piece: &str| {
        let start = Instant::now();
        let text = piece.repeat(200_000 / piece.len());
        for config in ["", &format!("WEBVTT\n\nSTYLE\n{text}\n")] {
            for format in [Format::Srt, Format::WebVtt, Format::WebVttWebm] {
                decode(format, config.as_bytes(), &[text.clone().into_bytes()], 480);
            }
        }
        let _ = TextFile::parse(format!("WEBVTT\n\n{text}").as_bytes(), &Options::default());
        for (_, sample, _) in samples::ALL.iter().chain(&samples::xml::ALL) {
            let _ = TextFile::parse(format!("{sample}{text}").as_bytes(), &Options::default());
        }
        let srt = format!("00:00:01,000 --> 00:00:02,000\n{text}");
        let _ = TextFile::parse(srt.as_bytes(), &Options::default());
        assert!(start.elapsed() < Duration::from_secs(30), "{piece:?}");
    };
    thread::scope(|scope| {
        for pieces in pieces.chunks(pieces.len().div_ceil(4)) {
            scope.spawn(move || pieces.iter().copied().for_each(check));
        }
    });
}

/// Files with text that changes with every byte.
#[test]
fn long_captions() {
    let scc = (
        "Scenarist_SCC V1.0",
        ["9425 94ad 9470 cdef ", "94ad ", "9429 cdef "],
    );
    let mcc = ("File Format=MacCaption_MCC V1.0", ["GGG", "Q", "61022A"]);
    for (head, pieces) in [scc, mcc] {
        for piece in pieces {
            let start = Instant::now();
            let text = piece.repeat(500_000 / piece.len());
            let text = format!("{head}\n00:00:01:00\t{text}");
            let file = TextFile::parse(text.as_bytes(), &Options::default()).unwrap();
            assert!(file.cues.len() < 100_000);
            assert!(start.elapsed() < Duration::from_secs(30), "{piece:?}");
        }
    }
}

/// Packets of Teletext and Japanese captions that change the screen all the time.
#[test]
fn many_changes() {
    let lines = [
        title(888, true, 0),
        row(888, 20, 0, b"\x0b\x0ba"),
        vec![0; 42],
    ];
    let mut pages = teletext(
        &lines
            .concat()
            .chunks(42)
            .map(<[u8]>::to_vec)
            .collect::<Vec<_>>(),
    );
    pages.extend_from_within(1..);
    let pages = [&pages[..1], &pages[1..].repeat(400)].concat();
    let captions = [
        &b"\xa2\x9d\x20\x41"[..],
        b"\x37\x6e",
        b"\x98\x7f\xa2",
        b"\x9d\x20\x41",
    ];
    let captions = captions.map(|piece| arib(0x80, &piece.repeat(60_000 / piece.len())));
    let teletext = (Format::Teletext, pages);
    for (format, packet) in captions
        .map(|packet| (Format::Arib, packet))
        .into_iter()
        .chain([teletext])
    {
        let start = Instant::now();
        let mut decoder = Decoder::new(format, b"").unwrap();
        for _ in 0..5 {
            decoder.push(&packet, None, 0, None).unwrap();
        }
        let count = std::iter::from_fn(|| decoder.next_item()).count();
        assert!(count < 20_000, "{count}");
        assert!(start.elapsed() < Duration::from_secs(30));
    }
}

/// Every number in turn is as large as it can be.
#[test]
fn large_numbers() {
    let samples = samples::ALL.iter().chain(&samples::xml::ALL);
    let (index, data) = idx_and_sub(&spu());
    let (scc, mcc) = (scc(), mcc());
    for text in samples
        .map(|sample| sample.1)
        .chain([SRT, VTT, &index, &scc, &mcc])
    {
        let is_digit = |at: usize| text.as_bytes()[at].is_ascii_digit();
        let starts = (1..text.len()).filter(|&at| is_digit(at) && !is_digit(at - 1));
        for start in starts {
            let end = (start..text.len()).find(|&at| !is_digit(at));
            let end = end.unwrap_or(text.len());
            for number in ["999999999", "9999999999999999999999", "0"] {
                let text = format!("{}{number}{}", &text[..start], &text[end..]);
                if let Ok(file) = TextFile::parse(text.as_bytes(), &Options::default()) {
                    AssWriter::new(640, 480).script(&file.cues);
                }
                let _ = read_vobsub(text.as_bytes(), &data);
            }
        }
    }
}

/// Documents that would need far too much time if everything in them counted.
#[test]
fn too_complex() {
    let repeat = |count, piece: fn(usize) -> String| (0..count).map(piece).collect::<String>();
    let body = |inside: String| format!("<tt><body>{inside}</body></tt>");
    let paragraphs = |n| format!("<p begin='{n}s' end='99999s'>a</p>");
    let parts = |n| format!("<span begin='{n}s'>a</span>");
    let sets = |n| format!("<set begin='{n}ms' tts:color='red'/>");
    let styles = |n| format!("<style xml:id='s{n}' style='s{} s{}'/>", n + 1, n + 2);
    let cases = [
        body(repeat(20_000, paragraphs)),
        body(format!("<p>{}</p>", repeat(20_000, parts))),
        body(format!("<p>a{}</p>", repeat(20_000, sets))),
        body("<div>".repeat(50_000)),
        body("<p>".repeat(50_000)),
        format!(
            "<tt><head>{}</head><body style='s0'/></tt>",
            repeat(20_000, styles)
        ),
    ];
    thread::scope(|scope| {
        for text in cases {
            scope.spawn(move || {
                let start = Instant::now();
                TextFile::parse(text.as_bytes(), &Options::default()).unwrap();
                let _ = read_ttml_pictures(text.as_bytes());
                assert!(start.elapsed() < Duration::from_secs(30), "{}", &text[..60]);
            });
        }
    });
}

/// Packets that ask for far more pixels than a video has.
#[test]
fn too_many_pixels() {
    let region = |id: u8, size: u16| {
        let [a, b] = size.to_be_bytes();
        let start = vec![id, 8, a, b, a, b, 3 << 2, 0, 0, 0];
        // The same object everywhere.
        let objects = [0, 1, 0, 0, 0, 0].repeat(9000);
        dvb_segment(0x11, 1, &[start, objects].concat())
    };
    let page = |id: u8| [id, 0, 0, 0, 0, 0].repeat(9000);
    let page = dvb_segment(0x10, 1, &[vec![5, 8], page(1)].concat());
    let row = [0x12, 0, 255, 1, 0, 0, 0xf0].repeat(4000);
    let length = (row.len() as u16).to_be_bytes();
    let object = [&[0, 1, 0], &length[..], &[0, 0], &row].concat();
    let object = dvb_segment(0x13, 1, &object);
    let end = dvb_segment(0x80, 1, &[]);
    let regions: Vec<u8> = (0..=255).flat_map(|id| region(id, 4000)).collect();
    let small: Vec<u8> = (0..=255).flat_map(|id| region(id, 200)).collect();
    let packets = [
        [&page[..], &regions, &object, &end].concat(),
        [&page[..], &small, &object.repeat(200), &end.repeat(1000)].concat(),
        [&page[..], &region(1, 4000).repeat(100)].concat(),
        [&page[..], &region(1, 4000), &end.repeat(10_000)].concat(),
    ];
    for packet in packets {
        let start = Instant::now();
        let mut decoder = Decoder::new(Format::DvbSub, b"").unwrap();
        assert!(decoder.push(&packet, None, 0, None).is_err());
        assert!(start.elapsed() < Duration::from_secs(30));
    }
}
