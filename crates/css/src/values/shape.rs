//! Formas básicas (CSS Shapes 1), las que usan `clip-path` y `shape-outside`.

use faro_base::{FillRule, Path, Point, Rect, Sides};

use super::generic::{AutoOr, NonNegative, Pair};
use super::macros::{keywords, plain, staged};
use super::measures::Bounded;
use super::numeric::{Length, LengthPercentage, Range};
use super::path_data::PathData;
use super::position::{Position, SpecifiedPosition};
use super::shape_commands::{self, ShapeCommand};
use super::{Animate, Blend, CssWriter, LengthOrPercentage, Magnify, Parse, Px, Specified, Stage, ToComputed, ToCss};
use crate::context::{ComputeContext, ParseContext};
use crate::syntax::Parser;

staged! {
    /// Un valor por esquina, en el orden de `border-radius`: horizontal y vertical de cada una.
    pub struct Corners<S> {
        /// Arriba a la izquierda.
        pub top_left: Pair<S::LengthPercentage>,
        /// Arriba a la derecha.
        pub top_right: Pair<S::LengthPercentage>,
        /// Abajo a la derecha.
        pub bottom_right: Pair<S::LengthPercentage>,
        /// Abajo a la izquierda.
        pub bottom_left: Pair<S::LengthPercentage>,
    }
}

impl<S: Stage> Corners<S> {
    fn iter(&self) -> [&Pair<S::LengthPercentage>; 4] {
        [&self.top_left, &self.top_right, &self.bottom_right, &self.bottom_left]
    }
}

impl Parse for Corners<Specified> {
    /// La gramática de `border-radius`: de uno a cuatro radios horizontales y, tras `/`, los verticales.
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        let side = |p: &mut Parser<'_>| {
            let first = NonNegative::<LengthPercentage>::parse(p, cx)?.0;
            let mut next = || NonNegative::<LengthPercentage>::parse(p, cx).map(|v| v.0);
            let second = next();
            let third = if second.is_some() { next() } else { None };
            let fourth = if third.is_some() { next() } else { None };
            let second = second.unwrap_or_else(|| first.clone());
            let third = third.unwrap_or_else(|| first.clone());
            let fourth = fourth.unwrap_or_else(|| second.clone());
            Some([first, second, third, fourth])
        };
        let x = side(p)?;
        let y = if p.delim('/') { side(p)? } else { x.clone() };
        let ([x1, x2, x3, x4], [y1, y2, y3, y4]) = (x, y);
        Some(Corners {
            top_left: Pair { first: x1, second: y1 },
            top_right: Pair { first: x2, second: y2 },
            bottom_right: Pair { first: x3, second: y3 },
            bottom_left: Pair { first: x4, second: y4 },
        })
    }
}

/// Escribe hasta cuatro valores, omitiendo los que se deducen de los anteriores.
pub(crate) fn write_sides<T: ToCss + PartialEq>(w: &mut CssWriter, [a, b, c, d]: [&T; 4]) {
    a.to_css(w);
    if d != b || c != a || b != a {
        w.part(b);
    }
    if d != b || c != a {
        w.part(c);
    }
    if d != b {
        w.part(d);
    }
}

/// Escribe los radios como `border-radius`.
pub(crate) fn write_corners<T: ToCss + PartialEq>(w: &mut CssWriter, corners: [&Pair<T>; 4]) {
    write_sides(w, corners.map(|c| &c.first));
    if corners.iter().any(|c| c.first != c.second) {
        w.raw(" / ");
        write_sides(w, corners.map(|c| &c.second));
    }
}

impl<S: Stage> ToCss for Corners<S> {
    fn to_css(&self, w: &mut CssWriter) {
        write_corners(w, self.iter());
    }
}

impl Corners {
    /// Sin redondear.
    pub const SQUARE: Corners = {
        const ZERO: Pair<LengthOrPercentage> =
            Pair { first: LengthOrPercentage::ZERO, second: LengthOrPercentage::ZERO };
        Corners { top_left: ZERO, top_right: ZERO, bottom_right: ZERO, bottom_left: ZERO }
    };

    /// Radios en píxeles para una caja, encogidos todos en proporción si dos vecinos se solapan (CSS Backgrounds 3 §5.5).
    /// Empieza arriba a la izquierda y sigue las agujas del reloj, como espera [`Path::elliptical_rect`].
    pub fn resolve(&self, width: f32, height: f32) -> [(f32, f32); 4] {
        let mut radii = self.iter().map(|c| (c.first.resolve(width).max(0.0), c.second.resolve(height).max(0.0)));
        let [tl, tr, br, bl] = radii;
        let overlaps = [(width, tl.0 + tr.0), (width, bl.0 + br.0), (height, tl.1 + bl.1), (height, tr.1 + br.1)];
        let factor = overlaps.iter().filter(|(_, sum)| *sum > 0.0).fold(1.0f32, |f, (side, sum)| f.min(side / sum));
        if factor < 1.0 {
            for r in &mut radii {
                *r = (r.0 * factor, r.1 * factor);
            }
        }
        radii
    }

    fn non_negative(self) -> Corners {
        let bound = |radii: Pair<LengthOrPercentage>| Pair {
            first: radii.first.bounded(Range::NON_NEGATIVE),
            second: radii.second.bounded(Range::NON_NEGATIVE),
        };
        Corners {
            top_left: bound(self.top_left),
            top_right: bound(self.top_right),
            bottom_right: bound(self.bottom_right),
            bottom_left: bound(self.bottom_left),
        }
    }

    /// Verdadero si ninguna esquina está redondeada.
    pub fn is_square(&self) -> bool {
        self.iter().iter().all(|c| c.first.is_zero() || c.second.is_zero())
    }
}

keywords! {
    /// Hasta dónde llega un círculo o una elipse.
    pub enum ShapeExtent { ClosestSide = "closest-side", FarthestSide = "farthest-side" }
}

staged! {
    /// Radio de `circle()` o semieje de `ellipse()`.
    pub enum ShapeRadius<S> {
        /// Medida fija o en porcentaje.
        Length(length: S::LengthPercentage),
        /// Hasta un lado.
        Extent(extent: ShapeExtent),
    }
}

impl Parse for ShapeRadius<Specified> {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        ShapeExtent::parse(p, cx)
            .map(ShapeRadius::Extent)
            .or_else(|| NonNegative::<LengthPercentage>::parse(p, cx).map(|v| ShapeRadius::Length(v.0)))
    }
}

impl<S: Stage> ToCss for ShapeRadius<S> {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            ShapeRadius::Length(length) => length.to_css(w),
            ShapeRadius::Extent(extent) => extent.to_css(w),
        }
    }
}

/// Forma como se escribió.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SpecifiedShape {
    Inset([LengthPercentage; 4], Option<Corners<Specified>>),
    /// `rect()`: los cuatro lados se miden desde arriba y desde la izquierda.
    Rect([AutoOr<LengthPercentage>; 4], Option<Corners<Specified>>),
    /// `xywh()`: esquina y tamaño.
    Xywh([LengthPercentage; 4], Option<Corners<Specified>>),
    Circle(Option<ShapeRadius<Specified>>, Option<SpecifiedPosition>),
    Ellipse(Option<[ShapeRadius<Specified>; 2]>, Option<SpecifiedPosition>),
    /// Regla, radio de las esquinas y vértices.
    Polygon(FillRule, Option<Length>, Vec<[LengthPercentage; 2]>),
    Path(FillRule, PathData),
    Commands(FillRule, SpecifiedPosition, Vec<ShapeCommand<Specified>>),
}

/// Forma calculada. Los porcentajes se refieren a la caja de referencia.
#[derive(Debug, Clone, PartialEq)]
pub enum BasicShape {
    /// Rectángulo metido hacia dentro, quizá con esquinas redondeadas. También en eso acaban `rect()` y `xywh()`.
    Inset(Sides<LengthOrPercentage>, Corners),
    /// Círculo. Sin centro, el de la caja.
    Circle(ShapeRadius, Option<Position>),
    /// Elipse.
    Ellipse([ShapeRadius; 2], Option<Position>),
    /// Polígono, con el radio con el que se redondean sus esquinas.
    Polygon(FillRule, Option<Px>, Vec<[LengthOrPercentage; 2]>),
    /// Trazado de SVG, en píxeles desde la esquina de la caja.
    Path(FillRule, PathData),
    /// `shape()`: dónde empieza y lo que hace después.
    Commands(FillRule, Position, Vec<ShapeCommand>),
}

impl Parse for SpecifiedShape {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        p.attempt(|p| {
            let (name, mut args) = p.function()?;
            let shape = match name.to_ascii_lowercase().as_str() {
                "inset" => {
                    let sides = one_to_four(&mut args, |p| LengthPercentage::parse(p, cx))?;
                    SpecifiedShape::Inset(sides, round(&mut args, cx)?)
                }
                "rect" => {
                    let mut side = || AutoOr::<LengthPercentage>::parse(&mut args, cx);
                    let sides = [side()?, side()?, side()?, side()?];
                    SpecifiedShape::Rect(sides, round(&mut args, cx)?)
                }
                "xywh" => {
                    let (x, y) = (LengthPercentage::parse(&mut args, cx)?, LengthPercentage::parse(&mut args, cx)?);
                    let mut size = || NonNegative::<LengthPercentage>::parse(&mut args, cx).map(|v| v.0);
                    let sides = [x, y, size()?, size()?];
                    SpecifiedShape::Xywh(sides, round(&mut args, cx)?)
                }
                "circle" => {
                    let radius = ShapeRadius::parse(&mut args, cx);
                    SpecifiedShape::Circle(radius, center(&mut args, cx)?)
                }
                "ellipse" => {
                    let radii = args.attempt(|p| Some([ShapeRadius::parse(p, cx)?, ShapeRadius::parse(p, cx)?]));
                    SpecifiedShape::Ellipse(radii, center(&mut args, cx)?)
                }
                "polygon" => {
                    let rule = fill_rule_word(&mut args);
                    let radius =
                        if args.keyword("round") { Some(NonNegative::<Length>::parse(&mut args, cx)?.0) } else { None };
                    if rule.is_some() || radius.is_some() {
                        args.comma().then_some(())?;
                    }
                    let point =
                        |p: &mut Parser<'_>| Some([LengthPercentage::parse(p, cx)?, LengthPercentage::parse(p, cx)?]);
                    SpecifiedShape::Polygon(rule.unwrap_or_default(), radius, args.comma_list(point)?)
                }
                "path" => {
                    let rule = fill_rule_word(&mut args);
                    if rule.is_some() {
                        args.comma().then_some(())?;
                    }
                    let (data, complete) = PathData::parse(args.string()?);
                    complete.then_some(())?;
                    SpecifiedShape::Path(rule.unwrap_or_default(), data)
                }
                "shape" => {
                    let rule = fill_rule_word(&mut args).unwrap_or_default();
                    args.keyword("from").then_some(())?;
                    let from = SpecifiedPosition::parse(&mut args, cx)?;
                    let mut commands = Vec::new();
                    // Se perdona una coma al final.
                    while args.comma() && !(args.is_done() && !commands.is_empty()) {
                        commands.push(ShapeCommand::parse(&mut args, cx)?);
                    }
                    if commands.is_empty() {
                        return None;
                    }
                    SpecifiedShape::Commands(rule, from, commands)
                }
                _ => return None,
            };
            args.finish()?;
            Some(shape)
        })
    }
}

/// De uno a cuatro valores repartidos por los lados, como en `margin`.
pub(crate) fn one_to_four<T: Clone>(
    p: &mut Parser<'_>,
    mut item: impl FnMut(&mut Parser<'_>) -> Option<T>,
) -> Option<[T; 4]> {
    let top = item(p)?;
    let right = item(p);
    let bottom = if right.is_some() { item(p) } else { None };
    let left = if bottom.is_some() { item(p) } else { None };
    let right = right.unwrap_or_else(|| top.clone());
    let bottom = bottom.unwrap_or_else(|| top.clone());
    let left = left.unwrap_or_else(|| right.clone());
    Some([top, right, bottom, left])
}

/// `round <radios>`, si está.
#[expect(clippy::option_option, reason = "distingue «no hay radios» de «los radios están mal»")]
fn round(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Option<Corners<Specified>>> {
    if p.keyword("round") { Corners::parse(p, cx).map(Some) } else { Some(None) }
}

/// `at <posición>`, si está.
#[expect(clippy::option_option, reason = "distingue «no hay centro» de «el centro está mal»")]
fn center(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Option<SpecifiedPosition>> {
    if p.keyword("at") { SpecifiedPosition::parse(p, cx).map(Some) } else { Some(None) }
}

/// `evenodd` o `nonzero` al principio de los argumentos.
fn fill_rule_word(p: &mut Parser<'_>) -> Option<FillRule> {
    if p.keyword("evenodd") { Some(FillRule::EvenOdd) } else { p.keyword("nonzero").then_some(FillRule::NonZero) }
}

fn write_round<S: Stage>(w: &mut CssWriter, corners: &Corners<S>) {
    w.word("round");
    w.part(corners);
}

fn write_center(w: &mut CssWriter, center: Option<&impl ToCss>) {
    if let Some(center) = center {
        w.word("at");
        w.part(center);
    }
}

fn write_rule(w: &mut CssWriter, rule: FillRule) {
    if rule == FillRule::EvenOdd {
        w.raw("evenodd, ");
    }
}

fn write_polygon<T: ToCss>(w: &mut CssWriter, rule: FillRule, radius: Option<&impl ToCss>, points: &[[T; 2]]) {
    w.raw("polygon(");
    if rule == FillRule::EvenOdd {
        w.word("evenodd");
    }
    if let Some(radius) = radius {
        w.word("round");
        w.part(radius);
    }
    if rule == FillRule::EvenOdd || radius.is_some() {
        w.raw(", ");
    }
    for (i, [x, y]) in points.iter().enumerate() {
        if i > 0 {
            w.raw(", ");
        }
        x.to_css(w);
        w.char(' ');
        y.to_css(w);
    }
}

fn write_commands(w: &mut CssWriter, rule: FillRule, from: &impl ToCss, commands: &[impl ToCss]) {
    w.raw("shape(");
    if rule == FillRule::EvenOdd {
        w.word("evenodd");
    }
    w.word("from");
    w.part(from);
    for command in commands {
        w.raw(", ");
        command.to_css(w);
    }
}

fn write_ellipse<S: Stage>(w: &mut CssWriter, radii: Option<&[ShapeRadius<S>; 2]>, center: Option<&impl ToCss>) {
    w.raw("ellipse(");
    if let Some([x, y]) = radii {
        w.part(x);
        w.part(y);
    }
    write_center(w, center);
}

fn write_circle<S: Stage>(w: &mut CssWriter, radius: Option<&ShapeRadius<S>>, center: Option<&impl ToCss>) {
    w.raw("circle(");
    if let Some(radius) = radius.filter(|r| **r != ShapeRadius::Extent(ShapeExtent::ClosestSide)) {
        w.part(radius);
    }
    write_center(w, center);
}

impl ToCss for SpecifiedShape {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            SpecifiedShape::Inset(sides, corners) => {
                w.raw("inset(");
                write_sides(w, sides.each_ref());
                corners.iter().for_each(|c| write_round(w, c));
            }
            SpecifiedShape::Rect(sides, corners) => {
                w.raw("rect(");
                w.list(sides, " ");
                corners.iter().for_each(|c| write_round(w, c));
            }
            SpecifiedShape::Xywh(sides, corners) => {
                w.raw("xywh(");
                w.list(sides, " ");
                corners.iter().for_each(|c| write_round(w, c));
            }
            SpecifiedShape::Circle(radius, center) => write_circle(w, radius.as_ref(), center.as_ref()),
            SpecifiedShape::Ellipse(radii, center) => write_ellipse(w, radii.as_ref(), center.as_ref()),
            SpecifiedShape::Polygon(rule, radius, points) => write_polygon(w, *rule, radius.as_ref(), points),
            SpecifiedShape::Commands(rule, from, commands) => write_commands(w, *rule, from, commands),
            SpecifiedShape::Path(rule, data) => {
                w.raw("path(");
                write_rule(w, *rule);
                data.to_css(w);
            }
        }
        w.char(')');
    }
}

impl ToCss for BasicShape {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            BasicShape::Inset(sides, corners) => {
                w.raw("inset(");
                write_sides(w, [&sides.top, &sides.right, &sides.bottom, &sides.left]);
                if *corners != Corners::SQUARE {
                    write_round(w, corners);
                }
            }
            BasicShape::Circle(radius, center) => write_circle(w, Some(radius), center.as_ref()),
            BasicShape::Ellipse(radii, center) => {
                let default = radii.iter().all(|r| *r == ShapeRadius::Extent(ShapeExtent::ClosestSide));
                write_ellipse(w, (!default).then_some(radii), center.as_ref());
            }
            BasicShape::Polygon(rule, radius, points) => write_polygon(w, *rule, radius.as_ref(), points),
            BasicShape::Commands(rule, from, commands) => write_commands(w, *rule, from, commands),
            BasicShape::Path(rule, data) => {
                w.raw("path(");
                write_rule(w, *rule);
                data.to_css(w);
            }
        }
        w.char(')');
    }
}

impl ToComputed for SpecifiedShape {
    type Computed = BasicShape;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> BasicShape {
        let corners = |c: &Option<Corners<Specified>>| c.as_ref().map_or(Corners::SQUARE, |c| c.to_computed(cx));
        let near = |side: &AutoOr<LengthPercentage>| {
            side.value().map_or(LengthOrPercentage::Percentage(0.0), |v| v.to_computed(cx))
        };
        let far = |side: &AutoOr<LengthPercentage>| {
            side.value().map_or(LengthOrPercentage::Percentage(0.0), |v| v.to_computed(cx).to_opposite_edge())
        };
        match self {
            SpecifiedShape::Inset(sides, radii) => {
                let [top, right, bottom, left] = sides.to_computed(cx);
                BasicShape::Inset(Sides { top, right, bottom, left }, corners(radii))
            }
            SpecifiedShape::Rect([top, right, bottom, left], radii) => {
                let sides = Sides { top: near(top), right: far(right), bottom: far(bottom), left: near(left) };
                BasicShape::Inset(sides, corners(radii))
            }
            SpecifiedShape::Xywh(sides, radii) => {
                let [x, y, width, height] = sides.to_computed(cx);
                let sides = Sides {
                    right: x.plus(&width).to_opposite_edge(),
                    bottom: y.plus(&height).to_opposite_edge(),
                    top: y,
                    left: x,
                };
                BasicShape::Inset(sides, corners(radii))
            }
            SpecifiedShape::Circle(radius, center) => {
                let radius =
                    radius.as_ref().map_or(ShapeRadius::Extent(ShapeExtent::ClosestSide), |r| r.to_computed(cx));
                BasicShape::Circle(radius, center.to_computed(cx))
            }
            SpecifiedShape::Ellipse(radii, center) => {
                let default =
                    || [ShapeRadius::Extent(ShapeExtent::ClosestSide), ShapeRadius::Extent(ShapeExtent::ClosestSide)];
                BasicShape::Ellipse(radii.as_ref().map_or_else(default, |r| r.to_computed(cx)), center.to_computed(cx))
            }
            SpecifiedShape::Polygon(rule, radius, points) => {
                BasicShape::Polygon(*rule, radius.to_computed(cx), points.to_computed(cx))
            }
            SpecifiedShape::Commands(rule, from, commands) => {
                BasicShape::Commands(*rule, from.to_computed(cx), commands.to_computed(cx))
            }
            SpecifiedShape::Path(rule, data) => BasicShape::Path(*rule, data.to_absolute()),
        }
    }
}

impl BasicShape {
    /// La forma como trazado, sobre la caja de referencia.
    pub fn to_path(&self, reference: Rect) -> (Path, FillRule) {
        let size = reference.size();
        let place = |position: &Option<Position>| {
            let fallback = Position::percent(50.0, 50.0);
            let position = position.as_ref().unwrap_or(&fallback);
            Point::new(position.x.resolve(size.width), position.y.resolve(size.height))
        };
        // Distancias del centro a los dos lados de un eje.
        let along = |extent: ShapeExtent, at: f32, length: f32| {
            let (near, far) = (at.abs(), (length - at).abs());
            if extent == ShapeExtent::ClosestSide { near.min(far) } else { near.max(far) }
        };
        let origin = reference.origin();
        match self {
            BasicShape::Inset(sides, corners) => {
                let (top, bottom) = (sides.top.resolve(size.height), sides.bottom.resolve(size.height));
                let (left, right) = (sides.left.resolve(size.width), sides.right.resolve(size.width));
                // Si dos lados opuestos se cruzan, se encogen a la vez hasta tocarse.
                let shrink = |a: f32, b: f32, length: f32| {
                    let k = if a + b > length && a + b > 0.0 { length / (a + b) } else { 1.0 };
                    (a * k, b * k)
                };
                let ((top, bottom), (left, right)) =
                    (shrink(top, bottom, size.height), shrink(left, right, size.width));
                let inner = Rect::from_edges(
                    reference.x + left,
                    reference.y + top,
                    reference.right() - right,
                    reference.bottom() - bottom,
                );
                // Los porcentajes de los radios se refieren a la caja entera y no a lo que queda.
                let radii = corners.resolve(size.width, size.height);
                (Path::elliptical_rect(inner, radii), FillRule::NonZero)
            }
            BasicShape::Circle(radius, center) => {
                let center = place(center);
                let radius = match radius {
                    ShapeRadius::Length(length) => {
                        length.resolve((size.width.powi(2) + size.height.powi(2)).sqrt() / std::f32::consts::SQRT_2)
                    }
                    ShapeRadius::Extent(extent) => {
                        let (x, y) = (along(*extent, center.x, size.width), along(*extent, center.y, size.height));
                        if *extent == ShapeExtent::ClosestSide { x.min(y) } else { x.max(y) }
                    }
                };
                (Path::ellipse(origin + center, radius, radius), FillRule::NonZero)
            }
            BasicShape::Ellipse([rx, ry], center) => {
                let center = place(center);
                let radius = |radius: &ShapeRadius, at: f32, length: f32| match radius {
                    ShapeRadius::Length(r) => r.resolve(length),
                    ShapeRadius::Extent(extent) => along(*extent, at, length),
                };
                let (rx, ry) = (radius(rx, center.x, size.width), radius(ry, center.y, size.height));
                (Path::ellipse(origin + center, rx, ry), FillRule::NonZero)
            }
            BasicShape::Polygon(rule, radius, points) => {
                let place = |[x, y]: &[LengthOrPercentage; 2]| {
                    origin + Point::new(x.resolve(size.width), y.resolve(size.height))
                };
                let points: Vec<Point> = points.iter().map(place).collect();
                (polygon(&points, radius.map_or(0.0, |radius| radius.0)), *rule)
            }
            BasicShape::Commands(rule, from, commands) => {
                let path = shape_commands::to_path(from, commands, size);
                (path.transform(&faro_base::Affine::translate(origin.x, origin.y)), *rule)
            }
            BasicShape::Path(rule, data) => {
                (data.to_path().transform(&faro_base::Affine::translate(origin.x, origin.y)), *rule)
            }
        }
    }
}

/// Polígono con las esquinas redondeadas. El arco de una esquina nunca pasa de la mitad de los lados que se juntan en ella.
fn polygon(points: &[Point], radius: f32) -> Path {
    let mut path = Path::new();
    for (i, corner) in points.iter().enumerate() {
        let before = points[(i + points.len() - 1) % points.len()] - *corner;
        let after = points[(i + 1) % points.len()] - *corner;
        let lengths = (before.x.hypot(before.y), after.x.hypot(after.y));
        let cross = before.x * after.y - before.y * after.x;
        let angle = cross.abs().atan2(before.x * after.x + before.y * after.y);
        // Distancia del vértice a los puntos en los que el círculo toca los lados.
        let reach = (radius / (angle / 2.0).tan()).min(lengths.0 / 2.0).min(lengths.1 / 2.0);
        if !reach.is_finite() || reach <= 0.0 || cross == 0.0 {
            if i == 0 {
                path.move_to(*corner)
            } else {
                path.line_to(*corner)
            }
            continue;
        }
        let along = |side: Point, length: f32| {
            Point::new(corner.x + side.x * reach / length, corner.y + side.y * reach / length)
        };
        let (from, to) = (along(before, lengths.0), along(after, lengths.1));
        if i == 0 {
            path.move_to(from)
        } else {
            path.line_to(from)
        }
        let radius = reach * (angle / 2.0).tan();
        path.svg_arc_to(radius, radius, 0.0, false, cross < 0.0, to);
    }
    path.close();
    path
}

impl Magnify for BasicShape {
    fn magnify(&mut self, factor: f32) {
        match self {
            BasicShape::Inset(sides, corners) => {
                let Sides { top, right, bottom, left } = sides;
                for side in [top, right, bottom, left] {
                    side.magnify(factor);
                }
                corners.magnify(factor);
            }
            BasicShape::Circle(radius, center) => {
                radius.magnify(factor);
                center.magnify(factor);
            }
            BasicShape::Ellipse(radii, center) => {
                radii.magnify(factor);
                center.magnify(factor);
            }
            BasicShape::Polygon(_, radius, points) => {
                radius.magnify(factor);
                points.magnify(factor);
            }
            BasicShape::Path(_, data) => data.magnify(factor),
            BasicShape::Commands(_, start, commands) => {
                start.magnify(factor);
                commands.magnify(factor);
            }
        }
    }
}

impl Animate for BasicShape {
    fn animate(&self, to: &BasicShape, blend: Blend) -> Option<BasicShape> {
        let radius = |a: &ShapeRadius, b: &ShapeRadius| match a.animate(b, blend)? {
            ShapeRadius::Length(length) => Some(ShapeRadius::Length(length.bounded(Range::NON_NEGATIVE))),
            extent => Some(extent),
        };
        let centers = |a: &Option<Position>, b: &Option<Position>| {
            let default = || Position::percent(50.0, 50.0);
            match (a, b) {
                (None, None) => Some(None),
                _ => a.clone().unwrap_or_else(default).animate(&b.clone().unwrap_or_else(default), blend).map(Some),
            }
        };
        match (self, to) {
            (BasicShape::Inset(a, ra), BasicShape::Inset(b, rb)) => {
                let sides = Sides {
                    top: a.top.animate(&b.top, blend)?,
                    right: a.right.animate(&b.right, blend)?,
                    bottom: a.bottom.animate(&b.bottom, blend)?,
                    left: a.left.animate(&b.left, blend)?,
                };
                Some(BasicShape::Inset(sides, ra.animate(rb, blend)?.non_negative()))
            }
            (BasicShape::Circle(ra, ca), BasicShape::Circle(rb, cb)) => {
                Some(BasicShape::Circle(radius(ra, rb)?, centers(ca, cb)?))
            }
            (BasicShape::Ellipse(ra, ca), BasicShape::Ellipse(rb, cb)) => {
                Some(BasicShape::Ellipse([radius(&ra[0], &rb[0])?, radius(&ra[1], &rb[1])?], centers(ca, cb)?))
            }
            (BasicShape::Polygon(rule, ra, a), BasicShape::Polygon(other, rb, b)) if rule == other => {
                let radius = ra.animate(rb, blend)?.map(|radius| radius.bounded(Range::NON_NEGATIVE));
                Some(BasicShape::Polygon(*rule, radius, a.animate(b, blend)?))
            }
            (BasicShape::Commands(rule, start, a), BasicShape::Commands(other, end, b)) if rule == other => {
                Some(BasicShape::Commands(*rule, start.animate(end, blend)?, a.animate(b, blend)?))
            }
            (BasicShape::Path(rule, a), BasicShape::Path(other, b)) if rule == other => {
                a.animate(b, blend).map(|data| BasicShape::Path(*rule, data))
            }
            _ => None,
        }
    }
}

plain! { FillRule }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn los_radios_que_se_solapan_se_encogen_en_proporcion() {
        let px = |v: f32| Pair::both(LengthOrPercentage::Length(v));
        let corners =
            Corners { top_left: px(100.0), top_right: px(100.0), bottom_right: px(50.0), bottom_left: px(0.0) };
        assert_eq!(corners.resolve(100.0, 300.0), [(50.0, 50.0), (50.0, 50.0), (25.0, 25.0), (0.0, 0.0)]);
    }

    #[test]
    fn el_porcentaje_de_un_circulo_usa_la_diagonal() {
        let half = ShapeRadius::Length(LengthOrPercentage::Percentage(50.0));
        let (path, _) = BasicShape::Circle(half, None).to_path(Rect::new(10.0, 10.0, 30.0, 40.0));
        let bounds = path.bounds().unwrap();
        assert!((bounds.width - 35.355).abs() < 0.01, "{bounds:?}");
        assert!((bounds.center().x - 25.0).abs() < 1e-3 && (bounds.center().y - 30.0).abs() < 1e-3);
    }
}
