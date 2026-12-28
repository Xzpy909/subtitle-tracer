//! The names of characters in HTML.

/// The characters from U+00A0 to U+00FF, in their order. For these, HTML accepts
/// a missing semicolon.
const LATIN: &str = "\
nbsp iexcl cent pound curren yen brvbar sect uml copy ordf laquo not shy reg macr deg \
plusmn sup2 sup3 acute micro para middot cedil sup1 ordm raquo frac14 frac12 frac34 \
iquest Agrave Aacute Acirc Atilde Auml Aring AElig Ccedil Egrave Eacute Ecirc Euml \
Igrave Iacute Icirc Iuml ETH Ntilde Ograve Oacute Ocirc Otilde Ouml times Oslash Ugrave \
Uacute Ucirc Uuml Yacute THORN szlig agrave aacute acirc atilde auml aring aelig ccedil \
egrave eacute ecirc euml igrave iacute icirc iuml eth ntilde ograve oacute ocirc otilde \
ouml divide oslash ugrave uacute ucirc uuml yacute thorn yuml";

/// The other ones of HTML 4, each with the number that its character has in the
/// current HTML.
const OTHERS: &str = "\
OElig=152 oelig=153 Scaron=160 scaron=161 Yuml=178 fnof=192 circ=2c6 tilde=2dc Alpha=391 \
Beta=392 Gamma=393 Delta=394 Epsilon=395 Zeta=396 Eta=397 Theta=398 Iota=399 Kappa=39a \
Lambda=39b Mu=39c Nu=39d Xi=39e Omicron=39f Pi=3a0 Rho=3a1 Sigma=3a3 Tau=3a4 Upsilon=3a5 \
Phi=3a6 Chi=3a7 Psi=3a8 Omega=3a9 alpha=3b1 beta=3b2 gamma=3b3 delta=3b4 epsilon=3b5 \
zeta=3b6 eta=3b7 theta=3b8 iota=3b9 kappa=3ba lambda=3bb mu=3bc nu=3bd xi=3be \
omicron=3bf pi=3c0 rho=3c1 sigmaf=3c2 sigma=3c3 tau=3c4 upsilon=3c5 phi=3c6 chi=3c7 \
psi=3c8 omega=3c9 thetasym=3d1 upsih=3d2 piv=3d6 ensp=2002 emsp=2003 thinsp=2009 \
zwnj=200c zwj=200d lrm=200e rlm=200f ndash=2013 mdash=2014 lsquo=2018 rsquo=2019 \
sbquo=201a ldquo=201c rdquo=201d bdquo=201e dagger=2020 Dagger=2021 bull=2022 \
hellip=2026 permil=2030 prime=2032 Prime=2033 lsaquo=2039 rsaquo=203a oline=203e \
frasl=2044 euro=20ac image=2111 weierp=2118 real=211c trade=2122 alefsym=2135 larr=2190 \
uarr=2191 rarr=2192 darr=2193 harr=2194 crarr=21b5 lArr=21d0 uArr=21d1 rArr=21d2 \
dArr=21d3 hArr=21d4 forall=2200 part=2202 exist=2203 empty=2205 nabla=2207 isin=2208 \
notin=2209 ni=220b prod=220f sum=2211 minus=2212 lowast=2217 radic=221a prop=221d \
infin=221e ang=2220 and=2227 or=2228 cap=2229 cup=222a int=222b there4=2234 sim=223c \
cong=2245 asymp=2248 ne=2260 equiv=2261 le=2264 ge=2265 sub=2282 sup=2283 nsub=2284 \
sube=2286 supe=2287 oplus=2295 otimes=2297 perp=22a5 sdot=22c5 lceil=2308 rceil=2309 \
lfloor=230a rfloor=230b lang=27e8 rang=27e9 loz=25ca spades=2660 clubs=2663 hearts=2665 \
diams=2666";

/// Names that also work without a semicolon, like the ones in `LATIN`.
const BASIC: [(&str, char); 10] = [
    ("amp", '&'),
    ("AMP", '&'),
    ("lt", '<'),
    ("LT", '<'),
    ("gt", '>'),
    ("GT", '>'),
    ("quot", '"'),
    ("QUOT", '"'),
    ("COPY", '©'),
    ("REG", '®'),
];

fn latin() -> impl Iterator<Item = (&'static str, char)> {
    LATIN.split(' ').zip('\u{a0}'..)
}

/// Finds the character with this name.
fn named(name: &str) -> Option<char> {
    let basic = BASIC.into_iter().chain(latin());
    let mut with_same_name = basic.filter(|entry| entry.0 == name);
    with_same_name.next().map(|entry| entry.1).or_else(|| {
        let mut others = OTHERS.split(' ').filter_map(|entry| entry.split_once('='));
        let (_, code) = others.find(|entry| entry.0 == name)?;
        char::from_u32(u32::from_str_radix(code, 16).ok()?)
    })
}

/// Reads a character reference the way HTML does, and tells its length.
pub(crate) fn html_entity(text: &str) -> Option<(char, usize)> {
    if let Some(found) = super::text::entity(text) {
        return Some(found);
    }
    let rest = text.strip_prefix('&')?;
    let end = rest
        .find(|c: char| !c.is_ascii_alphanumeric())
        .unwrap_or(rest.len());
    if rest[end..].starts_with(';')
        && let Some(character) = named(&rest[..end])
    {
        return Some((character, end + 2));
    }
    // Without a semicolon, the longest name counts.
    let short = BASIC.into_iter().chain(latin());
    short
        .filter(|entry| rest.starts_with(entry.0))
        .max_by_key(|entry| entry.0.len())
        .map(|(name, character)| (character, name.len() + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(LATIN.split(' ').count(), 96);
        for (text, character, length) in [
            ("&eacute;s", 'é', 8),
            ("&yuml;", 'ÿ', 6),
            ("&hellip;", '…', 8),
            ("&diams;", '♦', 7),
            ("&notin;", '∉', 7),
            ("&AMP;", '&', 5),
            ("&#x41;", 'A', 6),
            // Without a semicolon.
            ("&amp b", '&', 4),
            ("&copy", '©', 5),
            ("&notit;", '¬', 4),
        ] {
            assert_eq!(html_entity(text), Some((character, length)), "{text}");
        }
        for text in ["&", "&;", "& amp;", "&hellip", "&moonforge;", "&D", "&é;"] {
            assert_eq!(html_entity(text), None, "{text}");
        }
    }
}
