//! The character sets of Teletext (ETSI EN 300 706, chapter 15).

/// The letters that have the place of an ASCII letter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Letters {
    /// Latin with the 13 letters of a language.
    Latin(&'static str),
    Serbian,
    Russian,
    Ukrainian,
    Greek,
    Hebrew,
    /// One that cannot be read, such as Arabic.
    Unknown,
}

/// The places where languages have their own letters.
const NATIONAL: &str = "#$@[\\]^_`{|}~";

const CZECH: Letters = Letters::Latin("#ůčťžýířéáěúš");
const ENGLISH: Letters = Letters::Latin("£$@←½→↑#—¼‖¾÷");
const ESTONIAN: Letters = Letters::Latin("#õŠÄÖŽÜÕšäöžü");
const FRENCH: Letters = Letters::Latin("éïàëêùî#èâôûç");
const GERMAN: Letters = Letters::Latin("#$§ÄÖÜ^_°äöüß");
const ITALIAN: Letters = Letters::Latin("£$é°ç→↑#ùàòèì");
const LITHUANIAN: Letters = Letters::Latin("#$ŠėęŽčūšąųžį");
const POLISH: Letters = Letters::Latin("#ńąŻŚŁćóężśłź");
const SPANISH: Letters = Letters::Latin("ç$¡áéíóú¿üñèà");
const ROMANIAN: Letters = Letters::Latin("#¤ŢÂŞĂÍıţâşăî");
const CROATIAN: Letters = Letters::Latin("#ËČĆŽĐŠëčćžđš");
const SWEDISH: Letters = Letters::Latin("#¤ÉÄÖÅÜ_éäöåü");
const TURKISH: Letters = Letters::Latin("₺ğİŞÖÇÜĞışöçü");
/// Without letters of a language.
pub(super) const PLAIN: Letters = Letters::Latin("#¤@[\\]^_`{¦}~");

/// From 0x40, except for the last one, 0x7F.
const SERBIAN: &str = "ЧАБЦДЕФГХИЈКЛМНОПЌРСТУВЃЉЊЗЋЖЂШЏчабцдефгхијклмнопќрстувѓљњзћжђш";
const RUSSIAN: &str = "ЮАБЦДЕФГХИЙКЛМНОПЯРСТУЖВЬЪЗШЭЩЧЫюабцдефгхийклмнопярстужвьъзшэщч";
const UKRAINIAN: &str = "ЮАБЦДЕФГХИЙКЛМНОПЯРСТУЖВЬІЗШЄЩЧЇюабцдефгхийклмнопярстужвьізшєщч";
const GREEK: &str = "ΐΑΒΓΔΕΖΗΘΙΚΛΜΝΞΟΠΡʹΣΤΥΦΧΨΩΪΫάέήίΰαβγδεζηθικλμνξοπρςστυφχψωϊϋόύώ";

/// From 0x20.
const MORE_LATIN: &str = "\u{a0}¡¢£$¥#§¤‘“«←↑→↓°±²³×µ¶·÷’”»¼½¾¿ ˋˊˆ˜ˉ˘˙¨.˚ˏˍ˝˛ˇ—¹®©™♪€‰ɑ   ⅛⅜⅝⅞\
                          ΩÆĐªĦ ĲĿŁØŒºÞŦŊŉĸæđðħıĳŀłøœßþŧŋ■";
const MORE_GREEK: &str = "\u{a0}ab£ehi§:‘“k←↑→↓°±²³xmnp÷’”t¼½¾x ˋˊˆ˜ˉ˘˙¨.˚ˏˍ˝˛ˇ?¹®©™♪€‰ɑΊΎΏ⅛⅜⅝⅞\
                          CDFGJLQRSUVWYZΆΉcdfgjlqrsuvwyzΈ■";
/// The same as with Latin, but from 0x59 on.
const MORE_CYRILLIC: &str = "Łłß⅛⅜⅝⅞DEFGIJKLNQRSUVWZdefgijklnqrsuvwz";

impl Letters {
    /// Finds the letters by their number. Its lower 3 bits are the language,
    /// and those above are the region.
    pub fn new(number: u8) -> Option<Letters> {
        Some(match (number >> 3, number & 7) {
            (0 | 2, 0) | (8, 0) => ENGLISH,
            (0..=2, 1) | (4, 1) => GERMAN,
            (0..=2, 2) => SWEDISH,
            (0..=2, 3) => ITALIAN,
            (0..=2, 4) | (8, 4) => FRENCH,
            (0 | 2, 5) => SPANISH,
            (0 | 1, 6) | (4, 6) => CZECH,
            (1, 0) => POLISH,
            (2 | 6, 6) => TURKISH,
            (3, 5) => CROATIAN,
            (3, 7) => ROMANIAN,
            (4, 0) => Letters::Serbian,
            (4, 2) => ESTONIAN,
            (4, 3) => LITHUANIAN,
            (4, 4) => Letters::Russian,
            (4, 5) => Letters::Ukrainian,
            (6, 7) => Letters::Greek,
            (8 | 10, 7) => Letters::Unknown,
            (10, 5) => Letters::Hebrew,
            (0..=3, _) => PLAIN,
            _ => return None,
        })
    }

    /// The region that a language belongs to, given as in ISO 639-2.
    pub fn region(language: &[u8]) -> u8 {
        match language {
            b"pol" => 1,
            b"tur" => 2,
            b"hrv" | b"scr" | b"slv" | b"ron" | b"rum" => 3,
            b"srp" | b"scc" | b"rus" | b"bul" | b"mkd" | b"mac" | b"ukr" | b"est" | b"lav"
            | b"lit" => 4,
            b"ell" | b"gre" => 6,
            b"ara" => 8,
            b"heb" => 10,
            _ => 0,
        }
    }

    /// A letter from 0x20 to 0x7F.
    pub fn letter(self, byte: u8) -> char {
        let ascii = char::from(byte);
        let from = |table: &str, start: u8| {
            let at = usize::from(byte.checked_sub(start)?);
            table.chars().nth(at)
        };
        let letter = match (self, byte) {
            (Letters::Unknown, b' ') => Some(' '),
            (Letters::Unknown, _) => Some(char::REPLACEMENT_CHARACTER),
            (_, 0x7f) => Some('■'),
            (Letters::Latin(own), _) => {
                let at = NATIONAL.find(ascii);
                at.and_then(|at| own.chars().nth(at))
            }
            (Letters::Russian, b'&') => Some('ы'),
            (Letters::Ukrainian, b'&') => Some('ї'),
            (Letters::Greek, b'<') => Some('«'),
            (Letters::Greek, b'>') => Some('»'),
            (Letters::Serbian, _) => from(SERBIAN, 0x40),
            (Letters::Russian, _) => from(RUSSIAN, 0x40),
            (Letters::Ukrainian, _) => from(UKRAINIAN, 0x40),
            (Letters::Greek, _) => from(GREEK, 0x40),
            (Letters::Hebrew, 0x60..=0x7a) => char::from_u32(0x5d0 + u32::from(byte - 0x60)),
            (Letters::Hebrew, 0x5b..) => from("←½→↑#", 0x5b).or(from("₪‖¾÷", 0x7b)),
            (Letters::Hebrew, _) => None,
        };
        letter.unwrap_or(ascii)
    }

    /// A letter of the second set, which has special characters.
    pub fn special(self, byte: u8) -> char {
        let at = |start: u8| usize::from(byte - start);
        let letter = match self {
            Letters::Serbian | Letters::Russian | Letters::Ukrainian if byte >= 0x59 => {
                MORE_CYRILLIC.chars().nth(at(0x59))
            }
            Letters::Greek => MORE_GREEK.chars().nth(at(0x20)),
            Letters::Hebrew | Letters::Unknown => None,
            _ => MORE_LATIN.chars().nth(at(0x20)),
        };
        letter.unwrap_or(char::REPLACEMENT_CHARACTER)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_are_complete() {
        for number in 0..88 {
            if let Some(Letters::Latin(own)) = Letters::new(number) {
                assert_eq!(own.chars().count(), 13, "{own}");
            }
        }
        for table in [SERBIAN, RUSSIAN, UKRAINIAN, GREEK] {
            assert_eq!(table.chars().count(), 63);
        }
        for table in [MORE_LATIN, MORE_GREEK] {
            assert_eq!(table.chars().count(), 96);
        }
        assert_eq!(MORE_CYRILLIC.chars().count(), 0x80 - 0x59);
    }

    #[test]
    fn letters() {
        let read = |letters: Letters, text: &str| -> String {
            text.bytes().map(|byte| letters.letter(byte)).collect()
        };
        assert_eq!(read(GERMAN, "gr}~e"), "grüße");
        assert_eq!(read(Letters::Russian, "D& 1"), "Ды 1");
        assert_eq!(read(Letters::Hebrew, "`z[{"), "\u{5d0}\u{5ea}←₪");
        assert_eq!(ENGLISH.special(0x55), '♪');
        assert_eq!(Letters::Russian.special(0x59), 'Ł');
        assert_eq!(Letters::Greek.special(0x7e), 'Έ');
    }
}
