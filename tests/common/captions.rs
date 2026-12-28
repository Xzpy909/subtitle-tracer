//! Builds American captions.

/// Codes of the first channel of CEA-608.
pub const POP_ON: [u8; 2] = [0x14, 0x20];
pub const PAINT_ON: [u8; 2] = [0x14, 0x29];
pub const ERASE: [u8; 2] = [0x14, 0x2c];
pub const NEW_LINE: [u8; 2] = [0x14, 0x2d];
pub const ERASE_HIDDEN: [u8; 2] = [0x14, 0x2e];
pub const SHOW: [u8; 2] = [0x14, 0x2f];

/// Adds the bit that makes the number of bits odd.
pub fn odd(pair: [u8; 2]) -> [u8; 2] {
    pair.map(|byte| byte | u8::from(byte.count_ones() % 2 == 0) << 7)
}

/// Letters, two at a time.
pub fn letters(text: &str) -> Vec<[u8; 2]> {
    let pairs = text.as_bytes().chunks(2);
    pairs
        .map(|pair| [pair[0], *pair.get(1).unwrap_or(&0)])
        .collect()
}

/// Goes to a row and a multiple of four columns, both from 0.
pub fn address(row: u8, column: u8) -> [u8; 2] {
    let (first, low) = [
        (1, 0),
        (1, 1),
        (2, 0),
        (2, 1),
        (5, 0),
        (5, 1),
        (6, 0),
        (6, 1),
        (7, 0),
        (7, 1),
        (0, 0),
        (3, 0),
        (3, 1),
        (4, 0),
        (4, 1),
    ][usize::from(row)];
    [0x10 | first, 0x50 | low << 5 | (column / 4 * 2)]
}

/// Text that is prepared in some rows, and then shown.
pub fn pop_on(rows: &[(u8, u8, &str)]) -> Vec<[u8; 2]> {
    let mut pairs = vec![ERASE_HIDDEN, POP_ON];
    for (row, column, text) in rows {
        pairs.push(address(*row, *column));
        pairs.extend(letters(text));
    }
    pairs.push(SHOW);
    pairs
}

/// Pairs of the first field in groups of three bytes.
pub fn groups(pairs: &[[u8; 2]]) -> Vec<u8> {
    let group = |&pair| {
        let [a, b] = odd(pair);
        [0xfc, a, b]
    };
    pairs.iter().flat_map(group).collect()
}

/// A packet of CEA-708 with data for one service, in groups of three bytes.
pub fn service(number: u8, service: u8, data: &[u8]) -> Vec<u8> {
    let mut packet = vec![0];
    for block in data.chunks(31) {
        packet.push(service << 5 | block.len() as u8);
        packet.extend(block);
    }
    // An empty block is the end.
    packet.resize(packet.len().next_multiple_of(2), 0);
    packet[0] = number << 6 | (packet.len() / 2) as u8;
    let pairs = packet.chunks(2).enumerate();
    pairs
        .flat_map(|(i, pair)| [if i == 0 { 0xff } else { 0xfe }, pair[0], pair[1]])
        .collect()
}

/// Defines a window of CEA-708 that can be seen.
pub fn window(
    number: u8,
    [x, y]: [u8; 2],
    anchor: u8,
    rows: u8,
    columns: u8,
    style: u8,
) -> Vec<u8> {
    let sizes = [anchor << 4 | (rows - 1), columns - 1, style << 3 | 1];
    [&[0x98 | number, 0x20, y, x], &sizes[..]].concat()
}

/// A "caption distribution packet" at 29.97 pictures per second.
pub fn distribution_packet(groups: &[u8]) -> Vec<u8> {
    let mut packet = vec![0x96, 0x69, 0, 0x4f, 0x43, 0, 1];
    packet.extend([0x72, 0xe0 | (groups.len() / 3) as u8]);
    packet.extend(groups);
    packet.extend([0x74, 0, 1]);
    packet[2] = packet.len() as u8 + 1;
    let sum = packet.iter().fold(0u8, |sum, &byte| sum.wrapping_add(byte));
    packet.push(0u8.wrapping_sub(sum));
    packet
}

/// A line of an SCC file. Codes are sent twice.
pub fn scc_line(time: &str, pairs: &[[u8; 2]]) -> String {
    let mut line = format!("{time}\t");
    for &pair in pairs {
        let [a, b] = odd(pair);
        let count = if pair[0] < 0x20 { 2 } else { 1 };
        line.push_str(&format!("{a:02x}{b:02x} ").repeat(count));
    }
    line.trim_end().to_owned() + "\n\n"
}

/// An SCC file with text that is prepared, text that moves up, and text that is
/// written while it is shown.
pub fn scc() -> String {
    let roll_up = |text: &str| {
        let mut pairs = vec![[0x14, 0x25], NEW_LINE, address(14, 0)];
        pairs.extend(letters(text));
        pairs
    };
    let paint_on = [&[PAINT_ON, address(1, 8)][..], &letters("slowly")].concat();
    [
        "Scenarist_SCC V1.0\n\n".to_owned(),
        scc_line(
            "00:00:01:00",
            &pop_on(&[(13, 4, "Moonforge"), (14, 4, "is open")]),
        ),
        scc_line("00:00:03:00", &[ERASE]),
        scc_line("00:00:04:00", &roll_up("One")),
        scc_line("00:00:06:00", &roll_up("two")),
        scc_line("00:00:08:00", &roll_up("three")),
        scc_line("00:00:10:00", &[ERASE]),
        scc_line("00:00:11:00", &paint_on),
        scc_line("00:00:13:00", &[ERASE]),
    ]
    .concat()
}

/// An MCC file with both kinds of captions.
pub fn mcc() -> String {
    let mut text = "File Format=MacCaption_MCC V1.0\n\n// Moonforge\nUUID=0\n\
                    Time Code Rate=30DF\n\n"
        .to_owned();
    let mut line = |time: &str, groups: &[u8]| {
        let packet = distribution_packet(groups);
        text.push_str(&format!("{time}\tT{:02X}S", packet.len()));
        for byte in &packet[2..] {
            text.push_str(&format!("{byte:02X}"));
        }
        text.push_str("00\n");
    };
    let old = groups(&pop_on(&[(14, 0, "Old")]));
    let new = [window(0, [0, 74], 6, 1, 32, 1), b"New".to_vec()].concat();
    line("00:00:01:00", &[&old[..], &service(0, 1, &new)].concat());
    line(
        "00:01:00:02",
        &[groups(&[ERASE]), service(1, 1, &[0x8f])].concat(),
    );
    text
}

/// A message with captions in an H.264 or HEVC video.
pub fn message(groups: &[u8]) -> Vec<u8> {
    let count = 0x40 | (groups.len() / 3) as u8;
    let mut data = vec![0xb5, 0, 0x31, b'G', b'A', b'9', b'4', 3, count, 0xff];
    data.extend(groups);
    data.push(0xff);
    let mut unit = vec![4, data.len() as u8];
    let mut zeros = 0;
    for byte in data {
        if zeros == 2 && byte <= 3 {
            unit.push(3);
            zeros = 0;
        }
        zeros = if byte == 0 { zeros + 1 } else { 0 };
        unit.push(byte);
    }
    unit.push(0x80);
    unit
}
