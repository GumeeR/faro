//! `grid` y su familia.

use std::sync::Arc;

use super::{Expansion, LonghandId, Parts};
use crate::context::ParseContext;
use crate::syntax::{Parser, Token, with_parser};
use crate::values::{
    AutoTracks, GridAutoFlow, GridLine, GridTemplate, LineNames, NoneOr, Parse, Specified, SpecifiedGridTemplate,
    SpecifiedTrackSize, TemplateAreas, ToCss, TrackList, TrackListItem, line_names,
};

/// Lo que lee `grid-template`.
struct Template {
    rows: SpecifiedGridTemplate,
    columns: SpecifiedGridTemplate,
    areas: NoneOr<Arc<TemplateAreas>>,
}

/// `none | <filas> / <columnas> | [<nombres>? <cadena> <tamaño>? <nombres>?]+ [/ <columnas>]?`.
fn template(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Template> {
    let mut ahead = *p;
    if ahead.keyword("none") && ahead.is_done() {
        *p = ahead;
        return Some(Template { rows: GridTemplate::None, columns: GridTemplate::None, areas: NoneOr::None });
    }
    if let Some(template) = p.attempt(|p| {
        let rows = SpecifiedGridTemplate::parse(p, cx)?;
        p.delim('/').then_some(())?;
        Some(Template { rows, columns: SpecifiedGridTemplate::parse(p, cx)?, areas: NoneOr::None })
    }) {
        return Some(template);
    }
    let (mut strings, mut items, mut names) = (Vec::new(), Vec::new(), vec![LineNames::new()]);
    while let Some((before, row)) = p.attempt(|p| Some((line_names(p)?, p.string()?))) {
        // Los nombres de detrás de una fila y los de delante de la siguiente son de la misma línea.
        names.last_mut()?.extend(before);
        strings.push(row);
        items.push(TrackListItem::Track(
            p.attempt(|p| SpecifiedTrackSize::parse(p, cx)).unwrap_or(SpecifiedTrackSize::SPECIFIED_AUTO),
        ));
        names.push(line_names(p)?);
    }
    let areas = TemplateAreas::from_rows(strings)?;
    let columns = if p.delim('/') {
        // Con áreas dibujadas, las columnas se dan una a una.
        SpecifiedGridTemplate::parse(p, cx).filter(|c| matches!(c, GridTemplate::Tracks(list) if !list.has_repeat()))?
    } else {
        GridTemplate::None
    };
    let rows = GridTemplate::Tracks(Arc::new(TrackList { items, names }));
    Some(Template { rows, columns, areas: NoneOr::Value(Arc::new(areas)) })
}

pub(super) fn parse_template(
    p: &mut Parser<'_>,
    cx: &ParseContext,
    out: &mut Expansion,
    ids: &[LonghandId],
) -> Option<()> {
    let Template { rows, columns, areas } = template(p, cx)?;
    out.set(ids[0], rows);
    out.set(ids[1], columns);
    out.set(ids[2], areas);
    Some(())
}

/// Una lista de pistas suelta, sin funciones: cada pista con los nombres que lleva delante, y los del final.
fn explicit_rows<T: ToCss, I>(template: &GridTemplate<T, I>) -> Option<(Vec<(String, String)>, String)> {
    let GridTemplate::Tracks(list) = template else { return None };
    let names = |names: &LineNames| {
        if names.is_empty() {
            String::new()
        } else {
            format!("[{}]", names.iter().map(ToCss::to_css_string).collect::<Vec<_>>().join(" "))
        }
    };
    let mut rows = Vec::new();
    for (item, before) in list.items.iter().zip(&list.names) {
        let TrackListItem::Track(size) = item else { return None };
        rows.push((names(before), size.to_css_string()));
    }
    Some((rows, names(list.names.last()?)))
}

fn has_repeat<T, I>(template: &GridTemplate<T, I>) -> bool {
    match template {
        GridTemplate::None => false,
        GridTemplate::Tracks(list) => list.has_repeat(),
        GridTemplate::Subgrid(_) => true,
    }
}

pub(super) fn write_template(parts: &Parts) -> Option<String> {
    let (rows, columns, areas) = (parts.or(0, "none"), parts.or(1, "none"), parts.or(2, "none"));
    if areas == "none" {
        return Some(if rows == "none" && columns == "none" {
            "none".to_owned()
        } else {
            format!("{rows} / {columns}")
        });
    }
    // Hay que intercalar cada fila de áreas con su tamaño, y para eso hacen falta los valores y no su texto.
    let ((tracks, last_names), repeated) = if parts.computed {
        let template = |i: usize| parts.values[i].as_ref()?.get::<GridTemplate>();
        (explicit_rows(template(0)?)?, has_repeat(template(1)?))
    } else {
        let template = |i: usize| parts.values[i].as_ref()?.get::<SpecifiedGridTemplate>();
        (explicit_rows(template(0)?)?, has_repeat(template(1)?))
    };
    let NoneOr::Value(areas) = parts.values[2].as_ref()?.get::<NoneOr<Arc<TemplateAreas>>>()? else { return None };
    if tracks.len() != areas.rows().len() || repeated {
        return None;
    }
    let mut out: Vec<String> = Vec::new();
    for ((names, size), row) in tracks.into_iter().zip(areas.rows()) {
        if !names.is_empty() {
            out.push(names);
        }
        out.push(format!("\"{row}\""));
        if size != "auto" {
            out.push(size);
        }
    }
    if !last_names.is_empty() {
        out.push(last_names);
    }
    if columns != "none" {
        out.push(format!("/ {columns}"));
    }
    Some(out.join(" "))
}

/// `auto-flow` y `dense`, en cualquier orden. Devuelve si va `dense`.
fn auto_flow(p: &mut Parser<'_>) -> Option<bool> {
    let dense = p.keyword("dense");
    p.keyword("auto-flow").then_some(())?;
    Some(dense || p.keyword("dense"))
}

/// Las pistas implícitas que van detrás de `auto-flow`; `auto` si no se dan.
fn auto_tracks(p: &mut Parser<'_>, cx: &ParseContext) -> Option<AutoTracks<SpecifiedTrackSize>> {
    if p.is_done() || matches!(p.peek(), Some(Token::Delim('/'))) {
        Some(AutoTracks(Arc::new([SpecifiedTrackSize::SPECIFIED_AUTO])))
    } else {
        AutoTracks::parse(p, cx)
    }
}

/// `grid`: una plantilla, o las pistas de un eje y cómo se generan las del otro.
pub(super) fn parse_grid(p: &mut Parser<'_>, cx: &ParseContext, out: &mut Expansion, ids: &[LonghandId]) -> Option<()> {
    let auto = || AutoTracks(Arc::new([SpecifiedTrackSize::SPECIFIED_AUTO]));
    let (mut flow, mut auto_rows, mut auto_columns) = (GridAutoFlow::ROW, auto(), auto());
    let explicit = p.attempt(|p| template(p, cx).filter(|_| p.is_done()));
    let is_explicit = explicit.is_some();
    let template = if let Some(template) = explicit {
        template
    } else if let Some(dense) = p.attempt(auto_flow) {
        flow = GridAutoFlow { column: false, dense };
        auto_rows = auto_tracks(p, cx)?;
        p.delim('/').then_some(())?;
        Template { rows: GridTemplate::None, columns: SpecifiedGridTemplate::parse(p, cx)?, areas: NoneOr::None }
    } else {
        let rows = SpecifiedGridTemplate::parse(p, cx)?;
        p.delim('/').then_some(())?;
        flow = GridAutoFlow { column: true, dense: auto_flow(p)? };
        auto_columns = auto_tracks(p, cx)?;
        Template { rows, columns: GridTemplate::None, areas: NoneOr::None }
    };
    // En un bloque las filas van delante, menos cuando uno de los ejes es automático.
    if is_explicit {
        out.set(ids[0], template.rows);
        out.set(ids[1], template.columns);
    } else {
        out.set(ids[1], template.columns);
        out.set(ids[0], template.rows);
    }
    out.set(ids[2], template.areas);
    out.set(ids[3], flow);
    out.set(ids[4], auto_columns);
    out.set(ids[5], auto_rows);
    Some(())
}

pub(super) fn write_grid(parts: &Parts) -> Option<String> {
    let (rows, columns, areas) = (parts.or(0, "none"), parts.or(1, "none"), parts.or(2, "none"));
    let (flow, auto_columns, auto_rows) = (parts.or(3, "row"), parts.or(4, "auto"), parts.or(5, "auto"));
    if parts.computed {
        return Some([rows, columns, areas, flow, auto_rows, auto_columns].join(" / "));
    }
    if flow == "row" && auto_columns == "auto" && auto_rows == "auto" {
        return write_template(parts);
    }
    if areas != "none" {
        return None;
    }
    let dense = if flow.contains("dense") { "auto-flow dense" } else { "auto-flow" };
    let tracks = |tracks: &str| if tracks == "auto" { dense.to_owned() } else { format!("{dense} {tracks}") };
    if flow.starts_with("column") {
        (columns == "none" && auto_rows == "auto").then(|| format!("{rows} / {}", tracks(auto_columns)))
    } else {
        (rows == "none" && auto_columns == "auto").then(|| format!("{} / {columns}", tracks(auto_rows)))
    }
}

/// Lo que vale una línea que no se da: el mismo nombre que su opuesta, si es un nombre a secas, y si no `auto`.
fn opposite(line: &GridLine<Specified>) -> GridLine<Specified> {
    if matches!(line, GridLine::Name(_)) { line.clone() } else { GridLine::Auto }
}

/// `grid-row` y `grid-column`.
pub(super) fn parse_line(p: &mut Parser<'_>, cx: &ParseContext, out: &mut Expansion, ids: &[LonghandId]) -> Option<()> {
    let start = GridLine::parse(p, cx)?;
    let end = if p.delim('/') { GridLine::parse(p, cx)? } else { opposite(&start) };
    out.set(ids[0], start);
    out.set(ids[1], end);
    Some(())
}

/// Verdadero si el texto de una línea es un nombre a secas.
fn is_name(line: &str) -> bool {
    line != "auto" && with_parser(line, |p| p.ident().is_some() && p.is_done())
}

/// Verdadero si la segunda línea se deduce de la primera.
fn implied(start: &str, end: &str) -> bool {
    if is_name(start) { start == end } else { end == "auto" }
}

pub(super) fn write_line(parts: &Parts) -> Option<String> {
    let (start, end) = (parts.or(0, "auto"), parts.or(1, "auto"));
    Some(if implied(start, end) { start.to_owned() } else { format!("{start} / {end}") })
}

/// `grid-area: <fila> [/ <columna> [/ <fila final> [/ <columna final>]?]?]?`.
pub(super) fn parse_area(p: &mut Parser<'_>, cx: &ParseContext, out: &mut Expansion, ids: &[LonghandId]) -> Option<()> {
    let row_start = GridLine::parse(p, cx)?;
    let mut lines = Vec::new();
    while lines.len() < 3 && p.delim('/') {
        lines.push(GridLine::parse(p, cx)?);
    }
    let mut lines = lines.into_iter();
    let column_start = lines.next().unwrap_or_else(|| opposite(&row_start));
    let row_end = lines.next().unwrap_or_else(|| opposite(&row_start));
    let column_end = lines.next().unwrap_or_else(|| opposite(&column_start));
    for (id, line) in ids.iter().zip([row_start, column_start, row_end, column_end]) {
        out.set(*id, line);
    }
    Some(())
}

pub(super) fn write_area(parts: &Parts) -> Option<String> {
    let mut lines: Vec<&str> = (0..4).map(|i| parts.or(i, "auto")).collect();
    // Cada línea se deduce de la que tiene enfrente; la columna inicial, de la fila inicial.
    for (i, from) in [(3, 1), (2, 0), (1, 0)] {
        if lines.len() == i + 1 && implied(lines[from], lines[i]) {
            lines.pop();
        }
    }
    Some(lines.join(" / "))
}
