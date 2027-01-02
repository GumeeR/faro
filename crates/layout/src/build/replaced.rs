//! Elementos que se dibujan por su cuenta y lo que miden.

use faro_css::ComputedStyle;
use faro_css::values::{Appearance, Content, ContentItem};
use faro_dom::{Element, Namespace, NodeId, names};

use super::Builder;
use crate::input::NaturalSize;
use crate::tree::{Replaced, ReplacedKind};
use faro_base::Size;

impl Builder<'_> {
    /// Qué se dibuja en un elemento, si es de los que no tienen cajas dentro.
    pub(super) fn replaced_kind(&self, node: NodeId, style: &ComputedStyle) -> Option<Replaced> {
        // `content: url(foto.png)` sustituye el contenido de cualquier elemento.
        if let Content::Items { items, .. } = style.content()
            && let [ContentItem::Image(image)] = &**items
        {
            let natural = self.content.image_size(image).scaled(style.effective_zoom());
            return Some(Replaced { kind: ReplacedKind::Image, natural, image: Some(image.clone().into()) });
        }
        let element = self.document.element(node)?;
        let name = element.local_name();
        if *element.namespace() == Namespace::Svg {
            // Las partes de un dibujo no tienen cajas propias: solo cuenta el de fuera.
            let natural = self.svg_size(node);
            return (*name == names::SVG).then_some(Replaced { kind: ReplacedKind::Svg, natural, image: None });
        }
        if *element.namespace() != Namespace::Html {
            return None;
        }
        let own = self.content.natural_size(node);
        let fixed = |width: f32, height: f32| NaturalSize::new(Size::new(width, height));
        // Los controles tienen medidas, pero no proporción: al ensanchar un deslizador no crece.
        let control = |width: f32, height: f32| NaturalSize { ratio: None, ..fixed(width, height) };
        let (kind, natural) = match *name {
            names::IMG if self.content.is_broken(node) => {
                let has_address = element.attr(&names::SRC).is_some_and(|src| !src.is_empty());
                match alternative(element) {
                    // Lo que dice se escribe. Sin eso queda el icono de imagen rota, que no crece con la caja.
                    Some(text) if !text.is_empty() => return None,
                    None if has_address => (ReplacedKind::Image, control(16.0, 16.0)),
                    // Sin dirección ni texto no es nada: muchas páginas dejan así las que aún no hacen falta.
                    _ => (ReplacedKind::Image, NaturalSize::default()),
                }
            }
            names::IMG => (ReplacedKind::Image, own),
            names::CANVAS => {
                let side = |attr, default: f32| dimension(element.attr(attr)).unwrap_or(default);
                (ReplacedKind::Canvas, fixed(side(&names::WIDTH, 300.0), side(&names::HEIGHT, 150.0)))
            }
            names::VIDEO => (ReplacedKind::Video, if own.width.is_some() { own } else { fixed(300.0, 150.0) }),
            names::AUDIO => (ReplacedKind::Video, control(300.0, 54.0)),
            names::IFRAME | names::EMBED | names::OBJECT => (ReplacedKind::Frame, NaturalSize::default()),
            names::PROGRESS => (ReplacedKind::Progress, NaturalSize::default()),
            names::METER => (ReplacedKind::Meter, NaturalSize::default()),
            names::INPUT => match element.attr(&names::TYPE).unwrap_or("").to_ascii_lowercase().as_str() {
                kind @ ("checkbox" | "radio") => {
                    // Si los dibuja la página, miden lo que diga ella y nada más.
                    let side = if *style.appearance() == Appearance::None { 0.0 } else { 13.0 };
                    let kind = if kind == "radio" { ReplacedKind::Radio } else { ReplacedKind::Checkbox };
                    (kind, control(side, side))
                }
                "range" => (ReplacedKind::Range, self.slider_size(node, style)),
                "color" => (ReplacedKind::ColorWell, control(44.0, 23.0)),
                "image" => (ReplacedKind::Image, own),
                _ => return None,
            },
            _ => return None,
        };
        Some(Replaced { kind, natural: natural.scaled(style.effective_zoom()), image: None })
    }

    /// Lo que mide un deslizador. Con marcas necesita sitio para ellas, y como el disco va en medio, lo mismo al otro lado.
    fn slider_size(&self, node: NodeId, style: &ComputedStyle) -> NaturalSize {
        let list = self.document.attr(node, &names::LIST).filter(|id| !id.is_empty());
        let list = list.and_then(|id| self.document.element_by_id_in(self.document.tree_root(node), id));
        let has_marks = list.is_some_and(|list| self.document.is_html(list, &names::DATALIST));
        let (length, thick) = (129.0, if has_marks { 22.0 } else { 16.0 });
        let size = match () {
            () if *style.appearance() == Appearance::SliderVertical => Size::new(length, length),
            () if style.axes().vertical => Size::new(thick, length),
            () => Size::new(length, thick),
        };
        NaturalSize { width: Some(size.width), height: Some(size.height), ratio: None }
    }

    /// Medidas de un `<svg>` metido en el documento. `width` y `height` son propiedades de CSS y ya están en el estilo; aquí solo hace falta la
    /// proporción.
    fn svg_size(&self, node: NodeId) -> NaturalSize {
        let ratio = self.document.attr(node, &names::VIEW_BOX).and_then(|text| {
            let mut parts = text.split(|c: char| c == ',' || c.is_ascii_whitespace()).filter(|p| !p.is_empty());
            let mut next = || parts.next()?.parse::<f32>().ok().filter(|n| n.is_finite());
            let [_, _, width, height] = [next()?, next()?, next()?, next()?];
            (width > 0.0 && height > 0.0).then_some(Size::new(width, height))
        });
        NaturalSize { width: None, height: None, ratio }
    }
}

/// Lo que se escribe en el lugar de una imagen que no se puede ver: su texto alternativo o, si no tiene, su título.
pub(super) fn alternative(element: &Element) -> Option<&str> {
    element.attr(&names::ALT).or_else(|| element.attr(&names::TITLE))
}

/// Medida de un atributo como `width="300"`: un entero sin signo, con lo que haya detrás ignorado.
fn dimension(text: Option<&str>) -> Option<f32> {
    let text = text?.trim_ascii_start();
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    text[..digits].parse::<u32>().ok().map(|n| n as f32)
}
