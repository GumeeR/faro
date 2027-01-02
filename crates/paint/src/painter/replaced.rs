//! Contenido que se dibuja de una pieza: imágenes, lienzos, SVG y viñetas.

use std::sync::Arc;

use faro_base::{FillRule, Lu, Path, Point, Rect, Size};
use faro_css::ComputedStyle;
use faro_css::values::{Direction, ObjectFit};
use faro_layout::{BoxId, BoxKind, MarkerShape, NaturalSize, Replaced, ReplacedKind, font_request};

use super::backgrounds::sampling;
use super::borders::line_of;
use super::boxes::Frame;
use super::{Painter, Place};
use crate::list::{Draw, Paint, SQUARE, Shape};

impl Painter<'_> {
    /// Lo que se ve dentro de una caja reemplazada.
    pub(super) fn content(&mut self, id: BoxId, place: &Place) {
        if !self.is_visible(id) || self.only_text {
            return;
        }
        let tree = self.tree;
        match &tree[id].kind {
            BoxKind::Marker(shape) => self.marker(id, *shape, place),
            BoxKind::Replaced(replaced) => match replaced.kind {
                ReplacedKind::Image | ReplacedKind::Canvas | ReplacedKind::Frame | ReplacedKind::Svg => {
                    self.image(id, replaced, place)
                }
                ReplacedKind::Video => {
                    self.image(id, replaced, place);
                    self.media(id, place);
                }
                _ => self.control(id, replaced.kind, place),
            },
            _ => {}
        }
    }

    fn media(&mut self, id: BoxId, place: &Place) {
        let tree = self.tree;
        let b = &tree[id];
        let content = b.content_box().translate(place.at);
        if !self.is_in_column(content, place) {
            return;
        }
        let (source, node, area) = (self.scene.source, tree.node_of(id), self.snap(content));
        let bar = source.media(node);
        if let Some(text) = source.caption(node) {
            self.caption(text, area, bar.is_some(), &b.style, place);
        }
        if let Some(bar) = bar {
            self.media_bar(&bar, area, &b.style, place);
        }
    }

    fn image(&mut self, id: BoxId, replaced: &Replaced, place: &Place) {
        let tree = self.tree;
        let b = &tree[id];
        let style = &*b.style;
        let content = b.content_box().translate(place.at);
        if content.width <= Lu::ZERO || content.height <= Lu::ZERO || !self.is_in_column(content, place) {
            return;
        }
        let area = content.to_f32();
        let picture = match &replaced.image {
            Some(image) => self.picture(style, image, area.size()),
            None => self.scene.source.content(tree.node_of(id), area.size()),
        };
        let Some(picture) = picture else { return };
        let fitted = fit(style, area.size(), replaced.natural).translate(area.origin());
        let target = Rect::from_edges(
            self.snap_edge(fitted.x),
            self.snap_edge(fitted.y),
            self.snap_edge(fitted.right()),
            self.snap_edge(fitted.bottom()),
        );
        if target.width <= 0.0 || target.height <= 0.0 {
            return;
        }
        // Con las esquinas redondeadas, el contenido sigue la curva que queda por dentro del relleno.
        let frame = Frame::new(
            self.snap(b.border_box().translate(place.at)),
            style,
            b.border.map(Lu::to_f32),
            b.padding.map(Lu::to_f32),
        );
        let radii = frame.content_box().1;
        let visible = self.snap(content);
        let shape = if radii == SQUARE && visible.contains_rect(&target) {
            Shape::Rect(target)
        } else {
            Shape::rounded(visible, radii)
        };
        let clip = self.cut_clip(place);
        self.draw_picture(place, clip, picture, target, shape, sampling(style));
    }

    /// La viñeta de un elemento de lista, con las medidas de Blink: todas salen de lo que suben las letras.
    fn marker(&mut self, id: BoxId, shape: MarkerShape, place: &Place) {
        let style = self.style(id);
        let ascent = self.scene.fonts.primary(&font_request(style)).metrics().ascent.round() as i32;
        let at = place.at;
        let color = style.color().to_srgb();
        let square = |x: i32, y: i32, side: i32| {
            self.snap(Rect::new(at.x + Lu::px(x), at.y + Lu::px(y), Lu::px(side), Lu::px(side)))
        };
        let bullet = square(1, 3 * (ascent - ascent * 2 / 3) / 2, (ascent * 2 / 3 + 1) / 2);
        let clip = self.cut_clip(place);
        match shape {
            MarkerShape::Disc => {
                let path = Path::ellipse(bullet.center(), bullet.width / 2.0, bullet.height / 2.0);
                self.fill(place, Shape::Path(Arc::new(path), FillRule::NonZero), color);
            }
            MarkerShape::Circle => {
                // La línea va por el borde del disco: asoma medio píxel.
                let path = Path::ellipse(bullet.center(), bullet.width / 2.0, bullet.height / 2.0);
                self.out.add(place.space, clip, Draw::Stroke(Arc::new(path), line_of(1.0), Paint::Color(color)));
            }
            MarkerShape::Square => self.fill(place, Shape::Rect(bullet), color),
            MarkerShape::DisclosureClosed | MarkerShape::DisclosureOpen => {
                // Es un triángulo equilátero que se apoya en la línea de las letras.
                let side = style.font_size().px * 0.66;
                let origin = self.snap(Rect::new(at.x, at.y + Lu::px(ascent), Lu::ZERO, Lu::ZERO)).origin();
                let r = Rect::new(origin.x, origin.y - side, side, side);
                let is_rtl = *style.direction() == Direction::Rtl;
                let corners = if shape == MarkerShape::DisclosureOpen {
                    [(0.0, 0.07), (0.5, 0.93), (1.0, 0.07)]
                } else {
                    [(0.0, 0.0), (0.86, 0.5), (0.0, 1.0)]
                };
                let mut path = Path::new();
                for (i, (x, y)) in corners.into_iter().enumerate() {
                    let x = if is_rtl { 1.0 - x } else { x };
                    let p = Point::new(r.x + x * r.width, r.y + y * r.height);
                    if i == 0 { path.move_to(p) } else { path.line_to(p) }
                }
                path.close();
                self.fill(place, Shape::Path(Arc::new(path), FillRule::NonZero), color);
            }
        }
    }
}

/// Dónde queda un contenido con esas medidas en una caja, según `object-fit` y `object-position`.
fn fit(style: &ComputedStyle, area: Size, natural: NaturalSize) -> Rect {
    let own = match (natural.width, natural.height, natural.aspect()) {
        (Some(w), Some(h), _) => Some(Size::new(w, h)),
        (_, _, Some(ratio)) => {
            let w = area.width.min(area.height * ratio);
            Some(Size::new(w, w / ratio))
        }
        _ => None,
    };
    let Some(own) = own.filter(|own| own.width > 0.0 && own.height > 0.0) else {
        return Rect::new(0.0, 0.0, area.width, area.height);
    };
    let scaled = |k: f32| Size::new(own.width * k, own.height * k);
    let (x, y) = (area.width / own.width, area.height / own.height);
    let size = match style.object_fit() {
        ObjectFit::Fill => area,
        ObjectFit::Contain => scaled(x.min(y)),
        ObjectFit::Cover => scaled(x.max(y)),
        ObjectFit::None => own,
        ObjectFit::ScaleDown => scaled(x.min(y).min(1.0)),
    };
    let position = style.object_position();
    Rect::new(
        position.x.resolve(area.width - size.width),
        position.y.resolve(area.height - size.height),
        size.width,
        size.height,
    )
}
