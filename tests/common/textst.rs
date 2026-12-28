//! Builds the text subtitles of Blu-ray discs.

/// A segment with its type and length.
pub fn segment(kind: u8, contents: &[u8]) -> Vec<u8> {
    let length = (contents.len() as u16).to_be_bytes();
    [&[kind], &length[..], contents].concat()
}

/// White, half of a black, and yellow, as number, Y, Cr, Cb and opacity.
const COLORS: [[u8; 5]; 3] = [
    [1, 235, 128, 128, 255],
    [2, 16, 128, 128, 128],
    [3, 219, 138, 16, 255],
];

/// The styles 0 and 1. The first one is at the bottom, with a box of 1600 × 200
/// pixels, and the other one at the top left with yellow bold letters on black.
pub fn styles() -> Vec<u8> {
    let area = |area: [u16; 4]| area.map(u16::to_be_bytes).concat();
    let bottom = [
        &[0][..],
        &area([160, 800, 1600, 240]),
        &[0, 0],
        &area([0, 20, 1600, 200]),
        &[1, 2, 3, 60, 0, 0, 54, 1, 2, 2],
    ];
    let top = [
        &[1][..],
        &area([96, 54, 960, 200]),
        &[2, 0],
        &area([0, 0, 960, 200]),
        &[1, 1, 1, 60, 0, 1, 108, 3, 2, 2],
    ];
    let colors = COLORS.concat();
    let styles = [bottom.concat(), top.concat()].concat();
    // There is a style that the viewer can choose.
    let head = [0, 0, 2, 1];
    [&head[..], &styles, &[0; 15], &[0, 15], &colors].concat()
}

/// A piece of a text.
pub fn piece(kind: u8, contents: &[u8]) -> Vec<u8> {
    [&[0x1b, kind, contents.len() as u8], contents].concat()
}

/// Pieces of text with the number of their style. Times are in seconds. `colors`
/// are only for this text.
pub fn dialog(times: [u32; 2], colors: &[u8], regions: &[(u8, u8, Vec<u8>)]) -> Vec<u8> {
    let mut data = Vec::new();
    for time in times {
        data.push(0);
        data.extend((time * 90_000).to_be_bytes());
    }
    if colors.is_empty() {
        data.push(0);
    } else {
        data.push(0x80);
        data.extend((colors.len() as u16).to_be_bytes());
        data.extend(colors);
    }
    data.push(regions.len() as u8);
    for (flags, style, text) in regions {
        data.extend([*flags, *style]);
        data.extend((text.len() as u16).to_be_bytes());
        data.extend(text);
    }
    data
}

/// Three texts.
pub fn dialogs() -> [Vec<u8>; 3] {
    let two_lines = [
        piece(1, b"Moonforge "),
        piece(3, &[2, 2, 2]),
        piece(5, &[3]),
        piece(1, b"is"),
        piece(0x0a, b""),
        piece(0x0b, b""),
        piece(1, "öffen".as_bytes()),
        piece(4, &[27]),
        piece(2, &[1]),
        piece(1, b"!"),
    ];
    let two_places = [
        (0, 0, piece(1, b"Whiplash")),
        (0x40, 1, piece(1, b"Calypso")),
    ];
    let red = [1, 63, 240, 102, 255];
    [
        dialog([1, 3], &[], &[(0, 0, two_lines.concat())]),
        dialog([4, 5], &[], &two_places),
        dialog([5, 6], &red, &[(0x80, 0, piece(1, b"red"))]),
    ]
}

pub fn file(dialogs: &[Vec<u8>]) -> Vec<u8> {
    let mut file = b"TextST".to_vec();
    file.extend(segment(0x81, &styles()));
    file.extend((dialogs.len() as u16).to_be_bytes());
    for dialog in dialogs {
        file.extend(segment(0x82, dialog));
    }
    file
}
