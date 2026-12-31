//! Lo común a las escrituras que se componen sílaba a sílaba.
//!
//! En ellas el orden en que se escriben los signos no es el orden en que se ven: en `कि` la vocal se teclea detrás de
//! la consonante y se dibuja delante. Una fuente no puede cambiar nada de sitio, así que lo hace quien compone,
//! siguiendo una norma para cada familia de escrituras ([`indic`](super::indic), [`khmer`](super::khmer),
//! [`myanmar`](super::myanmar) y [`universal`](super::universal)). Todas empiezan igual: se da a cada carácter una
//! clase, se busca dónde empieza y acaba cada sílaba con una [gramática](super::grammar) y, si a alguna le falta la
//! letra que lleva los signos, se le pone un círculo de puntos.

use std::ops::Range;

use super::grammar::Grammar;
use super::tables;
use crate::shape::ShapeFont;
use crate::shape::buffer::{Buffer, GlyphInfo};
use crate::shape::plan::Plan;
use crate::ucd;

/// Declara las clases de una norma, con sus nombres para poder usarlos en la gramática.
macro_rules! classes {
    ($(#[$doc:meta])* $name:ident { $($(#[$variant_doc:meta])* $variant:ident),* $(,)? }) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        #[repr(u8)]
        #[expect(clippy::upper_case_acronyms, reason = "son las siglas de la gramática")]
        pub(super) enum $name { $($(#[$variant_doc])* $variant),* }

        impl $name {
            /// Los nombres de todas, por orden de número.
            pub const NAMES: &[&str] = &[$(stringify!($variant)),*];

            /// Un conjunto de clases, con un bit para cada una.
            pub const fn set(classes: &[$name]) -> u64 {
                let (mut set, mut i) = (0, 0);
                while i < classes.len() {
                    set |= 1 << classes[i] as u8;
                    i += 1;
                }
                set
            }
        }
    };
}
pub(super) use classes;

classes! {
    /// Clases de letra de las escrituras índicas, el jemer y el birmano, que comparten la tabla.
    Class {
        /// Lo que no forma sílabas.
        X,
        /// Consonante.
        C,
        /// Vocal que va sola, con su propia letra.
        V,
        /// Punto que modifica la consonante, y en birmano el de abajo.
        N,
        /// Signo que quita la vocal a una consonante y la une con la siguiente.
        H,
        ZWNJ,
        ZWJ,
        /// Vocal que se escribe alrededor de la consonante.
        M,
        /// Signo de nasalización o de aspiración, al final de la sílaba.
        SM,
        /// Las cifras pequeñas que hacen lo mismo en las transcripciones. A diferencia de los demás signos, pueden ir
        /// solas.
        SMPst,
        /// Acento védico.
        A,
        /// Cifra, raya o espacio que hace de consonante para enseñar un signo.
        Placeholder,
        /// El círculo de puntos, U+25CC.
        Circle,
        /// Signo que cambia el registro.
        RS,
        /// Vocal que puede ir detrás del signo de nasalización.
        MPst,
        /// Una `r` inicial que ya viene con forma de signo.
        Repha,
        /// La letra `r`.
        Ra,
        /// Consonante intermedia.
        CM,
        Symbol,
        /// Consonante que lleva otra encima.
        CS,
        /// Vocales del jemer y del birmano, según el lado en que se dibujan.
        VAbv,
        VBlw,
        VPre,
        VPst,
        /// Signos del jemer.
        Robatic,
        Xgroup,
        Ygroup,
        /// Signos del birmano: el que quita la vocal, las consonantes intermedias, los tonos y los selectores de
        /// variante.
        As,
        MH,
        ML,
        MR,
        MW,
        MY,
        PT,
        VS,
    }
}

/// Dónde va cada signo dentro de la sílaba, de izquierda a derecha.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub(super) enum Place {
    Start,
    /// La `r` inicial que se convertirá en un signo sobre otra letra.
    Reph,
    /// Vocal que se dibuja a la izquierda de todo.
    LeftVowel,
    BeforeBase,
    /// La consonante principal, la que lleva la vocal.
    Base,
    AfterMain,
    BeforeBelow,
    Below,
    AfterBelow,
    BeforePost,
    Post,
    AfterPost,
    /// Nasalización y acentos: lo último.
    Modifier,
    End,
}

/// Clase y sitio de un carácter en las escrituras que comparten tabla.
pub(super) fn class_and_place(c: u32) -> (Class, Place) {
    let after = tables::INDIC.partition_point(|(first, ..)| *first <= c);
    let found = after.checked_sub(1).map(|i| &tables::INDIC[i]).filter(|(_, last, ..)| c <= *last);
    found.map_or((Class::X, Place::End), |(_, _, class, place)| (*class, *place))
}

/// Pone a cada elemento el número de su sílaba, en los cuatro bits altos, y su tipo en los bajos. Los elementos de
/// `items` son (posición, clase) y pueden saltarse posiciones, que quedan en la sílaba en curso.
pub(super) fn mark_syllables(buffer: &mut Buffer, grammar: &Grammar, items: &[(usize, u8)]) {
    let mut serial = 1;
    let mut from = 0;
    while from < items.len() {
        // Todas las gramáticas aceptan cualquier letra suelta.
        let (kind, count) = grammar.longest(items[from..].iter().map(|(_, class)| *class)).unwrap_or((0, 1));
        let end = items.get(from + count).map_or(buffer.len(), |(i, _)| *i);
        buffer.info[items[from].0..end].iter_mut().for_each(|info| info.syllable = serial << 4 | kind);
        serial = serial % 15 + 1;
        from += count;
    }
    for syllable in syllables(buffer) {
        buffer.unsafe_to_break(syllable.start, syllable.end);
    }
}

/// Como [`mark_syllables`], con todos los elementos y las clases que tienen apuntadas.
pub(super) fn mark_all_syllables(buffer: &mut Buffer, grammar: &Grammar) {
    let items: Vec<_> = buffer.info.iter().map(|info| info.category).enumerate().collect();
    mark_syllables(buffer, grammar, &items);
}

/// Los tramos de cada sílaba.
pub(super) fn syllables(buffer: &Buffer) -> Vec<Range<usize>> {
    let mut start = 0;
    let ranges = buffer.info.chunk_by(|a, b| a.syllable == b.syllable).map(|syllable| {
        start += syllable.len();
        start - syllable.len()..start
    });
    ranges.collect()
}

/// Tipo de la sílaba de un elemento.
pub(super) fn kind(info: &GlyphInfo) -> u8 {
    info.syllable & 0x0f
}

/// Se olvida de las sílabas, para que las reglas que quedan puedan mirar más allá de la suya.
pub(super) fn clear_syllables(_: &Plan, _: &ShapeFont, buffer: &mut Buffer) {
    buffer.info.iter_mut().for_each(|info| info.syllable = 0);
}

/// Pone un círculo de puntos en las sílabas de tipo `broken`, que tienen signos pero no una letra que los lleve. Va
/// delante de todo salvo de los elementos de clase `repha`.
pub(super) fn insert_circles(
    font: &ShapeFont,
    buffer: &mut Buffer,
    broken: u8,
    circle: (u8, Place),
    repha: Option<u8>,
) {
    if !buffer.info.iter().any(|info| kind(info) == broken) {
        return;
    }
    let Some(glyph) = font.glyph(0x25cc) else { return };
    buffer.begin_output();
    // HarfBuzz compara con la última incompleta en vez de con la anterior y, como los números se repiten cada quince
    // sílabas, se salta alguna.
    let mut previous = 0;
    while buffer.idx < buffer.len() {
        let GlyphInfo { syllable, cluster, mask, .. } = *buffer.cur();
        let is_start = syllable != std::mem::replace(&mut previous, syllable);
        if !is_start || kind(buffer.cur()) != broken {
            buffer.next_glyph();
            continue;
        }
        while buffer.info.get(buffer.idx).is_some_and(|info| info.syllable == syllable && Some(info.category) == repha)
        {
            buffer.next_glyph();
        }
        let (category, position) = (circle.0, circle.1 as u8);
        buffer.output_info(GlyphInfo {
            code: glyph.into(),
            cluster,
            mask,
            syllable,
            category,
            position,
            ..GlyphInfo::default()
        });
    }
    buffer.end_output();
}

/// Junta una letra con su marca, pero nunca dos marcas: las vocales que se dibujan a los dos lados de la letra tienen
/// que seguir partidas.
pub(super) fn compose(a: u32, b: u32) -> Option<u32> {
    if ucd::mark(a).is_some() { None } else { ucd::compose(a, b) }
}
