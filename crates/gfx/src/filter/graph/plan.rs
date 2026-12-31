//! Un grafo preparado para una transformación: qué parte de cada resultado hace falta, y cómo se calcula.

use std::sync::Arc;

use faro_base::{Affine, Color, Rect, Sides};

use super::super::blur::{self, Boxes};
use super::super::shadow::{Cast, nudge, split};
use super::super::{Units, Zone, color as matrices, morphology, recolor, transfer};
use super::{Effect, FilterGraph, FilterInput, FilterNode, Lighting, color, ops};
use crate::canvas::Canvas;
use crate::pixel::{Pixel, premultiply};
use crate::rect::{FAR, area, enclosing, outset, shift};
use crate::surface::Surface;
use crate::vector::{Matrix, Vec2};

/// Efectos que puede tener un grafo.
const MAX_NODES: usize = 256;
/// Lo que puede costar un grafo, en píxeles sencillos: medio segundo o así.
const MAX_WORK: u64 = 1 << 30;

/// Un grafo con las medidas en píxeles.
#[derive(Debug, Clone)]
pub(crate) struct Plan {
    graph: Arc<FilterGraph>,
    matrix: Affine,
    region: Rect<i32>,
    nodes: Vec<Node>,
    /// No cabe, y se deja lo dibujado como está.
    is_skipped: bool,
}

#[derive(Debug, Clone)]
struct Node {
    op: Op,
    /// Su zona, dentro de la del grafo.
    area: Rect<i32>,
}

/// Lo que cambia de un efecto con la transformación. Lo demás se lee del grafo.
#[derive(Debug, Clone)]
enum Op {
    /// Cada píxel sale de los que están en su mismo sitio.
    Local,
    Blur([Option<Boxes>; 2]),
    Shadow(Cast),
    Spread([i32; 2]),
    /// Los píxeles enteros y la fracción que queda.
    Offset([i32; 2], [u8; 2]),
    Light(Lighting),
    /// Píxeles por unidad en cada eje, con el signo de los ejes.
    Scaled([f32; 2]),
    Tile,
    /// No necesita nada de lo dibujado.
    Source,
    /// Está mal hecho: no se ve nada.
    Nothing,
}

/// Las partes que hacen falta de cada resultado.
struct Needs {
    nodes: Vec<Rect<i32>>,
    graphic: Rect<i32>,
}

/// La zona que ocupa en la pantalla un rectángulo del usuario.
fn on_screen(m: &Matrix, r: Rect) -> Rect<i32> {
    let corners = [(r.x, r.y), (r.right(), r.y), (r.x, r.bottom()), (r.right(), r.bottom())]
        .map(|(x, y)| m.apply(Vec2::new(f64::from(x), f64::from(y))));
    if !corners.iter().all(|c| c.is_finite()) || r.is_empty() {
        return Rect::default();
    }
    let edge = |pick: fn(f64, f64) -> f64, of: fn(&Vec2) -> f64, start: f64| corners.iter().map(of).fold(start, pick);
    // Un borde que casi cae en un píxel entero es que cae: la diferencia es de las cuentas.
    const SLACK: f64 = 1e-3;
    enclosing([
        edge(f64::min, |c| c.x, f64::INFINITY) + SLACK,
        edge(f64::min, |c| c.y, f64::INFINITY) + SLACK,
        edge(f64::max, |c| c.x, f64::NEG_INFINITY) - SLACK,
        edge(f64::max, |c| c.y, f64::NEG_INFINITY) - SLACK,
    ])
}

fn common(a: Rect<i32>, b: Rect<i32>) -> Rect<i32> {
    a.intersect(&b).unwrap_or_default()
}

fn both(a: Rect<i32>, b: Rect<i32>) -> Rect<i32> {
    match (a.is_empty(), b.is_empty()) {
        (true, _) => b,
        (_, true) => a,
        _ => a.union(&b),
    }
}

impl Plan {
    pub fn new(graph: &Arc<FilterGraph>, units: &Units) -> Plan {
        let m = units.matrix;
        let region = on_screen(&m, graph.region);
        let nodes = graph
            .nodes
            .iter()
            .take(MAX_NODES)
            .map(|node| Node { op: Op::new(node, units), area: common(on_screen(&m, node.area), region) });
        Plan {
            matrix: units.transform,
            region,
            nodes: nodes.collect(),
            is_skipped: graph.nodes.len() > MAX_NODES,
            graph: graph.clone(),
        }
    }

    /// Renuncia al grafo si, para una superficie de esas medidas, hacen falta más de `most` píxeles a la vez o demasiadas cuentas.
    pub fn fit(&mut self, surface: [f64; 2], most: f64) {
        // Solo cuentan las medidas: la decisión ha de ser la misma en todas las baldosas.
        let size = surface.map(|v| v.min(f64::from(FAR / 2)) as i32);
        let window = Rect::new(self.region.x, self.region.y, size[0], size[1]);
        self.is_skipped = self.is_skipped || !self.fits(window, most);
    }

    fn fits(&self, window: Rect<i32>, most: f64) -> bool {
        let needs = self.needs(window);
        let areas: Vec<u64> = needs.nodes.iter().map(area).collect();
        let last_use = self.last_uses();
        let (mut live, mut work) = (area(&needs.graphic), 0u64);
        for (i, node) in self.graph.nodes.iter().enumerate() {
            // Lo que se guarda, lo que se calcula y las copias de lo que usa.
            let inputs: u64 = node.inputs.iter().map(|input| self.input_area(*input, i, &areas, &needs)).sum();
            live = live.saturating_add(areas[i]);
            if live.saturating_add(inputs) as f64 > most {
                return false;
            }
            work = work.saturating_add(areas[i].saturating_mul(cost(&node.effect))).saturating_add(inputs);
            live -= (0..i).filter(|j| last_use[*j] == Some(i)).map(|j| areas[j]).sum::<u64>();
        }
        work <= MAX_WORK
    }

    fn input_area(&self, input: FilterInput, user: usize, areas: &[u64], needs: &Needs) -> u64 {
        match input {
            FilterInput::Node(i) => areas.get(i).filter(|_| i < user).copied().unwrap_or(0),
            _ => area(&needs.graphic),
        }
    }

    /// El último efecto que usa cada resultado.
    fn last_uses(&self) -> Vec<Option<usize>> {
        let mut last = vec![None; self.nodes.len()];
        for (user, node) in self.graph.nodes.iter().enumerate().take(last.len()) {
            for input in &node.inputs {
                if let FilterInput::Node(i) = input
                    && *i < user
                {
                    last[*i] = Some(user);
                }
            }
        }
        last
    }

    /// La parte de lo dibujado que hace falta para que lo que cae en `visible` salga bien.
    pub fn source(&self, visible: Rect<i32>) -> Rect<i32> {
        if self.is_skipped { visible } else { self.needs(visible).graphic }
    }

    fn needs(&self, visible: Rect<i32>) -> Needs {
        let mut needs = Needs { nodes: vec![Rect::default(); self.nodes.len()], graphic: Rect::default() };
        if let (Some(last), Some(node)) = (needs.nodes.last_mut(), self.nodes.last()) {
            *last = common(visible, node.area);
        }
        for i in (0..self.nodes.len()).rev() {
            let wanted = needs.nodes[i];
            if wanted.is_empty() {
                continue;
            }
            let FilterNode { effect, inputs, .. } = &self.graph.nodes[i];
            for (k, input) in inputs.iter().enumerate() {
                let whole = self.area_of(*input, i);
                let part = common(self.nodes[i].reach(effect, k, wanted, whole), whole);
                match input {
                    FilterInput::Node(j) if *j < i => needs.nodes[*j] = both(needs.nodes[*j], part),
                    FilterInput::Node(_) => {}
                    FilterInput::Graphic | FilterInput::Alpha => needs.graphic = both(needs.graphic, part),
                }
            }
        }
        needs
    }

    /// Dónde puede haber algo de una entrada del efecto `user`.
    fn area_of(&self, input: FilterInput, user: usize) -> Rect<i32> {
        match input {
            FilterInput::Node(i) if i < user => self.nodes[i].area,
            FilterInput::Node(_) => Rect::default(),
            FilterInput::Graphic | FilterInput::Alpha => self.region,
        }
    }

    /// Lo que se ve en `visible`, en sRGB.
    pub fn run(&self, drawn: Zone<4>, visible: Rect<i32>) -> Zone<4> {
        if self.is_skipped {
            let part = common(drawn.rect(), visible);
            return drawn.moved_to(part);
        }
        let Needs { nodes: wanted, graphic } = self.needs(visible);
        let graphic = {
            let part = common(drawn.rect(), graphic);
            drawn.moved_to(part)
        };
        let last_use = self.last_uses();
        let mut results: Vec<Zone<4>> = Vec::with_capacity(self.nodes.len());
        for (i, node) in self.graph.nodes.iter().enumerate() {
            if wanted[i].is_empty() {
                results.push(Zone::default());
                continue;
            }
            let read = |input: Option<&FilterInput>| {
                let (from, is_linear) = match input {
                    None => return Zone::default(),
                    Some(FilterInput::Alpha) => return graphic.view().map_to(graphic.rect(), |p| [0, 0, 0, p[3]]),
                    Some(FilterInput::Graphic) => (&graphic, false),
                    Some(FilterInput::Node(j)) if *j < i => (&results[*j], self.graph.nodes[*j].is_linear),
                    Some(FilterInput::Node(_)) => return Zone::default(),
                };
                let mut copy = from.clone();
                if is_linear != node.is_linear {
                    color::convert(copy.pixels_mut(), node.is_linear);
                }
                copy
            };
            let result = self.apply(i, wanted[i], read);
            results.push(result);
            // Lo que ya no hace falta no ocupa.
            (0..i).filter(|j| last_use[*j] == Some(i)).for_each(|j| results[j] = Zone::default());
        }
        let mut out = results.pop().unwrap_or_default();
        if self.graph.nodes.last().is_some_and(|node| node.is_linear) {
            color::convert(out.pixels_mut(), false);
        }
        out
    }

    /// Calcula un efecto en la zona `wanted`, o en la parte de ella que no queda transparente.
    fn apply(&self, index: usize, wanted: Rect<i32>, read: impl Fn(Option<&FilterInput>) -> Zone<4>) -> Zone<4> {
        let node = &self.graph.nodes[index];
        let input = |k: usize| read(node.inputs.get(k));
        let own = self.nodes[index].area;
        let paint = |[r, g, b, a]: [f32; 4]| -> Pixel {
            let light = |v: f32| if node.is_linear { color::linear(v) } else { v };
            premultiply([light(r), light(g), light(b), a].map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8))
        };
        match (&node.effect, &self.nodes[index].op) {
            (_, Op::Nothing) => Zone::default(),
            (Effect::Blend(mode), _) => ops::blend(input(0).view(), input(1), *mode, wanted),
            (Effect::Arithmetic(k), _) => ops::arithmetic(input(0).view(), input(1), *k, wanted),
            (Effect::Color(matrix), _) => recolor(input(0), wanted, |pixels| matrices::apply(pixels, &[*matrix])),
            (Effect::Transfer(tables), _) => recolor(input(0), wanted, |pixels| transfer(pixels, tables)),
            (Effect::Merge, _) => node.inputs.iter().fold(Zone::new(wanted), |below, above| {
                ops::blend(read(Some(above)).view(), below, crate::BlendMode::SourceOver, wanted)
            }),
            (Effect::Flood(c), _) => {
                let mut out = Zone::new(wanted);
                out.pixels_mut().fill(paint([c.r, c.g, c.b, c.a]));
                out
            }
            (_, Op::Blur(boxes)) => blur::blur(input(0).view(), boxes, wanted),
            (_, Op::Shadow(cast)) => cast.run(input(0), wanted),
            (_, Op::Spread(by)) => morphology::spread(input(0).view(), *by, wanted),
            (_, Op::Offset(whole, part)) => {
                let still = shift(wanted, whole.map(i32::saturating_neg));
                nudge(input(0), *part, still).translated(*whole)
            }
            (_, Op::Light(light)) => light.run(input(0).view(), own, node.is_linear, wanted),
            (Effect::Convolve(kernel), Op::Scaled(step)) => {
                kernel.run(input(0).view(), step.map(f32::signum), own, wanted)
            }
            (Effect::Displace { scale, channels }, Op::Scaled(step)) => {
                ops::displace(input(0).view(), input(1).view(), step.map(|s| s * scale), *channels, wanted)
            }
            (_, Op::Tile) => {
                let tile = node.inputs.first().map_or_else(Rect::default, |input| self.area_of(*input, index));
                ops::tile(input(0).view(), tile, wanted)
            }
            (Effect::Turbulence(noise), _) => {
                let mut out = Zone::new(wanted);
                let Some(inverse) = Matrix::from(&self.matrix).invert() else { return out };
                for y in wanted.y..wanted.bottom() {
                    for (x, p) in (wanted.x..).zip(out.span_mut(y, wanted.x, wanted.right())) {
                        let at = inverse.apply(Vec2::new(f64::from(x) + 0.5, f64::from(y) + 0.5));
                        // Chromium mira el ruido media unidad más allá del centro de cada píxel.
                        let point = at + Vec2::new(0.5, 0.5);
                        *p = premultiply(noise.at(point).map(|v| (v * 255.0 + 0.5) as u8));
                    }
                }
                out
            }
            (Effect::Picture(picture), _) => {
                let mut surface = Surface::new(wanted.width as u32, wanted.height as u32);
                let mut canvas = Canvas::new(&mut surface);
                canvas.concat(&Affine::translate(-wanted.x as f32, -wanted.y as f32));
                canvas.concat(&self.matrix);
                picture.draw(&mut canvas);
                let mut out = Zone::from_pixels(wanted, surface.pixels().to_vec());
                if node.is_linear {
                    color::convert(out.pixels_mut(), true);
                }
                out
            }
            // Las parejas que faltan no se construyen nunca.
            _ => Zone::default(),
        }
    }
}

impl Op {
    fn new(node: &FilterNode, units: &Units) -> Op {
        let m = units.matrix;
        match &node.effect {
            Effect::Blend(_) | Effect::Arithmetic(_) | Effect::Color(_) | Effect::Transfer(_) | Effect::Merge => {
                Op::Local
            }
            Effect::Flood(_) | Effect::Turbulence(_) | Effect::Picture(_) => Op::Source,
            Effect::Blur([x, y]) => Op::Blur(units.boxes(*x, *y)),
            Effect::Shadow { offset, sigma, color: ink } => {
                let by = m.apply_vector((*offset).into());
                let light = |v: f32| if node.is_linear { color::linear(v) } else { v };
                let ink = Color::rgba(light(ink.r), light(ink.g), light(ink.b), ink.a);
                Op::Shadow(Cast::new(by, [0, 0], units.boxes(sigma[0], sigma[1]), ink, false))
            }
            Effect::Spread([x, y]) => Op::Spread(units.pixels(*x, *y)),
            Effect::Offset(by) => {
                let (whole, part) = split(m.apply_vector((*by).into()));
                Op::Offset(whole, part)
            }
            Effect::Light(light) => {
                let scale = (m.a * m.d - m.b * m.c).abs().sqrt();
                let place = |[x, y, z]: [f32; 3]| {
                    let p = m.apply(Vec2::new(f64::from(x), f64::from(y)));
                    [p.x as f32, p.y as f32, z * scale as f32]
                };
                Op::Light(light.in_pixels(place, scale as f32))
            }
            Effect::Convolve(kernel) if !kernel.is_valid() => Op::Nothing,
            Effect::Convolve(_) | Effect::Displace { .. } => {
                let along = |x: f64, y: f64, sign: f64| (x.hypot(y) * if sign < 0.0 { -1.0 } else { 1.0 }) as f32;
                Op::Scaled([along(m.a, m.b, m.a), along(m.c, m.d, m.d)])
            }
            Effect::Tile => Op::Tile,
        }
    }
}

impl Node {
    /// La parte de la entrada número `input` que hace falta para calcular `wanted`. `whole` es todo lo que hay de ella.
    fn reach(&self, effect: &Effect, input: usize, wanted: Rect<i32>, whole: Rect<i32>) -> Rect<i32> {
        let around = |[x, y]: [i32; 2]| outset(wanted, Sides::new(y, x, y, x));
        match &self.op {
            Op::Local => wanted,
            Op::Source | Op::Nothing => Rect::default(),
            Op::Blur(boxes) => around(blur::reach(boxes)),
            Op::Shadow(cast) => {
                let reach = cast.reach();
                outset(shift(wanted, reach.shift.map(i32::saturating_neg)), reach.sides)
            }
            Op::Spread(by) => around(by.map(i32::abs)),
            Op::Offset(whole, part) => {
                let [left, top] = part.map(|v| i32::from(v > 0));
                outset(shift(wanted, whole.map(i32::saturating_neg)), Sides::new(top, 0, 0, left))
            }
            Op::Light(_) => around([1, 1]),
            Op::Tile => whole,
            Op::Scaled(step) => match effect {
                Effect::Convolve(kernel) => kernel.reach(step.map(f32::signum), self.area, wanted),
                Effect::Displace { scale, .. } if input == 0 => {
                    around(step.map(|s| (s * scale / 2.0).abs().ceil().min(FAR as f32) as i32 + 1))
                }
                _ => wanted,
            },
        }
    }
}

/// Lo que cuesta un píxel de un efecto, comparado con copiarlo.
fn cost(effect: &Effect) -> u64 {
    match effect {
        Effect::Turbulence(noise) => 4 + 16 * u64::from(noise.octaves()),
        Effect::Convolve(kernel) => 4 + 2 * kernel.kernel.len() as u64,
        Effect::Light(_) => 32,
        Effect::Shadow { .. } | Effect::Blur(_) | Effect::Spread(_) => 12,
        Effect::Picture(_) => 8,
        _ => 3,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pixel::CLEAR;
    use faro_base::Point;

    fn plan(nodes: Vec<(Effect, Vec<FilterInput>)>, region: Rect) -> Plan {
        let nodes =
            nodes.into_iter().map(|(effect, inputs)| FilterNode { effect, inputs, area: region, is_linear: false });
        let graph = Arc::new(FilterGraph { region, nodes: nodes.collect() });
        Plan::new(&graph, &Units::new(&Affine::IDENTITY))
    }

    #[test]
    fn solo_se_calcula_lo_que_hace_falta() {
        use FilterInput::*;
        let region = Rect::new(0.0, 0.0, 1000.0, 1000.0);
        let plan = plan(
            vec![
                (Effect::Offset(Point::new(100.0, 0.0)), vec![Graphic]),
                (Effect::Flood(Color::BLACK), vec![]),
                (Effect::Blend(crate::BlendMode::SourceIn), vec![Node(1), Node(0)]),
            ],
            region,
        );
        let tile = Rect::new(200, 300, 50, 10);
        let needs = plan.needs(tile);
        assert_eq!(needs.nodes, [tile; 3]);
        assert_eq!(needs.graphic, Rect::new(100, 300, 50, 10));
        assert!(plan.needs(Rect::new(2000, 0, 5, 5)).graphic.is_empty(), "fuera de la zona no hay nada");
    }

    #[test]
    fn lo_que_no_cabe_se_deja_como_esta() {
        let tile = |side: f32| {
            let nodes = vec![(Effect::Tile, vec![FilterInput::Graphic])];
            let mut plan = plan(nodes, Rect::new(0.0, 0.0, side, side));
            plan.fit([100.0, 100.0], 1e6);
            plan.is_skipped
        };
        assert_eq!([tile(300.0), tile(5000.0)], [false, true]);
        let blurs = |count: usize| {
            let nodes = vec![(Effect::Blur([1.0; 2]), vec![FilterInput::Graphic]); count];
            let mut plan = plan(nodes, Rect::new(0.0, 0.0, 4000.0, 4000.0));
            plan.fit([4000.0, 4000.0], 1e9);
            plan.is_skipped
        };
        assert_eq!([blurs(2), blurs(MAX_NODES + 1)], [false, true]);
    }

    #[test]
    fn sin_efectos_no_se_ve_nada() {
        let rect = Rect::new(0, 0, 4, 4);
        let drawn = Zone::from_pixels(rect, vec![[255; 4]; 16]);
        assert!(plan(Vec::new(), rect.to_f32()).run(drawn, rect).pixels().iter().all(|p| *p == CLEAR));
    }
}
