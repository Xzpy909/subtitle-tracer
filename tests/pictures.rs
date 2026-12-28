//! Formats that consist of pictures, in files made by hand.

mod common;

use common::{
    Set, cvd, dvb_row, dvb_segment, dvb_set, idx_and_sub, pgs_packet, spu, sup, svcd, xsub,
};
use subtitle_tracer::{Decoder, Error, Format, Item, Picture, read_sup, read_vobsub};

const SECOND: i64 = 1_000_000_000;

fn pictures(decoder: &mut Decoder) -> Vec<Picture> {
    std::iter::from_fn(|| decoder.next_item())
        .map(|item| match item {
            Item::Picture(picture) => picture,
            Item::Text(cue) => panic!("{cue:?}"),
        })
        .collect()
}

#[test]
fn pgs() {
    let sets = [Set::example(1), Set::clear(3)];
    let track = read_sup(&sup(&sets)).unwrap();
    assert_eq!(track.format, Format::Pgs);
    assert_eq!(track.packets.len(), 2);
    let mut decoder = Decoder::new(track.format, &track.config).unwrap();
    for packet in &track.packets {
        decoder
            .push(&packet.data, None, packet.start, packet.duration)
            .unwrap();
    }
    let found = pictures(&mut decoder);
    assert_eq!(found.len(), 2);
    let picture = &found[0];
    assert_eq!((picture.start, picture.end), (SECOND, None));
    assert_eq!((picture.width, picture.height), (1920, 1080));
    let part = &picture.parts[0];
    assert_eq!(
        (part.x, part.y, part.width, part.height),
        (100, 900, 300, 3)
    );
    // Transparent, then white, then half white, and the last row is empty.
    assert_eq!(part.pixels[..4], [0; 4]);
    assert_eq!(part.pixels[40..44], [255; 4]);
    assert_eq!(part.pixels[1200..1204], [128; 4]);
    assert_eq!(part.pixels[2400..], [0; 1200]);
    assert_eq!((found[1].start, found[1].parts.len()), (3 * SECOND, 0));
}

#[test]
fn pgs_after_a_seek() {
    let mut set = Set::example(1);
    let first = pgs_packet(&set);
    set.state = 0;
    set.has_objects = false;
    let second = pgs_packet(&set);
    assert!(Format::Pgs.is_key(&first) && !Format::Pgs.is_key(&second));
    let mut decoder = Decoder::new(Format::Pgs, b"").unwrap();
    // It needs what came before.
    decoder.push(&second, None, SECOND, None).unwrap();
    assert_eq!(pictures(&mut decoder), []);
    decoder.push(&first, None, SECOND, None).unwrap();
    decoder.push(&second, None, 2 * SECOND, None).unwrap();
    let found = pictures(&mut decoder);
    assert_eq!(found[0].parts, found[1].parts);
    decoder.reset();
    decoder.push(&second, None, SECOND, None).unwrap();
    assert_eq!(pictures(&mut decoder), []);
}

#[test]
fn pgs_in_single_segments() {
    let mut set = Set::example(1);
    set.crop = Some([5, 0, 9, 1]);
    set.is_forced = true;
    let packet = pgs_packet(&set);
    let mut decoder = Decoder::new(Format::Pgs, b"").unwrap();
    let mut rest = &packet[..];
    while !rest.is_empty() {
        let length = 3 + usize::from(u16::from_be_bytes([rest[1], rest[2]]));
        decoder.push(&rest[..length], None, SECOND, None).unwrap();
        rest = &rest[length..];
    }
    let found = pictures(&mut decoder);
    let part = &found[0].parts[0];
    assert_eq!((part.width, part.height, part.is_forced), (9, 1, true));
    let expected = [[0; 4], [0; 4], [0; 4], [0; 4], [0; 4]].concat();
    assert_eq!(part.pixels[..20], expected);
    assert_eq!(part.pixels[20..], [255; 16]);
}

#[test]
fn vobsub() {
    let picture = spu();
    let (idx, sub) = idx_and_sub(&picture);
    let tracks = read_vobsub(idx.as_bytes(), &sub).unwrap();
    assert_eq!(tracks.len(), 2);
    assert_eq!(tracks[0].language.as_deref(), Some("en"));
    assert_eq!(tracks[1].name.as_deref(), Some("Comments"));
    assert_eq!(tracks[0].packets.len(), 1);
    assert_eq!(tracks[0].packets[0].start, 1_500_000_000);
    // The second track comes half a second later.
    assert_eq!(tracks[1].packets[0].start, 2_000_000_000);
    for track in &tracks {
        let packet = &track.packets[0];
        assert_eq!(packet.data, picture);
        let mut decoder = Decoder::new(track.format, &track.config).unwrap();
        decoder
            .push(&packet.data, None, packet.start, None)
            .unwrap();
        let found = pictures(&mut decoder);
        assert_eq!(found.len(), 1);
        let picture = &found[0];
        assert_eq!((picture.width, picture.height), (720, 480));
        assert_eq!(picture.start, packet.start);
        assert_eq!(picture.end, Some(packet.start + 100 * 1024 * 100_000 / 9));
        let part = &picture.parts[0];
        assert_eq!((part.x, part.y, part.width, part.height), (16, 400, 8, 2));
        let red = [255, 0, 0, 255];
        let expected = [vec![red; 3], vec![[0; 4]; 5], vec![[0, 136, 0, 136]; 8]].concat();
        assert_eq!(part.pixels, expected.concat());
    }
}

#[test]
fn wrong_files() {
    assert_eq!(read_sup(b"nothing"), Err(Error::UnknownFormat));
    assert_eq!(read_vobsub(b"nothing", b""), Err(Error::UnknownFormat));
    let mut decoder = Decoder::new(Format::VobSub, b"").unwrap();
    assert!(decoder.push(b"\0\x04\0", None, 0, None).is_err());
    let data = sup(&[Set::example(1)]);
    // What is there before the end is kept.
    let track = read_sup(&data[..data.len() - 1]).unwrap();
    assert_eq!(track.packets.len(), 1);
}

/// Reads a packet of DVB subtitles that has no mistakes.
fn dvb(decoder: &mut Decoder, packet: &[u8], start: i64) -> Vec<Picture> {
    decoder.push(packet, None, start, None).unwrap();
    pictures(decoder)
}

#[test]
fn dvb_depths() {
    let mut decoder = Decoder::new(Format::DvbSub, &[0, 1, 0, 1, 0x10]).unwrap();
    let found = dvb(&mut decoder, &dvb_set(40), SECOND);
    assert_eq!(found.len(), 1);
    let picture = &found[0];
    // It disappears after five seconds.
    assert_eq!((picture.start, picture.end), (SECOND, Some(6 * SECOND)));
    assert_eq!((picture.width, picture.height), (720, 576));
    let yellow = [127, 127, 0, 127];
    let white = [252, 252, 252, 255];
    // The colors that are not sent are the usual ones.
    let four = |n| match n {
        7 => [255; 4],
        9 => [127, 0, 0, 255],
        _ => [127, 127, 127, 255],
    };
    for (part, depth) in picture.parts.iter().zip([2, 4, 8]) {
        assert_eq!((part.x, part.width, part.height), (40, 60, 6));
        let color = |n: u8| match (n, depth) {
            (0, _) => [0; 4],
            (1, _) => yellow,
            (2, _) => white,
            (_, 2) => [127, 127, 127, 255],
            (_, 4) => four(n),
            _ => [0, 0, 85, 255],
        };
        let edge = vec![2; 60];
        let mut row = vec![2; 3];
        row.extend(dvb_row(depth));
        row.extend([2; 4]);
        for (y, found) in part.pixels.chunks(240).enumerate() {
            let expected = if (1..5).contains(&y) { &row } else { &edge };
            for (x, (&n, found)) in expected.iter().zip(found.chunks(4)).enumerate() {
                assert_eq!(found, color(n), "{depth}: {x},{y}");
            }
        }
    }
}

#[test]
fn dvb_changes() {
    let mut decoder = Decoder::new(Format::DvbSub, b"").unwrap();
    let clear = [dvb_segment(0x10, 1, &[5, 0]), dvb_segment(0x80, 1, &[])].concat();
    let first = dvb_set(40);
    assert!(Format::DvbSub.is_key(&first) && !Format::DvbSub.is_key(&clear));
    // After a seek, one has to wait for a page that is complete.
    assert_eq!(dvb(&mut decoder, &clear, 0), []);
    let before = dvb(&mut decoder, &first, SECOND);
    assert_eq!(dvb(&mut decoder, &clear, 2 * SECOND)[0].parts, []);
    // A region comes back in another place, on a larger screen with a window, and
    // without the segment for the end.
    let screen = [8, 7, 127, 4, 55, 0, 100, 4, 0, 0, 200, 4, 0];
    let again = [
        vec![0x20, 0],
        dvb_segment(0x14, 1, &screen),
        dvb_segment(0x10, 1, &[0, 0, 2, 0, 0, 9, 0, 8]),
        vec![0xff],
    ];
    let found = &dvb(&mut decoder, &again.concat(), 3 * SECOND)[0];
    assert_eq!((found.width, found.height, found.end), (1920, 1080, None));
    let part = &found.parts[0];
    assert_eq!((found.parts.len(), part.x, part.y), (1, 109, 208));
    assert_eq!(part.pixels, before[0].parts[1].pixels);
    decoder.reset();
    assert_eq!(dvb(&mut decoder, &again.concat(), 0), []);
}

#[test]
fn dvb_pages() {
    // The packet belongs to page 1.
    for (config, count) in [([0, 1, 0, 2], 1), ([0, 2, 0, 1], 1), ([0, 2, 0, 3], 0)] {
        let mut decoder = Decoder::new(Format::DvbSub, &config).unwrap();
        assert_eq!(dvb(&mut decoder, &dvb_set(0), 0).len(), count);
    }
}

/// An object with holes over one that is compressed like a PNG file, and maps for
/// the colors.
#[test]
fn dvb_kinds_of_objects() {
    let region = [
        vec![1, 8, 0, 4, 0, 2, 2 << 5 | 2 << 2, 0, 0, 0],
        vec![0, 1, 0, 0, 0, 0],
        vec![0, 2, 0, 0, 0, 0],
    ];
    // Rows with the numbers 1 2 3 4 and 2 4 6 8, the second as what is added.
    let raw = [0u8, 1, 2, 3, 4, 2, 1, 2, 3, 4];
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in &raw {
        a += u32::from(byte);
        b += a;
    }
    let mut zlib = vec![0x78, 1, 1, 10, 0, 245, 255];
    zlib.extend(raw);
    zlib.extend((b << 16 | a).to_be_bytes());
    let mut bitmap = vec![0, 1, 2 << 2, 0, 4, 0, 2, 0, zlib.len() as u8];
    bitmap.extend(zlib);
    // 1 2 3 0 become a hole, 9, 7 and 12.
    let holes = [0x20, 0xc5, 0x97, 0x10, 0b0110_1100, 0b0100_0000];
    let object = [&[0, 2, 2, 0, 6, 0, 6][..], &holes, &holes].concat();
    let packet = [
        dvb_segment(0x10, 1, &[5, 4, 1, 0, 0, 0, 0, 0]),
        dvb_segment(0x11, 1, &region.concat()),
        dvb_segment(0x13, 1, &bitmap),
        dvb_segment(0x13, 1, &object),
    ];
    let mut decoder = Decoder::new(Format::DvbSub, b"").unwrap();
    let found = dvb(&mut decoder, &packet.concat(), 0);
    let expected = [
        // Red from the first object, then 9, 7 and 12.
        [
            [255, 0, 0, 255],
            [127, 0, 0, 255],
            [255; 4],
            [0, 0, 127, 255],
        ],
        // Green.
        [
            [0, 255, 0, 255],
            [127, 0, 0, 255],
            [255; 4],
            [0, 0, 127, 255],
        ],
    ];
    assert_eq!(found[0].parts[0].pixels, expected.concat().concat());
}

#[test]
fn xsub_pictures() {
    for (name, alpha) in [("DXSB", 255), ("DXSA", 51)] {
        let mut decoder = Decoder::new(Format::Xsub, name.as_bytes()).unwrap();
        decoder.set_size(640, 480);
        let packet = xsub(name == "DXSA");
        decoder.push(&packet, None, 0, None).unwrap();
        let found = pictures(&mut decoder);
        let picture = &found[0];
        let end = 62_250_000_000;
        assert_eq!((picture.start, picture.end), (1_500_000_000, Some(end)));
        assert_eq!((picture.width, picture.height), (640, 480));
        let part = &picture.parts[0];
        assert_eq!((part.x, part.y, part.width, part.height), (16, 400, 8, 2));
        let red = [255, 0, 0, 255];
        let expected = [vec![red; 3], vec![[0; 4]; 5], vec![[0, alpha, 0, alpha]; 8]];
        assert_eq!(part.pixels, expected.concat().concat());
    }
}

#[test]
fn svcd_and_cvd() {
    for (format, packets) in [(Format::Svcd, svcd()), (Format::Cvd, cvd())] {
        let mut decoder = Decoder::new(format, b"").unwrap();
        decoder.set_size(480, 576);
        // The first half alone, and then a new start.
        decoder.push(&packets[0], None, 0, None).unwrap();
        for packet in &packets {
            assert_eq!(pictures(&mut decoder), []);
            decoder.push(packet, None, SECOND, None).unwrap();
        }
        let found = pictures(&mut decoder);
        let picture = &found[0];
        assert_eq!((picture.start, picture.end), (SECOND, Some(2 * SECOND)));
        assert_eq!((picture.width, picture.height), (480, 576));
        let part = &picture.parts[0];
        assert_eq!((part.x, part.y, part.width, part.height), (16, 400, 6, 4));
        let half = if format == Format::Svcd { 128 } else { 136 };
        let color = |n: u8| match n {
            0 => [0; 4],
            1 => [254, 0, 0, 255],
            2 => [255; 4],
            _ => [half; 4],
        };
        let rows = [1, 1, 0, 0, 0, 0, 3, 3, 3, 3, 3, 3];
        let rows = rows.into_iter().chain([0, 2, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1]);
        assert_eq!(part.pixels, rows.flat_map(color).collect::<Vec<_>>());
        // The second half alone.
        decoder.reset();
        assert!(decoder.push(&packets[1], None, SECOND, None).is_err() || format == Format::Cvd);
    }
}
