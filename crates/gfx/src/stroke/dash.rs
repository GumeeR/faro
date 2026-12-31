//! Guiones.

use super::Stroke;
use super::line::{Polyline, Segment};
use crate::raster::View;
use crate::vector::Matrix;

/// Un patrón que se repite más de tantas veces por píxel se da por continuo: sus guiones serían más cortos que la distancia
/// a la que dos puntos son el mismo.
const MAX_DENSITY: f64 = 2048.0;

/// Repeticiones del patrón que se siguen en una recta. Más lejos, sumar un guion puede no cambiar la distancia, y no se
/// llegaría nunca al final. Las coordenadas de la API, de 32 bits, dejan de distinguir píxeles mucho antes.
const MAX_PERIODS: f64 = (1 << 30) as f64;

/// Un patrón de guiones preparado para un trazo.
pub(super) struct Dashes {
    /// Longitudes alternas de guion y hueco, en número par.
    lengths: Vec<f64>,
    period: f64,
    /// Elemento en el que empieza cada subtrazado y lo que le queda.
    start: (usize, f64),
    /// Guiones que se pueden dibujar todavía.
    left: usize,
    /// Distancia por debajo de la cual dos puntos son el mismo.
    near: f64,
    matrix: Matrix,
    view: View,
}

impl Dashes {
    /// `None` si la línea es continua.
    pub fn new(stroke: &Stroke, matrix: &Matrix, view: View, near: f64, most: usize) -> Option<Dashes> {
        let valid = stroke.dash.iter().all(|v| v.is_finite() && *v >= 0.0);
        let mut lengths: Vec<f64> = stroke.dash.iter().map(|&v| f64::from(v)).collect();
        if lengths.len() % 2 == 1 {
            lengths.extend_from_within(..);
        }
        let period: f64 = lengths.iter().sum();
        let visible = period * matrix.max_scale() * MAX_DENSITY > 1.0;
        if !(valid && visible) {
            return None;
        }
        let offset = f64::from(stroke.dash_offset);
        let mut at = if offset.is_finite() { offset.rem_euclid(period) } else { 0.0 };
        let mut index = 0;
        // Se compara con ≥ para saltar también los elementos que acaban justo donde empieza la línea; uno de longitud cero
        // al principio, en cambio, deja su marca.
        while at > 0.0 && at >= lengths[index] {
            at -= lengths[index];
            index = (index + 1) % lengths.len();
        }
        let start = (index, lengths[index] - at);
        Some(Dashes { lengths, period, start, left: most, near, matrix: *matrix, view })
    }

    /// Cuántos guiones hay que recorrer en una línea, más o menos: todos los que se ven y, donde no se ve, los de una
    /// repetición del patrón, porque las demás se saltan.
    fn count(&self, line: &Polyline) -> usize {
        let length = |segment: &Segment| {
            let (from, to) = self.visible_part(segment);
            let hidden = segment.way - (to - from);
            to - from + hidden.min(self.period)
        };
        let length: f64 = line.segments.iter().map(length).sum();
        (length / self.period * (self.lengths.len() / 2) as f64) as usize
    }

    /// Da los trozos de línea que quedan. Si son demasiados, la línea entera: un patrón diminuto en un trazado larguísimo
    /// no acabaría nunca, y dejarlo a medias se vería como un error.
    pub fn split(&mut self, line: &Polyline, mut emit: impl FnMut(&Polyline)) {
        let Some(left) = self.left.checked_sub(self.count(line)) else { return emit(line) };
        self.left = left;
        let (mut index, mut left) = self.start;
        let starts_on = index % 2 == 0;
        // El guion que se está dibujando. En una línea cerrada que empieza con guion, el primero espera por si el último
        // llega hasta él.
        let mut piece = Polyline::dot(line.start, line.heading);
        let mut first = None;
        for (i, segment) in line.segments.iter().enumerate() {
            let last = i + 1 == line.segments.len();
            // Las distancias se miden sobre la curva, que es algo más larga que la recta que la imita.
            let length = segment.way;
            let (scale, visible) = (segment.length / length, self.visible_part(segment));
            // Hasta dónde se ha llegado en esta recta y dónde empezó en ella el guion.
            let (mut done, mut begun) = (0.0, 0.0);
            // Un guion que empezaría justo donde acaba la línea ya no está en ella.
            while done + left <= length && !(last && done >= length) {
                if done > self.period * MAX_PERIODS {
                    done = length;
                    break;
                }
                done += left;
                if index % 2 == 0 {
                    piece.push(segment.part(begun * scale, done * scale), self.near);
                    if line.closed && starts_on && first.is_none() {
                        first = Some(piece.clone());
                    } else {
                        emit(&piece);
                    }
                }
                index = (index + 1) % self.lengths.len();
                left = self.lengths[index];
                if index % 2 == 1 {
                    // En un hueco se puede saltar un número entero de repeticiones sin que nada cambie. Nunca se saltan el
                    // principio ni el final de una recta, aunque no se vean: el pico de una esquina llega más lejos.
                    let next = if done < visible.0 {
                        visible.0
                    } else if done > visible.1 {
                        length
                    } else {
                        done
                    };
                    // Lo que el redondeo se pasara del final, en una recta astronómica, sería un hueco enorme en las demás.
                    done = (done + ((next - done) / self.period).floor() * self.period).min(length);
                }
                if index % 2 == 0 {
                    begun = done;
                    piece = Polyline::dot(segment.at(done * scale), segment.heading_at(done * scale));
                }
            }
            left -= length - done;
            if index % 2 == 0 {
                piece.push(segment.part(begun * scale, segment.length), self.near);
            }
        }
        let ends_on = index % 2 == 0;
        match first {
            // La línea acaba en guion: ese trozo y el primero son el mismo, con la esquina del principio en medio.
            Some(first) if ends_on => first.segments.into_iter().for_each(|segment| piece.push(segment, self.near)),
            Some(first) => emit(&first),
            None => piece.closed = line.closed && starts_on,
        }
        if ends_on && (!piece.segments.is_empty() || line.segments.is_empty()) {
            emit(&piece);
        }
    }

    /// Distancias entre las que puede verse una recta, medidas sobre la curva a la que sustituye. Si no se ve, un intervalo
    /// vacío en su final.
    fn visible_part(&self, segment: &Segment) -> (f64, f64) {
        match self.view.clip_line(self.matrix.apply(segment.from), self.matrix.apply(segment.to)) {
            Some((from, to)) => (from * segment.way, to * segment.way),
            None => (segment.way, segment.way),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vector::Vec2;
    use faro_base::{Path, Point, Rect};

    fn dashes(pattern: &[f32], offset: f32) -> Dashes {
        let stroke = Stroke { dash: pattern.to_vec(), dash_offset: offset, ..Stroke::default() };
        let m = Matrix { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: 0.0, f: 0.0 };
        Dashes::new(&stroke, &m, View::new(&Rect::new(0, 0, 1000, 1000), 0.0), 1e-4, 1000).expect("hay patrón")
    }

    fn line(points: &[(f64, f64)], closed: bool) -> Polyline {
        let at = |i: usize| Vec2::new(points[i % points.len()].0, points[i % points.len()].1);
        let count = if closed { points.len() } else { points.len() - 1 };
        let mut line = Polyline::dot(at(0), Vec2::new(1.0, 0.0));
        (0..count).for_each(|i| line.push(Segment::new(at(i), at(i + 1)), 0.0));
        line.closed = closed;
        line
    }

    fn points(line: &Polyline) -> Vec<(f64, f64)> {
        let start = line.segments.first().map_or(line.start, |s| s.from);
        [start].into_iter().chain(line.segments.iter().map(|s| s.to)).map(|p| (p.x, p.y)).collect()
    }

    /// Los trozos de una línea horizontal, como parejas de abscisas.
    fn along(length: f64, pattern: &[f32], offset: f32) -> Vec<(f64, f64)> {
        let mut out = Vec::new();
        dashes(pattern, offset).split(&line(&[(0.0, 0.0), (length, 0.0)], false), |p| {
            let points = points(p);
            out.push((points[0].0, points[points.len() - 1].0));
        });
        out
    }

    #[test]
    fn reparte_guiones_y_huecos() {
        assert_eq!(along(20.0, &[5.0, 3.0], 0.0), [(0.0, 5.0), (8.0, 13.0), (16.0, 20.0)]);
        assert_eq!(along(20.0, &[5.0, 3.0], 6.0), [(2.0, 7.0), (10.0, 15.0), (18.0, 20.0)]);
        assert_eq!(along(20.0, &[5.0, 3.0], -2.0), [(2.0, 7.0), (10.0, 15.0), (18.0, 20.0)]);
        assert_eq!(along(12.0, &[4.0], 0.0), [(0.0, 4.0), (8.0, 12.0)], "un patrón impar se repite");
        assert_eq!(along(12.0, &[0.0, 5.0], 0.0), [(0.0, 0.0), (5.0, 5.0), (10.0, 10.0)], "guiones de longitud cero");
        assert_eq!(along(10.0, &[0.0, 5.0], 0.0), [(0.0, 0.0), (5.0, 5.0)], "el del final ya no está en la línea");
        assert_eq!(along(3.0, &[5.0, 5.0], 0.0), [(0.0, 3.0)]);
        assert_eq!(along(3.0, &[5.0, 5.0], 5.0), []);
    }

    #[test]
    fn una_linea_cerrada_junta_el_ultimo_guion_con_el_primero() {
        let square = line(&[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)], true);
        let mut pieces: Vec<Vec<(f64, f64)>> = Vec::new();
        dashes(&[6.0, 6.0], 3.0).split(&square, |p| pieces.push(points(p)));
        // Con 40 de perímetro, el guion que empieza en 33 llega a 39 y el primero acaba en 3.
        let expected = [
            vec![(9.0, 0.0), (10.0, 0.0), (10.0, 5.0)],
            vec![(9.0, 10.0), (3.0, 10.0)],
            vec![(0.0, 7.0), (0.0, 1.0)],
            vec![(0.0, 0.0), (3.0, 0.0)],
        ];
        assert_eq!(pieces, expected);
        pieces.clear();
        dashes(&[7.0, 6.0], 3.0).split(&square, |p| pieces.push(points(p)));
        assert_eq!(pieces.last().unwrap(), &[(0.0, 4.0), (0.0, 0.0), (4.0, 0.0)], "el último sigue en el primero");
        let mut whole = Vec::new();
        dashes(&[100.0, 1.0], 0.0).split(&square, |p| whole.push((p.segments.len(), p.closed)));
        assert_eq!(whole, [(4, true)], "si el guion da la vuelta entera, la línea sigue cerrada");
    }

    #[test]
    fn las_distancias_se_miden_sobre_la_curva() {
        // Las cuatro cúbicas de una circunferencia la imitan con un 0,014 % más de longitud.
        let (radius, count) = (20.0 * 1.000_137, 40.0);
        let mut circle = Path::new();
        circle.arc(Point::new(500.0, 500.0), 20.0, 20.0, 0.0, 0.0, std::f32::consts::TAU);
        let dash = (std::f64::consts::TAU * radius / count / 2.0) as f32;
        let stroke = Stroke { width: 2.0, dash: vec![dash, dash], ..Stroke::default() };
        let mut angles = Vec::new();
        let m = Matrix { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: 0.0, f: 0.0 };
        crate::stroke::outline(&circle, &stroke, &m, &View::unlimited(), 1000, |piece| {
            // El primer punto está en la perpendicular a la curva donde empieza el guion.
            angles.push((piece[0].y - 500.0).atan2(piece[0].x - 500.0).rem_euclid(std::f64::consts::TAU));
        });
        assert!(angles.len() >= count as usize);
        for (i, angle) in angles.iter().enumerate() {
            let error = (angle - std::f64::consts::TAU * i as f64 / count) * radius;
            assert!(error.abs() < 0.002, "el guion {i} empieza {error} píxeles más allá");
        }
    }

    #[test]
    fn lo_que_mide_una_curva_que_no_se_ve_tambien_cuenta() {
        // Una horquilla y un lazo que vuelve a su principio, las dos fuera de la vista, y después una recta que se ve.
        let shapes = [
            [(1200.0, 10.0), (1400.0, 900.0), (1400.0, -900.0), (1200.0, 60.0)],
            [(1200.0, 10.0), (1500.0, 300.0), (1500.0, -300.0), (1200.0, 10.0)],
        ];
        for points in shapes {
            let [from, c1, c2, to] = points.map(|(x, y)| Point::new(x, y));
            let mut path = Path::new();
            path.move_to(from);
            path.cubic_to(c1, c2, to);
            path.line_to(Point::new(0.0, to.y));
            let stroke = Stroke { width: 2.0, dash: vec![30.0, 70.0], ..Stroke::default() };
            let m = Matrix { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: 0.0, f: 0.0 };
            let starts = |view: &View| {
                let mut out = Vec::new();
                crate::stroke::outline(&path, &stroke, &m, view, 1000, |piece| {
                    let x = piece.iter().map(|p| p.x).fold(f64::NEG_INFINITY, f64::max);
                    out.extend((0.0..1000.0).contains(&x).then_some(x));
                });
                out
            };
            let (seen, all) = (starts(&View::new(&Rect::new(0, 0, 1000, 1000), 0.0)), starts(&View::unlimited()));
            assert_eq!((seen.len(), all.len()), (10, 10));
            let worst = seen.iter().zip(&all).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
            assert!(worst < 0.01, "los guiones se mueven {worst} píxeles si la curva no se ve");
        }
    }

    #[test]
    fn una_curva_que_no_se_ve_no_se_recorre() {
        // Baja hasta el infinito y vuelve pegada a la vista: el pico de una esquina llegaría a asomar, y la curva no.
        let edge = -12.0;
        for far in [1e3, 1e6, 1e12, 3e38] {
            let mut path = Path::new();
            path.move_to(Point::new(edge, 40.0));
            path.cubic_to(Point::new(edge, 40.0), Point::new(edge, -far), Point::new(edge, 5.0));
            path.line_to(Point::new(1000.0, 5.0));
            let stroke = Stroke { width: 8.0, dash: vec![30.0, 20.0], ..Stroke::default() };
            let m = Matrix { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: 0.0, f: 0.0 };
            let mut count = 0;
            crate::stroke::outline(&path, &stroke, &m, &View::new(&Rect::new(0, 0, 1000, 1000), 0.0), 1000, |_| {
                count += 1;
            });
            assert!((20..=25).contains(&count), "{count} guiones con {far}");
        }
    }

    #[test]
    fn para_el_tope_cuenta_lo_que_mide_la_curva() {
        // Con coordenadas enormes, una recta corta puede sustituir a un rodeo larguísimo.
        let mut detour = line(&[(10.0, 5.0), (60.0, 5.0)], false);
        detour.segments[0].way = 1e19;
        let mut pieces = Vec::new();
        dashes(&[5.0, 5.0], 0.0).split(&detour, |p| pieces.push(points(p)));
        assert_eq!(pieces, [points(&detour)], "sale continua");
    }

    #[test]
    fn una_recta_astronomica_se_acaba() {
        for size in [1e14, 1e15, 1e16, 1e17, 1.6212957692166147e17, 1e18, 1e19, 3e38] {
            for (from, to) in [(0.0, size), (size, 0.0), (-size, size)] {
                let mut count = 0;
                let line = line(&[(from, 5.0), (to, 5.0), (0.0, 0.0)], false);
                dashes(&[9.0, 11.0, 1e-30, 0.1], 0.0).split(&line, |_| count += 1);
                assert!(count < 500, "{count} guiones de {from} a {to}");
            }
        }
    }

    #[test]
    fn despues_de_una_recta_astronomica_siguen_los_guiones() {
        for i in 0..2000 {
            let far = -1e13 * 1.03f64.powi(i);
            let line = line(&[(-50.0, 5.0), (far, 5.0), (0.0, 5.0), (1000.0, 5.0)], false);
            let mut count = 0;
            dashes(&[9.3, 11.4], 0.0).split(&line, |p| count += i32::from(points(p)[0].0 >= 0.0));
            assert!((48..=50).contains(&count), "{count} guiones después de ir hasta {far}");
        }
    }

    #[test]
    fn con_demasiados_guiones_la_linea_sale_continua() {
        let (mut dashes, mut pieces) = (dashes(&[0.5, 0.5], 0.0), Vec::new());
        let mut run = |length: f64| {
            pieces.clear();
            dashes.split(&line(&[(0.0, 0.0), (length, 0.0)], false), |p| pieces.push(points(p)));
            pieces.len()
        };
        assert_eq!(run(600.0), 600);
        assert_eq!(run(600.0), 1, "de los mil del trazo solo quedaban cuatrocientos");
        assert_eq!(run(300.0), 300, "y siguen quedando para una línea más corta");
    }

    #[test]
    fn lo_que_no_se_ve_se_salta() {
        let mut count = 0;
        dashes(&[1.0, 1.0], 0.0).split(&line(&[(-1e9, 5.0), (1e9, 5.0)], false), |_| count += 1);
        assert!((500..600).contains(&count), "{count} guiones para 1000 píxeles");
    }
}
