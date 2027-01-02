//! El documento visto desde JavaScript.
//!
//! Está repartido en dos. Lo que se usa sin parar (el árbol, los atributos, las listas, los sucesos y los estilos) son clases de Rust. Lo demás está
//! escrito en JavaScript, en `prelude/`, sobre unas cuantas funciones sueltas que da el objeto `faro` ([`natives`]); esas páginas no lo ven.
//!
//! Lo que comparten todas las funciones es el [`World`]. Dentro lleva celdas, y hay una regla: **no se tiene nada prestado al llamar a JavaScript**, ni
//! al convertir un argumento, porque un `toString` puede ejecutar cualquier cosa.

mod adoption;
mod animation;
mod attr;
mod canvas;
mod event;
mod frames;
mod fullscreen;
mod held;
mod list;
mod listing;
mod live;
mod loose;
mod media;
mod mutation;
mod named;
mod natives;
mod node;
mod parcel;
mod ports;
mod proxy;
pub(crate) mod refresh;
mod script;
mod scrolls;
mod secret;
mod sights;
mod storage;
mod style;
mod target;
mod tokens;
mod wheel;
mod words;
mod workers;
mod world;

pub(crate) use animation::get_ready;
pub(crate) use frames::{find_frames, unload};
pub(crate) use live::tell_news;
pub(crate) use media::{Media, tell_media};
pub(crate) use mutation::{finish_images, finish_sheets, finish_uses};
pub(crate) use natives::fonts::finish_fonts;
pub(crate) use parcel::Parcel;
pub(crate) use ports::Hub;
pub(crate) use proxy::{attach_window, detach_window};
pub(crate) use script::{Loader, pump};
pub(crate) use scrolls::Hand;
pub(crate) use wheel::{may_stop_at, may_stop_somewhere, stoppers};
pub(crate) use workers::{deliver, get_ready as get_worker_ready, run_script as run_worker_script};
pub use world::{ConsoleLine, Navigation};
pub(crate) use world::{FRAME, Grid};
pub(crate) use world::{Setup, WebHost, World, world};

use faro_dom::{DomError, NodeId};
use faro_js::{Args, Context, JsResult, JsString, NativeData, StrView, Trace, Tracer, Value};
use std::borrow::Cow;

use self::target::Target;

/// Lo que puede gastar de la pila el JavaScript de un montón, y lo que puede ocupar.
pub(crate) const SCRIPT_STACK: usize = 64 << 20;
pub(crate) const SCRIPT_MEMORY: usize = 1 << 30;

/// Prepara un mundo: define las clases y ejecuta la parte escrita en JavaScript.
pub(crate) fn install(ctx: &mut Context) -> JsResult<()> {
    target::define(ctx);
    event::define(ctx);
    node::define(ctx);
    attr::define(ctx);
    list::define(ctx);
    storage::define(ctx);
    tokens::define(ctx);
    style::define(ctx);
    mutation::define(ctx);
    canvas::define(ctx);
    natives::install(ctx)
}

/// Estrena un mundo copiado de otro: le dice a la parte de JavaScript en qué documento está. Uno recién preparado ya lo sabe.
pub(crate) fn start_copy(ctx: &mut Context) -> JsResult<()> {
    world(ctx).hook(ctx, "start", &[]).map(drop)
}

/// Un error del DOM como excepción de JavaScript. `what` es lo que se intentaba, como `'appendChild' on 'Node'`.
fn throw(ctx: &mut Context, error: &DomError, what: &str) -> Value {
    exception(ctx, error.kind.name(), &format!("Failed to execute {what}: {}", error.message))
}

/// Una `DOMException` con ese nombre.
fn exception(ctx: &mut Context, name: &str, message: &str) -> Value {
    let message = Value::from(message);
    match world(ctx).hook(ctx, "exception", &[message, name.into()]) {
        Ok(error) => error,
        Err(error) => error,
    }
}

/// El nodo que hay dentro de un valor, si es uno del documento en cuyo mundo se está. Los números de otro documento no significan nada en este.
fn as_node(ctx: &Context, value: &Value) -> Option<NodeId> {
    let object = value.as_object()?;
    let node = object.data::<Target>()?.node()?;
    (object.home() == Some(ctx.realm().id())).then_some(node)
}

/// El nodo de `this`.
fn this_node(ctx: &mut Context, this: &Value) -> JsResult<NodeId> {
    as_node(ctx, this).ok_or_else(|| ctx.type_error("Illegal invocation"))
}

/// Un argumento que tiene que ser un nodo de este documento.
fn node_arg(ctx: &mut Context, args: &[Value], index: usize, what: &str) -> JsResult<NodeId> {
    as_node(ctx, args.arg(index)).ok_or_else(|| {
        ctx.type_error(format!("Failed to execute {what}: parameter {} is not of type 'Node'.", index + 1))
    })
}

/// Un argumento que tiene que ser un nodo y que se va a poner en este documento: si es de otro, se trae.
fn newcomer_arg(ctx: &mut Context, args: &[Value], index: usize, what: &str) -> JsResult<NodeId> {
    let own = args.arg(index).as_object().cloned();
    match own.and_then(|object| adoption::bring(ctx, &object)) {
        Some(node) => Ok(node),
        None => node_arg(ctx, args, index, what),
    }
}

/// Los elementos de una lista que viene de la parte de JavaScript, sin usar lo que la página haya cambiado en los arrays.
fn items(ctx: &mut Context, list: &Value) -> JsResult<Vec<Value>> {
    let Some(array) = list.as_object().filter(|object| object.is_array()) else { return ctx.list_from_iterable(list) };
    if let Some(items) = array.packed_elements() {
        return Ok(items);
    }
    let length = array.get(ctx, "length")?.to_uint32(ctx)?;
    (0..length).map(|index| array.get(ctx, index)).collect()
}

/// Falla si faltan argumentos.
fn require(ctx: &mut Context, args: &[Value], count: usize, what: &str) -> JsResult<()> {
    if args.len() >= count {
        return Ok(());
    }
    let plural = if count == 1 { "" } else { "s" };
    let message =
        format!("Failed to execute {what}: {count} argument{plural} required, but only {} present.", args.len());
    Err(ctx.type_error(message))
}

/// El contenido de una cadena, sin copiarlo si es ASCII, como casi todos los nombres.
fn as_text(text: &JsString) -> Cow<'_, str> {
    match text.view() {
        StrView::Latin1(bytes) if bytes.is_ascii() => String::from_utf8_lossy(bytes),
        _ => Cow::Owned(text.to_std_string()),
    }
}

/// Un texto, o `null`.
fn text_or_null(text: Option<impl AsRef<str>>) -> Value {
    text.map_or(Value::Null, |t| Value::from(t.as_ref()))
}

/// Un dato que solo guarda valores para que JavaScript no los pierda.
struct Holder(Vec<Value>);

impl Trace for Holder {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.0.iter().for_each(|v| v.trace(tracer));
    }
}

impl NativeData for Holder {
    fn class_name(&self) -> &'static str {
        "Object"
    }
}
