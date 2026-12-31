//! Hebreo: letras con puntos ya compuestas, para las fuentes que no saben colocarlos.

use std::ops::Range;

use crate::shape::buffer::Buffer;
use crate::shape::plan::Plan;
use crate::shape::props::class;

/// Unicode excluye estas letras de la composición, pero las fuentes antiguas solo tienen eso.
pub(super) fn compose(plan: &Plan, a: u32, b: u32) -> Option<u32> {
    /// De álef a tav con daguesh.
    #[rustfmt::skip]
    const DAGESH: [u32; 27] = [
        0xfb30, 0xfb31, 0xfb32, 0xfb33, 0xfb34, 0xfb35, 0xfb36, 0, 0xfb38, 0xfb39, 0xfb3a, 0xfb3b, 0xfb3c, 0, 0xfb3e, 0,
        0xfb40, 0xfb41, 0, 0xfb43, 0xfb44, 0, 0xfb46, 0xfb47, 0xfb48, 0xfb49, 0xfb4a,
    ];
    if plan.one_mask(b"mark") != 0 {
        return None;
    }
    Some(match (a, b) {
        // Hiriq, pátaj, qamats y holam.
        (0x5d9, 0x5b4) => 0xfb1d,
        (0x5f2, 0x5b7) => 0xfb1f,
        (0x5d0, 0x5b7) => 0xfb2e,
        (0x5d0, 0x5b8) => 0xfb2f,
        (0x5d5, 0x5b9) => 0xfb4b,
        // Daguesh.
        (0x5d0..=0x5ea, 0x5bc) => return Some(DAGESH[a as usize - 0x5d0]).filter(|c| *c != 0),
        (0xfb2a, 0x5bc) => 0xfb2c,
        (0xfb2b, 0x5bc) => 0xfb2d,
        // Rafe.
        (0x5d1, 0x5bf) => 0xfb4c,
        (0x5db, 0x5bf) => 0xfb4d,
        (0x5e4, 0x5bf) => 0xfb4e,
        // Puntos de shin y de sin.
        (0x5e9, 0x5c1) => 0xfb2a,
        (0xfb49, 0x5c1) => 0xfb2c,
        (0x5e9, 0x5c2) => 0xfb2b,
        (0xfb49, 0x5c2) => 0xfb2d,
        _ => return None,
    })
}

/// Pátaj o qamats, sheva o hiriq y meteg: el meteg va en medio.
pub(super) fn reorder_marks(buffer: &mut Buffer, marks: Range<usize>) {
    for i in marks.start + 2..marks.end {
        let class_of = |i: usize| buffer.info[i].unicode.combining_class();
        let is_patah_or_qamats = matches!(class_of(i - 2), 20 | 21);
        let is_sheva_or_hiriq = matches!(class_of(i - 1), 22 | 23);
        if is_patah_or_qamats && is_sheva_or_hiriq && matches!(class_of(i), 25 | class::BELOW) {
            buffer.merge_clusters(i - 1, i + 1);
            buffer.info.swap(i - 1, i);
            return;
        }
    }
}
