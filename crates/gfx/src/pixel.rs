//! Píxeles de 8 bits por canal con el color premultiplicado, y su aritmética.

/// Rojo, verde, azul y alfa, con el color ya multiplicado por el alfa.
pub type Pixel = [u8; 4];

/// Transparente.
pub(crate) const CLEAR: Pixel = [0; 4];

/// `x / 255` redondeado, exacto para cualquier producto de dos bytes. Son sumas y desplazamientos para que el compilador
/// pueda hacer ocho a la vez: ningún procesador divide vectores de enteros.
#[inline(always)]
pub(crate) fn div255(x: u16) -> u8 {
    let t = x + 128;
    ((t + (t >> 8)) >> 8) as u8
}

/// Producto de dos fracciones de 255.
#[inline(always)]
pub(crate) fn mul255(a: u8, b: u8) -> u8 {
    div255(u16::from(a) * u16::from(b))
}

/// Multiplica los cuatro canales.
#[inline(always)]
pub(crate) fn scale(p: Pixel, k: u8) -> Pixel {
    p.map(|v| mul255(v, k))
}

/// Pone un píxel sobre otro: de lo que había queda lo que el de arriba no tapa. La suma no se desborda ni con un píxel mal
/// formado, con más color que alfa, que alguien haya escrito a mano en una superficie.
#[inline(always)]
pub(crate) fn put_over(below: &mut Pixel, above: Pixel) {
    for c in 0..4 {
        below[c] = above[c].saturating_add(mul255(below[c], 255 - above[3]));
    }
}

/// Pone un píxel debajo de otro.
#[inline(always)]
pub(crate) fn put_under(above: &mut Pixel, below: Pixel) {
    let open = 255 - above[3];
    for c in 0..4 {
        above[c] = above[c].saturating_add(mul255(below[c], open));
    }
}

/// Multiplica el color por el alfa.
#[inline(always)]
pub(crate) fn premultiply([r, g, b, a]: Pixel) -> Pixel {
    [mul255(r, a), mul255(g, a), mul255(b, a), a]
}

/// Divide el color por el alfa. Donde el alfa es cero, el color se ha perdido y vuelve como cero.
#[inline(always)]
pub(crate) fn unpremultiply(p: Pixel) -> Pixel {
    let a = u32::from(p[3]);
    if a == 0 {
        return CLEAR;
    }
    let c = |v: u8| ((u32::from(v) * 255 + a / 2) / a).min(255) as u8;
    [c(p[0]), c(p[1]), c(p[2]), p[3]]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dividir_por_255_redondea_bien_todos_los_productos() {
        for a in 0..=255u8 {
            for b in 0..=255u8 {
                let exact = (f64::from(a) * f64::from(b) / 255.0).round() as u8;
                assert_eq!(mul255(a, b), exact, "{a}·{b}");
            }
        }
    }

    #[test]
    fn premultiplicar_y_deshacerlo_conserva_lo_que_puede() {
        for a in 1..=255u8 {
            for c in 0..=255u8 {
                let p = premultiply([c, c, c, a]);
                let back = unpremultiply(p)[0];
                assert_eq!(premultiply([back, back, back, a]), p, "ida y vuelta de {c} con alfa {a}");
                if a == 255 {
                    assert_eq!(back, c);
                }
            }
        }
        assert_eq!(unpremultiply([9, 9, 9, 0]), CLEAR);
    }
}
