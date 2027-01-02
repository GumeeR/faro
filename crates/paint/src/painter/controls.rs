//! El aspecto de los controles de formulario cuando la página no les da otro.

use std::sync::Arc;

use faro_base::{Color, FillRule, Path, Point, Rect, Sides};
use faro_css::ComputedStyle;
use faro_css::values::{Appearance, AutoOr, Direction};
use faro_dom::{NodeId, names};
use faro_layout::{BoxId, Pseudo, ReplacedKind, Source};

use super::borders::line_of;
use super::boxes::{Frame, inset};
use super::{Painter, Place};
use crate::list::{Draw, Paint, Shape};
use crate::source::{Control, Level};

/// Los colores de los controles de Chromium, para el esquema claro y el oscuro.
#[derive(Clone, Copy)]
struct Palette {
    border: Color,
    /// La raya que rodea una barra o un deslizador, que deja ver lo que tiene debajo.
    outline: Color,
    field: Color,
    button: Color,
    accent: Color,
    mark: Color,
    track: Color,
}

impl Palette {
    fn new(is_dark: bool, control: &Control, accent: Option<Color>) -> Palette {
        let hex = Color::from_hex;
        let (disabled, hovered, active) = (control.is_disabled, control.is_hovered, control.is_active);
        let pick = |normal: Color, hover: Color, press: Color, off: Color| match (disabled, active, hovered) {
            (true, ..) => off,
            (_, true, _) => press,
            (_, _, true) => hover,
            _ => normal,
        };
        if is_dark {
            Palette {
                border: pick(hex(0x858585), hex(0xacacac), hex(0x6e6e6e), hex(0x858585).with_alpha(0.3)),
                outline: hex(0x858585).with_alpha(if disabled { 0.3 } else { 1.0 }),
                field: if disabled { hex(0x3b3b3b).with_alpha(0.3) } else { hex(0x3b3b3b) },
                button: pick(hex(0x6b6b6b), hex(0x7b7b7b), hex(0x616161), hex(0x6b6b6b).with_alpha(0.3)),
                accent: accent.unwrap_or(pick(
                    hex(0x99c8ff),
                    hex(0xd1e6ff),
                    hex(0x61a9ff),
                    hex(0x757575).with_alpha(0.3),
                )),
                mark: hex(0x3b3b3b),
                track: hex(0x3b3b3b),
            }
        } else {
            Palette {
                border: pick(hex(0x767676), hex(0x4f4f4f), hex(0x8d8d8d), hex(0x767676).with_alpha(0.3)),
                outline: hex(0x767676).with_alpha(if disabled { 0.3 } else { 0.5 }),
                field: if disabled { hex(0xf8f8f8) } else { Color::WHITE },
                button: pick(hex(0xefefef), hex(0xe5e5e5), hex(0xf5f5f5), hex(0xeeeeee)),
                accent: accent.unwrap_or(pick(hex(0x0075ff), hex(0x005cc8), hex(0x3793ff), hex(0xd1d1d1))),
                mark: if disabled { hex(0xefefef) } else { Color::WHITE },
                track: if disabled { hex(0xfafafa) } else { hex(0xefefef) },
            }
        }
    }
}

/// Si un control se dibuja con los colores del esquema oscuro. El color que ha elegido la página manda más que el esquema: si no se distingue de lo que
/// va a tener al lado, se usan los colores del otro.
fn is_dark_beside(accent: Option<Color>, is_dark: bool, light: Color, dark: Color) -> bool {
    /// Menos que esto no se distingue.
    const ENOUGH: f32 = 3.0;
    let Some(accent) = accent else { return is_dark };
    let (from_light, from_dark) = (contrast(accent, light), contrast(accent, dark));
    match is_dark {
        true if from_dark >= ENOUGH => true,
        false if from_light >= ENOUGH => false,
        _ => from_dark > from_light,
    }
}

/// El contraste de dos colores, como lo define la guía de accesibilidad de la web.
fn contrast(a: Color, b: Color) -> f32 {
    let light = |c: Color| {
        let linear = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b) + 0.05
    };
    let (a, b) = (light(a), light(b));
    a.max(b) / a.min(b)
}

/// Hacia dónde crece un deslizador o una barra.
#[derive(Clone, Copy)]
struct Along {
    is_vertical: bool,
    /// Empieza por la derecha o por abajo.
    is_flipped: bool,
}

/// Si un deslizador está de pie, y si empieza por la derecha o por abajo.
pub fn slider_axis(style: &ComputedStyle) -> (bool, bool) {
    let along = Along::of(style);
    (along.is_vertical, along.is_flipped)
}

impl Along {
    fn of(style: &ComputedStyle) -> Along {
        if *style.appearance() == Appearance::SliderVertical {
            return Along { is_vertical: true, is_flipped: true };
        }
        let axes = style.axes();
        Along { is_vertical: axes.vertical, is_flipped: axes.inline_flipped }
    }

    /// Pasa a su sitio un rectángulo pensado para una barra tumbada que crece hacia la derecha: `x` es lo que hay desde el principio, e `y`, desde
    /// el medio.
    fn place(self, rect: Rect, local: Rect) -> Rect {
        let length = if self.is_vertical { rect.height } else { rect.width };
        let start = if self.is_flipped { length - local.right() } else { local.x };
        if self.is_vertical {
            Rect::new(rect.x + rect.width / 2.0 + local.y, rect.y + start, local.height, local.width)
        } else {
            Rect::new(rect.x + start, rect.y + rect.height / 2.0 + local.y, local.width, local.height)
        }
    }

    fn length(self, rect: Rect) -> f32 {
        if self.is_vertical { rect.height } else { rect.width }
    }
}

/// Las cajas de control que pinta el navegador.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Theme {
    Button,
    Field,
    /// Lo que se dibuja no tiene fondo: un deslizador deja ver lo que tiene detrás, diga lo que diga la hoja de estilos del navegador.
    Bare,
}

impl Painter<'_> {
    /// Verdadero si una caja es un control al que la página no le ha cambiado ni el borde ni el fondo.
    pub(super) fn is_themed(&self, id: BoxId) -> bool {
        self.theme_of(id).is_some()
    }

    fn theme_of(&self, id: BoxId) -> Option<Theme> {
        let b = &self.tree[id];
        let Source::Element(node) = b.source else { return None };
        let style = &*b.style;
        if *style.appearance() == Appearance::None || style.is_restyled() {
            return None;
        }
        let element = self.scene.document.element(node)?;
        let kind = match *element.local_name() {
            // Una lista siempre a la vista es una caja corriente, con el fondo y el borde que diga su estilo.
            names::SELECT if !self.is_menu(node) => return None,
            names::BUTTON | names::SELECT => Theme::Button,
            names::TEXTAREA => Theme::Field,
            names::INPUT => match element.attr(&names::TYPE).unwrap_or("").to_ascii_lowercase().as_str() {
                "button" | "submit" | "reset" => Theme::Button,
                "color" => Theme::Button,
                "range" => Theme::Bare,
                "checkbox" | "radio" | "file" | "image" | "hidden" => return None,
                _ => Theme::Field,
            },
            _ => return None,
        };
        Some(kind)
    }

    fn control_state(&self, node: NodeId) -> Control {
        let control = self.scene.source.control(node);
        control.unwrap_or_else(|| Control::from_document(self.scene.document, node))
    }

    /// Los colores de un control. `is_box` es verdadero en las casillas, que solo llevan color cuando están marcadas.
    fn palette(&self, control: &Control, style: &ComputedStyle, is_box: bool) -> Palette {
        let has_accent = !is_box || control.is_checked || control.is_indeterminate;
        let accent = match style.accent_color() {
            AutoOr::Value(color) if !control.is_disabled && has_accent => Some(color.to_srgb(*style.color())),
            _ => None,
        };
        let is_dark = style.color_scheme().is_dark(self.scene.source.prefers_dark());
        // Una casilla tiene al lado el color de su marca, y una barra, el de la parte que le falta.
        let light = if is_box { Color::WHITE } else { Color::from_hex(0xefefef) };
        Palette::new(is_dark_beside(accent, is_dark, light, Color::from_hex(0x3b3b3b)), control, accent)
    }

    /// El fondo y el borde de un botón, un campo de texto o una lista desplegable.
    pub(super) fn control_box(&mut self, id: BoxId, frame: &Frame, place: &Place) {
        let Some(theme) = self.theme_of(id).filter(|theme| *theme != Theme::Bare) else { return };
        let style = self.style(id);
        let node = self.tree.node_of(id);
        let palette = self.palette(&self.control_state(node), style, false);
        let color = if theme == Theme::Button { palette.button } else { palette.field };
        let is_select = self.scene.document.is_html(node, &names::SELECT);
        let radius = 2.0;
        let shape = Shape::rounded(inset(frame.rect, Sides::all(0.5)), [(radius, radius); 4]);
        self.fill(place, shape, if is_select { palette.field } else { color });
        self.thin_border(frame.rect, radius, palette.border, place);
        if is_select {
            self.select_arrow(frame.rect, style, place);
        }
    }

    /// La flecha que abre las sugerencias de un campo, mientras se usa o se le pasa el ratón por encima.
    pub(super) fn list_arrow(&mut self, id: BoxId, place: &Place) {
        let b = &self.tree[id];
        let Source::Element(node) = b.source else { return };
        if !self.scene.document.is_html(node, &names::INPUT) || self.scene.document.attr(node, &names::LIST).is_none() {
            return;
        }
        let control = self.control_state(node);
        if !control.has_list || control.is_disabled || !(control.is_hovered || control.is_focused) {
            return;
        }
        let style = self.style(id);
        let area = self.snap(b.content_box().translate(place.at));
        // Un triángulo como el de un `<summary>` abierto, con el mismo hueco a un lado que Chromium.
        let em = style.font_size().px;
        let (side, gap) = (0.66 * em, 0.34 * em);
        let x = if *style.direction() == Direction::Rtl { area.x + gap } else { area.right() - gap - side };
        let y = area.y + (area.height - side * 0.86) / 2.0 + 0.1 * em;
        let mut path = Path::new();
        path.move_to(Point::new(x, y));
        path.line_to(Point::new(x + side / 2.0, y + side * 0.86));
        path.line_to(Point::new(x + side, y));
        path.close();
        self.fill(place, Shape::Path(Arc::new(path), FillRule::NonZero), style.color().to_srgb());
    }

    /// Una línea de un píxel por dentro de un rectángulo.
    fn thin_border(&mut self, rect: Rect, radius: f32, color: Color, place: &Place) {
        let r = inset(rect, Sides::all(0.5));
        let path = Path::elliptical_rect(r, [(radius, radius); 4]);
        let clip = self.cut_clip(place);
        self.out.add(place.space, clip, Draw::Stroke(Arc::new(path), line_of(1.0), Paint::Color(color)));
    }

    /// Una lista desplegable conserva la flecha aunque la página le cambie el borde y el fondo.
    pub(super) fn is_native_select(&self, id: BoxId) -> bool {
        let b = &self.tree[id];
        *b.style.appearance() != Appearance::None
            && matches!(b.source, Source::Element(node) if self.scene.document.is_html(node, &names::SELECT) && self.is_menu(node))
    }

    /// Es un desplegable, y no una lista siempre a la vista: ni se pueden elegir varias ni pide enseñar más de una fila.
    fn is_menu(&self, node: NodeId) -> bool {
        self.scene.document.element(node).is_some_and(|element| faro_layout::list_rows(element).is_none())
    }

    /// La punta de flecha de una lista desplegable.
    pub(super) fn select_arrow(&mut self, rect: Rect, style: &ComputedStyle, place: &Place) {
        let is_rtl = style.direction().as_str() == "rtl";
        let zoom = style.effective_zoom();
        let x = if is_rtl { rect.x + 3.0 * zoom } else { rect.right() - 11.0 * zoom };
        let y = rect.y + rect.height / 2.0 - 2.5 * zoom;
        let mut path = Path::new();
        path.move_to(Point::new(x, y));
        path.line_to(Point::new(x + 4.0 * zoom, y + 4.0 * zoom));
        path.line_to(Point::new(x + 8.0 * zoom, y));
        let clip = self.cut_clip(place);
        let color = style.color().to_srgb();
        self.out.add(place.space, clip, Draw::Stroke(Arc::new(path), line_of(2.0 * zoom), Paint::Color(color)));
    }

    /// Las dos rayas de la esquina de la que se tira para cambiar el tamaño de una caja.
    pub(super) fn resize_grip(&mut self, frame: &Frame, is_rtl: bool, place: &Place) {
        let inner = frame.padding_box().0;
        if inner.width < 15.0 || inner.height < 15.0 {
            return;
        }
        let (x, y, side) = if is_rtl { (inner.x, inner.bottom(), 1.0) } else { (inner.right(), inner.bottom(), -1.0) };
        let mut path = Path::new();
        for reach in [9.0, 5.0] {
            path.move_to(Point::new(x + side * reach, y - 1.75));
            path.line_to(Point::new(x + side * 1.75, y - reach));
        }
        let clip = self.cut_clip(place);
        let color = Color::from_hex(0x767676);
        self.out.add(place.space, clip, Draw::Stroke(Arc::new(path), line_of(0.8), Paint::Color(color)));
    }

    /// Un control que se dibuja entero: casillas, deslizadores, barras.
    pub(super) fn control(&mut self, id: BoxId, kind: ReplacedKind, place: &Place) {
        let tree = self.tree;
        let b = &tree[id];
        let style = &*b.style;
        let content = b.content_box().translate(place.at);
        if !self.is_in_column(content, place) {
            return;
        }
        let rect = self.snap(content);
        if matches!(kind, ReplacedKind::Calendar | ReplacedKind::Clock) {
            self.picker_icon(rect, kind, style, place);
            return;
        }
        if *style.appearance() == Appearance::None {
            return;
        }
        let control = self.control_state(tree.node_of(id));
        let is_box = matches!(kind, ReplacedKind::Checkbox | ReplacedKind::Radio);
        let palette = self.palette(&control, style, is_box);
        let along = Along::of(style);
        match kind {
            ReplacedKind::Checkbox => self.checkbox(rect, &palette, &control, place),
            ReplacedKind::Radio => self.radio(rect, &palette, &control, place),
            ReplacedKind::Range => self.range(rect, along, &palette, &control, style.color().to_srgb(), place),
            ReplacedKind::Progress => self.progress(rect, along, &palette, &control, place),
            // Este se redondea entero después de centrarse.
            ReplacedKind::Meter => {
                let is_dark = style.color_scheme().is_dark(self.scene.source.prefers_dark());
                self.meter(content.to_f32(), along, is_dark, &control, place);
            }
            ReplacedKind::ColorWell => self.color_well(rect, &palette, &control, place),
            _ => {}
        }
    }

    /// El fondo de la parte de una fecha en la que está el teclado.
    pub(super) fn focused_piece(&mut self, id: BoxId, rect: Rect, place: &Place) {
        /// El azul de lo seleccionado, `Highlight`.
        const HIGHLIGHT: Color = Color::from_rgba8(0x80, 0xbc, 0xfe, 0x99);
        let Source::Pseudo(node, Pseudo::Date(piece)) = self.tree[id].source else { return };
        if self.control_state(node).piece == Some(piece) {
            self.fill(place, Shape::Rect(rect), HIGHLIGHT);
        }
    }

    /// El dibujo del botón que abre un calendario: una hoja de calendario o un reloj. Si la página le pone otro fondo, ya no está.
    fn picker_icon(&mut self, rect: Rect, kind: ReplacedKind, style: &ComputedStyle, place: &Place) {
        if style.is_restyled() {
            return;
        }
        let is_dark = style.color_scheme().is_dark(self.scene.source.prefers_dark());
        let color = if is_dark { Color::WHITE } else { Color::BLACK };
        let r = largest_square(rect);
        let at = |x: f32, y: f32| Point::new(r.x + r.width * x, r.y + r.height * y);
        let part = |x: f32, y: f32, right: f32, bottom: f32| {
            Rect::new(r.x + r.width * x, r.y + r.height * y, r.width * (right - x), r.height * (bottom - y))
        };
        let clip = self.cut_clip(place);
        if kind == ReplacedKind::Clock {
            let dial = Path::ellipse(r.center(), r.width * 0.375, r.height * 0.375);
            let stroke = line_of(r.width / 12.0);
            self.out.add(place.space, clip, Draw::Stroke(Arc::new(dial), stroke, Paint::Color(color)));
            let mut hands = Path::new();
            let corners = [(11.0, 7.0), (12.5, 7.0), (12.5, 12.25), (17.0, 14.92), (16.25, 16.15), (11.0, 13.0)];
            for (i, (x, y)) in corners.into_iter().enumerate() {
                let p = at(x / 24.0, y / 24.0);
                if i == 0 { hands.move_to(p) } else { hands.line_to(p) }
            }
            hands.close();
            self.fill(place, Shape::Path(Arc::new(hands), FillRule::NonZero), color);
            return;
        }
        let corner = r.width * 0.08;
        let mut page = Path::elliptical_rect(part(0.1, 0.119, 0.9, 0.9125), [(corner, corner); 4]);
        // El hueco de la hoja, al revés, para que quede vacío.
        for (i, (x, y)) in [(0.181, 0.3125), (0.181, 0.831), (0.819, 0.831), (0.819, 0.3125)].into_iter().enumerate() {
            if i == 0 { page.move_to(at(x, y)) } else { page.line_to(at(x, y)) }
        }
        page.close();
        self.fill(place, Shape::Path(Arc::new(page), FillRule::EvenOdd), color);
        self.fill(place, Shape::Rect(part(0.225, 0.0375, 0.3, 0.125)), color);
        self.fill(place, Shape::Rect(part(0.7, 0.0375, 0.775, 0.125)), color);
    }

    fn checkbox(&mut self, rect: Rect, palette: &Palette, control: &Control, place: &Place) {
        let r = largest_square(rect);
        let radii = [(2.0, 2.0); 4];
        if !control.is_checked && !control.is_indeterminate {
            self.fill(place, Shape::rounded(inset(r, Sides::all(0.5)), radii), palette.field);
            self.thin_border(r, 2.0, palette.border, place);
            return;
        }
        self.fill(place, Shape::rounded(r, radii), palette.accent);
        let mut path = Path::new();
        let at = |x: f32, y: f32| Point::new(r.x + r.width * x, r.y + r.height * y);
        if control.is_indeterminate {
            path.move_to(at(0.2, 0.5));
            path.line_to(at(0.8, 0.5));
        } else {
            path.move_to(at(0.2, 0.5));
            path.line_to(at(0.4, 0.7));
            path.line_to(at(0.8, 0.2));
        }
        let clip = self.cut_clip(place);
        let stroke = line_of(r.height * 0.16);
        self.out.add(place.space, clip, Draw::Stroke(Arc::new(path), stroke, Paint::Color(palette.mark)));
    }

    fn radio(&mut self, rect: Rect, palette: &Palette, control: &Control, place: &Place) {
        let r = largest_square(rect);
        let disc = |r: Rect| {
            let path = Path::ellipse(r.center(), r.width / 2.0, r.height / 2.0);
            Shape::Path(Arc::new(path), FillRule::NonZero)
        };
        self.fill(place, disc(inset(r, Sides::all(0.5))), palette.field);
        let color = if control.is_checked { palette.accent } else { palette.border };
        self.thin_border(r, r.width / 2.0, color, place);
        if control.is_checked {
            self.fill(place, disc(inset(r, Sides::all(r.width * 0.2))), palette.accent);
        }
    }

    fn range(&mut self, rect: Rect, along: Along, palette: &Palette, control: &Control, color: Color, place: &Place) {
        const THUMB: f32 = 16.0;
        // El disco se queda un poco por dentro del sitio que tiene.
        const DISC: f32 = 15.0;
        const TRACK: f32 = 8.0;
        let fraction = control.fraction.unwrap_or(0.5).clamp(0.0, 1.0);
        let length = along.length(rect);
        let radii = [(TRACK / 2.0, TRACK / 2.0); 4];
        let bar = |from: f32, to: f32| along.place(rect, Rect::new(from, -TRACK / 2.0, (to - from).max(0.0), TRACK));
        let track = bar(1.0, length - 1.0);
        self.fill(place, Shape::rounded(track, radii), palette.track);
        let run = (length - THUMB).max(0.0);
        let at = run * fraction + THUMB / 2.0;
        self.fill(place, Shape::rounded(bar(1.0, at), radii), palette.accent);
        self.thin_border(track, TRACK / 2.0, palette.outline, place);
        for mark in &control.marks {
            let mark = Rect::new((run * mark).round() + THUMB / 2.0 - 1.0, TRACK - 1.0, 1.0, 4.0);
            self.fill(place, Shape::Rect(along.place(rect, mark)), color);
        }
        let center = along.place(rect, Rect::new(at, 0.0, 0.0, 0.0));
        let thumb = Path::ellipse(center.origin(), DISC / 2.0, DISC / 2.0);
        self.fill(place, Shape::Path(Arc::new(thumb), FillRule::NonZero), palette.accent);
    }

    fn progress(&mut self, rect: Rect, along: Along, palette: &Palette, control: &Control, place: &Place) {
        let thickness = if along.is_vertical { rect.width } else { rect.height } / 2.0;
        let length = along.length(rect);
        let bar = |to: f32| along.place(rect, Rect::new(0.0, -thickness / 2.0, to, thickness));
        let track = bar(length);
        let radii = [(thickness / 2.0, thickness / 2.0); 4];
        self.fill(place, Shape::rounded(track, radii), palette.track);
        let clip = self.cut_clip(place);
        let clip = self.out.clip(clip, place.space, Shape::rounded(track, radii));
        let inner = Place { clip, column: None, ..*place };
        let shape = match control.fraction {
            Some(fraction) => Shape::Rect(bar(length * fraction.clamp(0.0, 1.0))),
            // No se sabe cuánto falta: un trozo de la quinta parte, que quien anima mueve de lado a lado.
            None => Shape::rounded(bar(length * 0.2), radii),
        };
        self.fill(&inner, shape, palette.accent);
        self.thin_border(track, thickness / 2.0, palette.outline, place);
    }

    fn meter(&mut self, rect: Rect, along: Along, is_dark: bool, control: &Control, place: &Place) {
        let whole = if along.is_vertical { rect.width } else { rect.height };
        let thickness = (whole / 2.0).round();
        let bar = |rect: Rect, to: f32, half: f32| along.place(rect, Rect::new(0.0, -half, to, 2.0 * half));
        let track = bar(rect, along.length(rect), thickness / 2.0);
        let track = Rect::new(track.x.round(), track.y.round(), track.width, track.height);
        let round = |half: f32| [(half, half); 4];
        let pick = |light: u32, dark: u32| Color::from_hex(if is_dark { dark } else { light });
        self.fill(place, Shape::rounded(track, round(thickness / 2.0)), pick(0xcacaca, 0x858585));
        // El borde no se pisa: lo de dentro va por dentro de él.
        let inside = inset(track, Sides::all(1.0));
        let half = (thickness / 2.0 - 1.0).max(0.0);
        let shape = Shape::rounded(inside, round(half));
        self.fill(place, shape.clone(), pick(0xefefef, 0x3b3b3b));
        let color = match control.level {
            Level::Good => pick(0x107c10, 0x74b374),
            Level::Fair => pick(0xffb900, 0xf2c812),
            Level::Poor => pick(0xd83b01, 0xe98972),
        };
        let fraction = control.fraction.unwrap_or(0.0).clamp(0.0, 1.0);
        let clip = self.cut_clip(place);
        let clip = self.out.clip(clip, place.space, shape);
        let inner = Place { clip, column: None, ..*place };
        let filled = (along.length(inside) * fraction).round();
        self.fill(&inner, Shape::Rect(bar(inside, filled, half)), color);
    }

    fn color_well(&mut self, rect: Rect, palette: &Palette, control: &Control, place: &Place) {
        let inner = inset(rect, Sides::new(4.0, 2.0, 4.0, 2.0));
        self.fill(place, Shape::Rect(inner), control.color.unwrap_or(Color::BLACK));
        self.thin_border(inner, 0.0, palette.border, place);
    }
}

fn largest_square(rect: Rect) -> Rect {
    let side = rect.width.min(rect.height);
    Rect::new(rect.x + (rect.width - side) / 2.0, rect.y + (rect.height - side) / 2.0, side, side)
}
