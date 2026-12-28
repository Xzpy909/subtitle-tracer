//! Makes small subtitles that consist of pictures.

#![allow(dead_code)]

pub mod broadcast;
pub mod captions;
pub mod textst;

/// What is shown from one moment on, in the format of Blu-ray discs.
pub struct Set {
    pub seconds: u32,
    /// 0x80 forgets everything before, and 0 changes only what is given.
    pub state: u8,
    pub size: (u16, u16),
    pub is_visible: bool,
    pub has_objects: bool,
    pub is_forced: bool,
    pub crop: Option<[u16; 4]>,
}

impl Set {
    pub fn example(seconds: u32) -> Set {
        Set {
            seconds,
            state: 0x80,
            size: (1920, 1080),
            is_visible: true,
            has_objects: true,
            is_forced: false,
            crop: None,
        }
    }

    pub fn clear(seconds: u32) -> Set {
        Set {
            is_visible: false,
            has_objects: false,
            state: 0,
            ..Set::example(seconds)
        }
    }
}

fn segment(kind: u8, contents: &[u8]) -> Vec<u8> {
    let mut segment = vec![kind];
    segment.extend((contents.len() as u16).to_be_bytes());
    segment.extend(contents);
    segment
}

fn words(values: &[u16]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.to_be_bytes())
        .collect()
}

fn pgs_segments(set: &Set) -> Vec<Vec<u8>> {
    let mut composition = words(&[set.size.0, set.size.1]);
    composition.extend([0x10, 0, 1, set.state, 0, 0, u8::from(set.is_visible)]);
    if set.is_visible {
        let flags = u8::from(set.crop.is_some()) << 7 | u8::from(set.is_forced) << 6;
        composition.extend([0, 1, 0, flags]);
        composition.extend(words(&[100, set.size.1 / 6 * 5]));
        composition.extend(
            words(&set.crop.unwrap_or_default()[..])
                .iter()
                .take(match set.crop {
                    Some(_) => 8,
                    None => 0,
                }),
        );
    }
    let mut segments = vec![segment(0x16, &composition)];
    if set.has_objects {
        // White, half white, and a red.
        let palette = [
            0, 0, 1, 235, 128, 128, 255, 2, 235, 128, 128, 128, 3, 81, 240, 90, 255,
        ];
        segments.push(segment(0x14, &palette));
        // 10 transparent pixels, 4 times white, and 286 times red.
        let mut pixels = vec![0, 10, 1, 1, 1, 1, 0, 0xc1, 0x1e, 3, 0, 0];
        // 300 times half white, and then a transparent row.
        pixels.extend([0, 0xc1, 0x2c, 2, 0, 0, 0, 0x41, 0x2c, 0, 0]);
        let length = pixels.len() as u32 + 4;
        let mut start = vec![0, 1, 0, 0x80];
        start.extend(&length.to_be_bytes()[1..]);
        start.extend(words(&[300, 3]));
        // In two parts, as large objects are.
        let (first, second) = pixels.split_at(5);
        start.extend(first);
        segments.push(segment(0x15, &start));
        segments.push(segment(0x15, &[&[0, 1, 0, 0x40], second].concat()));
    }
    segments.push(segment(0x80, &[]));
    segments
}

/// All segments of a set, as Matroska has them.
pub fn pgs_packet(set: &Set) -> Vec<u8> {
    pgs_segments(set).concat()
}

/// A `.sup` file.
pub fn sup(sets: &[Set]) -> Vec<u8> {
    let mut file = Vec::new();
    for set in sets {
        for segment in pgs_segments(set) {
            file.extend(b"PG");
            file.extend((set.seconds * 90_000).to_be_bytes());
            file.extend([0; 4]);
            file.extend(segment);
        }
    }
    file
}

/// A picture of a DVD with two rows of 8 pixels.
pub fn spu() -> Vec<u8> {
    // 3 times value 1 and the rest 0. Then 8 times value 2.
    let pixels = [0xd0, 0x00, 0x00, 0x22];
    let pixels: Vec<u8> = pixels.iter().copied().chain([0; 2]).collect();
    let control = 4 + pixels.len() as u16;
    let mut commands = words(&[0, control + 24]);
    // Palette entries 3, 2, 1, 0 for the values 3 to 0, and their opacity.
    commands.extend([3, 0x32, 0x10, 4, 0x08, 0xf0]);
    commands.extend([5, 0x01, 0x00, 0x17, 0x19, 0x01, 0x91]);
    commands.extend([6, 0, 4, 0, 7, 1, 0xff]);
    commands.extend(words(&[100, control + 24]));
    commands.extend([2, 0xff]);
    let mut picture = words(&[control + commands.len() as u16, control]);
    picture.extend(pixels);
    picture.extend(commands);
    picture
}

/// The same picture in two tracks. In the first it is split into two packets,
/// with the one of the second track in between.
pub fn idx_and_sub(picture: &[u8]) -> (String, Vec<u8>) {
    let packet = |track: u8, data: &[u8]| {
        let mut packet = vec![0, 0, 1, 0xba, 0x44, 0, 4, 0, 4, 1, 1, 0x89, 0xc3, 0xf8];
        packet.extend([0, 0, 1, 0xbd]);
        packet.extend((data.len() as u16 + 4).to_be_bytes());
        packet.extend([0x81, 0, 0, 0x20 | track]);
        packet.extend(data);
        packet
    };
    let (first, second) = picture.split_at(10);
    let mut sub = packet(0, first);
    let position = sub.len();
    sub.extend(packet(1, picture));
    sub.extend(packet(0, second));
    let palette = "000000, ff0000, 00ff00, 0000ff".to_owned() + &", 000000".repeat(12);
    let index = format!(
        "# VobSub index file, v7 (do not modify this line!)\nsize: 720x480\npalette: {palette}\n\n\
         id: en, index: 0\ntimestamp: 00:00:01:500, filepos: 000000000\n\
         timestamp: 00:00:05:000, filepos: 0ffffffff\n\n\
         id: de, index: 1\nalt: Comments\ndelay: 00:00:00:500\n\
         timestamp: 00:00:01:500, filepos: {position:09x}\n"
    );
    (index, sub)
}

/// A PNG picture of 4 × 2 pixels: red with growing opacity above, blue below.
pub fn png() -> Vec<u8> {
    let mut raw = Vec::new();
    for color in [[255, 0, 0], [0, 0, 255]] {
        raw.push(0);
        for alpha in [0, 51, 102, 255] {
            raw.extend(color);
            raw.push(alpha);
        }
    }
    // A single part that is not compressed.
    let mut data = vec![0x78, 0x01, 1];
    data.extend((raw.len() as u16).to_le_bytes());
    data.extend((!(raw.len() as u16)).to_le_bytes());
    data.extend(&raw);
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in &raw {
        a = (a + u32::from(byte)) % 65521;
        b = (b + a) % 65521;
    }
    data.extend((b << 16 | a).to_be_bytes());

    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    let header = [0, 0, 0, 4, 0, 0, 0, 2, 8, 6, 0, 0, 0];
    for (kind, contents) in [(b"IHDR", &header[..]), (b"IDAT", &data), (b"IEND", &[])] {
        png.extend((contents.len() as u32).to_be_bytes());
        png.extend(kind);
        png.extend(contents);
        // The checksum is not looked at.
        png.extend([0; 4]);
    }
    png
}

/// The same with premultiplied alpha.
pub fn png_pixels() -> Vec<u8> {
    let row = |color: usize| {
        [0, 51, 102, 255].into_iter().flat_map(move |alpha| {
            let mut pixel = [0, 0, 0, alpha];
            pixel[color] = alpha;
            pixel
        })
    };
    row(0).chain(row(2)).collect()
}

pub fn base64(data: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::new();
    for part in data.chunks(3) {
        let bytes = [0, 1, 2].map(|i| u32::from(*part.get(i).unwrap_or(&0)));
        let bits = bytes[0] << 16 | bytes[1] << 8 | bytes[2];
        for i in 0..4 {
            text.push(match i <= part.len() {
                true => char::from(LETTERS[(bits >> (18 - 6 * i) & 63) as usize]),
                false => '=',
            });
        }
    }
    text
}

/// A TTML document in which `address` is used as a picture for one and then for
/// two places. `#i` is the one inside.
pub fn picture_document(address: &str) -> String {
    let data = base64(&png());
    format!(
        "<tt tts:extent='100px 50px'><head><metadata><smpte:image xml:id='i' imageType='PNG' encoding='Base64'>\
         {data}</smpte:image></metadata><layout><region xml:id='r' tts:origin='10px 20px' tts:extent='4px 2px'/>\
         <region xml:id='s' tts:origin='50% 0%' tts:extent='50% 100%'/></layout></head><body>\
         <div region='r' begin='1s' end='3s' smpte:backgroundImage='{address}'/>\
         <div region='s' begin='2s' end='3s' itts:forcedDisplay='true' smpte:backgroundImage='{address}' \
         smpte:backgroundImageVertical='bottom'/></body></tt>"
    )
}

/// A segment of DVB subtitles.
pub fn dvb_segment(kind: u8, page: u16, contents: &[u8]) -> Vec<u8> {
    let mut segment = vec![0x0f, kind];
    segment.extend(words(&[page, contents.len() as u16]));
    segment.extend(contents);
    segment
}

/// Pixels of 2 bits each, with all kinds of runs: 1 × 1, 4 × 2, 2 × 0, 13 × 3,
/// 30 × 1, 1 × 0, 2 × 2. That makes 53.
const TWO_BITS: &str = "01 001 001 10 000001 0000 10 0001 11 0000 11 00000001 01 0001 10 10 000000";

/// 1 × 1, 3 × 0, 5 × 2, 10 × 9, 26 × 15, 1 × 0, 2 × 0, 5 × 7. That makes 53.
const FOUR_BITS: &str = "0001 0000 0001 0000 1001 0010 0000 1110 0001 1001 0000 1111 00000001 1111 \
                         0000 1100 0000 1101 0111 0111 0111 0111 0111 00000000";

/// 1 × 1, 20 × 0, 32 × 200. That makes 53.
const EIGHT_BITS: &str = "00000001 00000000 00010100 00000000 10100000 11001000 00000000 00000000";

fn bits(text: &str) -> Vec<u8> {
    let bits: Vec<u8> = text.bytes().filter(|b| b"01".contains(b)).collect();
    let byte = |bits: &[u8]| (0..8).fold(0, |all, i| all << 1 | bits.get(i).unwrap_or(&48) & 1);
    bits.chunks(8).map(byte).collect()
}

/// The numbers of the colors in a row of the objects.
pub fn dvb_row(depth: u32) -> Vec<u8> {
    let runs: &[(usize, u8)] = match depth {
        2 => &[(1, 1), (4, 2), (2, 0), (13, 3), (30, 1), (1, 0), (2, 2)],
        4 => &[(1, 1), (3, 0), (5, 2), (10, 9), (26, 15), (3, 0), (5, 7)],
        _ => &[(1, 1), (20, 0), (32, 200)],
    };
    let runs = runs.iter().map(|&(count, color)| vec![color; count]);
    runs.collect::<Vec<_>>().concat()
}

/// A display set with one object of 53 × 4 pixels for each depth. All of them are
/// in regions of their own that are 60 × 6 pixels large, at `x`.
pub fn dvb_set(x: u16) -> Vec<u8> {
    let mut page = vec![5, 0x08];
    let mut others = Vec::new();
    for (id, code, text) in [(1, 1, TWO_BITS), (2, 2, FOUR_BITS), (3, 3, EIGHT_BITS)] {
        page.extend([id, 0]);
        page.extend(words(&[x, 100 * u16::from(id)]));
        let mut region = vec![id, 0x08];
        region.extend(words(&[60, 6]));
        // Filled with the second color.
        region.extend([code << 5 | code << 2, id, 2, 2 << 4 | 2 << 2]);
        region.extend(words(&[id.into(), 3, 1]));
        others.extend(dvb_segment(0x11, 1, &region));
        // White in low precision, and yellow in full precision, half transparent.
        let mut colors = vec![id, 0];
        colors.extend([2, 0x80 >> (code - 1), 0xea, 0x20]);
        colors.extend([1, 0x80 >> (code - 1) | 1, 210, 146, 16, 128]);
        others.extend(dvb_segment(0x12, 1, &colors));
        let mut row = vec![0x0f + code];
        row.extend(bits(text));
        row.push(0xf0);
        let mut object = words(&[id.into()]);
        // Two rows of the first field. In the first object the second is the same.
        object.push(0);
        let field = row.repeat(2);
        let second = if id == 1 { &[][..] } else { &field };
        object.extend(words(&[field.len() as u16, second.len() as u16]));
        object.extend(&field);
        object.extend(second);
        others.extend(dvb_segment(0x13, 1, &object));
    }
    let mut set = dvb_segment(0x10, 1, &page);
    set.extend(others);
    set.extend(dvb_segment(0x80, 1, &[]));
    set
}

/// Two rows of 8 pixels: 3 × 1 and 5 × 0, and then 8 × 2.
pub fn xsub(has_alpha: bool) -> Vec<u8> {
    let mut packet = b"[00:00:01.500-00:01:02.250]".to_vec();
    for value in [8u16, 2, 16, 400, 23, 401, 3] {
        packet.extend(value.to_le_bytes());
    }
    packet.extend([0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255]);
    if has_alpha {
        packet.extend([0, 255, 51, 255]);
    }
    packet.extend([0xd0, 0x00, 0x00, 0x22]);
    packet
}

/// A picture of 6 × 4 pixels, in two packets. The rows are 1 1 0 0 0 0,
/// 3 3 3 3 3 3, 0 2 0 0 0 1 and 1 1 1 1 1 1.
pub fn svcd() -> [Vec<u8>; 2] {
    let mut picture = vec![0x08, 0];
    picture.extend(90_000u32.to_be_bytes());
    picture.extend(words(&[16, 400, 6, 4]));
    picture.extend([16, 128, 128, 0, 81, 240, 90, 255]);
    picture.extend([235, 128, 128, 255, 235, 128, 128, 128]);
    picture.push(0);
    let first = [0b0101_0011, 0b0000_1000, 0b1001_0000];
    picture.extend(words(&[4]));
    picture.extend(first);
    picture.extend([0, 0xff, 0xf0, 0x55, 0x50, 0, 0]);
    let mut data = words(&[picture.len() as u16 + 2]);
    data.extend(picture);
    let (a, b) = data.split_at(20);
    let packet = |number, data: &[u8]| [&[0x70, 0, number, 0, 7], data].concat();
    [packet(0, a), packet(0x81, b)]
}

/// The same picture, also in two packets.
pub fn cvd() -> [Vec<u8>; 2] {
    let even = [0b1001_0000, 0b0000_0000, 0b0100_0110, 0b1100_0101];
    let odd = [0x03, 0x01];
    let mut data = [&even[..], &odd].concat();
    let commands = data.len() as u16 + 4;
    let place = |x: u16, y: u16| [(x >> 6) as u8, ((x & 63) << 2 | y >> 8) as u8, y as u8];
    let [a, b, c] = place(16, 400);
    data.extend([0x17, a, b, c]);
    let [a, b, c] = place(21, 403);
    data.extend([0x1f, a, b, c]);
    data.extend([0x04, 1, 0x5f, 0x90, 0x0c, 0, 0, 0]);
    data.extend([0x24, 16, 128, 128, 0x25, 81, 240, 90]);
    data.extend([0x26, 235, 128, 128, 0x27, 235, 128, 128]);
    data.extend([0x37, 0, 0x8f, 0xf0, 0x47, 0, 0, 4, 0x4f, 0, 0, 8]);
    let mut picture = words(&[data.len() as u16 + 4, commands]);
    picture.extend(data);
    let (a, b) = picture.split_at(20);
    [[&[0], a].concat(), [&[0], b].concat()]
}
