//! Datos de cada elemento del texto: lo que dice Unicode del carácter y lo que dicen las tablas del glifo.

use crate::ucd::{self, Mark};

/// Propiedades del carácter, empaquetadas porque hay una por elemento y se consultan sin parar.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct UnicodeProps {
    flags: u16,
    /// Clase de combinación modificada; en los espacios, cuál es.
    pub class: u8,
}

impl UnicodeProps {
    const MARK: u16 = 1;
    /// La marca ocupa su propio sitio o rodea la letra.
    const SPACING_MARK: u16 = 1 << 1;
    /// No se dibuja si la fuente no hace nada con él.
    const IGNORABLE: u16 = 1 << 2;
    const ZWNJ: u16 = 1 << 3;
    const ZWJ: u16 = 1 << 4;
    /// Invisible, pero las sustituciones sí lo ven: selectores mongoles, etiquetas de banderas y U+034F.
    const HIDDEN: u16 = 1 << 5;
    /// Va en el mismo grafema que el anterior.
    const CONTINUATION: u16 = 1 << 6;
    const SPACE: u16 = 1 << 7;
    /// Es una letra o va dentro de una palabra. Solo se anota en las escrituras que lo consultan.
    const IN_WORD: u16 = 1 << 8;

    pub fn new(c: u32) -> UnicodeProps {
        let mut props = UnicodeProps::default();
        if c < 0x80 {
            props.set(UnicodeProps::SPACE, c == 0x20);
            return props;
        }
        if ucd::is_default_ignorable(c) {
            props.flags |= UnicodeProps::IGNORABLE;
            props.flags |= match c {
                0x200c => UnicodeProps::ZWNJ,
                0x200d => UnicodeProps::ZWJ,
                0x180b..=0x180d | 0x180f | 0xe0020..=0xe007f | 0x34f => UnicodeProps::HIDDEN,
                _ => 0,
            };
        }
        match ucd::mark(c) {
            Some(kind) => {
                props.flags |= UnicodeProps::MARK | UnicodeProps::CONTINUATION;
                props.set(UnicodeProps::SPACING_MARK, kind != Mark::Nonspacing);
                props.class = modified_class(c);
            }
            None => props.set(UnicodeProps::SPACE, ucd::is_space(c)),
        }
        props
    }

    fn set(&mut self, flag: u16, on: bool) {
        self.flags = if on { self.flags | flag } else { self.flags & !flag };
    }

    fn has(self, flag: u16) -> bool {
        self.flags & flag != 0
    }

    pub fn is_mark(self) -> bool {
        self.has(UnicodeProps::MARK)
    }

    pub fn is_nonspacing_mark(self) -> bool {
        self.flags & (UnicodeProps::MARK | UnicodeProps::SPACING_MARK) == UnicodeProps::MARK
    }

    pub fn is_ignorable(self) -> bool {
        self.has(UnicodeProps::IGNORABLE)
    }

    pub fn is_hidden(self) -> bool {
        self.has(UnicodeProps::HIDDEN)
    }

    pub fn is_zwnj(self) -> bool {
        self.has(UnicodeProps::ZWNJ)
    }

    pub fn is_zwj(self) -> bool {
        self.has(UnicodeProps::ZWJ)
    }

    pub fn is_continuation(self) -> bool {
        self.has(UnicodeProps::CONTINUATION)
    }

    pub fn is_space(self) -> bool {
        self.has(UnicodeProps::SPACE)
    }

    pub fn set_continuation(&mut self, on: bool) {
        self.set(UnicodeProps::CONTINUATION, on);
    }

    pub fn set_in_word(&mut self, on: bool) {
        self.set(UnicodeProps::IN_WORD, on);
    }

    pub fn is_in_word(self) -> bool {
        self.has(UnicodeProps::IN_WORD)
    }

    pub fn set_ignorable(&mut self) {
        self.set(UnicodeProps::IGNORABLE, true);
    }

    /// Deja de esconderse: es lo que hace U+034F cuando no ha separado nada.
    pub fn unhide(&mut self) {
        self.set(UnicodeProps::HIDDEN, false);
    }

    /// Una marca que se ha ligado con letras ya no es una marca.
    pub fn set_letter(&mut self) {
        if self.is_nonspacing_mark() {
            self.flags &= !UnicodeProps::MARK;
            self.class = 0;
        }
    }

    /// Anota que se dibuja con el espacio normal por no estar en la fuente. `kind` dice cuál era.
    pub fn set_substitute_space(&mut self, kind: u8) {
        self.class = kind;
    }

    pub fn substitute_space(self) -> Option<u8> {
        Some(self.class).filter(|kind| self.is_space() && *kind != 0)
    }

    /// Clase de combinación, cero si no es una marca.
    pub fn combining_class(self) -> u8 {
        if self.is_mark() { self.class } else { 0 }
    }
}

/// Las clases de combinación que dicen por dónde se engancha una marca.
pub(crate) mod class {
    pub const ATTACHED_BELOW_LEFT: u8 = 200;
    pub const ATTACHED_BELOW: u8 = 202;
    pub const ATTACHED_ABOVE: u8 = 214;
    pub const ATTACHED_ABOVE_RIGHT: u8 = 216;
    pub const BELOW_LEFT: u8 = 218;
    pub const BELOW: u8 = 220;
    pub const BELOW_RIGHT: u8 = 222;
    pub const ABOVE_LEFT: u8 = 228;
    pub const ABOVE: u8 = 230;
    pub const ABOVE_RIGHT: u8 = 232;
    /// Las que abarcan dos letras.
    pub const DOUBLE_BELOW: u8 = 233;
    pub const DOUBLE_ABOVE: u8 = 234;
}

/// Clase de combinación con la que se ordenan las marcas al componer.
///
/// La de Unicode sirve para comparar textos, no para dibujarlos: en hebreo y en árabe pone los puntos en un orden que
/// ninguna fuente espera. Los cambios son los de HarfBuzz, que sigue el manual de SBL para el hebreo.
pub(crate) fn modified_class(c: u32) -> u8 {
    match c {
        // Signos tibetanos y del tai tham que tienen que quedar detrás de los tonos y las vocales.
        0x1a60 | 0x0fc6 => return 254,
        0x0f39 => return 127,
        _ => {}
    }
    match ucd::combining_class(c) {
        class @ 10..=35 => MODIFIED[usize::from(class - 10)],
        // Las marcas de vocal larga del telugu, que tienen que quedar delante de la virama.
        84 => 4,
        91 => 5,
        103 => 3,
        130 => 132,
        132 => 131,
        class => class,
    }
}

/// Clases 10 a 26, hebreas, y 27 a 35, árabes.
const MODIFIED: [u8; 26] =
    [22, 15, 16, 17, 23, 18, 19, 20, 21, 14, 24, 12, 25, 13, 10, 11, 26, 28, 29, 30, 31, 32, 33, 27, 34, 35];

/// Bits de `glyph_props`. Los tres primeros coinciden con las banderas de las reglas que se saltan esos glifos, y la
/// clase de la marca va en el byte alto por la misma razón: comparar es hacer un `&`.
pub(crate) mod glyph {
    pub const BASE: u16 = 0x02;
    pub const LIGATURE: u16 = 0x04;
    pub const MARK: u16 = 0x08;
    /// Lo ha puesto una sustitución.
    pub const SUBSTITUTED: u16 = 0x10;
    /// Es una ligadura.
    pub const LIGATED: u16 = 0x20;
    /// Es una de las partes en que se ha convertido otro glifo.
    pub const MULTIPLIED: u16 = 0x40;
    /// Lo que se conserva al sustituir.
    pub const PRESERVE: u16 = SUBSTITUTED | LIGATED | MULTIPLIED;
}

/// A qué ligadura pertenece un glifo y qué parte de ella es.
///
/// Las marcas de las letras que se ligan guardan sobre cuál iban, para que `GPOS` ponga la tilde de la `i` encima de la
/// `i` de una `fi`. Tres bits de número, uno que dice si es la propia ligadura y cuatro con el número de partes o la
/// parte.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Ligature(u8);

impl Ligature {
    const IS_LIGATURE: u8 = 0x10;

    /// La ligadura número `id`, hecha de `components` letras.
    pub fn whole(id: u8, components: usize) -> Ligature {
        Ligature(id << 5 | Ligature::IS_LIGATURE | components.min(15) as u8)
    }

    /// Lo que va sobre la letra número `component` de la ligadura `id`, contando desde uno.
    pub fn part(id: u8, component: usize) -> Ligature {
        Ligature(id << 5 | component.min(15) as u8)
    }

    /// Número de la ligadura, o cero.
    pub fn id(self) -> u8 {
        self.0 >> 5
    }

    /// Sobre qué letra va. Cero si es la propia ligadura o no hay ninguna.
    pub fn component(self) -> u8 {
        if self.0 & Ligature::IS_LIGATURE != 0 { 0 } else { self.0 & 0x0f }
    }

    /// Cuántas letras tiene, si es una ligadura de `props`; una si no lo es.
    pub fn component_count(self, glyph_props: u16) -> u8 {
        if glyph_props & glyph::LIGATURE != 0 && self.0 & Ligature::IS_LIGATURE != 0 { self.0 & 0x0f } else { 1 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn propiedades() {
        let p = |c: char| UnicodeProps::new(c.into());
        assert!(p(' ').is_space() && p('\u{2003}').is_space() && !p('a').is_space());
        assert!(p('\u{301}').is_nonspacing_mark() && p('\u{301}').is_continuation());
        assert!(p('\u{903}').is_mark() && !p('\u{903}').is_nonspacing_mark());
        assert!(p('\u{ad}').is_ignorable() && !p('\u{ad}').is_mark());
        assert!(p('\u{34f}').is_hidden() && p('\u{34f}').is_mark());
        assert!(p('\u{200d}').is_zwj() && p('\u{200c}').is_zwnj());
    }

    #[test]
    fn el_orden_hebreo_no_es_el_de_unicode() {
        // En el texto el punto de la shin va detrás de la vocal; en las fuentes, delante.
        assert!(modified_class(0x5c1) < modified_class(0x5b8));
        assert!(modified_class(0x651) < modified_class(0x64e), "la shadda árabe va antes que la vocal");
        assert_eq!(modified_class(0x301), 230);
    }

    #[test]
    fn partes_de_una_ligadura() {
        let fi = Ligature::whole(3, 2);
        assert_eq!((fi.id(), fi.component(), fi.component_count(glyph::LIGATURE)), (3, 0, 2));
        assert_eq!(fi.component_count(glyph::BASE), 1);
        let dot = Ligature::part(3, 2);
        assert_eq!((dot.id(), dot.component()), (3, 2));
    }
}
