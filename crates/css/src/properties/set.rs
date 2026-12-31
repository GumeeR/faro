//! Conjunto de propiedades largas.

use super::LonghandId;

/// Palabras de 64 bits que hacen falta para tener un bit por propiedad.
const WORDS: usize = LonghandId::ALL.len().div_ceil(64);

/// Conjunto de propiedades largas, con un bit para cada una.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LonghandSet([u64; WORDS]);

impl LonghandSet {
    /// Añade una. Devuelve si no estaba.
    pub fn insert(&mut self, id: LonghandId) -> bool {
        let (word, bit) = (id as usize / 64, 1 << (id as usize % 64));
        let new = self.0[word] & bit == 0;
        self.0[word] |= bit;
        new
    }

    /// Verdadero si está.
    pub fn contains(&self, id: LonghandId) -> bool {
        self.0[id as usize / 64] & 1 << (id as usize % 64) != 0
    }

    /// Verdadero si no hay ninguna.
    pub fn is_empty(&self) -> bool {
        self.0.iter().all(|word| *word == 0)
    }

    /// Las que hay, en el orden de la tabla.
    pub fn iter(&self) -> impl Iterator<Item = LonghandId> + '_ {
        self.0.iter().enumerate().flat_map(|(i, word)| {
            let mut left = *word;
            std::iter::from_fn(move || {
                let bit = left.trailing_zeros();
                left &= left.wrapping_sub(1);
                (bit < 64).then(|| LonghandId::ALL[i * 64 + bit as usize])
            })
        })
    }
}

impl FromIterator<LonghandId> for LonghandSet {
    fn from_iter<I: IntoIterator<Item = LonghandId>>(ids: I) -> LonghandSet {
        let mut set = LonghandSet::default();
        for id in ids {
            set.insert(id);
        }
        set
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guarda_lo_que_se_mete_y_lo_devuelve_en_orden() {
        let ids = [LonghandId::ALL[LonghandId::ALL.len() - 1], LonghandId::FontFamily, LonghandId::Width];
        let mut set: LonghandSet = ids.into_iter().collect();
        assert!(!set.insert(LonghandId::Width));
        assert!(set.insert(LonghandId::Height));
        assert!(!set.contains(LonghandId::Top));
        let mut sorted = ids.to_vec();
        sorted.push(LonghandId::Height);
        sorted.sort_unstable();
        assert_eq!(set.iter().collect::<Vec<_>>(), sorted);
        assert!(LonghandSet::default().is_empty());
    }
}
