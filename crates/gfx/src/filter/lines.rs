//! Efectos que se calculan por separado en horizontal y en vertical.
//!
//! Las líneas se procesan por grupos, con un byte de cada una en cada carril de un registro. Para no escribir dos veces cada
//! efecto, el grupo se copia primero a una memoria donde sus posiciones van seguidas, vengan de filas o de columnas.

use faro_base::Rect;

use super::zone::{Zone, ZoneRef};

/// Bytes de varias filas que avanzan a la vez en horizontal: un registro vectorial.
const TALL: usize = 16;

/// Bytes de una fila que avanzan a la vez en vertical: una línea de caché.
const WIDE: usize = 64;

/// Un efecto a lo largo de una línea.
pub(super) trait LineFilter {
    /// Calcula las posiciones de `output`, que empieza `shift` posiciones después que `input` (o antes, si es negativo). Lo
    /// que no está en `input` vale cero.
    fn apply<const N: usize>(&self, input: &[[u8; N]], output: &mut [[u8; N]], shift: isize);
}

/// Aplica un efecto a las filas de una zona y da las columnas de `to`. Las filas de `to` han de estar en ella.
pub(super) fn along_rows<const C: usize>(filter: &impl LineFilter, from: ZoneRef<'_, C>, to: Rect<i32>) -> Zone<C> {
    let mut out = Zone::new(to);
    let mut input = vec![[0; TALL]; from.rect().width as usize];
    let mut output = vec![[0; TALL]; to.width as usize];
    let rows = (TALL / C) as i32;
    for top in (to.y..to.bottom()).step_by(rows as usize) {
        // Si faltan filas para llenar el registro, sus carriles se calculan igual y no se usan.
        let group = top..(top + rows).min(to.bottom());
        for (lane, y) in group.clone().enumerate() {
            for (cell, p) in input.iter_mut().zip(from.row(y)) {
                cell.as_chunks_mut::<C>().0[lane] = *p;
            }
        }
        filter.apply(&input, &mut output, (to.x - from.rect().x) as isize);
        for (lane, y) in group.enumerate() {
            for (p, cell) in out.span_mut(y, to.x, to.right()).iter_mut().zip(&output) {
                *p = cell.as_chunks::<C>().0[lane];
            }
        }
    }
    out
}

/// Aplica un efecto a las columnas de una zona y da las filas de `to`. Las columnas de `to` han de estar en ella.
pub(super) fn along_columns<const C: usize>(filter: &impl LineFilter, from: ZoneRef<'_, C>, to: Rect<i32>) -> Zone<C> {
    let mut out = Zone::new(to);
    let rows = from.rect();
    let mut input = vec![[0; WIDE]; rows.height as usize];
    let mut output = vec![[0; WIDE]; to.height as usize];
    let columns = (WIDE / C) as i32;
    for left in (to.x..to.right()).step_by(columns as usize) {
        let right = (left + columns).min(to.right());
        let bytes = (right - left) as usize * C;
        for (cell, y) in input.iter_mut().zip(rows.y..rows.bottom()) {
            let line = &from.row(y)[(left - rows.x) as usize..(right - rows.x) as usize];
            cell[..bytes].copy_from_slice(line.as_flattened());
        }
        filter.apply(&input, &mut output, (to.y - rows.y) as isize);
        for (cell, y) in output.iter().zip(to.y..to.bottom()) {
            out.span_mut(y, left, right).as_flattened_mut().copy_from_slice(&cell[..bytes]);
        }
    }
    out
}
