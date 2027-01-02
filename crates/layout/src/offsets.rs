//! Correspondencia entre el texto que se ve y el del documento.

use std::ops::Range;

/// Con qué parte del texto original se corresponde cada parte del que se ve. Las posiciones son bytes.
///
/// No son el mismo texto: los espacios seguidos se juntan, los saltos de línea pasan a ser espacios y `text-transform: uppercase`
/// convierte «ß» en «SS». La selección, el cursor y los rangos de JavaScript hablan del original; los glifos, del que se ve.
///
/// ```
/// use faro_layout::TextOffsets;
///
/// // Del original «a  \n b» se ve «a b».
/// let mut offsets = TextOffsets::default();
/// offsets.push(2, 2); // «a» y el primer espacio
/// offsets.push(0, 3); // lo que se ha juntado con él
/// offsets.push(1, 1); // «b»
/// assert_eq!(offsets.to_source(2), 5);
/// assert_eq!(offsets.to_shown(3), 2);
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextOffsets(Vec<Piece>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Piece {
    shown: u32,
    source: u32,
    shown_len: u32,
    source_len: u32,
}

impl Piece {
    /// Letra por letra: dentro del trozo se puede ir de un lado a otro sumando.
    fn is_literal(self) -> bool {
        self.shown_len == self.source_len
    }
}

impl TextOffsets {
    /// Añade el trozo siguiente: `shown_len` bytes visibles que salen de `source_len` del original. Uno de los dos puede ser cero.
    pub fn push(&mut self, shown_len: u32, source_len: u32) {
        let next = self.0.last().map_or(Piece { shown: 0, source: 0, shown_len, source_len }, |p| Piece {
            shown: p.shown + p.shown_len,
            source: p.source + p.source_len,
            shown_len,
            source_len,
        });
        match self.0.last_mut() {
            Some(last) if last.is_literal() && next.is_literal() => {
                last.shown_len += shown_len;
                last.source_len += source_len;
            }
            _ if shown_len == 0 && source_len == 0 => {}
            _ => self.0.push(next),
        }
    }

    /// Quita del final del texto visible `len` bytes, que tienen que salir tal cual del original. Pasan a ser texto que no se ve.
    pub(crate) fn pop_shown(&mut self, len: u32) {
        let mut hidden = 0;
        // Detrás puede haber texto que ya no se veía.
        while let Some(last) = self.0.pop_if(|p| p.shown_len == 0) {
            hidden += last.source_len;
        }
        let Some(last) = self.0.last_mut().filter(|p| p.is_literal() && p.shown_len >= len) else {
            self.push(0, hidden);
            return;
        };
        last.shown_len -= len;
        last.source_len -= len;
        self.0.pop_if(|p| p.shown_len == 0);
        self.push(0, len + hidden);
    }

    /// Los trozos que se ven, seguidos: dónde está cada uno en el texto visible y de qué parte del original sale.
    pub(crate) fn seen(&self) -> impl Iterator<Item = (Range<usize>, Range<usize>)> {
        let range = |start: u32, len: u32| start as usize..(start + len) as usize;
        self.0
            .iter()
            .filter(|p| p.shown_len > 0)
            .map(move |p| (range(p.shown, p.shown_len), range(p.source, p.source_len)))
    }

    /// Posición en el original de una posición del texto visible. Dentro de un trozo que no es literal, su principio.
    ///
    /// Si en ese punto se ha quitado texto, es la de lo que viene detrás: el cursor delante de una palabra está pegado a ella.
    pub fn to_source(&self, shown: u32) -> u32 {
        let at = self.0.partition_point(|p| p.shown <= shown);
        let Some(p) = at.checked_sub(1).map(|i| self.0[i]) else { return 0 };
        let inside = shown - p.shown;
        if inside >= p.shown_len { p.source + p.source_len } else { p.source + if p.is_literal() { inside } else { 0 } }
    }

    /// Posición en el texto visible de una posición del original. Lo que no se ve está donde se quitó.
    pub fn to_shown(&self, source: u32) -> u32 {
        let at = self.0.partition_point(|p| p.source <= source);
        let Some(p) = at.checked_sub(1).map(|i| self.0[i]) else { return 0 };
        let inside = source - p.source;
        if inside >= p.source_len { p.shown + p.shown_len } else { p.shown + if p.is_literal() { inside } else { 0 } }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sin_cambios_es_la_identidad() {
        let mut o = TextOffsets::default();
        o.push(5, 5);
        o.push(3, 3);
        assert_eq!(o.0.len(), 1, "los trozos literales seguidos se juntan");
        for i in 0..=8 {
            assert_eq!((o.to_source(i), o.to_shown(i)), (i, i));
        }
    }

    #[test]
    fn espacios_quitados_al_principio_en_medio_y_al_final() {
        // Original «··ab···c··» (los puntos son espacios) y visible «ab·c».
        let mut o = TextOffsets::default();
        o.push(0, 2);
        o.push(3, 3);
        o.push(0, 2);
        o.push(1, 1);
        o.push(0, 2);
        assert_eq!((0..=4).map(|i| o.to_source(i)).collect::<Vec<_>>(), [2, 3, 4, 7, 10]);
        assert_eq!((0..=10).map(|i| o.to_shown(i)).collect::<Vec<_>>(), [0, 0, 0, 1, 2, 3, 3, 3, 4, 4, 4]);
    }

    #[test]
    fn letras_que_cambian_de_longitud() {
        // «aßb» (la ß ocupa dos bytes) en mayúsculas es «ASSB», y «ŉ» pasa de dos bytes a tres.
        let mut o = TextOffsets::default();
        o.push(1, 1);
        o.push(2, 2);
        o.push(3, 2);
        o.push(1, 1);
        assert_eq!((0..=7).map(|i| o.to_source(i)).collect::<Vec<_>>(), [0, 1, 2, 3, 3, 3, 5, 6]);
        assert_eq!((0..=6).map(|i| o.to_shown(i)).collect::<Vec<_>>(), [0, 1, 2, 3, 3, 6, 7]);
    }

    #[test]
    fn quitar_el_espacio_del_final() {
        // «ab··» se junta en «ab·», y al acabar la línea ese espacio también sobra.
        let mut o = TextOffsets::default();
        o.push(3, 3);
        o.push(0, 1);
        o.pop_shown(1);
        assert_eq!((0..=2).map(|i| o.to_source(i)).collect::<Vec<_>>(), [0, 1, 4]);
        assert_eq!((0..=4).map(|i| o.to_shown(i)).collect::<Vec<_>>(), [0, 1, 2, 2, 2]);
    }

    #[test]
    fn texto_vacio() {
        assert_eq!((TextOffsets::default().to_source(3), TextOffsets::default().to_shown(3)), (0, 0));
    }
}
