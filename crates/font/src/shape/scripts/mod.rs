//! Lo que cada escritura hace a su manera.
//!
//! La mayoría no necesita nada: basta con aplicar las reglas de la fuente. Otras preparan antes el texto. Cada una
//! tiene un
//! *compositor* que dice qué características se activan, cómo se normaliza y qué se hace con las marcas.

mod arabic;
pub(super) mod forms;
mod grammar;
mod hangul;
mod hebrew;
mod indic;
mod khmer;
mod myanmar;
mod stretch;
mod syllables;
#[rustfmt::skip]
mod tables;
mod thai;
mod universal;
mod vowels;

use std::ops::Range;

use super::ShapeFont;
use super::buffer::Buffer;
use super::plan::{Builder, Plan};
use crate::{Script, Tag, ucd};

/// Qué compositor se usa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Shaper {
    Default,
    /// Como el corriente, sin tocar las marcas: lo usan las fuentes con tablas de Apple, que ya lo hacen todo.
    Plain,
    Arabic,
    Hebrew,
    Hangul,
    Thai,
    /// Las nueve escrituras de la India más antiguas en Unicode.
    Indic,
    Khmer,
    Myanmar,
    /// El compositor universal, para casi todas las demás que se escriben por sílabas.
    Universal,
}

/// Cómo se componen y descomponen los acentos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Normalization {
    /// Solo se descompone lo que la fuente no tiene.
    None,
    /// Se juntan las marcas con su letra si hay un glifo para el conjunto.
    Composed,
    /// Primero se descompone todo, aunque la fuente tenga el compuesto.
    FullyDecomposed,
}

/// Cuándo se quita el ancho a las marcas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ZeroMarks {
    Never,
    /// Antes de colocarlas.
    Early,
    /// Después.
    Late,
}

/// Lo que un compositor calcula al hacer el plan.
pub(crate) enum Data {
    None,
    Arabic(arabic::ArabicPlan),
    Hangul(hangul::HangulPlan),
    Indic(indic::IndicPlan),
    Khmer(khmer::KhmerPlan),
    Universal(universal::UniversalPlan),
}

/// Sentido en el que se escribe normalmente una escritura.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NativeDirection {
    LeftToRight,
    RightToLeft,
    /// Se usa en los dos.
    Any,
}

impl Shaper {
    /// `found` es el nombre con el que la fuente llama a la escritura en `GSUB`.
    pub fn choose(script: Script, found: Tag) -> Shaper {
        // Una fuente cuyas reglas son para cualquier escritura no espera que nadie le ordene las sílabas.
        let is_generic = found == Tag::new(b"DFLT") || found == Tag::new(b"latn");
        match script {
            Script::ARABIC => Shaper::Arabic,
            Script::SYRIAC if found != Tag::new(b"DFLT") => Shaper::Arabic,
            Script::THAI | Script::LAO => Shaper::Thai,
            Script::HANGUL => Shaper::Hangul,
            Script::HEBREW => Shaper::Hebrew,
            Script::KHMER => Shaper::Khmer,
            // `mymr` es anterior a la norma birmana: las fuentes que lo usan lo hacen todo solas.
            Script::MYANMAR if !is_generic && found != Tag::new(b"mymr") => Shaper::Myanmar,
            // La tercera versión de las normas índicas es la universal: `dev3`.
            _ if !is_generic && indic::covers(script) => {
                if found.last_letter() == b'3' {
                    Shaper::Universal
                } else {
                    Shaper::Indic
                }
            }
            _ if !is_generic && universal::covers(script) => Shaper::Universal,
            _ => Shaper::Default,
        }
    }

    pub fn collect_features(self, b: &mut Builder, script: Script) {
        match self {
            Shaper::Arabic => arabic::collect_features(b, script),
            Shaper::Hangul => hangul::collect_features(b),
            Shaper::Indic => indic::collect_features(b),
            Shaper::Khmer => khmer::collect_features(b),
            Shaper::Myanmar => myanmar::collect_features(b),
            Shaper::Universal => universal::collect_features(b),
            Shaper::Default | Shaper::Plain | Shaper::Hebrew | Shaper::Thai => {}
        }
    }

    /// Cambios sobre lo que ha pedido el autor.
    pub fn override_features(self, b: &mut Builder) {
        match self {
            Shaper::Hangul => hangul::override_features(b),
            Shaper::Indic => indic::override_features(b),
            Shaper::Khmer => khmer::override_features(b),
            _ => {}
        }
    }

    pub fn prepare(self, plan: &Plan) -> Data {
        match self {
            Shaper::Arabic => Data::Arabic(arabic::ArabicPlan::new(plan)),
            Shaper::Hangul => Data::Hangul(hangul::HangulPlan::new(plan)),
            Shaper::Indic => indic::IndicPlan::new(plan).map_or(Data::None, Data::Indic),
            Shaper::Khmer => Data::Khmer(khmer::KhmerPlan::new(plan)),
            Shaper::Universal => Data::Universal(universal::UniversalPlan::new(plan)),
            _ => Data::None,
        }
    }

    /// Solo se usan las reglas de colocación de una fuente si son para esta escritura.
    pub fn required_gpos_script(self) -> Option<Tag> {
        (self == Shaper::Hebrew).then_some(Tag::new(b"hebr"))
    }

    pub fn normalization(self) -> Normalization {
        match self {
            Shaper::Hangul => Normalization::None,
            // Hay vocales con una parte a cada lado de la letra: para moverlas hay que partirlas aunque la fuente las
            // tenga enteras.
            Shaper::Indic | Shaper::Khmer | Shaper::Myanmar | Shaper::Universal => Normalization::FullyDecomposed,
            _ => Normalization::Composed,
        }
    }

    pub fn zero_marks(self) -> ZeroMarks {
        match self {
            // En la India y Camboya hay marcas con ancho: las que se dibujan delante o detrás de la letra.
            Shaper::Plain | Shaper::Hangul | Shaper::Indic | Shaper::Khmer => ZeroMarks::Never,
            Shaper::Myanmar | Shaper::Universal => ZeroMarks::Early,
            _ => ZeroMarks::Late,
        }
    }

    /// Verdadero si coloca las marcas a ojo cuando la fuente no dice dónde van.
    pub fn places_marks(self) -> bool {
        matches!(self, Shaper::Default | Shaper::Arabic | Shaper::Hebrew | Shaper::Hangul)
    }

    /// Verdadero si vale la tabla `kern`, que es anterior a OpenType: solo conoce parejas de letras seguidas.
    pub fn uses_kern_table(self) -> bool {
        matches!(self, Shaper::Default | Shaper::Arabic | Shaper::Hebrew | Shaper::Hangul)
    }

    pub fn preprocess(self, plan: &Plan, font: &ShapeFont, buffer: &mut Buffer) {
        match self {
            Shaper::Thai => thai::preprocess(plan, font, buffer),
            Shaper::Hangul => hangul::preprocess(font, buffer),
            Shaper::Indic | Shaper::Universal => vowels::separate(plan.script, buffer),
            _ => {}
        }
    }

    pub fn decompose(self, c: u32) -> Option<(u32, Option<u32>)> {
        match self {
            Shaper::Indic if indic::keeps_whole(c) => None,
            Shaper::Khmer => khmer::decompose(c),
            _ => ucd::decompose(c),
        }
    }

    pub fn compose(self, plan: &Plan, a: u32, b: u32) -> Option<u32> {
        match self {
            Shaper::Hebrew => ucd::compose(a, b).or_else(|| hebrew::compose(plan, a, b)),
            Shaper::Indic => indic::compose(a, b),
            Shaper::Khmer | Shaper::Universal => syllables::compose(a, b),
            _ => ucd::compose(a, b),
        }
    }

    pub fn reorder_marks(self, buffer: &mut Buffer, marks: Range<usize>) {
        match self {
            Shaper::Arabic => arabic::reorder_marks(buffer, marks),
            Shaper::Hebrew => hebrew::reorder_marks(buffer, marks),
            _ => {}
        }
    }

    pub fn setup_masks(self, plan: &Plan, buffer: &mut Buffer, before: &str, after: &str) {
        match &plan.script_data {
            Data::Arabic(data) => data.setup_masks(plan.script, buffer, before, after),
            Data::Hangul(data) => data.setup_masks(buffer),
            Data::Indic(_) => indic::classify(buffer),
            Data::Khmer(_) => khmer::classify(buffer),
            Data::Universal(data) => data.setup_masks(plan, buffer, before, after),
            Data::None if self == Shaper::Myanmar => myanmar::classify(buffer),
            Data::None => {}
        }
    }

    /// Lo que se hace cuando los glifos ya están colocados y en orden visual.
    pub fn finish(self, plan: &Plan, font: &ShapeFont, buffer: &mut Buffer) {
        if let Data::Arabic(data) = &plan.script_data {
            data.finish(font, buffer);
        }
    }
}

/// Sentido natural de una escritura.
pub(crate) fn native_direction(script: Script) -> NativeDirection {
    const RIGHT_TO_LEFT: [&[u8; 4]; 39] = [
        b"Adlm", b"Arab", b"Armi", b"Avst", b"Chrs", b"Cprt", b"Elym", b"Gara", b"Hatr", b"Hebr", b"Khar", b"Lydi",
        b"Mand", b"Mani", b"Mend", b"Merc", b"Mero", b"Narb", b"Nbat", b"Nkoo", b"Orkh", b"Ougr", b"Palm", b"Phli",
        b"Phlp", b"Phnx", b"Prti", b"Rohg", b"Samr", b"Sarb", b"Sidt", b"Sogd", b"Sogo", b"Syrc", b"Syre", b"Syrj",
        b"Syrn", b"Thaa", b"Yezi",
    ];
    // Estas se han escrito en los dos sentidos.
    const ANY: [&[u8; 4]; 4] = [b"Hung", b"Ital", b"Runr", b"Tfng"];
    let code = script.code();
    if RIGHT_TO_LEFT.contains(&&code) {
        NativeDirection::RightToLeft
    } else if ANY.contains(&&code) {
        NativeDirection::Any
    } else {
        NativeDirection::LeftToRight
    }
}
