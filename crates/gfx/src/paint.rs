//! Con qué se pinta.

use faro_base::Color;

use crate::gradient::{Gradient, GradientShader};
use crate::pattern::{ImageShader, Pattern};
use crate::pixel::Pixel;
use crate::projection::{Projected, ProjectedShader};
use crate::vector::Matrix;

/// Lo que rellena una figura, un trazo o una máscara.
///
/// Todas las operaciones del lienzo aceptan directamente un [`Color`], un `&`[`Gradient`] o un [`Pattern`]. Los degradados
/// y los motivos están en el espacio del usuario: se transforman con el lienzo, no con la figura.
#[derive(Debug, Clone, Copy)]
pub enum Paint<'a> {
    /// Un color.
    Color(Color),
    /// Un degradado.
    Gradient(&'a Gradient),
    /// Una imagen.
    Pattern(Pattern<'a>),
    /// Una imagen en perspectiva.
    Projected(Projected<'a>),
}

impl From<Color> for Paint<'_> {
    fn from(color: Color) -> Self {
        Paint::Color(color)
    }
}

impl<'a> From<&'a Gradient> for Paint<'a> {
    fn from(gradient: &'a Gradient) -> Self {
        Paint::Gradient(gradient)
    }
}

impl<'a> From<Pattern<'a>> for Paint<'a> {
    fn from(pattern: Pattern<'a>) -> Self {
        Paint::Pattern(pattern)
    }
}

impl<'a> From<Projected<'a>> for Paint<'a> {
    fn from(image: Projected<'a>) -> Self {
        Paint::Projected(image)
    }
}

/// Una pintura preparada para una transformación y una opacidad.
#[derive(Debug)]
pub(crate) enum Shader<'a> {
    Color(Pixel),
    Gradient(GradientShader<'a>),
    Image(Box<ImageShader<'a>>),
    Projected(Box<ProjectedShader<'a>>),
}

impl<'a> Shader<'a> {
    /// `None` si no hay color que dar, por ejemplo porque la transformación aplasta el plano.
    pub fn new(paint: Paint<'a>, m: &Matrix, opacity: f32) -> Option<Shader<'a>> {
        match paint {
            Paint::Color(color) => Some(Shader::Color(color.fade(opacity).to_premultiplied8())),
            Paint::Gradient(gradient) => GradientShader::new(gradient, m, opacity).map(Shader::Gradient),
            Paint::Pattern(pattern) => ImageShader::new(&pattern, m, opacity).map(|s| Shader::Image(Box::new(s))),
            Paint::Projected(image) => ProjectedShader::new(&image, m, opacity).map(|s| Shader::Projected(Box::new(s))),
        }
    }

    /// Calcula los píxeles de la fila `y` a partir de la columna `x`. Un mismo píxel recibe siempre el mismo color, empiece
    /// donde empiece el tramo.
    pub fn shade(&self, x: i32, y: i32, out: &mut [Pixel]) {
        match self {
            Shader::Color(color) => out.fill(*color),
            Shader::Gradient(gradient) => gradient.shade(x, y, out),
            Shader::Image(image) => image.shade(x, y, out),
            Shader::Projected(image) => image.shade(x, y, out),
        }
    }
}
