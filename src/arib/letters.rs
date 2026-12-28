//! The character sets of ARIB STD-B24, volume 1, part 2, chapter 7.

use std::sync::OnceLock;

/// Stands for a letter that cannot be shown, as is usual in Japan.
pub(super) const MISSING: char = '〓';

/// JIS X 0208, and the symbols of television from row 85 on. Each line is a row
/// with 94 letters.
///
/// The first 84 rows are those of the character set EUC-JP. The kanji of rows 85
/// and 86 come from table 7-11 of ARIB STD-B24 (version 6.2-E1) and from the
/// Unihan database, and the symbols of rows 90 to 94 from the proposal to put them
/// into Unicode (ISO/IEC JTC1/SC2/WG2 N3469, L2/08-077R3). Some got another number
/// in Unicode 5.2 than proposed, which their names in `UnicodeData.txt` tell.
const KANJI: &str = include_str!("kanji.txt");

const HIRAGANA: &str = "ぁあぃいぅうぇえぉおかがきぎくぐけげこごさざしじすずせぜそぞただちぢっつづてでとどなにぬねのはばぱひびぴふぶぷへべぺほぼぽまみむめもゃやゅゆょよらりるれろゎわゐゑをん〓〓〓ゝゞー。「」、・";
const KATAKANA: &str = "ァアィイゥウェエォオカガキギクグケゲコゴサザシジスズセゼソゾタダチヂッツヅテデトドナニヌネノハバパヒビピフブプヘベペホボポマミムメモャヤュユョヨラリルレロヮワヰヱヲンヴヵヶヽヾー。「」、・";
/// Those of JIS X 0201, which are narrow elsewhere.
const NARROW_KATAKANA: &str = "。「」、・ヲァィゥェォャュョッーアイウエオカキクケコサシスセソタチツテトナニヌネノハヒフヘホマミムメモヤユヨラリルレロワン゛゜";
/// For Brazil. The gaps have no letter.
const LATIN: &str = "¡¢£¤¥¦§¨©ª«¬Ÿ®¯°±²³´µ¶·¸¹º»¼½¾¿ÀÁÂÃÄÅÆÇÈÉÊËÌÍÎÏÐÑÒÓÔÕÖ×ØÙÚÛÜÝÞßàáâãäåæçèéêëìíîïðñòóôõö÷øùúûüýþ";
const SPECIAL: &str = "♪〓〓〓〓〓〓〓〓〓〓〓〓〓〓¤¦¨´¸¼½¾〓〓〓〓〓〓〓〓…█‘’“”•™⅛⅜⅝⅞";

/// A set that letters can be from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Set {
    Kanji,
    Alphabet,
    Hiragana,
    Katakana,
    NarrowKatakana,
    Latin,
    Special,
    /// Letters that the program draws itself, and pictures made of blocks.
    Missing {
        is_wide: bool,
    },
    /// Codes that stand for longer ones.
    Macros,
}

impl Set {
    /// Finds a set by the last byte of its code.
    pub fn new(code: u8, is_wide: bool) -> Option<Set> {
        Some(match (is_wide, code) {
            (true, 0x39 | 0x3b | 0x42) => Set::Kanji,
            (true, 0x3a) => Set::Missing { is_wide },
            (false, 0x36 | 0x4a) => Set::Alphabet,
            (false, 0x30 | 0x37) => Set::Hiragana,
            (false, 0x31 | 0x38) => Set::Katakana,
            (false, 0x49) => Set::NarrowKatakana,
            (false, 0x4b) => Set::Latin,
            (false, 0x4c) => Set::Special,
            (false, 0x32..=0x35) => Set::Missing { is_wide },
            _ => return None,
        })
    }

    /// Finds one of the sets that the program defines.
    pub fn own(code: u8, is_wide: bool) -> Option<Set> {
        match (is_wide, code) {
            (true, 0x40) | (false, 0x41..=0x4f) => Some(Set::Missing { is_wide }),
            (false, 0x70) => Some(Set::Macros),
            _ => None,
        }
    }

    /// Whether letters have two bytes.
    pub fn is_wide(self) -> bool {
        matches!(self, Set::Kanji | Set::Missing { is_wide: true })
    }

    /// A letter, whose bytes are from 0x21 to 0x7E. Nothing for one that is put
    /// over the next one.
    pub fn letter(self, first: u8, second: u8) -> Option<char> {
        let at = usize::from(first.saturating_sub(0x21));
        let table = match self {
            Set::Alphabet => {
                let letter = char::from(first);
                return Some(if letter == '\\' { '¥' } else { letter });
            }
            Set::Kanji => {
                if matches!((first, second), (0x21, 0x2b..=0x32) | (0x22, 0x7e)) {
                    return None;
                }
                let at = at * 94 + usize::from(second.saturating_sub(0x21));
                return Some(kanji().get(at).copied().unwrap_or(MISSING));
            }
            Set::Hiragana => HIRAGANA,
            Set::Katakana => KATAKANA,
            Set::NarrowKatakana => NARROW_KATAKANA,
            Set::Latin => LATIN,
            Set::Special => SPECIAL,
            Set::Missing { .. } | Set::Macros => "",
        };
        Some(table.chars().nth(at).unwrap_or(MISSING))
    }
}

fn kanji() -> &'static [char] {
    static LETTERS: OnceLock<Vec<char>> = OnceLock::new();
    LETTERS.get_or_init(|| KANJI.lines().flat_map(str::chars).collect())
}

/// Gives the narrow form of a wide letter, if it has one.
pub(super) fn narrow(letter: char) -> char {
    match letter {
        '\u{3000}' => ' ',
        '￥' => '¥',
        '！'..='～' => char::from_u32(u32::from(letter) - 0xfee0).unwrap_or(letter),
        _ => letter,
    }
}

/// The opposite of [`narrow`].
pub(super) fn wide(letter: char) -> char {
    match letter {
        ' ' => '\u{3000}',
        '¥' => '￥',
        '!'..='~' => char::from_u32(u32::from(letter) + 0xfee0).unwrap_or(letter),
        _ => letter,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_are_complete() {
        assert_eq!(kanji().len(), 94 * 94);
        for table in [HIRAGANA, KATAKANA, LATIN] {
            assert_eq!(table.chars().count(), 94);
        }
        assert_eq!(NARROW_KATAKANA.chars().count(), 63);
    }

    #[test]
    fn letters() {
        assert_eq!(Set::Kanji.letter(0x37, 0x6e), Some('月'));
        assert_eq!(Set::Kanji.letter(0x7a, 0x7e), Some(MISSING));
        assert_eq!(Set::Kanji.letter(0x21, 0x2b), None);
        assert_eq!(Set::Hiragana.letter(0x79, 0), Some('ー'));
        assert_eq!(Set::NarrowKatakana.letter(0x5d, 0), Some('ン'));
        assert_eq!(Set::Special.letter(0x4b, 0), Some('⅞'));
        assert_eq!(narrow(wide('a')), 'a');
        assert_eq!(narrow('月'), '月');
    }
}
