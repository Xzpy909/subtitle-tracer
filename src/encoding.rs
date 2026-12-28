//! Turning the bytes of a file into text.

mod latin;
mod tables;

pub(crate) use latin::{accented, iso_6937};

/// A character set of the time before Unicode. Files do not say which one they
/// use, so the app has to choose, for example by the language.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Encoding {
    /// Thai.
    Windows874,
    /// Central European.
    Windows1250,
    /// Cyrillic.
    Windows1251,
    /// Western European.
    Windows1252,
    /// Greek.
    Windows1253,
    /// Turkish.
    Windows1254,
    /// Hebrew.
    Windows1255,
    /// Arabic.
    Windows1256,
    /// Baltic.
    Windows1257,
    /// Vietnamese.
    Windows1258,
    /// Central European, ISO 8859-2.
    Iso8859_2,
    /// Cyrillic, ISO 8859-5.
    Iso8859_5,
    /// Arabic, ISO 8859-6.
    Iso8859_6,
    /// Greek, ISO 8859-7.
    Iso8859_7,
    /// Hebrew, ISO 8859-8.
    Iso8859_8,
    /// Russian, KOI8-R.
    Koi8R,
}

impl Encoding {
    /// Finds a character set by its official name in lower case.
    pub(crate) fn from_name(name: &str) -> Option<Encoding> {
        Some(match name {
            "windows-874" | "iso-8859-11" | "tis-620" => Encoding::Windows874,
            "windows-1250" => Encoding::Windows1250,
            "windows-1251" => Encoding::Windows1251,
            "windows-1252" | "iso-8859-1" | "us-ascii" => Encoding::Windows1252,
            "windows-1253" => Encoding::Windows1253,
            "windows-1254" | "iso-8859-9" => Encoding::Windows1254,
            "windows-1255" => Encoding::Windows1255,
            "windows-1256" => Encoding::Windows1256,
            "windows-1257" => Encoding::Windows1257,
            "windows-1258" => Encoding::Windows1258,
            "iso-8859-2" => Encoding::Iso8859_2,
            "iso-8859-5" => Encoding::Iso8859_5,
            "iso-8859-6" => Encoding::Iso8859_6,
            "iso-8859-7" => Encoding::Iso8859_7,
            "iso-8859-8" => Encoding::Iso8859_8,
            "koi8-r" => Encoding::Koi8R,
            _ => return None,
        })
    }

    pub(crate) fn decode(self, data: &[u8]) -> String {
        let upper: Vec<char> = tables::upper_half(self).chars().collect();
        let decode = |&byte: &u8| match byte.checked_sub(0x80) {
            None => char::from(byte),
            Some(index) => upper[usize::from(index)],
        };
        data.iter().map(decode).collect()
    }
}

/// Decodes a file. The second value is false if its character set is unknown.
///
/// UTF-8 and UTF-16 are recognized. `fallback` is for everything else, and
/// without it the file is taken for a Western European one.
pub(crate) fn decode(data: &[u8], fallback: Option<Encoding>) -> (String, bool) {
    match data {
        [0xff, 0xfe, rest @ ..] => return utf16(rest, u16::from_le_bytes),
        [0xfe, 0xff, rest @ ..] => return utf16(rest, u16::from_be_bytes),
        // The first characters are practically always ASCII.
        [1..=255, 0, 1..=255, 0, ..] => return utf16(data, u16::from_le_bytes),
        [0, 1..=255, 0, 1..=255, ..] => return utf16(data, u16::from_be_bytes),
        _ => {}
    }
    let data = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
    if let Ok(text) = std::str::from_utf8(data) {
        return (text.to_owned(), true);
    }
    // A few broken bytes do not make a file in UTF-8 something else.
    let text = String::from_utf8_lossy(data);
    let broken = text.matches(char::REPLACEMENT_CHARACTER).count();
    let good = text.chars().filter(|c| !c.is_ascii()).count() - broken;
    if good > broken * 10 {
        return (text.into_owned(), false);
    }
    let encoding = fallback.unwrap_or(Encoding::Windows1252);
    (encoding.decode(data), fallback.is_some())
}

pub(crate) fn utf16(data: &[u8], read: fn([u8; 2]) -> u16) -> (String, bool) {
    let units = data
        .as_chunks::<2>()
        .0
        .iter()
        .map(|unit| read([unit[0], unit[1]]));
    let mut is_valid = data.len().is_multiple_of(2);
    let text = char::decode_utf16(units)
        .map(|character| {
            is_valid &= character.is_ok();
            character.unwrap_or(char::REPLACEMENT_CHARACTER)
        })
        .collect();
    (text, is_valid)
}

/// Decodes text inside a video, which is UTF-8, or UTF-16 with a mark.
pub(crate) fn decode_packet(data: &[u8]) -> String {
    match data {
        [0xff, 0xfe, rest @ ..] => utf16(rest, u16::from_le_bytes).0,
        [0xfe, 0xff, rest @ ..] => utf16(rest, u16::from_be_bytes).0,
        _ => String::from_utf8_lossy(data).into_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_are_complete() {
        for encoding in [
            Encoding::Windows874,
            Encoding::Windows1250,
            Encoding::Windows1251,
            Encoding::Windows1252,
            Encoding::Windows1253,
            Encoding::Windows1254,
            Encoding::Windows1255,
            Encoding::Windows1256,
            Encoding::Windows1257,
            Encoding::Windows1258,
            Encoding::Iso8859_2,
            Encoding::Iso8859_5,
            Encoding::Iso8859_6,
            Encoding::Iso8859_7,
            Encoding::Iso8859_8,
            Encoding::Koi8R,
        ] {
            let count = tables::upper_half(encoding).chars().count();
            assert_eq!(count, 128, "{encoding:?}");
        }
    }

    #[test]
    fn recognizes_unicode() {
        let text = ("Hő".to_owned(), true);
        assert_eq!(decode("Hő".as_bytes(), None), text);
        assert_eq!(decode("\u{feff}Hő".as_bytes(), None), text);
        assert_eq!(decode(b"\xff\xfeH\0\x51\x01", None), text);
        assert_eq!(decode(b"\xfe\xff\0H\x01\x51", None), text);
        assert_eq!(decode(b"H\0i\0", None), ("Hi".to_owned(), true));
    }

    #[test]
    fn uses_the_fallback() {
        let central = Some(Encoding::Windows1250);
        assert_eq!(decode(b"H\xf5", central), ("Hő".to_owned(), true));
        assert_eq!(decode(b"H\xf5", None), ("Hõ".to_owned(), false));
        let broken = "őőőőőőőőőőőő".as_bytes();
        assert!(
            decode(&[broken, b"\xff"].concat(), central)
                .0
                .starts_with('ő')
        );
    }
}
