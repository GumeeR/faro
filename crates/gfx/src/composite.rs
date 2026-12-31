//! Los bucles interiores: pintar un tramo de fila con una cobertura.
//!
//! `source-over` es casi todo lo que dibuja una página, así que tiene un bucle para cada combinación de fuente y
//! cobertura. Los demás modos pasan por uno general.

use crate::blend::BlendMode;
use crate::coverage::Cover;
use crate::pixel::{CLEAR, Pixel, div255, mul255, put_over, scale};

/// Píxeles que se preparan de una vez. Caben en la caché de primer nivel junto con el destino.
pub(crate) const CHUNK: usize = 256;

/// Lo que se pinta en un tramo.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Source<'a> {
    /// El mismo color en todos los píxeles.
    Color(Pixel),
    /// Uno por píxel.
    Pixels(&'a [Pixel]),
}

/// Pinta un tramo. La cobertura atenúa la fuente, que en los modos acotados equivale a mezclar el resultado con el fondo.
pub(crate) fn paint(mode: BlendMode, dst: &mut [Pixel], src: Source<'_>, cover: Cover<'_>) {
    if mode == BlendMode::SourceOver {
        return match (src, cover) {
            (Source::Color(color), Cover::Solid(alpha)) => fill(dst, color, alpha),
            (Source::Color(color), Cover::Bytes(bytes)) => fill_mask(dst, color, bytes),
            (Source::Pixels(src), Cover::Solid(255)) => cover_row(dst, src),
            (Source::Pixels(src), Cover::Solid(alpha)) => cover_row_scaled(dst, src, |_| alpha),
            (Source::Pixels(src), Cover::Bytes(bytes)) => cover_row_scaled(dst, src, |i| bytes[i]),
        };
    }
    let mut buffer = [CLEAR; CHUNK];
    for (n, dst) in dst.chunks_mut(CHUNK).enumerate() {
        let (at, len) = (n * CHUNK, dst.len());
        let buffer = &mut buffer[..len];
        match src {
            Source::Color(color) => buffer.fill(color),
            Source::Pixels(src) => buffer.copy_from_slice(&src[at..at + len]),
        }
        attenuate(buffer, cover.slice(at, len));
        mode.blend(dst, buffer);
    }
}

/// Pinta un tramo en uno de los modos que afectan a todo el recorte. `shape` es la cobertura de la figura y `clip` la del
/// recorte: la primera atenúa la fuente y la segunda decide cuánto del resultado se ve.
pub(crate) fn paint_unbounded(mode: BlendMode, dst: &mut [Pixel], src: Source<'_>, shape: Cover<'_>, clip: Cover<'_>) {
    let mut result = [CLEAR; CHUNK];
    let mut buffer = [CLEAR; CHUNK];
    for (n, dst) in dst.chunks_mut(CHUNK).enumerate() {
        let (at, len) = (n * CHUNK, dst.len());
        let (result, buffer) = (&mut result[..len], &mut buffer[..len]);
        match src {
            Source::Color(color) => buffer.fill(color),
            Source::Pixels(src) => buffer.copy_from_slice(&src[at..at + len]),
        }
        attenuate(buffer, shape.slice(at, len));
        result.copy_from_slice(dst);
        mode.blend(result, buffer);
        match clip.slice(at, len) {
            Cover::Solid(alpha) => lerp(dst, result, |_| alpha),
            Cover::Bytes(bytes) => lerp(dst, result, |i| bytes[i]),
        }
    }
}

/// Multiplica una fila de píxeles por su cobertura.
fn attenuate(pixels: &mut [Pixel], cover: Cover<'_>) {
    match cover {
        Cover::Solid(255) => {}
        Cover::Solid(alpha) => pixels.as_flattened_mut().iter_mut().for_each(|v| *v = mul255(*v, alpha)),
        Cover::Bytes(bytes) => pixels.iter_mut().zip(bytes).for_each(|(p, &m)| *p = scale(*p, m)),
    }
}

fn lerp(dst: &mut [Pixel], to: &[Pixel], alpha: impl Fn(usize) -> u8) {
    for (i, (d, t)) in dst.iter_mut().zip(to).enumerate() {
        let k = u16::from(alpha(i));
        for c in 0..4 {
            d[c] = div255(u16::from(t[c]) * k + u16::from(d[c]) * (255 - k));
        }
    }
}

/// Un color con la misma cobertura en todos los píxeles. Redondea igual que [`fill_mask`]: un tramo puede llegar por un
/// camino o por el otro según dónde lo corte la baldosa.
fn fill(dst: &mut [Pixel], color: Pixel, cover: u8) {
    if color[3] == 255 {
        match cover {
            255 => dst.fill(color),
            0 => {}
            _ => add(dst, color.map(|c| u16::from(c) * u16::from(cover)), 255 - cover),
        }
    } else {
        let color = scale(color, cover);
        if color[3] > 0 {
            add(dst, color.map(|c| u16::from(c) * 255), 255 - color[3]);
        }
    }
}

/// `(color + destino·inverse) / 255` en todos los píxeles.
fn add(dst: &mut [Pixel], color: [u16; 4], inverse: u8) {
    // De cuatro en cuatro píxeles: con el color repetido, el bucle no necesita saber en qué canal está.
    let pattern: [u16; 16] = std::array::from_fn(|i| color[i % 4]);
    let inverse = u16::from(inverse);
    let (blocks, rest) = dst.as_flattened_mut().as_chunks_mut::<16>();
    for block in blocks {
        for i in 0..16 {
            block[i] = div255(pattern[i] + u16::from(block[i]) * inverse);
        }
    }
    for (d, c) in rest.iter_mut().zip(pattern) {
        *d = div255(c + u16::from(*d) * inverse);
    }
}

/// Un color a través de una máscara: el bucle del texto.
pub(crate) fn fill_mask(dst: &mut [Pixel], color: Pixel, mask: &[u8]) {
    let (blocks, rest) = dst.as_chunks_mut::<8>();
    let (masks, last) = mask.as_chunks::<8>();
    if color[3] == 255 {
        for (block, mask) in blocks.iter_mut().zip(masks) {
            mix_opaque(block, color, mask);
        }
        mix_opaque(rest, color, last);
    } else {
        for (block, mask) in blocks.iter_mut().zip(masks) {
            mix_translucent(block, color, mask);
        }
        mix_translucent(rest, color, last);
    }
}

#[inline(always)]
fn mix_opaque(dst: &mut [Pixel], color: Pixel, mask: &[u8]) {
    for (d, &m) in dst.iter_mut().zip(mask) {
        let m = u16::from(m);
        for c in 0..4 {
            d[c] = div255(u16::from(color[c]) * m + u16::from(d[c]) * (255 - m));
        }
    }
}

#[inline(always)]
fn mix_translucent(dst: &mut [Pixel], color: Pixel, mask: &[u8]) {
    for (d, &m) in dst.iter_mut().zip(mask) {
        put_over(d, scale(color, m));
    }
}

/// Una fila sobre otra.
fn cover_row(dst: &mut [Pixel], src: &[Pixel]) {
    for (d, s) in dst.iter_mut().zip(src) {
        put_over(d, *s);
    }
}

/// Una fila, atenuada píxel a píxel, sobre otra.
#[inline(always)]
fn cover_row_scaled(dst: &mut [Pixel], src: &[Pixel], alpha: impl Fn(usize) -> u8) {
    for (i, (d, s)) in dst.iter_mut().zip(src).enumerate() {
        put_over(d, scale(*s, alpha(i)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pixel::premultiply;
    use faro_base::Rng;

    fn pixels(rng: &mut Rng, n: usize) -> Vec<Pixel> {
        (0..n).map(|_| premultiply(std::array::from_fn(|_| rng.below(256) as u8))).collect()
    }

    fn painted(mode: BlendMode, below: &[Pixel], src: Source<'_>, cover: Cover<'_>) -> Vec<Pixel> {
        let mut out = below.to_vec();
        paint(mode, &mut out, src, cover);
        out
    }

    #[test]
    fn la_cobertura_junta_y_la_suelta_redondean_igual() {
        // Un mismo tramo puede llegar de una forma o de la otra según dónde lo corte la baldosa.
        faro_base::rng::check("coberturas", 300, |rng| {
            let n = 1 + rng.below(40);
            let (below, src) = (pixels(rng, n), pixels(rng, n));
            let mut color = src[0];
            if rng.chance(0.3) {
                color[3] = 255;
            }
            let alpha = [0, 1, 128, 254, 255][rng.below(5)];
            let bytes = vec![alpha; n];
            for mode in [BlendMode::SourceOver, BlendMode::Multiply, BlendMode::DestinationOut] {
                for source in [Source::Color(color), Source::Pixels(&src)] {
                    let together = painted(mode, &below, source, Cover::Solid(alpha));
                    let apart = painted(mode, &below, source, Cover::Bytes(&bytes));
                    assert_eq!(together, apart, "{mode:?}, {source:?} con {alpha}");
                }
            }
        });
    }

    #[test]
    fn sin_cobertura_no_cambia_nada() {
        let mut rng = Rng::new(5);
        let (below, src) = (pixels(&mut rng, 600), pixels(&mut rng, 600));
        for mode in [BlendMode::SourceOver, BlendMode::Screen, BlendMode::Xor] {
            assert_eq!(painted(mode, &below, Source::Pixels(&src), Cover::Solid(0)), below, "{mode:?}");
        }
    }

    #[test]
    fn el_recorte_decide_cuanto_se_ve_del_resultado() {
        // `copy` con la figura a medias deja media fuente, y el recorte a medias la mezcla con lo que había.
        let mut out = [[200, 200, 200, 255]];
        paint_unbounded(BlendMode::Copy, &mut out, Source::Color([0, 0, 0, 255]), Cover::Solid(128), Cover::Solid(128));
        assert_eq!(out, [[100, 100, 100, 191]]);
    }

    #[test]
    fn un_pixel_con_mas_color_que_alfa_no_desborda() {
        let wrong = [[255, 255, 255, 0], [255, 200, 9, 100]];
        for cover in [Cover::Solid(255), Cover::Solid(77), Cover::Bytes(&[3, 250])] {
            painted(BlendMode::SourceOver, &wrong, Source::Pixels(&wrong), cover);
        }
    }
}
