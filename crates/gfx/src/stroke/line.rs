//! Una línea reducida a rectas que recuerdan la curva de la que salen.

use crate::scratch::make_room;
use crate::vector::Vec2;

/// Una recta de la línea.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Segment {
    pub from: Vec2,
    pub to: Vec2,
    pub length: f64,
    /// Lo que mide el trozo de curva al que sustituye, que es algo más. Solo se calcula si hay que repartir guiones.
    pub way: f64,
    pub heading: Vec2,
    /// Rumbo de la línea al salir de `from` y al llegar a `to`. En una curva no es el de la recta que la imita, y en una
    /// línea gruesa esa diferencia se nota en los extremos y en las esquinas.
    pub ends: [Vec2; 2],
    /// Lo que gira de uno a otro, en radianes. Es positivo hacia la derecha.
    pub turn: f64,
    /// Verdadero si sigue a la anterior sin hacer esquina, por ser las dos parte de una misma curva.
    pub smooth: bool,
}

impl Segment {
    pub fn new(from: Vec2, to: Vec2) -> Segment {
        let length = (to - from).length();
        let heading = (to - from) * (1.0 / length);
        Segment { from, to, length, way: length, heading, ends: [heading; 2], turn: 0.0, smooth: false }
    }

    /// Rumbo de la línea a una distancia del principio.
    pub fn heading_at(&self, distance: f64) -> Vec2 {
        self.ends[0].rotate(self.turn * distance / self.length)
    }

    /// Punto a una distancia del principio.
    pub fn at(&self, distance: f64) -> Vec2 {
        if distance == self.length { self.to } else { self.from + self.heading * distance }
    }

    /// Lo que se separa de la recta quien sigue una distancia con el rumbo que lleva la línea en un extremo.
    pub fn strays(&self, end: Vec2, distance: f64) -> f64 {
        ((self.to - self.from) * (1.0 / self.length) - end).length() * distance
    }

    /// El trozo entre dos distancias.
    pub fn part(&self, from: f64, to: f64) -> Segment {
        if from == 0.0 && to == self.length {
            return *self;
        }
        Segment {
            from: self.at(from),
            to: self.at(to),
            length: to - from,
            way: to - from,
            // En un trozo de curva el rumbo medio no es el de la curva entera. Con el de esta, el borde de un guion muy
            // corto asomaría por detrás de su principio.
            heading: self.heading_at((from + to) / 2.0),
            ends: [self.heading_at(from), self.heading_at(to)],
            turn: self.turn * (to - from) / self.length,
            smooth: self.smooth && from == 0.0,
        }
    }
}

/// Una línea reducida a rectas.
#[derive(Debug, Clone, Default)]
pub(super) struct Polyline {
    pub segments: Vec<Segment>,
    pub closed: bool,
    /// Dónde está y hacia dónde va la línea cuando no tiene ninguna recta: así se orientan sus extremos.
    pub start: Vec2,
    pub heading: Vec2,
    /// Si se ha descartado una recta que hacía esquina.
    corner: bool,
}

impl Polyline {
    /// Una línea que solo tiene un punto.
    pub fn dot(start: Vec2, heading: Vec2) -> Polyline {
        Polyline { start, heading, ..Polyline::default() }
    }

    /// Empieza otra línea reutilizando la memoria.
    pub fn restart(&mut self, start: Vec2) {
        self.segments.clear();
        self.closed = false;
        self.corner = false;
        self.start = start;
    }

    /// Añade una recta. Las más cortas que `near` se descartan: su rumbo sería ruido.
    pub fn push(&mut self, mut segment: Segment, near: f64) {
        self.corner |= !segment.smooth;
        if segment.way > near {
            segment.smooth = !self.corner;
            make_room(&mut self.segments, 1);
            self.segments.push(segment);
            self.corner = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_trozo_de_curva_reparte_el_giro() {
        let (from, to) = (Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0));
        let turn = std::f64::consts::FRAC_PI_2;
        let ends = [-turn / 2.0, turn / 2.0].map(|angle| Vec2::new(1.0, 0.0).rotate(angle));
        let arch = Segment { ends, turn, ..Segment::new(from, to) };
        let half = arch.part(5.0, 10.0);
        assert_eq!((half.from, half.to, half.length), (Vec2::new(5.0, 0.0), to, 5.0));
        assert!((half.ends[0] - Vec2::new(1.0, 0.0)).length() < 1e-12 && (half.ends[1] - ends[1]).length() < 1e-12);
        assert!((half.turn - turn / 2.0).abs() < 1e-12);
        assert_eq!(arch.part(0.0, 10.0), arch);
    }

    #[test]
    fn descartar_una_recta_no_esconde_la_esquina() {
        let mut line = Polyline::dot(Vec2::default(), Vec2::new(1.0, 0.0));
        let points = [(0.0, 0.0), (5.0, 0.0), (5.0, 1e-6), (9.0, 3.0)].map(|(x, y)| Vec2::new(x, y));
        line.push(Segment::new(points[0], points[1]), 1e-3);
        line.push(Segment::new(points[1], points[2]), 1e-3);
        line.push(Segment { smooth: true, ..Segment::new(points[2], points[3]) }, 1e-3);
        assert_eq!(line.segments.len(), 2);
        assert!(!line.segments[1].smooth);
    }
}
