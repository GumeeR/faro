//! El nombre de un servidor como se le enseña a una persona.
//!
//! Lo que se ve en la barra de direcciones es lo único que distingue un sitio de su imitación, así que la regla es enseñar `xn--` ante la
//! duda: un nombre feo no engaña a nadie. Solo se traduce lo que no se puede confundir con otra cosa.

use faro_unicode::{Category, Script, general_category, script};

use crate::host::{follows_bidi_rule, is_bidi, is_valid_label, map_domain};
use crate::punycode;

/// Letras que caben en una etiqueta de DNS. Las más largas no existen, y traducirlas costaría cada vez más.
const MAX_LABEL: usize = 63;

/// Nombre para enseñar a una persona, con las etiquetas `xn--` en su escritura.
///
/// Se quedan como están las que podrían hacerse pasar por otra: las que mezclan escrituras o usan una con letras idénticas a las latinas
/// (`аррӏе.com` en cirílico), las que llevan signos que parecen una barra o un punto, y las que un navegador no habría escrito así.
///
/// ```
/// use faro_url::domain_to_unicode;
///
/// assert_eq!(domain_to_unicode("xn--espaa-rta.es"), "españa.es");
/// assert_eq!(domain_to_unicode("xn--80ak6aa92e.com"), "xn--80ak6aa92e.com");
/// ```
pub fn domain_to_unicode(domain: &str) -> String {
    let texts: Vec<String> =
        domain.split('.').map(|label| readable(label).unwrap_or_else(|| label.to_owned())).collect();
    // Si algo se escribe de derecha a izquierda, las demás etiquetas pueden cambiar de sitio al verlas, salvo que cumplan todas la regla.
    if is_bidi(&texts) && !texts.iter().all(|label| follows_bidi_rule(label)) {
        return domain.to_owned();
    }
    texts.join(".")
}

/// Lo que dice una etiqueta `xn--`, si se puede enseñar.
fn readable(label: &str) -> Option<String> {
    let code = label.strip_prefix("xn--").filter(|_| label.len() <= MAX_LABEL)?;
    let text = punycode::decode(code)?;
    // Tiene que ser la que saldría de escribir ese mismo texto en la barra de direcciones.
    let is_canonical = !text.is_ascii()
        && is_valid_label(&text)
        && map_domain(&text).as_ref() == Some(&text)
        && punycode::encode(&text).as_deref() == Some(code);
    (is_canonical && is_unmistakable(&text)).then_some(text)
}

/// Si ningún carácter se puede confundir con otro de otra escritura ni con un signo de los que separan las partes de una dirección.
fn is_unmistakable(text: &str) -> bool {
    let mut family = None;
    let chars: Vec<char> = text.chars().collect();
    chars.iter().enumerate().all(|(at, &c)| match c {
        '-' | '0'..='9' => true,
        // El punto volado del catalán, solo donde va: `col·lecció`.
        '·' => at > 0 && chars[at - 1] == 'l' && chars.get(at + 1) == Some(&'l'),
        // La raya que alarga una vocal en japonés parece un guion: solo detrás de una letra que se pueda alargar.
        'ー' => at > 0 && matches!(script(chars[at - 1]), Script::Hiragana | Script::Katakana),
        _ => is_letter(c) && Family::of(c).is_some_and(|this| *family.get_or_insert(this) == this),
    })
}

fn is_letter(c: char) -> bool {
    matches!(
        general_category(c),
        Category::LowercaseLetter
            | Category::OtherLetter
            | Category::ModifierLetter
            | Category::NonspacingMark
            | Category::SpacingMark
    )
}

/// Las escrituras que se enseñan. Faltan a propósito las que tienen letras iguales a las latinas (cirílico, griego, armenio, copto, cheroqui,
/// lisu…) y las que casi nadie sabría leer.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Family {
    Latin,
    /// El japonés mezcla tres escrituras en la misma palabra.
    Japanese,
    Other(Script),
}

impl Family {
    fn of(c: char) -> Option<Family> {
        Some(match script(c) {
            Script::Latin if is_plain_latin(c) => Family::Latin,
            Script::Han | Script::Hiragana | Script::Katakana => Family::Japanese,
            other @ (Script::Hangul
            | Script::Arabic
            | Script::Hebrew
            | Script::Devanagari
            | Script::Bengali
            | Script::Gurmukhi
            | Script::Gujarati
            | Script::Tamil
            | Script::Telugu
            | Script::Kannada
            | Script::Malayalam
            | Script::Sinhala
            | Script::Thai
            | Script::Lao
            | Script::Khmer
            | Script::Myanmar) => Family::Other(other),
            _ => return None,
        })
    }
}

/// Las letras de las lenguas europeas. Fuera de ahí hay decenas de letras latinas para fonética que no se distinguen de las corrientes (`ɡ`,
/// `ɑ`), y dentro, una `i` sin punto y una `k` pequeña.
fn is_plain_latin(c: char) -> bool {
    c.is_ascii_lowercase() || matches!(c, 'ß'..='ž') && !matches!(c, '÷' | 'þ' | 'ı' | 'ĸ' | 'ŉ')
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Url;

    /// Lo que se enseña de un nombre escrito en la barra de direcciones.
    fn shown(domain: &str) -> String {
        let url = Url::parse(&format!("http://{domain}/")).unwrap_or_else(|_| panic!("{domain}"));
        domain_to_unicode(&url.host_str())
    }

    #[test]
    fn los_nombres_honrados_se_leen() {
        for domain in [
            "españa.es",
            "pingüino.com",
            "col·lecció.cat",
            "straße.de",
            "łódź.pl",
            "日本語.jp",
            "ラーメン.jp",
            "お茶-1.jp",
            "한국.kr",
            "ไทย.th",
            "भारत.in",
            "موقع.com",
            "אתר.com",
            "a.b.ejemplo.es.",
        ] {
            assert_eq!(shown(domain), domain);
        }
    }

    #[test]
    fn las_imitaciones_se_quedan_en_punycode() {
        for domain in [
            "аррӏе.com",     // Cirílico.
            "ραγραl.com",    // Griego y latino.
            "օօօ.com",       // Armenio.
            "ꮯꮎꮇ.com",       // Cheroqui.
            "ɡoogle.com",    // Una g de fonética.
            "wıkipedia.org", // Una i sin punto.
            "google\u{331}.com",
            "ejemplo∕login.com",
            "ejemplo․es.com",
            "l·a.cat",
            "xーn.com",
            "google日本.com",
            "١٢٣.com",
            "ʼhola.com",
        ] {
            let Ok(url) = Url::parse(&format!("http://{domain}/")) else { continue };
            let host = url.host_str();
            assert_eq!(domain_to_unicode(&host), host, "{domain}");
        }
        // Lo que nadie habría escrito así: con mayúsculas dentro, con un ancho distinto, vacío o larguísimo.
        for domain in
            ["xn--Espaa-rta.es", "xn--a.es", "xn--.es", "xn--espaa-.es", "xn--0", &format!("xn--{}", "a".repeat(5000))]
        {
            assert_eq!(domain_to_unicode(domain), *domain);
        }
        // Al lado de un nombre árabe, una etiqueta que empieza por una cifra se vería en otro sitio.
        assert_eq!(domain_to_unicode("xn--4gbrim.com"), "موقع.com");
        assert_eq!(domain_to_unicode("xn--4gbrim.1a.com"), "xn--4gbrim.1a.com");
    }

    /// Decodifique lo que decodifique, no se enseña nunca nada que pueda pasar por otro sitio de la dirección.
    #[test]
    fn nada_raro_llega_a_la_barra() {
        faro_base::rng::check("nombres", 20_000, |rng| {
            let len = 1 + rng.below(6);
            let text: String = (0..len)
                .filter_map(|_| {
                    let top = *rng.pick(&[0x80, 0x250, 0x3000, 0x1_0000, 0x11_0000]);
                    char::from_u32(rng.below(top) as u32)
                })
                .collect();
            let Some(code) = punycode::encode(&text) else { return };
            let label = format!("xn--{code}");
            let shown = domain_to_unicode(&label);
            if shown != label {
                assert_eq!(shown, text);
                assert!(
                    shown.chars().all(|c| c.is_alphanumeric() || is_letter(c) || matches!(c, '-' | '·')),
                    "{shown:?}"
                );
                assert_eq!(Url::parse(&format!("http://{shown}/")).unwrap().host_str(), label, "lleva al mismo sitio");
            }
        });
    }
}
