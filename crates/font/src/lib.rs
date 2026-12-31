//! Fuentes TrueType y OpenType: contornos, composición de texto y catálogo del sistema.
//!
//! De lo que pide CSS a glifos colocados hay tres pasos, y cada uno se puede usar suelto:
//!
//! - [`FontContext`] sabe qué fuentes hay, elige la que toca a cada carácter y compone el texto con ellas. Es lo que usa la
//!   maquetación.
//! - [`Font`] es una fuente a un tamaño: da medidas, dibujos y emoji, y compone un tramo de una sola escritura.
//! - [`Face`] y [`FontFile`] son la fuente sin tamaño y el archivo del que sale.
//!
//! ```
//! use faro_font::{Direction, FaceRule, Family, FontContext, FontRequest};
//!
//! let fonts = FontContext::empty();
//! let data = std::fs::read("tests/datos/faro-test.ttf")?;
//! fonts.add(FaceRule::new("Prueba"), data)?;
//!
//! let request = FontRequest::new(Family::Named("prueba".into()), 20.0);
//! let metrics = *fonts.primary(&request).metrics();
//! assert_eq!((metrics.ascent, metrics.descent), (16.0, 4.0));
//!
//! let text = "año";
//! let runs = fonts.shape(&request, text, 0..text.len(), Direction::LeftToRight);
//! let glyphs = &runs[0].glyphs;
//! assert_eq!(glyphs.iter().map(|g| g.advance).sum::<f32>(), 60.0);
//! assert_eq!(glyphs[2].cluster, 3, "la eñe ocupa dos bytes");
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # A quién se imita
//!
//! La referencia es Chromium en macOS, que junta tres programas: Blink decide la fuente de cada carácter, HarfBuzz compone
//! y CoreText dibuja y da las fuentes alternativas. Donde no coinciden entre sí se sigue al que se encarga de esa parte.
//! Las fuentes de Apple traen sus propias tablas, y se usan como lo hace HarfBuzz: `morx` si no hay `GSUB`, `kerx` y
//! `kern` si no hay `GPOS`, `trak` para el espaciado de `system-ui` y `hvgl` para los dibujos de PingFang.
//!
//! # Qué no hace
//!
//! - Los metadatos de WOFF y WOFF2, ni una fuente que ocupe más de 64 MB al descomprimirla: es [`Error::Packed`].
//! - Texto en vertical: no se leen `vhea`, `vmtx` ni `VORG`.
//! - Emoji que no sean de `sbix` o de la versión 0 de `COLR`: ni `COLR` 1, ni `CBDT`, ni `SVG`. El glifo se dibuja con su
//!   contorno, si lo tiene.
//! - Instrucciones de ajuste a la rejilla (`fpgm`, `prep`, CFF): macOS tampoco las ejecuta.
//! - Fuentes que solo son mapas de bits, como `NISC18030.ttf`, y las Type 1 sueltas.
//! - `STAT` solo sirve para saber si se aplica `trak`; los nombres de las variantes salen de `fvar`.
//! - No se puede apagar `text-spacing-trim`, ni recortar un signo por quedar al final de la línea.
//! - Si dos reglas `@font-face` de la misma familia cubren pesos que se solapan sin ser iguales, gana la última. En
//!   Chromium depende del orden de una tabla de dispersión.
//! - Si a la fuente le falta una marca de una sílaba, la sílaba entera se busca en otra. Chromium se queda en la primera y
//!   dibuja un cuadro en lugar de la marca.

mod bytes;
mod caps;
mod catalog;
mod color;
mod compose;
mod container;
mod context;
mod emoji;
mod error;
mod face;
mod families;
mod file;
mod font;
mod instance;
mod itemize;
mod library;
mod matching;
mod metrics;
mod request;
mod shape;
mod synth;
mod tables;
mod tag;
mod ucd;
mod web;
mod words;

pub use color::{ColorGlyph, ColorLayer, GlyphImage};
pub use context::{FontContext, OpenFont, ShapedRun};
pub use error::Error;
pub use face::Face;
pub use file::FontFile;
pub use font::{Font, Glyph, RunStyle};
pub use metrics::{FontMetrics, MetricsOverride};
pub use request::{Caps, Family, FontRequest, GenericFamily, Slope, Synthesis};
pub use shape::{Direction, Feature};
pub use tables::fvar::Axis;
pub use tag::Tag;
pub use ucd::Script;
pub use web::{FaceId, FaceRule, FaceSlope, best_rules};

/// Número de un glifo dentro de su fuente. El cero es siempre `.notdef`, el cuadro de «carácter desconocido».
pub type GlyphId = u16;
