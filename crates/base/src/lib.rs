//! Lo que comparten todas las crates de Faro: geometría, colores, trazados, imágenes, JSON, azar reproducible y cuánto va a durar la memoria.
//!
//! No sabe nada de la web. Si algo solo le interesa a una crate, su sitio no es este.
//!
//! ```
//! use faro_base::{Color, Lu, Path, Rect};
//!
//! let caja = Rect::new(10.0, 10.0, 100.0, 50.0);
//! let trazado = Path::rounded_rect(caja, [8.0; 4]);
//! assert_eq!(trazado.bounds(), Some(caja));
//!
//! // La maquetación no usa coma flotante: tres tercios de 100 px nunca pasan de 100 px.
//! let tercio = Lu::px(100).percent(33.333_333);
//! assert!(tercio * 3 <= Lu::px(100));
//! assert_eq!(Color::from_rgba8(255, 0, 0, 255), Color::rgb(1.0, 0.0, 0.0));
//! ```

mod color;
mod geom;
pub mod hash;
mod image;
pub mod json;
pub mod lifespan;
mod path;
pub mod rng;
mod unit;

pub use color::Color;
pub use geom::{Affine, Point, Rect, Scalar, Sides, Size};
pub use image::Image;
pub use json::Json;
pub use path::{FillRule, Path, PathCmd};
pub use rng::Rng;
pub use unit::Lu;
