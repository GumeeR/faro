//! Filtro de antecesores: descarta casi sin trabajo los selectores que piden un antecesor que no está.
//!
//! En una hoja normal, la mayoría de las reglas que se llaman como el elemento (`.menu a`, `.pie a`…) fallan porque ningún antecesor
//! tiene esa clase, y averiguarlo subiendo por el árbol cuesta tanto como su hondura. Con un filtro de Bloom se sabe mirando dos
//! bits: si alguno falta, seguro que no está; si están los dos, hay que comprobarlo.

use super::{Combinator, Element, PseudoElementSelector, Selector, Simple};

const WORDS: usize = 16;

/// Nombres, id y clases de todos los antecesores de un elemento.
///
/// Al bajar por el árbol se obtiene el de los hijos a partir del que recibió el padre. Es tan pequeño que se copia, y así no hay que
/// deshacer nada al volver a subir.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AncestorFilter([u64; WORDS]);

impl AncestorFilter {
    /// El del elemento raíz, que no tiene antecesores.
    pub const EMPTY: AncestorFilter = AncestorFilter([0; WORDS]);
    /// El que no descarta nada, para cuando no se sabe quiénes son los antecesores.
    pub const FULL: AncestorFilter = AncestorFilter([u64::MAX; WORDS]);

    /// El de los hijos de un elemento, a partir del suyo.
    #[must_use]
    pub fn with<E: Element>(&self, element: &E) -> AncestorFilter {
        let mut out = *self;
        out.insert(hash(Kind::Type, element.local_name()));
        if let Some(id) = element.id() {
            out.insert(hash(Kind::Id, id));
        }
        element.each_class(&mut |class| out.insert(hash(Kind::Class, class)));
        out
    }

    fn bits(hash: u32) -> [(usize, u64); 2] {
        [hash, hash >> 16].map(|h| ((h as usize >> 6) % WORDS, 1u64 << (h & 63)))
    }

    fn insert(&mut self, hash: u32) {
        for (word, bit) in AncestorFilter::bits(hash) {
            self.0[word] |= bit;
        }
    }

    /// Falso solo si es seguro que no está.
    fn may_contain(&self, hash: u32) -> bool {
        AncestorFilter::bits(hash).iter().all(|(word, bit)| self.0[*word] & bit != 0)
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Type = 1,
    Id = 2,
    Class = 3,
}

/// Resumen de un nombre (FNV-1a). Siempre en minúsculas: en modo de compatibilidad `.A` y `.a` son la misma clase, y así el filtro
/// vale para los dos modos a cambio de confundirlos de vez en cuando.
fn hash(kind: Kind, name: &str) -> u32 {
    let step = |hash: u32, byte: u8| (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193);
    let hash = name.bytes().fold(step(0x811c_9dc5, kind as u8), |hash, byte| step(hash, byte.to_ascii_lowercase()));
    // Los bits altos de FNV son los mejor mezclados, y aquí se usan todos.
    hash ^ (hash >> 15)
}

/// Lo que un selector exige que haya entre los antecesores. Con unos pocos nombres basta para descartar casi todo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct AncestorHashes([Option<std::num::NonZeroU32>; 3]);

impl AncestorHashes {
    pub fn of(selector: &Selector) -> AncestorHashes {
        let mut out = AncestorHashes::default();
        // `::slotted()` y `::part()` saltan a otro árbol, donde los antecesores son otros.
        let jumps =
            |s: &Simple| matches!(s, Simple::PseudoElement(p) if !matches!(**p, PseudoElementSelector::Named(..)));
        if !selector.subject().simples.iter().any(jumps) {
            out.collect(selector, false);
        }
        out
    }

    fn push(&mut self, hash: u32) {
        if let Some(free) = self.0.iter_mut().find(|slot| slot.is_none()) {
            *free = std::num::NonZeroU32::new(hash);
        }
    }

    /// `is_ancestor` dice si el elemento que describe el selector es un antecesor o el propio elemento.
    fn collect(&mut self, selector: &Selector, is_ancestor: bool) {
        let mut ancestor = is_ancestor;
        for compound in &selector.compounds {
            for simple in &compound.simples {
                match simple {
                    Simple::Id(id) if ancestor => self.push(hash(Kind::Id, id)),
                    Simple::Class(class) if ancestor => self.push(hash(Kind::Class, class)),
                    Simple::Type(selector) if ancestor => {
                        selector.name.iter().for_each(|name| self.push(hash(Kind::Type, name)));
                    }
                    // Con una sola alternativa, lo que pida ella lo pide el selector entero.
                    Simple::Nesting(Some(list)) | Simple::Is(_, list) | Simple::Where(list) => {
                        if let [only] = list.selectors() {
                            self.collect(only, ancestor);
                        }
                    }
                    _ => {}
                }
            }
            // Los hermanos comparten antecesores, pero no lo son ellos mismos.
            ancestor = matches!(compound.combinator, Some(Combinator::Child | Combinator::Descendant));
        }
    }

    /// Falso si es seguro que falta alguno.
    pub fn may_match(&self, filter: &AncestorFilter) -> bool {
        self.0.iter().flatten().all(|hash| filter.may_contain(hash.get()))
    }
}
