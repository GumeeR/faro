//! `<meta http-equiv=refresh>` y la cabecera `Refresh`: la página dice que se va sola a otra, o que se vuelve a abrir, al cabo de un rato (HTML §4.2.5.3).

use std::rc::Rc;
use std::time::Duration;

use faro_js::{Context, Value};

use super::frames::take_frame;
use super::world::{Timer, World, world};
use crate::frames::Sandbox;

/// Lo más que se puede pedir que espere.
const MAX_DELAY: u64 = 86_400 * 365;

/// Lo que pide una página: cuándo, desde que termina de cargar, y a dónde. Sin dirección, a ella misma.
pub(super) type Refresh = (Duration, Option<String>);

/// Entiende `5`, `5; url=otra.html`, `0;'otra.html'`… `None` si no dice cuándo.
fn parse(text: &str) -> Option<Refresh> {
    let text = text.trim_ascii_start();
    let digits = text.len() - text.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let (seconds, rest) = text.split_at(digits);
    if seconds.is_empty() && !rest.starts_with('.') {
        return None;
    }
    let seconds = if seconds.is_empty() { 0 } else { seconds.parse().unwrap_or(MAX_DELAY).min(MAX_DELAY) };
    let delay = Duration::from_secs(seconds);
    // Los decimales no cuentan.
    let rest = rest.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.');
    if rest.is_empty() {
        return Some((delay, None));
    }
    if !rest.starts_with(|c: char| c == ';' || c == ',' || c.is_ascii_whitespace()) {
        return None;
    }
    let rest = rest.trim_ascii_start();
    let rest = rest.strip_prefix([';', ',']).unwrap_or(rest).trim_ascii_start();
    if rest.is_empty() {
        return Some((delay, None));
    }
    let named = rest.get(..3).filter(|name| name.eq_ignore_ascii_case("url")).and_then(|_| {
        let value = rest[3..].trim_ascii_start().strip_prefix('=')?;
        Some(value.trim_ascii_start())
    });
    let url = named.unwrap_or(rest);
    let url = match url.strip_prefix(['"', '\'']) {
        Some(inside) => inside.split(&url[..1]).next().unwrap_or(inside),
        None => url,
    };
    Some((delay, Some(url.trim_ascii_end().to_owned())))
}

/// Apunta lo que pide la página. Solo cuenta lo primero que pida bien.
pub(crate) fn note(ctx: &mut Context, world: &Rc<World>, text: &str) {
    if world.refresh.borrow().is_some() || world.place.sandbox.forbids(Sandbox::SCRIPTS) {
        return;
    }
    let Some((delay, to)) = parse(text) else { return };
    let to = match to.map(|to| world.core.borrow().base().join(&to)) {
        None => None,
        Some(Ok(url)) if url.scheme() != "javascript" => Some(url.href()),
        Some(_) => return,
    };
    world.refresh.replace(Some((delay, to)));
    if world.loader.borrow().has_loaded {
        start(ctx, world);
    }
}

/// La página ha terminado de cargar: empieza a contar.
pub(super) fn start(ctx: &mut Context, own: &Rc<World>) {
    let Some((delay, to)) = own.refresh.borrow().clone() else { return };
    let leave = ctx.new_closure("", 0, move |ctx, _, _| {
        let world = world(ctx);
        let to = to.clone().unwrap_or_else(|| world.core.borrow().url.href());
        take_frame(&world, world.place.frame.clone(), to, true);
        Ok(Value::Undefined)
    });
    let id = own.last_timer.get() + 1;
    own.last_timer.set(id);
    let timer = Timer { callback: leave.into(), args: Vec::new(), every: None, nesting: 0 };
    own.timers.borrow_mut().insert((own.now() + delay, id), timer);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lo_que_dice() {
        let read = |text| parse(text).map(|(delay, url)| (delay.as_secs(), url.unwrap_or_else(|| "-".into())));
        let is = |seconds, url: &str| Some((seconds, url.to_owned()));
        for (text, expected) in [
            ("5", is(5, "-")),
            (" 0 ", is(0, "-")),
            ("0;url=a.html", is(0, "a.html")),
            ("3.9 ; URL = 'a b.html' c", is(3, "a b.html")),
            ("1, a.html", is(1, "a.html")),
            ("1 a.html", is(1, "a.html")),
            ("1;\"a.html", is(1, "a.html")),
            ("2;urla.html", is(2, "urla.html")),
            (".5", is(0, "-")),
            ("2;", is(2, "-")),
            ("99999999999999999999", is(MAX_DELAY, "-")),
            ("", None),
            ("url=a.html", None),
            ("-1;url=a", None),
            ("5a;url=a", None),
        ] {
            assert_eq!(read(text), expected, "{text}");
        }
    }
}
