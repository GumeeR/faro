//! El texto mientras se compone: primero caracteres y, al final, glifos con su posición.
//!
//! Las sustituciones recorren la lista de izquierda a derecha y van dejando el resultado detrás del cursor. Mientras el
//! resultado no sea más largo que lo ya leído, cabe en la misma lista; solo se usa otra cuando una regla convierte un
//! glifo en varios.

use std::ops::Range;

use super::props::{self, UnicodeProps};
use crate::tables::otl::Digest;

/// Banderas que un glifo lleva en los bits bajos de la máscara; el resto son características.
pub(crate) mod glyph_flag {
    /// Cortar la línea justo antes de este glifo obliga a componer de nuevo los dos trozos.
    pub const UNSAFE_TO_BREAK: u32 = 1;
    /// Cuántos bits ocupan las banderas.
    pub const BITS: u32 = 1;
}

/// Un elemento del texto.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct GlyphInfo {
    /// Un carácter hasta que se consulta la fuente, y un glifo después.
    pub code: u32,
    /// Qué características le afectan, un grupo de bits por cada una.
    pub mask: u32,
    /// Posición en el texto del primer carácter del que viene. Los glifos con el mismo número son inseparables.
    pub cluster: u32,
    pub unicode: UnicodeProps,
    /// Glifo del carácter, mientras `code` todavía es el carácter.
    pub glyph: u16,
    /// Clase de `GDEF` y qué le ha pasado: véase [`props::glyph`].
    pub glyph_props: u16,
    /// Ligadura de la que forma parte: véase [`props::Ligature`].
    pub ligature: props::Ligature,
    /// Sílaba, en las escrituras que se componen por sílabas. Cero en las demás.
    pub syllable: u8,
    /// Dos datos que cada escritura usa a su manera.
    pub category: u8,
    pub position: u8,
}

/// Dónde va un glifo respecto al anterior, en unidades de la fuente y con la y hacia arriba.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct GlyphPosition {
    pub advance: f32,
    pub x: f32,
    pub y: f32,
    /// A cuántos glifos está aquel al que va enganchado: negativo si está antes, cero si a ninguno.
    pub attached_to: i16,
    pub attachment: Attachment,
}

/// Cómo se engancha un glifo a otro.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Attachment {
    #[default]
    None,
    /// Una marca sobre su base.
    Mark,
    /// Una letra cursiva que sigue la altura de la vecina.
    Cursive,
}

#[derive(Default)]
pub(crate) struct Buffer {
    pub info: Vec<GlyphInfo>,
    pub pos: Vec<GlyphPosition>,
    /// Siguiente elemento por leer.
    pub idx: usize,
    /// Cuántos elementos tiene ya el resultado.
    out_len: usize,
    out: Vec<GlyphInfo>,
    /// Verdadero durante una pasada de sustitución; falso si los elementos se cambian en su sitio.
    writing: bool,
    /// Verdadero si el resultado no cabía en `info` y se está escribiendo en `out`.
    detached: bool,
    pub right_to_left: bool,
    /// Último número de ligadura repartido.
    last_ligature: u8,
    /// Operaciones que quedan antes de dar el texto por imposible. Una fuente maliciosa puede multiplicar los glifos en
    /// cada regla.
    budget: i64,
    /// Hasta cuántos elementos puede crecer.
    max_len: usize,
    pub digest: Digest,
}

impl Buffer {
    /// Un texto sin componer.
    pub fn new(right_to_left: bool, info: Vec<GlyphInfo>) -> Buffer {
        let budget = (info.len() as i64).max(64) * 1024;
        // Las fuentes que más parten las letras, las de estilo nastaliq, las dejan en unas cuatro partes.
        let max_len = info.len() * 16 + 1024;
        Buffer { right_to_left, budget, max_len, info, digest: Digest::FULL, ..Buffer::default() }
    }

    pub fn len(&self) -> usize {
        self.info.len()
    }

    pub fn cur(&self) -> &GlyphInfo {
        &self.info[self.idx]
    }

    /// Lo que hay delante del cursor: el resultado si se está sustituyendo, o lo ya recorrido si no.
    pub fn before(&self) -> &[GlyphInfo] {
        if self.detached { &self.out } else { &self.info[..self.before_len()] }
    }

    pub fn before_len(&self) -> usize {
        if self.writing { self.out_len } else { self.idx }
    }

    /// Cuántos elementos hay contando los que faltan por leer.
    pub fn total_len(&self) -> usize {
        self.before_len() + self.info.len() - self.idx
    }

    fn out(&self) -> &[GlyphInfo] {
        if self.detached { &self.out } else { &self.info[..self.out_len] }
    }

    fn out_mut(&mut self) -> &mut [GlyphInfo] {
        if self.detached { &mut self.out } else { &mut self.info[..self.out_len] }
    }

    /// Resta trabajo del presupuesto. Falso si se ha agotado.
    pub fn spend(&mut self, work: usize) -> bool {
        self.budget -= work as i64;
        self.budget > 0
    }

    /// Pide sitio para poner `count` elementos en lugar de uno. Falso si ya son demasiados.
    pub fn grow(&mut self, count: usize) -> bool {
        self.total_len() + count <= self.max_len && self.spend(count)
    }

    /// Empieza una pasada de sustitución.
    pub fn begin_output(&mut self) {
        (self.idx, self.out_len) = (0, 0);
        (self.writing, self.detached) = (true, false);
        self.out.clear();
    }

    /// Acaba la pasada: lo que queda sin leer pasa tal cual y el resultado se vuelve el texto.
    pub fn end_output(&mut self) {
        if self.detached {
            self.out.extend_from_slice(&self.info[self.idx..]);
            std::mem::swap(&mut self.info, &mut self.out);
        } else if self.out_len < self.idx {
            self.info.copy_within(self.idx.., self.out_len);
            self.info.truncate(self.out_len + self.info.len() - self.idx);
        }
        (self.idx, self.out_len) = (0, 0);
        (self.writing, self.detached) = (false, false);
    }

    /// Escribe en el resultado un elemento que no gasta entrada.
    pub fn output_info(&mut self, item: GlyphInfo) {
        if !self.detached {
            if self.out_len < self.idx {
                self.info[self.out_len] = item;
                self.out_len += 1;
                return;
            }
            self.out.clear();
            self.out.extend_from_slice(&self.info[..self.out_len]);
            self.detached = true;
        }
        self.out.push(item);
        self.out_len += 1;
    }

    /// Copia el elemento actual sin cambiarlo.
    pub fn next_glyph(&mut self) {
        if self.detached {
            self.out.push(self.info[self.idx]);
        } else if self.out_len != self.idx {
            self.info[self.out_len] = self.info[self.idx];
        }
        self.out_len += 1;
        self.idx += 1;
    }

    pub fn next_glyphs(&mut self, count: usize) {
        (0..count).for_each(|_| self.next_glyph());
    }

    /// Cambia el código del elemento actual y pasa al siguiente.
    pub fn replace_glyph(&mut self, code: u32) {
        self.info[self.idx].code = code;
        self.next_glyph();
    }

    /// Añade un elemento con otro código y los demás datos del actual (o del último escrito, si no queda ninguno).
    pub fn output_glyph(&mut self, code: u32) {
        let model = self.info.get(self.idx).or(self.out().last()).copied().unwrap_or_default();
        self.output_info(GlyphInfo { code, ..model });
    }

    /// Un elemento del resultado.
    pub fn written(&mut self, i: usize) -> Option<&mut GlyphInfo> {
        self.out_mut().get_mut(i)
    }

    /// Pasa el último elemento de un tramo del resultado al principio.
    pub fn rotate_written(&mut self, range: Range<usize>) {
        self.out_mut()[range].rotate_right(1);
    }

    pub fn drop_last_written(&mut self) {
        self.out_len -= 1;
        self.out.truncate(self.out_len);
    }

    /// El último elemento escrito en el resultado.
    pub fn last_written(&mut self) -> Option<&mut GlyphInfo> {
        self.out_mut().last_mut()
    }

    /// Cambia los `count` elementos siguientes por `codes`, todos con los datos del primero.
    pub fn replace_glyphs(&mut self, count: usize, codes: &[u32]) {
        self.merge_clusters(self.idx, self.idx + count);
        let model = self.info[self.idx];
        // Antes de escribir se da por leída la entrada: así el resultado cabe en su sitio si no es más largo.
        self.idx += count;
        for code in codes {
            self.output_info(GlyphInfo { code: *code, ..model });
        }
    }

    pub fn skip_glyph(&mut self) {
        self.idx += 1;
    }

    /// Quita el elemento actual. Si se queda sin representar parte del texto, su posición pasa a un vecino.
    pub fn delete_glyph(&mut self) {
        let removed = self.info[self.idx];
        let next_same = self.info.get(self.idx + 1).is_some_and(|n| n.cluster == removed.cluster);
        let last_same = self.out().last().is_some_and(|l| l.cluster == removed.cluster);
        if !next_same && !last_same {
            if self.out_len > 0 {
                absorb(self.out_mut(), removed);
            } else if self.idx + 1 < self.info.len() {
                self.merge_clusters(self.idx, self.idx + 2);
            }
        }
        self.skip_glyph();
    }

    /// El grupo del elemento anterior a `end` se queda con el texto de `removed`, que se ha quitado de detrás.
    pub fn absorb_into(&mut self, end: usize, removed: GlyphInfo) {
        absorb(&mut self.info[..end], removed);
    }

    /// Coloca el cursor de modo que delante haya `target` elementos, deshaciendo o avanzando lo que haga falta.
    pub fn move_to(&mut self, target: usize) {
        if !self.writing {
            self.idx = target;
            return;
        }
        while self.out_len < target && self.idx < self.info.len() {
            self.next_glyph();
        }
        if self.out_len > target {
            let count = self.out_len - target;
            // Los elementos vuelven a la entrada. Si no hay hueco delante del cursor, se hace.
            if self.idx < count {
                let missing = count - self.idx;
                self.info.splice(0..0, std::iter::repeat_n(GlyphInfo::default(), missing));
                if !self.detached {
                    // El resultado compartía la lista y ahora está desplazado: pasa a la suya.
                    self.out.clear();
                    self.out.extend_from_slice(&self.info[missing..missing + self.out_len]);
                    self.detached = true;
                }
                self.idx += missing;
            }
            self.idx -= count;
            self.out_len = target;
            if self.detached {
                self.info[self.idx..self.idx + count].copy_from_slice(&self.out[target..target + count]);
                self.out.truncate(target);
            } else {
                self.info.copy_within(target..target + count, self.idx);
            }
        }
    }

    /// Hace inseparables los elementos de `start..end`: todos pasan a la posición del que va primero en el texto.
    pub fn merge_clusters(&mut self, start: usize, end: usize) {
        if end - start < 2 {
            return;
        }
        let (mut start, mut end) = (start, end);
        let cluster = min_cluster(&self.info[start..end], u32::MAX);
        // Si el borde parte un grupo que va a cambiar de número, el resto del grupo va detrás.
        if cluster != self.info[end - 1].cluster {
            while end < self.info.len() && self.info[end - 1].cluster == self.info[end].cluster {
                end += 1;
            }
        }
        let first = self.info[start].cluster;
        if cluster != first {
            while self.idx < start && self.info[start - 1].cluster == first {
                start -= 1;
            }
            if self.idx == start {
                for item in self.out_mut().iter_mut().rev().take_while(|i| i.cluster == first) {
                    set_cluster(item, cluster, 0);
                }
            }
        }
        for item in &mut self.info[start..end] {
            set_cluster(item, cluster, 0);
        }
    }

    /// Como [`merge_clusters`](Self::merge_clusters), con elementos que ya están en el resultado.
    pub fn merge_out_clusters(&mut self, start: usize, end: usize) {
        if end - start < 2 {
            return;
        }
        let (mut start, mut end) = (start, end);
        let out_len = self.out_len;
        let cluster = min_cluster(&self.out()[start..end], u32::MAX);
        let first = self.out()[start].cluster;
        while start > 0 && self.out()[start - 1].cluster == first {
            start -= 1;
        }
        let last = self.out()[end - 1].cluster;
        while end < out_len && self.out()[end].cluster == last {
            end += 1;
        }
        if end == out_len {
            let idx = self.idx;
            for item in self.info[idx..].iter_mut().take_while(|i| i.cluster == last) {
                set_cluster(item, cluster, 0);
            }
        }
        for item in &mut self.out_mut()[start..end] {
            set_cluster(item, cluster, 0);
        }
    }

    /// Ordena unos pocos elementos. Los que se cruzan pasan a ser inseparables.
    pub fn sort_by(&mut self, range: Range<usize>, key: impl Fn(&GlyphInfo) -> u8) {
        for i in range.start + 1..range.end {
            let own = key(&self.info[i]);
            let later = self.info[range.start..i].iter().rev().take_while(|before| key(before) > own).count();
            if later > 0 {
                self.merge_clusters(i - later, i + 1);
                self.info[i - later..=i].rotate_right(1);
            }
        }
    }

    /// Anota que lo que hay en `start..end` se ha compuesto mirándose entre sí, de modo que no se puede cortar por
    /// medio.
    pub fn unsafe_to_break(&mut self, start: usize, end: usize) {
        let end = end.min(self.info.len());
        if end.saturating_sub(start) < 2 {
            return;
        }
        let cluster = min_cluster(&self.info[start..end], u32::MAX);
        mark_unsafe(&mut self.info[start..end], cluster);
    }

    /// Como [`unsafe_to_break`](Self::unsafe_to_break), con `start` contado en lo que hay delante del cursor.
    pub fn unsafe_to_break_around(&mut self, start: usize, end: usize) {
        if !self.writing {
            return self.unsafe_to_break(start, end);
        }
        let (idx, end) = (self.idx, end.min(self.info.len()).max(self.idx));
        let cluster = min_cluster(&self.info[idx..end], u32::MAX);
        let cluster = min_cluster(&self.out()[start..], cluster);
        mark_unsafe(&mut self.out_mut()[start..], cluster);
        mark_unsafe(&mut self.info[idx..end], cluster);
    }

    /// Un número de ligadura nuevo, de 1 a 7. Al dar la vuelta se repiten, pero nunca cerca unos de otros.
    pub fn next_ligature(&mut self) -> u8 {
        self.last_ligature = self.last_ligature % 7 + 1;
        self.last_ligature
    }

    /// Prepara las posiciones, todas a cero.
    pub fn start_positions(&mut self) {
        self.pos.clear();
        self.pos.resize(self.info.len(), GlyphPosition::default());
    }

    /// Da la vuelta al texto entero.
    pub fn reverse(&mut self) {
        self.info.reverse();
        self.pos.reverse();
    }

    /// Da la vuelta al texto conservando el orden dentro de cada grupo que `same` considera uno solo.
    pub fn reverse_groups(&mut self, same: impl Fn(&GlyphInfo, &GlyphInfo) -> bool) {
        let mut start = 0;
        while start < self.info.len() {
            let end = group_end(&self.info, start, &same);
            self.info[start..end].reverse();
            start = end;
        }
        self.info.reverse();
    }

    pub fn update_digest(&mut self) {
        let mut digest = Digest::default();
        self.info.iter().for_each(|i| digest.insert(i.code));
        self.digest = digest;
    }
}

/// Hasta dónde llega el grupo que empieza en `start`: mientras `same` diga que cada elemento va con el siguiente.
pub(crate) fn group_end(info: &[GlyphInfo], start: usize, same: impl Fn(&GlyphInfo, &GlyphInfo) -> bool) -> usize {
    let pairs = info[start..].windows(2);
    start + 1 + pairs.take_while(|pair| same(&pair[0], &pair[1])).count()
}

/// Cambia un elemento de grupo. Si de verdad cambia, hereda si se puede cortar por ahí.
fn set_cluster(item: &mut GlyphInfo, cluster: u32, mask: u32) {
    if item.cluster != cluster {
        item.mask = item.mask & !glyph_flag::UNSAFE_TO_BREAK | mask & glyph_flag::UNSAFE_TO_BREAK;
    }
    item.cluster = cluster;
}

/// Si el grupo del final va después de `cluster` en el texto, pasa a esa posición.
fn absorb(items: &mut [GlyphInfo], removed: GlyphInfo) {
    let Some(last) = items.last().map(|i| i.cluster).filter(|last| removed.cluster < *last) else { return };
    let group = items.iter_mut().rev().take_while(|i| i.cluster == last);
    group.for_each(|i| set_cluster(i, removed.cluster, removed.mask));
}

fn min_cluster(items: &[GlyphInfo], cluster: u32) -> u32 {
    items.iter().fold(cluster, |c, i| c.min(i.cluster))
}

/// Marca todos menos el grupo que va primero en el texto: delante de él sí se puede cortar.
fn mark_unsafe(items: &mut [GlyphInfo], first_cluster: u32) {
    for item in items.iter_mut().filter(|i| i.cluster != first_cluster) {
        item.mask |= glyph_flag::UNSAFE_TO_BREAK;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn buffer(codes: &[u32]) -> Buffer {
        let info = |(i, c): (usize, &u32)| GlyphInfo { code: *c, cluster: i as u32, ..Default::default() };
        Buffer::new(false, codes.iter().enumerate().map(info).collect())
    }

    fn codes(b: &Buffer) -> Vec<(u32, u32)> {
        b.info.iter().map(|i| (i.code, i.cluster)).collect()
    }

    #[test]
    fn sustituir_en_el_sitio_y_creciendo() {
        let mut b = buffer(&[1, 2, 3, 4, 5]);
        b.begin_output();
        b.next_glyph();
        b.replace_glyphs(2, &[9]);
        assert!(!b.detached, "encoger no necesita otra lista");
        b.replace_glyphs(1, &[7, 7, 7]);
        assert!(b.detached);
        b.end_output();
        assert_eq!(codes(&b), [(1, 0), (9, 1), (7, 3), (7, 3), (7, 3), (5, 4)]);
    }

    #[test]
    fn volver_atras_y_avanzar() {
        // Se compara con una lista de verdad partida en dos mitades: lo escrito y lo que falta.
        faro_base::rng::check("cursor", 2000, |rng| {
            let mut b = buffer(&(1..=rng.below(8) as u32 + 1).collect::<Vec<_>>());
            let (mut left, mut right) = (Vec::new(), b.info.iter().map(|i| i.code).collect::<Vec<_>>());
            b.begin_output();
            for step in 0..12 {
                match rng.below(5) {
                    0 | 1 if !right.is_empty() => {
                        b.next_glyph();
                        left.push(right.remove(0));
                    }
                    2 if !right.is_empty() => {
                        let count = rng.below(right.len().min(3)) + 1;
                        let new: Vec<u32> = (0..rng.below(4)).map(|i| 100 * step + i as u32).collect();
                        b.replace_glyphs(count, &new);
                        right.drain(..count);
                        left.extend(new);
                    }
                    3 => {
                        let target = rng.below(left.len() + right.len() + 1);
                        b.move_to(target);
                        let all = [&left[..], &right[..]].concat();
                        (left, right) = (all[..target].to_vec(), all[target..].to_vec());
                    }
                    4 if !right.is_empty() => {
                        b.output_glyph(7);
                        left.push(7);
                    }
                    _ => {}
                }
                assert_eq!(b.out().iter().map(|i| i.code).collect::<Vec<_>>(), left);
                assert_eq!(b.info[b.idx..].iter().map(|i| i.code).collect::<Vec<_>>(), right);
            }
            b.end_output();
            assert_eq!(b.info.iter().map(|i| i.code).collect::<Vec<_>>(), [left, right].concat());
        });
    }

    #[test]
    fn unir_arrastra_los_grupos_partidos() {
        let mut b = buffer(&[1, 2, 3, 4]);
        b.info[2].cluster = 1;
        b.merge_clusters(0, 2);
        assert_eq!(codes(&b), [(1, 0), (2, 0), (3, 0), (4, 3)], "el 3 iba con el 2");
        let mut b = buffer(&[1, 2, 3, 4]);
        b.begin_output();
        b.next_glyphs(2);
        b.info[2].cluster = 1;
        b.merge_out_clusters(0, 2);
        assert_eq!(codes(&b), [(1, 0), (2, 0), (3, 0), (4, 3)]);
    }

    #[test]
    fn borrar_no_pierde_texto() {
        let mut b = buffer(&[1, 2, 3]);
        b.begin_output();
        b.delete_glyph();
        b.end_output();
        assert_eq!(codes(&b), [(2, 0), (3, 2)], "el segundo cubre ahora el primero");
    }

    #[test]
    fn cortes_peligrosos() {
        let mut b = buffer(&[1, 2, 3, 4]);
        b.unsafe_to_break(1, 3);
        let flags: Vec<u32> = b.info.iter().map(|i| i.mask).collect();
        assert_eq!(flags, [0, 0, 1, 0], "delante del primero se puede cortar");
    }
}
