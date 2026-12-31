//! Las familias que usa Chromium para `serif`, `sans-serif` y demás, y la que pone cuando ninguna de las pedidas está
//! instalada.
//!
//! Dependen del idioma: con `lang="ja"`, `sans-serif` es una fuente japonesa también para las letras latinas. Cada caso
//! es una lista de la que vale la primera que haya. En macOS es siempre la primera; las otras son para Linux.

use crate::GenericFamily;

/// Los idiomas para los que Chromium cambia las familias.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub(crate) enum Locale {
    /// Todos los demás.
    #[default]
    Other,
    Japanese,
    Korean,
    SimplifiedChinese,
    TraditionalChinese,
    /// Hindi, maratí, nepalí…
    Devanagari,
    /// Urdu y cachemir, que se escriben con un estilo propio de letra árabe.
    Nastaliq,
}

impl Locale {
    /// El grupo de un idioma escrito como en el atributo `lang`: `ja`, `zh-TW`, `und-Hans`…
    pub fn new(language: Option<&str>) -> Locale {
        let Some(language) = language else { return Locale::Other };
        let language = language.to_ascii_lowercase();
        let mut parts = language.split(['-', '_']);
        let primary = parts.next().unwrap_or_default();
        // La escritura, si se dice, manda sobre el idioma: `ja-Latn` es japonés escrito con letras latinas.
        if let Some(script) = parts.clone().find(|part| part.len() == 4) {
            return match script {
                "jpan" | "hira" | "kana" | "hrkt" => Locale::Japanese,
                "kore" | "hang" => Locale::Korean,
                "hans" => Locale::SimplifiedChinese,
                "hant" => Locale::TraditionalChinese,
                "deva" => Locale::Devanagari,
                "aran" => Locale::Nastaliq,
                _ => Locale::Other,
            };
        }
        match primary {
            "ja" => Locale::Japanese,
            "ko" => Locale::Korean,
            "zh" if parts.any(|region| matches!(region, "tw" | "hk" | "mo")) => Locale::TraditionalChinese,
            "zh" | "cmn" | "wuu" | "gan" | "cdo" => Locale::SimplifiedChinese,
            "yue" | "nan" | "hak" => Locale::TraditionalChinese,
            "hi" | "mr" | "ne" | "sa" | "kok" | "mai" => Locale::Devanagari,
            "ur" | "ks" => Locale::Nastaliq,
            _ => Locale::Other,
        }
    }
}

/// Nombres de una familia genérica en un idioma. `SystemUi` no tiene: se resuelve aparte.
pub(crate) fn generic(family: GenericFamily, locale: Locale) -> &'static [&'static str] {
    use GenericFamily as G;
    match (family, locale) {
        (G::Serif, Locale::Japanese) => &["Hiragino Mincho ProN", "Noto Serif CJK JP"],
        (G::SansSerif, Locale::Japanese) => &["Hiragino Kaku Gothic ProN", "Noto Sans CJK JP"],
        (G::Serif, Locale::Korean) => &["AppleMyungjo", "Noto Serif CJK KR"],
        (G::SansSerif, Locale::Korean) => &["Apple SD Gothic Neo", "Noto Sans CJK KR"],
        (G::Serif, Locale::SimplifiedChinese) => &["Songti SC", "Noto Serif CJK SC"],
        (G::SansSerif, Locale::SimplifiedChinese) => &["PingFang SC", "Noto Sans CJK SC"],
        (G::Serif, Locale::TraditionalChinese) => &["Songti TC", "Noto Serif CJK TC"],
        (G::SansSerif, Locale::TraditionalChinese) => &["PingFang TC", "Noto Sans CJK TC"],
        // No vienen de serie con el sistema. Sin ellas se usa la fuente normal.
        (G::Cursive, Locale::SimplifiedChinese) => &["Kaiti SC"],
        (G::Cursive, Locale::TraditionalChinese) => &["Kaiti TC"],
        (G::Serif, Locale::Devanagari) => &["Devanagari MT", "Noto Serif Devanagari"],
        (G::SansSerif, Locale::Devanagari) => &["Kohinoor Devanagari", "Noto Sans Devanagari"],
        (G::Serif | G::SansSerif, Locale::Nastaliq) => &["Noto Nastaliq Urdu"],
        (G::Serif, _) => &["Times", "Times New Roman", "Liberation Serif", "DejaVu Serif", "Noto Serif", "FreeSerif"],
        (G::SansSerif, _) => &["Helvetica", "Arial", "Liberation Sans", "DejaVu Sans", "Noto Sans", "FreeSans"],
        (G::Monospace, _) => &["Menlo", "Liberation Mono", "DejaVu Sans Mono", "Noto Sans Mono", "FreeMono"],
        (G::Cursive, _) => &["Apple Chancery", "Comic Sans MS", "Z003"],
        (G::Fantasy, _) => &["Papyrus", "Impact"],
        (G::Math, _) => &["STIX Two Math", "Latin Modern Math", "Noto Sans Math"],
        (G::SystemUi, _) => &["Cantarell", "Ubuntu", "Noto Sans", "DejaVu Sans"],
    }
}

/// La fuente normal de un idioma. Va siempre al final de `font-family`, así que también completa a las que se hayan
/// pedido.
pub(crate) fn standard(locale: Locale) -> &'static [&'static str] {
    let family = match locale {
        Locale::Other | Locale::Devanagari | Locale::Nastaliq => GenericFamily::Serif,
        _ => GenericFamily::SansSerif,
    };
    generic(family, locale)
}

/// Otras familias que miden lo mismo, para cuando la pedida no está. Con ellas las páginas no se descolocan.
pub(crate) fn alike(family: &str) -> &'static [&'static str] {
    // Las que se pueden pedir y las que hay en su lugar en Linux.
    const FAMILIES: [(&[&str], &[&str]); 4] = [
        (&["Arial", "Helvetica"], &["Arial", "Helvetica", "Liberation Sans"]),
        (&["Times New Roman", "Times"], &["Times New Roman", "Times", "Liberation Serif"]),
        (&["Courier New", "Courier"], &["Courier New", "Courier", "Liberation Mono"]),
        // Apple le ha cambiado el nombre.
        (&["Kefa"], &["Kefa III"]),
    ];
    let is_known = |(names, _): &&(&[&str], &[&str])| names.iter().any(|name| family.eq_ignore_ascii_case(name));
    FAMILIES.iter().find(is_known).map_or(&[], |(_, list)| list)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idiomas() {
        let of = |language| Locale::new(Some(language));
        assert_eq!(Locale::new(None), Locale::Other);
        for other in ["", "es", "ar", "ja-Latn", "zh-Hani", "en-JP", "und-TW", "x-ja", "sr-Cyrl-RS"] {
            assert_eq!(of(other), Locale::Other, "{other}");
        }
        assert_eq!(["ja", "JA", "ja-JP", "und-Hira"].map(of), [Locale::Japanese; 4]);
        assert_eq!(["zh", "zh-CN", "zh-SG", "zh-Hans-HK", "en-Hans"].map(of), [Locale::SimplifiedChinese; 5]);
        assert_eq!(["zh-TW", "zh_HK", "zh-hant", "yue"].map(of), [Locale::TraditionalChinese; 4]);
        assert_eq!(["hi", "mr-IN", "ks-Deva"].map(of), [Locale::Devanagari; 3]);
        assert_eq!(["ur", "ks", "und-Aran"].map(of), [Locale::Nastaliq; 3]);
    }

    #[test]
    fn la_normal_depende_del_idioma() {
        assert_eq!(standard(Locale::Other)[0], "Times");
        assert_eq!(standard(Locale::Japanese)[0], "Hiragino Kaku Gothic ProN");
        assert_eq!(generic(GenericFamily::Monospace, Locale::Japanese)[0], "Menlo");
        assert_eq!(alike("HELVETICA")[2], "Liberation Sans");
        assert!(alike("Georgia").is_empty() && alike("Liberation Sans").is_empty());
    }
}
