//! Las formas que se repiten —cuatro lados, parejas, componentes en cualquier orden— y las abreviadas sueltas de cajas.

use super::{Expansion, LonghandId, Parts, PropertyValue};
use crate::context::ParseContext;
use crate::syntax::Parser;
use crate::values::numeric::{Number, Range, Ranged};
use crate::values::{ContainerNames, ContainerType, ListStyleType, Parse};

/// De uno a cuatro valores, repartidos como en `margin`: arriba, derecha, abajo e izquierda.
pub(super) fn parse_sides(
    p: &mut Parser<'_>,
    cx: &ParseContext,
    out: &mut Expansion,
    ids: &[LonghandId],
) -> Option<()> {
    sides(p, cx, out, ids, false)
}

/// Lo mismo, admitiendo `margin: 5` en modo de compatibilidad.
pub(super) fn parse_quirky_sides(
    p: &mut Parser<'_>,
    cx: &ParseContext,
    out: &mut Expansion,
    ids: &[LonghandId],
) -> Option<()> {
    sides(p, cx, out, ids, true)
}

fn sides(p: &mut Parser<'_>, cx: &ParseContext, out: &mut Expansion, ids: &[LonghandId], quirky: bool) -> Option<()> {
    let mut values: Vec<PropertyValue> = Vec::with_capacity(4);
    while values.len() < 4 && !p.is_done() {
        values.push(ids[0].parse_component(p, cx, quirky)?);
    }
    let top = values.first()?.clone();
    let right = values.get(1).unwrap_or(&top).clone();
    let bottom = values.get(2).unwrap_or(&top).clone();
    let left = values.get(3).unwrap_or(&right).clone();
    for (id, value) in ids.iter().zip([top, right, bottom, left]) {
        out.push(*id, value);
    }
    Some(())
}

/// Cuatro lados con los valores que basten para deducir los demás.
pub(super) fn condense(mut sides: Vec<&str>) -> String {
    if sides[3] == sides[1] {
        sides.pop();
        if sides[2] == sides[0] {
            sides.pop();
            if sides[1] == sides[0] {
                sides.pop();
            }
        }
    }
    sides.join(" ")
}

pub(super) fn write_sides(parts: &Parts) -> Option<String> {
    parts.all().map(condense)
}

/// Uno o dos valores; si hay uno, vale para los dos.
pub(super) fn parse_pair(p: &mut Parser<'_>, cx: &ParseContext, out: &mut Expansion, ids: &[LonghandId]) -> Option<()> {
    let mut ahead = *p;
    let first = ids[0].parse_component(p, cx, false)?;
    let second = if p.is_done() {
        // Se vuelve a leer con la segunda: `place-items: auto` valdría para una y no para la otra.
        ids[1].parse_component(&mut ahead, cx, false)?
    } else {
        ids[1].parse_component(p, cx, false)?
    };
    out.push(ids[0], first);
    out.push(ids[1], second);
    Some(())
}

pub(super) fn write_pair(parts: &Parts) -> Option<String> {
    let [first, second] = parts.all()?[..] else { return None };
    Some(if first == second { first.to_owned() } else { format!("{first} {second}") })
}

/// `place-content`: con una línea base en vertical, en horizontal se alinea al principio.
pub(super) fn parse_place_content(
    p: &mut Parser<'_>,
    cx: &ParseContext,
    out: &mut Expansion,
    ids: &[LonghandId],
) -> Option<()> {
    let mut ahead = *p;
    if ahead.keyword("first") || ahead.keyword("baseline") {
        out.push(ids[0], ids[0].parse_component(p, cx, false)?);
        if p.is_done() {
            out.default_text(ids[1], "start");
        } else {
            out.push(ids[1], ids[1].parse_component(p, cx, false)?);
        }
        return Some(());
    }
    parse_pair(p, cx, out, ids)
}

/// Un valor de cada larga como mucho, en el orden que sea.
pub(super) fn parse_components(
    p: &mut Parser<'_>,
    cx: &ParseContext,
    ids: &[LonghandId],
) -> Option<Vec<Option<PropertyValue>>> {
    let mut found: Vec<Option<PropertyValue>> = vec![None; ids.len()];
    loop {
        let next = ids.iter().zip(&mut found).filter(|(_, slot)| slot.is_none()).find_map(|(id, slot)| {
            *slot = p.attempt(|p| id.parse_component(p, cx, false));
            slot.as_ref().map(|_| ())
        });
        if next.is_none() {
            return found.iter().any(Option::is_some).then_some(found);
        }
    }
}

/// Componentes en cualquier orden; los que faltan quedan en `initial`.
pub(super) fn parse_any_order(
    p: &mut Parser<'_>,
    cx: &ParseContext,
    out: &mut Expansion,
    ids: &[LonghandId],
) -> Option<()> {
    for (id, value) in ids.iter().zip(parse_components(p, cx, ids)?) {
        match value {
            Some(value) => out.push(*id, value),
            None => out.omit(*id),
        }
    }
    Some(())
}

/// Los componentes que no son `initial`, en el orden de la tabla.
pub(super) fn write_any_order(parts: &Parts) -> Option<String> {
    let present: Vec<&str> = parts.texts.iter().flatten().map(String::as_str).collect();
    (!present.is_empty()).then(|| present.join(" "))
}

/// `flex: none | auto | <crecer> <encoger>? || <base>`.
pub(super) fn parse_flex(p: &mut Parser<'_>, cx: &ParseContext, out: &mut Expansion, ids: &[LonghandId]) -> Option<()> {
    if p.keyword("none") {
        for (id, text) in ids.iter().zip(["0", "0", "auto"]) {
            out.default_text(*id, text);
        }
        return Some(());
    }
    let factor = |p: &mut Parser<'_>| p.attempt(|p| Number::parse_ranged(p, cx, Range::NON_NEGATIVE));
    let (mut factors, mut basis) = (None, None);
    while !p.is_done() {
        if factors.is_none()
            && let Some(grow) = factor(p)
        {
            factors = Some((grow, factor(p)));
        } else if basis.is_none() {
            basis = Some(ids[2].parse_component(p, cx, false)?);
        } else {
            return None;
        }
    }
    if factors.is_none() && basis.is_none() {
        return None;
    }
    let one = || Number::literal(1.0);
    let (grow, shrink) = factors.unwrap_or_else(|| (one(), None));
    out.set(ids[0], crate::values::NonNegative(grow));
    out.set(ids[1], crate::values::NonNegative(shrink.unwrap_or_else(one)));
    match basis {
        Some(basis) => out.push(ids[2], basis),
        // Sin base, el reparto parte de cero y no del contenido.
        None => out.default_text(ids[2], "0%"),
    }
    Some(())
}

pub(super) fn write_flex(parts: &Parts) -> Option<String> {
    Some(parts.all()?.join(" "))
}

/// `flex-flow: <dirección> || <salto>`.
pub(super) fn parse_flex_flow(
    p: &mut Parser<'_>,
    cx: &ParseContext,
    out: &mut Expansion,
    ids: &[LonghandId],
) -> Option<()> {
    for ((id, value), default) in ids.iter().zip(parse_components(p, cx, ids)?).zip(["row", "nowrap"]) {
        match value {
            Some(value) => out.push(*id, value),
            None => out.default_text(*id, default),
        }
    }
    Some(())
}

pub(super) fn write_flex_flow(parts: &Parts) -> Option<String> {
    let (direction, wrap) = (parts.or(0, "row"), parts.or(1, "nowrap"));
    Some(match (direction, wrap) {
        (direction, "nowrap") if !parts.computed => direction.to_owned(),
        ("row", wrap) if !parts.computed => wrap.to_owned(),
        (direction, wrap) => format!("{direction} {wrap}"),
    })
}

/// `position-try: <orden>? <alternativas>`.
pub(super) fn parse_position_try(
    p: &mut Parser<'_>,
    cx: &ParseContext,
    out: &mut Expansion,
    ids: &[LonghandId],
) -> Option<()> {
    match p.attempt(|p| ids[0].parse_component(p, cx, false)) {
        Some(order) => out.push(ids[0], order),
        None => out.default_text(ids[0], "normal"),
    }
    out.push(ids[1], ids[1].parse_component(p, cx, false)?);
    Some(())
}

pub(super) fn write_position_try(parts: &Parts) -> Option<String> {
    let [order, fallbacks] = parts.all()?[..] else { return None };
    Some(if order == "normal" { fallbacks.to_owned() } else { format!("{order} {fallbacks}") })
}

/// `columns: <ancho> || <número>`. `auto` puede ser cualquiera de los dos, y da lo mismo cuál.
pub(super) fn parse_columns(
    p: &mut Parser<'_>,
    cx: &ParseContext,
    out: &mut Expansion,
    ids: &[LonghandId],
) -> Option<()> {
    let mut found = [None, None];
    let mut given = 0;
    while !p.is_done() {
        given += 1;
        if p.keyword("auto") {
            continue;
        }
        // Primero el número: `0` también valdría como ancho.
        let slot = [1, 0].into_iter().find(|i| {
            found[*i].is_none() && {
                found[*i] = p.attempt(|p| ids[*i].parse_component(p, cx, false));
                found[*i].is_some()
            }
        });
        slot?;
    }
    if !(1..=2).contains(&given) {
        return None;
    }
    for (id, value) in ids.iter().zip(found) {
        match value {
            Some(value) => out.push(*id, value),
            None => out.default_text(*id, "auto"),
        }
    }
    Some(())
}

pub(super) fn write_columns(parts: &Parts) -> Option<String> {
    let (width, count) = (parts.or(0, "auto"), parts.or(1, "auto"));
    Some(match (width, count) {
        ("auto", count) => count.to_owned(),
        (width, "auto") => width.to_owned(),
        (width, count) => format!("{width} {count}"),
    })
}

/// `container: <nombres> [/ <tipo>]?`.
pub(super) fn parse_container(
    p: &mut Parser<'_>,
    cx: &ParseContext,
    out: &mut Expansion,
    ids: &[LonghandId],
) -> Option<()> {
    out.set(ids[0], ContainerNames::parse(p, cx)?);
    let kind = if p.delim('/') { ContainerType::parse(p, cx)? } else { ContainerType::NORMAL };
    out.set(ids[1], kind);
    Some(())
}

pub(super) fn write_container(parts: &Parts) -> Option<String> {
    let [names, kind] = parts.all()?[..] else { return None };
    Some(if kind == "normal" { names.to_owned() } else { format!("{names} / {kind}") })
}

/// `list-style`: `none` sirve para el tipo y para la imagen, y cuál de los dos es depende de cuál falte.
pub(super) fn parse_list_style(
    p: &mut Parser<'_>,
    cx: &ParseContext,
    out: &mut Expansion,
    ids: &[LonghandId],
) -> Option<()> {
    let [position_id, image_id, type_id] = ids[..] else { return None };
    let (mut position, mut image, mut kind, mut nones) = (None, None, None, 0);
    while !p.is_done() {
        if p.keyword("none") {
            nones += 1;
        } else if position.is_none()
            && let Some(value) = p.attempt(|p| position_id.parse_component(p, cx, false))
        {
            position = Some(value);
        } else if image.is_none()
            && let Some(value) = p.attempt(|p| image_id.parse_component(p, cx, false))
        {
            image = Some(value);
        } else if kind.is_none() {
            kind = Some(type_id.parse_component(p, cx, false)?);
        } else {
            return None;
        }
    }
    let free = usize::from(image.is_none()) + usize::from(kind.is_none());
    if nones > free || (nones == 0 && position.is_none() && free == 2) {
        return None;
    }
    if nones > 0 && kind.is_none() {
        kind = Some(PropertyValue::new(ListStyleType::None));
        nones -= 1;
    }
    match position {
        Some(value) => out.push(position_id, value),
        None => out.omit(position_id),
    }
    match image {
        Some(value) => out.push(image_id, value),
        None if nones > 0 => out.default_text(image_id, "none"),
        None => out.omit(image_id),
    }
    match kind {
        Some(value) => out.push(type_id, value),
        None => out.omit(type_id),
    }
    Some(())
}

pub(super) fn write_list_style(parts: &Parts) -> Option<String> {
    write_any_order(parts)
}

/// `marker`: el mismo para los tres.
pub(super) fn parse_marker(
    p: &mut Parser<'_>,
    cx: &ParseContext,
    out: &mut Expansion,
    ids: &[LonghandId],
) -> Option<()> {
    let marker = ids[0].parse_component(p, cx, false)?;
    for id in ids {
        out.push(*id, marker.clone());
    }
    Some(())
}

pub(super) fn write_marker(parts: &Parts) -> Option<String> {
    let all = parts.all()?;
    all.iter().all(|text| *text == all[0]).then(|| all[0].to_owned())
}
