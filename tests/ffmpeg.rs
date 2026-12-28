//! Compares with an installed FFmpeg:
//!
//! ```sh
//! cargo test --test ffmpeg -- --ignored
//! ```

mod common;
mod samples;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

use common::broadcast::{additions, choose_letters, row, teletext, title};
use common::captions::{ERASE, groups, mcc, message, pop_on, scc};
use common::{Set, dvb_segment, dvb_set, idx_and_sub, spu, sup};
use subtitle_tracer::{
    Cue, Decoder, Format, Item, Options, Packet, Picture, TextFile, Track, read_sup,
    read_ttml_pictures, read_vobsub,
};

fn folder(name: &str) -> PathBuf {
    let folder = env::temp_dir().join(format!("subtitle-tracer-{name}-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    folder
}

fn ffmpeg(arguments: &[&str]) -> Vec<u8> {
    let output = Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-copyts"])
        .args(arguments)
        .output()
        .expect("FFmpeg is not installed");
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{errors}");
    output.stdout
}

/// Times in hundredths of a second, and the text without any tags.
fn cues_of_ffmpeg(path: &Path) -> Vec<(i64, i64, String)> {
    events(&ffmpeg(&["-i", path.to_str().unwrap(), "-f", "ass", "-"]))
}

fn events(ass: &[u8]) -> Vec<(i64, i64, String)> {
    let ass = String::from_utf8_lossy(ass);
    let time = |text: &str| {
        let numbers = text
            .split([':', '.'])
            .map(|part| part.parse::<i64>().unwrap());
        let numbers: Vec<i64> = numbers.collect();
        ((numbers[0] * 60 + numbers[1]) * 60 + numbers[2]) * 100 + numbers[3]
    };
    let events = ass
        .lines()
        .filter_map(|line| line.strip_prefix("Dialogue: "));
    events
        .map(|event| {
            let fields: Vec<&str> = event.splitn(10, ',').collect();
            let mut text = String::new();
            let mut rest = fields[9];
            while let Some((before, after)) = rest.split_once('{') {
                text.push_str(before);
                rest = after.split_once('}').map_or("", |(_, rest)| rest);
            }
            text.push_str(rest);
            let text = text.replace("\\N", "\n").replace("\\h", "\u{a0}");
            (time(fields[1]), time(fields[2]), text.trim_end().to_owned())
        })
        .collect()
}

fn compare_text(name: &str, text: &str) {
    let path = folder("text").join(name);
    fs::write(&path, text).unwrap();
    let file = TextFile::parse(text.as_bytes(), &Options::default()).unwrap();
    let hundredths = |time: i64| (time + 5_000_000) / 10_000_000;
    let cues = file.cues.iter().map(|cue| {
        let end = cue.end.unwrap();
        (hundredths(cue.start), hundredths(end), cue.plain_text())
    });
    assert_eq!(cues.collect::<Vec<_>>(), cues_of_ffmpeg(&path), "{name}");
}

#[test]
#[ignore = "needs FFmpeg"]
fn text() {
    let srt = "1\n00:00:01,000 --> 00:00:02,500\n<i>Moonforge</i> & <b>Calypso</b>\n\n\
               2\n00:00:03,000 --> 00:00:04,000 X1:1 X2:2 Y1:1 Y2:2\n\
               {\\an8}Két sor\n<font color=\"#ff0000\">őű</font>\n\n\
               3\n01:00:03,120 --> 01:00:04,450\n1 < 2\n\n\n\
               17\n01:00:05,000 --> 01:00:06,000\nLast\n";
    compare_text("a.srt", srt);
    compare_text("windows.srt", &srt.replace('\n', "\r\n"));
    let vtt = "WEBVTT\n\nNOTE nothing\n\n\
               one\n00:01.000 --> 00:02.500 line:0 align:start\n<v Calypso>Hello <b>there</b>\n\n\
               01:00:03.000 --> 01:00:04.000\nTwo &lt;lines&gt;\n&amp; more\n";
    compare_text("a.vtt", vtt);
}

#[test]
#[ignore = "needs FFmpeg"]
fn other_text() {
    // What FFmpeg reads wrongly or not at all.
    let unsupported = [
        // Unknown codes are left as they are, and hidden in ASS.
        ("{125}{150}{unknown}\n", ""),
        ("00:00:03,2=four\n", ""),
        ("&amp;", "and"),
        ("Made by nobody\n", ""),
        ("{a {note}}", "{a note}"),
        ("four~five", "four five"),
        ("three \"four\"", "three"),
        // It takes this for minus a half.
        ("0.5 1\n", "1.5 1\n"),
        ("<00:03.50>", ""),
        ("<00:04.00>", ""),
    ];
    let mut differences = Vec::new();
    for (i, (format, text, _)) in samples::ALL.into_iter().enumerate() {
        let options = Options {
            frame_rate: Some(25.0),
            ..Options::default()
        };
        // It takes the pictures of a second for hundredths.
        if format == Format::SpruceStl {
            continue;
        }
        let path = folder("other").join(format!("{i}.txt"));
        let text = unsupported
            .iter()
            .fold(text.to_owned(), |text, (from, to)| text.replace(from, to));
        fs::write(&path, &text).unwrap();
        let cues = TextFile::parse(text.as_bytes(), &options).unwrap().cues;
        let theirs = cues_of_ffmpeg(&path);
        // The ends are not compared, because FFmpeg leaves some of them open.
        let theirs: Vec<_> = theirs
            .iter()
            .filter(|cue| !cue.2.trim().is_empty())
            .collect();
        let words = |text: &str| {
            let text = text.replace('\u{a0}', " ");
            text.split_whitespace().collect::<Vec<_>>().join(" ")
        };
        let ours: Vec<_> = cues
            .iter()
            .map(|cue| {
                (
                    (cue.start + 5_000_000) / 10_000_000,
                    words(&cue.plain_text()),
                )
            })
            .collect();
        let theirs: Vec<_> = theirs.iter().map(|cue| (cue.0, words(&cue.2))).collect();
        if ours != theirs {
            differences.push(format!("{format:?}: {ours:?}\n{theirs:?}"));
        }
    }
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}

/// TTML that FFmpeg makes of an SRT file.
#[test]
#[ignore = "needs FFmpeg"]
fn ttml() {
    let srt = "1\n00:00:01,000 --> 00:00:02,500\nOne\ntwo & 3 < 4\n\n\
               2\n00:00:03,040 --> 00:00:04,000\nfour\n";
    let (from, to) = (folder("ttml").join("a.srt"), folder("ttml").join("a.ttml"));
    fs::write(&from, srt).unwrap();
    ffmpeg(&["-i", from.to_str().unwrap(), "-y", to.to_str().unwrap()]);
    let read = |text: &[u8]| {
        let cues = TextFile::parse(text, &Options::default()).unwrap().cues;
        let cue = |cue: Cue| (cue.start, cue.end, cue.plain_text());
        cues.into_iter().map(cue).collect::<Vec<_>>()
    };
    let ours = read(&fs::read(&to).unwrap());
    assert_eq!(ours, read(srt.as_bytes()));
}

/// All kinds of PNG pictures inside of TTML documents.
#[test]
#[ignore = "needs FFmpeg"]
fn png() {
    let folder = folder("png");
    let formats = [
        "rgba", "rgb24", "pal8", "gray", "ya8", "rgb48be", "rgba64be", "gray16be", "ya16be",
        "monob",
    ];
    // The filters of the lines, and an order of the pixels for slow networks.
    for (format, prediction) in formats
        .into_iter()
        .zip(["mixed", "paeth", "avg"].into_iter().cycle())
    {
        for interlace in ["none", "adam7"] {
            let path = folder.join(format!("{format}-{interlace}.png"));
            let path = path.to_str().unwrap();
            let filter = format!(
                "testsrc2=s=61x37,format=rgba,geq=r='r(X,Y)':g='g(X,Y)':b='b(X,Y)':a='X*4',format={format}"
            );
            let interlace = if interlace == "adam7" {
                "+ildct"
            } else {
                "-ildct"
            };
            ffmpeg(&[
                "-f",
                "lavfi",
                "-i",
                &filter,
                "-frames:v",
                "1",
                "-pred",
                prediction,
                "-flags",
                interlace,
                "-y",
                path,
            ]);
            let expected = ffmpeg(&["-i", path, "-f", "rawvideo", "-pix_fmt", "rgba", "-"]);
            let data = common::base64(&fs::read(path).unwrap());
            let text = format!(
                "<tt><body><div end='1s' smpte:backgroundImage='data:image/png;base64,{data}'/></body></tt>"
            );
            let track = read_ttml_pictures(text.as_bytes()).unwrap();
            let mut decoder = Decoder::new(track.format, b"").unwrap();
            decoder.push(&track.packets[0].data, None, 0, None).unwrap();
            let Some(Item::Picture(picture)) = decoder.next_item() else {
                panic!("{path}");
            };
            let part = &picture.parts[0];
            assert_eq!((part.width, part.height), (61, 37));
            for (ours, theirs) in part.pixels.chunks(4).zip(expected.chunks(4)) {
                let alpha = i32::from(theirs[3]);
                assert_eq!(i32::from(ours[3]), alpha, "{path}");
                for i in 0..3 {
                    let color = i32::from(theirs[i]) * alpha / 255;
                    // FFmpeg rounds 16 bits, and only the upper half is used here.
                    assert!((i32::from(ours[i]) - color).abs() <= 1, "{path}");
                }
            }
        }
    }
}

/// Draws the subtitles over a gray video with FFmpeg and here.
fn compare_pictures(track: &Track, input: &Path, (width, height): (usize, usize), times: &[i64]) {
    let mut decoder = Decoder::new(track.format, &track.config).unwrap();
    for packet in &track.packets {
        let _ = decoder.push(&packet.data, None, packet.start, packet.duration);
    }
    let mut pictures: Vec<Picture> = Vec::new();
    while let Some(Item::Picture(picture)) = decoder.next_item() {
        pictures.push(picture);
    }
    assert!(!pictures.is_empty());
    let color = format!("color=c=0x646464:s={width}x{height}:r=10:d=6,format=gbrp");
    let filter = "[0:v][1:s:LAST]overlay=format=gbrp,format=rgb24";
    let last = if input.extension().is_some_and(|name| name == "idx") {
        "1"
    } else {
        "0"
    };
    let filter = filter.replace("LAST", last);
    let video = ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        &color,
        "-i",
        input.to_str().unwrap(),
        "-filter_complex",
        &filter,
        "-f",
        "rawvideo",
        "-",
    ]);
    let size = width * height * 3;
    for &time in times {
        let mut frame = vec![100u8; size];
        let shown = pictures
            .iter()
            .rfind(|picture| picture.start <= time * 100_000_000)
            .filter(|picture| picture.end.is_none_or(|end| end > time * 100_000_000));
        for part in shown.iter().flat_map(|picture| &picture.parts) {
            for (i, pixel) in part.pixels.chunks(4).enumerate() {
                let x = part.x as usize + i % part.width as usize;
                let y = part.y as usize + i / part.width as usize;
                for c in 0..3 {
                    let below = &mut frame[(y * width + x) * 3 + c];
                    let rest = 100 * (255 - u32::from(pixel[3])) / 255;
                    *below = (u32::from(pixel[c]) + rest) as u8;
                }
            }
        }
        let expected = &video[time as usize * size..][..size];
        let differs = |(a, b): (&u8, &u8)| a.abs_diff(*b) > 3;
        let worst = frame.iter().zip(expected).position(differs);
        if let Some(at) = worst {
            let (pixel, c) = (at / 3, at % 3);
            let (x, y) = (pixel % width, pixel / width);
            panic!(
                "{input:?} at {time}: {x},{y},{c}: {} {}",
                frame[at], expected[at]
            );
        }
    }
}

#[test]
#[ignore = "needs FFmpeg"]
fn pictures() {
    let folder = folder("pictures");
    for (name, size) in [("hd.sup", (1920, 1080)), ("sd.sup", (720, 480))] {
        let sets = [1, 2, 3].map(|seconds| Set {
            size,
            is_visible: seconds != 2,
            ..Set::example(seconds)
        });
        let data = sup(&sets);
        let path = folder.join(name);
        fs::write(&path, &data).unwrap();
        let track = read_sup(&data).unwrap();
        let size = (size.0.into(), size.1.into());
        compare_pictures(&track, &path, size, &[5, 15, 25, 35]);
    }
    let (idx, sub) = idx_and_sub(&spu());
    fs::write(folder.join("a.idx"), &idx).unwrap();
    fs::write(folder.join("a.sub"), &sub).unwrap();
    let tracks = read_vobsub(idx.as_bytes(), &sub).unwrap();
    // FFmpeg does not put together the first track, whose picture is split.
    compare_pictures(
        &tracks[1],
        &folder.join("a.idx"),
        (720, 480),
        &[10, 22, 28, 35],
    );
}

/// A Matroska file with one track, for subtitles or a video of 128 × 96.
fn matroska(codec: &str, config: &[u8], packets: &[Packet]) -> Vec<u8> {
    let element = |id: &[u8], contents: &[u8]| {
        let size = (contents.len() as u64 | 1 << 56).to_be_bytes();
        [id, &size, contents].concat()
    };
    let size = [element(&[0xb0], &[128]), element(&[0xba], &[96])];
    let is_video = codec.starts_with('V');
    let track = [
        element(&[0xd7], &[1]),
        element(&[0x73, 0xc5], &[1]),
        element(&[0x83], &[if is_video { 1 } else { 17 }]),
        element(&[0xe0], &size.concat()),
        element(&[0x86], codec.as_bytes()),
        element(&[0x63, 0xa2], config),
    ];
    let mut contents = element(&[0x15, 0x49, 0xa9, 0x66], &[]);
    contents.extend(element(
        &[0x16, 0x54, 0xae, 0x6b],
        &element(&[0xae], &track.concat()),
    ));
    for packet in packets {
        let time = (packet.start / 1_000_000) as u32;
        let block = [&[0x81, 0, 0, 0x80][..], &packet.data].concat();
        let cluster = [
            element(&[0xe7], &time.to_be_bytes()),
            element(&[0xa3], &block),
        ];
        contents.extend(element(&[0x1f, 0x43, 0xb6, 0x75], &cluster.concat()));
    }
    let header = element(&[0x42, 0x82], b"matroska");
    let mut file = element(&[0x1a, 0x45, 0xdf, 0xa3], &header);
    file.extend(element(&[0x18, 0x53, 0x80, 0x67], &contents));
    file
}

#[test]
#[ignore = "needs FFmpeg"]
fn dvb() {
    let folder = folder("dvb");
    let packet = |tenths: i64, data| Packet {
        start: tenths * 100_000_000,
        duration: None,
        data,
    };
    let clear = [dvb_segment(0x10, 1, &[5, 0x10]), dvb_segment(0x80, 1, &[])];
    // FFmpeg skips a page with the same version as the one before.
    let mut last = dvb_set(300);
    last[7] |= 0x20;
    let track = Track {
        format: Format::DvbSub,
        config: vec![0, 1, 0, 1, 0x10],
        language: None,
        name: None,
        packets: vec![
            packet(10, dvb_set(40)),
            packet(20, clear.concat()),
            packet(30, last),
        ],
    };
    let path = folder.join("a.mkv");
    let file = matroska("S_DVBSUB", &track.config, &track.packets);
    fs::write(&path, file).unwrap();
    compare_pictures(&track, &path, (720, 576), &[5, 15, 25, 35]);
}

/// FFmpeg makes the AVI file, too.
#[test]
#[ignore = "needs FFmpeg"]
fn xsub() {
    let folder = folder("xsub");
    let (source, path) = (folder.join("a.idx"), folder.join("a.avi"));
    let (idx, sub) = idx_and_sub(&spu());
    fs::write(&source, idx).unwrap();
    fs::write(folder.join("a.sub"), sub).unwrap();
    let source = source.to_str().unwrap();
    let output = path.to_str().unwrap();
    ffmpeg(&["-i", source, "-map", "0:1", "-c:s", "xsub", output]);
    let file = fs::read(&path).unwrap();
    let starts = (0..file.len()).filter(|&at| file[at..].starts_with(b"00sb"));
    let mut packets = Vec::new();
    for at in starts {
        let size = u32::from_le_bytes(file[at + 4..at + 8].try_into().unwrap());
        let data = file[at + 8..].get(..size as usize).unwrap_or_default();
        if data.starts_with(b"[") {
            packets.push(Packet {
                data: data.to_vec(),
                ..Packet::default()
            });
        }
    }
    let track = Track {
        format: Format::Xsub,
        config: b"DXSB".to_vec(),
        language: None,
        name: None,
        packets,
    };
    compare_pictures(&track, &path, (720, 480), &[10, 22, 28, 35]);
}

/// Without the time, because FFmpeg does not take into account that pictures of
/// American television last a bit longer.
#[test]
#[ignore = "needs FFmpeg"]
fn scc_file() {
    let path = folder("scc").join("a.scc");
    fs::write(&path, scc()).unwrap();
    let file = TextFile::parse(scc().as_bytes(), &Options::default()).unwrap();
    let ours: Vec<_> = file.cues.iter().map(Cue::plain_text).collect();
    let theirs = cues_of_ffmpeg(&path).into_iter();
    let theirs: Vec<_> = theirs.map(|cue| cue.2.trim_start().to_owned()).collect();
    assert_eq!(ours, theirs);
}

#[test]
#[ignore = "needs FFmpeg"]
fn mcc_file() {
    let path = folder("mcc").join("a.mcc");
    fs::write(&path, mcc()).unwrap();
    let file = TextFile::parse(mcc().as_bytes(), &Options::default()).unwrap();
    let ours = file.cues.iter().map(|cue| {
        let hundredths = |time: i64| (time + 5_000_000) / 10_000_000;
        (
            hundredths(cue.start),
            hundredths(cue.end.unwrap()),
            cue.plain_text(),
        )
    });
    assert_eq!(ours.collect::<Vec<_>>(), cues_of_ffmpeg(&path));
}

/// Splits a video where pictures begin.
fn split_video(data: &[u8], is_start: fn(&[u8]) -> bool) -> Vec<Vec<u8>> {
    let mut starts: Vec<_> = (0..data.len())
        .filter(|&at| is_start(&data[at..]))
        .collect();
    // What is before the first picture belongs to it.
    starts[0] = 0;
    starts.push(data.len());
    starts
        .windows(2)
        .map(|part| data[part[0]..part[1]].to_vec())
        .collect()
}

/// Captions in videos with pictures that are not stored in the order in which
/// they are shown.
#[test]
#[ignore = "needs FFmpeg"]
fn captions_in_videos() {
    let mut pairs = pop_on(&[(13, 0, "Moonforge"), (14, 4, "is open")]);
    pairs.extend([[0, 0]; 20]);
    pairs.push(ERASE);
    pairs.extend(pop_on(&[(14, 0, "again")]));
    pairs.extend([[0, 0]; 20]);
    pairs.push(ERASE);
    let folder = folder("captions");
    let words = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    let path = |name: &str| folder.join(name).to_str().unwrap().to_owned();
    let is_unit = |data: &[u8]| data.starts_with(&[0, 0, 1, 9]);
    // The first slice of a picture.
    let is_hevc_unit = |data: &[u8]| matches!(data, [0, 0, 1, kind, _, flags, ..] if kind >> 1 & 63 < 32 && flags & 0x80 != 0);
    let is_picture = |data: &[u8]| data.starts_with(&[0, 0, 1, 0]);
    let x264 = "-c:v libx264 -bf 3 -b_strategy 0 -aud 1";
    let x265 = "-c:v libx265 -x265-params bframes=3:b-adapt=0:log-level=none";
    type IsStart = fn(&[u8]) -> bool;
    let cases: [(Format, &str, &str, &str, IsStart); 3] = [
        (
            Format::H264Captions,
            "h264",
            "V_MPEG4/ISO/AVC",
            x264,
            is_unit,
        ),
        (
            Format::HevcCaptions,
            "hevc",
            "V_MPEGH/ISO/HEVC",
            x265,
            is_hevc_unit,
        ),
        (
            Format::Mpeg2Captions,
            "m2v",
            "V_MPEG2",
            "-c:v mpeg2video -bf 2",
            is_picture,
        ),
    ];
    for (format, name, id, codec, is_start) in cases {
        let (file, raw) = (path(&format!("{name}.mkv")), path(&format!("raw.{name}")));
        let source = "testsrc2=s=128x96:r=30000/1001:d=4";
        let mut arguments = vec!["-f", "lavfi", "-i", source, "-pix_fmt", "yuv420p"];
        arguments.extend(codec.split(' '));
        arguments.push(&file);
        ffmpeg(&arguments);
        ffmpeg(&["-i", &file, "-c", "copy", &raw]);
        let times = Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-show_entries",
                "packet=pts_time",
                "-of",
                "csv=p=0",
                &file,
            ])
            .output()
            .unwrap();
        let times = String::from_utf8(times.stdout).unwrap();
        let times = times.lines().map(|time| time.parse::<f64>().unwrap());
        let times: Vec<_> = times.map(|time| (time * 1e9) as i64).collect();
        assert!(!times.is_sorted());
        let first = *times.iter().min().unwrap();
        let mut packets = Vec::new();
        let mut decoder = Decoder::new(format, b"").unwrap();
        let data = fs::read(&raw).unwrap();
        let all = split_video(&data, is_start);
        assert_eq!(all.len(), times.len());
        for (picture, time) in all.iter().zip(times) {
            let at = ((time - first) as f64 * 30.0 / 1.001e9).round() as usize;
            let groups = groups(&[*pairs.get(at).unwrap_or(&[0, 0])]);
            let new = match format {
                Format::H264Captions => [&[0, 0, 0, 1, 6][..], &message(&groups)].concat(),
                Format::HevcCaptions => [&[0, 0, 0, 1, 78, 1][..], &message(&groups)].concat(),
                _ => {
                    let head = b"\0\0\x01\xb2GA94\x03\x41\xff";
                    [&head[..], &groups, &[255]].concat()
                }
            };
            // In front of the first part with pixels.
            let slice = picture.windows(4).position(|code| {
                code[..3] == [0, 0, 1]
                    && match format {
                        Format::H264Captions => matches!(code[3] & 31, 1..=5),
                        Format::HevcCaptions => code[3] >> 1 & 63 < 32,
                        _ => code[3] == 1,
                    }
            });
            let mut slice = slice.unwrap();
            // The code can have a zero more.
            if picture[..slice].ends_with(&[0]) {
                slice -= 1;
            }
            let picture = [&picture[..slice], &new, &picture[slice..]].concat();
            decoder.push(&picture, None, time - first, None).unwrap();
            packets.push(Packet {
                start: time - first,
                duration: None,
                data: picture,
            });
        }
        decoder.finish();
        let mut ours: Vec<(i64, String)> = Vec::new();
        while let Some(Item::Screen(screen)) = decoder.next_item() {
            let text: Vec<_> = screen.cues.iter().map(Cue::plain_text).collect();
            let text = text.concat().replace('\u{a0}', " ");
            if !text.is_empty() {
                ours.push(((screen.start + 5_000_000) / 10_000_000, words(&text)));
            }
        }
        let (file, ass) = (path("captions.mkv"), path("captions.ass"));
        fs::write(&file, matroska(id, b"", &packets)).unwrap();
        let input = format!("movie={file}[out0+subcc]");
        ffmpeg(&["-f", "lavfi", "-i", &input, "-map", "0:s", &ass]);
        let theirs = cues_of_ffmpeg(Path::new(&ass)).into_iter();
        let theirs: Vec<_> = theirs.map(|cue| (cue.0, words(&cue.2))).collect();
        assert_eq!(ours, theirs, "{name}");
    }
}

/// Puts Teletext into a stream of digital television.
fn transport_stream(packets: &[Packet]) -> Vec<u8> {
    let checksum = |data: &[u8]| {
        let bit = |sum: u32| sum << 1 ^ if sum >> 31 == 1 { 0x04c1_1db7 } else { 0 };
        let byte =
            |sum: u32, byte: &u8| (0..8).fold(sum ^ u32::from(*byte) << 24, |sum, _| bit(sum));
        data.iter().fold(u32::MAX, byte)
    };
    let table = |id: u8, contents: &[u8]| {
        let length = contents.len() as u8 + 9;
        let mut table = vec![id, 0xb0, length, 0, 1, 0xc1, 0, 0];
        table.extend(contents);
        table.extend(checksum(&table).to_be_bytes());
        table.insert(0, 0);
        table.resize(184, 255);
        table
    };
    let programs = table(0, &[0, 1, 0xe1, 0]);
    let streams = [0xe1, 1, 0xf0, 0, 6, 0xe1, 1, 0xf0, 7, 0x56, 5];
    let streams = table(2, &[&streams[..], b"eng\x10\x88"].concat());
    let mut units = vec![(0, programs), (0x100, streams)];
    let mut clocks = Vec::new();
    for packet in packets {
        let time = packet.start as u64 * 9 / 100_000;
        let length = (packet.data.len() as u16 + 39).to_be_bytes();
        let mut data = vec![0, 0, 1, 0xbd, length[0], length[1], 0x84, 0x80, 36];
        data.push(0x21 | (time >> 29) as u8 & 14);
        data.extend((((time >> 15 & 0x7fff) << 1 | 1) as u16).to_be_bytes());
        data.extend((((time & 0x7fff) << 1 | 1) as u16).to_be_bytes());
        data.resize(45, 255);
        data.extend(&packet.data);
        units.push((0x101, data));
        clocks.push(time as u32 >> 1);
    }
    let mut stream = Vec::new();
    let mut counter = 0;
    let mut clocks = clocks.into_iter();
    for (id, data) in units {
        if id == 0x101 {
            // The clock of the stream has a packet of its own.
            stream.extend([0x47, 1, 1, 0x20, 183, 0x10]);
            stream.extend(clocks.next().unwrap().to_be_bytes());
            stream.extend([0x7e, 0]);
            stream.resize(stream.len().next_multiple_of(188), 255);
        }
        for (i, part) in data.chunks(184).enumerate() {
            let start = if i == 0 { 0x40 } else { 0 };
            stream.extend([0x47, start | (id >> 8) as u8, id as u8]);
            stream.push(0x10 | if id == 0x101 { counter } else { 0 });
            counter = (counter + u8::from(id == 0x101)) % 16;
            stream.extend(part);
        }
    }
    stream
}

#[test]
#[ignore = "needs FFmpeg"]
fn teletext_pages() {
    let more = [(60, 4, 0), (12, 0x12, b'e'.into()), (14, 15, 0x55)];
    let pages = [
        vec![
            row(888, 20, 8, b"\x0d\x0b\x0b\x03Moonforge {1}\x07is\x0a\x0a"),
            row(888, 22, 14, b"\x0d\x0b\x0bopen #\x0a\x0a"),
        ],
        vec![],
        vec![
            additions(888, &more),
            row(888, 20, 10, b"\x0b\x0be # Whiplash"),
        ],
        vec![
            choose_letters(888, 28, 36),
            row(888, 3, 5, b"\x0b\x0bMoonforge"),
        ],
        vec![],
    ];
    let packets = (1..).zip(pages).map(|(second, rows)| {
        let lines = [vec![title(888, true, 0)], rows, vec![title(800, true, 0)]];
        Packet {
            start: second * 1_000_000_000,
            duration: None,
            data: teletext(&lines.concat()),
        }
    });
    let packets: Vec<_> = packets.collect();
    let mut decoder = Decoder::new(Format::Teletext, b"eng\x10\x88").unwrap();
    let mut shown = Vec::new();
    for packet in &packets {
        decoder
            .push(&packet.data, None, packet.start, None)
            .unwrap();
        while let Some(Item::Screen(screen)) = decoder.next_item() {
            let text = screen.cues.iter().map(Cue::plain_text);
            shown.push((screen.start / 10_000_000, text.collect::<String>()));
        }
    }
    let path = folder("teletext").join("a.ts");
    fs::write(&path, transport_stream(&packets)).unwrap();
    let ass = ffmpeg(&[
        "-copyts",
        "-txt_format",
        "ass",
        "-txt_page",
        "888",
        "-i",
        path.to_str().unwrap(),
        "-f",
        "ass",
        "-",
    ]);
    let expected = events(&ass);
    let trim = |text: String| {
        let lines = text.lines().map(|line| line.trim().replace('\u{a0}', " "));
        lines.filter(|line| !line.is_empty()).collect::<Vec<_>>()
    };
    let shown = shown.into_iter().map(|(start, text)| (start, trim(text)));
    let expected = expected
        .into_iter()
        .map(|(start, _, text)| (start, trim(text)));
    assert_eq!(shown.collect::<Vec<_>>(), expected.collect::<Vec<_>>());
}
