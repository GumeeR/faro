//! El contorno de una línea de rectas.
//!
//! Se recorren los dos bordes de la línea, uno de ida y otro de vuelta. El de fuera de cada unión se completa con lo que
//! pida su estilo. En el de dentro los bordes de las dos rectas se cortan, y si no llegan a cortarse se pasa por el vértice:
//! con ese rodeo las vueltas alrededor de un punto son las que sumarían los rectángulos sueltos, todas del mismo signo, y
//! nunca se anulan ni dejan agujeros.
//!
//! Cuando la línea es más gruesa que la curva que dibuja, las perpendiculares de dos puntos vecinos se cruzan y el borde
//! interior va hacia atrás: rodearlo sin más descontaría lo que ya está tapado. En esos tramos el contorno solo llega
//! hasta los cruces, y lo que barre el borde al otro lado se da aparte.

use super::line::{Polyline, Segment};
use super::{LineCap, LineJoin, Stroke};
use crate::scratch::make_room;
use crate::vector::{Vec2, up_to};

/// Giro más allá del cual un arco se parte aunque la tolerancia permita no hacerlo.
const MAX_STEP: f64 = 2.0;

/// Rectas que tiene, como mucho, un arco de media vuelta. Con más ya no cabría en ninguna pantalla.
const MAX_ARC: usize = 4096;

/// Puntos que puede añadir una unión a uno de los bordes: tres arcos y poco más.
const MAX_ADDED: usize = 4 * MAX_ARC;

/// Puntos que puede llegar a tener un contorno con arcos finos: 16 MB. A partir de ahí se hacen con [`COARSE`], porque
/// miles de esquinas redondas de miles de píxeles de radio pedirían miles de puntos cada una, y ya nadie las distingue.
const MAX_LISTED: usize = 1 << 20;

/// Los que se dan así entre todos los contornos de un trazo, que no ocupan, pero tardan. Una línea de puntos pequeños no
/// llega a tantos hasta los cien mil.
const MAX_POINTS: usize = 1 << 22;

/// Giro de cada recta de un arco cuando ya se han dado demasiados.
const COARSE: f64 = std::f64::consts::PI / 8.0;

/// Lo que ha de valer 1 + cos θ para que un giro no sea de media vuelta. Por debajo, la resta no conserva cifras: dos rumbos
/// opuestos podrían dar cualquier cosa, incluso un número negativo.
const HALF_TURN: f64 = 1e-12;

/// Coseno del giro por debajo del cual los dos bordes se prolongan hasta cortarse en vez de poner un arco de un paso.
const SLIGHT: f64 = 0.9;

/// Construye contornos con un mismo estilo, reutilizando la memoria.
pub(super) struct Outliner {
    radius: f64,
    /// Lo que puede separarse un borde de donde debe estar.
    tolerance: f64,
    cap: LineCap,
    join: LineJoin,
    /// Lo menos que puede valer `(1 + cos giro) / 2` para que el pico no pase del límite.
    sharpest: f64,
    /// Giro de cada recta de un arco.
    step: f64,
    left: Vec<Vec2>,
    right: Vec<Vec2>,
    /// Puntos dados en los contornos anteriores.
    points: usize,
}

impl Outliner {
    /// `tolerance` es lo que puede separarse un borde de donde debe estar, en el espacio del usuario.
    pub fn new(stroke: &Stroke, tolerance: f64) -> Outliner {
        let radius = f64::from(stroke.width) / 2.0;
        // La flecha de un arco de giro θ es r·(1 − cos θ/2).
        let step = 2.0 * (1.0 - (tolerance / radius).min(1.0)).acos();
        let limit = f64::from(stroke.miter_limit);
        Outliner {
            radius,
            tolerance,
            cap: stroke.cap,
            join: stroke.join,
            sharpest: if limit >= 1.0 { (1.0 / (limit * limit)).max(HALF_TURN) } else { f64::INFINITY },
            step: step.clamp(std::f64::consts::PI / MAX_ARC as f64, MAX_STEP),
            left: Vec::new(),
            right: Vec::new(),
            points: 0,
        }
    }

    /// Da los contornos de una línea. Todos giran en el mismo sentido salvo los que hacen de hueco de una cerrada.
    pub fn run(&mut self, line: &Polyline, emit: &mut impl FnMut(&[Vec2])) {
        self.left.clear();
        self.right.clear();
        self.prepare();
        let (Some(first), Some(last)) = (line.segments.first(), line.segments.last()) else {
            self.dot(line.start, line.heading);
            self.points += self.left.len();
            return emit(&self.left);
        };
        self.sweep(line, emit);
        if line.closed {
            self.turn(last, first);
        } else {
            self.leave(first);
        }
        for pair in line.segments.windows(2) {
            self.prepare();
            self.turn(&pair[0], &pair[1]);
        }
        if line.closed {
            self.right.reverse();
            self.points += self.left.len() + self.right.len();
            emit(&self.left);
            emit(&self.right);
        } else {
            self.arrive(last);
            make_room(&mut self.left, self.right.len() + 2 * MAX_ARC);
            cap(&mut self.left, last.to, self.radius, last.ends[1], self.cap, self.step);
            self.left.extend(self.right.iter().rev());
            cap(&mut self.left, first.from, self.radius, first.ends[0] * -1.0, self.cap, self.step);
            self.points += self.left.len();
            emit(&self.left);
        }
    }

    /// Hace sitio para otra unión o para los extremos. Si ya se han dado demasiados puntos, los arcos pasan a hacerse con
    /// pocas rectas.
    fn prepare(&mut self) {
        if self.left.len() + self.right.len() > MAX_LISTED || self.points > MAX_POINTS {
            self.step = self.step.max(COARSE);
        }
        make_room(&mut self.left, MAX_ADDED);
        make_room(&mut self.right, MAX_ADDED);
    }

    /// La marca de una línea de longitud cero: sus dos extremos, espalda contra espalda.
    fn dot(&mut self, at: Vec2, heading: Vec2) {
        if self.cap != LineCap::Butt {
            for heading in [heading, heading * -1.0] {
                self.left.push(at + side(heading) * self.radius);
                cap(&mut self.left, at, self.radius, heading, self.cap, self.step);
            }
        }
    }

    /// Da lo que barren los bordes interiores que van hacia atrás: un contorno por cada serie de rectas que se pliegan hacia
    /// el mismo lado.
    fn sweep(&mut self, line: &Polyline, emit: &mut impl FnMut(&[Vec2])) {
        let mut series: Option<(Edge, Vec2)> = None;
        for segment in &line.segments {
            let Some(fold) = self.fold(segment) else { continue };
            self.prepare();
            let [start, end] = segment.ends;
            // En `left` se apunta por dónde va el borde, y en `right` los cruces, que se recorrerán de vuelta.
            if !series.is_some_and(|(edge, heading)| edge == fold.edge && same(heading, start) && segment.smooth) {
                self.end_series(series, emit);
                self.left.push(fold.from);
            }
            arc(&mut self.left, fold.crossing, fold.from - fold.crossing, segment.turn, self.step);
            self.left.push(fold.to);
            self.right.push(fold.crossing);
            series = Some((fold.edge, end));
        }
        self.end_series(series, emit);
    }

    fn end_series(&mut self, series: Option<(Edge, Vec2)>, emit: &mut impl FnMut(&[Vec2])) {
        let Some((edge, _)) = series else { return };
        make_room(&mut self.left, self.right.len());
        self.left.extend(self.right.drain(..).rev());
        // En el sentido en que gira el contorno principal.
        if edge == Edge::Left {
            self.left.reverse();
        }
        emit(&self.left);
        self.points += self.left.len();
        self.left.clear();
    }

    /// Los bordes al empezar una recta: en la perpendicular a la curva y no a la recta que la imita.
    fn leave(&mut self, segment: &Segment) {
        let out = side(segment.ends[0]) * self.radius;
        self.left.push(segment.from + out);
        self.right.push(segment.from - out);
        self.bend(segment.from, segment.ends[0], segment.heading);
        if let Some(fold) = self.fold(segment) {
            self.edge(fold.edge).push(fold.crossing);
        }
    }

    /// Los bordes al acabarla.
    fn arrive(&mut self, segment: &Segment) {
        self.bend(segment.to, segment.heading, segment.ends[1]);
        let out = side(segment.ends[1]) * self.radius;
        self.left.push(segment.to + out);
        self.right.push(segment.to - out);
    }

    /// En el extremo de una curva, el borde de fuera pasa del rumbo de la recta al de la curva o al revés. Solo hace falta
    /// algún punto en medio si la línea es mucho más gruesa que la curva.
    fn bend(&mut self, at: Vec2, from: Vec2, to: Vec2) {
        let angle = from.angle_to(to);
        let out = side(from) * self.radius;
        if angle >= 0.0 {
            arc(&mut self.left, at, out, angle, self.step);
        } else {
            arc(&mut self.right, at, out * -1.0, angle, self.step);
        }
    }

    /// Une dos rectas seguidas.
    fn turn(&mut self, before: &Segment, after: &Segment) {
        let joined = if after.smooth { self.follow(before, after) } else { self.trim(before, after) };
        if joined {
            return;
        }
        // Lo que vale siempre: acabar una, girar alrededor del vértice y empezar la otra.
        let at = after.from;
        self.arrive(before);
        if !(after.smooth && same(before.ends[1], after.ends[0])) {
            let turn = Turn::new(self.radius, before.ends[1], after.ends[0]);
            self.outside(at, &turn, after.smooth);
            self.edge(turn.inner).push(at);
        }
        self.leave(after);
    }

    /// Une dos rectas que hacen esquina acortando los bordes de dentro hasta donde se cortan, si se cortan.
    fn trim(&mut self, before: &Segment, after: &Segment) -> bool {
        let turn = Turn::new(self.radius, before.ends[1], after.ends[0]);
        // Los bordes se cortan en la prolongación de los de la curva, y desde ahí se sigue por la recta que la imita. Si no se
        // ve, esa recta puede llevar cualquier otro rumbo, y el pico, que sí llega a verse, arrastraría una cuña.
        let strays = before.strays(before.ends[1], turn.cut).max(after.strays(after.ends[0], turn.cut));
        let straight = strays <= 2.0 * self.tolerance;
        if !(straight && turn.fits(before, after)) || self.fold(before).is_some() || self.fold(after).is_some() {
            return false;
        }
        let at = after.from;
        self.bend(at, before.heading, before.ends[1]);
        self.outside(at, &turn, false);
        self.edge(turn.inner).push(at - turn.corner);
        self.bend(at, after.ends[0], after.heading);
        true
    }

    /// Une dos rectas de una misma curva pasando de un borde al otro sin volver al eje. Se puede si la curva sigue girando
    /// hacia el mismo lado.
    fn follow(&mut self, before: &Segment, after: &Segment) -> bool {
        let at = after.from;
        let turn = Turn::new(self.radius, before.heading, after.heading);
        let folds = [self.fold(before), self.fold(after)];
        let steady = turn.cos > 0.0 && same(before.ends[1], after.ends[0]);
        if !steady || folds.iter().flatten().any(|fold| fold.edge != turn.inner) {
            return false;
        }
        self.outside(at, &turn, true);
        // Junto a una recta corta, como la que deja un guion que empieza a mitad de otra, el borde de la larga asomaría por
        // detrás. La perpendicular a la curva no.
        let beside = self.beside(at, after.ends[0], turn.inner);
        let fits = turn.fits(before, after);
        let inner = self.edge(turn.inner);
        match folds {
            [None, None] => inner.push(if fits { at - turn.corner } else { beside }),
            [None, Some(fold)] => inner.extend([beside, fold.crossing]),
            [Some(_), Some(fold)] => inner.push(fold.crossing),
            [Some(_), None] => inner.push(beside),
        }
        true
    }

    fn edge(&mut self, edge: Edge) -> &mut Vec<Vec2> {
        match edge {
            Edge::Left => &mut self.left,
            Edge::Right => &mut self.right,
        }
    }

    /// El punto de un borde en la perpendicular a la línea.
    fn beside(&self, at: Vec2, heading: Vec2, edge: Edge) -> Vec2 {
        let out = side(heading) * self.radius;
        if edge == Edge::Left { at + out } else { at - out }
    }

    /// Cómo se pliega el borde interior de una recta, si las perpendiculares de sus extremos se cruzan antes de llegar a él.
    fn fold(&self, segment: &Segment) -> Option<Fold> {
        if segment.turn.abs() * self.radius <= segment.length {
            return None;
        }
        let edge = if segment.turn > 0.0 { Edge::Right } else { Edge::Left };
        let [start, end] = segment.ends;
        let (from, to) = (self.beside(segment.from, start, edge), self.beside(segment.to, end, edge));
        let (a, b) = (from - segment.from, to - segment.to);
        // Lo que gira más de un cuarto de vuelta mide menos que la tolerancia, y es como si girase sobre un punto.
        let sharp = segment.turn.abs() > std::f64::consts::FRAC_PI_2;
        let along = if sharp { 0.0 } else { up_to(1.0, (segment.to - segment.from).cross(b) / a.cross(b)) };
        Some(Fold { edge, from, to, crossing: segment.from + a * along })
    }

    /// El borde exterior de una unión.
    fn outside(&mut self, at: Vec2, turn: &Turn, smooth: bool) {
        let rounded = smooth || self.join == LineJoin::Round;
        let mitered = !smooth && self.join == LineJoin::Miter && (1.0 + turn.cos) / 2.0 >= self.sharpest;
        let step = self.step;
        let outer = self.edge(turn.inner.opposite());
        let angle = turn.angle();
        if mitered || (rounded && turn.cos > SLIGHT && angle.abs() <= step) {
            outer.push(at + turn.corner);
        } else {
            outer.push(at + turn.from);
            if rounded {
                arc(outer, at, turn.from, angle, step);
            }
            outer.push(at + turn.to);
        }
    }
}

/// Uno de los dos bordes de la línea, según se avanza.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Edge {
    Left,
    Right,
}

impl Edge {
    /// El de dentro al pasar de un rumbo a otro.
    fn inside(before: Vec2, after: Vec2) -> Edge {
        if before.cross(after) >= 0.0 { Edge::Right } else { Edge::Left }
    }

    fn opposite(self) -> Edge {
        if self == Edge::Left { Edge::Right } else { Edge::Left }
    }
}

/// El borde interior de una recta más corta que lo que gira: sus extremos quedan en orden inverso al de la marcha.
struct Fold {
    edge: Edge,
    from: Vec2,
    to: Vec2,
    /// Donde se cruzan las perpendiculares que llevan a ellos.
    crossing: Vec2,
}

/// Un cambio de rumbo.
struct Turn {
    sin: f64,
    cos: f64,
    inner: Edge,
    /// Del eje al borde de fuera, antes y después de girar.
    from: Vec2,
    to: Vec2,
    /// Del eje a donde se cortan los dos bordes de fuera si se prolongan. Los de dentro se cortan en el punto opuesto.
    corner: Vec2,
    /// Lo que se acortan con ello los bordes de dentro. Es infinito en una media vuelta, donde no se cortan.
    cut: f64,
}

impl Turn {
    fn new(radius: f64, before: Vec2, after: Vec2) -> Turn {
        let (sin, cos) = (before.cross(after), before.dot(after));
        let inner = Edge::inside(before, after);
        let outward = if inner == Edge::Right { radius } else { -radius };
        let (from, to) = (side(before) * outward, side(after) * outward);
        let spread = 1.0 + cos;
        let (corner, cut) = if spread > HALF_TURN {
            ((from + to) * (1.0 / spread), radius * sin.abs() / spread)
        } else {
            (Vec2::default(), f64::INFINITY)
        };
        Turn { sin, cos, inner, from, to, corner, cut }
    }

    /// Lo que gira, positivo si el borde de dentro es el derecho. El seno no basta para saberlo: en una media vuelta es cero
    /// y puede tener cualquier signo.
    fn angle(&self) -> f64 {
        let angle = self.sin.abs().atan2(self.cos);
        if self.inner == Edge::Right { angle } else { -angle }
    }

    /// Verdadero si los bordes de dentro se pueden acortar sin que se los coma la unión del otro extremo.
    fn fits(&self, before: &Segment, after: &Segment) -> bool {
        self.cut <= before.length.min(after.length) / 2.0
    }
}

/// Verdadero si dos rumbos son el mismo, salvo redondeos.
fn same(a: Vec2, b: Vec2) -> bool {
    (a - b).dot(a - b) < 1e-12
}

/// Hacia la izquierda de un rumbo.
fn side(heading: Vec2) -> Vec2 {
    Vec2::new(heading.y, -heading.x)
}

/// Añade los puntos que rematan el extremo `at` de una línea que llega con un rumbo, de izquierda a derecha.
fn cap(out: &mut Vec<Vec2>, at: Vec2, radius: f64, heading: Vec2, cap: LineCap, step: f64) {
    let (left, forward) = (side(heading) * radius, heading * radius);
    match cap {
        LineCap::Butt => {}
        LineCap::Square => out.extend([at + left + forward, at - left + forward]),
        LineCap::Round => arc(out, at, left, std::f64::consts::PI, step),
    }
}

/// Añade los puntos interiores de un arco que gira `from` alrededor de `center`.
fn arc(out: &mut Vec<Vec2>, center: Vec2, from: Vec2, angle: f64, step: f64) {
    let n = (angle.abs() / step).ceil();
    for i in 1..n as u32 {
        out.push(center + from.rotate(angle * f64::from(i) / n));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stroke::line::Segment;

    /// Puntos que se dan para unas líneas de un millón de píxeles de radio.
    fn count<S: Iterator<Item = Segment>>(lines: impl Iterator<Item = S>) -> usize {
        let stroke = Stroke { width: 2e6, cap: LineCap::Round, join: LineJoin::Round, ..Stroke::default() };
        let (mut outliner, mut points) = (Outliner::new(&stroke, 0.01), 0);
        for segments in lines {
            let mut line = Polyline::dot(Vec2::default(), Vec2::new(1.0, 0.0));
            segments.for_each(|segment| line.push(segment, 0.0));
            outliner.run(&line, &mut |contour: &[Vec2]| points += contour.len());
        }
        points
    }

    #[test]
    fn muchos_arcos_enormes_se_hacen_con_pocas_rectas() {
        let at = |i: i32| Vec2::new(f64::from(i), f64::from(i % 2) * 5.0);
        let straight = |i: i32| Segment::new(at(i), at(i + 1));
        // Medias vueltas en medio de una curva, que barren un semicírculo por cada lado. Cada uno se da aparte.
        let cusp = |i: i32| {
            let ends = [Vec2::new(1.0, 0.0), Vec2::new(-1.0, 0.0)];
            Segment { ends, turn: std::f64::consts::PI, ..straight(i) }
        };
        let corners = |n: i32| count([(0..n).map(straight)].into_iter());
        let cusps = |n: i32| count([(0..n).map(cusp)].into_iter());
        // Los guiones son muchas líneas de una sola recta, o de ninguna.
        let dashes = |n: i32| count((0..n).map(|i| [straight(i)].into_iter()));
        let dots = |n: i32| count((0..n).map(|_| [].into_iter()));
        let check = |name: &str, most: usize, points: &dyn Fn(i32) -> usize| {
            assert!(points(10) > 10_000, "{name}: {}", points(10));
            assert!(points(20_000) < 2 * most, "{name}: {}", points(20_000));
        };
        check("esquinas", MAX_LISTED, &corners);
        check("cúspides", MAX_POINTS, &cusps);
        check("guiones", MAX_POINTS, &dashes);
        check("puntos", MAX_POINTS, &dots);
    }
}
