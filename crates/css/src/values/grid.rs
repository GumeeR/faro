//! Rejilla: pistas, áreas y líneas (CSS Grid 2).

use std::sync::Arc;

use super::generic::NonNegative;
use super::ident::CustomIdent;
use super::macros::staged;
use super::numeric::{Flex, Integer, LengthPercentage, Range, Ranged};
use super::{Animate, Blend, CssWriter, LengthOrPercentage, Magnify, Parse, Specified, Stage, ToComputed, ToCss};
use crate::context::{ComputeContext, ParseContext};
use crate::syntax::{Parser, Token};

/// Medida de una pista que no es `minmax()` ni `fit-content()`.
#[derive(Debug, Clone, PartialEq)]
pub enum TrackBreadth<L, F> {
    /// Longitud o porcentaje.
    Length(L),
    /// Fracción del espacio libre.
    Flex(F),
    /// `min-content`.
    MinContent,
    /// `max-content`.
    MaxContent,
    /// `auto`.
    Auto,
}

/// Medida como se escribió.
type SpecifiedBreadth = TrackBreadth<LengthPercentage, Flex>;
/// Medida calculada.
type ComputedBreadth = TrackBreadth<LengthOrPercentage, f32>;

/// Tamaño de una pista.
#[derive(Debug, Clone, PartialEq)]
pub enum TrackSize<B = ComputedBreadth, L = LengthOrPercentage> {
    /// Una sola medida.
    Breadth(B),
    /// `minmax(mínimo, máximo)`.
    MinMax(B, B),
    /// `fit-content(tope)`.
    FitContent(L),
}

/// Tamaño de pista como se escribió.
pub(crate) type SpecifiedTrackSize = TrackSize<SpecifiedBreadth, LengthPercentage>;

impl TrackSize {
    /// `auto`.
    pub const AUTO: TrackSize = TrackSize::Breadth(TrackBreadth::Auto);

    /// Mínimo y máximo de la pista (CSS Grid 2 §7.2.4): una medida suelta vale para los dos, pero `fr` no puede ser un mínimo.
    pub fn min_max(&self) -> (ComputedBreadth, ComputedBreadth) {
        match self {
            TrackSize::Breadth(TrackBreadth::Flex(fr)) => (TrackBreadth::Auto, TrackBreadth::Flex(*fr)),
            TrackSize::Breadth(breadth) => (breadth.clone(), breadth.clone()),
            TrackSize::MinMax(min, max) => (min.clone(), max.clone()),
            TrackSize::FitContent(_) => (TrackBreadth::Auto, TrackBreadth::MaxContent),
        }
    }
}

impl SpecifiedBreadth {
    fn parse_with(p: &mut Parser<'_>, cx: &ParseContext, flexible: bool) -> Option<Self> {
        for (word, breadth) in [
            ("auto", TrackBreadth::Auto),
            ("min-content", TrackBreadth::MinContent),
            ("max-content", TrackBreadth::MaxContent),
        ] {
            if p.keyword(word) {
                return Some(breadth);
            }
        }
        if flexible && let Some(NonNegative(fr)) = NonNegative::<Flex>::parse(p, cx) {
            return Some(TrackBreadth::Flex(fr));
        }
        NonNegative::<LengthPercentage>::parse(p, cx).map(|v| TrackBreadth::Length(v.0))
    }

    fn is_fixed(&self) -> bool {
        matches!(self, TrackBreadth::Length(_))
    }
}

impl Parse for SpecifiedTrackSize {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        if let Some(mut args) = p.function_named("minmax") {
            let min = SpecifiedBreadth::parse_with(&mut args, cx, false)?;
            args.comma().then_some(())?;
            let max = SpecifiedBreadth::parse_with(&mut args, cx, true)?;
            args.finish()?;
            return Some(TrackSize::MinMax(min, max));
        }
        if let Some(mut args) = p.function_named("fit-content") {
            let limit = NonNegative::<LengthPercentage>::parse(&mut args, cx)?.0;
            args.finish()?;
            return Some(TrackSize::FitContent(limit));
        }
        SpecifiedBreadth::parse_with(p, cx, true).map(TrackSize::Breadth)
    }
}

impl SpecifiedTrackSize {
    /// Verdadero si su tamaño no depende del contenido: lo único que cabe junto a `repeat(auto-fill, …)`.
    fn is_fixed(&self) -> bool {
        match self {
            TrackSize::Breadth(breadth) => breadth.is_fixed(),
            TrackSize::MinMax(min, max) => {
                (min.is_fixed()) || (max.is_fixed() && !matches!(min, TrackBreadth::Flex(_)))
            }
            TrackSize::FitContent(_) => false,
        }
    }
}

impl<L: ToCss, F: ToCss> ToCss for TrackBreadth<L, F> {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            TrackBreadth::Length(length) => length.to_css(w),
            TrackBreadth::Flex(fr) => fr.to_css(w),
            TrackBreadth::MinContent => w.raw("min-content"),
            TrackBreadth::MaxContent => w.raw("max-content"),
            TrackBreadth::Auto => w.raw("auto"),
        }
    }
}

fn write_track_size<B: ToCss, L: ToCss>(w: &mut CssWriter, size: &TrackSize<B, L>) {
    match size {
        TrackSize::Breadth(breadth) => breadth.to_css(w),
        TrackSize::MinMax(min, max) => {
            w.raw("minmax(");
            min.to_css(w);
            w.raw(", ");
            max.to_css(w);
            w.char(')');
        }
        TrackSize::FitContent(limit) => {
            w.raw("fit-content(");
            limit.to_css(w);
            w.char(')');
        }
    }
}

impl ToCss for SpecifiedTrackSize {
    fn to_css(&self, w: &mut CssWriter) {
        write_track_size(w, self);
    }
}

/// Fracción calculada; solo existe para escribirla con su unidad.
struct Fr(f32);

impl ToCss for Fr {
    fn to_css(&self, w: &mut CssWriter) {
        w.number(f64::from(self.0));
        w.raw("fr");
    }
}

impl ToCss for TrackSize {
    fn to_css(&self, w: &mut CssWriter) {
        let with_unit = |breadth: &ComputedBreadth| match breadth.clone() {
            TrackBreadth::Length(length) => TrackBreadth::Length(length),
            TrackBreadth::Flex(fr) => TrackBreadth::Flex(Fr(fr)),
            TrackBreadth::MinContent => TrackBreadth::MinContent,
            TrackBreadth::MaxContent => TrackBreadth::MaxContent,
            TrackBreadth::Auto => TrackBreadth::Auto,
        };
        let size = match self {
            // `minmax(auto, 1fr)` es justo lo que significa `1fr`.
            TrackSize::MinMax(TrackBreadth::Auto, max @ TrackBreadth::Flex(_)) => TrackSize::Breadth(with_unit(max)),
            TrackSize::Breadth(breadth) => TrackSize::Breadth(with_unit(breadth)),
            TrackSize::MinMax(min, max) => TrackSize::MinMax(with_unit(min), with_unit(max)),
            TrackSize::FitContent(limit) => TrackSize::FitContent(limit.clone()),
        };
        write_track_size(w, &size);
    }
}

impl ToComputed for SpecifiedBreadth {
    type Computed = ComputedBreadth;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> ComputedBreadth {
        match self {
            TrackBreadth::Length(length) => TrackBreadth::Length(length.to_computed(cx)),
            TrackBreadth::Flex(fr) => TrackBreadth::Flex(fr.to_computed(cx)),
            TrackBreadth::MinContent => TrackBreadth::MinContent,
            TrackBreadth::MaxContent => TrackBreadth::MaxContent,
            TrackBreadth::Auto => TrackBreadth::Auto,
        }
    }
}

impl ToComputed for SpecifiedTrackSize {
    type Computed = TrackSize;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> TrackSize {
        match self {
            TrackSize::Breadth(breadth) => TrackSize::Breadth(breadth.to_computed(cx)),
            TrackSize::MinMax(min, max) => TrackSize::MinMax(min.to_computed(cx), max.to_computed(cx)),
            TrackSize::FitContent(limit) => TrackSize::FitContent(limit.to_computed(cx)),
        }
    }
}

impl Magnify for ComputedBreadth {
    fn magnify(&mut self, factor: f32) {
        if let TrackBreadth::Length(length) = self {
            length.magnify(factor);
        }
    }
}

impl Animate for ComputedBreadth {
    fn animate(&self, to: &Self, blend: Blend) -> Option<Self> {
        match (self, to) {
            (TrackBreadth::Length(a), TrackBreadth::Length(b)) => a.animate(b, blend).map(TrackBreadth::Length),
            (TrackBreadth::Flex(a), TrackBreadth::Flex(b)) => a.animate(b, blend).map(TrackBreadth::Flex),
            _ => (self == to).then(|| self.clone()),
        }
    }
}

impl Magnify for TrackSize {
    fn magnify(&mut self, factor: f32) {
        match self {
            TrackSize::Breadth(breadth) => breadth.magnify(factor),
            TrackSize::MinMax(min, max) => {
                min.magnify(factor);
                max.magnify(factor);
            }
            TrackSize::FitContent(limit) => limit.magnify(factor),
        }
    }
}

impl Animate for TrackSize {
    fn animate(&self, to: &Self, blend: Blend) -> Option<Self> {
        match (self, to) {
            (TrackSize::Breadth(a), TrackSize::Breadth(b)) => a.animate(b, blend).map(TrackSize::Breadth),
            (TrackSize::MinMax(a, b), TrackSize::MinMax(c, d)) => {
                Some(TrackSize::MinMax(a.animate(c, blend)?, b.animate(d, blend)?))
            }
            (TrackSize::FitContent(a), TrackSize::FitContent(b)) => a.animate(b, blend).map(TrackSize::FitContent),
            _ => None,
        }
    }
}

/// Nombres de una línea: `[a b]`.
pub type LineNames = Vec<CustomIdent>;

/// Cuántas veces se repite un grupo de pistas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RepeatCount<I> {
    /// Un número fijo.
    Number(I),
    /// `auto-fill`: las que quepan.
    AutoFill,
    /// `auto-fit`: las que quepan, y las que queden vacías se encogen a cero.
    AutoFit,
}

/// Elemento de una lista de pistas.
#[derive(Debug, Clone, PartialEq)]
pub enum TrackListItem<T, I> {
    /// Una pista.
    Track(T),
    /// `repeat()`: el grupo de pistas con los nombres de sus líneas, que son una más.
    Repeat {
        /// Repeticiones.
        count: RepeatCount<I>,
        /// Pistas del grupo.
        tracks: Vec<T>,
        /// Nombres delante de cada pista y al final.
        names: Vec<LineNames>,
    },
}

/// Lista de pistas con los nombres de sus líneas: siempre hay una línea más que elementos.
#[derive(Debug, Clone, PartialEq)]
pub struct TrackList<T, I> {
    /// Pistas y repeticiones.
    pub items: Vec<TrackListItem<T, I>>,
    /// Nombres delante de cada elemento y al final.
    pub names: Vec<LineNames>,
}

/// Valor de `grid-template-columns` o `grid-template-rows`.
#[derive(Debug, Clone, PartialEq)]
pub enum GridTemplate<T = TrackSize, I = i32> {
    /// Sin pistas explícitas.
    None,
    /// Lista de pistas.
    Tracks(Arc<TrackList<T, I>>),
    /// `subgrid`: usa las pistas del padre, con más nombres si se quiere.
    Subgrid(Arc<Vec<SubgridNames<I>>>),
}

/// Nombres que añade `subgrid`, quizá repetidos.
#[derive(Debug, Clone, PartialEq)]
pub enum SubgridNames<I> {
    /// Los de una línea.
    Line(LineNames),
    /// `repeat(n, [a] [b])`.
    Repeat(RepeatCount<I>, Vec<LineNames>),
}

pub(crate) type SpecifiedGridTemplate = GridTemplate<SpecifiedTrackSize, Integer>;

/// `[a b]`, o nada.
pub(crate) fn line_names(p: &mut Parser<'_>) -> Option<LineNames> {
    let Some(mut inside) = p.block(&Token::OpenSquare) else { return Some(Vec::new()) };
    let mut names = Vec::new();
    while !inside.is_done() {
        names.push(CustomIdent::parse_except(&mut inside, &["span", "auto"])?);
    }
    Some(names)
}

/// El primer argumento de `repeat()` y la coma.
fn repeat_count(p: &mut Parser<'_>, cx: &ParseContext) -> Option<RepeatCount<Integer>> {
    let count = if p.keyword("auto-fill") {
        RepeatCount::AutoFill
    } else if p.keyword("auto-fit") {
        RepeatCount::AutoFit
    } else {
        RepeatCount::Number(Integer::parse_ranged(p, cx, Range::AT_LEAST_ONE)?)
    };
    p.comma().then_some(count)
}

impl SpecifiedTrackSize {
    /// `auto`.
    pub(crate) const SPECIFIED_AUTO: SpecifiedTrackSize = TrackSize::Breadth(TrackBreadth::Auto);
}

impl TrackList<SpecifiedTrackSize, Integer> {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        let mut list = TrackList { items: Vec::new(), names: vec![line_names(p)?] };
        // Con una repetición automática, todo lo demás tiene que medir algo fijo para saber cuántas caben.
        let (mut automatic, mut all_fixed) = (0, true);
        loop {
            if let Some(mut args) = p.function_named("repeat") {
                let count = repeat_count(&mut args, cx)?;
                let (mut tracks, mut names) = (Vec::new(), vec![line_names(&mut args)?]);
                while !args.is_done() {
                    tracks.push(SpecifiedTrackSize::parse(&mut args, cx)?);
                    names.push(line_names(&mut args)?);
                }
                if tracks.is_empty() {
                    return None;
                }
                all_fixed &= tracks.iter().all(TrackSize::is_fixed);
                automatic += u32::from(!matches!(count, RepeatCount::Number(_)));
                list.items.push(TrackListItem::Repeat { count, tracks, names });
            } else if let Some(size) = p.attempt(|p| SpecifiedTrackSize::parse(p, cx)) {
                all_fixed &= size.is_fixed();
                list.items.push(TrackListItem::Track(size));
            } else {
                break;
            }
            list.names.push(line_names(p)?);
        }
        (!list.items.is_empty() && automatic <= 1 && (automatic == 0 || all_fixed)).then_some(list)
    }
}

impl<T, I> TrackList<T, I> {
    /// Verdadero si usa `repeat()`, que `grid-template` no admite junto a las áreas.
    pub(crate) fn has_repeat(&self) -> bool {
        self.items.iter().any(|i| matches!(i, TrackListItem::Repeat { .. }))
    }
}

impl Parse for SpecifiedGridTemplate {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        if p.keyword("none") {
            return Some(GridTemplate::None);
        }
        if !p.keyword("subgrid") {
            return TrackList::parse(p, cx).map(|list| GridTemplate::Tracks(Arc::new(list)));
        }
        let mut lines = Vec::new();
        let mut automatic = 0;
        loop {
            if let Some(mut args) = p.function_named("repeat") {
                let count = repeat_count(&mut args, cx).filter(|c| !matches!(c, RepeatCount::AutoFit))?;
                automatic += u32::from(matches!(count, RepeatCount::AutoFill));
                let mut names = Vec::new();
                while matches!(args.peek(), Some(Token::OpenSquare)) {
                    names.push(line_names(&mut args)?);
                }
                args.finish()?;
                if names.is_empty() {
                    return None;
                }
                lines.push(SubgridNames::Repeat(count, names));
            } else if matches!(p.peek(), Some(Token::OpenSquare)) {
                lines.push(SubgridNames::Line(line_names(p)?));
            } else {
                break;
            }
        }
        (automatic <= 1).then(|| GridTemplate::Subgrid(Arc::new(lines)))
    }
}

fn write_line_names(w: &mut CssWriter, names: &LineNames) {
    w.space();
    w.char('[');
    w.list(names, " ");
    w.char(']');
}

fn write_tracks<T: ToCss, I: ToCss>(w: &mut CssWriter, items: &[TrackListItem<T, I>], names: &[LineNames]) {
    for (i, line) in names.iter().enumerate() {
        if !line.is_empty() {
            write_line_names(w, line);
        }
        match items.get(i) {
            None => {}
            Some(TrackListItem::Track(size)) => w.part(size),
            Some(TrackListItem::Repeat { count, tracks, names }) => {
                write_count(w, count);
                for (i, line) in names.iter().enumerate() {
                    w.char(if i == 0 { ',' } else { ' ' });
                    if i == 0 {
                        w.char(' ');
                    }
                    if !line.is_empty() {
                        write_line_names(w, line);
                    }
                    if let Some(track) = tracks.get(i) {
                        w.part(track);
                    }
                }
                w.trim_end();
                w.char(')');
            }
        }
    }
}

fn write_count<I: ToCss>(w: &mut CssWriter, count: &RepeatCount<I>) {
    w.word("repeat(");
    match count {
        RepeatCount::Number(n) => n.to_css(w),
        RepeatCount::AutoFill => w.raw("auto-fill"),
        RepeatCount::AutoFit => w.raw("auto-fit"),
    }
}

impl<T: ToCss, I: ToCss> ToCss for GridTemplate<T, I> {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            GridTemplate::None => w.raw("none"),
            GridTemplate::Tracks(list) => write_tracks(w, &list.items, &list.names),
            GridTemplate::Subgrid(lines) => {
                w.raw("subgrid");
                for line in lines.iter() {
                    match line {
                        SubgridNames::Line(names) => write_line_names(w, names),
                        SubgridNames::Repeat(count, lines) => {
                            write_count(w, count);
                            w.char(',');
                            lines.iter().for_each(|names| write_line_names(w, names));
                            w.char(')');
                        }
                    }
                }
            }
        }
    }
}

impl RepeatCount<Integer> {
    fn to_computed(&self, cx: &ComputeContext<'_>) -> RepeatCount<i32> {
        match self {
            RepeatCount::Number(n) => RepeatCount::Number(n.to_computed(cx).clamp(1, MAX_REPEAT)),
            RepeatCount::AutoFill => RepeatCount::AutoFill,
            RepeatCount::AutoFit => RepeatCount::AutoFit,
        }
    }
}

/// Repeticiones que se guardan como mucho: `repeat(1000000000, 1fr)` no debe agotar la memoria al maquetar.
const MAX_REPEAT: i32 = 100_000;

impl ToComputed for SpecifiedGridTemplate {
    type Computed = GridTemplate;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> GridTemplate {
        match self {
            GridTemplate::None => GridTemplate::None,
            GridTemplate::Tracks(list) => {
                let items = list.items.iter().map(|item| match item {
                    TrackListItem::Track(size) => TrackListItem::Track(size.to_computed(cx)),
                    TrackListItem::Repeat { count, tracks, names } => TrackListItem::Repeat {
                        count: count.to_computed(cx),
                        tracks: tracks.to_computed(cx),
                        names: names.clone(),
                    },
                });
                GridTemplate::Tracks(Arc::new(TrackList { items: items.collect(), names: list.names.clone() }))
            }
            GridTemplate::Subgrid(lines) => {
                let lines = lines.iter().map(|line| match line {
                    SubgridNames::Line(names) => SubgridNames::Line(names.clone()),
                    SubgridNames::Repeat(count, lines) => SubgridNames::Repeat(count.to_computed(cx), lines.clone()),
                });
                GridTemplate::Subgrid(Arc::new(lines.collect()))
            }
        }
    }
}

impl Magnify for GridTemplate {
    fn magnify(&mut self, factor: f32) {
        let GridTemplate::Tracks(list) = self else { return };
        for item in &mut Arc::make_mut(list).items {
            match item {
                TrackListItem::Track(size) => size.magnify(factor),
                TrackListItem::Repeat { tracks, .. } => tracks.magnify(factor),
            }
        }
    }
}

impl Animate for GridTemplate {
    /// Pista a pista, si las dos listas tienen la misma forma. Los nombres de las líneas cambian de golpe a mitad de camino.
    fn animate(&self, to: &Self, blend: Blend) -> Option<Self> {
        let (GridTemplate::Tracks(a), GridTemplate::Tracks(b)) = (self, to) else {
            return (self == to).then(|| self.clone());
        };
        if a.items.len() != b.items.len() {
            return None;
        }
        let nearest = if matches!(blend, Blend::Between(t) if t < 0.5) { a } else { b };
        let items = a.items.iter().zip(&b.items).map(|pair| match pair {
            (TrackListItem::Track(a), TrackListItem::Track(b)) => a.animate(b, blend).map(TrackListItem::Track),
            (
                TrackListItem::Repeat { count, tracks, names },
                TrackListItem::Repeat { count: other, tracks: end, names: end_names },
            ) if count == other && names == end_names => {
                Some(TrackListItem::Repeat { count: *count, tracks: tracks.animate(end, blend)?, names: names.clone() })
            }
            _ => None,
        });
        let items = items.collect::<Option<Vec<_>>>()?;
        Some(GridTemplate::Tracks(Arc::new(TrackList { items, names: nearest.names.clone() })))
    }
}

/// Valor de `grid-auto-columns` y `grid-auto-rows`: una o más pistas que se van repitiendo.
#[derive(Debug, Clone, PartialEq)]
pub struct AutoTracks<T = TrackSize>(pub Arc<[T]>);

impl AutoTracks {
    /// `auto`.
    pub fn auto() -> AutoTracks {
        AutoTracks(Arc::new([TrackSize::AUTO]))
    }
}

impl Parse for AutoTracks<SpecifiedTrackSize> {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        p.sequence(|p| SpecifiedTrackSize::parse(p, cx)).map(|tracks| AutoTracks(tracks.into()))
    }
}

impl<T: ToCss> ToCss for AutoTracks<T> {
    fn to_css(&self, w: &mut CssWriter) {
        w.list(self.0.iter(), " ");
    }
}

impl ToComputed for AutoTracks<SpecifiedTrackSize> {
    type Computed = AutoTracks;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> AutoTracks {
        AutoTracks(self.0.iter().map(|t| t.to_computed(cx)).collect())
    }
}

impl Magnify for AutoTracks {
    fn magnify(&mut self, factor: f32) {
        Arc::make_mut(&mut self.0).iter_mut().for_each(|track| track.magnify(factor));
    }
}

impl Animate for AutoTracks {
    fn animate(&self, to: &Self, blend: Blend) -> Option<Self> {
        if self.0.len() != to.0.len() {
            return None;
        }
        self.0
            .iter()
            .zip(to.0.iter())
            .map(|(a, b)| a.animate(b, blend))
            .collect::<Option<Arc<[TrackSize]>>>()
            .map(AutoTracks)
    }
}

/// Área con nombre, en celdas contadas desde cero; el final no entra.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GridArea {
    /// Nombre.
    pub name: CustomIdent,
    /// Primera fila.
    pub row_start: u32,
    /// Fila siguiente a la última.
    pub row_end: u32,
    /// Primera columna.
    pub column_start: u32,
    /// Columna siguiente a la última.
    pub column_end: u32,
}

/// Valor de `grid-template-areas` cuando no es `none`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateAreas {
    /// Cada fila tal como se escribe, con un espacio entre celdas.
    rows: Vec<Arc<str>>,
    areas: Vec<GridArea>,
    columns: u32,
}

impl TemplateAreas {
    /// Las áreas con nombre.
    pub fn areas(&self) -> &[GridArea] {
        &self.areas
    }

    /// Columnas de la plantilla.
    pub fn column_count(&self) -> u32 {
        self.columns
    }

    /// Filas de la plantilla.
    pub fn row_count(&self) -> u32 {
        self.rows.len() as u32
    }

    /// Las filas como se escriben.
    pub(crate) fn rows(&self) -> &[Arc<str>] {
        &self.rows
    }

    /// Construye la plantilla a partir de las cadenas. `None` si no tienen las mismas celdas o un área no es un rectángulo.
    pub(crate) fn from_rows<'a>(rows: impl IntoIterator<Item = &'a str>) -> Option<TemplateAreas> {
        let mut out = TemplateAreas { rows: Vec::new(), areas: Vec::new(), columns: 0 };
        for (row, text) in rows.into_iter().enumerate() {
            let row = row as u32;
            let cells = cells(text)?;
            if cells.is_empty() || (row > 0 && cells.len() as u32 != out.columns) {
                return None;
            }
            out.columns = cells.len() as u32;
            let mut column = 0;
            while column < cells.len() {
                let name = cells[column];
                let end = (column..cells.len()).find(|c| cells[*c] != name).unwrap_or(cells.len());
                if name != "." {
                    let (start, end) = (column as u32, end as u32);
                    match out.areas.iter_mut().find(|a| *a.name.0 == *name) {
                        // Solo puede crecer hacia abajo, con las mismas columnas.
                        Some(a) if a.row_end == row && a.column_start == start && a.column_end == end => {
                            a.row_end = row + 1
                        }
                        Some(_) => return None,
                        None => out.areas.push(GridArea {
                            name: CustomIdent(name.into()),
                            row_start: row,
                            row_end: row + 1,
                            column_start: start,
                            column_end: end,
                        }),
                    }
                }
                column = end;
            }
            out.rows.push(cells.join(" ").into());
        }
        (!out.rows.is_empty()).then_some(out)
    }
}

/// Celdas de una fila: nombres, y `.` por cada racha de puntos.
fn cells(text: &str) -> Option<Vec<&str>> {
    let mut out = Vec::new();
    let mut rest = text.trim_start();
    let is_name = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_' || !c.is_ascii();
    while let Some(first) = rest.chars().next() {
        let length = if first == '.' {
            rest.find(|c| c != '.').unwrap_or(rest.len())
        } else {
            rest.find(|c| !is_name(c)).unwrap_or(rest.len())
        };
        if length == 0 {
            return None;
        }
        out.push(if first == '.' { "." } else { &rest[..length] });
        rest = rest[length..].trim_start();
    }
    Some(out)
}

impl Parse for Arc<TemplateAreas> {
    fn parse(p: &mut Parser<'_>, _: &ParseContext) -> Option<Self> {
        let rows = p.sequence(Parser::string)?;
        TemplateAreas::from_rows(rows).map(Arc::new)
    }
}

impl ToCss for TemplateAreas {
    fn to_css(&self, w: &mut CssWriter) {
        for (i, row) in self.rows.iter().enumerate() {
            if i > 0 {
                w.char(' ');
            }
            w.string(row);
        }
    }
}

super::macros::plain! { Arc<TemplateAreas> }

staged! {
    /// Línea en la que empieza o acaba un elemento de la rejilla.
    pub enum GridLine<S> {
        /// `auto`.
        Auto,
        /// Nombre suelto: el borde de un área o una línea con ese nombre.
        Name(name: CustomIdent),
        /// La línea número `n`, contando solo las que se llaman así si hay nombre. Los negativos cuentan desde el final.
        Line(index: S::Integer, name: Option<CustomIdent>),
        /// `span n`: ocupa esas pistas, o hasta la enésima línea con ese nombre.
        Span(count: S::Integer, name: Option<CustomIdent>),
    }
}

impl Parse for GridLine<Specified> {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        if p.keyword("auto") {
            return Some(GridLine::Auto);
        }
        let mut span = p.keyword("span");
        let (mut index, mut name) = (None, None);
        loop {
            if index.is_none()
                && let Some(found) = Integer::parse(p, cx)
            {
                index = Some(found);
            } else if name.is_none()
                && let Some(found) = CustomIdent::parse_except(p, &["span", "auto"])
            {
                name = Some(found);
            } else {
                break;
            }
        }
        if !span && (index.is_some() || name.is_some()) {
            span = p.keyword("span");
        }
        match (span, index, name) {
            (true, None, None) => None,
            (true, None, name) => Some(GridLine::Span(Integer::literal(1), name)),
            (true, Some(count), name) => {
                let count = count.at_least_one()?;
                // Una expresión que vale uno sobra igual que el uno si hay nombre.
                let implied = name.is_some() && count.to_absolute() == Some(1);
                Some(GridLine::Span(if implied { Integer::literal(1) } else { count }, name))
            }
            (false, Some(index), _) if index.to_absolute() == Some(0) => None,
            (false, Some(index), name) => Some(GridLine::Line(index, name)),
            (false, None, Some(name)) => Some(GridLine::Name(name)),
            (false, None, None) => None,
        }
    }
}

impl<S: Stage> ToCss for GridLine<S> {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            GridLine::Auto => w.raw("auto"),
            GridLine::Name(name) => name.to_css(w),
            GridLine::Line(index, name) => {
                index.to_css(w);
                name.iter().for_each(|n| w.part(n));
            }
            GridLine::Span(count, name) => {
                w.raw("span");
                // `span 1 a` se escribe `span a`: el uno se sobreentiende.
                if name.is_none() || count.to_css_string() != "1" {
                    w.part(count);
                }
                name.iter().for_each(|n| w.part(n));
            }
        }
    }
}

/// Valor de `grid-auto-flow`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GridAutoFlow {
    /// Rellena por columnas en vez de por filas.
    pub column: bool,
    /// Vuelve atrás a rellenar los huecos.
    pub dense: bool,
}

impl GridAutoFlow {
    /// `row`.
    pub const ROW: GridAutoFlow = GridAutoFlow { column: false, dense: false };
}

impl Parse for GridAutoFlow {
    fn parse(p: &mut Parser<'_>, _: &ParseContext) -> Option<Self> {
        let axis =
            |p: &mut Parser<'_>| if p.keyword("row") { Some(false) } else { p.keyword("column").then_some(true) };
        let mut column = axis(p);
        let dense = p.keyword("dense");
        if column.is_none() {
            column = axis(p);
        }
        (column.is_some() || dense).then(|| GridAutoFlow { column: column.unwrap_or(false), dense })
    }
}

impl ToCss for GridAutoFlow {
    fn to_css(&self, w: &mut CssWriter) {
        w.raw(match (self.column, self.dense) {
            (false, false) => "row",
            (false, true) => "dense",
            (true, false) => "column",
            (true, true) => "column dense",
        });
    }
}

super::macros::plain! { GridAutoFlow }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn areas_rectangulares() {
        let areas = TemplateAreas::from_rows(["cab cab", "nav  main", "nav .."]).unwrap();
        assert_eq!((areas.row_count(), areas.column_count()), (3, 2));
        let nav = areas.areas().iter().find(|a| &*a.name.0 == "nav").unwrap();
        assert_eq!((nav.row_start, nav.row_end, nav.column_start, nav.column_end), (1, 3, 0, 1));
        assert_eq!(areas.to_css_string(), "\"cab cab\" \"nav main\" \"nav .\"");
        for bad in [&["a b", "a"][..], &["a b a"], &["a", ". ", "a"], &["a a", "a b"], &[""], &["a$"]] {
            assert_eq!(TemplateAreas::from_rows(bad.iter().copied()), None, "{bad:?}");
        }
    }
}
