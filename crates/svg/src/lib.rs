//! Dibujo de SVG.
//!
//! [`compile`] recorre un `<svg>` con sus estilos ya calculados y saca un [`Drawing`]: un árbol de figuras que no depende ya del documento, se puede
//! mandar a otro hilo y se dibuja a cualquier tamaño. Quien llama dice, con [`Source`], de dónde salen los estilos, las fuentes y las imágenes.
//!
//! [`Effects`] hace lo mismo con los recortes, las máscaras y los filtros que un elemento de HTML toma de un SVG con `url(#…)`.
//!
//! Un `<use>` puede copiar algo de otro archivo: quien llama da su documento y sus estilos ([`File`]), y de él no sale nada que no sea dibujo.
//!
//! Lo que copia un `<use>` se resuelve al compilar, así que un dibujo tiene un máximo de figuras: unos cuantos `<use>` anidados bastan para pedir
//! miles de millones.

mod build;
mod drawing;
mod effects;
mod figure;
mod file;
mod filters;
mod glyphs;
mod markers;
mod paint;
mod shapes;
pub mod smoothing;
mod text;
mod units;
mod view;

pub use build::{Source, compile};
pub use drawing::{Drawing, Picture};
pub use effects::Effects;
pub use figure::Figure;
pub use file::{Elsewhere, File};
pub use filters::css_filter;
pub use glyphs::ColorGlyphs;
pub use units::numbers;
