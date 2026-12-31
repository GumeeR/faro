//! Efectos que se aplican a una capa entera.

mod blur;
mod color;
mod graph;
mod lines;
mod morphology;
mod shadow;
mod zone;

use std::sync::Arc;

use faro_base::{Affine, Color, Point, Rect, Sides};

pub use color::ColorMatrix;
pub use graph::{
    Convolution, EdgeMode, Effect, FilterGraph, FilterInput, FilterNode, FilterPicture, Light, Lighting, Reflection,
    Turbulence,
};
pub(crate) use zone::Zone;

use crate::pixel::{CLEAR, Pixel, premultiply, unpremultiply};
use crate::rect::{outset, shift};
use crate::surface::Surface;
use crate::vector::Matrix;
use blur::Boxes;
use graph::Plan;
use shadow::Cast;

/// Una sombra: la silueta de lo dibujado, movida, desenfocada y de un solo color.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shadow {
    /// Cuánto se mueve.
    pub offset: Point,
    /// Desviación típica del desenfoque. En `drop-shadow()` y en canvas es la mitad del radio.
    pub sigma: f32,
    /// Cuánto crece la silueta por cada lado antes de desenfocarla; negativo, mengua.
    pub spread: f32,
    /// Color. Su opacidad multiplica la de la silueta.
    pub color: Color,
    /// Solo la sombra, sin lo que la proyecta.
    pub only: bool,
}

/// Un efecto. Las medidas están en el espacio del usuario y crecen con la transformación que haya al abrir la capa.
#[derive(Debug, Clone, PartialEq)]
pub enum Filter {
    /// Desenfoque gaussiano, con la desviación típica de cada eje. `blur(5px)` en CSS es `Blur { x: 5.0, y: 5.0 }`.
    Blur {
        /// En horizontal.
        x: f32,
        /// En vertical.
        y: f32,
    },
    /// Sombra.
    Shadow(Shadow),
    /// Cambio de color. Si van varios seguidos, solo se redondea a 8 bits después del último.
    Color(ColorMatrix),
    /// Una tabla por canal, sobre el color sin premultiplicar: `feComponentTransfer`, y también la forma de pasar de sRGB
    /// a luz lineal y volver, que es donde trabajan por omisión los filtros de SVG.
    Transfer(Box<[[u8; 256]; 4]>),
    /// Engorda (positivo) o adelgaza (negativo) lo dibujado, en rectángulos: `feMorphology`.
    Spread {
        /// En horizontal.
        x: f32,
        /// En vertical.
        y: f32,
    },
    /// Convierte la capa en máscara: su alfa pasa a ser la luminancia de lo dibujado. Con una capa en modo
    /// [`DestinationIn`](crate::BlendMode::DestinationIn), es `mask-type: luminance`.
    Luminance,
    /// Varios efectos que se alimentan unos de otros: un `<filter>` de SVG.
    Graph(Arc<FilterGraph>),
}

/// Un efecto con las medidas ya en píxeles.
#[derive(Debug, Clone)]
enum Step {
    Blur([Option<Boxes>; 2]),
    Shadow(Cast),
    Color(Vec<ColorMatrix>),
    Transfer(Box<[[u8; 256]; 4]>),
    Spread([i32; 2]),
    Luminance,
    Graph(Box<Plan>),
}

/// De dónde sale cada píxel del resultado de un efecto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Reach {
    /// Lo que se mueve lo dibujado.
    shift: [i32; 2],
    /// Cuánto se mira, además, hacia cada lado.
    sides: Sides<i32>,
}

/// Pasa medidas del espacio del usuario a píxeles.
struct Units {
    transform: Affine,
    matrix: Matrix,
}

impl Units {
    fn new(m: &Affine) -> Units {
        Units { transform: *m, matrix: Matrix::from(m) }
    }

    /// Una gaussiana transformada tiene estas desviaciones en los ejes de la pantalla. Con giros que no sean de un cuarto
    /// de vuelta y desviaciones distintas se pierde su inclinación.
    fn along(&self, x: f32, y: f32) -> [f64; 2] {
        let (m, x, y) = (&self.matrix, f64::from(x), f64::from(y));
        [(m.a * x).hypot(m.c * y), (m.b * x).hypot(m.d * y)]
    }

    fn boxes(&self, x: f32, y: f32) -> [Option<Boxes>; 2] {
        self.along(x, y).map(Boxes::new)
    }

    fn pixels(&self, x: f32, y: f32) -> [i32; 2] {
        let [w, h] = self.along(x, y).map(|v| v.min(f64::from(MAX_SPREAD)).round() as i32);
        [if x < 0.0 { -w } else { w }, if y < 0.0 { -h } else { h }]
    }
}

/// Una cadena de efectos preparada para una transformación.
#[derive(Debug, Clone, Default)]
pub(crate) struct Chain {
    steps: Vec<Step>,
}

impl Chain {
    pub fn new(filters: &[Filter], m: &Affine) -> Chain {
        let units = Units::new(m);
        let mut steps: Vec<Step> = Vec::new();
        for filter in filters {
            match filter {
                Filter::Blur { x, y } => steps.push(Step::Blur(units.boxes(*x, *y))),
                Filter::Shadow(s) => {
                    let by = units.matrix.apply_vector(s.offset.into());
                    let (spread, boxes) = (units.pixels(s.spread, s.spread), units.boxes(s.sigma, s.sigma));
                    steps.push(Step::Shadow(Cast::new(by, spread, boxes, s.color, s.only)));
                }
                Filter::Color(matrix) => match steps.last_mut() {
                    Some(Step::Color(run)) => run.push(*matrix),
                    _ => steps.push(Step::Color(vec![*matrix])),
                },
                Filter::Transfer(tables) => steps.push(Step::Transfer(tables.clone())),
                Filter::Spread { x, y } => steps.push(Step::Spread(units.pixels(*x, *y))),
                Filter::Luminance => steps.push(Step::Luminance),
                Filter::Graph(graph) => steps.push(Step::Graph(Box::new(Plan::new(graph, &units)))),
            }
        }
        Chain { steps }
    }

    /// Verdadero si no hace nada.
    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    /// Encoge los efectos que miran más lejos de lo que se permite, empezando por el último, que es el que más se nota.
    pub fn fit(&mut self, margins: &mut Margins) {
        for step in self.steps.iter_mut().rev() {
            if let Step::Graph(plan) = step {
                // Es todo o nada: lo que mira está dentro de su zona, así que encogerlo no ahorraría mucho.
                plan.fit(margins.size, margins.most);
                continue;
            }
            while !margins.take(step.reach().sides) {
                step.shrink();
            }
        }
    }

    /// Las zonas por las que pasa una capa para que lo que cae en `visible` salga bien: primero la que hay que dibujar y
    /// después la que ha de dar cada paso.
    pub fn route(&self, visible: Rect<i32>) -> Vec<Rect<i32>> {
        let mut route = vec![visible];
        for step in self.steps.iter().rev() {
            let wanted = route[route.len() - 1];
            route.push(match step {
                Step::Graph(plan) => plan.source(wanted),
                _ => {
                    let Reach { shift: by, sides } = step.reach();
                    outset(shift(wanted, by.map(i32::saturating_neg)), sides)
                }
            });
        }
        route.reverse();
        route
    }

    /// Aplica la cadena a lo dibujado y da lo que cae en la última zona de su [`route`](Self::route). Cada paso calcula
    /// solo la suya.
    pub fn run(&self, mut drawn: Zone<4>, route: &[Rect<i32>]) -> Zone<4> {
        for (step, wanted) in self.steps.iter().zip(&route[1..]) {
            drawn = step.run(drawn, *wanted);
        }
        drawn
    }
}

impl Step {
    fn reach(&self) -> Reach {
        let around = |[x, y]: [i32; 2]| Reach { shift: [0, 0], sides: Sides::new(y, x, y, x) };
        match self {
            Step::Blur(boxes) => around(blur::reach(boxes)),
            Step::Shadow(cast) => cast.reach(),
            // También para adelgazar hay que mirar los vecinos.
            Step::Spread(by) => around(by.map(i32::abs)),
            Step::Color(_) | Step::Transfer(_) | Step::Luminance | Step::Graph(_) => around([0, 0]),
        }
    }

    /// Reduce el efecto para que no mire tan lejos. Repitiéndolo se llega a que no mire ningún píxel vecino.
    fn shrink(&mut self) {
        match self {
            Step::Blur(boxes) => *boxes = boxes.map(|b| b.and_then(Boxes::smaller)),
            Step::Shadow(cast) => cast.shrink(),
            Step::Spread(by) => *by = by.map(shorter),
            Step::Color(_) | Step::Transfer(_) | Step::Luminance | Step::Graph(_) => {}
        }
    }

    /// El resultado en la zona `wanted`, o en la parte de ella que no queda transparente.
    fn run(&self, drawn: Zone<4>, wanted: Rect<i32>) -> Zone<4> {
        match self {
            Step::Blur(boxes) => blur::blur(drawn.view(), boxes, wanted),
            Step::Shadow(cast) => cast.run(drawn, wanted),
            Step::Spread(by) => morphology::spread(drawn.view(), *by, wanted),
            Step::Color(matrices) => recolor(drawn, wanted, |pixels| color::apply(pixels, matrices)),
            Step::Transfer(tables) => recolor(drawn, wanted, |pixels| transfer(pixels, tables)),
            Step::Luminance => recolor(drawn, wanted, color::luminance),
            Step::Graph(plan) => plan.run(drawn, wanted),
        }
    }
}

/// Una distancia menor en píxeles enteros, hacia cero.
fn shorter(v: i32) -> i32 {
    v * 3 / 4
}

/// Cambia cada canal según su tabla, sin premultiplicar.
fn transfer(pixels: &mut [Pixel], tables: &[[u8; 256]; 4]) {
    for p in pixels {
        let straight = unpremultiply(*p);
        *p = premultiply(std::array::from_fn(|c| tables[c][straight[c] as usize]));
    }
}

/// Cambia cada píxel por separado.
fn recolor(drawn: Zone<4>, wanted: Rect<i32>, change: impl Fn(&mut [Pixel])) -> Zone<4> {
    let mut nothing = [CLEAR];
    change(&mut nothing);
    // Si lo transparente deja de serlo, el resultado llena toda la zona aunque no haya nada dibujado.
    let zone = if nothing == [CLEAR] { drawn.rect().intersect(&wanted).unwrap_or_default() } else { wanted };
    let mut out = drawn.moved_to(zone);
    change(out.pixels_mut());
    out
}

/// Lo más que se engorda una figura, en píxeles.
const MAX_SPREAD: i32 = 1024;

/// Lo que pueden mirar alrededor los efectos de todas las capas abiertas.
///
/// Un desenfoque necesita lo que hay alrededor de la zona visible, y una sombra lo que hay al otro lado. Con varios efectos
/// seguidos, o en capas anidadas, esos márgenes se suman, y con un desplazamiento de miles de píxeles en los dos ejes
/// harían falta gigabytes. Por eso tienen un tope común: la zona ampliada no pasa de [`MAX_AREA`](Self::MAX_AREA) píxeles o
/// de cuatro veces la superficie. Chromium limita cada lado al doble del mayor de la superficie, o a 2048 píxeles.
///
/// Un efecto que no quepa se encoge. Lo que no se puede hacer es quitarle solo los píxeles que faltan: en una baldosa
/// faltarían otros, y han de salir todas iguales. Por eso mismo se cuenta con las medidas de la superficie entera.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Margins {
    /// Medidas de la zona, con los márgenes que ya se han concedido.
    size: [f64; 2],
    most: f64,
}

impl Margins {
    /// Lo que se deja crecer a una superficie pequeña: 16 MB.
    const MAX_AREA: f64 = (1u64 << 22) as f64;

    /// Lado que se le supone, como mucho, a la superficie. Si es la de una página de cien mil píxeles de alto, lo que se
    /// dibuja a la vez es una baldosa.
    const MAX_SIDE: f64 = 4096.0;

    /// Sin nada concedido todavía.
    pub fn new(surface: &Rect<i32>) -> Margins {
        let size = [surface.width, surface.height].map(|v| f64::from(v).clamp(1.0, Margins::MAX_SIDE));
        Margins { size, most: (4.0 * size[0] * size[1]).max(Margins::MAX_AREA) }
    }

    /// Concede unos márgenes, si caben.
    fn take(&mut self, by: Sides<i32>) -> bool {
        let Sides { top, right, bottom, left } = by.map(f64::from);
        let size = [self.size[0] + left + right, self.size[1] + top + bottom];
        let fits = size == self.size || size[0] * size[1] <= self.most;
        if fits {
            self.size = size;
        }
        fits
    }
}

impl Filter {
    /// Aplica el efecto a una superficie, sin cambiar sus medidas y con las del efecto en píxeles: para los filtros de SVG,
    /// que combinan resultados intermedios.
    pub fn apply(&self, surface: &mut Surface) {
        let rect = surface.rect();
        let chain = Chain::new(std::slice::from_ref(self), &Affine::IDENTITY);
        let drawn = Zone::from_pixels(rect, surface.pixels().to_vec());
        let result = chain.run(drawn, &[rect, rect]).moved_to(rect);
        surface.pixels_mut().copy_from_slice(result.pixels());
    }

    /// `brightness()` de CSS: 0 es negro, 1 no cambia nada.
    pub fn brightness(amount: f32) -> Filter {
        Filter::Color(ColorMatrix::brightness(amount))
    }

    /// `contrast()` de CSS: 0 es gris, 1 no cambia nada.
    pub fn contrast(amount: f32) -> Filter {
        Filter::Color(ColorMatrix::contrast(amount))
    }

    /// `grayscale()` de CSS: con 1, sin color.
    pub fn grayscale(amount: f32) -> Filter {
        Filter::Color(ColorMatrix::grayscale(amount))
    }

    /// `sepia()` de CSS.
    pub fn sepia(amount: f32) -> Filter {
        Filter::Color(ColorMatrix::sepia(amount))
    }

    /// `saturate()` de CSS: 0 es sin color, 1 no cambia nada.
    pub fn saturate(amount: f32) -> Filter {
        Filter::Color(ColorMatrix::saturate(amount))
    }

    /// `hue-rotate()` de CSS, en radianes.
    pub fn hue_rotate(radians: f32) -> Filter {
        Filter::Color(ColorMatrix::hue_rotate(radians))
    }

    /// `invert()` de CSS: con 1, el negativo.
    pub fn invert(amount: f32) -> Filter {
        Filter::Color(ColorMatrix::invert(amount))
    }

    /// `opacity()` de CSS.
    pub fn opacity(amount: f32) -> Filter {
        Filter::Color(ColorMatrix::opacity(amount))
    }

    /// `drop-shadow()` de CSS.
    pub fn drop_shadow(offset: Point, sigma: f32, color: Color) -> Filter {
        Filter::Shadow(Shadow { offset, sigma, spread: 0.0, color, only: false })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::rect::area;

    const SCREEN: Rect<i32> = Rect::new(0, 0, 1920, 1080);

    fn shadow(x: f32, y: f32, only: bool) -> Filter {
        Filter::Shadow(Shadow { offset: Point::new(x, y), sigma: 0.0, spread: 0.0, color: Color::BLACK, only })
    }

    /// Las zonas por las que pasa una baldosa de una superficie.
    fn route(filters: &[Filter], surface: Rect<i32>, tile: Rect<i32>) -> Vec<Rect<i32>> {
        let mut chain = Chain::new(filters, &Affine::IDENTITY);
        chain.fit(&mut Margins::new(&surface));
        chain.route(tile)
    }

    #[test]
    fn los_margenes_son_los_que_piden_los_efectos() {
        let blur = Filter::Blur { x: 10.0, y: 0.0 };
        let zones = route(&[blur, shadow(-30.0, 5.0, false)], SCREEN, Rect::new(100, 100, 50, 50));
        // La sombra que va hacia la izquierda sale de lo que hay a la derecha, y tres cajas de 19 llegan a 27 píxeles.
        let blurred = 27;
        assert_eq!(zones[2], Rect::new(100, 100, 50, 50));
        assert_eq!(zones[1], Rect::from_edges(100, 95, 180, 150));
        assert_eq!(zones[0], Rect::from_edges(100 - blurred, 95, 180 + blurred, 150));
    }

    #[test]
    fn por_mucho_que_pidan_la_zona_tiene_tope() {
        let small = Rect::new(0, 0, 64, 52);
        let far = shadow(16_000.0, 16_000.0, false);
        let chains = [
            vec![far.clone()],
            vec![far.clone(), far.clone(), shadow(-1e9, 1e9, false), far],
            vec![Filter::Blur { x: 500.0, y: 500.0 }; 100],
            vec![Filter::Spread { x: 1e9, y: -1e9 }; 100],
            vec![shadow(f32::INFINITY, 1e38, false), Filter::Blur { x: f32::INFINITY, y: f32::NAN }],
        ];
        for filters in &chains {
            for (surface, most) in [(small, Margins::MAX_AREA), (SCREEN, 4.0 * area(&SCREEN) as f64)] {
                for zone in &route(filters, surface, surface) {
                    assert!(area(zone) as f64 <= most, "{zone:?} para {surface:?}");
                    assert!(zone.contains_rect(&surface), "lo que se ve no se recorta nunca");
                }
            }
        }
    }

    #[test]
    fn una_pagina_altisima_no_da_derecho_a_mas_margen() {
        let page = Rect::new(0, 0, 1000, 400_000);
        let zones = route(&vec![Filter::Blur { x: 500.0, y: 500.0 }; 100], page, Rect::new(0, 200_000, 1000, 256));
        assert!(area(&zones[0]) as f64 <= 4.0 * 1000.0 * Margins::MAX_SIDE, "{:?}", zones[0]);
    }

    #[test]
    fn una_sombra_sola_no_gasta_margen_por_lejos_que_caiga() {
        let zones = route(&[shadow(1e7, -1e7, true)], SCREEN, SCREEN);
        assert_eq!(zones[0], SCREEN.translate(Point::new(-10_000_000, 10_000_000)));
        assert!(route(&[shadow(1e30, 0.0, true)], SCREEN, SCREEN)[0].is_empty(), "fuera del mundo no hay nada");
    }

    #[test]
    fn un_desenfoque_que_no_cabe_se_queda_en_el_mayor_que_cabe() {
        let small = Rect::new(0, 0, 100, 100);
        let whole = route(&[Filter::Blur { x: 300.0, y: 300.0 }], small, small);
        assert_eq!(whole[0].width, 100 + 2 * 845, "este cabe");
        let cut = route(&[Filter::Blur { x: 500.0, y: 500.0 }], small, small);
        assert!((1500..2048).contains(&cut[0].width), "{:?}", cut[0]);
    }

    #[test]
    fn las_baldosas_reciben_la_parte_que_les_toca() {
        faro_base::rng::check("ruta por baldosas", 200, |rng| {
            let mut number = || (rng.f32() - 0.5) * [10.0, 1000.0, 1e5][rng.below(3)];
            let filters = [
                Filter::Blur { x: number().abs(), y: number().abs() },
                shadow(number(), number(), true),
                shadow(number(), number(), false),
                Filter::Spread { x: number(), y: number() },
            ];
            let tile = Rect::new(rng.below(1800) as i32, rng.below(1000) as i32, 64, 64);
            let (of_tile, of_whole) = (route(&filters, SCREEN, tile), route(&filters, SCREEN, SCREEN));
            assert!(of_tile.iter().zip(&of_whole).all(|(t, w)| t.is_empty() || w.contains_rect(t)));
        });
    }
}
