//! Los campos que no son solo texto: fechas por partes, números con pasos, deslizadores y lo que abren para elegir.

use super::*;
use crate::dates::{self, Done, Kind};
use faro_layout::DatePiece;

/// El año que dice la página, que puede haber cambiado hasta `Date`.
fn year(ctx: &mut Context, args: &[Value], index: usize) -> JsResult<i64> {
    Ok(number(ctx, args, index)?.clamp(1.0, 275_760.0) as i64)
}

/// Lo que se le cuenta a JavaScript: 0 si la tecla no era para el campo, 1 si era suya y 2 si ha cambiado algo.
fn done(done: Done) -> Value {
    match done {
        Done::Nothing => 0.0,
        Done::Moved => 1.0,
        Done::Changed => 2.0,
    }
    .into()
}

pub(super) const PICKERS: &[(&str, NativeFn)] = &[
    ("problems", |ctx, _, args| {
        let node = node(ctx, args, 0);
        let list = {
            let world = world(ctx);
            let core = world.core.borrow();
            core.fields.problems(&core.document, node)
        };
        let list = list.into_iter().map(Value::from).collect();
        Ok(ctx.new_array(list).into())
    }),
    ("asNumber", |ctx, _, args| {
        // El valor como número; NaN si no hay o no es de los que lo tienen
        let node = node(ctx, args, 0);
        let world = world(ctx);
        let core = world.core.borrow();
        let kind = fields::input_type(&core.document, node);
        Ok(core.fields.number(&core.document, node, &kind).unwrap_or(f64::NAN).into())
    }),
    ("fromNumber", |ctx, _, args| {
        // El texto de un número, o vacío si se sale de los límites
        let (node, n) = (node(ctx, args, 0), number(ctx, args, 1)?);
        let kind = world(ctx).read(|d| Kind::of(&fields::input_type(d, node)));
        Ok(match kind {
            Some(kind) if n.is_finite() => dates::write(kind, n).unwrap_or_default(),
            Some(_) => String::new(),
            None => dates::number_text(n),
        }
        .into())
    }),
    ("walk", |ctx, _, args| {
        // Dar unos pasos; el valor nuevo, o null si no cambia
        let (node, count) = (node(ctx, args, 0), number(ctx, args, 1)?);
        let world = world(ctx);
        let core = world.core.borrow();
        Ok(text_or_null(core.fields.walked(&core.document, node, count)))
    }),
    ("sliderInfo", |ctx, _, args| {
        // [mínimo, máximo, paso o 0, es vertical, empieza por el final]
        let node = node(ctx, args, 0);
        let world = world(ctx);
        let (steps, along) = {
            let mut core = world.core.borrow_mut();
            let steps = dates::Steps::of(&core.document, node, "range");
            (steps, core.style_of(node).map(|style| faro_paint::slider_axis(&style)))
        };
        let Some(steps) = steps else { return Ok(Value::Null) };
        let (is_vertical, is_flipped) = along.unwrap_or_default();
        let (min, max) = (steps.min.unwrap_or(0.0), steps.max.unwrap_or(100.0));
        let flag = |on: bool| f64::from(u8::from(on));
        Ok(numbers(ctx, [min, max, steps.step.unwrap_or(0.0), flag(is_vertical), flag(is_flipped)]))
    }),
    ("dateKey", |ctx, _, args| {
        // (campo, tecla, año de hoy)
        let (node, key, year) = (node(ctx, args, 0), text(ctx, args, 1)?, year(ctx, args, 2)?);
        Ok(done(edit_date(ctx, node, year, |desk| desk.key(&key))))
    }),
    ("dateWrite", |ctx, _, args| {
        // (campo, letra, año de hoy, hora)
        let (node, text, year) = (node(ctx, args, 0), text(ctx, args, 1)?, year(ctx, args, 2)?);
        let now = number(ctx, args, 3)?;
        let Some(c) = text.chars().next() else { return Ok(done(Done::Nothing)) };
        Ok(done(edit_date(ctx, node, year, |desk| desk.write(c, now))))
    }),
    ("dateStep", |ctx, _, args| {
        // (campo, hacia atrás): pasa a la parte de al lado, o al botón. Falso si no hay más
        let (node, is_back) = (node(ctx, args, 0), args.arg(1).to_boolean());
        let mut has_moved = false;
        edit_date(ctx, node, 1, |desk| {
            has_moved = desk.step_aside(is_back, true);
            Done::Moved
        });
        Ok(has_moved.into())
    }),
    ("dateFocus", |ctx, _, args| {
        // (campo, 'first' | 'last' | 'keep' | [x, y]). Devuelve si está en el botón
        let node = node(ctx, args, 0);
        let world = world(ctx);
        let piece = match args.arg(1) {
            Value::Object(_) => {
                let spot = ctx.list_from_iterable(args.arg(1))?;
                let point = Point::new(number(ctx, &spot, 0)? as f32, number(ctx, &spot, 1)? as f32);
                world.core.borrow_mut().date_piece_at(node, point)
            }
            how => (how.to_std_string(ctx)? == "last").then_some(DatePiece::Button),
        };
        let mut core = world.core.borrow_mut();
        let core = &mut *core;
        core.fields.focus_piece(&core.document, node, piece);
        core.relayout_contents(node);
        Ok((core.fields.focused_piece(&core.document, node) == Some(DatePiece::Button)).into())
    }),
    ("dateLeave", |ctx, _, args| {
        let node = node(ctx, args, 0);
        let world = world(ctx);
        let mut core = world.core.borrow_mut();
        core.fields.leave_pieces(node);
        core.relayout_contents(node);
        Ok(Value::Undefined)
    }),
    ("isOnDateButton", |ctx, _, args| {
        let node = node(ctx, args, 0);
        let world = world(ctx);
        let core = world.core.borrow();
        Ok((core.fields.focused_piece(&core.document, node) == Some(DatePiece::Button)).into())
    }),
    ("openPicker", |ctx, _, args| {
        let node = node(ctx, args, 0);
        let world = world(ctx);
        let popup = world.core.borrow_mut().picker(node);
        if let Some(popup) = popup {
            world.open_popup(popup);
        }
        Ok(Value::Undefined)
    }),
    ("suggestions", |ctx, _, args| {
        // (campo, lo escrito): los valores que lo contienen
        let (node, text) = (node(ctx, args, 0), text(ctx, args, 1)?);
        let list = world(ctx).core.borrow().suggestions(node, &text);
        let list = list.into_iter().map(|s| s.value.into()).collect();
        Ok(ctx.new_array(list).into())
    }),
    ("suggest", |ctx, _, args| {
        // (campo, lo escrito, cuál está marcada o -1), o solo el campo para esconderlas
        let node = node(ctx, args, 0);
        let world = world(ctx);
        let (suggestions, selected) = match args.arg(1) {
            Value::Undefined => (Vec::new(), -1.0),
            _ => {
                let text = text(ctx, args, 1)?;
                (world.core.borrow().suggestions(node, &text), number(ctx, args, 2)?)
            }
        };
        let rect = world.core.borrow_mut().bounding_rect(node);
        let selected = if selected >= 0.0 { Some(selected as usize) } else { None };
        world.open_popup(Popup::Suggestions { node, rect, suggestions, selected });
        Ok(Value::Undefined)
    }),
    ("isOnListButton", |ctx, _, args| {
        let node = node(ctx, args, 0);
        let point = Point::new(number(ctx, args, 1)? as f32, number(ctx, args, 2)? as f32);
        Ok(world(ctx).core.borrow_mut().is_on_list_button(node, point).into())
    }),
    ("setComposing", |ctx, _, args| {
        // (campo o nodo de texto, desde, hasta), en unidades UTF-16; o nada
        let range = match as_node(ctx, args.arg(0)) {
            Some(node) => Some((node, args.arg(1).to_uint32(ctx)? as usize, args.arg(2).to_uint32(ctx)? as usize)),
            None => None,
        };
        world(ctx).core.borrow_mut().set_composing(range);
        Ok(Value::Undefined)
    }),
];

fn edit_date(ctx: &Context, node: NodeId, year: i64, work: impl FnOnce(&mut dates::Desk<'_>) -> Done) -> Done {
    let world = world(ctx);
    let mut core = world.core.borrow_mut();
    let core = &mut *core;
    let done = core.fields.edit_date(&core.document, node, year, work);
    core.note_field(node);
    done
}
