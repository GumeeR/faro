//! Degradados (CSS Images 4 §3): su escritura y su geometría.

use faro_base::{Point, Size};

use super::color::{AbsoluteColor, Color, HueMethod, interpolate_colors, parse_interpolation};
use super::generic::NonNegative;
use super::macros::{keywords, staged};
use super::numeric::{AngleOrZero, Length, LengthPercentage};
use super::position::{HorizontalSide, SpecifiedPosition, VerticalSide};
use super::{
    Animate, Blend, ColorSpace, Computed, CssWriter, LengthOrPercentage, Magnify, Parse, SpecifiedColor, Stage,
    ToComputed, ToCss,
};
use super::{Position, Specified};
use crate::context::{ComputeContext, ParseContext};
use crate::syntax::Parser;

/// Elemento de la lista de colores.
#[derive(Debug, Clone, PartialEq)]
pub enum GradientItem<C, P> {
    /// Un color, con su sitio si se dio.
    Stop(C, Option<P>),
    /// Punto en el que la mezcla entre los colores vecinos va por la mitad.
    Hint(P),
}

/// Hacia dónde avanza un degradado lineal.
#[derive(Debug, Clone, PartialEq)]
pub enum LineDirection<A> {
    /// Ángulo.
    Angle(A),
    /// Hacia un lado o una esquina.
    Corner(Option<HorizontalSide>, Option<VerticalSide>),
}

keywords! {
    /// Hasta dónde llega un degradado radial.
    pub enum RadialExtent {
        ClosestSide = "closest-side" | "contain",
        ClosestCorner = "closest-corner",
        FarthestSide = "farthest-side",
        FarthestCorner = "farthest-corner" | "cover",
    }
}

staged! {
    /// Forma y tamaño de un degradado radial.
    pub enum RadialShape<S> {
        /// Círculo de ese radio.
        Circle(radius: S::Length),
        /// Elipse de esos semiejes.
        Ellipse(x: S::LengthPercentage, y: S::LengthPercentage),
        /// Círculo que llega hasta un lado o una esquina.
        CircleTo(extent: RadialExtent),
        /// Elipse que llega hasta un lado o una esquina.
        EllipseTo(extent: RadialExtent),
    }
}

/// Colores a lo largo de una línea.
type LineItems<S> = Vec<GradientItem<<S as Stage>::Color, <S as Stage>::LengthPercentage>>;
/// Colores alrededor de un punto.
type AngleItems<S> = Vec<GradientItem<<S as Stage>::Color, <S as Stage>::AnglePercentage>>;

/// Geometría de un degradado, con sus colores.
#[derive(Debug, Clone, PartialEq)]
pub enum GradientKind<S: Stage = Computed> {
    /// `linear-gradient()`.
    Linear {
        /// Dirección en la que avanza.
        direction: LineDirection<S::Angle>,
        /// Colores.
        items: LineItems<S>,
    },
    /// `radial-gradient()`.
    Radial {
        /// Forma y tamaño.
        shape: RadialShape<S>,
        /// Centro.
        center: S::Position,
        /// Colores.
        items: LineItems<S>,
    },
    /// `conic-gradient()`.
    Conic {
        /// Ángulo en el que empieza.
        from: S::Angle,
        /// Centro.
        center: S::Position,
        /// Colores.
        items: AngleItems<S>,
    },
}

/// Un degradado.
#[derive(Debug, Clone, PartialEq)]
pub struct Gradient<S: Stage = Computed> {
    /// Qué clase de degradado es.
    pub kind: GradientKind<S>,
    /// Se repite más allá del último color.
    pub repeating: bool,
    /// Espacio en el que se mezclan los colores, si se dijo.
    interpolation: Option<(ColorSpace, HueMethod)>,
    /// Escrito como `-webkit-linear-gradient()`: el ángulo cero mira a la derecha y gira al revés, y los lados dicen de dónde se
    /// sale y no adónde se va.
    prefixed: bool,
    /// Lo que no se escribió en un `-webkit-radial-gradient()`, que se nota al volver a escribirlo.
    omitted: Omitted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Omitted {
    center: bool,
    shape: bool,
}

/// Lee un degradado si es lo que viene.
impl Parse for Gradient<Specified> {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        p.attempt(|p| {
            let (name, mut args) = p.function()?;
            let lower = name.to_ascii_lowercase();
            let (prefixed, name) = match lower.strip_prefix("-webkit-") {
                Some(rest) => (true, rest),
                None => (false, &*lower),
            };
            let (repeating, name) = match name.strip_prefix("repeating-") {
                Some(rest) => (true, rest),
                None => (false, name),
            };
            let args = &mut args;
            let (kind, interpolation, omitted) = match (name, prefixed) {
                ("linear-gradient", false) => linear(args, cx)?,
                ("linear-gradient", true) => prefixed_linear(args, cx)?,
                ("radial-gradient", false) => radial(args, cx)?,
                ("radial-gradient", true) => prefixed_radial(args, cx)?,
                ("conic-gradient", false) => conic(args, cx)?,
                _ => return None,
            };
            args.finish()?;
            Some(Gradient { kind, repeating, interpolation, prefixed, omitted })
        })
    }
}

type Parsed = (GradientKind<Specified>, Option<(ColorSpace, HueMethod)>, Omitted);

/// Lee lo que va antes de la primera coma: la geometría y `in <espacio>`, en cualquier orden.
fn prelude<'a, T>(
    p: &mut Parser<'a>,
    geometry: impl Fn(&mut Parser<'a>) -> Option<T>,
) -> Option<(Option<T>, Option<(ColorSpace, HueMethod)>)> {
    let mut space = p.attempt(parse_interpolation);
    let shape = p.attempt(geometry);
    if space.is_none() {
        space = p.attempt(parse_interpolation);
    }
    if (shape.is_some() || space.is_some()) && !p.comma() {
        return None;
    }
    Some((shape, space))
}

fn linear(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Parsed> {
    let (direction, space) = prelude(p, |p| {
        if !p.keyword("to") {
            return AngleOrZero::parse(p, cx).map(LineDirection::Angle);
        }
        corner(p, cx)
    })?;
    let direction = direction.unwrap_or(LineDirection::Corner(None, Some(VerticalSide::Bottom)));
    Some((GradientKind::Linear { direction, items: items(p, cx, true)? }, space, Omitted::default()))
}

fn corner<A>(p: &mut Parser<'_>, cx: &ParseContext) -> Option<LineDirection<A>> {
    let mut x = HorizontalSide::parse(p, cx);
    let y = VerticalSide::parse(p, cx);
    if x.is_none() {
        x = HorizontalSide::parse(p, cx);
    }
    (x.is_some() || y.is_some()).then_some(LineDirection::Corner(x, y))
}

fn prefixed_linear(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Parsed> {
    let direction = AngleOrZero::parse(p, cx).map(LineDirection::Angle).or_else(|| p.attempt(|p| corner(p, cx)));
    if direction.is_some() && !p.comma() {
        return None;
    }
    let direction = direction.unwrap_or(LineDirection::Corner(None, Some(VerticalSide::Top)));
    Some((GradientKind::Linear { direction, items: items(p, cx, true)? }, None, Omitted::default()))
}

/// Tamaño y forma: las dos cosas pueden faltar y van en cualquier orden.
fn radial_shape(p: &mut Parser<'_>, cx: &ParseContext, prefixed: bool) -> Option<RadialShape<Specified>> {
    let mut circle = None;
    let mut extent = None;
    let mut size: Option<(LengthPercentage, Option<LengthPercentage>)> = None;
    loop {
        if circle.is_none() && p.keyword("circle") {
            circle = Some(true);
        } else if circle.is_none() && p.keyword("ellipse") {
            circle = Some(false);
        } else if extent.is_none()
            && size.is_none()
            && let Some(found) = p.attempt(|p| {
                // `cover` y `contain` solo valen en la forma antigua.
                let word = p.ident()?;
                let old = matches!(word.to_ascii_lowercase().as_str(), "cover" | "contain");
                (prefixed || !old).then(|| RadialExtent::from_keyword(word)).flatten()
            })
        {
            extent = Some(found);
        } else if extent.is_none()
            && size.is_none()
            && let Some(NonNegative(first)) = NonNegative::<LengthPercentage>::parse(p, cx)
        {
            size = Some((first, NonNegative::<LengthPercentage>::parse(p, cx).map(|v| v.0)));
        } else {
            break;
        }
    }
    match (circle, extent, size) {
        (None, None, None) => None,
        (Some(false), _, Some((_, None))) | (Some(true), _, Some((_, Some(_)))) => None,
        (_, _, Some((x, Some(y)))) => Some(RadialShape::Ellipse(x, y)),
        // El radio de un círculo no puede ser un porcentaje: no se sabría de qué lado.
        (_, _, Some((radius, None))) => {
            let has_percentage = radius.has_percentage();
            (!has_percentage).then_some(RadialShape::Circle(Length(radius.0)))
        }
        (Some(true), extent, None) => Some(RadialShape::CircleTo(extent.unwrap_or(RadialExtent::FarthestCorner))),
        (_, extent, None) => Some(RadialShape::EllipseTo(extent.unwrap_or(RadialExtent::FarthestCorner))),
    }
}

fn radial(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Parsed> {
    let (geometry, space) = prelude(p, |p| {
        let shape = p.attempt(|p| radial_shape(p, cx, false));
        let center = if p.keyword("at") { Some(SpecifiedPosition::parse(p, cx)?) } else { None };
        (shape.is_some() || center.is_some()).then_some((shape, center))
    })?;
    let (shape, center) = geometry.unwrap_or_default();
    let kind = GradientKind::Radial {
        shape: shape.unwrap_or(RadialShape::EllipseTo(RadialExtent::FarthestCorner)),
        center: center.unwrap_or(SpecifiedPosition::CENTER),
        items: items(p, cx, true)?,
    };
    Some((kind, space, Omitted::default()))
}

fn prefixed_radial(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Parsed> {
    let center = SpecifiedPosition::parse(p, cx);
    if center.is_some() && !p.comma() {
        return None;
    }
    let shape = p.attempt(|p| radial_shape(p, cx, true));
    if shape.is_some() && !p.comma() {
        return None;
    }
    let omitted = Omitted { center: center.is_none(), shape: shape.is_none() };
    let kind = GradientKind::Radial {
        shape: shape.unwrap_or(RadialShape::EllipseTo(RadialExtent::FarthestCorner)),
        center: center.unwrap_or(SpecifiedPosition::CENTER),
        items: items(p, cx, true)?,
    };
    Some((kind, None, omitted))
}

fn conic(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Parsed> {
    let (geometry, space) = prelude(p, |p| {
        let from = if p.keyword("from") { Some(AngleOrZero::parse(p, cx)?) } else { None };
        let center = if p.keyword("at") { Some(SpecifiedPosition::parse(p, cx)?) } else { None };
        (from.is_some() || center.is_some()).then_some((from, center))
    })?;
    let (from, center) = geometry.unwrap_or_default();
    let kind = GradientKind::Conic {
        from: from.unwrap_or(AngleOrZero::zero()),
        center: center.unwrap_or(SpecifiedPosition::CENTER),
        items: items(p, cx, true)?,
    };
    Some((kind, space, Omitted::default()))
}

/// Los colores y las indicaciones. Con `double`, un color puede llevar dos posiciones, que equivalen a escribirlo dos veces.
fn items<P: Parse>(
    p: &mut Parser<'_>,
    cx: &ParseContext,
    double: bool,
) -> Option<Vec<GradientItem<SpecifiedColor, P>>> {
    let mut out: Vec<GradientItem<SpecifiedColor, P>> = Vec::new();
    p.comma_list(|p| {
        if let Some(position) = P::parse(p, cx) {
            // Una indicación necesita un color a cada lado.
            if !matches!(out.last(), Some(GradientItem::Stop(..))) || p.is_done() {
                return None;
            }
            out.push(GradientItem::Hint(position));
            return Some(());
        }
        let color = SpecifiedColor::parse(p, cx)?;
        let first = P::parse(p, cx);
        let second = if first.is_some() && double { P::parse(p, cx) } else { None };
        if let Some(second) = second {
            out.push(GradientItem::Stop(color.clone(), first));
            out.push(GradientItem::Stop(color, Some(second)));
        } else {
            out.push(GradientItem::Stop(color, first));
        }
        Some(())
    })?;
    Some(out)
}

impl<C: ToComputed, P: ToComputed> ToComputed for GradientItem<C, P> {
    type Computed = GradientItem<C::Computed, P::Computed>;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> Self::Computed {
        match self {
            GradientItem::Stop(color, position) => {
                GradientItem::Stop(color.to_computed(cx), position.as_ref().map(|p| p.to_computed(cx)))
            }
            GradientItem::Hint(position) => GradientItem::Hint(position.to_computed(cx)),
        }
    }
}

impl ToComputed for Gradient<Specified> {
    type Computed = Gradient;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> Gradient {
        let kind = match &self.kind {
            GradientKind::Linear { direction, items } => GradientKind::Linear {
                direction: match direction {
                    LineDirection::Angle(angle) => LineDirection::Angle(angle.to_computed(cx)),
                    LineDirection::Corner(x, y) => LineDirection::Corner(*x, *y),
                },
                items: items.to_computed(cx),
            },
            GradientKind::Radial { shape, center, items } => GradientKind::Radial {
                shape: shape.to_computed(cx),
                center: center.to_computed(cx),
                items: items.to_computed(cx),
            },
            GradientKind::Conic { from, center, items } => GradientKind::Conic {
                from: from.to_computed(cx),
                center: center.to_computed(cx),
                items: items.to_computed(cx),
            },
        };
        let &Gradient { repeating, interpolation, prefixed, omitted, .. } = self;
        Gradient { kind, repeating, interpolation, prefixed, omitted }
    }
}

impl<C, P: Magnify> Magnify for GradientItem<C, P> {
    fn magnify(&mut self, factor: f32) {
        match self {
            GradientItem::Stop(_, position) => position.magnify(factor),
            GradientItem::Hint(position) => position.magnify(factor),
        }
    }
}

impl Magnify for Gradient {
    fn magnify(&mut self, factor: f32) {
        match &mut self.kind {
            GradientKind::Linear { items, .. } => items.magnify(factor),
            GradientKind::Radial { shape, center, items } => {
                shape.magnify(factor);
                center.magnify(factor);
                items.magnify(factor);
            }
            GradientKind::Conic { center, .. } => center.magnify(factor),
        }
    }
}

impl Animate for Gradient {
    /// Los degradados cambian de golpe, como en los navegadores.
    fn animate(&self, to: &Gradient, _: Blend) -> Option<Gradient> {
        (self == to).then(|| self.clone())
    }
}

// ---------------------------------------------------------------------------------------------- serialización

/// Piezas que hay que reconocer para no escribir lo que ya se sobreentiende.
trait Defaults: Stage {
    fn is_center(position: &Self::Position) -> bool;
    fn is_degrees(angle: &Self::Angle, degrees: f64) -> bool;
    fn is_legacy(color: &Self::Color) -> bool;
}

impl Defaults for Specified {
    fn is_center(position: &SpecifiedPosition) -> bool {
        *position == SpecifiedPosition::CENTER
    }
    fn is_degrees(angle: &AngleOrZero, degrees: f64) -> bool {
        angle.to_absolute() == Some(degrees)
    }
    fn is_legacy(color: &SpecifiedColor) -> bool {
        color.is_legacy()
    }
}

impl Defaults for Computed {
    fn is_center(position: &Position) -> bool {
        *position == Position::percent(50.0, 50.0)
    }
    fn is_degrees(angle: &super::Degrees, degrees: f64) -> bool {
        f64::from(angle.0) == degrees
    }
    fn is_legacy(color: &Color) -> bool {
        match color {
            Color::Absolute(color) => color.is_legacy(),
            Color::CurrentColor => true,
            Color::Deferred(_) => false,
        }
    }
}

impl<C: ToCss, P: ToCss> ToCss for GradientItem<C, P> {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            GradientItem::Stop(color, position) => {
                color.to_css(w);
                if let Some(position) = position {
                    w.part(position);
                }
            }
            GradientItem::Hint(position) => position.to_css(w),
        }
    }
}

/// Espacio en el que se mezclan los colores cuando no se dice: sRGB si todos son de los de siempre y Oklab si no.
fn default_space<'a, S: Defaults, P: 'a>(items: &'a [GradientItem<S::Color, P>]) -> ColorSpace {
    let legacy = items.iter().all(|i| !matches!(i, GradientItem::Stop(c, _) if !S::is_legacy(c)));
    if legacy { ColorSpace::Srgb } else { ColorSpace::Oklab }
}

fn space_of_all<S: Defaults>(gradient: &Gradient<S>) -> ColorSpace {
    match &gradient.kind {
        GradientKind::Linear { items, .. } | GradientKind::Radial { items, .. } => default_space::<S, _>(items),
        GradientKind::Conic { items, .. } => default_space::<S, _>(items),
    }
}

fn write_gradient<S: Defaults>(gradient: &Gradient<S>, w: &mut CssWriter) {
    if gradient.prefixed {
        w.raw("-webkit-");
    }
    if gradient.repeating {
        w.raw("repeating-");
    }
    w.raw(match gradient.kind {
        GradientKind::Linear { .. } => "linear-gradient(",
        GradientKind::Radial { .. } => "radial-gradient(",
        GradientKind::Conic { .. } => "conic-gradient(",
    });
    if gradient.prefixed {
        write_prefixed_geometry(gradient, w);
    } else {
        let start = w.position();
        write_geometry(gradient, w);
        let default = space_of_all(gradient);
        if let Some((space, hue)) = gradient.interpolation
            && (space != default || hue != HueMethod::Shorter)
        {
            w.word("in");
            w.word(space.name());
            if hue != HueMethod::Shorter {
                w.word(hue.name());
                w.word("hue");
            }
        }
        if w.position() > start {
            w.raw(", ");
        }
    }
    match &gradient.kind {
        GradientKind::Linear { items, .. } | GradientKind::Radial { items, .. } => w.list(items, ", "),
        GradientKind::Conic { items, .. } => w.list(items, ", "),
    }
    w.char(')');
}

fn write_geometry<S: Defaults>(gradient: &Gradient<S>, w: &mut CssWriter) {
    match &gradient.kind {
        GradientKind::Linear { direction, .. } => match direction {
            LineDirection::Angle(angle) if S::is_degrees(angle, 180.0) => {}
            LineDirection::Angle(angle) => angle.to_css(w),
            LineDirection::Corner(None, Some(VerticalSide::Bottom)) => {}
            LineDirection::Corner(x, y) => {
                w.raw("to");
                write_corner(w, *x, *y);
            }
        },
        GradientKind::Radial { shape, center, .. } => {
            match shape {
                RadialShape::Circle(radius) => radius.to_css(w),
                RadialShape::Ellipse(x, y) => {
                    x.to_css(w);
                    w.part(y);
                }
                RadialShape::CircleTo(extent) => {
                    w.raw("circle");
                    if *extent != RadialExtent::FarthestCorner {
                        w.part(extent);
                    }
                }
                RadialShape::EllipseTo(RadialExtent::FarthestCorner) => {}
                RadialShape::EllipseTo(extent) => extent.to_css(w),
            }
            write_center::<S>(w, center);
        }
        GradientKind::Conic { from, center, .. } => {
            if !S::is_degrees(from, 0.0) {
                w.raw("from ");
                from.to_css(w);
            }
            write_center::<S>(w, center);
        }
    }
}

/// Los `-webkit-` ponen el centro delante de la forma y llaman de otro modo a los tamaños.
fn write_prefixed_geometry<S: Defaults>(gradient: &Gradient<S>, w: &mut CssWriter) {
    match &gradient.kind {
        GradientKind::Linear { direction: LineDirection::Angle(angle), .. } => angle.to_css(w),
        GradientKind::Linear { direction: LineDirection::Corner(x, y), .. } => write_corner(w, *x, *y),
        GradientKind::Radial { shape, center, .. } => {
            if gradient.omitted.center {
                w.raw("center");
            } else {
                center.to_css(w);
            }
            w.raw(", ");
            if gradient.omitted.shape {
                return;
            }
            let extent = |w: &mut CssWriter, extent: RadialExtent| {
                w.word(match extent {
                    RadialExtent::ClosestSide => "contain",
                    RadialExtent::FarthestCorner => "cover",
                    other => other.as_str(),
                });
            };
            match shape {
                RadialShape::Circle(radius) => radius.to_css(w),
                RadialShape::Ellipse(x, y) => {
                    x.to_css(w);
                    w.part(y);
                }
                RadialShape::CircleTo(to) => {
                    w.raw("circle");
                    extent(w, *to);
                }
                RadialShape::EllipseTo(to) => {
                    w.raw("ellipse");
                    extent(w, *to);
                }
            }
        }
        GradientKind::Conic { .. } => {}
    }
    w.raw(", ");
}

fn write_corner(w: &mut CssWriter, x: Option<HorizontalSide>, y: Option<VerticalSide>) {
    if let Some(x) = x {
        w.part(&x);
    }
    if let Some(y) = y {
        w.part(&y);
    }
}

fn write_center<S: Defaults>(w: &mut CssWriter, center: &S::Position) {
    if !S::is_center(center) {
        w.word("at");
        w.part(center);
    }
}

impl ToCss for Gradient<Specified> {
    fn to_css(&self, w: &mut CssWriter) {
        write_gradient(self, w);
    }
}

impl ToCss for Gradient {
    fn to_css(&self, w: &mut CssWriter) {
        write_gradient(self, w);
    }
}

// ---------------------------------------------------------------------------------------------- geometría

/// Degradado listo para pintar en una caja concreta: puntos en píxeles y colores en sRGB.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedGradient {
    /// Geometría.
    pub geometry: GradientGeometry,
    /// Paradas en orden, con su sitio en la línea del degradado: 0 es el principio y 1 el final, aunque pueden salirse.
    /// Entre dos seguidas basta interpolar en sRGB premultiplicado: las mezclas en otros espacios ya vienen troceadas.
    pub stops: Vec<(f32, faro_base::Color)>,
    /// Se repite desde la primera parada hasta la última.
    pub repeating: bool,
}

/// Geometría de un [`ResolvedGradient`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GradientGeometry {
    /// Avanza de un punto a otro.
    Linear {
        /// Donde está el 0.
        start: Point,
        /// Donde está el 1.
        end: Point,
    },
    /// Se abre desde un centro.
    Radial {
        /// Centro.
        center: Point,
        /// Semiejes: ahí está el 1.
        radii: Size,
    },
    /// Gira alrededor de un centro, en el sentido de las agujas del reloj.
    Conic {
        /// Centro.
        center: Point,
        /// Ángulo del 0, en grados, contando desde arriba.
        from: f32,
    },
}

/// Coloca las paradas en una línea que mide `length`: los píxeles pasan a ser fracciones de ella.
fn place_on_line(items: &[GradientItem<Color, LengthOrPercentage>], length: f32) -> Vec<Placed<'_>> {
    place(items, |p| if length > 0.0 { p.resolve(length) / length } else { p.resolve(0.0) })
}

impl Gradient {
    /// Resuelve la geometría para una caja de ese tamaño. `current` es el valor de `currentcolor`.
    pub fn resolve(&self, size: Size, current: AbsoluteColor) -> ResolvedGradient {
        let (space, hue) = self.interpolation.unwrap_or((space_of_all(self), HueMethod::Shorter));
        let (geometry, placed) = match &self.kind {
            GradientKind::Linear { direction, items } => {
                let (start, end) = self.line(direction, size);
                (GradientGeometry::Linear { start, end }, place_on_line(items, (end - start).length()))
            }
            GradientKind::Radial { shape, center, items } => {
                let center = Point::new(center.x.resolve(size.width), center.y.resolve(size.height));
                let radii = radii(shape, center, size);
                (GradientGeometry::Radial { center, radii }, place_on_line(items, radii.width))
            }
            GradientKind::Conic { from, center, items } => {
                let center = Point::new(center.x.resolve(size.width), center.y.resolve(size.height));
                (GradientGeometry::Conic { center, from: from.0 }, place(items, |p| p.turns()))
            }
        };
        ResolvedGradient { geometry, stops: blend(&placed, space, hue, current), repeating: self.repeating }
    }

    /// Extremos de la línea de un degradado lineal (CSS Images 3 §3.1.2).
    fn line(&self, direction: &LineDirection<super::Degrees>, size: Size) -> (Point, Point) {
        let (w, h) = (size.width, size.height);
        let (sin, cos) = match direction {
            LineDirection::Angle(angle) => {
                let degrees = if self.prefixed { 90.0 - angle.0 } else { angle.0 };
                degrees.to_radians().sin_cos()
            }
            LineDirection::Corner(x, y) => {
                let sx = x.map_or(0.0, |x| if x == HorizontalSide::Right { 1.0 } else { -1.0 });
                let sy = y.map_or(0.0, |y| if y == VerticalSide::Top { 1.0 } else { -1.0 });
                // Hacia una esquina, la línea se inclina para que las otras dos queden justo a medio camino.
                let (dx, dy) = if sx != 0.0 && sy != 0.0 { (sx * h, sy * w) } else { (sx, sy) };
                let length = f32::hypot(dx, dy).max(f32::MIN_POSITIVE);
                let flip = if self.prefixed { -1.0 } else { 1.0 };
                (dx / length * flip, dy / length * flip)
            }
        };
        let half = (w * sin.abs() + h * cos.abs()) / 2.0;
        let center = Point::new(w / 2.0, h / 2.0);
        let offset = Point::new(sin * half, -cos * half);
        (center - offset, center + offset)
    }
}

fn radii(shape: &RadialShape, center: Point, size: Size) -> Size {
    let (left, right) = (center.x.abs(), (size.width - center.x).abs());
    let (top, bottom) = (center.y.abs(), (size.height - center.y).abs());
    let corner = |pick: fn(f32, f32) -> f32| {
        [left, right].iter().flat_map(|x| [top, bottom].map(|y| x.hypot(y))).reduce(pick).unwrap_or(0.0)
    };
    // Una elipse que llega a una esquina guarda la proporción de la que llega al lado.
    let ellipse_to_corner = |rx: f32, ry: f32, dx: f32, dy: f32| {
        if rx == 0.0 || ry == 0.0 {
            return Size::new(0.0, 0.0);
        }
        let k = (dx / rx).hypot(dy / ry);
        Size::new(rx * k, ry * k)
    };
    match shape {
        RadialShape::Circle(radius) => Size::new(radius.0, radius.0),
        RadialShape::Ellipse(x, y) => Size::new(x.resolve(size.width), y.resolve(size.height)),
        RadialShape::CircleTo(extent) => {
            let r = match extent {
                RadialExtent::ClosestSide => left.min(right).min(top).min(bottom),
                RadialExtent::FarthestSide => left.max(right).max(top).max(bottom),
                RadialExtent::ClosestCorner => corner(f32::min),
                RadialExtent::FarthestCorner => corner(f32::max),
            };
            Size::new(r, r)
        }
        RadialShape::EllipseTo(extent) => match extent {
            RadialExtent::ClosestSide => Size::new(left.min(right), top.min(bottom)),
            RadialExtent::FarthestSide => Size::new(left.max(right), top.max(bottom)),
            RadialExtent::ClosestCorner => {
                let (x, y) = (left.min(right), top.min(bottom));
                ellipse_to_corner(x, y, x, y)
            }
            RadialExtent::FarthestCorner => {
                let (x, y) = (left.max(right), top.max(bottom));
                ellipse_to_corner(x, y, x, y)
            }
        },
    }
}

/// Parada colocada: sitio y color, o `None` si es una indicación.
type Placed<'a> = (f32, Option<&'a Color>);

/// Da un sitio a cada parada (CSS Images 3 §3.4.3).
fn place<'a, P>(items: &'a [GradientItem<Color, P>], resolve: impl Fn(&P) -> f32) -> Vec<Placed<'a>> {
    let mut positions: Vec<Option<f32>> = items
        .iter()
        .map(|item| match item {
            GradientItem::Stop(_, position) => position.as_ref().map(&resolve),
            GradientItem::Hint(position) => Some(resolve(position)),
        })
        .collect();
    let last = positions.len().saturating_sub(1);
    if let Some(first) = positions.first_mut() {
        first.get_or_insert(0.0);
    }
    if let Some(end) = positions.get_mut(last) {
        end.get_or_insert(1.0);
    }
    // Ninguna queda por detrás de una anterior.
    let mut max = f32::NEG_INFINITY;
    for position in positions.iter_mut().flatten() {
        max = max.max(*position);
        *position = max;
    }
    // Las que no dicen nada se reparten el hueco entre las que sí.
    let mut i = 0;
    while i < positions.len() {
        if positions[i].is_some() {
            i += 1;
            continue;
        }
        let next = (i..positions.len()).find(|j| positions[*j].is_some()).unwrap_or(last);
        let (from, to) = (positions[i - 1].unwrap_or(0.0), positions[next].unwrap_or(1.0));
        let steps = (next - i + 1) as f32;
        for (k, slot) in positions[i..next].iter_mut().enumerate() {
            *slot = Some(from + (to - from) * (k + 1) as f32 / steps);
        }
        i = next;
    }
    let colors = items.iter().map(|item| if let GradientItem::Stop(color, _) = item { Some(color) } else { None });
    positions.into_iter().map(|p| p.unwrap_or(0.0)).zip(colors).collect()
}

/// Trozos en que se parte una mezcla que no es lineal en sRGB. Con 24 el error no llega a un nivel de 255.
const BLEND_STEPS: usize = 24;

/// Convierte los colores a sRGB y trocea lo que no se pueda interpolar ahí.
fn blend(
    placed: &[Placed<'_>],
    space: ColorSpace,
    hue: HueMethod,
    current: AbsoluteColor,
) -> Vec<(f32, faro_base::Color)> {
    let mut out = Vec::with_capacity(placed.len());
    let mut i = 0;
    while i < placed.len() {
        let (position, Some(color)) = placed[i] else {
            i += 1;
            continue;
        };
        let from = color.resolve(current);
        out.push((position, from.to_srgb()));
        let (hint, next) = match (placed.get(i + 1), placed.get(i + 2)) {
            (Some((hint, None)), Some((_, Some(_)))) => (Some(*hint), i + 2),
            _ => (None, i + 1),
        };
        if let Some((end, Some(color))) = placed.get(next)
            && *end > position
            && (hint.is_some() || !matches!(space, ColorSpace::Srgb | ColorSpace::Rgb))
        {
            let to = color.resolve(current);
            // Con una indicación, la mezcla sigue la curva t^(ln ½ / ln h), que vale la mitad justo en ella.
            let middle = hint.map_or(0.5, |h| (h - position) / (end - position));
            for step in 1..BLEND_STEPS {
                let t = step as f32 / BLEND_STEPS as f32;
                let eased = f64::from(if middle <= 0.0 {
                    1.0
                } else if middle >= 1.0 {
                    0.0
                } else {
                    t.powf(0.5f32.ln() / middle.ln())
                });
                let color = interpolate_colors(&from, &to, (1.0 - eased, eased), space, hue);
                out.push((position + (end - position) * t, color.to_srgb()));
            }
        }
        i = next;
    }
    out
}
