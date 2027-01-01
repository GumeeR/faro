//! Las funciones sueltas que usa la parte escrita en JavaScript, en el objeto `faro`. No comprueban casi nada: quien las llama ya lo ha hecho.

mod codec;
mod crypto;
mod database;
mod document;
pub(crate) mod fonts;
mod forms;
mod input;
mod network;
mod pickers;
mod styles;

use std::io::Read;
use std::sync::LazyLock;
use std::time::Duration;

use faro_base::{Image, Point, Rect, Size};
use faro_css::{ElementState, MediaList, PseudoElement, Rule, RuleId, supports_condition, supports_declaration};
use faro_dom::{Doctype, DocumentKind, Name, NodeId, NodeKind, QualName, names};
use faro_html::encoding::Encoding;
use faro_http::{CacheMode, Credentials, Mode, RedirectMode};
use faro_js::{Args, ConsoleLevel, Context, JsResult, JsString, NativeFn, Script, Value};
use faro_url::Url;

use super::animation::ANIMATION;
use super::frames::FRAMES;
use super::list::{Source, collection};
use super::live::LIVE;
use super::media::MEDIA;
use super::mutation::settle;
use super::node::construct_node;
use super::ports::PORTS;
use super::proxy::behind;
use super::scrolls::Hand;
use super::style::{Style, style_object};
use super::target::{Handler, Kind, Target, handler, is_passive_by_default};
use super::workers::WORKERS;
use super::world::{Timer, Waiting, world};
use super::{Holder, as_node, event, exception, script, text_or_null, wheel};
use crate::core::Push;
use crate::embedder::{Dialog, DialogReply, Embedder, StorageArea};
use crate::fields;
use crate::frames::Request;
use crate::input::{Popup, byte_at, units_at};
use crate::network::{Answer, Arrival, Order, Policy, Purpose};
use crate::ramp::Urge;
use codec::CODEC;
use crypto::CRYPTO;
pub(crate) use crypto::finished as sum_arrived;
use database::DATABASE;
pub(crate) use database::{OwnDesk, news as database_news};
use document::*;
use fonts::FONTS;
use forms::*;
pub(super) use input::site_name;
use input::*;
use network::*;
use pickers::PICKERS;
use styles::*;

/// La parte escrita en JavaScript, en el orden en que hay que ejecutarla.
const PRELUDE: [(&str, &str); 34] = [
    ("faro:base", include_str!("../prelude/base.js")),
    ("faro:events", include_str!("../prelude/events.js")),
    ("faro:url", include_str!("../prelude/url.js")),
    ("faro:elements", include_str!("../prelude/elements.js")),
    ("faro:media", include_str!("../prelude/media.js")),
    ("faro:tracks", include_str!("../prelude/tracks.js")),
    ("faro:forms", include_str!("../prelude/forms.js")),
    ("faro:css", include_str!("../prelude/css.js")),
    ("faro:animation", include_str!("../prelude/animation.js")),
    ("faro:streams", include_str!("../prelude/streams.js")),
    ("faro:bytes", include_str!("../prelude/bytes.js")),
    ("faro:writable", include_str!("../prelude/writable.js")),
    ("faro:pipes", include_str!("../prelude/pipes.js")),
    ("faro:network", include_str!("../prelude/network.js")),
    ("faro:sources", include_str!("../prelude/sources.js")),
    ("faro:codecs", include_str!("../prelude/codecs.js")),
    ("faro:document", include_str!("../prelude/document.js")),
    ("faro:canvas", include_str!("../prelude/canvas.js")),
    ("faro:crypto", include_str!("../prelude/crypto.js")),
    ("faro:clone", include_str!("../prelude/clone.js")),
    ("faro:window", include_str!("../prelude/window.js")),
    ("faro:fonts", include_str!("../prelude/fonts.js")),
    ("faro:live", include_str!("../prelude/live.js")),
    ("faro:workers", include_str!("../prelude/workers.js")),
    ("faro:frames", include_str!("../prelude/frames.js")),
    ("faro:pickers", include_str!("../prelude/pickers.js")),
    ("faro:input", include_str!("../prelude/input.js")),
    ("faro:interfaces", include_str!("../prelude/interfaces.js")),
    ("faro:svg", include_str!("../prelude/svg.js")),
    ("faro:xpath", include_str!("../prelude/xpath.js")),
    ("faro:keys", include_str!("../prelude/keys.js")),
    ("faro:database", include_str!("../prelude/database.js")),
    ("faro:caches", include_str!("../prelude/caches.js")),
    // El último: en un `Worker` quita lo que han puesto los demás y no le toca.
    ("faro:worker", include_str!("../prelude/worker.js")),
];

/// Un argumento que la parte de JavaScript ya ha mirado que es un nodo. Solo falla si es el de otro documento, y no en el primer lugar: entonces vale la
/// raíz, que siempre está.
fn node(ctx: &Context, args: &[Value], index: usize) -> NodeId {
    as_node(ctx, args.arg(index)).unwrap_or_else(|| world(ctx).root())
}

fn text(ctx: &mut Context, args: &[Value], index: usize) -> JsResult<String> {
    args.arg(index).to_std_string(ctx)
}

fn number(ctx: &mut Context, args: &[Value], index: usize) -> JsResult<f64> {
    args.arg(index).to_number(ctx)
}

fn numbers(ctx: &mut Context, list: impl IntoIterator<Item = f64>) -> Value {
    let list = list.into_iter().map(Value::from).collect();
    ctx.new_array(list).into()
}

/// El número de 64 bits que se escribe igual que ese de 32: así `0.1` no sale como `0.10000000149`.
fn shortest(n: f32) -> f64 {
    n.to_string().parse().unwrap_or(f64::from(n))
}

fn rect(ctx: &mut Context, r: Rect) -> Value {
    numbers(ctx, [r.x, r.y, r.width, r.height].map(f64::from))
}

fn nodes(ctx: &mut Context, list: &[NodeId]) -> Value {
    let world = world(ctx);
    let list = list.iter().map(|n| world.object(ctx, *n).into()).collect();
    ctx.new_array(list).into()
}

/// Los octetos de un texto en el que cada unidad es uno.
fn bytes(text: &JsString) -> Vec<u8> {
    text.view().units().map(|unit| unit as u8).collect()
}

fn bytes_arg(ctx: &mut Context, args: &[Value], index: usize) -> JsResult<Vec<u8>> {
    Ok(bytes(&args.arg(index).to_js_string(ctx)?))
}

/// Un camino de reglas: una lista de números.
fn path_arg(ctx: &mut Context, value: &Value) -> JsResult<Vec<RuleId>> {
    let list = ctx.list_from_iterable(value)?;
    list.iter().map(|n| Ok(RuleId::from_number(n.to_uint32(ctx)?))).collect()
}

/// Lo que recibe quien pidió algo: dirección, estado, tipo, codificación, cabeceras y contenido.
fn answer_object(ctx: &mut Context, answer: &Answer) -> JsResult {
    let mut headers = Vec::with_capacity(answer.headers.len());
    for (name, value) in &answer.headers {
        let pair = vec![name.as_str().into(), value.as_str().into()];
        headers.push(ctx.new_array(pair).into());
    }
    let headers = ctx.new_array(headers);
    let object = ctx.new_object();
    object.set(ctx, "url", answer.url.href())?;
    object.set(ctx, "status", u32::from(answer.status))?;
    object.set(ctx, "statusText", answer.status_text.as_str())?;
    object.set(ctx, "kind", answer.kind)?;
    object.set(ctx, "mime", text_or_null(answer.mime.as_ref()))?;
    object.set(ctx, "charset", text_or_null(answer.charset.as_ref()))?;
    object.set(ctx, "headers", headers)?;
    object.set(ctx, "length", answer.length.map_or(Value::Null, |length| (length as f64).into()))?;
    Ok(object.into())
}

/// Lo que ha llegado, como lo recibe quien lo ha pedido: el principio de la respuesta o `null`, más contenido, si ya no hay más y, si se ha cortado,
/// el motivo.
pub(super) fn arrival_args(ctx: &mut Context, arrival: Arrival) -> JsResult<[Value; 4]> {
    let is_last = arrival.is_last();
    let (head, body, why) = match arrival {
        Arrival::Whole(Ok(answer)) | Arrival::Begun(answer) => (answer_object(ctx, &answer)?, answer.body, None),
        Arrival::More(body) => (Value::Null, body, None),
        Arrival::Over(Ok(())) => (Value::Null, Vec::new(), None),
        Arrival::Whole(Err(why)) | Arrival::Over(Err(why)) => (Value::Null, Vec::new(), Some(why)),
    };
    let why = why.map_or(Value::Undefined, Value::from);
    Ok([head, JsString::from_latin1(&body).into(), is_last.into(), why])
}

/// El constructor de `HTMLElement`: solo sirve para las clases que registra la página.
pub(super) fn construct_element(ctx: &mut Context, _: &Value, _: &[Value]) -> JsResult {
    let Some(class) = ctx.new_target() else { return Err(ctx.type_error("Illegal constructor")) };
    let world = world(ctx);
    match world.hook(ctx, "constructing", &[class.clone().into()])? {
        // Se está dando la clase a un elemento que ya existía.
        Value::Object(element) => {
            if let Value::Object(proto) = class.get(ctx, "prototype")? {
                element.set_prototype(ctx, Some(proto))?;
            }
            Ok(element.into())
        }
        Value::String(name) => {
            let name = QualName::html(Name::from(name.to_std_string().as_str()));
            let node = world.write(|d| d.create_element(name));
            construct_node(ctx, node)
        }
        _ => Err(ctx.type_error("Illegal constructor")),
    }
}

// ---------------------------------------------------------------------- tiempo

const TIME: &[(&str, NativeFn)] = &[
    ("passForUndefined", |_, _, args| {
        if let Some(object) = args.arg(0).as_object() {
            object.pass_for_undefined();
        }
        Ok(args.arg(0).clone())
    }),
    ("now", |ctx, _, _| {
        let world = world(ctx);
        Ok((world.now().as_secs_f64() * 1000.0).into())
    }),
    ("setTimer", |ctx, _, args| {
        // (función o texto, milisegundos, se repite, argumentos)
        let world = world(ctx);
        let nesting = world.nesting.get() + 1;
        let delay = number(ctx, args, 1)?;
        let delay = if delay.is_finite() { delay.clamp(0.0, 2_147_483_647.0) } else { 0.0 };
        // Desde el quinto anidamiento no se puede ir más deprisa que cada cuatro milisegundos (HTML §8.7).
        let delay = Duration::from_secs_f64(if nesting > 5 { delay.max(4.0) } else { delay } / 1000.0);
        let id = world.last_timer.get() + 1;
        world.last_timer.set(id);
        let timer = Timer {
            callback: args.arg(0).clone(),
            args: ctx.list_from_iterable(args.arg(3))?,
            every: args.arg(2).to_boolean().then_some(delay),
            nesting,
        };
        world.timers.borrow_mut().insert((world.now() + delay, id), timer);
        Ok(id.into())
    }),
    ("clearTimer", |ctx, _, args| {
        let id = args.arg(0).to_uint32(ctx)?;
        let world = world(ctx);
        world.cleared.borrow_mut().insert(id);
        let key = world.timers.borrow().keys().find(|(_, own)| *own == id).copied();
        let removed = key.and_then(|key| world.timers.borrow_mut().remove(&key));
        drop(removed);
        Ok(Value::Undefined)
    }),
    ("requestFrame", |ctx, _, args| {
        let callback = ctx.callable(args.arg(0))?;
        let world = world(ctx);
        let id = world.last_timer.get() + 1;
        world.last_timer.set(id);
        world.frame_callbacks.borrow_mut().insert(id, callback);
        Ok(id.into())
    }),
    ("cancelFrame", |ctx, _, args| {
        let id = args.arg(0).to_uint32(ctx)?;
        let removed = world(ctx).frame_callbacks.borrow_mut().remove(&id);
        drop(removed);
        Ok(Value::Undefined)
    }),
    ("queueTask", |ctx, _, args| {
        let callback = ctx.callable(args.arg(0))?;
        world(ctx).queue(move |ctx| callback.call(ctx, &Value::Undefined, &[]).map(drop));
        Ok(Value::Undefined)
    }),
    ("queueMicrotask", |ctx, _, args| {
        let callback = ctx.callable(args.arg(0))?;
        ctx.queue_job(move |ctx| {
            let world = world(ctx);
            world.call(ctx, &callback, &Value::Undefined, &[]);
            Ok(())
        });
        Ok(Value::Undefined)
    }),
    ("toArray", |ctx, _, args| {
        // De un texto en el que cada unidad es un octeto a un `Uint8Array`.
        let text = args.arg(0).to_js_string(ctx)?;
        let bytes = text.view().units().map(|unit| unit as u8).collect();
        Ok(ctx.new_uint8_array(bytes).into())
    }),
    ("fromArray", |_, _, args| {
        // Y al revés, desde un búfer o cualquier vista suya.
        let view = args.arg(0).as_object().and_then(faro_js::Object::byte_view);
        Ok(view.map_or(Value::Undefined, |view| JsString::from_latin1(&view.bytes()).into()))
    }),
    ("random", |ctx, _, args| {
        // Octetos impredecibles, uno por unidad.
        let count = args.arg(0).to_uint32(ctx)?.min(65536) as usize;
        let mut out = vec![0; count];
        let source = std::fs::File::open("/dev/urandom").and_then(|mut file| file.read_exact(&mut out));
        match source {
            Ok(()) => Ok(JsString::from_latin1(&out).into()),
            Err(error) => Err(exception(ctx, "OperationError", &error.to_string())),
        }
    }),
];

// ---------------------------------------------------------------------- sucesos

const EVENTS: &[(&str, NativeFn)] = &[
    ("dispatch", |ctx, _, args| {
        let (Some(target), Some(event)) = (args.arg(0).as_object(), args.arg(1).as_object()) else {
            return Ok(true.into());
        };
        Ok(event::dispatch_trusted(ctx, target, event).into())
    }),
    ("handler", |ctx, _, args| {
        let kind = text(ctx, args, 1)?;
        let Some(object) = args.arg(0).as_object() else { return Ok(Value::Null) };
        event::load_handler(ctx, object, &kind);
        Ok(handler(ctx, &behind(object), &kind).map_or(Value::Null, Value::from))
    }),
    ("setHandler", |ctx, _, args| {
        let kind = text(ctx, args, 1)?;
        let new = args.arg(2).as_object().map_or(Handler::None, |f| Handler::Function(f.clone()));
        let Some(object) = args.arg(0).as_object().map(behind) else { return Ok(Value::Undefined) };
        if let Some(target) = object.data::<Target>() {
            target.set_handler(&kind, new, is_passive_by_default(&world(ctx), target.kind.get(), &kind));
            wheel::note(ctx, &object, &kind);
        }
        Ok(Value::Undefined)
    }),
    ("report", |ctx, _, args| {
        let world = world(ctx);
        super::world::report(ctx, &world, args.arg(0));
        Ok(Value::Undefined)
    }),
    ("log", |ctx, _, args| {
        let level = if text(ctx, args, 0)? == "error" { ConsoleLevel::Error } else { ConsoleLevel::Warn };
        let message = text(ctx, args, 1)?;
        world(ctx).log(level, message);
        Ok(Value::Undefined)
    }),
    ("evaluate", |ctx, _, args| {
        // El texto de `setTimeout("…")` y el de `javascript:`.
        let source = text(ctx, args, 0)?;
        let world = world(ctx);
        if !world.place.is_scripting {
            return Ok(Value::Undefined);
        }
        let name = world.core.borrow().url.href();
        ctx.run_script(&Script { source: &source, name: &name, first_line: 1 })
    }),
];

// ---------------------------------------------------------------------- medidas

const LAYOUT: &[(&str, NativeFn)] = &[
    ("rect", |ctx, _, args| {
        let node = node(ctx, args, 0);
        let found = world(ctx).core.borrow_mut().bounding_rect(node);
        Ok(rect(ctx, found))
    }),
    ("rects", |ctx, _, args| {
        let node = node(ctx, args, 0);
        let list = world(ctx).core.borrow_mut().client_rects(node);
        let list = list.into_iter().map(|r| rect(ctx, r)).collect();
        Ok(ctx.new_array(list).into())
    }),
    ("svgPlace", |ctx, _, args| {
        // Lo que ocupa una parte de un SVG en sus coordenadas, y las matrices que las llevan a las del dibujo y a las de la ventana.
        let node = node(ctx, args, 0);
        let Some(place) = world(ctx).core.borrow_mut().place(node) else { return Ok(Value::Null) };
        let (r, a, b) = (place.own, place.to_drawing, place.to_view);
        let all = [r.x, r.y, r.width, r.height, a.a, a.b, a.c, a.d, a.e, a.f, b.a, b.b, b.c, b.d, b.e, b.f];
        Ok(numbers(ctx, all.map(f64::from)))
    }),
    ("svgFigure", |ctx, _, args| {
        // Preguntas a una figura: `length`, `point` a una distancia, y si un punto cae en el relleno (`fill`) o en el trazo (`stroke`).
        let (node, what) = (node(ctx, args, 0), text(ctx, args, 1)?);
        let (x, y) = (number(ctx, args, 2)? as f32, number(ctx, args, 3)? as f32);
        let Some(figure) = world(ctx).core.borrow_mut().figure(node) else { return Ok(Value::Null) };
        Ok(match what.as_str() {
            "length" => f64::from(figure.length()).into(),
            "point" => {
                let p = figure.point_at(x);
                numbers(ctx, [f64::from(p.x), f64::from(p.y)])
            }
            "fill" => figure.fills(Point::new(x, y)).into(),
            _ => figure.strokes(Point::new(x, y)).into(),
        })
    }),
    ("svgNumbers", |ctx, _, args| {
        let text = text(ctx, args, 0)?;
        Ok(numbers(ctx, faro_svg::numbers(&text).into_iter().map(shortest)))
    }),
    ("textRects", |ctx, _, args| {
        // Trozos de un nodo de texto, contados en unidades UTF-16.
        let node = node(ctx, args, 0);
        let (from, to) = (args.arg(1).to_uint32(ctx)?, args.arg(2).to_uint32(ctx)?);
        let list = world(ctx).core.borrow_mut().with_view(|core, view| {
            let text = core.document.text(node).unwrap_or("");
            let byte = |units: u32| {
                let mut seen = 0;
                let at = text.char_indices().find(|(_, c)| {
                    let here = seen >= units;
                    seen += c.len_utf16() as u32;
                    here
                });
                at.map_or(text.len(), |(at, _)| at) as u32
            };
            view.tree.text_rects(node, byte(from)..byte(to), &core.scroll)
        });
        let list = list.unwrap_or_default().into_iter().map(|r| rect(ctx, r)).collect();
        Ok(ctx.new_array(list).into())
    }),
    ("offset", |ctx, _, args| {
        let node = node(ctx, args, 0);
        let r = world(ctx).core.borrow_mut().with_view(|c, v| v.tree.offset_rect(&c.document, node, &c.scroll));
        let r = r.unwrap_or_default();
        Ok(numbers(ctx, [r.x, r.y, r.width, r.height].map(f64::from)))
    }),
    ("offsetParent", |ctx, _, args| {
        let node = node(ctx, args, 0);
        let world = world(ctx);
        let parent = world.core.borrow_mut().with_view(|c, v| v.tree.offset_parent(&c.document, node)).flatten();
        Ok(world.object_or_null(ctx, parent))
    }),
    ("client", |ctx, _, args| {
        let node = node(ctx, args, 0);
        let r = world(ctx).core.borrow_mut().with_view(|c, v| v.tree.client_area(&c.document, node));
        let r = r.unwrap_or_default();
        Ok(numbers(ctx, [r.x, r.y, r.width, r.height].map(f64::from)))
    }),
    ("scrollSize", |ctx, _, args| {
        let node = node(ctx, args, 0);
        let s = world(ctx).core.borrow_mut().with_view(|c, v| v.tree.scroll_size(&c.document, node));
        let s = s.unwrap_or_default();
        Ok(numbers(ctx, [f64::from(s.width), f64::from(s.height)]))
    }),
    ("scrollOf", |ctx, _, args| {
        let node = node(ctx, args, 0);
        let world = world(ctx);
        let at = world.core.borrow_mut().scroll_offset(node);
        Ok(numbers(ctx, [f64::from(at.x), f64::from(at.y)]))
    }),
    ("scrollTo", |ctx, _, args| {
        let node = node(ctx, args, 0);
        let to = Point::new(number(ctx, args, 1)? as f32, number(ctx, args, 2)? as f32);
        let world = world(ctx);
        // Con el cuarto argumento, poco a poco.
        let is_smooth = args.arg(3).to_boolean();
        let has_moved = {
            let mut core = world.core.borrow_mut();
            if is_smooth {
                core.glide_to(node, to)
            } else {
                core.stop_glide(node);
                core.scroll_node(node, to)
            }
        };
        if has_moved {
            world.scrolled(node);
        }
        Ok(has_moved.into())
    }),
    ("scrollsSmoothly", |ctx, _, args| {
        let node = node(ctx, args, 0);
        Ok(world(ctx).core.borrow_mut().scrolls_smoothly(node).into())
    }),
    ("isHidden", |ctx, _, _| Ok(world(ctx).is_hidden.get().into())),
    ("viewport", |ctx, _, _| {
        let world = world(ctx);
        world.place.tree.fit(&world.place.frame);
        let is_gone = !world.place.frame.is_alive.get();
        let (size, scale, is_dark) = {
            let core = world.core.borrow();
            let device = core.styles.device();
            (if is_gone { Size::default() } else { device.viewport }, device.device_pixel_ratio, device.dark)
        };
        Ok(numbers(
            ctx,
            [f64::from(size.width), f64::from(size.height), f64::from(scale), f64::from(u8::from(is_dark))],
        ))
    }),
    ("hit", |ctx, _, args| {
        let point = Point::new(number(ctx, args, 0)? as f32, number(ctx, args, 1)? as f32);
        let found = world(ctx).core.borrow_mut().elements_at(point);
        Ok(nodes(ctx, &found))
    }),
    ("under", |ctx, _, args| {
        // El elemento al que le toca lo que haga la persona en un punto.
        let point = Point::new(number(ctx, args, 0)? as f32, number(ctx, args, 1)? as f32);
        let world = world(ctx);
        let found = world.core.borrow_mut().touched(point).element;
        Ok(world.object_or_null(ctx, found))
    }),
    ("scrollFrom", |ctx, _, args| {
        // (elemento, a lo ancho, a lo alto): mueve lo primero que se pueda mover, de dentro afuera. Devuelve si se ha movido algo.
        let by = Point::new(number(ctx, args, 1)? as f32, number(ctx, args, 2)? as f32);
        let element = node(ctx, args, 0);
        let world = world(ctx);
        let is_locked = world.place.tree.is_locked(&world.place.frame);
        let is_smooth = world.place.tree.options.borrow().smooth_scroll;
        let pushed = {
            let mut core = world.core.borrow_mut();
            let stops = core.stops_from(element, is_locked);
            core.push(&stops, by, is_smooth.then_some(Urge::Key))
        };
        let moved = match pushed {
            Push::Moved(moved) => moved,
            Push::Led => return Ok(true.into()),
            Push::Held | Push::Nothing => return Ok(false.into()),
        };
        // Hasta que suelte la tecla.
        world.grip(Hand::Key, None);
        // Si va poco a poco, se apunta con cada paso.
        if !is_smooth {
            world.carried(moved);
        }
        Ok(true.into())
    }),
    ("isRendered", |ctx, _, args| {
        let node = node(ctx, args, 0);
        let is_rendered = world(ctx).core.borrow_mut().with_view(|_, v| v.tree.box_of(node).is_some());
        Ok(is_rendered.unwrap_or(false).into())
    }),
];

// ---------------------------------------------------------------------- estilos

// ---------------------------------------------------------------------- direcciones y red

// ---------------------------------------------------------------------- documento

/// `mode`, `credentials`, `redirect` y `cache` de una petición, tal como se escriben en `fetch`.
fn fetch_policy([mode, credentials, redirect, cache]: [&str; 4]) -> Policy {
    Policy {
        mode: match mode {
            "same-origin" => Mode::SameOrigin,
            "no-cors" => Mode::NoCors,
            _ => Mode::Cors,
        },
        credentials: match credentials {
            "omit" => Credentials::Omit,
            "include" => Credentials::Include,
            _ => Credentials::SameOrigin,
        },
        redirect: match redirect {
            "error" => RedirectMode::Error,
            "manual" => RedirectMode::Manual,
            _ => RedirectMode::Follow,
        },
        cache: match cache {
            "no-store" => CacheMode::NoStore,
            "reload" => CacheMode::Reload,
            "no-cache" => CacheMode::NoCache,
            "force-cache" => CacheMode::ForceCache,
            "only-if-cached" => CacheMode::OnlyIfCached,
            _ => CacheMode::Default,
        },
    }
}

pub(super) fn install(ctx: &mut Context) -> JsResult<()> {
    // La ventana es el propio objeto global.
    let (global, realm) = (ctx.global(), ctx.realm());
    global.set_data(Target::new(Kind::Window));
    global.set_home(&realm);
    let faro = ctx.new_object();
    let all = [
        TIME, EVENTS, LAYOUT, INPUT, STYLES, NETWORK, DOCUMENT, FORMS, PICKERS, ANIMATION, FRAMES, PORTS, LIVE, MEDIA,
        WORKERS, CODEC, CRYPTO, DATABASE, FONTS,
    ];
    for (name, function) in all.into_iter().flatten() {
        let call = *function;
        // Si se pregunta por un nodo de otro documento del mismo origen, contesta su documento.
        let function = ctx.new_closure(name, 0, move |ctx, this, args| match args.first() {
            Some(Value::Object(object)) => ctx.at_home(object, |ctx| call(ctx, this, args)),
            _ => call(ctx, this, args),
        });
        faro.set(ctx, *name, function)?;
    }
    let hook = ctx.new_function("hook", 2, |ctx, _, args| {
        let name = text(ctx, args, 0)?;
        let function = ctx.callable(args.arg(1))?;
        world(ctx).set_hook(&name, function);
        Ok(Value::Undefined)
    });
    let register = ctx.new_function("register", 2, |ctx, _, args| {
        let name = text(ctx, args, 0)?;
        if let Some(proto) = args.arg(1).as_object() {
            world(ctx).register(&name, proto.clone());
        }
        Ok(Value::Undefined)
    });
    faro.set(ctx, "hook", hook)?;
    faro.set(ctx, "register", register)?;
    // Cada archivo es una función que recibe `faro`: así no deja nada en el objeto global salvo lo que quiera.
    static WRAPPED: LazyLock<Vec<(&str, String)>> = LazyLock::new(|| {
        PRELUDE.map(|(name, source)| (name, format!("(function (faro) {{'use strict';{source}\n}})"))).into()
    });
    for (name, source) in WRAPPED.iter() {
        let function = ctx.run_shared(&Script { source, name, first_line: 1 })?;
        let function = ctx.callable(&function)?;
        function.call(ctx, &Value::Undefined, &[faro.clone().into()])?;
    }
    Ok(())
}
