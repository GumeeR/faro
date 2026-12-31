//! Colores: cómo se escriben, cómo se mezclan y a qué píxel corresponden (CSS Color 4 y 5).

mod mix;
mod named;
mod parse;
mod space;

pub use parse::{parse_absolute_color, parse_legacy_color};
pub use space::ColorSpace;

pub(crate) use mix::{HueMethod, interpolate as interpolate_colors};
pub(crate) use named::SystemColor;
pub(crate) use parse::parse_interpolation;

use std::sync::Arc;

use super::calc::Node;
use super::measures::to_f32;
use super::{Animate, Blend, CssWriter, Magnify, ToComputed, ToCss};
use crate::context::ComputeContext;

/// Bandera de alfa ausente en [`AbsoluteColor::missing`].
const MISSING_ALPHA: u8 = 1 << 3;

/// Color del que se sabe todo: espacio, componentes y opacidad.
///
/// Conserva el espacio en el que se escribió porque `getComputedStyle` lo enseña: `oklch(0.7 0.1 200)` se lee igual.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AbsoluteColor {
    /// Espacio de los componentes.
    pub space: ColorSpace,
    /// Componentes, en las unidades de [`ColorSpace`].
    pub components: [f32; 3],
    /// Opacidad, de 0 a 1.
    pub alpha: f32,
    /// Bit `i`: el componente `i` se escribió `none`. El 3 es el alfa. Su valor guardado es cero.
    missing: u8,
}

impl AbsoluteColor {
    /// `transparent`.
    pub const TRANSPARENT: AbsoluteColor = AbsoluteColor::rgba(0.0, 0.0, 0.0, 0.0);
    /// Negro opaco.
    pub const BLACK: AbsoluteColor = AbsoluteColor::rgba(0.0, 0.0, 0.0, 1.0);

    /// El valor inicial de `color`, que depende del esquema claro u oscuro del elemento.
    pub(crate) fn initial_text(dark: bool) -> AbsoluteColor {
        AbsoluteColor::from_rgba32(SystemColor::CanvasText.rgba(dark))
    }

    /// Color sRGB con componentes de 0 a 1.
    pub const fn rgba(r: f32, g: f32, b: f32, alpha: f32) -> AbsoluteColor {
        AbsoluteColor { space: ColorSpace::Rgb, components: [r, g, b], alpha, missing: 0 }
    }

    /// A partir de `0xRRGGBBAA`.
    pub const fn from_rgba32(v: u32) -> AbsoluteColor {
        const fn byte(v: u32) -> f32 {
            (v & 255) as f32 / 255.0
        }
        AbsoluteColor::rgba(byte(v >> 24), byte(v >> 16), byte(v >> 8), byte(v))
    }

    fn new(space: ColorSpace, components: [f64; 3], alpha: f64, missing: u8) -> AbsoluteColor {
        AbsoluteColor { space, components: components.map(to_f32), alpha: to_f32(alpha).clamp(0.0, 1.0), missing }
    }

    /// Verdadero si el componente se escribió `none`.
    pub fn is_missing(&self, component: usize) -> bool {
        self.missing & (1 << component) != 0
    }

    fn wide(&self) -> [f64; 3] {
        self.components.map(f64::from)
    }

    /// El mismo color en otro espacio. Los componentes ausentes cuentan como cero.
    pub fn to_space(&self, space: ColorSpace) -> AbsoluteColor {
        let mut out = AbsoluteColor::new(
            space,
            space::convert(self.space, space, self.wide()),
            f64::from(self.alpha),
            self.missing & MISSING_ALPHA,
        );
        if space == self.space {
            out.missing = self.missing;
        }
        out
    }

    /// El color que hay que pintar: sRGB, con lo que se sale de la gama recortado.
    pub fn to_srgb(&self) -> faro_base::Color {
        let [r, g, b] = self.to_space(ColorSpace::Rgb).components.map(|v| v.clamp(0.0, 1.0));
        if self.is_legacy() {
            // Los colores de siempre se redondean a 8 bits, como si se hubieran escrito en hexadecimal.
            let [r, g, b] = [r, g, b].map(|v| (v * 255.0).round() / 255.0);
            return faro_base::Color::rgba(r, g, b, self.alpha);
        }
        faro_base::Color::rgba(r, g, b, self.alpha)
    }

    /// Escrito con la sintaxis de CSS Color 3 y sin componentes ausentes.
    pub(crate) fn is_legacy(&self) -> bool {
        matches!(self.space, ColorSpace::Rgb | ColorSpace::Hsl | ColorSpace::Hwb) && self.missing == 0
    }
}

impl From<faro_base::Color> for AbsoluteColor {
    fn from(c: faro_base::Color) -> AbsoluteColor {
        AbsoluteColor::rgba(c.r, c.g, c.b, c.a)
    }
}

impl ToCss for AbsoluteColor {
    fn to_css(&self, w: &mut CssWriter) {
        if self.is_legacy() {
            return self.write_legacy(w);
        }
        let space = if self.space == ColorSpace::Rgb { ColorSpace::Srgb } else { self.space };
        if space.uses_color_function() {
            w.raw("color(");
            w.raw(space.name());
            w.char(' ');
        } else {
            w.raw(space.name());
            w.char('(');
        }
        for (i, value) in self.components.iter().enumerate() {
            if i > 0 {
                w.char(' ');
            }
            if self.is_missing(i) {
                w.raw("none");
                continue;
            }
            if value.abs() == f32::MAX {
                w.raw(if *value > 0.0 { "calc(infinity)" } else { "calc(-infinity)" });
                continue;
            }
            w.number_js(f64::from(*value));
            if matches!(space, ColorSpace::Hsl | ColorSpace::Hwb) && i > 0 {
                w.char('%');
            }
        }
        if self.is_missing(3) {
            w.raw(" / none");
        } else if self.alpha != 1.0 {
            w.raw(" / ");
            w.number_js(f64::from(self.alpha));
        }
        w.char(')');
    }
}

impl AbsoluteColor {
    /// `rgb(r, g, b)` o `rgba(r, g, b, a)`, con todo redondeado a 8 bits (CSS Color 4 §15.2).
    fn write_legacy(&self, w: &mut CssWriter) {
        let rgb = space::convert(self.space, ColorSpace::Rgb, self.wide());
        // En simple precisión, un valor justo a medio camino entre dos bytes, como 0,7 o 0,9, sigue estándolo al multiplicarlo.
        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as i32;
        let (bytes, alpha) = (rgb.map(|v| byte(v as f32)), byte(self.alpha));
        w.raw(if alpha == 255 { "rgb(" } else { "rgba(" });
        for (i, byte) in bytes.into_iter().enumerate() {
            if i > 0 {
                w.raw(", ");
            }
            w.integer(byte);
        }
        if alpha != 255 {
            // Dos decimales si bastan para recuperar el mismo byte; si no, tres.
            let value = f64::from(alpha) / 255.0;
            let short = (value * 100.0).round() / 100.0;
            let round_trips = (short * 255.0).round() as i32 == alpha;
            w.raw(", ");
            w.number_js(if round_trips { short } else { (value * 1000.0).round() / 1000.0 });
        }
        w.char(')');
    }
}

/// Color calculado. Todavía puede depender de `currentcolor`, porque al heredarse se vuelve a mirar el `color` del hijo.
#[derive(Debug, Clone, PartialEq)]
pub enum Color {
    /// Ya resuelto.
    Absolute(AbsoluteColor),
    /// El valor de `color` del elemento.
    CurrentColor,
    /// Mezcla o transformación en la que interviene `currentcolor`.
    Deferred(Arc<DeferredColor>),
}

/// Expresión de color que solo espera a conocer `currentcolor`.
#[derive(Debug, Clone, PartialEq)]
pub struct DeferredColor(Expression);

#[derive(Debug, Clone, PartialEq)]
enum Expression {
    /// Escrita en la hoja.
    Written(SpecifiedColor),
    /// Mezcla de una animación.
    Animated(Color, Color, Blend),
}

impl DeferredColor {
    fn resolve(&self, current: AbsoluteColor) -> AbsoluteColor {
        match &self.0 {
            Expression::Written(color) => color.evaluate(current),
            Expression::Animated(from, to, blend) => from.resolve(current).mixed(&to.resolve(current), *blend),
        }
    }
}

impl ToCss for DeferredColor {
    fn to_css(&self, w: &mut CssWriter) {
        match &self.0 {
            Expression::Written(color) => color.to_css(w),
            // No hay sintaxis para un punto fuera del segmento, así que el porcentaje se queda en el extremo, ni para una suma.
            Expression::Animated(from, to, blend) => {
                w.raw("color-mix(in srgb, ");
                from.to_css(w);
                w.raw(", ");
                to.to_css(w);
                w.char(' ');
                w.number(if let Blend::Between(t) = blend { t.clamp(0.0, 1.0) * 100.0 } else { 50.0 });
                w.raw("%)");
            }
        }
    }
}

impl Color {
    /// `transparent`.
    pub const TRANSPARENT: Color = Color::Absolute(AbsoluteColor::TRANSPARENT);
    /// Negro opaco.
    pub const BLACK: Color = Color::Absolute(AbsoluteColor::BLACK);

    /// El color, sabiendo cuánto vale `currentcolor`.
    pub fn resolve(&self, current: AbsoluteColor) -> AbsoluteColor {
        match self {
            Color::Absolute(color) => *color,
            Color::CurrentColor => current,
            Color::Deferred(expression) => expression.resolve(current),
        }
    }

    /// Lo mismo, listo para pintar.
    pub fn to_srgb(&self, current: AbsoluteColor) -> faro_base::Color {
        self.resolve(current).to_srgb()
    }
}

impl ToCss for Color {
    fn to_css(&self, w: &mut CssWriter) {
        match (self, w.current_color) {
            (Color::Absolute(color), _) => color.to_css(w),
            (_, Some(current)) => self.resolve(current).to_css(w),
            (Color::CurrentColor, None) => w.raw("currentcolor"),
            (Color::Deferred(expression), None) => expression.to_css(w),
        }
    }
}

impl Animate for Color {
    fn animate(&self, to: &Color, blend: Blend) -> Option<Color> {
        if self == to && matches!(blend, Blend::Between(_)) {
            return Some(self.clone());
        }
        Some(match (self, to) {
            (Color::Absolute(from), Color::Absolute(to)) => Color::Absolute(from.mixed(to, blend)),
            // Hay que esperar a conocer `currentcolor`.
            _ => Color::Deferred(Arc::new(DeferredColor(Expression::Animated(self.clone(), to.clone(), blend)))),
        })
    }
}

/// Color tal como se escribió.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SpecifiedColor {
    Absolute(AbsoluteColor),
    /// Con nombre: se serializa con su nombre y no con `rgb()`.
    Named(&'static str, u32),
    CurrentColor,
    System(SystemColor),
    /// Función con cálculos por resolver o con un color de origen.
    Function(Box<ColorFunction>),
    Mix(Box<mix::Mix>),
    LightDark(Box<[SpecifiedColor; 2]>),
    /// `contrast-color()`: blanco o negro, el que mejor se lea encima.
    Contrast(Box<SpecifiedColor>),
}

/// Componente de una función de color.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Component {
    /// `none`.
    Missing,
    Number(f64),
    Percentage(f64),
    /// En grados.
    Angle(f64),
    /// Canal del color de origen.
    Channel(u8, &'static str),
    Calc(Node),
}

/// `rgb()`, `lab()`, `color()`… con lo que haga falta para evaluarla más tarde.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ColorFunction {
    pub space: ColorSpace,
    /// Color de origen de la sintaxis relativa.
    pub origin: Option<SpecifiedColor>,
    /// Vacío en `alpha(from …)`, que solo cambia la opacidad.
    pub components: Option<[Component; 3]>,
    pub alpha: Option<Component>,
}

impl SpecifiedColor {
    /// Verdadero si su valor depende de `currentcolor`.
    fn uses_current_color(&self) -> bool {
        match self {
            SpecifiedColor::CurrentColor => true,
            SpecifiedColor::Absolute(_) | SpecifiedColor::Named(..) | SpecifiedColor::System(_) => false,
            SpecifiedColor::Function(f) => f.origin.as_ref().is_some_and(SpecifiedColor::uses_current_color),
            SpecifiedColor::Mix(mix) => mix.left.uses_current_color() || mix.right.uses_current_color(),
            SpecifiedColor::LightDark(pair) => pair.iter().any(SpecifiedColor::uses_current_color),
            SpecifiedColor::Contrast(color) => color.uses_current_color(),
        }
    }

    /// Resuelve todo lo que depende del contexto menos `currentcolor`.
    fn compute(&self, cx: &ComputeContext<'_>) -> SpecifiedColor {
        match self {
            SpecifiedColor::Absolute(_) | SpecifiedColor::CurrentColor => self.clone(),
            SpecifiedColor::Named(_, rgb) => {
                SpecifiedColor::Absolute(AbsoluteColor::from_rgba32(if self.is_transparent() {
                    0
                } else {
                    rgb << 8 | 255
                }))
            }
            SpecifiedColor::System(system) => {
                SpecifiedColor::Absolute(AbsoluteColor::from_rgba32(system.rgba(cx.dark)))
            }
            SpecifiedColor::Function(f) => {
                let component = |c: &Component| match c {
                    Component::Calc(node) => Component::from_node(node.compute(cx)),
                    other => other.clone(),
                };
                SpecifiedColor::Function(Box::new(ColorFunction {
                    space: f.space,
                    origin: f.origin.as_ref().map(|o| o.compute(cx)),
                    components: f.components.as_ref().map(|c| c.each_ref().map(component)),
                    alpha: f.alpha.as_ref().map(component),
                }))
            }
            SpecifiedColor::Mix(mix) => SpecifiedColor::Mix(Box::new(mix.compute(cx))),
            SpecifiedColor::LightDark(pair) => pair[usize::from(cx.dark)].compute(cx),
            SpecifiedColor::Contrast(color) => SpecifiedColor::Contrast(Box::new(color.compute(cx))),
        }
    }

    /// Valor final, una vez hecho [`compute`](Self::compute).
    fn evaluate(&self, current: AbsoluteColor) -> AbsoluteColor {
        match self {
            SpecifiedColor::Absolute(color) => *color,
            SpecifiedColor::Named(_, rgb) => AbsoluteColor::from_rgba32(rgb << 8 | 255),
            SpecifiedColor::CurrentColor => current,
            SpecifiedColor::System(system) => AbsoluteColor::from_rgba32(system.rgba(false)),
            SpecifiedColor::Function(f) => f.evaluate(current),
            SpecifiedColor::Mix(mix) => mix.evaluate(current),
            SpecifiedColor::LightDark(pair) => pair[0].evaluate(current),
            SpecifiedColor::Contrast(color) => {
                // El que dé más contraste según WCAG; en caso de empate, el blanco.
                let l = color.evaluate(current).to_srgb().luminance();
                let (white, black) = (1.05 / (l + 0.05), (l + 0.05) / 0.05);
                AbsoluteColor::from_rgba32(if white >= black { 0xffff_ffff } else { 0x0000_00ff })
            }
        }
    }

    /// Verdadero si es de los que se interpolan en sRGB. De las mezclas y los colores relativos sale siempre uno moderno.
    pub fn is_legacy(&self) -> bool {
        match self {
            SpecifiedColor::Absolute(color) => color.is_legacy(),
            SpecifiedColor::Named(..) | SpecifiedColor::CurrentColor | SpecifiedColor::System(_) => true,
            SpecifiedColor::Function(function) => {
                function.origin.is_none()
                    && matches!(function.space, ColorSpace::Rgb | ColorSpace::Hsl | ColorSpace::Hwb)
            }
            SpecifiedColor::Mix(_) => false,
            SpecifiedColor::LightDark(pair) => pair.iter().all(SpecifiedColor::is_legacy),
            SpecifiedColor::Contrast(_) => true,
        }
    }

    fn is_transparent(&self) -> bool {
        matches!(self, SpecifiedColor::Named("transparent", _))
    }
}

impl ToComputed for SpecifiedColor {
    type Computed = Color;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> Color {
        let computed = self.compute(cx);
        match computed {
            SpecifiedColor::Absolute(color) => Color::Absolute(color),
            SpecifiedColor::CurrentColor => Color::CurrentColor,
            other if other.uses_current_color() => Color::Deferred(Arc::new(DeferredColor(Expression::Written(other)))),
            other => Color::Absolute(other.evaluate(AbsoluteColor::BLACK)),
        }
    }
}

/// Valor de la propiedad `color`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum TextColor {
    /// `currentcolor` es aquí el color del padre.
    Color(SpecifiedColor),
    /// `-internal-quirk-inherit`: el color de `<body>`, que es el que toman las tablas en modo de compatibilidad.
    Body,
}

impl TextColor {
    /// Verdadero si deja el texto del color que ya tenía.
    pub fn is_current(&self) -> bool {
        *self == TextColor::Color(SpecifiedColor::CurrentColor)
    }
}

impl super::Parse for TextColor {
    fn parse(p: &mut crate::syntax::Parser<'_>, cx: &crate::context::ParseContext) -> Option<TextColor> {
        if cx.user_agent && p.keyword("-internal-quirk-inherit") {
            return Some(TextColor::Body);
        }
        SpecifiedColor::parse(p, cx).map(TextColor::Color)
    }
}

impl ToCss for TextColor {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            TextColor::Color(color) => color.to_css(w),
            TextColor::Body => w.raw("-internal-quirk-inherit"),
        }
    }
}

impl ToComputed for TextColor {
    type Computed = AbsoluteColor;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> AbsoluteColor {
        match self {
            TextColor::Color(color) => color.to_computed(cx).resolve(*cx.parent.color()),
            TextColor::Body => cx.body_color,
        }
    }
}

impl AbsoluteColor {
    /// Mezcla de una animación. La de los colores antiguos se hace en sRGB; si alguno es de los nuevos, en Oklab (CSS Color 4 §12.1).
    fn mixed(&self, to: &AbsoluteColor, blend: Blend) -> AbsoluteColor {
        if self == to && matches!(blend, Blend::Between(_)) {
            return *self;
        }
        let legacy = self.is_legacy() && to.is_legacy();
        let space = if legacy { ColorSpace::Rgb } else { ColorSpace::Oklab };
        let mut color = mix::interpolate(self, to, blend.weights(), space, mix::HueMethod::Shorter);
        // Una suma puede pasarse de clara: aún falta mezclarla con la del otro fotograma.
        if !legacy && matches!(blend, Blend::Between(_)) {
            color.components[0] = color.components[0].clamp(0.0, 1.0);
        }
        // De un color antiguo sin opacidad no queda ni el tono.
        if legacy && color.alpha <= 0.0 { AbsoluteColor::TRANSPARENT } else { color }
    }
}

impl Magnify for Color {}
impl Magnify for AbsoluteColor {}

impl Animate for AbsoluteColor {
    fn animate(&self, to: &AbsoluteColor, blend: Blend) -> Option<AbsoluteColor> {
        Some(self.mixed(to, blend))
    }
}

impl ToCss for SpecifiedColor {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            SpecifiedColor::Absolute(color) => color.to_css(w),
            SpecifiedColor::Named(name, _) => w.raw(name),
            SpecifiedColor::CurrentColor => w.raw("currentcolor"),
            SpecifiedColor::System(system) => w.raw(system.name()),
            SpecifiedColor::Function(f) => f.to_css(w),
            SpecifiedColor::Mix(mix) => mix.to_css(w),
            SpecifiedColor::LightDark(pair) => {
                w.raw("light-dark(");
                w.list(pair.iter(), ", ");
                w.char(')');
            }
            SpecifiedColor::Contrast(color) => {
                w.raw("contrast-color(");
                color.to_css(w);
                w.char(')');
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_alfa_antiguo_se_escribe_en_ocho_bits() {
        let css = |alpha: f32| AbsoluteColor::rgba(1.0, 1.0, 1.0, alpha).to_css_string();
        assert_eq!(css(0.5), "rgba(255, 255, 255, 0.5)");
        assert_eq!(css(0.123456), "rgba(255, 255, 255, 0.12)");
        assert_eq!(css(0.7), "rgba(255, 255, 255, 0.7)");
        assert_eq!(css(0.9), "rgba(255, 255, 255, 0.9)");
        assert_eq!(css(0.498), "rgba(255, 255, 255, 0.498)");
        assert_eq!(css(0.002), "rgba(255, 255, 255, 0.004)");
        assert_eq!(css(0.001), "rgba(255, 255, 255, 0)");
        assert_eq!(css(0.999), "rgb(255, 255, 255)");
    }

    /// Lo que contesta Chromium.
    #[test]
    fn un_componente_que_falta_en_el_origen_sigue_faltando() {
        let computed = |text: &str| {
            let block = crate::DeclarationBlock::parse(&format!("color: {text}"), &crate::ParseContext::default());
            crate::ComputedStyle::initial().with(&block).computed_text(crate::properties::LonghandId::Color)
        };
        assert_eq!(computed("rgb(from color(srgb 1 0.5 none) r g b)"), "color(srgb 1 0.5 none)");
        assert_eq!(computed("lab(from lch(none 0 10) l a b)"), "lab(none 0 0)");
        assert_eq!(computed("hsl(from hwb(none 20% 10%) h s l)"), "hsl(none 77.7778% 55%)");
        // Solo pasa entre componentes del mismo papel, y al hacer cuentas con él vale cero.
        assert!(!computed("lab(from color(srgb 1 0.5 none) l a b)").contains("none"));
        assert_eq!(computed("rgb(from color(srgb 1 0.5 none) r g calc(b + 51))"), "color(srgb 1 0.5 0.2)");
        assert_eq!(computed("hwb(from color(srgb 1.5 1.2 1.3) h w b)"), "color(srgb 1.5 1.2 1.3)");
        assert_eq!(computed("hwb(0 104% 50%)"), "rgb(172, 172, 172)");
    }

    #[test]
    fn lo_que_se_pinta_cabe_en_srgb() {
        let green = AbsoluteColor::new(ColorSpace::DisplayP3, [0.0, 1.0, 0.0], 1.0, 0);
        assert_eq!(green.to_srgb().to_rgba8(), [0, 255, 0, 255]);
    }

    #[test]
    fn interpolar_con_currentcolor_espera_a_conocerlo() {
        let red = Color::Absolute(AbsoluteColor::rgba(1.0, 0.0, 0.0, 1.0));
        let half = red.animate(&Color::CurrentColor, Blend::Between(0.5)).unwrap();
        let blue = AbsoluteColor::rgba(0.0, 0.0, 1.0, 1.0);
        assert_eq!(half.to_srgb(blue).to_rgba8(), [128, 0, 128, 255]);
    }
}
