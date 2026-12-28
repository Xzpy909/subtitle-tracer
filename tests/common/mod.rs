//! Makes small subtitles that consist of pictures.

#![allow(dead_code)]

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
