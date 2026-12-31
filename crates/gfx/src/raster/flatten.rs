//! De curvas a rectas.

use faro_base::{Path, PathCmd, Rect};

use crate::vector::{Matrix, Vec2};

/// Lo que puede separarse una curva de las rectas que la sustituyen, en píxeles. En el peor píxel son 2,5 niveles de 255;
/// bajar más multiplica las rectas sin que se note.
pub(crate) const TOLERANCE: f64 = 0.01;

/// Tramos en los que se parte de una vez una curva. Las que piden más se dividen antes por la mitad, para no malgastarlos
/// en lo que cae fuera de la vista.
const MAX_STEPS: f64 = 32.0;

/// La zona cuyo contenido puede llegar a verse. Es la de la superficie **entera** aunque solo se dibuje una baldosa: si
/// dependiera de la baldosa, una misma curva se partiría de forma distinta en cada una y se notarían las juntas.
#[derive(Debug, Clone, Copy)]
pub(crate) struct View {
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
}

impl View {
    /// La zona dada más un margen por cada lado.
    pub fn new(r: &Rect<i32>, margin: f64) -> View {
        let [l, t, w, h] = [r.x, r.y, r.width, r.height].map(f64::from);
        View { left: l - margin, top: t - margin, right: l + w + margin, bottom: t + h + margin }
    }

    /// Sin límites: todo se ve.
    pub fn unlimited() -> View {
        let far = f64::INFINITY;
        View { left: -far, top: -far, right: far, bottom: far }
    }

    /// Verdadero si la envolvente de los puntos cae entera por fuera de uno de los lados.
    pub fn misses(&self, points: &[Vec2]) -> bool {
        points.iter().all(|p| p.x < self.left)
            || points.iter().all(|p| p.x > self.right)
            || points.iter().all(|p| p.y < self.top)
            || points.iter().all(|p| p.y > self.bottom)
    }

    /// Bordes izquierdo, superior, derecho e inferior.
    pub fn edges(&self) -> [f64; 4] {
        [self.left, self.top, self.right, self.bottom]
    }

    /// El lado más largo.
    fn side(&self) -> f64 {
        (self.right - self.left).max(self.bottom - self.top)
    }

    /// La vista agrandada por cada lado.
    pub fn grow(&self, margin: f64) -> View {
        View {
            left: self.left - margin,
            top: self.top - margin,
            right: self.right + margin,
            bottom: self.bottom + margin,
        }
    }

    /// Parte visible de una recta, como fracciones de su longitud. `None` si no se ve.
    pub fn clip_line(&self, a: Vec2, b: Vec2) -> Option<(f64, f64)> {
        let (mut from, mut to) = (0.0f64, 1.0f64);
        let d = b - a;
        // Liang-Barsky: cada lado de la vista recorta por delante o por detrás según hacia dónde va la recta.
        for (start, delta, low, high) in [(a.x, d.x, self.left, self.right), (a.y, d.y, self.top, self.bottom)] {
            if delta == 0.0 {
                if start < low || start > high {
                    return None;
                }
            } else {
                let (t0, t1) = ((low - start) / delta, (high - start) / delta);
                from = from.max(t0.min(t1));
                to = to.min(t0.max(t1));
            }
        }
        (from <= to).then_some((from, to))
    }
}

/// Bézier cúbica. Las cuadráticas se convierten: es exacto y salen los mismos tramos.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Cubic(pub [Vec2; 4]);

impl Cubic {
    /// La cúbica igual a una cuadrática.
    pub fn from_quad(from: Vec2, control: Vec2, to: Vec2) -> Cubic {
        Cubic([from, from.lerp(control, 2.0 / 3.0), to.lerp(control, 2.0 / 3.0), to])
    }

    /// La curva de una instrucción que sale de `from`, o `None` si no es una curva.
    pub fn from_cmd(from: Vec2, cmd: &PathCmd) -> Option<Cubic> {
        match *cmd {
            PathCmd::QuadTo(c, p) => Some(Cubic::from_quad(from, c.into(), p.into())),
            PathCmd::CubicTo(c1, c2, p) => Some(Cubic([from, c1.into(), c2.into(), p.into()])),
            _ => None,
        }
    }

    /// Imagen por una transformación.
    pub fn transform(&self, m: &Matrix) -> Cubic {
        Cubic(self.0.map(|p| m.apply(p)))
    }

    /// Punto de parámetro `t`.
    pub fn at(&self, t: f64) -> Vec2 {
        let [p0, p1, p2, p3] = self.0;
        let u = 1.0 - t;
        p0 * (u * u * u) + p1 * (3.0 * u * u * t) + p2 * (3.0 * u * t * t) + p3 * (t * t * t)
    }

    /// Longitud del arco entre dos parámetros, con un error que no pasa de `tolerance`.
    pub fn length(&self, from: f64, to: f64, tolerance: f64) -> f64 {
        // Con coordenadas enormes, la tolerancia puede ser menor que lo que se equivoca un `f64`. Eso depende de lo que mide la
        // curva entera y no de lo que mide el arco: donde casi se para, lo que queda es todo error.
        let [p0, p1, p2, p3] = self.0;
        let whole = (p1 - p0).length() + (p2 - p1).length() + (p3 - p2).length();
        let noise = 1e-13 * whole * (to - from);
        self.length_near(self.quick_length(from, to), from, to, tolerance.max(noise), 20)
    }

    /// La longitud a partir de una primera cuenta: si partiendo el arco por la mitad sale otra cosa, se sigue partiendo.
    /// Junto a una cúspide se afina mucho, y en lo demás casi nunca hace falta.
    fn length_near(&self, guess: f64, from: f64, to: f64, tolerance: f64, depth: u32) -> f64 {
        let mid = (from + to) / 2.0;
        let (first, second) = (self.quick_length(from, mid), self.quick_length(mid, to));
        // Las dos cuentas pueden coincidir y estar mal: en una curva que llega de muy lejos, lo que hace junto al final pasa
        // entre el último punto que miran las dos y el extremo. Se nota en que ahí va muchísimo más despacio.
        let (start, end) = (self.speed(from), self.speed(to));
        let steady = start.max(end) <= 8.0 * start.min(end);
        if depth == 0 || (steady && (first + second - guess).abs() <= tolerance) {
            return first + second;
        }
        self.length_near(first, from, mid, tolerance / 2.0, depth - 1)
            + self.length_near(second, mid, to, tolerance / 2.0, depth - 1)
    }

    /// Lo que se avanza por cada unidad del parámetro.
    fn speed(&self, t: f64) -> f64 {
        let ([p0, p1, p2, p3], u) = (self.0, 1.0 - t);
        ((p1 - p0) * (3.0 * u * u) + (p2 - p1) * (6.0 * u * t) + (p3 - p2) * (3.0 * t * t)).length()
    }

    /// Integra la velocidad con la cuadratura de Gauss de cinco puntos.
    fn quick_length(&self, from: f64, to: f64) -> f64 {
        const POINTS: [(f64, f64); 3] = [
            (0.0, 0.568_888_888_888_889),
            (0.538_469_310_105_683, 0.478_628_670_499_366),
            (0.906_179_845_938_664, 0.236_926_885_056_189),
        ];
        let (middle, half) = ((from + to) / 2.0, (to - from) / 2.0);
        let both = |x: f64| self.speed(middle - half * x) + self.speed(middle + half * x);
        let sides: f64 = POINTS[1..].iter().map(|&(x, weight)| both(x) * weight).sum();
        (self.speed(middle) * POINTS[0].1 + sides) * half
    }

    /// Rumbo en el parámetro `t`, como vector unitario. Donde la curva se para (puntos de control repetidos, o una cúspide)
    /// es el que lleva al reanudarse o el que traía.
    pub fn heading(&self, t: f64) -> Vec2 {
        let [p0, p1, p2, p3] = self.0;
        let (a, b, c) = (p1 - p0, p2 - p1, p3 - p2);
        let u = 1.0 - t;
        let velocity = a * (u * u) + b * (2.0 * u * t) + c * (t * t);
        let otherwise = if t < 0.5 { [p2 - p0, p3 - p0] } else { [p3 - p1, p3 - p0] };
        // Por debajo de esto, lo que queda de restar es ruido.
        let still = 1e-9 * (a.length() + b.length() + c.length());
        let found = [velocity].into_iter().chain(otherwise).find(|v| v.length() > still);
        found.map_or(Vec2::new(1.0, 0.0), |v| v * (1.0 / v.length()))
    }

    /// Parámetros de los puntos de inflexión, donde la curva deja de girar hacia un lado y empieza a hacerlo hacia el otro.
    /// Los que falten son `NaN` o caen fuera de la curva.
    pub fn inflections(&self) -> [f64; 2] {
        let [p0, p1, p2, p3] = self.0;
        let (a, b, c) = (p1 - p0, p2 - p1, p3 - p2);
        // El producto vectorial de velocidad y aceleración es una parábola con estos coeficientes de Bézier.
        let (first, middle, last) = (a.cross(b), a.cross(c), b.cross(c));
        let (square, linear) = (first - middle + last, middle - 2.0 * first);
        // La fórmula que no resta números parecidos.
        let root = (linear * linear - 4.0 * square * first).sqrt();
        let q = -(linear + root.copysign(linear)) / 2.0;
        [q / square, first / q]
    }

    /// Tramos iguales que hacen falta para no pasar de la tolerancia. Sale de acotar la segunda derivada: la cuerda de un
    /// tramo de longitud `h` (en el parámetro) se separa como mucho `|f''|·h²/8`.
    fn steps(&self, tolerance: f64) -> f64 {
        let [p0, p1, p2, p3] = self.0;
        let bend = (p0 - p1 * 2.0 + p2).length().max((p1 - p2 * 2.0 + p3).length());
        (0.75 * bend / tolerance).sqrt().ceil().max(1.0)
    }

    fn halves(&self) -> (Cubic, Cubic) {
        let [p0, p1, p2, p3] = self.0;
        let (a, b, c) = (p0.lerp(p1, 0.5), p1.lerp(p2, 0.5), p2.lerp(p3, 0.5));
        let (d, e) = (a.lerp(b, 0.5), b.lerp(c, 0.5));
        let mid = d.lerp(e, 0.5);
        (Cubic([p0, a, d, mid]), Cubic([mid, e, c, p3]))
    }

    /// Da los parámetros crecientes en los que cortar la curva, acabando siempre en 1. Los trozos que no se ven quedan en
    /// una sola recta, así que una curva de un millón de píxeles cuesta lo mismo que la parte que asoma.
    pub fn cuts(&self, tolerance: f64, view: &View, mut emit: impl FnMut(f64)) {
        self.cuts_between(0.0, 1.0, 32, tolerance, view, &mut emit);
    }

    fn cuts_between(&self, t0: f64, t1: f64, depth: u32, tolerance: f64, view: &View, emit: &mut impl FnMut(f64)) {
        let steps = self.steps(tolerance);
        if steps > 1.0 && !view.misses(&self.0) {
            if steps > MAX_STEPS && depth > 0 {
                let (mid, (first, second)) = ((t0 + t1) / 2.0, self.halves());
                first.cuts_between(t0, mid, depth - 1, tolerance, view, emit);
                second.cuts_between(mid, t1, depth - 1, tolerance, view, emit);
                return;
            }
            let n = steps.min(MAX_STEPS);
            (1..n as u32).for_each(|i| emit(t0 + (t1 - t0) * f64::from(i) / n));
        }
        emit(t1);
    }
}

/// Cortes que se dan, como mucho, a las curvas de un trazado que se rellena.
const MAX_CUTS: f64 = (1 << 22) as f64;

/// Los que se dan de media a cada una. Con menos se dibuja la peor en una superficie de diez mil píxeles de lado; solo pide
/// más la línea de un trazo desmesurado, que se ve desde cualquier parte.
const MAX_CUTS_EACH: f64 = 4096.0;

/// La tolerancia con la que las curvas de un trazado transformado no se cortan más de `most` veces en una vista. Solo sube
/// de [`TOLERANCE`] con decenas de miles de curvas gigantescas a la vez, y sube para todas igual.
pub(crate) fn tolerance(path: &Path, m: &Matrix, view: &View, most: f64) -> f64 {
    let most = most.min(MAX_CUTS_EACH * path.cmds().len() as f64);
    // Lo más que se corta una curva crece con la raíz del lado de la vista que cruza: buscando las peores no se ha
    // encontrado ninguna que llegue a la mitad de esto.
    let each = |tolerance: f64| 4.0 * (view.side() / tolerance).sqrt();
    if path.cmds().len() as f64 * each(TOLERANCE) <= most {
        return TOLERANCE;
    }
    // Un tope sin mirar qué parte se ve, que es inmediato y casi siempre basta.
    let bound = |tolerance: f64| {
        curves(path).map(|c| (c.transform(m).steps(tolerance) - 1.0).min(each(tolerance))).sum::<f64>()
    };
    let mut tolerance = TOLERANCE;
    if bound(tolerance) <= most {
        return tolerance;
    }
    // Contar de verdad cuesta lo que se cuenta, y con números disparatados no acabaría nunca.
    while bound(tolerance) > 8.0 * most {
        tolerance *= 4.0;
    }
    loop {
        let mut cuts = 0.0;
        curves(path).for_each(|c| c.transform(m).cuts(tolerance, view, |t| cuts += f64::from(t < 1.0)));
        if cuts <= most {
            return tolerance;
        }
        // Los cortes van con el inverso de la raíz de la tolerancia, salvo en los bordes de la vista.
        tolerance *= (cuts / most).powi(2).max(1.5);
    }
}

/// Las curvas de un trazado, como cúbicas.
fn curves(path: &Path) -> impl Iterator<Item = Cubic> {
    let (mut start, mut at) = (Vec2::default(), Vec2::default());
    path.cmds().iter().filter_map(move |cmd| {
        let from = at;
        match *cmd {
            PathCmd::MoveTo(p) => (start, at) = (p.into(), p.into()),
            PathCmd::LineTo(p) | PathCmd::QuadTo(_, p) | PathCmd::CubicTo(_, _, p) => at = p.into(),
            PathCmd::Close => at = start,
        }
        Cubic::from_cmd(from, cmd)
    })
}

/// Verdadero si todas las coordenadas son números finitos. Un trazado con `NaN` o infinitos no se dibuja, como en Skia.
pub(crate) fn is_finite(path: &Path) -> bool {
    path.cmds().iter().all(|cmd| match cmd {
        PathCmd::MoveTo(p) | PathCmd::LineTo(p) => Vec2::from(*p).is_finite(),
        PathCmd::QuadTo(c, p) => Vec2::from(*c).is_finite() && Vec2::from(*p).is_finite(),
        PathCmd::CubicTo(c1, c2, p) => [c1, c2, p].iter().all(|p| Vec2::from(**p).is_finite()),
        PathCmd::Close => true,
    })
}

/// Reduce un trazado transformado a rectas y cierra cada subtrazado, que es lo que pide el relleno.
pub(crate) fn flatten(path: &Path, m: &Matrix, view: &View, mut line: impl FnMut(Vec2, Vec2)) {
    let tolerance = tolerance(path, m, view, MAX_CUTS);
    let (mut start, mut at) = (Vec2::default(), Vec2::default());
    for cmd in path.cmds() {
        match *cmd {
            PathCmd::MoveTo(p) => {
                line(at, start);
                start = m.apply(p.into());
                at = start;
            }
            PathCmd::LineTo(p) => {
                let to = m.apply(p.into());
                line(at, to);
                at = to;
            }
            PathCmd::QuadTo(..) | PathCmd::CubicTo(..) => {
                let curve = match *cmd {
                    PathCmd::QuadTo(c, p) => Cubic::from_quad(at, m.apply(c.into()), m.apply(p.into())),
                    PathCmd::CubicTo(c1, c2, p) => {
                        Cubic([at, m.apply(c1.into()), m.apply(c2.into()), m.apply(p.into())])
                    }
                    _ => unreachable!("solo llegan curvas"),
                };
                curve.cuts(tolerance, view, |t| {
                    let to = if t == 1.0 { curve.0[3] } else { curve.at(t) };
                    line(at, to);
                    at = to;
                });
            }
            PathCmd::Close => {
                line(at, start);
                at = start;
            }
        }
    }
    line(at, start);
}

#[cfg(test)]
mod tests {
    use super::*;
    use faro_base::Point;

    const VIEW: Rect<i32> = Rect::new(0, 0, 1000, 1000);

    fn points(curve: &Cubic, view: &View) -> Vec<Vec2> {
        let mut out = vec![curve.0[0]];
        curve.cuts(TOLERANCE, view, |t| out.push(curve.at(t)));
        out
    }

    #[test]
    fn la_tolerancia_se_respeta_a_cualquier_escala() {
        faro_base::rng::check("tolerancia", 200, |rng| {
            let size = 10f64.powi(rng.below(6) as i32);
            let mut p = || Vec2::new(rng.f64() * size, rng.f64() * size);
            let curve = Cubic([p(), p(), p(), p()]);
            let view = View::new(&Rect::new(0, 0, 1_000_000, 1_000_000), 0.0);
            let mut last = 0.0;
            curve.cuts(TOLERANCE, &view, |t| {
                let (a, b, mid) = (curve.at(last), curve.at(t), curve.at((last + t) / 2.0));
                let chord = b - a;
                let distance = chord.cross(mid - a).abs() / chord.length().max(1e-9);
                assert!(distance <= TOLERANCE * 1.01, "se separa {distance} en t={t}");
                last = t;
            });
            assert_eq!(last, 1.0);
        });
    }

    #[test]
    fn en_las_inflexiones_cambia_el_sentido_del_giro() {
        let mut found = 0;
        faro_base::rng::check("inflexiones", 300, |rng| {
            let mut p = || Vec2::new(rng.f64() * 50.0, rng.f64() * 50.0);
            let curve = Cubic([p(), p(), p(), p()]);
            let turning = |t: f64| (curve.heading(t).cross(curve.heading(t + 1e-6)) > 0.0) as i32;
            let changes = (1..2000).filter(|i| turning(*i as f64 / 2000.0) != turning((i - 1) as f64 / 2000.0)).count();
            let inside: Vec<f64> = curve.inflections().into_iter().filter(|t| (0.001..0.999).contains(t)).collect();
            assert_eq!(inside.len(), changes, "{inside:?} en {curve:?}");
        });
        let wave = Cubic([(0.0, 0.0), (10.0, 0.0), (0.0, 10.0), (10.0, 10.0)].map(|(x, y)| Vec2::new(x, y)));
        found += wave.inflections().iter().filter(|t| (**t - 0.5).abs() < 1e-12).count();
        assert_eq!(found, 1);
        let quad = Cubic::from_quad(Vec2::new(0.0, 0.0), Vec2::new(5.0, 9.0), Vec2::new(20.0, 1.0));
        assert!(quad.inflections().iter().all(|t| !(0.0..=1.0).contains(t)), "{:?}", quad.inflections());
    }

    #[test]
    fn la_longitud_es_la_de_muchas_rectas() {
        let check = |points: [(f64, f64); 4], (from, to): (f64, f64)| {
            let curve = Cubic(points.map(|(x, y)| Vec2::new(x, y)));
            const PARTS: usize = 20_000;
            let at = |i: usize| curve.at(from + (to - from) * i as f64 / PARTS as f64);
            let long: f64 = (0..PARTS).map(|i| (at(i + 1) - at(i)).length()).sum();
            let got = curve.length(from, to, 1e-4);
            assert!((got - long).abs() < 2e-4, "{got} y no {long} en {points:?}");
        };
        // Una horquilla que va y vuelve, una cúspide, un lazo y una recta con los puntos de control amontonados.
        check([(36.8, 30.5), (30.2, 40.1), (29.0, 41.6), (33.1, 34.8)], (0.0, 1.0));
        check([(0.0, 0.0), (100.0, 100.0), (0.0, 100.0), (100.0, 0.0)], (0.0, 1.0));
        check([(0.0, 0.0), (200.0, 100.0), (-100.0, 100.0), (100.0, 0.0)], (0.2, 0.9));
        check([(0.0, 0.0), (0.0, 0.0), (50.0, 5.0), (50.0, 5.0)], (0.0, 1.0));
        let mut rng = faro_base::Rng::new(6);
        for _ in 0..50 {
            check([0; 4].map(|_| (rng.f64() * 90.0, rng.f64() * 90.0)), (0.0, 1.0));
        }
        let far = Cubic([(-3e38, 0.0), (3e38, 3e38), (-3e38, 3e38), (3e38, 0.0)].map(|(x, y)| Vec2::new(x, y)));
        assert!(far.length(0.0, 1.0, 1e-4) > 1e38);
    }

    #[test]
    fn medir_donde_casi_se_para_una_curva_astronomica_no_se_eterniza() {
        // A dos tercios de su recorrido da la vuelta, y ahí la velocidad sale de restar números enormes: es casi todo error.
        let curve = Cubic([(0.0, 26.5), (72.1, 1e9), (-6.3, -3.4e38), (-2.1e9, 17.3)].map(|(x, y)| Vec2::new(x, y)));
        let start = std::time::Instant::now();
        let at = |i: i32| 2.0 / 3.0 + f64::from(i) * 1e-8;
        let parts: f64 = (-500..500).map(|i| curve.length(at(i), at(i + 1), 1e-4)).sum();
        let whole = curve.length(at(-500), at(500), 1e-4);
        assert!((parts / whole - 1.0).abs() < 1e-6, "{parts} por trozos y {whole} de una vez");
        assert!(start.elapsed().as_secs_f64() < 2.0, "tarda {:?}", start.elapsed());
    }

    #[test]
    fn lo_que_hace_una_curva_remota_junto_a_su_final_tambien_mide() {
        // Llega de millones de píxeles y da un rodeo de cincuenta en la última milésima. Medida por trozos cada vez más
        // cortos no se escapa nada.
        faro_base::rng::check("curvas remotas", 200, |rng| {
            let far = 10f64.powi(3 + rng.below(6) as i32);
            let mut p = |size: f64| Vec2::new((rng.f64() - 0.5) * size, (rng.f64() - 0.5) * size);
            let [a, b, c, d] = [p(far), p(100.0), p(100.0), p(100.0)];
            let ends = (1..50).map(|i| 1.0 - 0.5f64.powi(i)).chain([1.0]);
            for (curve, reversed) in [(Cubic([a, b, c, d]), false), (Cubic([d, c, b, a]), true)] {
                let mut from = 0.0;
                let mut parts = 0.0;
                for to in ends.clone() {
                    let (start, end) = if reversed { (1.0 - to, 1.0 - from) } else { (from, to) };
                    parts += (0..16)
                        .map(|i| start + (end - start) * f64::from(i) / 16.0)
                        .fold(0.0, |sum, t| sum + curve.quick_length(t, t + (end - start) / 16.0));
                    from = to;
                }
                let whole = curve.length(0.0, 1.0, 1e-4);
                assert!((whole - parts).abs() < 1e-3, "{whole} de una vez y {parts} por trozos en {curve:?}");
            }
        });
    }

    #[test]
    fn lo_que_no_se_ve_no_se_parte() {
        let view = View::new(&VIEW, 0.0);
        let far = Cubic([(2000.0, 0.0), (1e6, 9e5), (3000.0, -9e5), (2000.0, 1e3)].map(|(x, y)| Vec2::new(x, y)));
        assert_eq!(points(&far, &view).len(), 2);
        let huge = Cubic([(-1e9, 500.0), (0.0, -1e9), (0.0, 1e9), (1e9, 500.0)].map(|(x, y)| Vec2::new(x, y)));
        let n = points(&huge, &view).len();
        assert!(n < 2000, "{n} puntos");
    }

    #[test]
    fn miles_de_curvas_enormes_no_pasan_del_tope() {
        let mut rng = faro_base::Rng::new(3);
        let mut path = Path::new();
        for _ in 0..3000 {
            let p = |rng: &mut faro_base::Rng| Point::new(rng.f32() * 9000.0 - 4000.0, rng.f32() * 9000.0 - 4000.0);
            let [a, b, c] = [p(&mut rng), p(&mut rng), p(&mut rng)];
            path.cubic_to(a, b, c);
        }
        let m = Matrix::from(&faro_base::Affine::IDENTITY);
        let count = |tolerance: f64, view: &View| {
            let mut n = 0.0;
            curves(&path).for_each(|c| c.cuts(tolerance, view, |_| n += 1.0));
            n - 3000.0
        };
        for view in [View::new(&VIEW, 0.0), View::unlimited()] {
            assert_eq!(tolerance(&path, &m, &view, 1e9), TOLERANCE, "sobran cortes");
            let most = count(TOLERANCE, &view) / 5.0;
            let cuts = count(tolerance(&path, &m, &view, most), &view);
            assert!((0.5..=1.0).contains(&(cuts / most)), "{cuts} cortes y no {most}");
        }
        // Con números disparatados sale una recta por curva, no un bucle sin fin.
        let far = Matrix { a: 1e300, ..m };
        assert!(tolerance(&path, &far, &View::unlimited(), 10.0) > 1e290);
    }

    #[test]
    fn una_cuadratica_es_una_cubica() {
        let [a, b, c] = [(0.0, 0.0), (50.0, 90.0), (100.0, 10.0)].map(|(x, y)| Vec2::new(x, y));
        let cubic = Cubic::from_quad(a, b, c);
        for i in 0..=10 {
            let t = f64::from(i) / 10.0;
            let u = 1.0 - t;
            let exact = a * (u * u) + b * (2.0 * u * t) + c * (t * t);
            assert!((cubic.at(t) - exact).length() < 1e-12);
        }
    }

    #[test]
    fn cada_subtrazado_queda_cerrado() {
        let mut path = Path::new();
        for (x, y) in [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)] {
            path.line_to(Point::new(x, y));
        }
        path.move_to(Point::new(50.0, 50.0));
        path.quad_to(Point::new(60.0, 50.0), Point::new(60.0, 60.0));
        let m = Matrix::from(&faro_base::Affine::IDENTITY);
        let mut sum = Vec2::default();
        flatten(&path, &m, &View::new(&VIEW, 0.0), |a, b| sum = sum + (b - a));
        assert!(sum.length() < 1e-9, "un contorno cerrado vuelve a su origen: {sum:?}");
    }
}
