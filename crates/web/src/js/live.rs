//! WebSocket y `EventSource`: lo que la parte de JavaScript pide a las conexiones que siguen abiertas, y cómo le llega lo que traen.

use faro_http::Message;
use faro_js::{Args, Context, JsResult, JsString, NativeFn, Value};
use faro_url::Url;

use super::items;
use super::world::{World, world};
use crate::live::News;
use crate::network::{Policy, Purpose};

/// Cuántas noticias se cuentan seguidas antes de dejar que se dibuje.
const MAX_NEWS: usize = 256;

/// Cuenta al documento lo que haya llegado.
pub(crate) fn tell_news(ctx: &mut Context, world: &World) {
    for _ in 0..MAX_NEWS {
        let Some((id, news)) = world.live.next() else { return };
        world.run(ctx, |ctx| {
            let (kind, args): (&str, [Value; 3]) = match news {
                News::Opened(protocol) => ("open", [protocol.into(), Value::Undefined, Value::Undefined]),
                News::Text(text) => ("text", [text.into(), Value::Undefined, Value::Undefined]),
                News::Bytes(bytes) => {
                    ("bytes", [JsString::from_latin1(&bytes).into(), Value::Undefined, Value::Undefined])
                }
                News::Closed { code, reason, was_clean } => {
                    ("close", [u32::from(code).into(), reason.into(), was_clean.into()])
                }
                News::Streaming(origin) => ("streaming", [origin.into(), Value::Undefined, Value::Undefined]),
                News::Event(event) => ("event", [event.kind.into(), event.data.into(), event.id.into()]),
                News::Lost { can_retry, retry, why } => {
                    ("lost", [can_retry.into(), retry.map_or(Value::Null, |ms| (ms as f64).into()), why.into()])
                }
            };
            let [a, b, c] = args;
            world.hook(ctx, "news", &[id.into(), kind.into(), a, b, c]).map(drop)
        });
        if world.shift().is_over(|| world.live.has_news()) {
            return;
        }
    }
}

fn text(ctx: &mut Context, args: &[Value], index: usize) -> JsResult<String> {
    args.arg(index).to_std_string(ctx)
}

pub(super) const LIVE: &[(&str, NativeFn)] = &[
    ("openSocket", |ctx, _, args| {
        // (dirección, subprotocolos)
        let url = text(ctx, args, 0)?;
        let list = items(ctx, args.arg(1))?;
        let protocols = list.iter().map(|p| p.to_std_string(ctx)).collect::<JsResult<Vec<_>>>()?;
        let Ok(url) = Url::parse(&url) else { return Ok(0.into()) };
        let world = world(ctx);
        let order = world.core.borrow().order(url, Purpose::Fetch);
        Ok(world.live.open_socket(&*world.place.tree.network, order, protocols).into())
    }),
    ("sendText", |ctx, _, args| {
        let (id, text) = (args.arg(0).to_uint32(ctx)?, text(ctx, args, 1)?);
        Ok(world(ctx).live.send(id, Message::Text(text)).into())
    }),
    ("sendBytes", |ctx, _, args| {
        let (id, bytes) = (args.arg(0).to_uint32(ctx)?, args.arg(1).to_js_string(ctx)?);
        let bytes = bytes.view().units().map(|unit| unit as u8).collect();
        Ok(world(ctx).live.send(id, Message::Binary(bytes)).into())
    }),
    ("bufferedAmount", |ctx, _, args| {
        let id = args.arg(0).to_uint32(ctx)?;
        Ok((world(ctx).live.buffered_amount(id) as f64).into())
    }),
    ("closeSocket", |ctx, _, args| {
        // (número, código o nada, motivo)
        let id = args.arg(0).to_uint32(ctx)?;
        let code = if args.arg(1).is_nullish() { None } else { Some(args.arg(1).to_uint32(ctx)? as u16) };
        let reason = text(ctx, args, 2)?;
        world(ctx).live.close_socket(id, code, &reason);
        Ok(Value::Undefined)
    }),
    ("openStream", |ctx, _, args| {
        // (dirección, con cookies de otros orígenes, último identificador)
        let (url, last) = (text(ctx, args, 0)?, text(ctx, args, 2)?);
        let Ok(url) = Url::parse(&url) else { return Ok(0.into()) };
        let world = world(ctx);
        let mut order = world.core.borrow().order(url, Purpose::Stream);
        let credentials =
            if args.arg(1).to_boolean() { faro_http::Credentials::Include } else { faro_http::Credentials::SameOrigin };
        order.policy = Policy { credentials, cache: faro_http::CacheMode::NoStore, ..Policy::default() };
        order.headers.push(("Accept".to_owned(), "text/event-stream".to_owned()));
        if !last.is_empty() {
            // Una cabecera se escribe octeto a octeto, y aquí van los de UTF-8.
            order.headers.push(("Last-Event-ID".to_owned(), last.bytes().map(char::from).collect()));
        }
        Ok(world.live.open_stream(&*world.place.tree.network, order, last).into())
    }),
    ("forgetLive", |ctx, _, args| {
        let id = args.arg(0).to_uint32(ctx)?;
        world(ctx).live.forget(id);
        Ok(Value::Undefined)
    }),
];
