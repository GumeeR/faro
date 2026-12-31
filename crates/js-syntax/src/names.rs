//! Almacén de nombres: cada nombre distinto se guarda una sola vez.
//!
//! Un guion menciona los mismos nombres miles de veces. Compartirlos ahorra memoria y permite que las tablas de
//! declaraciones usen números pequeños en lugar de textos.

use std::hash::{BuildHasher, RandomState};

use crate::ast::Name;

/// Número de un nombre. Dos nombres iguales tienen el mismo número.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct NameId(u32);

impl NameId {
    pub(crate) fn index(self) -> usize {
        self.0 as usize
    }
}

/// Tabla de dispersión con sondeo lineal.
pub(crate) struct Names {
    /// `(marca, número + 1)`; el número 0 es un hueco. La marca evita casi todas las comparaciones de texto.
    slots: Vec<(u32, u32)>,
    entries: Vec<Name>,
    /// Distinta en cada análisis: sin ella, una página podría escoger miles de nombres que cayeran en el mismo hueco.
    seed: u64,
}

impl Names {
    pub(crate) fn new() -> Names {
        Names { slots: vec![(0, 0); 256], entries: Vec::new(), seed: RandomState::new().hash_one(0u8) }
    }

    /// Texto de un nombre.
    pub(crate) fn get(&self, id: NameId) -> &Name {
        &self.entries[id.index()]
    }

    /// Número de un nombre, que se guarda si es la primera vez que aparece.
    pub(crate) fn intern(&mut self, text: &str) -> NameId {
        let hash = self.hash(text.as_bytes());
        let (tag, mask) = ((hash >> 32) as u32, self.slots.len() - 1);
        let mut at = hash as usize & mask;
        loop {
            let (slot_tag, number) = self.slots[at];
            if number == 0 {
                break;
            }
            if slot_tag == tag && *self.entries[number as usize - 1] == *text {
                return NameId(number - 1);
            }
            at = (at + 1) & mask;
        }
        self.entries.push(Name::from(text));
        self.slots[at] = (tag, self.entries.len() as u32);
        if self.entries.len() * 2 > self.slots.len() {
            self.grow();
        }
        NameId(self.entries.len() as u32 - 1)
    }

    fn grow(&mut self) {
        let mask = self.slots.len() * 4 - 1;
        let mut slots = vec![(0, 0); mask + 1];
        for (i, name) in self.entries.iter().enumerate() {
            let hash = self.hash(name.as_bytes());
            let mut at = hash as usize & mask;
            while slots[at].1 != 0 {
                at = (at + 1) & mask;
            }
            slots[at] = ((hash >> 32) as u32, i as u32 + 1);
        }
        self.slots = slots;
    }

    /// Mezcla ocho bytes por paso con un producto de 128 bits, como wyhash: es rápida con textos cortos y depende de la
    /// semilla en todos sus bits.
    #[inline]
    fn hash(&self, bytes: &[u8]) -> u64 {
        let mut state = self.seed ^ bytes.len() as u64;
        let (words, rest) = bytes.as_chunks::<8>();
        for word in words {
            state = fold(state ^ u64::from_le_bytes(*word), 0x9e37_79b9_7f4a_7c15);
        }
        let tail = rest.iter().fold(0, |tail, &byte| tail << 8 | u64::from(byte));
        fold(state ^ tail, 0xbf58_476d_1ce4_e5b9)
    }
}

#[inline]
fn fold(a: u64, b: u64) -> u64 {
    let product = u128::from(a) * u128::from(b);
    product as u64 ^ (product >> 64) as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comparte_los_repetidos_y_distingue_los_demas() {
        let mut names = Names::new();
        let ids: Vec<NameId> = (0..5000).map(|i| names.intern(&format!("nombre{i}"))).collect();
        for (i, &id) in ids.iter().enumerate() {
            assert_eq!(names.intern(&format!("nombre{i}")), id);
            assert_eq!(**names.get(id), format!("nombre{i}"));
        }
        assert_eq!(names.entries.len(), 5000, "los repetidos no ocupan sitio");
    }

    #[test]
    fn el_vacio_y_los_largos_tambien_valen() {
        let mut names = Names::new();
        let texts = ["", "a", "ab", "abcdefg", "abcdefgh", "abcdefghi", "áéíóú", &"x".repeat(1000)];
        let ids: Vec<NameId> = texts.iter().map(|t| names.intern(t)).collect();
        for (text, id) in texts.iter().zip(ids) {
            assert_eq!(&**names.get(id), *text);
        }
    }
}
