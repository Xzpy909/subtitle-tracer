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

use common::{Set, idx_and_sub, pgs_packet, spu, sup};
use subtitle_tracer::{
    AssWriter, Decoder, Encoding, Format, Item, Options, TextFile, read_sup, read_vobsub,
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
    vec![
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
    ]
}

fn decode(format: Format, config: &[u8], packets: &[Vec<u8>], size: usize) {
    let mut decoder = Decoder::new(format, config).unwrap();
    decoder.set_size(640, size as u32);
    let writer = AssWriter::new(1920, 1080);
    for packet in packets {
        format.is_key(packet);
        let _ = decoder.push(packet, Some(packet), i64::MAX - 5, Some(10));
        while let Some(item) = decoder.next_item() {
            match item {
                Item::Text(cue) => drop(writer.packet(&cue, 0)),
                Item::Picture(picture) => {
                    for part in picture.parts {
                        let size = part.width as usize * part.height as usize * 4;
                        assert_eq!(part.pixels.len(), size);
                    }
                }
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
    let options = Options {
        encoding: Some(Encoding::Windows1250),
        frame_rate: Some(25.0),
    };
    let others = samples::ALL.iter().map(|sample| sample.1);
    for text in others.chain([SRT, VTT]) {
        let mut data = text.as_bytes().to_vec();
        random.damage(&mut data);
        if let Ok(file) = TextFile::parse(&data, &options) {
            AssWriter::new(640, 480).script(&file.cues);
        }
    }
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
        for (_, sample, _) in samples::ALL {
            let _ = TextFile::parse(format!("{sample}{text}").as_bytes(), &Options::default());
        }
        let srt = format!("00:00:01,000 --> 00:00:02,000\n{text}");
        let _ = TextFile::parse(srt.as_bytes(), &Options::default());
        assert!(start.elapsed() < Duration::from_secs(10), "{piece:?}");
    };
    thread::scope(|scope| {
        for pieces in pieces.chunks(pieces.len().div_ceil(4)) {
            scope.spawn(move || pieces.iter().copied().for_each(check));
        }
    });
}
