//! Builds EBU STL files, Teletext and Japanese captions.

/// The first 1024 bytes of an STL file. `kind` is `0` for a file that is not for
/// Teletext, `letters` the number of the character set, and `start` the time at
/// which the program begins.
pub fn stl_header(kind: u8, letters: &str, start: &str) -> Vec<u8> {
    let mut header = vec![b' '; 1024];
    let mut put = |at: usize, text: &str| {
        header[at..at + text.len()].copy_from_slice(text.as_bytes());
    };
    put(0, "850STL25.01");
    put(12, letters);
    put(14, "09");
    put(253, "23");
    put(256, start);
    header[11] = kind;
    header
}

/// A subtitle of an STL file.
#[derive(Clone, Copy)]
pub struct Block<'a> {
    pub number: u16,
    /// 0, or 1 to 3 for the first, the middle ones and the last one of a set.
    pub set: u8,
    /// In pictures, of which a second has 25.
    pub start: u32,
    pub end: u32,
    pub row: u8,
    /// 1 to 3 for left, center and right.
    pub align: u8,
    pub text: &'a [u8],
}

impl Block<'_> {
    pub fn bytes(&self) -> Vec<u8> {
        let time = |at: u32| [at / 90_000, at / 1500 % 60, at / 25 % 60, at % 25].map(|n| n as u8);
        let count = self.text.chunks(112).count();
        let mut all = Vec::new();
        for (i, text) in self.text.chunks(112).enumerate() {
            let part = if i + 1 == count { 255 } else { i as u8 };
            all.push(0);
            all.extend(self.number.to_le_bytes());
            all.extend([part, self.set]);
            all.extend(time(self.start));
            all.extend(time(self.end));
            all.extend([self.row, self.align, 0]);
            all.extend(text);
            all.resize(all.len().next_multiple_of(128), 0x8f);
        }
        all
    }
}

pub fn stl() -> Vec<u8> {
    let text = [
        b"\x0d\x03\x0b\x0bMoonforge\x01is\x0a\x0a\x8a\x8a\x0d\x0b\x0bH\xcdo &\x1d\x04b",
        &[b'x'; 80][..],
    ];
    let block = Block {
        number: 0,
        set: 0,
        start: 25,
        end: 75,
        row: 20,
        align: 2,
        text: &text.concat(),
    };
    let blocks = [
        block.bytes(),
        Block { set: 1, ..block }.bytes(),
        Block {
            set: 3,
            row: 2,
            ..block
        }
        .bytes(),
    ];
    [stl_header(b'1', "00", "00000000"), blocks.concat()].concat()
}

/// Sends 4 bits as 8, so that a wrong one can be corrected.
fn four_bits(value: u8) -> u8 {
    [
        0x15, 0x02, 0x49, 0x5e, 0x64, 0x73, 0x38, 0x2f, 0xd0, 0xc7, 0x8c, 0x9b, 0xa1, 0xb6, 0xfd,
        0xea,
    ][usize::from(value & 15)]
}

/// The same for 18 bits.
fn eighteen_bits(value: u32) -> [u8; 3] {
    let mut bits = (value & 1) << 2 | (value & 0xe) << 3 | (value & 0x7f0) << 4;
    bits |= (value & 0x3f800) << 5;
    for i in 0..5 {
        let covered = (1..24).filter(|place| place >> i & 1 == 1);
        let count: u32 = covered.map(|place| bits >> (place - 1) & 1).sum();
        bits |= ((count + 1) % 2) << ((1 << i) - 1);
    }
    bits |= ((bits.count_ones() + 1) % 2) << 23;
    let [a, b, c, _] = bits.to_le_bytes();
    [a, b, c]
}

/// A packet of Teletext. `page` is from 100 to 899, and only its first digit
/// counts here.
pub fn line(page: u16, row: u8, data: &[u8]) -> Vec<u8> {
    let magazine = (page / 100 % 8) as u8;
    let address = [magazine | (row & 1) << 3, row >> 1].map(four_bits);
    let mut line = [&address[..], data].concat();
    line.resize(42, 0x20);
    line
}

/// The first row. Number 0 ends the page before.
pub fn title(page: u16, erase: bool, language: u8) -> Vec<u8> {
    let (tens, ones) = (page / 10 % 10, page % 10);
    let number = if page.is_multiple_of(100) {
        [15, 15]
    } else {
        [ones as u8, tens as u8]
    };
    let flags = [0, u8::from(erase) << 3, 0, 8, 0];
    let mut data = number.to_vec();
    data.extend(flags);
    data.push((language << 5).reverse_bits() << 1);
    if page.is_multiple_of(100) {
        data[5] = 0;
    }
    line(
        page,
        0,
        &data.into_iter().map(four_bits).collect::<Vec<_>>(),
    )
}

/// A row of text, where codes are bytes below a space.
pub fn row(page: u16, row: u8, column: usize, text: &[u8]) -> Vec<u8> {
    let mut data = vec![b' '; column];
    data.extend(text);
    data.resize(40, b' ');
    let is_even = |byte: u8| byte.count_ones().is_multiple_of(2);
    let data = data
        .into_iter()
        .map(|byte| byte | u8::from(is_even(byte)) << 7);
    line(page, row, &data.collect::<Vec<_>>())
}

/// Additions to a page: an address, what it is, and 7 bits.
pub fn additions(page: u16, additions: &[(u32, u32, u32)]) -> Vec<u8> {
    let mut data = vec![four_bits(0)];
    for i in 0..13 {
        let (address, mode, value) = additions.get(i).copied().unwrap_or((63, 31, 127));
        data.extend(eighteen_bits(address | mode << 6 | value << 11));
    }
    line(page, 26, &data)
}

/// Chooses the letters of a page (28) or of all pages with the same first digit
/// (29).
pub fn choose_letters(page: u16, row: u8, number: u32) -> Vec<u8> {
    let data = [&[four_bits(0)][..], &eighteen_bits(number << 7).repeat(13)];
    line(page, row, &data.concat())
}

/// The packet of digital television for some lines.
pub fn teletext(lines: &[Vec<u8>]) -> Vec<u8> {
    let mut packet = vec![0x10];
    for line in lines {
        packet.extend([3, 44, 0xc0, 0xe4]);
        packet.extend(line.iter().map(|byte| byte.reverse_bits()));
    }
    // The length is always the same in relation to the packets of a stream.
    while packet.len() % 184 != 139 {
        packet.extend([255, 44]);
        packet.extend([255; 44]);
    }
    packet
}

fn arib_packet(kind: u8, id: u8, data: &[u8]) -> Vec<u8> {
    let size = (data.len() as u16).to_be_bytes();
    let head = [kind, 0xff, 0xf0, id << 2, 0, 0];
    [&head[..], &size, data, &[0, 0]].concat()
}

/// Tells the language of the captions. `group` changes with each program.
pub fn arib_language(group: u8, name: &[u8; 3]) -> Vec<u8> {
    let data = [&[0x3f, 1, 0][..], name, &[0x80, 0, 0, 0]].concat();
    arib_packet(0x80, group << 5, &data)
}

/// Text for the first language. `kind` is 0x80 for captions and 0x81 for an
/// announcement.
pub fn arib(kind: u8, text: &[u8]) -> Vec<u8> {
    let unit = [
        &[0x1f, 0x20, 0][..],
        &(text.len() as u16).to_be_bytes(),
        text,
    ]
    .concat();
    let size = &(unit.len() as u32).to_be_bytes()[1..];
    arib_packet(kind, 1, &[&[0x3f][..], size, &unit].concat())
}

/// The usual start: an empty screen of 960 × 540, and where text goes.
pub const ARIB_START: &[u8] = b"\x0c\x9b7 S\x9b620;480 V\x9b170;30 _\x9b36;36 W\x9b4 X\x9b24 Y";
