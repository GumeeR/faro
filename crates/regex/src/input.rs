//! El texto en el que se busca, en cualquiera de las dos formas en que lo guarda el motor de JavaScript.

/// Texto en unidades UTF-16. Lo son tanto `&[u16]` como `&[u8]`, que es Latin-1: ahí cada byte es una unidad por debajo de U+0100.
pub trait Text: Copy {
    /// Cuántas unidades tiene.
    fn len(self) -> usize;

    /// Si no tiene ninguna.
    fn is_empty(self) -> bool {
        self.len() == 0
    }

    /// La unidad que hay en `at`, que tiene que ser menor que la longitud.
    fn unit(self, at: usize) -> u16;

    /// Dónde está la primera `unit` a partir de `from`.
    fn find(self, unit: u16, from: usize) -> Option<usize>;

    /// Si a partir de `at` están estas unidades.
    fn has(self, units: &[u16], at: usize) -> bool;
}

/// Busca por bloques: el compilador compara así dieciséis elementos a la vez, y casi ningún bloque tiene lo que se busca.
fn find_in_blocks<T: Copy + PartialEq>(items: &[T], wanted: T) -> Option<usize> {
    const BLOCK: usize = 16;
    let (blocks, rest) = items.as_chunks::<BLOCK>();
    for (i, block) in blocks.iter().enumerate() {
        if block.iter().fold(false, |found, &item| found | (item == wanted)) {
            return block.iter().position(|&item| item == wanted).map(|at| i * BLOCK + at);
        }
    }
    rest.iter().position(|&item| item == wanted).map(|at| items.len() - rest.len() + at)
}

impl Text for &[u16] {
    #[inline]
    fn len(self) -> usize {
        <[u16]>::len(self)
    }

    #[inline]
    fn unit(self, at: usize) -> u16 {
        self[at]
    }

    fn find(self, unit: u16, from: usize) -> Option<usize> {
        find_in_blocks(self.get(from..)?, unit).map(|at| from + at)
    }

    #[inline]
    fn has(self, units: &[u16], at: usize) -> bool {
        self.get(at..at + units.len()).is_some_and(|part| part == units)
    }
}

impl Text for &[u8] {
    #[inline]
    fn len(self) -> usize {
        <[u8]>::len(self)
    }

    #[inline]
    fn unit(self, at: usize) -> u16 {
        self[at].into()
    }

    fn find(self, unit: u16, from: usize) -> Option<usize> {
        find_in_blocks(self.get(from..)?, u8::try_from(unit).ok()?).map(|at| from + at)
    }

    #[inline]
    fn has(self, units: &[u16], at: usize) -> bool {
        self.get(at..at + units.len()).is_some_and(|part| part.iter().zip(units).all(|(&a, &b)| u16::from(a) == b))
    }
}
