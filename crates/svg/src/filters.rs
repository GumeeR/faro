//! `filter`: las funciones de CSS y los `<filter>` (Filter Effects 1).

use std::collections::HashMap;
use std::sync::Arc;

use faro_base::{Affine, Color, Point, Rect, Size};
use faro_css::ComputedStyle;
use faro_css::values::{AbsoluteColor, ColorInterpolation, Filter as CssFilter, FilterAmount};
use faro_dom::{Element, Namespace, NodeId, names};
use faro_gfx::{
    BlendMode, Canvas, ColorMatrix, Convolution, EdgeMode, Effect, Filter, FilterGraph, FilterInput, FilterNode,
    FilterPicture, Light, Lighting, Reflection, Turbulence,
};

use crate::build::{Builder, Scope, href, region};
use crate::drawing::{Group, Item, Painter};
use crate::glyphs::ColorGlyphs;
use crate::units::{Axis, fraction, length, numbers, percent_base};
use crate::view::Fit;

/// Un `feImage` puede dibujar algo con un filtro que tenga otro `feImage`, pero no mucho más: cada nivel necesita su superficie.
const MAX_PICTURES: u32 = 2;

/// Una función de `filter`. `None` si no hace nada o si es un `url()`, que no se entiende sin el documento.
pub fn css_filter(filter: &CssFilter, current: AbsoluteColor) -> Option<Filter> {
    match filter {
        CssFilter::Url(_) => None,
        CssFilter::Blur(sigma) => (sigma.0 > 0.0).then_some(Filter::Blur { x: sigma.0, y: sigma.0 }),
        CssFilter::DropShadow(shadow) => {
            let offset = Point::new(shadow.x.0, shadow.y.0);
            // Aquí el tercer número ya es la desviación típica, y no el doble como en `box-shadow` (Filter Effects 1 §7.1).
            Some(Filter::drop_shadow(offset, shadow.blur.0, shadow.color.to_srgb(current)))
        }
        CssFilter::HueRotate(angle) => Some(Filter::hue_rotate(angle.0.to_radians())),
        CssFilter::Amount(kind, amount) => {
            let make = match kind {
                FilterAmount::Brightness => Filter::brightness,
                FilterAmount::Contrast => Filter::contrast,
                FilterAmount::Grayscale => Filter::grayscale,
                FilterAmount::Invert => Filter::invert,
                FilterAmount::Opacity => Filter::opacity,
                FilterAmount::Saturate => Filter::saturate,
                FilterAmount::Sepia => Filter::sepia,
            };
            Some(make(*amount))
        }
    }
}

/// Lo que dibuja un `feImage`.
struct Scene {
    content: Group,
    glyphs: ColorGlyphs,
}

impl FilterPicture for Scene {
    fn draw(&self, canvas: &mut Canvas<'_>) {
        Painter::new(canvas, &self.glyphs).group(canvas, &self.content);
    }
}

/// Un elemento de un `<filter>` con sus atributos y en qué unidades están.
struct Primitive<'a> {
    element: &'a Element,
    style: Arc<ComputedStyle>,
    /// A lo que se refieren las medidas, si van en proporción a la figura.
    unit: Option<Rect>,
    viewport: Size,
}

impl<'a> Primitive<'a> {
    fn attr(&self, name: &str) -> Option<&'a str> {
        self.element.attrs().iter().find(|a| a.local_name().as_str() == name).map(|a| a.value())
    }

    fn number(&self, name: &str, default: f32) -> f32 {
        self.attr(name).and_then(|text| numbers(text).first().copied()).unwrap_or(default)
    }

    /// Uno o dos números. El segundo, si falta, es como el primero.
    fn pair(&self, name: &str, default: f32) -> [f32; 2] {
        match self.attr(name).map(numbers).as_deref() {
            Some([x]) => [*x, *x],
            Some([x, y, ..]) => [*x, *y],
            _ => [default; 2],
        }
    }

    /// Unas medidas a lo ancho y a lo alto, en unidades del usuario.
    fn scaled(&self, [x, y]: [f32; 2]) -> [f32; 2] {
        self.unit.map_or([x, y], |unit| [x * unit.width, y * unit.height])
    }

    /// El punto que dicen tres atributos.
    fn point(&self, names: [&str; 3]) -> [f32; 3] {
        let [x, y, z] = names.map(|name| self.number(name, 0.0));
        self.unit.map_or([x, y, z], |unit| {
            let diagonal = unit.width.hypot(unit.height) / 2f32.sqrt();
            [unit.x + x * unit.width, unit.y + y * unit.height, z * diagonal]
        })
    }

    fn flood(&self) -> Color {
        let color = self.style.flood_color().to_srgb(*self.style.color());
        Color { a: color.a * self.style.flood_opacity(), ..color }
    }

    /// Su zona. Lo que no diga sale de `default`.
    fn area(&self, default: Rect) -> Rect {
        let get = |name: &str, axis: Axis| {
            let text = self.attr(name);
            match self.unit {
                None => length(text, percent_base(axis, self.viewport), &self.style),
                Some(unit) => {
                    let (at, side) = if axis == Axis::X { (unit.x, unit.width) } else { (unit.y, unit.height) };
                    let is_side = matches!(name, "width" | "height");
                    fraction(text).map(|v| v * side + if is_side { 0.0 } else { at })
                }
            }
        };
        Rect::new(
            get("x", Axis::X).unwrap_or(default.x),
            get("y", Axis::Y).unwrap_or(default.y),
            get("width", Axis::X).filter(|v| *v >= 0.0).unwrap_or(default.width),
            get("height", Axis::Y).filter(|v| *v >= 0.0).unwrap_or(default.height),
        )
    }
}

impl<'a> Builder<'a> {
    /// Los filtros de un elemento, que ocupa `bounds`.
    pub fn filters(&mut self, style: &ComputedStyle, bounds: Rect, scope: &Scope) -> Vec<Filter> {
        let mut out = Vec::new();
        for filter in style.filter().iter() {
            match filter {
                CssFilter::Url(url) => {
                    let node = self.target(url.local_fragment());
                    out.extend(node.and_then(|n| self.enter(n, |b| b.filter_element(n, bounds, scope))));
                }
                _ => out.extend(css_filter(filter, *style.color())),
            }
        }
        out
    }

    fn filter_element(&mut self, node: NodeId, bounds: Rect, scope: &Scope) -> Option<Filter> {
        let document = self.document;
        let element = document.element(node).filter(|e| e.local_name().as_str() == "filter")?;
        let style = self.source.style(node)?;
        let is_box = element.attr(&names::FILTER_UNITS) != Some("userSpaceOnUse");
        let region = region(element, &style, is_box, bounds, scope.viewport, [-0.1, -0.1, 1.2, 1.2]);
        let is_unit_box = element
            .attrs()
            .iter()
            .any(|a| a.local_name().as_str() == "primitiveUnits" && a.value() == "objectBoundingBox");
        let mut nodes: Vec<FilterNode> = Vec::new();
        let mut results: HashMap<&str, usize> = HashMap::new();
        for child in document.element_children(node) {
            let Some(element) = document.element(child).filter(|e| *e.namespace() == Namespace::Svg) else { continue };
            let Some(style) = self.source.style(child) else { continue };
            let primitive = Primitive { element, style, unit: is_unit_box.then_some(bounds), viewport: scope.viewport };
            let last = nodes.len().checked_sub(1).map_or(FilterInput::Graphic, FilterInput::Node);
            let input = |name: Option<&str>| match name.map(str::trim) {
                Some("SourceGraphic") => FilterInput::Graphic,
                Some("SourceAlpha") => FilterInput::Alpha,
                name => name.and_then(|n| results.get(n)).map_or(last, |i| FilterInput::Node(*i)),
            };
            let name = element.local_name().as_str();
            let inputs = match name {
                "feFlood" | "feTurbulence" | "feImage" => Vec::new(),
                "feBlend" | "feComposite" | "feDisplacementMap" => {
                    vec![input(primitive.attr("in")), input(primitive.attr("in2"))]
                }
                "feMerge" => document
                    .element_children(child)
                    .filter_map(|n| document.element(n))
                    .filter(|e| e.local_name().as_str() == "feMergeNode")
                    .map(|e| input(e.attrs().iter().find(|a| a.local_name().as_str() == "in").map(|a| a.value())))
                    .collect(),
                _ => vec![input(primitive.attr("in"))],
            };
            // Lo que ocupan sus entradas, salvo que alguna sea lo dibujado, que llega a toda la zona del filtro.
            let around = |input: &FilterInput| match input {
                FilterInput::Node(i) => nodes[*i].area,
                _ => region,
            };
            let default = match name {
                "feTile" => region,
                _ => inputs.iter().map(around).reduce(|a, b| a.union(&b)).unwrap_or(region),
            };
            let area = primitive.area(default);
            // Cada uno guarda lo suyo: un ruido, su retícula; una matriz, sus números.
            let weight = match name {
                "feTurbulence" => 64,
                "feConvolveMatrix" => 1 + primitive.attr("kernelMatrix").map_or(0, |v| v.len() as u32 / 64),
                _ => 1 + inputs.len() as u32 / 16,
            };
            self.left = self.left.checked_sub(weight)?;
            let effect = match name {
                "feImage" => self.picture(&primitive, area, scope),
                _ => self.effect(name, child, &primitive, area),
            };
            let Some(effect) = effect else { continue };
            if let Some(name) = primitive.attr("result") {
                results.insert(name.trim(), nodes.len());
            }
            let is_linear = *primitive.style.color_interpolation_filters() != ColorInterpolation::Srgb;
            nodes.push(FilterNode { effect, inputs, area, is_linear });
        }
        Some(Filter::Graph(Arc::new(FilterGraph { region, nodes })))
    }

    /// Lo que hace un elemento, o `None` si no es de los que hacen algo.
    fn effect(&mut self, name: &str, node: NodeId, p: &Primitive<'a>, area: Rect) -> Option<Effect> {
        // Lo que está mal escrito no dibuja nada.
        let clear = || Effect::Flood(Color::TRANSPARENT);
        Some(match name {
            "feBlend" => Effect::Blend(p.attr("mode").and_then(BlendMode::from_name).unwrap_or_default()),
            "feColorMatrix" => Effect::Color(color_matrix(p)),
            "feComponentTransfer" => Effect::Transfer(Box::new(self.tables(node))),
            "feComposite" => match p.attr("operator") {
                Some("in") => Effect::Blend(BlendMode::SourceIn),
                Some("out") => Effect::Blend(BlendMode::SourceOut),
                Some("atop") => Effect::Blend(BlendMode::SourceAtop),
                Some("xor") => Effect::Blend(BlendMode::Xor),
                Some("lighter") => Effect::Blend(BlendMode::Plus),
                Some("arithmetic") => Effect::Arithmetic(["k1", "k2", "k3", "k4"].map(|k| p.number(k, 0.0))),
                _ => Effect::Blend(BlendMode::SourceOver),
            },
            "feConvolveMatrix" => convolution(p).map_or_else(clear, Effect::Convolve),
            "feDiffuseLighting" | "feSpecularLighting" => {
                self.lighting(name, node, p).map_or_else(clear, Effect::Light)
            }
            "feDisplacementMap" => {
                let channel = |name: &str| match p.attr(name) {
                    Some("R") => 0,
                    Some("G") => 1,
                    Some("B") => 2,
                    _ => 3,
                };
                let channels = [channel("xChannelSelector"), channel("yChannelSelector")];
                Effect::Displace { scale: p.scaled([p.number("scale", 0.0); 2])[0], channels }
            }
            "feDropShadow" => {
                let [x, y] = p.scaled([p.number("dx", 2.0), p.number("dy", 2.0)]);
                let sigma = p.scaled(p.pair("stdDeviation", 2.0)).map(|v| v.max(0.0));
                Effect::Shadow { offset: Point::new(x, y), sigma, color: p.flood() }
            }
            "feFlood" => Effect::Flood(p.flood()),
            "feGaussianBlur" => Effect::Blur(p.scaled(p.pair("stdDeviation", 0.0)).map(|v| v.max(0.0))),
            "feMerge" => Effect::Merge,
            "feMorphology" => {
                let radius = p.scaled(p.pair("radius", 0.0));
                if radius.iter().any(|r| *r < 0.0) {
                    clear()
                } else {
                    let sign = if p.attr("operator") == Some("dilate") { 1.0 } else { -1.0 };
                    Effect::Spread(radius.map(|r| r * sign))
                }
            }
            "feOffset" => {
                let [x, y] = p.scaled([p.number("dx", 0.0), p.number("dy", 0.0)]);
                Effect::Offset(Point::new(x, y))
            }
            "feTile" => Effect::Tile,
            "feTurbulence" => {
                let frequency = p.pair("baseFrequency", 0.0);
                if frequency.iter().any(|f| *f < 0.0) {
                    return Some(clear());
                }
                let stitch =
                    (p.attr("stitchTiles") == Some("stitch")).then_some([area.x, area.y, area.width, area.height]);
                let octaves = p.number("numOctaves", 1.0).clamp(0.0, 255.0) as u32;
                let is_fractal = p.attr("type") == Some("fractalNoise");
                Effect::Turbulence(Turbulence::new(frequency, octaves, p.number("seed", 0.0), is_fractal, stitch))
            }
            _ => return None,
        })
    }

    /// Las tablas de un `feComponentTransfer`: la última de cada canal es la que cuenta.
    fn tables(&self, node: NodeId) -> [[u8; 256]; 4] {
        let mut out = [std::array::from_fn(|i| i as u8); 4];
        for element in self.document.element_children(node).filter_map(|n| self.document.element(n)) {
            let channel = match element.local_name().as_str() {
                "feFuncR" => 0,
                "feFuncG" => 1,
                "feFuncB" => 2,
                "feFuncA" => 3,
                _ => continue,
            };
            out[channel] = transfer_table(element);
        }
        out
    }

    fn lighting(&mut self, name: &str, node: NodeId, p: &Primitive<'a>) -> Option<Lighting> {
        let document = self.document;
        let lights = document.element_children(node).filter_map(|n| document.element(n));
        let light = lights.into_iter().find_map(|element| {
            let light = Primitive { element, style: p.style.clone(), unit: p.unit, viewport: p.viewport };
            Some(match element.local_name().as_str() {
                "feDistantLight" => Light::Distant {
                    azimuth: light.number("azimuth", 0.0).to_radians(),
                    elevation: light.number("elevation", 0.0).to_radians(),
                },
                "fePointLight" => Light::Point(light.point(["x", "y", "z"])),
                "feSpotLight" => Light::Spot {
                    at: light.point(["x", "y", "z"]),
                    toward: light.point(["pointsAtX", "pointsAtY", "pointsAtZ"]),
                    exponent: light.number("specularExponent", 1.0).clamp(1.0, 128.0),
                    limit: light
                        .attr("limitingConeAngle")
                        .and_then(|v| numbers(v).first().copied())
                        .filter(|angle| *angle != 0.0 && angle.abs() <= 90.0)
                        .map(|angle| angle.to_radians().cos()),
                },
                _ => return None,
            })
        })?;
        let reflection = if name == "feDiffuseLighting" {
            Reflection::Diffuse(p.number("diffuseConstant", 1.0).max(0.0))
        } else {
            let exponent = p.number("specularExponent", 1.0).clamp(1.0, 128.0);
            Reflection::Specular(p.number("specularConstant", 1.0).max(0.0), exponent)
        };
        let color = p.style.lighting_color().to_srgb(*p.style.color());
        Some(Lighting { light, color, height: p.number("surfaceScale", 1.0), reflection })
    }

    /// El dibujo de un `feImage`: una imagen encajada en su zona, o un elemento del documento.
    fn picture(&mut self, p: &Primitive<'a>, area: Rect, scope: &Scope) -> Option<Effect> {
        let clear = Some(Effect::Flood(Color::TRANSPARENT));
        let Some(address) = href(p.element) else { return clear };
        let mut content = Group::default();
        if let Some(fragment) = address.strip_prefix('#') {
            let Some(target) = self.target(Some(fragment)) else { return clear };
            let inner = Scope { viewport: scope.viewport, copied_from: None, is_clip: false, context: None };
            if self.pictures >= MAX_PICTURES {
                return clear;
            }
            self.pictures += 1;
            let item = self.enter(target, |b| b.item(target, &inner));
            self.pictures -= 1;
            content.items.extend(item);
            content.transform = Affine::translate(area.x, area.y);
        } else {
            let Some(picture) = self.source.image(address) else { return clear };
            let fit = Fit::parse(p.element.attr(&names::PRESERVE_ASPECT_RATIO));
            let node = self.document.root();
            content.items.push(Item::Image(node, picture, area, fit));
        }
        Some(Effect::Picture(Arc::new(Scene { content, glyphs: ColorGlyphs::default() })))
    }
}

fn color_matrix(p: &Primitive<'_>) -> ColorMatrix {
    let values = p.attr("values").map(numbers);
    let first = |default: f32| values.as_ref().and_then(|v| v.first().copied()).unwrap_or(default);
    match p.attr("type") {
        Some("saturate") => ColorMatrix::saturate(first(1.0)),
        Some("hueRotate") => ColorMatrix::hue_rotate(first(0.0).to_radians()),
        Some("luminanceToAlpha") => ColorMatrix::luminance_to_alpha(),
        _ => values
            .as_deref()
            .and_then(|v| <[f32; 20]>::try_from(v).ok())
            .map_or(ColorMatrix::saturate(1.0), ColorMatrix),
    }
}

fn transfer_table(element: &Element) -> [u8; 256] {
    let attr = |name: &str| element.attrs().iter().find(|a| a.local_name().as_str() == name).map(|a| a.value());
    let number = |name: &str, default: f32| attr(name).and_then(|v| numbers(v).first().copied()).unwrap_or(default);
    let values = attr("tableValues").map(numbers).unwrap_or_default();
    let [slope, intercept] = [number("slope", 1.0), number("intercept", 0.0)];
    let [amplitude, exponent, offset] = [number("amplitude", 1.0), number("exponent", 1.0), number("offset", 0.0)];
    let kind = attr("type").unwrap_or("identity");
    std::array::from_fn(|i| {
        let v = i as f32 / 255.0;
        let out = match (kind, values.len()) {
            ("table", n @ 1..) => {
                let at = v * (n - 1) as f32;
                let k = (at as usize).min(n - 1);
                values[k] + (at - k as f32) * (values[(k + 1).min(n - 1)] - values[k])
            }
            ("discrete", n @ 1..) => values[((v * n as f32) as usize).min(n - 1)],
            ("linear", _) => slope * v + intercept,
            ("gamma", _) => amplitude * v.powf(exponent) + offset,
            _ => v,
        };
        (out.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
    })
}

/// `None` si las medidas y los números no cuadran.
fn convolution(p: &Primitive<'_>) -> Option<Convolution> {
    let order = p.pair("order", 3.0);
    if order.iter().any(|v| *v < 1.0 || v.fract() != 0.0) {
        return None;
    }
    let order = order.map(|v| v as usize);
    let kernel = numbers(p.attr("kernelMatrix")?);
    if order[0].checked_mul(order[1]) != Some(kernel.len()) {
        return None;
    }
    let sum: f32 = kernel.iter().sum();
    let divisor = p.number("divisor", 0.0);
    let target = |name: &str, side: usize| {
        let at = p.number(name, (side / 2) as f32);
        (at >= 0.0 && at < side as f32).then_some(at as usize)
    };
    Some(Convolution {
        order,
        divisor: [divisor, sum].into_iter().find(|v| *v != 0.0).unwrap_or(1.0),
        bias: p.number("bias", 0.0),
        target: [target("targetX", order[0])?, target("targetY", order[1])?],
        edges: match p.attr("edgeMode") {
            Some("wrap") => EdgeMode::Wrap,
            Some("none") => EdgeMode::None,
            _ => EdgeMode::Duplicate,
        },
        keeps_alpha: p.attr("preserveAlpha") == Some("true"),
        kernel,
    })
}
