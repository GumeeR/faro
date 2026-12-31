//! Del árbol de cajas a los píxeles.
//!
//! [`paint`] recorre las cajas en el orden de apilamiento de CSS y escribe una [`DisplayList`]: rectángulos, letras, imágenes y sombras, con lo que
//! recorta y transforma a cada cosa. [`Rasterizer`] la dibuja por franjas en varios hilos. La lista no guarda nada de la página: se puede dibujar
//! las veces que haga falta, y en otro hilo, mientras la página sigue cambiando. [`DisplayList::update_since`] dice cómo pasar de un dibujo al siguiente:
//! qué se puede copiar porque solo se ha movido, y qué hay que repetir con [`Rasterizer::draw_parts`]. Con [`DisplayList::float`] los vídeos no se
//! dibujan: se dejan huecos para que los ponga el sistema.
//!
//! # Lo que no hace
//!
//! - Perspectiva: las transformaciones en 3D se aplanan.
//! - `::first-letter` y `box-decoration-break: clone`.
//! - Los filtros, máscaras y recortes de SVG (`url(#…)`) en un pseudoelemento, o en `backdrop-filter`. En los elementos los resuelve
//!   [`resolve_effects`], y quien llama los guarda y los da con [`PaintSource::effects`].

mod changes;
mod glass;
mod glyphs;
mod list;
mod motion;
mod painter;
mod raster;
mod source;

pub use list::{
    Builder, ClipId, DisplayList, Draw, Drawing, Film, Group, Item, Paint, Picture, Radii, Shape, SpaceId, Text, Tiles,
};
pub use motion::Update;
pub use painter::controls::slider_axis;
pub use painter::effects::{filters, resolve_effects};
pub use painter::media::{MediaPart, media_along, media_part_at};
pub use painter::{Overview, Scene, paint};
pub use raster::Rasterizer;
pub use source::{Control, Level, MediaBar, PaintSource};
