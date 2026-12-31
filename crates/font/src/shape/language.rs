//! De los códigos de la web a los de OpenType: `sr` es `SRB `, y la escritura `Deva`, `dev2` o `deva` según la fuente.

use crate::{Script, Tag};

/// Etiquetas con las que una fuente puede llamar a una escritura, de más nueva a más vieja.
///
/// Las índicas tienen tres: la original, la que reordena las sílabas de otra manera (acabada en 2) y la que usa el
/// motor universal (acabada en 3).
pub(crate) fn script_tags(script: Script) -> Vec<Tag> {
    let new = match &script.code() {
        b"Beng" => Some(b"bng2"),
        b"Deva" => Some(b"dev2"),
        b"Gujr" => Some(b"gjr2"),
        b"Guru" => Some(b"gur2"),
        b"Knda" => Some(b"knd2"),
        b"Mlym" => Some(b"mlm2"),
        b"Orya" => Some(b"ory2"),
        b"Taml" => Some(b"tml2"),
        b"Telu" => Some(b"tel2"),
        b"Mymr" => Some(b"mym2"),
        _ => None,
    };
    let old = match &script.code() {
        b"Hira" => *b"kana",
        b"Laoo" => *b"lao ",
        b"Yiii" => *b"yi  ",
        b"Nkoo" => *b"nko ",
        b"Vaii" => *b"vai ",
        b"Zmth" => *b"math",
        [first, rest @ ..] => [first.to_ascii_lowercase(), rest[0], rest[1], rest[2]],
    };
    let mut tags = Vec::with_capacity(3);
    if let Some(new) = new {
        if new != b"mym2" {
            tags.push(Tag::new(&[new[0], new[1], new[2], b'3']));
        }
        tags.push(Tag::new(new));
    }
    tags.push(Tag::new(&old));
    tags
}

/// Etiquetas de un idioma escrito como en el atributo `lang`.
pub(crate) fn language_tags(language: &str) -> Vec<Tag> {
    let lower = language.to_ascii_lowercase();
    let mut parts = lower.split(['-', '_']);
    let primary = parts.next().unwrap_or("");
    let rest: Vec<&str> = parts.collect();
    let has = |part: &str| rest.contains(&part);
    let tag = |t: &[u8; 4]| Tag::new(t);

    // El chino no se elige por idioma sino por la forma de los caracteres, que depende de la escritura o de la región.
    let chinese = match primary {
        "zh" | "cmn" | "wuu" | "hsn" | "gan" | "hak" | "nan" => Some(if has("hk") || (has("hant") && has("mo")) {
            vec![tag(b"ZHH ")]
        } else if has("mo") {
            vec![tag(b"ZHTM"), tag(b"ZHH ")]
        } else if has("tw") || has("hant") {
            vec![tag(b"ZHT ")]
        } else {
            vec![tag(b"ZHS ")]
        }),
        "yue" => Some(vec![tag(if has("hans") { b"ZHS " } else { b"ZHH " })]),
        "lzh" => Some(vec![tag(b"ZHT ")]),
        _ => None,
    };
    if let Some(tags) = chinese {
        return tags;
    }
    if primary == "ro" && has("md") {
        return vec![tag(b"MOL "), tag(b"ROM ")];
    }
    if primary == "ga" && has("latg") {
        return vec![tag(b"IRT ")];
    }
    if let Ok(i) = LANGUAGES.binary_search_by_key(&primary, |(code, _)| code) {
        return LANGUAGES[i].1.as_bytes().as_chunks::<4>().0.iter().map(Tag::new).collect();
    }
    // Los códigos de tres letras que no tienen abreviatura propia se usan tal cual, en mayúsculas.
    match *primary.as_bytes() {
        [a, b, c] if primary.bytes().all(|b| b.is_ascii_alphabetic()) => {
            vec![Tag::new(&[a.to_ascii_uppercase(), b.to_ascii_uppercase(), c.to_ascii_uppercase(), b' '])]
        }
        _ => Vec::new(),
    }
}

/// Idiomas con código de dos letras, y algunos de tres, con sus etiquetas de OpenType seguidas.
#[rustfmt::skip]
const LANGUAGES: [(&str, &str); 191] = [
    ("aa", "AFR "), ("ab", "ABK "), ("af", "AFK "), ("ak", "AKA "), ("am", "AMH "), ("an", "ARG "), ("ar", "ARA "),
    ("as", "ASM "), ("av", "AVR "), ("ay", "AYM "), ("az", "AZE "), ("ba", "BSH "), ("be", "BEL "), ("bg", "BGR "),
    ("bi", "BIS CPP "), ("bm", "BMB "), ("bn", "BEN "), ("bo", "TIB "), ("br", "BRE "), ("bs", "BOS "), ("ca", "CAT "),
    ("ce", "CHE "), ("ch", "CHA "), ("ckb", "KUR "), ("co", "COS "), ("cr", "CRE "), ("cs", "CSY "), ("cu", "CSL "),
    ("cv", "CHU "), ("cy", "WEL "), ("da", "DAN "), ("de", "DEU "), ("dv", "DIV DHV "), ("dz", "DZN "), ("ee", "EWE "),
    ("el", "ELL "), ("en", "ENG "), ("eo", "NTO "), ("es", "ESP "), ("et", "ETI "), ("eu", "EUQ "), ("fa", "FAR "),
    ("ff", "FUL "), ("fi", "FIN "), ("fil", "PIL "), ("fj", "FJI "), ("fo", "FOS "), ("fr", "FRA "), ("fy", "FRI "),
    ("ga", "IRI IRT "), ("gd", "GAE "), ("gl", "GAL "), ("gn", "GUA "), ("gsw", "ALS "), ("gu", "GUJ "), ("gv", "MNX "),
    ("ha", "HAU "), ("he", "IWR "), ("hi", "HIN "), ("ho", "HMO CPP "), ("hr", "HRV "), ("ht", "HAI CPP "), ("hu", "HUN "),
    ("hy", "HYE0HYE "), ("hyw", "HYE "), ("hz", "HER "), ("ia", "INA "), ("id", "IND MLY "), ("ie", "ILE "), ("ig", "IBO "),
    ("ii", "YIM "), ("ik", "IPK "), ("in", "IND MLY "), ("io", "IDO "), ("is", "ISL "), ("it", "ITA "), ("iu", "INU INUK"),
    ("iw", "IWR "), ("ja", "JAN "), ("ji", "JII "), ("jv", "JAV "), ("jw", "JAV "), ("ka", "KAT "), ("kg", "KON0"),
    ("ki", "KIK "), ("kj", "KUA "), ("kk", "KAZ "), ("kl", "GRN "), ("km", "KHM "), ("kn", "KAN "), ("ko", "KOR KOH "),
    ("kr", "KNR "), ("ks", "KSH "), ("ku", "KUR "), ("kv", "KOM "), ("kw", "COR "), ("ky", "KIR "), ("la", "LAT "),
    ("lb", "LTZ "), ("lg", "LUG "), ("li", "LIM "), ("ln", "LIN "), ("lo", "LAO "), ("lt", "LTH "), ("lu", "LUB "),
    ("lv", "LVI "), ("mg", "MLG "), ("mh", "MAH "), ("mi", "MRI "), ("mk", "MKD "), ("ml", "MAL MLR "), ("mn", "MNG "),
    ("mo", "MOL ROM "), ("mr", "MAR "), ("ms", "MLY "), ("mt", "MTS "), ("my", "BRM "), ("na", "NAU "), ("nb", "NOR "),
    ("nd", "NDB "), ("ne", "NEP "), ("ng", "NDG "), ("nl", "NLD "), ("nn", "NYN "), ("no", "NOR "), ("nr", "NDB "),
    ("nv", "NAV ATH "), ("ny", "CHI "), ("oc", "OCI "), ("oj", "OJB "), ("om", "ORO "), ("or", "ORI "), ("os", "OSS "),
    ("pa", "PAN "), ("pi", "PAL "), ("pl", "PLK "), ("ps", "PAS "), ("pt", "PTG "), ("qu", "QUZ "), ("rm", "RMS "),
    ("rn", "RUN "), ("ro", "ROM "), ("ru", "RUS "), ("rw", "RUA "), ("sa", "SAN "), ("sc", "SRD "), ("sd", "SND "),
    ("se", "NSM "), ("sg", "SGO "), ("sh", "BOS HRV SRB "), ("si", "SNH "), ("sk", "SKY "), ("sl", "SLV "), ("sm", "SMO "),
    ("sn", "SNA0"), ("so", "SML "), ("sq", "SQI "), ("sr", "SRB "), ("ss", "SWZ "), ("st", "SOT "), ("su", "SUN "),
    ("sv", "SVE "), ("sw", "SWK "), ("ta", "TAM "), ("te", "TEL "), ("tg", "TAJ "), ("th", "THA "), ("ti", "TGY "),
    ("tk", "TKM "), ("tl", "TGL "), ("tn", "TNA "), ("to", "TGN "), ("tr", "TRK "), ("ts", "TSG "), ("tt", "TAT "),
    ("tw", "TWI AKA "), ("ty", "THT "), ("ug", "UYG "), ("uk", "UKR "), ("ur", "URD "), ("uz", "UZB "), ("ve", "VEN "),
    ("vi", "VIT "), ("vo", "VOL "), ("wa", "WLN "), ("wo", "WLF "), ("xh", "XHS "), ("yi", "JII "), ("yo", "YBA "),
    ("za", "ZHA "), ("zu", "ZUL "),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idiomas() {
        let tags = |l: &str| language_tags(l).iter().map(|t| t.to_string()).collect::<Vec<_>>().join(",");
        assert!(LANGUAGES.is_sorted());
        for (language, expected) in [
            ("es", "ESP "),
            ("sr-Latn-RS", "SRB "),
            ("zh", "ZHS "),
            ("zh-Hant", "ZHT "),
            ("ZH-tw", "ZHT "),
            ("zh-HK", "ZHH "),
            ("zh-MO", "ZHTM,ZHH "),
            ("hy", "HYE0,HYE "),
            ("ro-MD", "MOL ,ROM "),
            ("ast", "AST "),
            ("x-klingon", ""),
            ("", ""),
        ] {
            assert_eq!(tags(language), expected, "{language}");
        }
    }

    #[test]
    fn nombres_de_escritura() {
        let tags =
            |s: &[u8; 4]| script_tags(Script::new(s)).iter().map(|t| t.to_string()).collect::<Vec<_>>().join(",");
        assert_eq!(tags(b"Latn"), "latn");
        assert_eq!(tags(b"Deva"), "dev3,dev2,deva");
        assert_eq!(tags(b"Mymr"), "mym2,mymr");
        assert_eq!(tags(b"Hira"), "kana");
        assert_eq!(tags(b"Laoo"), "lao ");
    }
}
