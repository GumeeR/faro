//! De los degradados de CSS a los del rasterizador.

use std::f32::consts::{FRAC_PI_2, TAU};

use faro_base::{Affine, Color};
use faro_css::values::{GradientGeometry, ResolvedGradient};
use faro_gfx::{Gradient, Spread, Stop};

/// Un degradado listo para dibujar. `Err` lleva el color si resulta que es liso.
pub(super) fn convert(resolved: &ResolvedGradient) -> Result<Gradient, Color> {
    let (Some(first), Some(last)) = (resolved.stops.first(), resolved.stops.last()) else {
        return Err(Color::TRANSPARENT);
    };
    let (mut low, mut high) = (first.0, last.0);
    if resolved.repeating && (high - low).max(0.0) <= 1e-6 {
        // Lo que se repite no mide nada: se ve el último color.
        return Err(last.1);
    }
    let is_radial = matches!(resolved.geometry, GradientGeometry::Radial { .. });
    let mut stops = resolved.stops.clone();
    if !resolved.repeating {
        if is_radial || matches!(resolved.geometry, GradientGeometry::Conic { .. }) {
            // Antes del centro, o de una vuelta, no hay nada que ver.
            stops = after_zero(stops);
            low = 0.0;
        }
        low = low.min(0.0);
        high = high.max(1.0);
    } else if is_radial && low < 0.0 {
        // Un radio no puede ser negativo: como se repite, da igual empezar unas cuantas vueltas después.
        let period = high - low;
        let turns = (-low / period).ceil();
        stops.iter_mut().for_each(|stop| stop.0 += turns * period);
        (low, high) = (low + turns * period, high + turns * period);
    }
    let length = high - low;
    let stops: Vec<Stop> = stops.into_iter().map(|(at, color)| Stop::new((at - low) / length, color)).collect();
    let gradient = match resolved.geometry {
        GradientGeometry::Linear { start, end } => {
            Gradient::linear(start.lerp(end, low), start.lerp(end, high), &stops)
        }
        GradientGeometry::Radial { center, radii } => {
            if !(radii.width > 0.0 && radii.height > 0.0) {
                // Encogido hasta desaparecer: todo queda más allá del final.
                return Err(last.1);
            }
            let round = Gradient::radial(center, radii.width * low, center, radii.width * high, &stops);
            let squeeze = radii.height / radii.width;
            if squeeze == 1.0 {
                round
            } else {
                round.with_transform(Affine::new(1.0, 0.0, 0.0, squeeze, 0.0, center.y * (1.0 - squeeze)))
            }
        }
        GradientGeometry::Conic { center, from } => {
            // CSS cuenta desde arriba y el rasterizador, desde la derecha.
            let start = from.to_radians() - FRAC_PI_2 + low * TAU;
            Gradient::conic(center, start, length * TAU, &stops)
        }
    };
    Ok(if resolved.repeating { gradient.with_spread(Spread::Repeat) } else { gradient })
}

/// Las paradas a partir de cero. En el cero queda el color que tendría ahí el degradado.
fn after_zero(stops: Vec<(f32, Color)>) -> Vec<(f32, Color)> {
    let Some(at) = stops.iter().rposition(|(offset, _)| *offset < 0.0) else { return stops };
    let before = stops[at];
    let color = match stops.get(at + 1) {
        Some(after) => before.1.lerp(after.1, -before.0 / (after.0 - before.0)),
        None => before.1,
    };
    std::iter::once((0.0, color)).chain(stops.into_iter().skip(at + 1)).collect()
}

/// Un punto de un degradado, para pruebas.
#[cfg(test)]
fn color_at(gradient: &Gradient, at: faro_base::Point) -> [u8; 4] {
    use faro_base::Rect;
    use faro_gfx::{Canvas, Surface};
    let mut surface = Surface::new(1, 1);
    let mut canvas = Canvas::new(&mut surface);
    canvas.set_transform(Affine::translate(0.5 - at.x, 0.5 - at.y));
    canvas.fill_rect(Rect::new(at.x - 1.0, at.y - 1.0, 2.0, 2.0), gradient);
    drop(canvas);
    surface.pixel(0, 0).unwrap()
}

#[cfg(test)]
mod tests {
    use faro_base::{Point, Size};

    use super::*;

    const RED: Color = Color::rgb(1.0, 0.0, 0.0);
    const BLUE: Color = Color::rgb(0.0, 0.0, 1.0);

    fn linear(stops: Vec<(f32, Color)>, repeating: bool) -> ResolvedGradient {
        let geometry = GradientGeometry::Linear { start: Point::new(0.0, 0.0), end: Point::new(100.0, 0.0) };
        ResolvedGradient { geometry, stops, repeating }
    }

    fn near(got: [u8; 4], want: [u8; 4]) -> bool {
        got.iter().zip(want).all(|(a, b)| a.abs_diff(b) <= 2)
    }

    #[test]
    fn las_paradas_pueden_salirse_de_la_caja() {
        let gradient = convert(&linear(vec![(-1.0, RED), (1.0, BLUE)], false)).unwrap();
        assert!(near(color_at(&gradient, Point::new(0.0, 0.0)), [128, 0, 128, 255]));
        let gradient = convert(&linear(vec![(0.0, RED), (2.0, BLUE)], false)).unwrap();
        assert!(near(color_at(&gradient, Point::new(100.0, 0.0)), [128, 0, 128, 255]));
    }

    #[test]
    fn repetir_empieza_y_acaba_en_las_paradas() {
        let gradient = convert(&linear(vec![(0.1, RED), (0.3, BLUE)], true)).unwrap();
        for x in [20.0, 40.0, 80.0] {
            assert!(near(color_at(&gradient, Point::new(x, 0.0)), [128, 0, 128, 255]), "en {x}");
        }
        assert_eq!(convert(&linear(vec![(0.2, RED), (0.2, BLUE)], true)).unwrap_err(), BLUE);
    }

    #[test]
    fn un_radio_negativo_no_se_ve_pero_cuenta() {
        let geometry = GradientGeometry::Radial { center: Point::new(50.0, 50.0), radii: Size::new(100.0, 50.0) };
        let stops = vec![(-1.0, RED), (1.0, BLUE)];
        let gradient = convert(&ResolvedGradient { geometry, stops: stops.clone(), repeating: false }).unwrap();
        assert!(near(color_at(&gradient, Point::new(50.0, 50.0)), [128, 0, 128, 255]));
        assert!(near(color_at(&gradient, Point::new(50.0, 100.0)), [0, 0, 255, 255]), "abajo está el final");
        let gradient = convert(&ResolvedGradient { geometry, stops, repeating: true }).unwrap();
        assert!(near(color_at(&gradient, Point::new(50.0, 50.0)), [128, 0, 128, 255]));
    }
}
