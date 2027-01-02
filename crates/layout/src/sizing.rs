//! De las propiedades de tamaño a píxeles: márgenes, bordes, rellenos, anchos, altos y sus límites (CSS Sizing 3 y 4).

use faro_base::{Lu, Point, Sides, Size};
use faro_css::ComputedStyle;
use faro_css::values::{
    AutoOr, BorderStyle, BoxSize, BoxSizing, Contain, Content, Direction, LengthOrPercentage, NoneOr, PositionScheme,
    SizeKeyword,
};

use crate::engine::{Engine, Frame, MinMax, Space};
use crate::replaced;
use crate::tree::{BoxId, BoxKind, LayoutBox, LayoutTree, MarkerShape, Pseudo, Source};

/// Márgenes, bordes y rellenos usados.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub(crate) struct Edges {
    pub margin: Sides<Lu>,
    pub border: Sides<Lu>,
    pub padding: Sides<Lu>,
    /// Lo que la leyenda de un `<fieldset>` ensancha el borde de arriba, que ya lo incluye. No se suma al alto que se le dé.
    pub legend_excess: Lu,
}

impl Edges {
    /// Lo que hay entre la caja de borde y la de contenido.
    pub fn insets(&self) -> Sides<Lu> {
        self.border + self.padding
    }
}

/// Píxeles de una longitud. Los porcentajes sin base valen cero.
pub(crate) fn length(value: &LengthOrPercentage, base: Option<Lu>) -> Lu {
    Lu::from_f32(value.resolve(base.unwrap_or(Lu::ZERO).to_f32()))
}

/// Lo mismo, pero `None` si hace falta una base y no la hay.
pub(crate) fn definite_length(value: &LengthOrPercentage, base: Option<Lu>) -> Option<Lu> {
    (base.is_some() || !value.has_percentage()).then(|| length(value, base))
}

/// Lo que separa del texto una viñeta que va dentro del elemento, al principio y al final. Son las medidas de Blink.
fn inside_marker_gap(b: &LayoutBox) -> (Lu, Lu) {
    if b.is_marker {
        return (Lu::ZERO, Lu::ZERO);
    }
    match (&b.kind, b.source, b.style.content()) {
        (BoxKind::Marker(MarkerShape::DisclosureClosed | MarkerShape::DisclosureOpen), ..) => {
            (Lu::ZERO, Lu::from_f32(b.style.font_size().px * 0.4))
        }
        (BoxKind::Marker(_), ..) => (Lu::px(-1), Lu::from_f32(b.style.font_size().px)),
        // Una imagen de `list-style-image`. La que se pone con `content` va sin hueco.
        (BoxKind::Replaced(_), Source::Pseudo(_, Pseudo::Marker), Content::Normal) => (Lu::ZERO, Lu::px(8)),
        _ => (Lu::ZERO, Lu::ZERO),
    }
}

/// Márgenes, bordes y rellenos de una caja. `percent_width` es el ancho del bloque contenedor, al que se refieren también los porcentajes
/// verticales. Los márgenes `auto` valen cero: los reparte quien la contiene, que es quien sabe cuánto sobra.
pub(crate) fn edges(b: &LayoutBox, percent_width: Option<Lu>) -> Edges {
    let s = &*b.style;
    let mut edges = Edges::default();
    // Las partes de una tabla no tienen márgenes, y las que no son celdas, tampoco relleno ni un borde que ocupe sitio (CSS 2 §17.5).
    let (has_margin, has_insets) = match b.kind {
        BoxKind::TableCell(_) => (false, true),
        BoxKind::TableRow | BoxKind::TableRowGroup | BoxKind::TableColumn | BoxKind::TableColumnGroup => (false, false),
        _ => (true, true),
    };
    if has_margin {
        let side = |m: &AutoOr<LengthOrPercentage>| m.value().map_or(Lu::ZERO, |v| length(v, percent_width));
        edges.margin =
            Sides::new(side(s.margin_top()), side(s.margin_right()), side(s.margin_bottom()), side(s.margin_left()));
        let (start, end) = inside_marker_gap(b);
        let (left, right) = if *s.direction() == Direction::Rtl { (end, start) } else { (start, end) };
        (edges.margin.left, edges.margin.right) = (edges.margin.left + left, edges.margin.right + right);
    }
    if has_insets {
        edges.border = b.collapsed_border.unwrap_or_else(|| style_border(s));
        edges.border.top += b.legend_excess;
        edges.legend_excess = b.legend_excess;
        // Con los bordes compartidos, el relleno de la tabla no cuenta. El de sus celdas, sí.
        if b.collapsed_border.is_some() && matches!(b.kind, BoxKind::Table(_)) {
            return edges;
        }
        let side = |p: &LengthOrPercentage| length(p, percent_width).non_negative();
        edges.padding = Sides::new(
            side(s.padding_top()),
            side(s.padding_right()),
            side(s.padding_bottom()),
            side(s.padding_left()),
        );
    }
    edges
}

/// Anchos de borde del estilo. `border-style: none` ya los deja a cero.
pub(crate) fn style_border(s: &ComputedStyle) -> Sides<Lu> {
    let side = |width: f32, style: &BorderStyle| {
        if matches!(style, BorderStyle::None | BorderStyle::Hidden) { Lu::ZERO } else { Lu::from_f32(width) }
    };
    Sides::new(
        side(s.border_top_width().0, s.border_top_style()),
        side(s.border_right_width().0, s.border_right_style()),
        side(s.border_bottom_width().0, s.border_bottom_style()),
        side(s.border_left_width().0, s.border_left_style()),
    )
}

/// Desplazamiento de `position: relative` (CSS Positioned Layout 3 §3.3). Cero en las demás.
pub(crate) fn relative_offset(tree: &LayoutTree, id: BoxId, percent: Size<Option<Lu>>) -> Point<Lu> {
    let s = &*tree[id].style;
    if *s.position() != PositionScheme::Relative {
        return Point::default();
    }
    let get = |v: &AutoOr<LengthOrPercentage>, base| v.value().and_then(|v| definite_length(v, base));
    // Si se dan los dos lados contrarios manda el del principio, según el sentido del bloque contenedor.
    let rtl = tree.container(id).is_some_and(|c| *tree[c].style.direction() == Direction::Rtl);
    let (left, right) = (get(s.left(), percent.width), get(s.right(), percent.width).map(|r| -r));
    let x = if rtl { right.or(left) } else { left.or(right) };
    let y = get(s.top(), percent.height).or(get(s.bottom(), percent.height).map(|b| -b));
    Point::new(x.unwrap_or_default(), y.unwrap_or_default())
}

/// Lo que mueven a un bloque las cajas en línea que ha partido.
pub(crate) fn carried_offset(tree: &LayoutTree, id: BoxId, percent: Size<Option<Lu>>) -> Point<Lu> {
    tree.enclosing_inlines(id).fold(Point::default(), |sum, inline| sum + relative_offset(tree, inline, percent))
}

/// Lo que mueven a un flotante las cajas en línea que lo contienen.
pub(crate) fn inline_offset(tree: &LayoutTree, id: BoxId, percent: Size<Option<Lu>>) -> Point<Lu> {
    let inlines = tree.ancestors(id).take_while(|a| tree[*a].is_fragmented());
    inlines.fold(Point::default(), |sum, inline| sum + relative_offset(tree, inline, percent))
}

/// Lo que llega a medir el lado mayor de una proporción que hay que agrandar.
const LARGE: f32 = (1 << 20) as f32;

/// Proporción preferida de una caja que no es reemplazada (CSS Sizing 4 §5.1).
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Ratio {
    /// Las dos medidas, y no su cociente: 564 de ancho con `564 / 390` son 390 de alto justos, y dividiendo antes sale una pizca menos.
    pub width: Lu,
    pub height: Lu,
    /// Se aplica a la caja de borde y no a la de contenido.
    pub border_box: bool,
}

impl Ratio {
    /// La de un ancho y un alto. `None` si alguno no vale, como en `0 / 1`.
    pub fn new(size: Size, border_box: bool) -> Option<Ratio> {
        let is_good = |v: f32| v.is_finite() && v > 0.0;
        if !is_good(size.width) || !is_good(size.height) {
            return None;
        }
        // Lo que no se puede escribir en 1/64 de píxel, como `1.7778 / 1`, se agranda: solo cuenta lo que mide uno respecto del otro.
        let is_exact = |v: f32| v < 1_000_000.0 && Lu::from_f32(v).to_f32() == v;
        let by = if is_exact(size.width) && is_exact(size.height) { 1.0 } else { LARGE / size.width.max(size.height) };
        let [width, height] = [size.width, size.height].map(|v| Lu::from_f32_round(v * by));
        (width > Lu::ZERO && height > Lu::ZERO).then_some(Ratio { width, height, border_box })
    }

    /// El `aspect-ratio` de una caja corriente.
    pub fn of(s: &ComputedStyle) -> Option<Ratio> {
        let ratio = s.aspect_ratio();
        // Con `auto 16/9` la cuenta se hace siempre con la caja de contenido.
        let border_box = *s.box_sizing() == BoxSizing::BorderBox && !ratio.auto;
        let [width, height] = ratio.ratio?;
        Ratio::new(Size::new(width, height), border_box)
    }

    /// Ancho de contenido que corresponde a un alto de contenido.
    pub fn width(self, height: Lu, insets: Sides<Lu>) -> Lu {
        if self.border_box {
            ((height + insets.vertical()).mul_div(self.width, self.height) - insets.horizontal()).non_negative()
        } else {
            height.mul_div(self.width, self.height)
        }
    }

    /// Alto de contenido que corresponde a un ancho de contenido.
    pub fn height(self, width: Lu, insets: Sides<Lu>) -> Lu {
        if self.border_box {
            ((width + insets.horizontal()).mul_div(self.height, self.width) - insets.vertical()).non_negative()
        } else {
            width.mul_div(self.height, self.width)
        }
    }
}

/// Con uno de sus lados se sabe el otro: tiene `aspect-ratio`, o es una imagen.
pub(crate) fn has_ratio(b: &LayoutBox) -> bool {
    match b.kind {
        BoxKind::Replaced(_) => crate::replaced::ratio(b, Sides::default()).is_some(),
        _ => Ratio::of(&b.style).is_some(),
    }
}

/// Pasa una medida escrita en la hoja de estilos a medida de la caja de contenido, según `box-sizing`.
pub(crate) fn to_content(s: &ComputedStyle, value: Lu, insets: Lu) -> Lu {
    let content = if *s.box_sizing() == BoxSizing::BorderBox { value - insets } else { value };
    content.non_negative()
}

/// Lo que hace falta para resolver los tamaños de una caja.
pub(crate) struct Sizer<'s> {
    pub id: BoxId,
    pub space: &'s Space,
    pub edges: &'s Edges,
    pub ratio: Option<Ratio>,
}

impl Sizer<'_> {
    /// Ancho de contenido que queda en el sitio disponible, descontando márgenes, bordes y rellenos.
    fn available_width(&self) -> Lu {
        (self.space.width - self.edges.margin.horizontal() - self.edges.insets().horizontal()).non_negative()
    }

    fn available_height(&self) -> Option<Lu> {
        let height = self.space.height.or(self.space.percent.height)?;
        Some((height - self.edges.margin.vertical() - self.edges.insets().vertical()).non_negative())
    }

    /// Anchos de la caja de contenido según lo que lleva dentro.
    fn intrinsic(&self, engine: &mut Engine<'_>, height: Option<Lu>) -> MinMax {
        let extra = self.edges_without_percentages(engine);
        let widths = engine.intrinsic(self.id, height);
        MinMax { min: (widths.min - extra).non_negative(), max: (widths.max - extra).non_negative() }
    }

    /// [`Engine::intrinsic`] incluye bordes y rellenos con los porcentajes a cero: hay que quitar exactamente eso.
    fn edges_without_percentages(&self, engine: &Engine<'_>) -> Lu {
        edges(&engine.tree[self.id], None).insets().horizontal()
    }

    /// Ancho de contenido que pide un valor de `width`, `min-width` o `max-width`. `None` si es `auto` o `none`, y también si es un porcentaje
    /// y todavía no se sabe de qué.
    pub fn width(&self, engine: &mut Engine<'_>, value: &BoxSize, height: Option<Lu>) -> Option<Lu> {
        match value {
            BoxSize::Length(v) => definite_length(v, self.space.percent.width)
                .map(|px| to_content(&engine.tree[self.id].style, px, self.edges.insets().horizontal())),
            BoxSize::Keyword(SizeKeyword::MinContent | SizeKeyword::MaxContent | SizeKeyword::FitContent)
                if self.ratio.is_some() && height.is_some() =>
            {
                self.ratio.zip(height).map(|(ratio, height)| ratio.width(height, self.edges.insets()))
            }
            BoxSize::Keyword(keyword) => match keyword {
                SizeKeyword::Auto | SizeKeyword::None | SizeKeyword::Content => None,
                SizeKeyword::MinContent => Some(self.intrinsic(engine, height).min),
                SizeKeyword::MaxContent => Some(self.intrinsic(engine, height).max),
                SizeKeyword::FitContent => Some(self.intrinsic(engine, height).fit(self.available_width())),
                // Con sitio infinito no hay nada que llenar.
                SizeKeyword::Stretch => (self.space.width < Lu::MAX).then(|| self.available_width()),
            },
            BoxSize::CalcSize(calc) => {
                let basis = calc.basis().map_or(Lu::ZERO, |basis| {
                    self.width(engine, basis, height).unwrap_or_else(|| self.auto_width(engine, height))
                });
                // La cuenta se hace con la medida que nombra `box-sizing`.
                let insets = self.edges.insets().horizontal();
                let style = &engine.tree[self.id].style;
                let extra = if *style.box_sizing() == BoxSizing::BorderBox { insets } else { Lu::ZERO };
                let base = self.space.percent.width.unwrap_or_default().to_f32();
                Some((Lu::from_f32(calc.resolve((basis + extra).to_f32(), base)) - extra).non_negative())
            }
        }
    }

    /// Ancho de contenido cuando `width` es `auto`.
    fn auto_width(&self, engine: &mut Engine<'_>, height: Option<Lu>) -> Lu {
        if let (Some(ratio), Some(height)) = (self.ratio, height) {
            return ratio.width(height, self.edges.insets());
        }
        let b = &engine.tree[self.id];
        // Fuera del flujo se estira todo menos las tablas, y quien la coloca ya dice cuándo.
        let shrinks = b.shrinks && !(b.is_out_of_flow() && !matches!(b.kind, BoxKind::Table(_)));
        if self.space.shrink || shrinks {
            self.intrinsic(engine, height).fit(self.available_width())
        } else {
            self.available_width()
        }
    }

    /// Alto de contenido que pide un valor de `height`, `min-height` o `max-height`. `None` si depende de lo que lleve dentro, y también si
    /// es un porcentaje de algo que depende de ello.
    pub fn height(&self, s: &ComputedStyle, value: &BoxSize) -> Option<Lu> {
        let border_box = *s.box_sizing() == BoxSizing::BorderBox;
        match value {
            BoxSize::Length(v) => definite_length(v, self.space.percent.height)
                .map(|px| to_content(s, px, self.edges.insets().vertical()))
                .map(|px| if border_box { px } else { (px - self.edges.legend_excess).non_negative() }),
            BoxSize::Keyword(SizeKeyword::Stretch) => self.available_height(),
            BoxSize::Keyword(_) => None,
            BoxSize::CalcSize(calc) => match calc.basis() {
                Some(basis) => {
                    let size = self.height(s, basis)?;
                    let base = self.space.percent.height.unwrap_or_default().to_f32();
                    Some(Lu::from_f32(calc.resolve(size.to_f32(), base)))
                }
                None => Some(Lu::from_f32(calc.resolve(0.0, 0.0))),
            },
        }
    }

    /// Límites del alto de contenido. Un porcentaje que no se puede resolver no limita nada.
    pub fn height_limits(&self, s: &ComputedStyle) -> (Lu, Lu) {
        let min = self.height(s, s.min_height()).unwrap_or(Lu::ZERO);
        (min, self.height(s, s.max_height()).unwrap_or(Lu::MAX).max(min))
    }

    /// Ancho definitivo de la caja de contenido.
    fn used_width(&self, engine: &mut Engine<'_>, height: Option<Lu>, height_limits: (Lu, Lu)) -> Lu {
        let style = engine.tree[self.id].style.clone();
        // Lo que ocupa el contenido, si hay proporción y se sabe la altura, es lo mismo que `auto`.
        let is_auto = self.ratio.is_some() && height.is_some() && is_intrinsic(style.width());
        let preferred = if is_auto { None } else { self.width(engine, style.width(), height) };
        let width = preferred.unwrap_or_else(|| self.auto_width(engine, height));

        let mut min = self.width(engine, style.min_width(), height).unwrap_or(Lu::ZERO);
        let mut max = self.width(engine, style.max_width(), height).unwrap_or(Lu::MAX);
        if let (Some(ratio), None) = (self.ratio, preferred) {
            // Los límites de alto se trasladan al ancho por la proporción (CSS Sizing 4 §5.1.1).
            let insets = self.edges.insets();
            let (min_height, max_height) = height_limits;
            if min_height > Lu::ZERO {
                min = min.max(ratio.width(min_height, insets).min(max));
            }
            if max_height < Lu::MAX {
                max = max.min(ratio.width(max_height, insets));
            }
            // El mínimo automático evita que el contenido se salga de un ancho que nadie ha pedido (§5.1.2).
            if height.is_some() && style.min_width().is_auto() && !engine.tree[self.id].is_scroll_container() {
                min = min.max(self.intrinsic(engine, None).min.min(max));
            }
        }
        width.min(max).max(min)
    }
}

/// Resuelve todo lo que se puede saber de una caja corriente antes de mirar lo que lleva dentro.
pub(crate) fn frame(engine: &mut Engine<'_>, id: BoxId, space: &Space) -> Frame {
    let edges = edges(&engine.tree[id], space.percent.width);
    let insets = edges.insets();
    let style = engine.tree[id].style.clone();
    let sizer = Sizer { id, space, edges: &edges, ratio: Ratio::of(&style) };
    let (min_height, max_height) = sizer.height_limits(&style);

    let forced_height = space.forced.height.map(|h| (h - insets.vertical()).non_negative());
    let own_height = || {
        let height = sizer.height(&style, style.height()).filter(|_| !space.ignores_height);
        let height = height.or(engine.tree[id].auto_size.height);
        height.map(|h| h.min(max_height).max(min_height))
    };
    let height = forced_height.or_else(own_height);

    let width = match space.forced.width {
        Some(width) => (width - insets.horizontal()).non_negative(),
        None => sizer.used_width(engine, height, (min_height, max_height)),
    };
    let mut frame = Frame {
        id,
        edges,
        width,
        height,
        percent_height: height.filter(|_| forced_height.is_none() || space.forced_height_is_definite),
        min_height,
        max_height,
    };
    if space.ignores_height {
        (frame.min_height, frame.max_height) = (Lu::ZERO, Lu::MAX);
    }
    if let (None, Some(ratio), false) = (height, sizer.ratio, space.ignores_ratio) {
        let height = ratio.height(width, insets).min(max_height).max(min_height);
        frame.percent_height = Some(height);
        let is_auto = style.height().is_auto() || is_intrinsic(style.height());
        if style.min_height().is_auto() && is_auto && !engine.tree[id].is_scroll_container() {
            // Crece si el contenido no cabe.
            frame.min_height = height;
        } else {
            frame.height = Some(height);
        }
    }
    if let (None, Some(contained)) = (frame.height, contained_height(&engine.tree[id])) {
        frame.height = Some(contained.min(frame.max_height).max(frame.min_height));
        frame.percent_height = None;
    }
    engine.apply_quirks(&mut frame, space);
    frame
}

/// Alto de la caja de borde ajustado a `min-height` y `max-height`.
pub(crate) fn clamp_height(engine: &Engine<'_>, id: BoxId, space: &Space, edges: &Edges, height: Lu) -> Lu {
    let sizer = Sizer { id, space, edges, ratio: None };
    let (min, max) = sizer.height_limits(&engine.tree[id].style);
    let insets = edges.insets().vertical();
    (height - insets).min(max).max(min) + insets
}

/// Ancho de la caja de borde ajustado a `min-width` y `max-width`.
pub(crate) fn clamp_width(engine: &mut Engine<'_>, id: BoxId, space: &Space, edges: &Edges, width: Lu) -> Lu {
    let sizer = Sizer { id, space, edges, ratio: None };
    let style = engine.tree[id].style.clone();
    let max = sizer.width(engine, style.max_width(), None).unwrap_or(Lu::MAX);
    let min = sizer.width(engine, style.min_width(), None).unwrap_or(Lu::ZERO);
    let insets = edges.insets().horizontal();
    (width - insets).min(max).max(min) + insets
}

/// El `max-height` de una caja, en su caja de contenido. Los porcentajes no cuentan.
pub(crate) fn max_height(b: &LayoutBox) -> Lu {
    let max = match b.style.max_height() {
        BoxSize::Length(v) => definite_length(v, None),
        _ => None,
    };
    max.map_or(Lu::MAX, |px| to_content(&b.style, px, edges(b, None).insets().vertical()))
}

/// Ancho de contenido de una caja que no deja que su contenido decida su ancho (`contain: size` o `inline-size`).
pub(crate) fn contained_width(b: &LayoutBox) -> Option<Lu> {
    let s = &*b.style;
    let contained = s.contain().contains(Contain::SIZE)
        || s.contain().contains(Contain::INLINE_SIZE)
        || s.container_type().inline_size;
    contained.then(|| intrinsic_length(&s.contain_intrinsic_width().length))
}

/// Alto de contenido de una caja que no deja que su contenido decida su alto (`contain: size`).
fn contained_height(b: &LayoutBox) -> Option<Lu> {
    let s = &*b.style;
    let contained = s.contain().contains(Contain::SIZE) || s.container_type().block_size;
    contained.then(|| intrinsic_length(&s.contain_intrinsic_height().length))
}

fn intrinsic_length(length: &NoneOr<faro_css::values::Px>) -> Lu {
    length.value().map_or(Lu::ZERO, |px| Lu::from_f32(px.0))
}

/// Lo que aporta la caja de **borde** al ancho de su contenedor. Ver [`Engine::contribution`].
pub(crate) fn contribution(
    engine: &mut Engine<'_>,
    id: BoxId,
    percent_height: Option<Lu>,
    stretched: Option<Lu>,
) -> MinMax {
    let style = engine.tree[id].style.clone();
    let edges = edges(&engine.tree[id], None);
    let insets = edges.insets();
    let mut space = Space::new(Lu::MAX, Size::new(None, percent_height));
    space.forced.height = stretched;
    if matches!(engine.tree[id].kind, BoxKind::Replaced(_)) {
        let width = replaced::size(engine, id, &space, &edges).width;
        // Una imagen con `max-width: 100%` se puede encoger todo lo que haga falta (CSS Sizing 3 §5.2.2).
        let shrinks = style.width().has_percentage() || style.max_width().has_percentage();
        return MinMax { min: if shrinks { insets.horizontal() } else { width }, max: width };
    }
    let sizer = Sizer { id, space: &space, edges: &edges, ratio: Ratio::of(&style) };
    let limits = sizer.height_limits(&style);
    let height = sizer.height(&style, style.height()).or(stretched.map(|h| (h - insets.vertical()).non_negative()));
    let height = height.map(|h| h.min(limits.1).max(limits.0));

    // Un tamaño que depende del contenedor no puede decidir cuánto mide el contenedor: `width` contesta `None`.
    let own = sizer.width(engine, style.width(), height).filter(|_| !is_fit_content(style.width()));
    let mut min = sizer.width(engine, style.min_width(), height).unwrap_or(Lu::ZERO);
    let mut max = sizer.width(engine, style.max_width(), height).unwrap_or(Lu::MAX);
    // Cuando se busca el mínimo, `fit-content` no deja más.
    let fits = is_fit_content(style.max_width()) && !(sizer.ratio.is_some() && height.is_some());
    let max_of_min = if fits { sizer.width(engine, &BoxSize::Keyword(SizeKeyword::MinContent), height) } else { None };

    if let (Some(ratio), None) = (sizer.ratio, own) {
        if limits.0 > Lu::ZERO {
            min = min.max(ratio.width(limits.0, insets).min(max));
        }
        if limits.1 < Lu::MAX {
            max = max.min(ratio.width(limits.1, insets));
        }
    }
    let widths = match (own, sizer.ratio, height) {
        (Some(width), ..) => MinMax::both(width),
        (None, Some(ratio), Some(height)) => MinMax::both(ratio.width(height, insets)),
        _ => {
            // Los porcentajes de altura atraviesan las cajas anónimas.
            let known = if engine.tree[id].source == Source::Anonymous { percent_height } else { height };
            let widths = engine.intrinsic(id, known);
            let extra = insets.horizontal();
            MinMax { min: (widths.min - extra).non_negative(), max: (widths.max - extra).non_negative() }
        }
    };
    if matches!(engine.tree[id].kind, BoxKind::Table(_)) {
        // Diga lo que diga su ancho, una tabla nunca mide menos que sus columnas.
        min = min.max(engine.intrinsic(id, None).min - insets.horizontal());
    }
    let clamp = |width: Lu| width.min(max).max(min) + insets.horizontal();
    MinMax { min: clamp(widths.min.min(max_of_min.unwrap_or(Lu::MAX))), max: clamp(widths.max) }
}

fn is_fit_content(size: &BoxSize) -> bool {
    *size == BoxSize::Keyword(SizeKeyword::FitContent)
}

/// Es una de las palabras que piden lo que ocupa el contenido.
pub(crate) fn is_intrinsic(size: &BoxSize) -> bool {
    matches!(size, BoxSize::Keyword(SizeKeyword::MinContent | SizeKeyword::MaxContent | SizeKeyword::FitContent))
}
