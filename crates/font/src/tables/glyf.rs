//! `glyf` y `loca`: contornos TrueType, hechos de curvas cuadráticas.
//!
//! Un glifo es una lista de puntos o una composición de otros glifos, colocados con un desplazamiento o casando un
//! punto de cada uno. Los puntos fuera de la curva son controles; entre dos seguidos se sobreentiende uno en medio.

use faro_base::{Path, Point};

use super::fvar::f2dot14;
use super::gvar::Gvar;
use super::head::HorizontalMetrics;
use crate::bytes::{Bytes, Read, u16s};
use crate::file::Table;

/// Niveles de composición. Las fuentes de verdad usan dos o tres.
const MAX_DEPTH: u32 = 8;
/// Componentes en total. Sin este tope, un glifo que se incluye varias veces a sí mismo crecería sin fin.
const MAX_COMPONENTS: u32 = 2048;

/// Puntos de un glifo con todas sus partes. Uno muy complicado tiene unos miles.
const MAX_POINTS: usize = 1 << 17;
/// Puntos que se mueven con `gvar`, contando cada uno tantas veces como tuplas haya.
const MAX_MOVES: usize = 1 << 24;

/// Puntos que la fuente no dibuja pero mueve con `gvar`: el origen, el avance y sus equivalentes en vertical.
const PHANTOMS: usize = 4;

pub(crate) struct Glyf {
    glyf: Table,
    loca: Bytes,
    long: bool,
    gvar: Option<Gvar>,
}

/// Contornos de un glifo sin convertir todavía en curvas.
#[derive(Default)]
struct Contours {
    points: Vec<Point>,
    on_curve: Vec<bool>,
    /// Último punto de cada contorno.
    ends: Vec<usize>,
    /// La x del origen y la del avance.
    phantoms: [f32; 2],
}

struct Component {
    glyph: u16,
    flags: u16,
    args: (i32, i32),
    /// xx, yx, xy, yy.
    matrix: [f32; 4],
}

impl Component {
    const WORDS: u16 = 0x0001;
    const XY_VALUES: u16 = 0x0002;
    const SCALE: u16 = 0x0008;
    const MORE: u16 = 0x0020;
    const XY_SCALE: u16 = 0x0040;
    const TWO_BY_TWO: u16 = 0x0080;
    const USE_MY_METRICS: u16 = 0x0200;
    const SCALED_OFFSET: u16 = 0x0800;
    const UNSCALED_OFFSET: u16 = 0x1000;
}

impl Glyf {
    pub fn new(glyf: Table, loca: Bytes, long: bool, gvar: Option<Gvar>) -> Glyf {
        Glyf { glyf, loca, long, gvar }
    }

    /// Contorno en unidades de la fuente, con la y hacia arriba. Vacío si el glifo no dibuja nada o está roto.
    pub fn outline(&self, glyph: u16, coords: &[f32], hmtx: &HorizontalMetrics) -> Path {
        let mut loader = Loader::new(self, hmtx, coords);
        let mut path = Path::new();
        if let Some(contours) = loader.load(glyph, 0) {
            let mut start = 0;
            for &end in &contours.ends {
                let range = start..(end + 1).min(contours.points.len());
                start = range.end;
                add_contour(&mut path, &contours.points[range.clone()], &contours.on_curve[range]);
            }
        }
        path
    }

    /// Caja que la fuente dice que ocupa un glifo: `[izquierda, abajo, derecha, arriba]`. En algunas fuentes de macOS
    /// no coincide con el dibujo, y es la que usan CoreText y HarfBuzz para colocar acentos a ojo.
    pub fn declared_bounds(&self, glyph: u16, hmtx: &HorizontalMetrics) -> Option<[f32; 4]> {
        let data = self.data(glyph)?;
        if data.i16_at(0)? == 0 {
            return None;
        }
        let edge = |at| data.i16_at(at).map(f32::from);
        let (left, right) = (edge(2)?, edge(6)?);
        let bearing = hmtx.side_bearing(glyph).map_or(left, f32::from);
        Some([bearing, edge(4)?, bearing + right - left, edge(8)?])
    }

    /// Cuánto cambia el avance según `gvar`, para las fuentes variables que no traen `HVAR`.
    pub fn advance_delta(&self, glyph: u16, coords: &[f32], hmtx: &HorizontalMetrics) -> f32 {
        let mut loader = Loader::new(self, hmtx, coords);
        loader.load(glyph, 0).map_or(0.0, |c| c.phantoms[1] - c.phantoms[0] - f32::from(hmtx.advance(glyph)))
    }

    fn data(&self, glyph: u16) -> Option<std::borrow::Cow<'_, [u8]>> {
        let glyph = usize::from(glyph);
        let offset = |i: usize| {
            if self.long { self.loca.offset32_at(i * 4) } else { self.loca.offset16_at(i * 2).map(|v| v * 2) }
        };
        let (start, end) = (offset(glyph)?, offset(glyph + 1).unwrap_or(self.glyf.len()).min(self.glyf.len()));
        if start < end { self.glyf.read(start..end) } else { Some([].as_slice().into()) }
    }
}

struct Loader<'a> {
    glyf: &'a Glyf,
    hmtx: &'a HorizontalMetrics,
    coords: &'a [f32],
    components: u32,
    points_left: usize,
    moves_left: usize,
}

impl<'a> Loader<'a> {
    fn new(glyf: &'a Glyf, hmtx: &'a HorizontalMetrics, coords: &'a [f32]) -> Loader<'a> {
        Loader { glyf, hmtx, coords, components: 0, points_left: MAX_POINTS, moves_left: MAX_MOVES }
    }
}

impl Loader<'_> {
    /// Los puntos de un glifo, ya con las variaciones. `depth` es cero en el que se pide y crece en sus partes.
    ///
    /// Se colocan como lo hace CoreText, que es quien dibuja en macOS, y no como FreeType, que lleva al margen de
    /// `hmtx` el conjunto entero.
    fn load(&mut self, glyph: u16, depth: u32) -> Option<Contours> {
        let glyf = self.glyf;
        let data = glyf.data(glyph).filter(|_| self.points_left > 0)?;
        let mut contours = Contours::default();
        let bearing = f32::from(self.hmtx.side_bearing(glyph).unwrap_or(0));
        let origin = data.i16_at(2).map_or(0.0, |x_min| f32::from(x_min) - bearing);
        let phantoms = [origin, origin + f32::from(self.hmtx.advance(glyph)), 0.0, 0.0].map(|x| Point::new(x, 0.0));
        let contour_count = data.i16_at(0).unwrap_or(0);
        if contour_count >= 0 {
            read_simple(&data, contour_count as usize, &mut contours, &mut self.points_left)?;
            contours.points.extend(phantoms);
            self.vary(glyph, &mut contours.points, &contours.ends);
            contours.take_phantoms();
            // El origen casi siempre es cero, salvo si el margen no cuadra con la caja. En una parte no cuenta lo que
            // lo mueva `gvar`.
            contours.shift(if depth == 0 { contours.phantoms[0] } else { origin });
            contours.round_if(depth > 0);
            return Some(contours);
        }

        let components = read_components(data.tail(10)?)?;
        self.components += components.len() as u32;
        if depth >= MAX_DEPTH || self.components > MAX_COMPONENTS {
            return None;
        }
        // Para `gvar`, los puntos de un glifo compuesto son los desplazamientos de sus partes.
        let offset = |c: &Component| match c.flags & Component::XY_VALUES {
            0 => Point::default(),
            _ => Point::new(c.args.0 as f32, c.args.1 as f32),
        };
        let mut offsets: Vec<Point> = components.iter().map(offset).chain(phantoms).collect();
        self.vary(glyph, &mut offsets, &[]);
        let last = components.len();
        contours.phantoms = [offsets[last].x, offsets[last + 1].x];
        let moved = (offsets[last].x - origin).round();

        for (component, offset) in components.iter().zip(offsets) {
            let offset = Point::new(offset.x.round(), offset.y.round());
            // Una parte rota no estropea las demás.
            let Some(mut part) = self.load(component.glyph, depth + 1) else { continue };
            if component.flags & Component::USE_MY_METRICS != 0 {
                contours.phantoms = part.phantoms;
            }
            let [xx, yx, xy, yy] = component.matrix;
            let apply = |p: Point| Point::new(p.x * xx + p.y * xy, p.x * yx + p.y * yy);
            part.points.iter_mut().for_each(|p| *p = apply(*p));
            if xx * yy < yx * xy {
                part.reverse();
            }
            let shift = if component.flags & Component::XY_VALUES == 0 {
                let (parent, child) = component.args;
                let at = |points: &[Point], i: i32| usize::try_from(i).ok().and_then(|i| points.get(i).copied());
                match (at(&contours.points, parent), at(&part.points, child)) {
                    (Some(a), Some(b)) => a - b,
                    _ => Point::default(),
                }
            } else if component.flags & (Component::SCALED_OFFSET | Component::UNSCALED_OFFSET)
                == Component::SCALED_OFFSET
            {
                apply(offset)
            } else {
                offset
            };
            let base = contours.points.len();
            contours.points.extend(part.points.iter().map(|p| *p + shift));
            contours.on_curve.extend(part.on_curve);
            contours.ends.extend(part.ends.iter().map(|e| e + base));
        }
        // En un compuesto es al revés: no se corrige el margen, pero sí lo que mueve `gvar`.
        contours.shift(if depth == 0 { moved } else { 0.0 });
        contours.round_if(depth > 0);
        Some(contours)
    }

    /// Mueve los puntos según `gvar`.
    fn vary(&mut self, glyph: u16, points: &mut [Point], ends: &[usize]) {
        if let Some(gvar) = &self.glyf.gvar
            && self.coords.iter().any(|c| *c != 0.0)
        {
            gvar.apply(glyph, self.coords, points, ends, &mut self.moves_left);
        }
    }
}

impl Contours {
    /// Pone el origen en `x`.
    fn shift(&mut self, x: f32) {
        if x != 0.0 {
            self.points.iter_mut().for_each(|p| p.x -= x);
        }
    }

    /// CoreText deja en unidades enteras los puntos de las partes de otro glifo.
    fn round_if(&mut self, is_part: bool) {
        if is_part {
            self.points.iter_mut().for_each(|p| *p = Point::new(p.x.round(), p.y.round()));
        }
    }

    /// Recorre los contornos en sentido contrario. Hace falta en una parte reflejada, como un paréntesis que se
    /// aprovecha para el otro: al reflejarse gira al revés que las demás, y donde se pisaran quedaría un hueco.
    /// CoreText también lo hace.
    fn reverse(&mut self) {
        let mut start = 0;
        for &end in &self.ends {
            let range = start..(end + 1).min(self.points.len());
            start = range.end;
            self.points[range.clone()].reverse();
            self.on_curve[range].reverse();
        }
    }

    fn take_phantoms(&mut self) {
        let outline = self.points.len() - PHANTOMS;
        self.phantoms = [self.points[outline].x, self.points[outline + 1].x];
        self.points.truncate(outline);
    }
}

/// `points_left` es cuántos puntos se pueden leer todavía.
fn read_simple(data: &[u8], contour_count: usize, out: &mut Contours, points_left: &mut usize) -> Option<()> {
    if contour_count == 0 {
        return Some(());
    }
    let ends = data.part(10, contour_count * 2)?;
    out.ends = u16s(ends).map(usize::from).collect();
    if !out.ends.is_sorted() {
        return None;
    }
    let count = out.ends.last()? + 1;
    // Se descuentan antes de leerlos: también cuestan los de un glifo que luego resulta estar roto. Al agotarse se queda en cero, y ya no se
    // lee ninguna parte más.
    *points_left = points_left.saturating_sub(count);
    if *points_left == 0 {
        return None;
    }
    let instructions = data.offset16_at(10 + contour_count * 2)?;
    let mut rest = data.tail(12 + contour_count * 2 + instructions)?;

    const ON_CURVE: u8 = 0x01;
    const REPEAT: u8 = 0x08;
    // Para cada eje: la diferencia cabe en un byte, y si no hay byte es que no cambia (o, si lo hay, que es positiva).
    const X: (u8, u8) = (0x02, 0x10);
    const Y: (u8, u8) = (0x04, 0x20);

    let mut flags = Vec::with_capacity(count);
    while flags.len() < count {
        let flag = rest.u8_at(0)?;
        let repeat = if flag & REPEAT != 0 { usize::from(rest.u8_at(1)?) } else { 0 };
        rest = &rest[if flag & REPEAT != 0 { 2 } else { 1 }..];
        flags.resize((flags.len() + 1 + repeat).min(count), flag);
    }
    let mut axis = |(short, same): (u8, u8)| {
        let mut at = 0i16;
        let mut values = Vec::with_capacity(count);
        for flag in &flags {
            let size = match (flag & short != 0, flag & same != 0) {
                (true, positive) => {
                    let step = i16::from(rest.u8_at(0)?);
                    at = at.wrapping_add(if positive { step } else { -step });
                    1
                }
                (false, true) => 0,
                (false, false) => {
                    at = at.wrapping_add(rest.i16_at(0)?);
                    2
                }
            };
            rest = &rest[size..];
            values.push(f32::from(at));
        }
        Some(values)
    };
    let (xs, ys) = (axis(X)?, axis(Y)?);
    out.points = xs.into_iter().zip(ys).map(|(x, y)| Point::new(x, y)).collect();
    out.on_curve = flags.iter().map(|f| f & ON_CURVE != 0).collect();
    Some(())
}

fn read_components(mut data: &[u8]) -> Option<Vec<Component>> {
    let mut list = Vec::new();
    loop {
        let (flags, glyph) = (data.u16_at(0)?, data.u16_at(2)?);
        let mut at = 4;
        // Como desplazamientos llevan signo; como números de punto, no.
        let args = match (flags & Component::WORDS != 0, flags & Component::XY_VALUES != 0) {
            (true, true) => (data.i16_at(4)?.into(), data.i16_at(6)?.into()),
            (true, false) => (data.u16_at(4)?.into(), data.u16_at(6)?.into()),
            (false, true) => (data.i8_at(4)?.into(), data.i8_at(5)?.into()),
            (false, false) => (data.u8_at(4)?.into(), data.u8_at(5)?.into()),
        };
        at += if flags & Component::WORDS != 0 { 4 } else { 2 };
        let mut number = || {
            at += 2;
            f2dot14(data, at - 2)
        };
        let matrix = if flags & Component::SCALE != 0 {
            let s = number()?;
            [s, 0.0, 0.0, s]
        } else if flags & Component::XY_SCALE != 0 {
            [number()?, 0.0, 0.0, number()?]
        } else if flags & Component::TWO_BY_TWO != 0 {
            [number()?, number()?, number()?, number()?]
        } else {
            [1.0, 0.0, 0.0, 1.0]
        };
        list.push(Component { glyph, flags, args, matrix });
        if flags & Component::MORE == 0 {
            return Some(list);
        }
        data = data.tail(at)?;
    }
}

/// Convierte un contorno cerrado de puntos en curvas cuadráticas.
fn add_contour(path: &mut Path, points: &[Point], on_curve: &[bool]) {
    // Uno o dos puntos no encierran nada: algunas fuentes los usan de ancla o los dejan olvidados.
    if points.len() < 3 {
        return;
    }
    let count = points.len();
    let at = |i: usize| points[i % count];
    // Se empieza en un punto de la curva; si no hay ninguno, en el que se sobreentiende entre los dos primeros
    // controles.
    let first = on_curve.iter().position(|on| *on);
    let (start, begin) = match first {
        Some(i) => (at(i), i),
        None => ((at(0) + at(count - 1)) * 0.5, count - 1),
    };
    path.move_to(start);
    let mut control = None;
    for i in begin + 1..=begin + count {
        let point = at(i);
        match (on_curve[i % count], control) {
            (true, None) => path.line_to(point),
            (true, Some(c)) => {
                path.quad_to(c, point);
                control = None;
            }
            (false, None) => control = Some(point),
            (false, Some(c)) => {
                path.quad_to(c, (c + point) * 0.5);
                control = Some(point);
            }
        }
    }
    if let Some(c) = control {
        path.quad_to(c, start);
    }
    path.close();
}

#[cfg(test)]
mod tests {
    use faro_base::PathCmd;

    use super::*;

    fn glyf(glyphs: &[Vec<u8>]) -> (Glyf, HorizontalMetrics) {
        let (mut data, mut loca) = (Vec::new(), vec![0; 4]);
        for g in glyphs {
            data.extend_from_slice(g);
            loca.extend((data.len() as u32).to_be_bytes());
        }
        let hmtx: Vec<u8> = glyphs
            .iter()
            .flat_map(|g| [3, 0xe8, g.get(2).copied().unwrap_or(0), g.get(3).copied().unwrap_or(0)])
            .collect();
        let count = glyphs.len() as u16;
        (
            Glyf::new(Table::Loaded(Bytes::new(data)), Bytes::new(loca), true, None),
            HorizontalMetrics::new(Bytes::new(hmtx), count),
        )
    }

    fn be(values: &[i32]) -> Vec<u8> {
        values.iter().flat_map(|v| (*v as u16).to_be_bytes()).collect()
    }

    /// Un triángulo (0,0) (100,0) (0,100), con repetición de banderas y coordenadas de uno y dos bytes.
    fn triangle() -> Vec<u8> {
        let mut g = be(&[1, 0, 0, 100, 100, 2, 0]);
        g.extend([0x3f, 1, 0x01, 0, 100, 0xff, 0x9c, 0, 0, 0, 100]);
        g
    }

    fn compound(parts: &[(i32, i32, &[u8])]) -> Vec<u8> {
        let mut g = be(&[-1, 0, 0, 100, 100]);
        for (flags, glyph, rest) in parts {
            g.extend(be(&[*flags, *glyph]));
            g.extend_from_slice(rest);
        }
        g
    }

    fn starts(path: &Path) -> Vec<(f32, f32)> {
        path.cmds().iter().filter_map(|c| if let PathCmd::MoveTo(p) = c { Some((p.x, p.y)) } else { None }).collect()
    }

    #[test]
    fn contorno_simple_y_compuesto() {
        let twice = compound(&[(0x22, 0, &[10, 20]), (0x0a, 0, &[50, 0xf6, 0x20, 0])]);
        let (glyf, hmtx) = glyf(&[triangle(), twice]);
        let simple = glyf.outline(0, &[], &hmtx);
        let p = Point::new;
        assert_eq!(
            simple.cmds(),
            [
                PathCmd::MoveTo(p(0.0, 0.0)),
                PathCmd::LineTo(p(100.0, 0.0)),
                PathCmd::LineTo(p(0.0, 100.0)),
                PathCmd::LineTo(p(0.0, 0.0)),
                PathCmd::Close
            ]
        );
        let both = glyf.outline(1, &[], &hmtx);
        assert_eq!(starts(&both), [(10.0, 20.0), (50.0, -10.0)]);
        assert_eq!(both.bounds().unwrap().right(), 110.0, "la segunda parte va a la mitad de tamaño");
    }

    #[test]
    fn componentes_casados_por_puntos() {
        // El punto 0 de la segunda parte se coloca sobre el punto 1 de la primera.
        let (glyf, hmtx) = glyf(&[triangle(), compound(&[(0x22, 0, &[0, 0]), (0, 0, &[1, 0])])]);
        assert_eq!(starts(&glyf.outline(1, &[], &hmtx)), [(0.0, 0.0), (100.0, 0.0)]);
    }

    #[test]
    fn un_glifo_que_se_contiene_no_cuelga() {
        let part = (0x22, 0, &[0u8, 0][..]);
        let (glyf, hmtx) = glyf(&[compound(&[part, part, part, (0x02, 0, &[0, 0])])]);
        assert!(glyf.outline(0, &[], &hmtx).is_empty());
    }

    #[test]
    fn las_partes_enormes_no_se_multiplican() {
        // Veinte mil puntos iguales caben en 170 bytes: la bandera dice que se repite y que las coordenadas no cambian.
        let mut huge = be(&[1, 0, 0, 0, 0, 79 * 256 - 1, 0]);
        huge.extend([0x39, 255].repeat(79));
        let parts =
            |count: usize| compound(&[&vec![(0x22, 0, &[0u8, 0][..]); count - 1][..], &[(0x02, 0, &[0, 0])]].concat());
        let (glyf, hmtx) = glyf(&[huge, parts(3), parts(2000)]);
        assert_eq!([0, 1].map(|glyph| starts(&glyf.outline(glyph, &[], &hmtx)).len()), [1, 3]);
        assert_eq!(starts(&glyf.outline(2, &[], &hmtx)).len(), 6, "serían cuarenta millones de puntos");
    }

    #[test]
    fn las_partes_enormes_y_rotas_tambien_cuentan() {
        // Lo mismo, pero le faltan las coordenadas: hay que leer todas las banderas para descubrirlo.
        let mut huge = be(&[1, 0, 0, 0, 0, 79 * 256 - 1, 0]);
        huge.extend([0x09, 255].repeat(79));
        let part = (0x22, 0, &[0u8, 0][..]);
        let (glyf, hmtx) = glyf(&[huge, compound(&[&vec![part; 1999][..], &[(0x02, 0, &[0, 0])]].concat())]);
        let mut loader = Loader::new(&glyf, &hmtx, &[]);
        assert!(loader.load(1, 0).is_some_and(|contours| contours.points.is_empty()));
        assert_eq!(loader.points_left, 0, "a la séptima parte se deja de leer");
    }

    #[test]
    fn sin_puntos_en_la_curva() {
        // Cuatro controles en cuadrado: un círculo hecho de cuatro arcos.
        let p = Point::new;
        let mut path = Path::new();
        let square = [p(0.0, 0.0), p(2.0, 0.0), p(2.0, 2.0), p(0.0, 2.0)];
        add_contour(&mut path, &square, &[false; 4]);
        assert_eq!(path.cmds()[0], PathCmd::MoveTo(p(0.0, 1.0)));
        assert_eq!(path.cmds().iter().filter(|c| matches!(c, PathCmd::QuadTo(..))).count(), 4);
        assert_eq!(path.current(), Some(p(0.0, 1.0)));
    }

    #[test]
    fn datos_estropeados() {
        faro_base::rng::check("glyf", 3000, |rng| {
            let mut glyphs = vec![triangle(), compound(&[(0x22, 0, &[10, 20]), (0x0a, 1, &[50, 0xf6, 0x20, 0])])];
            for g in &mut glyphs {
                for _ in 0..rng.below(4) {
                    let i = rng.below(g.len());
                    g[i] = rng.below(256) as u8;
                }
                g.truncate(rng.below(g.len() * 2));
            }
            let (glyf, hmtx) = glyf(&glyphs);
            for g in 0..3 {
                glyf.outline(g, &[], &hmtx);
            }
        });
    }
}
