//! Formats that consist of pictures, in files made by hand.

mod common;

use common::{Set, idx_and_sub, pgs_packet, spu, sup};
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
