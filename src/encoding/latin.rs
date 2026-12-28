//! Latin letters with accents, in the way of ISO 6937: the accent comes before
//! the letter. Teletext has the same accents in the same order.

/// The accents 1 to 15: as an addition to a letter, alone, and the letters that
/// they are common for, each with the result behind it.
const ACCENTS: [(char, char, &str); 15] = [
    ('\u{300}', '`', "aàeèiìnǹoòuùwẁyỳAÀEÈIÌNǸOÒUÙWẀYỲ"),
    (
        '\u{301}',
        '´',
        "aácćeégǵiíkḱlĺmḿnńoópṕrŕsśuúwẃyýzźAÁCĆEÉGǴIÍKḰLĹMḾNŃOÓPṔRŔSŚUÚWẂYÝZŹÆǼæǽ",
    ),
    (
        '\u{302}',
        'ˆ',
        "aâcĉeêgĝhĥiîjĵoôsŝuûwŵyŷzẑAÂCĈEÊGĜHĤIÎJĴOÔSŜUÛWŴYŶZẐ",
    ),
    ('\u{303}', '˜', "aãeẽiĩnñoõuũvṽyỹAÃEẼIĨNÑOÕUŨVṼYỸ"),
    ('\u{304}', '¯', "aāeēgḡiīoōuūyȳAĀEĒGḠIĪOŌUŪYȲÆǢæǣ"),
    ('\u{306}', '˘', "aăeĕgğiĭoŏuŭAĂEĔGĞIĬOŎUŬ"),
    (
        '\u{307}',
        '˙',
        "aȧbḃcċdḋeėfḟgġhḣmṁnṅoȯpṗrṙsṡtṫwẇxẋyẏzżAȦBḂCĊDḊEĖFḞGĠHḢIİMṀNṄOȮPṖRṘSṠTṪWẆXẊYẎZŻ",
    ),
    ('\u{308}', '¨', "aäeëhḧiïoötẗuüwẅxẍyÿAÄEËHḦIÏOÖUÜWẄXẌYŸ"),
    ('\u{308}', '¨', "aäeëhḧiïoötẗuüwẅxẍyÿAÄEËHḦIÏOÖUÜWẄXẌYŸ"),
    ('\u{30a}', '˚', "aåuůwẘyẙAÅUŮ"),
    (
        '\u{327}',
        '¸',
        "cçdḑeȩgģhḩkķlļnņrŗsştţCÇDḐEȨGĢHḨKĶLĻNŅRŖSŞTŢ",
    ),
    ('\u{332}', '_', ""),
    ('\u{30b}', '˝', "oőuűOŐUŰ"),
    ('\u{328}', '˛', "aąeęiįoǫuųAĄEĘIĮOǪUŲ"),
    (
        '\u{30c}',
        'ˇ',
        "aǎcčdďeěgǧhȟiǐjǰkǩlľnňoǒrřsštťuǔzžAǍCČDĎEĚGǦHȞIǏKǨLĽNŇOǑRŘSŠTŤUǓZŽ",
    ),
];

/// The characters from 0xA0. Some do not exist, which gives U+FFFD.
const UPPER: &str = "\u{a0}¡¢£$¥�§¤‘“«←↑→↓°±²³×µ¶·÷’”»¼½¾¿����������������—¹®©™♪¬¦����⅛⅜⅝⅞ΩÆĐªĦ�ĲĿŁØŒºÞŦŊŉĸæđðħıĳŀłøœßþŧŋ\u{ad}";

/// Puts an accent, from 1 to 15, on a letter.
pub(crate) fn accented(accent: u8, letter: char, out: &mut String) {
    let Some(&(mark, alone, pairs)) = ACCENTS.get(usize::from(accent).wrapping_sub(1)) else {
        out.push(letter);
        return;
    };
    if letter == ' ' {
        out.push(alone);
        return;
    }
    let mut pairs = pairs.chars();
    while let (Some(from), Some(to)) = (pairs.next(), pairs.next()) {
        if from == letter {
            out.push(to);
            return;
        }
    }
    out.extend([letter, mark]);
}

/// Decodes text in ISO 6937.
pub(crate) fn iso_6937(data: &[u8]) -> String {
    let mut text = String::new();
    let mut accent = 0;
    for &byte in data {
        let letter = match byte {
            0..0xa0 => char::from(byte),
            0xc1..=0xcf => {
                accent = byte & 15;
                continue;
            }
            _ => UPPER
                .chars()
                .nth(usize::from(byte) - 0xa0)
                .unwrap_or('\u{fffd}'),
        };
        match (accent, letter) {
            // This letter has its accent above.
            (2, 'g') => text.push('ģ'),
            _ => accented(accent, letter, &mut text),
        }
        accent = 0;
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accents() {
        let text = b"H\xcdo, \xc2 \xc8i\xc1q\xa4\xff\xc2g\xc2";
        assert_eq!(iso_6937(text), "Hő, ´ïq\u{300}$\u{ad}ģ");
        assert_eq!(UPPER.chars().count(), 0x60);
        for (_, _, pairs) in ACCENTS {
            assert_eq!(pairs.chars().count() % 2, 0);
        }
    }
}
