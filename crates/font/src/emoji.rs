//! Lo que tiene de particular la fuente de emoji de Apple.
//!
//! A tamaños pequeños sus dibujos miden más que un em, para que se distingan, y a cualquier tamaño bajan de la línea
//! base. Nada de esto está escrito en la fuente: lo hace CoreText con ella, y son medidas tomadas de lo que devuelve.

use crate::synth;

/// Cuántos píxeles mide de lado un emoji a un tamaño de letra.
pub(crate) fn image_size(size: f32) -> f32 {
    if size < 16.0 {
        size * 1.25
    } else if size < 24.0 {
        20.0 + (size - 16.0) / 2.0
    } else {
        size
    }
}

/// Cuántos píxeles baja de la línea base.
pub(crate) fn drop(size: f32) -> f32 {
    if size < 16.0 {
        size / 4.0
    } else if size < 24.0 {
        4.0 - (size - 16.0) / 8.0
    } else {
        size / 8.0
    }
}

/// Lado de la imagen que se dibuja, en píxeles de la pantalla. Es siempre entero. Al torcerla para fingir una cursiva mengua un poco: CoreText
/// quiere que mida lo mismo a lo largo de la inclinación.
pub(crate) fn drawn_size(size: f32, is_oblique: bool) -> f32 {
    let side = image_size(size);
    let side = if is_oblique { side / synth::SLANT.hypot(1.0) } else { side };
    (side + 0.5).floor().max(1.0)
}

/// Lo que baja la imagen que se dibuja: también un número entero, y una mitad sube.
pub(crate) fn drawn_drop(size: f32) -> f32 {
    (drop(size) - 0.5).ceil()
}

/// Por cuánto hay que multiplicar el avance de los emoji. Siempre ocupan un número entero de píxeles.
pub(crate) fn advance_scale(size: f32) -> f32 {
    if size > 0.0 { (image_size(size) + 0.5).floor() / size } else { 1.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn medidas_de_los_emoji() {
        let width = |size: f32| (advance_scale(size) * size).round();
        assert_eq!(
            [10.0, 12.0, 13.0, 16.0, 18.0, 20.0, 24.0, 32.5].map(width),
            [13.0, 15.0, 16.0, 20.0, 21.0, 22.0, 24.0, 33.0]
        );
        assert_eq!(advance_scale(0.0), 1.0);
        // Lo que ocupan de verdad en Chromium.
        let sizes = [10.0, 10.5, 13.0, 18.5, 20.0, 25.5, 28.0, 28.5, 44.0];
        assert_eq!(sizes.map(|size| drawn_size(size, false)), [13.0, 13.0, 16.0, 21.0, 22.0, 26.0, 28.0, 29.0, 44.0]);
        assert_eq!(sizes.map(drawn_drop), [2.0, 3.0, 3.0, 4.0, 3.0, 3.0, 3.0, 4.0, 5.0]);
        assert_eq!(drawn_size(32.0, true), 31.0);
        // La base y la altura de la caja que da CTFontGetBoundingRectsForGlyphs.
        assert_eq!([12.0, 16.0, 18.0, 20.0, 24.0, 160.0].map(drop), [3.0, 4.0, 3.75, 3.5, 3.0, 20.0]);
        assert_eq!([12.0, 16.0, 18.0, 20.0, 24.0, 160.0].map(image_size), [15.0, 20.0, 21.0, 22.0, 24.0, 160.0]);
    }
}
