//! `background` y `mask`: listas de capas con componentes en cualquier orden.

use super::{Expansion, LonghandId, Parts};
use crate::context::ParseContext;
use crate::syntax::Parser;
use crate::values::{
    Attachment, BackgroundClip, BackgroundOrigin, BackgroundSize, Image, Layers, Legacy, MaskClip, MaskMode,
    MaskOrigin, NoneOr, Parse, PositionX, PositionY, RepeatStyle, Specified, SpecifiedBackgroundClip,
    SpecifiedBackgroundOrigin, SpecifiedColor, SpecifiedMaskClip, SpecifiedMaskComposite, SpecifiedMaskOrigin,
    SpecifiedPosition,
};

/// Lo que tienen en común una capa de fondo y una de máscara.
#[derive(Default)]
struct Layer {
    image: Option<NoneOr<Image<Specified>>>,
    position: Option<SpecifiedPosition>,
    size: Option<BackgroundSize<Specified>>,
    repeat: Option<RepeatStyle>,
}

impl Layer {
    /// Lee un componente si es de los comunes. El `None` de fuera es un error y no una ausencia.
    fn parse_component(&mut self, p: &mut Parser<'_>, cx: &ParseContext) -> Option<bool> {
        if self.position.is_none()
            && let Some(position) = p.attempt(|p| SpecifiedPosition::parse_background(p, cx))
        {
            self.position = Some(position);
            if p.delim('/') {
                self.size = Some(BackgroundSize::parse(p, cx)?);
            }
            return Some(true);
        }
        if self.repeat.is_none()
            && let Some(repeat) = p.attempt(|p| RepeatStyle::parse(p, cx))
        {
            self.repeat = Some(repeat);
            return Some(true);
        }
        if self.image.is_none()
            && let Some(image) = p.attempt(|p| NoneOr::parse(p, cx))
        {
            self.image = Some(image);
            return Some(true);
        }
        Some(false)
    }
}

/// Las capas repartidas por columnas, una por larga.
#[derive(Default)]
struct Columns {
    images: Vec<NoneOr<Image<Specified>>>,
    x: Vec<PositionX>,
    y: Vec<PositionY>,
    sizes: Vec<BackgroundSize<Specified>>,
    repeats: Vec<RepeatStyle>,
}

impl Columns {
    fn push(&mut self, layer: Layer) {
        let position = layer.position.unwrap_or(SpecifiedPosition::ORIGIN);
        self.images.push(layer.image.unwrap_or(NoneOr::None));
        self.x.push(position.x);
        self.y.push(position.y);
        self.sizes.push(layer.size.unwrap_or(BackgroundSize::AUTO));
        self.repeats.push(layer.repeat.unwrap_or(RepeatStyle::REPEAT));
    }

    /// Las cinco primeras largas de las dos abreviadas son estas, en este orden. La imagen se guarda aparte.
    fn store(self, out: &mut Expansion, ids: &[LonghandId]) {
        out.set(ids[1], Layers::from(self.x));
        out.set(ids[2], Layers::from(self.y));
        out.set(ids[3], Layers::from(self.sizes));
        out.set(ids[4], Layers::from(self.repeats));
    }
}

pub(super) fn parse_background(
    p: &mut Parser<'_>,
    cx: &ParseContext,
    out: &mut Expansion,
    ids: &[LonghandId],
) -> Option<()> {
    let mut columns = Columns::default();
    let (mut attachments, mut origins, mut clips) = (Vec::new(), Vec::new(), Vec::new());
    let mut color = None;
    loop {
        let mut layer = Layer::default();
        let (mut attachment, mut origin, mut clip) = (None, None, None);
        let mut empty = true;
        while !p.is_done() && !matches!(p.peek(), Some(crate::syntax::Token::Comma)) {
            empty = false;
            // El color solo cabe en la última capa: si ya hay uno, no puede haber más capas.
            if layer.parse_component(p, cx)? {
                continue;
            }
            if attachment.is_none()
                && let Some(value) = p.attempt(|p| Attachment::parse(p, cx))
            {
                attachment = Some(value);
            } else if origin.is_none()
                && let Some(value) = p.attempt(|p| BackgroundOrigin::parse(p, cx))
            {
                origin = Some(value);
            } else if clip.is_none()
                && let Some(value) = p.attempt(|p| SpecifiedBackgroundClip::parse(p, cx))
            {
                clip = Some(value);
            } else if color.is_none()
                && let Some(value) = p.attempt(|p| SpecifiedColor::parse(p, cx))
            {
                color = Some(value);
            } else {
                return None;
            }
        }
        if empty {
            return None;
        }
        columns.push(layer);
        attachments.push(attachment.unwrap_or(Attachment::Scroll));
        // Una sola caja vale para las dos cosas.
        clips.push(clip.unwrap_or_else(|| {
            SpecifiedBackgroundClip(origin.map_or(BackgroundClip::BorderBox, BackgroundClip::from))
        }));
        origins.push(SpecifiedBackgroundOrigin(Legacy::Current(origin.unwrap_or(BackgroundOrigin::PaddingBox))));
        if !p.comma() {
            break;
        }
        if color.is_some() {
            return None;
        }
    }
    out.set(ids[0], Layers::from(std::mem::take(&mut columns.images)));
    columns.store(out, ids);
    out.set(ids[5], Layers::from(attachments));
    out.set(ids[6], Layers::from(origins));
    out.set(ids[7], Layers::from(clips));
    match color {
        Some(color) => out.set(ids[8], color),
        None => out.default_text(ids[8], "transparent"),
    }
    Some(())
}

pub(super) fn parse_mask(p: &mut Parser<'_>, cx: &ParseContext, out: &mut Expansion, ids: &[LonghandId]) -> Option<()> {
    // En `-webkit-mask` no valen las palabras viejas de `-webkit-mask-composite`, que se confundirían con cajas.
    let modern = ParseContext { prefixed: false, ..cx.clone() };
    let mut columns = Columns::default();
    let mut has_image = false;
    let (mut origins, mut clips, mut composites, mut modes) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    loop {
        let mut layer = Layer::default();
        let (mut origin, mut clip, mut composite, mut mode) = (None, None, None, None);
        let mut empty = true;
        while !p.is_done() && !matches!(p.peek(), Some(crate::syntax::Token::Comma)) {
            empty = false;
            if layer.parse_component(p, cx)? {
                continue;
            }
            if origin.is_none()
                && let Some(value) = p.attempt(|p| SpecifiedMaskOrigin::parse(p, cx))
            {
                origin = Some(value.0);
            } else if clip.is_none()
                && let Some(value) = p.attempt(|p| SpecifiedMaskClip::parse(p, cx))
            {
                clip = Some(value);
            } else if composite.is_none()
                && let Some(value) = p.attempt(|p| SpecifiedMaskComposite::parse(p, &modern))
            {
                composite = Some(value);
            } else if mode.is_none()
                && let Some(value) = p.attempt(|p| MaskMode::parse(p, cx))
            {
                mode = Some(value);
            } else {
                return None;
            }
        }
        if empty {
            return None;
        }
        has_image |= layer.image.is_some();
        columns.push(layer);
        let origin = origin.unwrap_or(Legacy::Current(MaskOrigin::BorderBox));
        clips.push(clip.unwrap_or_else(|| SpecifiedMaskClip(origin.map(MaskClip::from))));
        origins.push(SpecifiedMaskOrigin(origin));
        composites.push(composite.unwrap_or(SpecifiedMaskComposite::ADD));
        modes.push(mode.unwrap_or(MaskMode::MatchSource));
        if !p.comma() {
            break;
        }
    }
    let images = std::mem::take(&mut columns.images);
    // Una sola capa sin imagen deja la suya en `initial`; si hay varias, cada una cuenta: las demás largas tienen tantos valores
    // como ella.
    if has_image || images.len() > 1 {
        out.set(ids[0], Layers::from(images));
    } else {
        out.omit(ids[0]);
    }
    columns.store(out, ids);
    out.set(ids[5], Layers::from(origins));
    out.set(ids[6], Layers::from(clips));
    out.set(ids[7], Layers::from(composites));
    out.set(ids[8], Layers::from(modes));
    Some(())
}

/// `background-position` y `mask-position`: una posición por capa, partida en sus dos ejes. Con tres valores (`left 10px top`) solo la
/// admiten las propiedades antiguas y la abreviada `mask`.
pub(super) fn parse_position(
    p: &mut Parser<'_>,
    cx: &ParseContext,
    out: &mut Expansion,
    ids: &[LonghandId],
) -> Option<()> {
    let lenient = ParseContext { lenient: cx.quirks, ..cx.clone() };
    let positions = if ids[0] == LonghandId::MaskPositionX && !cx.prefixed {
        p.comma_list(|p| SpecifiedPosition::parse(p, &lenient))?
    } else {
        p.comma_list(|p| SpecifiedPosition::parse_background(p, &lenient))?
    };
    let (x, y): (Vec<PositionX>, Vec<PositionY>) =
        positions.into_iter().map(|position| (position.x, position.y)).unzip();
    out.set(ids[0], Layers::from(x));
    out.set(ids[1], Layers::from(y));
    Some(())
}

pub(super) fn write_position(parts: &Parts) -> Option<String> {
    let columns = split_columns(parts, &["0%", "0%"], None);
    Some(columns.iter().map(|layer| join_axes(layer[0], layer[1])).collect::<Vec<_>>().join(", "))
}

/// Una posición a partir de sus dos ejes. Si uno se mide desde un borde (`bottom 10px`), el otro no puede ser un número a secas.
fn join_axes(x: &str, y: &str) -> String {
    let is_offset = |text: &str| ["left ", "right ", "top ", "bottom "].iter().any(|edge| text.starts_with(edge));
    let is_bare = |text: &str| {
        !text.is_empty() && !["left", "right", "top", "bottom", "center"].iter().any(|word| text.starts_with(word))
    };
    match (x, y) {
        _ if is_bare(x) && is_offset(y) => format!("left {x} {y}"),
        _ if is_offset(x) && is_bare(y) => format!("{x} top {y}"),
        _ => join_words(&[x, y]),
    }
}

/// Parte una lista de valores ya escrita por las comas que no están dentro de una función ni de una cadena.
pub(crate) fn split_layers(text: &str) -> Vec<&str> {
    // Detrás de cada coma va un espacio. Los de los extremos no se tocan: `foo\ ` es un nombre que acaba en espacio.
    let layer = |from: usize, to: usize| text[from..to].strip_prefix(' ').unwrap_or(&text[from..to]);
    let (mut out, mut start, mut depth, mut quoted, mut escaped) = (Vec::new(), 0, 0_usize, false, false);
    for (i, c) in text.char_indices() {
        if std::mem::take(&mut escaped) {
            continue;
        }
        match c {
            '\\' => escaped = true,
            '"' => quoted = !quoted,
            '(' if !quoted => depth += 1,
            ')' if !quoted => depth = depth.saturating_sub(1),
            ',' if !quoted && depth == 0 => {
                out.push(layer(start, i));
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(layer(start, text.len()));
    out
}

/// Los textos de las largas en capas, vueltos del revés: por cada capa, el valor de cada larga. Lo que esté en `initial` toma su
/// valor por defecto en todas las capas.
///
/// Si unas largas tienen más capas que otras, las que faltan quedan vacías. La norma dice que entonces no hay abreviada que valga,
/// pero tanto Chromium como WebKit la escriben con lo que haya. En un estilo calculado no falta ninguna: las listas cortas se repiten. Hay
/// tantas capas como diga la larga `leader` o, si no manda ninguna, la que más tenga.
pub(super) fn split_columns<'a>(parts: &'a Parts, defaults: &[&'a str], leader: Option<usize>) -> Vec<Vec<&'a str>> {
    let columns: Vec<Option<Vec<&str>>> = (0..defaults.len()).map(|i| parts.text(i).map(split_layers)).collect();
    let leading = leader.filter(|_| parts.computed).and_then(|i| columns[i].as_ref()).map(Vec::len);
    let count = leading.or_else(|| columns.iter().flatten().map(Vec::len).max()).unwrap_or(1);
    let cell = |i: usize, layer: usize| {
        let Some(column) = &columns[i] else { return defaults[i] };
        let layer = if parts.computed { layer % column.len() } else { layer };
        column.get(layer).copied().unwrap_or_default()
    };
    (0..count).map(|layer| (0..defaults.len()).map(|i| cell(i, layer)).collect()).collect()
}

/// Junta con espacios los valores de una capa que no faltan.
pub(super) fn join_words(layer: &[&str]) -> String {
    layer.iter().filter(|text| !text.is_empty()).copied().collect::<Vec<_>>().join(" ")
}

/// Los componentes de una capa que no son los de siempre, separados por espacios.
struct LayerWriter<'a> {
    parts: Vec<String>,
    keep_defaults: bool,
    layer: &'a [&'a str],
    defaults: &'a [&'a str],
}

impl LayerWriter<'_> {
    fn is_default(&self, i: usize) -> bool {
        self.layer[i] == self.defaults[i] || self.layer[i].is_empty()
    }

    fn one(&mut self, i: usize) {
        if self.keep_defaults || !self.is_default(i) {
            self.parts.push(self.layer[i].to_owned());
        }
    }

    /// `posición / tamaño`: el tamaño no puede ir sin la posición.
    fn position_and_size(&mut self, [x, y, size]: [usize; 3]) {
        let has_size = self.keep_defaults || !self.is_default(size);
        if self.layer[x].is_empty() || self.layer[y].is_empty() {
            self.parts.extend(has_size.then(|| "0% 0%".to_owned()));
        } else if has_size || !self.is_default(x) || !self.is_default(y) {
            self.parts.push(join_axes(self.layer[x], self.layer[y]));
        }
        if has_size {
            self.parts.push(format!("/ {}", self.layer[size]));
        }
    }

    /// Dos cajas que, si son iguales, se escriben una vez.
    fn boxes(&mut self, origin: usize, clip: usize) {
        if self.layer[clip].is_empty() || (!self.keep_defaults && self.is_default(origin) && self.is_default(clip)) {
            return;
        }
        // `no-clip` no puede ser un origen, así que no hace falta decir cuál es.
        if !self.keep_defaults && self.is_default(origin) && self.layer[clip] == "no-clip" {
            self.parts.push(self.layer[clip].to_owned());
            return;
        }
        let origin = Some(self.layer[origin]).filter(|text| !text.is_empty()).unwrap_or(self.defaults[origin]);
        self.parts.push(origin.to_owned());
        if self.keep_defaults || self.layer[clip] != origin {
            self.parts.push(self.layer[clip].to_owned());
        }
    }
}

const BACKGROUND_DEFAULTS: [&str; 8] = ["none", "0%", "0%", "auto", "repeat", "scroll", "padding-box", "border-box"];

pub(super) fn write_background(parts: &Parts) -> Option<String> {
    let color = parts.or(8, "transparent");
    let mut layers = split_columns(parts, &BACKGROUND_DEFAULTS, None);
    if parts.computed {
        // Una capa de más no tiene imagen: se repite cómo se colocan las que hay, y no ellas.
        let images = parts.text(0).map_or(1, |text| split_layers(text).len());
        layers.iter_mut().skip(images).for_each(|layer| layer[0] = BACKGROUND_DEFAULTS[0]);
    }
    let last = layers.len() - 1;
    let write = |(i, layer): (usize, &Vec<&str>)| {
        let mut w =
            LayerWriter { parts: Vec::new(), keep_defaults: parts.computed, layer, defaults: &BACKGROUND_DEFAULTS };
        if parts.computed && i == last {
            w.parts.push(color.to_owned());
        }
        w.one(0);
        if parts.computed {
            w.one(4);
            w.one(5);
            w.position_and_size([1, 2, 3]);
        } else {
            w.position_and_size([1, 2, 3]);
            w.one(4);
            w.one(5);
        }
        w.boxes(6, 7);
        if !parts.computed && i == last && color != "transparent" {
            w.parts.push(color.to_owned());
        }
        if w.parts.is_empty() { "none".to_owned() } else { w.parts.join(" ") }
    };
    Some(layers.iter().enumerate().map(write).collect::<Vec<_>>().join(", "))
}

const MASK_DEFAULTS: [&str; 9] =
    ["none", "0%", "0%", "auto", "repeat", "border-box", "border-box", "add", "match-source"];

pub(super) fn write_mask(parts: &Parts) -> Option<String> {
    let layers = split_columns(parts, &MASK_DEFAULTS, None);
    let write = |layer: &Vec<&str>| {
        let mut w = LayerWriter { parts: Vec::new(), keep_defaults: false, layer, defaults: &MASK_DEFAULTS };
        w.one(0);
        w.position_and_size([1, 2, 3]);
        w.one(4);
        w.boxes(5, 6);
        w.one(7);
        w.one(8);
        if w.parts.is_empty() { "none".to_owned() } else { w.parts.join(" ") }
    };
    Some(layers.iter().map(write).collect::<Vec<_>>().join(", "))
}
