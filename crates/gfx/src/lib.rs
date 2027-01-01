//! Rasterizador 2D por software.
//!
//! Dibuja sobre una [`Surface`] todo lo que hace falta para pintar una página, un SVG o un `<canvas>`: trazados rellenos y
//! con línea, degradados, imágenes, texto ya convertido en máscaras, mezclas, recortes, capas y filtros. No sabe nada de
//! CSS, de fuentes ni de formatos de imagen.
//!
//! ```
//! use faro_base::{Color, FillRule, Path, Point, Rect};
//! use faro_gfx::{Canvas, Filter, Gradient, Layer, Stop, Stroke, Surface};
//!
//! let mut surface = Surface::new(200, 120);
//! let mut canvas = Canvas::new(&mut surface);
//! canvas.fill(Color::WHITE);
//!
//! // Un disco con un degradado y su sombra.
//! let shadow = Filter::drop_shadow(Point::new(0.0, 4.0), 3.0, Color::rgba(0.0, 0.0, 0.0, 0.4));
//! canvas.push_layer(&Layer { filters: vec![shadow], ..Layer::default() });
//! let stops = [Stop::new(0.0, Color::from_hex(0xf7b32b)), Stop::new(1.0, Color::from_hex(0xf0592b))];
//! let sunset = Gradient::linear(Point::new(0.0, 20.0), Point::new(0.0, 100.0), &stops);
//! let disc = Path::ellipse(Point::new(60.0, 60.0), 40.0, 40.0);
//! canvas.fill_path(&disc, FillRule::NonZero, &sunset);
//! canvas.pop_layer();
//!
//! // Y un rectángulo de línea discontinua, medio transparente.
//! canvas.set_opacity(0.5);
//! let dashed = Stroke { dash: vec![6.0, 4.0], ..Stroke::new(3.0) };
//! canvas.stroke_path(&Path::rect(Rect::new(120.0, 30.0, 60.0, 60.0)), &dashed, Color::BLACK);
//!
//! assert_eq!(surface.pixel(0, 0), Some([255, 255, 255, 255]));
//! assert!(surface.pixel(60, 60).unwrap()[2] < 60, "en mitad del disco no hay casi azul");
//! ```
//!
//! `cargo run --release -p faro-gfx --example lamina -- lamina.ppm` dibuja una muestra de cada cosa.
//!
//! # Cómo está hecho
//!
//! - El **color** va en 8 bits por canal, premultiplicado, y se mezcla en sRGB sin pasar por luz lineal, como en los
//!   navegadores. Los degradados llevan un tramado que oculta los escalones.
//! - La **cobertura** de un píxel es el área que ocupa la figura en él, calculada con rectas y no con muestras. Donde un
//!   trazado se solapa consigo mismo se resuelve qué parte está dentro, también en mitad de un píxel. Entre dos figuras
//!   distintas que se tocan, no: cada una se mezcla por su cuenta, y si comparten un borde suave se adivina el fondo.
//! - Una superficie se puede dibujar **por baldosas**, y en varios hilos: con [`Surface::bands`] si se tiene entera, o con
//!   [`Surface::as_tile_of`] si cada una tiene su memoria. El mismo dibujo repetido en todas da los mismos píxeles, bit a
//!   bit, que hecho de una vez. Por eso todo lo que se decide para ahorrar trabajo o memoria mira la superficie entera y
//!   nunca la baldosa.
//! - El **texto** llega como [`Mask`]: la letra se rasteriza una vez por fracción de píxel y se dibuja muchas con
//!   [`Canvas::draw_masks`]. No se realza el contraste: Chromium en macOS tampoco lo hace.
//!
//! Un canvas de JavaScript guarda su [`Surface`] y su estado, y abre un [`Canvas`] para cada operación; el recorte vigente
//! se lleva de una a otra con [`Canvas::clip`] y [`Canvas::set_clip`]. Sus sombras y su `filter` son capas que se abren antes
//! de poner la transformación, porque no crecen con ella.
//!
//! # Topes
//!
//! Una página decide el tamaño de casi todo lo que se dibuja, y un número disparatado no debe agotar la memoria ni el
//! tiempo. Nada de lo que se reserva depende solo de lo que pida: pasado un tope, el dibujo pierde calidad. En una página
//! normal no se alcanza ninguno.
//!
//! | Qué | Hasta dónde | Y a partir de ahí |
//! |---|---|---|
//! | [`Surface`] | 2²⁰ píxeles de lado y 2²⁸ en total (1 GB) | [`Surface::try_new`] da `None` |
//! | Capas abiertas a la vez | 8 veces la superficie, o 2²⁴ píxeles (64 MB) | se dibuja en la de debajo, sin filtros |
//! | Lo que miran alrededor los filtros | 4 veces la superficie, o 2²² píxeles | el desenfoque mengua y la sombra lejana desaparece |
//! | Un [`FilterGraph`] | lo mismo a la vez, 256 efectos y 2³⁰ cuentas | no se aplica |
//! | [`Filter::Spread`] y la extensión de una sombra | 1024 píxeles | no crece más |
//! | Recortes suaves apilados | 2²⁷ píxeles entre todos | solo se recorta al rectángulo |
//! | Rectas de un trazado | 2²⁰ (50 MB) | los solapes de los bordes se aproximan |
//! | Cortes de las curvas | 2²² al rellenar y 2¹⁹ en una línea | se parten en menos rectas |
//! | Extremos y esquinas redondas de una línea | 2²² puntos | cada media vuelta se hace con ocho rectas |
//! | Guiones | un millón, o menos si son enormes | la línea sale continua, como en Chromium |
//! | [`Stroke::outline`] | 65 536 guiones | la línea sale continua |
//! | Sombra de caja | 2¹⁸ trozos de esquina | se calcula en franjas más gruesas |
//! | [`Mask`] | [`Mask::MAX_SIDE`] píxeles de lado | sale vacía |
//!
//! Aparte queda lo que entrega quien llama: un trazado ocupa lo que ocupen sus instrucciones, y muchas superficies vivas a
//! la vez, lo que sumen.
//!
//! # Lo que no hace
//!
//! - Dibujar directamente en perspectiva: el lienzo solo tiene transformaciones afines. Lo que se incline se dibuja de frente en otra
//!   [`Surface`] y se pone con [`Projected`].
//! - Más de 8 bits por canal, ni otros espacios de color. Un degradado que CSS pida en otro (`in oklab`) se imita con más
//!   paradas.
//! - Suavizado de texto por subpíxeles de color.
//! - Ampliar imágenes con interpolación cúbica, que es lo que hace Chromium con `imageSmoothingQuality = "high"`:
//!   [`Sampling::Smooth`] es la calidad media.
//! - Girar los efectos de un [`FilterGraph`] que miran hacia un lado (luces, mosaicos, convoluciones) cuando el lienzo está
//!   girado: su resultado sale derecho.
//! - `backdrop-filter` de una vez: [`Canvas::snapshot`] explica cómo.

mod blend;
mod canvas;
mod clip;
mod composite;
mod coverage;
mod filter;
mod gradient;
mod mask;
mod paint;
mod pattern;
mod pixel;
mod projection;
mod raster;
mod rect;
mod scratch;
mod soft_box;
mod stroke;
mod surface;
mod vector;

pub use blend::BlendMode;
pub use canvas::{BoxShadow, Canvas, ImageOptions, Layer};
pub use clip::Clip;
pub use filter::{
    ColorMatrix, Convolution, EdgeMode, Effect, Filter, FilterGraph, FilterInput, FilterNode, FilterPicture, Light,
    Lighting, Reflection, Shadow, Turbulence,
};
pub use gradient::{Gradient, Interpolation, Spread, Stop};
pub use mask::Mask;
pub use paint::Paint;
pub use pattern::{Extend, Pattern, Sampling};
pub use pixel::Pixel;
pub use projection::{Projected, Projection};
pub use stroke::{LineCap, LineJoin, Stroke};
pub use surface::{Surface, Tile};
