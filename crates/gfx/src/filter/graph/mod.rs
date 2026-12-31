//! Grafos de efectos: los `<filter>` de SVG.
//!
//! En una cadena cada efecto sale del anterior. En un `<filter>`, de los que se quiera, y además cada uno tiene su propia zona. Aquí se va de
//! atrás hacia delante para saber qué parte de cada resultado hace falta, y solo se calcula esa: una franja de la pantalla no paga por el resto.

mod color;
mod light;
mod noise;
mod ops;
mod plan;

use std::fmt;
use std::sync::Arc;

use faro_base::{Color, Point, Rect};

pub use light::{Light, Lighting, Reflection};
pub use noise::Turbulence;
pub use ops::{Convolution, EdgeMode};
pub(crate) use plan::Plan;

use super::ColorMatrix;
use crate::blend::BlendMode;
use crate::canvas::Canvas;

/// Varios efectos que se alimentan unos de otros. El resultado es el del último; sin ninguno, no se ve nada.
///
/// Las medidas están en el espacio del usuario. Si el lienzo está girado o inclinado, las zonas se agrandan hasta ser rectángulos derechos, y los
/// efectos que miran hacia un lado concreto (luces, ruido, mosaicos) no giran con él.
///
/// ```
/// use std::sync::Arc;
/// use faro_base::{Color, Point, Rect};
/// use faro_gfx::{Canvas, Effect, Filter, FilterGraph, FilterInput, FilterNode, Layer, Surface};
///
/// // Lo dibujado, encima de una copia suya movida.
/// let area = Rect::new(0.0, 0.0, 40.0, 40.0);
/// let node = |effect, inputs| FilterNode { effect, inputs, area, is_linear: false };
/// let graph = FilterGraph {
///     region: area,
///     nodes: vec![
///         node(Effect::Offset(Point::new(10.0, 0.0)), vec![FilterInput::Alpha]),
///         node(Effect::Merge, vec![FilterInput::Node(0), FilterInput::Graphic]),
///     ],
/// };
/// let mut surface = Surface::new(40, 40);
/// let mut canvas = Canvas::new(&mut surface);
/// canvas.push_layer(&Layer { filters: vec![Filter::Graph(Arc::new(graph))], ..Layer::default() });
/// canvas.fill_rect(Rect::new(5.0, 5.0, 10.0, 10.0), Color::WHITE);
/// canvas.pop_layer();
/// assert_eq!(surface.pixel(14, 10), Some([255; 4]));
/// assert_eq!(surface.pixel(16, 10), Some([0, 0, 0, 255]));
/// ```
#[derive(Debug, Clone)]
pub struct FilterGraph {
    /// Fuera de aquí no se ve nada, ni lo de partida.
    pub region: Rect,
    /// Los efectos, cada uno detrás de los que usa.
    pub nodes: Vec<FilterNode>,
}

impl PartialEq for FilterGraph {
    /// Solo es igual a sí mismo: compararlos de verdad costaría más que repetir el dibujo.
    fn eq(&self, other: &FilterGraph) -> bool {
        std::ptr::eq(self, other)
    }
}

/// Un efecto de un [`FilterGraph`].
#[derive(Debug, Clone)]
pub struct FilterNode {
    /// Qué hace.
    pub effect: Effect,
    /// De dónde salen sus datos.
    pub inputs: Vec<FilterInput>,
    /// Su zona: lo que se sale de ella se pierde.
    pub area: Rect,
    /// Trabaja con luz lineal, que es lo que dice `color-interpolation-filters` si no se cambia.
    pub is_linear: bool,
}

/// Lo que usa un efecto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterInput {
    /// Lo dibujado: `SourceGraphic`.
    Graphic,
    /// Su silueta en negro: `SourceAlpha`.
    Alpha,
    /// El resultado de un efecto anterior, por su posición. Si no es anterior, no es nada.
    Node(usize),
}

/// Lo que hace cada elemento de un `<filter>`.
#[derive(Debug, Clone)]
pub enum Effect {
    /// `feBlend` y `feComposite`: la primera entrada sobre la segunda.
    Blend(BlendMode),
    /// `feComposite` con `operator="arithmetic"`: `k1·a·b + k2·a + k3·b + k4`.
    Arithmetic([f32; 4]),
    /// `feColorMatrix`.
    Color(ColorMatrix),
    /// `feComponentTransfer`: una tabla por canal, sobre el color sin premultiplicar.
    Transfer(Box<[[u8; 256]; 4]>),
    /// `feConvolveMatrix`.
    Convolve(Convolution),
    /// `feDiffuseLighting` y `feSpecularLighting`.
    Light(Lighting),
    /// `feDisplacementMap`: mueve la primera entrada según los colores de la segunda.
    Displace {
        /// Lo que se mueve entre un color y el contrario.
        scale: f32,
        /// Qué canal mueve en horizontal y cuál en vertical: 0 es el rojo y 3 el alfa.
        channels: [usize; 2],
    },
    /// `feDropShadow`.
    Shadow {
        /// Lo que se mueve la sombra.
        offset: Point,
        /// Desviación típica de su desenfoque en cada eje.
        sigma: [f32; 2],
        /// Su color.
        color: Color,
    },
    /// `feFlood`.
    Flood(Color),
    /// `feGaussianBlur`, con la desviación típica de cada eje.
    Blur([f32; 2]),
    /// `feImage`.
    Picture(Arc<dyn FilterPicture>),
    /// `feMerge`: todas las entradas, una encima de otra.
    Merge,
    /// `feMorphology`: engorda (positivo) o adelgaza (negativo).
    Spread([f32; 2]),
    /// `feOffset`.
    Offset(Point),
    /// `feTile`: repite la zona de la entrada.
    Tile,
    /// `feTurbulence`.
    Turbulence(Turbulence),
}

/// Lo que dibuja un `feImage`.
pub trait FilterPicture: Send + Sync {
    /// Lo dibuja en su sitio, en el espacio del usuario.
    fn draw(&self, canvas: &mut Canvas<'_>);
}

impl fmt::Debug for dyn FilterPicture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("FilterPicture")
    }
}
