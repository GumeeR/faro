//! Etiquetas de idioma: la parte de BCP 47 que acepta ECMA-402 (`unicode_locale_id` de UTS #35) y su forma canónica.

use super::data::{world, world_section};
use crate::Error;
use std::fmt;

/// Una etiqueta de idioma válida y en forma canónica.
///
/// ```
/// use faro_intl::LanguageTag;
/// let tag = LanguageTag::parse("ES-co-u-NU-arab-ca-gregory")?;
/// assert_eq!(tag.to_string(), "es-CO-u-ca-gregory-nu-arab");
/// assert_eq!(tag.keyword("nu"), Some("arab"));
/// assert!(LanguageTag::parse("es_CO").is_err());
/// # Ok::<(), faro_intl::Error>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanguageTag {
    name: Name,
    /// Atributos de `-u-`: casi nadie los usa, pero hay que conservarlos.
    attributes: Vec<String>,
    /// Claves de `-u-` con su valor, en orden. Un valor vacío quiere decir «sí».
    keywords: Vec<(String, String)>,
    /// `-t-`: de qué lengua viene el texto, y cómo se transformó.
    transform: Option<Transform>,
    /// Las demás extensiones, por su letra.
    others: Vec<(char, String)>,
    private: Option<String>,
}

/// La parte que nombra la lengua: `sr-Latn-RS-ekavsk`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct Name {
    language: String,
    script: Option<String>,
    region: Option<String>,
    variants: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Transform {
    source: Option<Name>,
    fields: Vec<(String, String)>,
}

fn alpha(s: &str, sizes: std::ops::RangeInclusive<usize>) -> bool {
    sizes.contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphabetic())
}

fn alnum(s: &str, sizes: std::ops::RangeInclusive<usize>) -> bool {
    sizes.contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric())
}

fn is_region(s: &str) -> bool {
    alpha(s, 2..=2) || (s.len() == 3 && s.bytes().all(|b| b.is_ascii_digit()))
}

fn is_variant(s: &str) -> bool {
    alnum(s, 5..=8) || (alnum(s, 4..=4) && s.as_bytes()[0].is_ascii_digit())
}

/// `ca`, `n1`: una cifra o letra y una letra.
fn is_key(s: &str) -> bool {
    alnum(s, 2..=2) && s.as_bytes()[1].is_ascii_alphabetic()
}

/// `m0`: al revés, para que no se confunda con las de `-u-`.
fn is_transform_key(s: &str) -> bool {
    alnum(s, 2..=2) && s.as_bytes()[0].is_ascii_alphabetic() && s.as_bytes()[1].is_ascii_digit()
}

/// Las piezas que quedan por leer, ya en minúsculas.
struct Pieces<'a>(std::iter::Peekable<std::str::Split<'a, char>>);

impl<'a> Pieces<'a> {
    fn next_if(&mut self, test: impl Fn(&str) -> bool) -> Option<&'a str> {
        self.0.next_if(|s| test(s))
    }

    /// Una o más piezas seguidas, unidas otra vez con guiones. Vacío si no hay ninguna.
    fn run(&mut self, test: impl Fn(&str) -> bool) -> String {
        let mut out = String::new();
        while let Some(piece) = self.next_if(&test) {
            if !out.is_empty() {
                out.push('-');
            }
            out.push_str(piece);
        }
        out
    }
}

impl Name {
    fn parse(pieces: &mut Pieces) -> Option<Name> {
        let language = pieces.next_if(|s| alpha(s, 2..=3) || alpha(s, 5..=8))?.to_string();
        let script = pieces.next_if(|s| alpha(s, 4..=4)).map(capitalized);
        let region = pieces.next_if(is_region).map(str::to_uppercase);
        let mut variants: Vec<String> = Vec::new();
        while let Some(variant) = pieces.next_if(is_variant) {
            variants.push(variant.to_string());
        }
        Some(Name { language, script, region, variants })
    }

    /// Repetir una variante es un error.
    fn repeats_variant(&self) -> bool {
        self.variants.iter().enumerate().any(|(i, v)| self.variants[..i].contains(v))
    }

    /// Cambia los códigos retirados por los de hoy (`iw` → `he`, `BU` → `MM`).
    fn canonicalize(&mut self) {
        // Un cambio puede llevar a otro. La tabla no tiene ciclos, pero un tope lo garantiza.
        for _ in 0..4 {
            if !self.replace_language() {
                break;
            }
        }
        if let Some(new) = self.script.as_deref().and_then(|s| world("script-alias", s)) {
            self.script = Some(new.to_string());
        }
        if let Some(new) = self.region.as_deref().and_then(|r| world("region-alias", r)) {
            // Un país que se dividió da varios; el primero es el más poblado.
            self.region = new.split(' ').next().map(str::to_string);
        }
        // La única regla con dos variantes: la romanización Hepburn de la Biblioteca del Congreso ya tiene nombre propio.
        if self.variants.iter().any(|v| v == "heploc") {
            self.variants.retain(|v| v != "hepburn");
        }
        for variant in &mut self.variants {
            if let Some(new) = world("variant-alias", variant) {
                *variant = new.to_string();
            }
        }
        self.variants.sort_unstable();
        self.variants.dedup();
    }

    fn replace_language(&mut self) -> bool {
        let language = &self.language;
        let by_variant = self.variants.iter().enumerate().find_map(|(i, variant)| {
            let new = world("language-alias", &format!("{language}-{variant}"))
                .or_else(|| world("language-alias", &format!("und-{variant}")))?;
            Some((new, Some(i), false))
        });
        let by_region = || {
            let region = self.region.as_deref()?;
            world("language-alias", &format!("{language}-{region}")).map(|new| (new, None, true))
        };
        let whole = || world("language-alias", language).map(|new| (new, None, false));
        let Some((new, used_variant, used_region)) = by_variant.or_else(by_region).or_else(whole) else { return false };
        if let Some(i) = used_variant {
            self.variants.remove(i);
        }
        if used_region {
            self.region = None;
        }
        let lower = new.to_ascii_lowercase();
        let Some(new) = Name::parse(&mut Pieces(lower.split('-').peekable())) else { return false };
        if new.language != "und" {
            self.language = new.language;
        }
        self.script = self.script.take().or(new.script);
        self.region = self.region.take().or(new.region);
        self.variants.extend(new.variants);
        true
    }
}

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.language)?;
        for part in self.script.iter().chain(&self.region).chain(&self.variants) {
            write!(f, "-{part}")?;
        }
        Ok(())
    }
}

fn capitalized(s: &str) -> String {
    let mut out = s.to_string();
    out[..1].make_ascii_uppercase();
    out
}

/// La forma preferida del valor de una clave de `-u-`.
fn canonical_value(key: &str, value: String) -> String {
    let new = match (key, value.as_str()) {
        (_, "true") | ("kb" | "kc" | "kh" | "kk" | "kn" | "kf", "yes") => "",
        ("ca", "islamicc") => "islamic-civil",
        ("ca", "ethiopic-amete-alem") => "ethioaa",
        ("ks", "primary") => "level1",
        ("ks", "tertiary") => "level3",
        ("ms", "imperial") => "uksystem",
        ("tz", old) => match world_section("short-zone-alias").iter().find(|(k, _)| *k == old) {
            Some((_, new)) => new,
            None => return value,
        },
        _ => return value,
    };
    new.to_string()
}

impl LanguageTag {
    /// Lee una etiqueta y la deja en forma canónica.
    ///
    /// # Errors
    ///
    /// Un `RangeError` si no es una etiqueta de idioma según ECMA-402.
    pub fn parse(text: &str) -> Result<LanguageTag, Error> {
        let lower = text.to_ascii_lowercase();
        LanguageTag::read(&lower).ok_or_else(|| {
            // V8 mira primero la lengua, la escritura y la región, y solo después lo pasa a minúsculas: se nota en el mensaje.
            let mut pieces = Pieces(lower.split('-').peekable());
            let has_good_start = Name::parse(&mut pieces).is_some() && pieces.0.peek().is_none_or(|p| p.len() == 1);
            Error::range(format!("Invalid language tag: {}", if has_good_start { &lower } else { text }))
        })
    }

    fn read(text: &str) -> Option<LanguageTag> {
        let mut pieces = Pieces(text.split('-').peekable());
        let mut name = Name::parse(&mut pieces).filter(|n| !n.repeats_variant())?;
        // V8 devuelve tal cual una lengua de dos letras sin nada más, y `bh`, que hoy es `bho`, no está entre sus excepciones.
        if text != "bh" {
            name.canonicalize();
        }
        let mut tag = LanguageTag {
            name,
            attributes: Vec::new(),
            keywords: Vec::new(),
            transform: None,
            others: Vec::new(),
            private: None,
        };
        let mut seen = String::new();
        while let Some(singleton) = pieces.0.next() {
            if !alnum(singleton, 1..=1) || seen.contains(singleton) {
                return None;
            }
            seen.push_str(singleton);
            match singleton {
                "x" => {
                    tag.private = Some(pieces.run(|s| alnum(s, 1..=8))).filter(|p| !p.is_empty());
                    tag.private.as_ref()?;
                }
                "u" => tag.read_unicode(&mut pieces)?,
                "t" => tag.transform = Some(Transform::parse(&mut pieces)?),
                _ => {
                    let value = pieces.run(|s| alnum(s, 2..=8));
                    tag.others.push((singleton.chars().next()?, value));
                    tag.others.last().filter(|(_, v)| !v.is_empty())?;
                }
            }
        }
        // La variante «posix» es hoy la clave `va`. ICU solo la cambia si va sola.
        if tag.name.variants == ["posix"] {
            tag.name.variants.clear();
            tag.keywords.retain(|(k, _)| k != "va");
            tag.keywords.push(("va".to_string(), "posix".to_string()));
            tag.keywords.sort_unstable();
        }
        tag.others.sort_unstable();
        Some(tag)
    }

    fn read_unicode(&mut self, pieces: &mut Pieces) -> Option<()> {
        while let Some(attribute) = pieces.next_if(|s| alnum(s, 3..=8)) {
            self.attributes.push(attribute.to_string());
        }
        while let Some(key) = pieces.next_if(is_key) {
            let value = pieces.run(|s| alnum(s, 3..=8));
            // Si una clave se repite, vale la primera.
            if self.keyword(key).is_none() {
                self.keywords.push((key.to_string(), canonical_value(key, value)));
            }
        }
        self.attributes.sort_unstable();
        self.attributes.dedup();
        self.keywords.sort_unstable();
        (!self.attributes.is_empty() || !self.keywords.is_empty()).then_some(())
    }

    /// La lengua: `es`.
    pub fn language(&self) -> &str {
        &self.name.language
    }

    /// La escritura, si se dice: `Latn`.
    pub fn script(&self) -> Option<&str> {
        self.name.script.as_deref()
    }

    /// La región, si se dice: `CO`, `419`.
    pub fn region(&self) -> Option<&str> {
        self.name.region.as_deref()
    }

    /// Las variantes, en orden.
    pub fn variants(&self) -> impl Iterator<Item = &str> {
        self.name.variants.iter().map(String::as_str)
    }

    /// El valor de una clave de la extensión `-u-`. Vacío si está pero sin valor.
    pub fn keyword(&self, key: &str) -> Option<&str> {
        self.keywords.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }

    /// Las claves de la extensión `-u-` con su valor, en orden.
    pub fn keywords(&self) -> impl Iterator<Item = (&str, &str)> {
        self.keywords.iter().map(|(k, v)| (k.as_str(), v.as_str()))
    }

    /// La misma etiqueta con otra lengua, otra escritura u otro país. Lo que venga a `None` se queda como está.
    ///
    /// ```
    /// use faro_intl::LanguageTag;
    /// let tag = LanguageTag::parse("es-ES-u-nu-arab")?.with_subtags(None, Some("Latn"), Some("co"))?;
    /// assert_eq!(tag.to_string(), "es-Latn-CO-u-nu-arab");
    /// # Ok::<(), faro_intl::Error>(())
    /// ```
    ///
    /// # Errors
    ///
    /// Un `RangeError` si alguna de las partes está mal escrita.
    pub fn with_subtags(
        &self,
        language: Option<&str>,
        script: Option<&str>,
        region: Option<&str>,
    ) -> Result<LanguageTag, Error> {
        let is_language = |s: &str| alpha(s, 2..=3) || alpha(s, 5..=8);
        let is_wrong = language.is_some_and(|s| !is_language(s))
            || script.is_some_and(|s| !alpha(s, 4..=4))
            || region.is_some_and(|s| !is_region(s));
        if is_wrong {
            return Err(Error::range("Incorrect locale information provided"));
        }
        let mut tag = self.clone();
        let name = &mut tag.name;
        if let Some(language) = language {
            name.language = language.to_ascii_lowercase();
        }
        name.script = script.map(|s| capitalized(&s.to_ascii_lowercase())).or(name.script.take());
        name.region = region.map(str::to_ascii_uppercase).or(name.region.take());
        name.canonicalize();
        Ok(tag)
    }

    /// Con esas tres partes, que ya son canónicas. Las vacías se quitan.
    pub(super) fn with_parts(&self, [language, script, region]: [&str; 3]) -> LanguageTag {
        let present = |part: &str| (!part.is_empty()).then(|| part.to_string());
        let mut tag = self.clone();
        tag.name.language = language.to_string();
        (tag.name.script, tag.name.region) = (present(script), present(region));
        tag
    }

    /// Pone o cambia una clave de la extensión `-u-`. El valor se pasa a su forma canónica.
    ///
    /// # Errors
    ///
    /// Un `RangeError` si la clave o el valor están mal escritos.
    pub fn set_keyword(&mut self, key: &str, value: &str) -> Result<(), Error> {
        if !is_key(key) || !is_type_sequence(value) {
            return Err(Error::range("Incorrect locale information provided"));
        }
        let value = canonical_value(key, value.to_ascii_lowercase());
        self.keywords.retain(|(k, _)| k != key);
        self.keywords.push((key.to_string(), value));
        self.keywords.sort_unstable();
        Ok(())
    }

    /// La etiqueta sin extensiones: `es-CO`.
    pub fn base_name(&self) -> String {
        self.name.to_string()
    }
}

impl Transform {
    fn parse(pieces: &mut Pieces) -> Option<Transform> {
        let mut source = Name::parse(pieces);
        if let Some(name) = &mut source {
            if name.repeats_variant() {
                return None;
            }
            name.canonicalize();
        }
        let mut fields = Vec::new();
        while let Some(key) = pieces.next_if(is_transform_key) {
            let value = pieces.run(|s| alnum(s, 3..=8));
            if value.is_empty() {
                return None;
            }
            fields.push((key.to_string(), value));
        }
        fields.sort_unstable();
        (source.is_some() || !fields.is_empty()).then_some(Transform { source, fields })
    }
}

impl fmt::Display for LanguageTag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.name)?;
        // Las extensiones van por orden de su letra, y `x`, que es privada, al final.
        let mut extensions: Vec<(char, String)> = self.others.clone();
        if let Some(t) = &self.transform {
            let source = t.source.iter().map(|n| n.to_string().to_ascii_lowercase());
            let fields = t.fields.iter().map(|(k, v)| format!("{k}-{v}"));
            extensions.push(('t', source.chain(fields).collect::<Vec<_>>().join("-")));
        }
        if !self.attributes.is_empty() || !self.keywords.is_empty() {
            let keywords = self.keywords.iter().map(|(k, v)| if v.is_empty() { k.clone() } else { format!("{k}-{v}") });
            extensions.push(('u', self.attributes.iter().cloned().chain(keywords).collect::<Vec<_>>().join("-")));
        }
        extensions.sort_unstable();
        extensions.extend(self.private.iter().map(|p| ('x', p.clone())));
        for (letter, value) in &extensions {
            write!(f, "-{letter}-{value}")?;
        }
        Ok(())
    }
}

/// `nu`, `ca`: uno o más grupos de 3 a 8 letras o cifras, unidos por guiones.
pub(crate) fn is_type_sequence(text: &str) -> bool {
    text.split('-').all(|p| (3..=8).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphanumeric()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lo que contesta `Intl.getCanonicalLocales` de Node. Vacío: la rechaza.
    #[test]
    fn la_forma_canonica_es_la_de_v8() {
        let cases = "ES-co>es-CO iw>he art-lojban>jbo sr-Latn-cs>sr-Latn-RS en-BU>en-MM de-x-foo>de-x-foo cel-gaulish>xtg \
            und-Latn-419>und-Latn-419 sl-rozaj-biske-1994>sl-1994-biske-rozaj es-u-ca>es-u-ca \
            es-u-attr2-attr1-ca-true-nu-latn>es-u-attr1-attr2-ca-nu-latn en-u-kn-true>en-u-kn \
            de-t-en-us-t0-foo>de-t-en-us-t0-foo aa-DD>aa-DE mo>ro sh>sr-Latn hy-arevela>hy \
            ja-latn-hepburn-heploc>ja-Latn-alalc97 und-840>und-US en-1234>en-1234 en-abcde>en-abcde abcde>abcde \
            es-u-ca-islamicc-tz-usnavajo-rg-gbeng>es-u-ca-islamic-civil-rg-gbeng-tz-usden \
            en-u-ca-ethiopic-amete-alem>en-u-ca-ethioaa hy-arevmda>hyw sgn-GR>gss sgn-us>ase ru-SU>ru-RU \
            en-a-foo-0-bar-x-y>en-0-bar-a-foo-x-y es-u-kf-yes>es-u-kf es-u-ca-gregory-ca-buddhist>es-u-ca-gregory \
            sr-YU>sr-RS en-NT>en-SA de-t-m0-true>de-t-m0-true es-u-nu-latn-foo-bar>es-u-nu-latn-foo-bar aar>aa eng>en \
            en-u-ks-primary>en-u-ks-level1 en-u-ms-imperial>en-u-ms-uksystem tl>fil cmn>zh bh>bh ccq>rki \
            de-t-iw-heploc>de-t-he-alalc97 en-polytoni>en-polyton es-AN>es-CW und>und \
            EN-u-VA-POSIX-ca-GREGORY>en-u-ca-gregory-va-posix \
            zh-min-nan> en-u-hc-h12-ca-gregorian> x-foo> no-bok> i-klingon> en-GB-oed> en-a-bbb-u-ca-gregory-a-ccc> \
            es-u-nu-latn-u-ca-gregory> es-u> 1994> es-419-419> abcd> en-> > en_US> de-1901-1901> de-t-en-t-es> en-x> a-DE> \
            en-Latn-Latn> en-latn-u-> en--us> root>";
        for case in cases.split_whitespace() {
            let (input, expected) = case.split_once('>').expect("el caso lleva «>»");
            let got = LanguageTag::parse(input).map(|t| t.to_string()).unwrap_or_default();
            assert_eq!(got, expected, "{input}");
        }
    }

    #[test]
    fn cualquier_texto_se_acepta_o_se_rechaza_sin_romper_nada() {
        faro_base::rng::check("etiquetas al azar", 3000, |rng| {
            let pieces =
                ["es", "u", "t", "x", "CO", "Latn", "nu", "m0", "true", "1994", "rozaj", "", "ñ", "sgn", "a", "419"];
            let text = (0..rng.below(9)).map(|_| *rng.pick(&pieces)).collect::<Vec<_>>().join("-");
            if let Ok(tag) = LanguageTag::parse(&text) {
                let again = LanguageTag::parse(&tag.to_string()).expect("lo canónico es válido");
                assert_eq!(again, tag, "{text}");
            }
        });
    }
}
