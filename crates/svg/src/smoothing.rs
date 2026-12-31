//! El suavizado de letras de macOS.
//!
//! Salvo que la página pida `-webkit-font-smoothing: antialiased`, macOS engorda un poco las letras y, si son claras, además refuerza sus bordes.
//! Aquí se imita con los valores medidos en Chromium: el mismo texto capturado con y sin suavizado, en todos los tamaños y en veinte colores.

use std::sync::OnceLock;

use faro_base::{Affine, Color, Path, PathCmd, Point};
use faro_gfx::Mask;

/// Lo que engorda un trazo, en proporción al tamaño de la letra.
const GROWTH: f32 = 0.0098;

/// Lo que engorda como mucho, en píxeles.
const MAX_GROWTH: f32 = 0.565;

/// Con qué fuerza se refuerzan los bordes según lo claro que sea el color, de menos a más. El primero no los toca.
const TONES: [f32; 4] = [0.0, 0.173, 0.475, 1.0];

/// Lo claro que es un color, en cuatro niveles.
pub fn tone(color: Color) -> u8 {
    let luminance = 0.2126 * color.r + 0.7152 * color.g + 0.0722 * color.b;
    ((luminance.clamp(0.0, 1.0) * 255.0) as u8) >> 6
}

/// Una letra con el grosor del suavizado, en las coordenadas de su contorno. `size` es lo que mide en píxeles de la pantalla y `scale`, los que
/// ocupa cada unidad del contorno. Crece por los lados y hacia arriba: lo que se apoya en la línea base se sigue apoyando.
pub fn smoothed(outline: &Path, size: f32, scale: f32) -> Path {
    let by = (size * GROWTH).min(MAX_GROWTH) / 2.0 / scale;
    bolder(outline, by).transform(&Affine::translate(0.0, -by))
}

/// Refuerza los bordes de una letra para un color de ese nivel.
pub fn toned(mask: Mask, tone: u8) -> Mask {
    static TABLES: OnceLock<[[u8; 256]; 4]> = OnceLock::new();
    if tone == 0 {
        return mask;
    }
    let tables = TABLES.get_or_init(|| TONES.map(|s| std::array::from_fn(|i| curve(i as f32 / 255.0, s))));
    let table = &tables[usize::from(tone.min(3))];
    let data = mask.data().iter().map(|c| table[usize::from(*c)]).collect();
    Mask::new(mask.rect(), data).unwrap_or(mask)
}

/// Lo que pasa a cubrir un píxel que estaba cubierto en esa proporción.
fn curve(coverage: f32, s: f32) -> u8 {
    // CoreGraphics mezcla con una gamma de 2, y el texto negro es el que queda igual.
    let linear = coverage * (2.0 - coverage);
    let out = if s >= 1.0 { linear } else { (1.0 - (1.0 - (1.0 - s * s) * linear).max(0.0).sqrt()) / (1.0 - s) };
    (out * 255.0).round().clamp(0.0, 255.0) as u8
}

/// Un trazado que crece `by` hacia fuera por todas partes. Mueve cada punto, también los de control, por la bisectriz de su esquina: vale para
/// distancias pequeñas, como la de una letra.
fn bolder(path: &Path, by: f32) -> Path {
    let mut contours: Vec<(Vec<Point>, Vec<PathCmd>)> = Vec::new();
    for cmd in path.cmds() {
        match *cmd {
            PathCmd::MoveTo(p) => contours.push((vec![p], Vec::new())),
            PathCmd::Close => {}
            _ => {
                let Some((points, cmds)) = contours.last_mut() else { continue };
                match *cmd {
                    PathCmd::LineTo(p) => points.push(p),
                    PathCmd::QuadTo(a, p) => points.extend([a, p]),
                    PathCmd::CubicTo(a, b, p) => points.extend([a, b, p]),
                    _ => {}
                }
                cmds.push(*cmd);
            }
        }
    }
    let twice_area = |points: &[Point]| -> f32 {
        let next = points.iter().cycle().skip(1);
        points.iter().zip(next).map(|(a, b)| a.x * b.y - b.x * a.y).sum()
    };
    // El sentido en que giran los contornos de fuera, que son los que más ocupan.
    let outward = if contours.iter().map(|(points, _)| twice_area(points)).sum::<f32>() < 0.0 { -by } else { by };
    let mut out = Path::new();
    for (points, cmds) in &contours {
        let moved = grown(points, outward);
        let mut at = moved.iter().copied();
        let mut next = || at.next().unwrap_or_default();
        out.move_to(next());
        for cmd in cmds {
            match cmd {
                PathCmd::LineTo(_) => out.line_to(next()),
                PathCmd::QuadTo(..) => {
                    let (a, p) = (next(), next());
                    out.quad_to(a, p);
                }
                PathCmd::CubicTo(..) => {
                    let (a, b, p) = (next(), next(), next());
                    out.cubic_to(a, b, p);
                }
                PathCmd::MoveTo(_) | PathCmd::Close => {}
            }
        }
        out.close();
    }
    out
}

/// Los puntos de un contorno, separados `by` de donde estaban.
fn grown(points: &[Point], by: f32) -> Vec<Point> {
    let len = points.len();
    // Puede haber puntos repetidos: el rumbo se toma del primero que esté en otro sitio.
    let heading = |i: usize, step: usize| {
        let from = points[i];
        (1..len).map(|k| points[(i + k * step) % len] - from).find(|d| d.length() > 1e-4).map(|d| {
            let len = d.length();
            (Point::new(d.x / len, d.y / len), len)
        })
    };
    (0..len)
        .map(|i| {
            let (Some((back, before)), Some((ahead, after))) = (heading(i, len - 1), heading(i, 1)) else {
                return points[i];
            };
            let (arriving, leaving) = (Point::new(-back.x, -back.y), ahead);
            let bend = 1.0 + arriving.x * leaving.x + arriving.y * leaving.y;
            // En una punta muy afilada, la bisectriz se iría lejísimos.
            if bend < 0.06 {
                return points[i];
            }
            let mut shift = Point::new(arriving.y + leaving.y, -arriving.x - leaving.x) * (by / bend);
            let most = (2.5 * by.abs()).min(before.min(after).max(by.abs()));
            if shift.length() > most {
                shift = shift * (most / shift.length());
            }
            points[i] + shift
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use faro_base::Rect;

    #[test]
    fn engorda_por_fuera_y_por_dentro() {
        // Un marco: el contorno de dentro gira al revés, así que su hueco se estrecha.
        let mut path = Path::rect(Rect::new(0.0, 0.0, 10.0, 10.0));
        for (i, (x, y)) in [(2.0, 2.0), (2.0, 8.0), (8.0, 8.0), (8.0, 2.0)].into_iter().enumerate() {
            let p = Point::new(x, y);
            if i == 0 { path.move_to(p) } else { path.line_to(p) }
        }
        path.close();
        let grown = bolder(&path, 0.25);
        assert_eq!(grown.bounds(), Some(Rect::new(-0.25, -0.25, 10.5, 10.5)));
        let hole = |x: f32| !grown.contains(Point::new(x, 5.0), faro_base::FillRule::NonZero);
        assert!(!hole(2.2) && hole(2.3) && hole(7.7) && !hole(7.8));
    }

    #[test]
    fn las_letras_se_siguen_apoyando_en_la_linea() {
        let stem = Path::rect(Rect::new(1.0, -20.0, 3.0, 20.0));
        let grown = smoothed(&stem, 40.0, 2.0).bounds().unwrap();
        // A 40 px crece 0,392 en la pantalla: la mitad en estas coordenadas.
        let expected = Rect::new(0.902, -20.196, 3.196, 20.196);
        for (got, expected) in [(grown.x, expected.x), (grown.y, expected.y), (grown.bottom(), 0.0)] {
            assert!((got - expected).abs() < 1e-4, "{grown:?}");
        }
        assert!((grown.width - expected.width).abs() < 1e-4);
    }

    #[test]
    fn la_curva_es_la_medida_en_chromium() {
        // Un punto que cubre la mitad del píxel, con texto cada vez más claro.
        for (s, expected) in TONES.into_iter().zip([0.500f32, 0.578, 0.671, 0.752]) {
            let got = f32::from(curve(0.5, s)) / 255.0;
            assert!((got - expected).abs() < 0.004, "{s}: {got} en vez de {expected}");
        }
        for tone in TONES {
            assert_eq!((curve(0.0, tone), curve(1.0, tone)), (0, 255));
        }
    }

    #[test]
    fn el_nivel_sale_de_lo_claro_que_es_el_color() {
        let level = |hex| tone(Color::from_hex(hex));
        assert_eq!([0x000000, 0x333333, 0xff0000, 0x0000ff].map(level), [0; 4]);
        assert_eq!([0x444444, 0x777777, 0x008800].map(level), [1; 3]);
        assert_eq!([0x888888, 0xbbbbbb, 0x00ff00].map(level), [2; 3]);
        assert_eq!([0xcccccc, 0xffffff].map(level), [3; 2]);
    }
}
