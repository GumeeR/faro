//! Lo que necesita el JavaScript de la persona: el texto bajo el ratón, los campos, los avisos y lo guardado.

use faro_url::Origin;

use super::*;
use crate::core::excerpt::Reading;
use crate::js::storage::storage_object;

pub(super) const INPUT: &[(&str, NativeFn)] = &[
    ("textAt", |ctx, _, args| {
        // [nodo de texto, posición] más cercanos a un punto, o null
        let point = Point::new(number(ctx, args, 0)? as f32, number(ctx, args, 1)? as f32);
        let world = world(ctx);
        let found = world.core.borrow_mut().text_at(point);
        let Some((node, offset)) = found else { return Ok(Value::Null) };
        let list = vec![world.object(ctx, node).into(), (offset as f64).into()];
        Ok(ctx.new_array(list).into())
    }),
    ("readText", |ctx, _, args| {
        // (nodo, posición, nodo, posición, si es para copiarlo)
        let from = (node(ctx, args, 0), args.arg(1).to_uint32(ctx)?);
        let to = (node(ctx, args, 2), args.arg(3).to_uint32(ctx)?);
        let reading = if args.arg(4).to_boolean() { Reading::Clipboard } else { Reading::Selection };
        let text = world(ctx).core.borrow_mut().read(from, to, reading);
        Ok(Value::from(text.as_str()))
    }),
    ("readField", |ctx, _, args| {
        let text = world(ctx).core.borrow_mut().read_field(node(ctx, args, 0));
        Ok(Value::from(text.as_str()))
    }),
    ("isOverText", |ctx, _, args| {
        let point = Point::new(number(ctx, args, 0)? as f32, number(ctx, args, 1)? as f32);
        Ok(world(ctx).core.borrow_mut().is_over_text(point).into())
    }),
    ("fieldAt", |ctx, _, args| {
        let point = Point::new(number(ctx, args, 1)? as f32, number(ctx, args, 2)? as f32);
        Ok((world(ctx).core.borrow_mut().field_at(node(ctx, args, 0), point) as f64).into())
    }),
    ("caretRect", |ctx, _, args| {
        let at = args.arg(1).to_uint32(ctx)? as usize;
        let r = world(ctx).core.borrow_mut().caret_in_field(node(ctx, args, 0), at);
        Ok(rect(ctx, r))
    }),
    ("showCaret", |ctx, _, args| {
        let at = args.arg(1).to_uint32(ctx)? as usize;
        world(ctx).core.borrow_mut().reveal_caret(node(ctx, args, 0), at);
        Ok(Value::Undefined)
    }),
    ("turnField", |ctx, _, args| {
        // (campo, si empieza a escribirse en él)
        let is_typing = args.arg(1).to_boolean();
        world(ctx).core.borrow_mut().turn_field(node(ctx, args, 0), is_typing);
        Ok(Value::Undefined)
    }),
    ("typeNumber", |ctx, _, args| {
        let (node, text) = (node(ctx, args, 0), text(ctx, args, 1)?);
        let world = world(ctx);
        let mut core = world.core.borrow_mut();
        let core = &mut *core;
        core.fields.type_number(&core.document, node, text);
        core.note_field(node);
        Ok(Value::Undefined)
    }),
    ("typed", |ctx, _, args| {
        let world = world(ctx);
        let core = world.core.borrow();
        Ok(core.fields.typed(&core.document, node(ctx, args, 0)).into())
    }),
    ("showSelection", |ctx, _, args| {
        // (nodo, posición, nodo, posición), o nada
        let range = match (as_node(ctx, args.arg(0)), as_node(ctx, args.arg(2))) {
            (Some(start), Some(end)) => {
                let (from, to) = (args.arg(1).to_uint32(ctx)? as usize, args.arg(3).to_uint32(ctx)? as usize);
                Some(((start, from), (end, to)))
            }
            _ => None,
        };
        world(ctx).core.borrow_mut().select_text(range);
        Ok(Value::Undefined)
    }),
    ("boundary", |ctx, _, args| {
        // (texto, posición, sentido, 'char' o 'word', la palabra en la que se está)
        let text = text(ctx, args, 0)?;
        let at = byte_at(&text, args.arg(1).to_uint32(ctx)? as usize);
        let is_back = number(ctx, args, 2)? < 0.0;
        let by_word = args.arg(3).to_std_string(ctx)? == "word";
        let to = match (by_word, is_back) {
            (false, true) => faro_unicode::previous_grapheme(&text, at),
            (false, false) => faro_unicode::next_grapheme(&text, at),
            (true, _) => word_boundary(&text, at, is_back, args.arg(4).to_boolean()),
        };
        Ok((units_at(&text, to) as f64).into())
    }),
    ("travel", |ctx, _, args| {
        let steps = args.arg(0).to_int32(ctx)?;
        world(ctx).place.tree.travel.set(steps);
        Ok(Value::Undefined)
    }),
    ("dialog", |ctx, _, args| {
        // ('alert' | 'confirm' | 'prompt', texto, lo escrito); undefined si no hay quien lo enseñe
        let (kind, message) = (text(ctx, args, 0)?, text(ctx, args, 1)?);
        let world = world(ctx);
        let Some(embedder) = world.embedder() else { return Ok(Value::Undefined) };
        // El aviso lleva el nombre de la página: un marco de otro sitio hablaría por ella (HTML §8.8.1, «cannot show simple dialogs»).
        let tree = &world.place.tree;
        if tree.origin_of(&tree.top()).is_some_and(|origin| origin != world.place.origin) {
            world.log(ConsoleLevel::Error, format!("Un marco de otro sitio no puede usar {kind}()"));
            return Ok(Value::Undefined);
        }
        let is_prompt = kind == "prompt";
        let dialog = match kind.as_str() {
            "alert" => Dialog::Alert(message),
            "confirm" => Dialog::Confirm(message),
            _ => Dialog::Prompt(message, text(ctx, args, 2)?),
        };
        Ok(match world.pulse.apart(|| embedder.ask(dialog)) {
            DialogReply::Accept(text) if is_prompt => text.into(),
            DialogReply::Cancel if is_prompt => Value::Null,
            reply => (reply != DialogReply::Cancel).into(),
        })
    }),
    ("copy", |ctx, _, args| {
        let text = text(ctx, args, 0)?;
        if let Some(embedder) = world(ctx).embedder() {
            embedder.copy(&text);
        }
        Ok(Value::Undefined)
    }),
    ("storage", |ctx, _, args| {
        // Lo que es `localStorage`, o `sessionStorage` con `session`.
        let area = text(ctx, args, 0)?;
        let area = if area == "session" { StorageArea::Session } else { StorageArea::Local };
        Ok(storage_object(ctx, area).into())
    }),
    ("openSelect", |ctx, _, args| {
        let world = world(ctx);
        let popup = world.core.borrow_mut().options_popup(node(ctx, args, 0));
        world.open_popup(popup);
        Ok(Value::Undefined)
    }),
    ("openFiles", |ctx, _, args| {
        let node = node(ctx, args, 0);
        let world = world(ctx);
        let is_multiple = world.read(|d| d.attr(node, &names::MULTIPLE).is_some());
        world.open_popup(Popup::Files { node, is_multiple });
        Ok(Value::Undefined)
    }),
];

/// Dónde guarda sus cosas la página, y con qué nombre. Lo que no viene de un servidor no comparte nada con nadie, así que no se guarda.
pub(in crate::js) fn storage(world: &crate::js::World) -> Option<(std::rc::Rc<dyn Embedder>, String)> {
    let name = site_name(world).filter(|name| !name.starts_with("file"));
    world.embedder().zip(name)
}

/// El nombre de lo que guarda la página. Los archivos lo comparten todo, como en Chromium; lo aislado y lo que no se sabe de dónde es no tiene.
pub(in crate::js) fn site_name(world: &crate::js::World) -> Option<String> {
    let place = &world.place;
    if let Some(inside) = &place.tree.inside {
        return inside.site.clone();
    }
    let Origin::Tuple(scheme, ..) = &place.origin else {
        let is_file =
            world.core.borrow().url.scheme() == "file" && !place.sandbox.forbids(crate::frames::Sandbox::ORIGIN);
        return is_file.then(|| "file://".to_owned());
    };
    if !matches!(scheme.as_str(), "http" | "https") {
        return None;
    }
    let own = place.origin.to_string();
    // Lo que guarda un marco de otro sitio es solo para cuando esté dentro de este: si no, serviría para seguir a la persona de una web a otra.
    let top = place.tree.origin_of(&place.tree.top()).filter(|top| *top != place.origin);
    Some(top.map_or(own.clone(), |top| format!("{own} en {top}")))
}

/// El borde de una palabra: el de la que hay en ese sitio o, si no, el de la siguiente en ese sentido.
pub(super) fn word_boundary(text: &str, at: usize, is_back: bool, is_here: bool) -> usize {
    let mut start = 0;
    let mut last = 0;
    for word in faro_unicode::words(text) {
        let end = start + word.text.len();
        let is_word = word.text.chars().any(char::is_alphanumeric);
        if is_here && (start <= at && at < end || end == text.len()) {
            return if is_back { start } else { end };
        }
        if !is_here && !is_back && is_word && end > at {
            return end;
        }
        if !is_here && is_back && start >= at {
            return last;
        }
        if is_word {
            last = start;
        }
        start = end;
    }
    if is_back { last } else { text.len() }
}
