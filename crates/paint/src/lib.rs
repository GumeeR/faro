//! Del árbol de cajas a los píxeles.
//!
//! [`paint`] recorre las cajas en el orden de apilamiento de CSS y escribe una [`DisplayList`]: rectángulos, letras, imágenes y sombras, con lo que
//! recorta y transforma a cada cosa. [`Rasterizer`] la dibuja por franjas en varios hilos. La lista no guarda nada de la página: se puede dibujar
//! las veces que haga falta, y en otro hilo, mientras la página sigue cambiando. [`DisplayList::update_since`] dice cómo pasar de un dibujo al siguiente:
//! qué se puede copiar porque solo se ha movido, y qué hay que repetir con [`Rasterizer::draw_parts`]. Con [`DisplayList::float`] los vídeos no se
//! dibujan: se dejan huecos para que los ponga el sistema.
//!
//! [`unroll`] escribe además lo que hay alrededor de lo que se ve, y devuelve un [`Roll`]: de él sale la lista de dibujo con cada caja con barra donde se le
//! diga ([`Roll::through`]), sin volver a la página. Lo que se mueve con cada una va en coordenadas propias, así que al desplazarla no cambia ninguna orden.
//!
//! Lo que se anima solo con transformaciones y opacidad también va en coordenadas propias. Se escribe con cómo está a cada hora ([`Motion`]), y [`Roll::at`]
//! lo pone donde le toca.
//!
//! Lo que se gira con perspectiva no cabe en una matriz plana. Se dibuja de frente en una lámina aparte, y se pone inclinada, como si se viera por una lente;
//! lo de un mismo contexto 3D se ordena antes por su profundidad.
//!
//! # Lo que no hace
//!
//! - `::first-letter` y `box-decoration-break: clone`.
//! - Los filtros, máscaras y recortes de SVG (`url(#…)`) en un pseudoelemento, o en `backdrop-filter`. En los elementos los resuelve
//!   [`resolve_effects`], y quien llama los guarda y los da con [`PaintSource::effects`].

mod builder;
mod changes;
mod depth;
mod glass;
mod glyphs;
mod lens;
mod list;
mod motion;
mod moves;
mod painter;
mod raster;
mod roll;
mod sheet;
mod source;

pub use builder::Builder;
pub use list::{
    ClipId, DisplayList, Draw, Drawing, Film, Group, Item, Paint, Picture, Radii, Shape, SpaceId, Text, Tiles,
};
pub use motion::Update;
pub use moves::{Motion, Pose, Sweep};
pub use painter::controls::slider_axis;
pub use painter::effects::{filters, resolve_effects};
pub use painter::media::{MediaPart, media_along, media_part_at};
pub use painter::{Overview, Scene, paint};
pub use raster::Rasterizer;
pub use roll::{Roll, Scroller, unroll};
pub use source::{Control, Level, MediaBar, PaintSource};
