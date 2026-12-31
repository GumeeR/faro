//! Cuentas con rectángulos de píxeles que pueden estar en cualquier sitio.
//!
//! Las coordenadas llegan de fuera: una transformación puede mandar una figura a mil millones de píxeles, y sumarle un
//! margen o restarle otra posición desbordaría un `i32`. Todo lo que se sale del mundo queda aquí en un rectángulo vacío.

use faro_base::{Rect, Sides};

use crate::vector::{ceil_i32, floor_i32};

/// Más allá de estas coordenadas no hay nada. Ninguna superficie llega tan lejos, y la posición y las medidas de cualquier
/// rectángulo que no pase de aquí se pueden sumar y restar sin cuidado.
pub(crate) const FAR: i32 = 1 << 29;

/// El menor rectángulo que contiene unos bordes `[izquierdo, superior, derecho, inferior]`, sin pasar de los del mundo.
pub(crate) fn enclosing([left, top, right, bottom]: [f64; 4]) -> Rect<i32> {
    let near = |v: i32| v.clamp(-FAR, FAR);
    Rect::from_edges(near(floor_i32(left)), near(floor_i32(top)), near(ceil_i32(right)), near(ceil_i32(bottom)))
}

/// Un rectángulo movido.
pub(crate) fn shift(r: Rect<i32>, [dx, dy]: [i32; 2]) -> Rect<i32> {
    within_reach(Rect { x: r.x.saturating_add(dx), y: r.y.saturating_add(dy), ..r })
}

/// Un rectángulo del mundo agrandado por igual a los dos lados de cada eje.
pub(crate) fn grow(r: Rect<i32>, [x, y]: [i32; 2]) -> Rect<i32> {
    outset(r, Sides::new(y, x, y, x))
}

/// Un rectángulo del mundo agrandado por cada lado.
pub(crate) fn outset(r: Rect<i32>, by: Sides<i32>) -> Rect<i32> {
    if r.is_empty() { Rect::default() } else { within_reach(r.outset(by.map(|v| v.min(FAR)))) }
}

/// El mismo rectángulo, o uno vacío si se sale del mundo.
fn within_reach(r: Rect<i32>) -> Rect<i32> {
    let inside = |at: i32, len: i32| at > -FAR && len > 0 && i64::from(at) + i64::from(len) < i64::from(FAR);
    if inside(r.x, r.width) && inside(r.y, r.height) { r } else { Rect::default() }
}

/// Píxeles de un rectángulo.
pub(crate) fn area(r: &Rect<i32>) -> u64 {
    if r.is_empty() { 0 } else { r.width as u64 * r.height as u64 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lo_que_se_sale_del_mundo_queda_vacio() {
        let r = Rect::new(0, 0, 10, 10);
        assert_eq!(shift(r, [-1000, 5]), Rect::new(-1000, 5, 10, 10));
        assert!(shift(r, [i32::MAX, 0]).is_empty());
        assert!(shift(Rect::new(i32::MIN, 0, i32::MAX, 1), [i32::MIN, i32::MIN]).is_empty());
        assert!(grow(Rect::new(FAR - 20, 0, 10, 10), [50, 50]).is_empty());
        assert!(grow(r, [i32::MAX, 0]).is_empty());
        assert_eq!(grow(r, [2, 1]), Rect::new(-2, -1, 14, 12));
        assert!(grow(Rect::new(5, 5, 0, 9), [2, 2]).is_empty(), "lo vacío no crece");
    }

    #[test]
    fn los_bordes_se_redondean_hacia_fuera() {
        assert_eq!(enclosing([-0.5, 1.0, 2.1, 3.0]), Rect::from_edges(-1, 1, 3, 3));
        assert_eq!(enclosing([-1e300, 0.0, 1e300, 1.0]), Rect::from_edges(-FAR, 0, FAR, 1));
    }
}
