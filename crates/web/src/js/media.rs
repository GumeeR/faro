//! `<video>` y `<audio>`: lo que la parte de JavaScript pide a los reproductores, y cómo se entera de lo que les pasa.

use faro_base::Point;
use faro_dom::{Document, NodeId, names};
use faro_js::{Args, Context, JsResult, NativeFn, Value};
use faro_media::{Codec, SECOND, Time};
use faro_paint::{MediaBar, MediaPart};
use faro_url::Url;

use super::as_node;
use super::world::{World, world};
use crate::frames::may_open;
use crate::network::{Order, Purpose, read_local};
use crate::player::{AUDIO, Download, Feed, News, Placing, Player, Refusal, VIDEO};

/// Cuántos reproductores puede tener un documento. Cada uno es un hilo, y el chip no da para muchos más a la vez.
const MAX_PLAYERS: usize = 24;

/// Cuántas noticias se cuentan seguidas antes de dejar que se dibuje.
const MAX_NEWS: usize = 64;

fn seconds(time: Time) -> f64 {
    time as f64 / SECOND as f64
}

fn time(seconds: f64) -> Time {
    // Más de un siglo no tiene sentido, y así las cuentas no se desbordan.
    (seconds.clamp(0.0, 4e9) * SECOND as f64).round() as Time
}

/// Cuenta al documento lo que haya pasado en sus reproductores.
pub(crate) fn tell_media(ctx: &mut Context, world: &World) {
    for _ in 0..MAX_NEWS {
        let Some((node, news)) = world.core.borrow_mut().next_media_news() else { return };
        let (kind, args): (&str, [Value; 2]) = match news {
            News::Frame => continue,
            News::Want(from) => {
                fetch(world, node, from);
                continue;
            }
            News::Metadata => ("metadata", [Value::Undefined, Value::Undefined]),
            News::Ready(ready) => ("ready", [u32::from(ready).into(), Value::Undefined]),
            News::Resized => ("size", [Value::Undefined, Value::Undefined]),
            News::Tick => ("tick", [Value::Undefined, Value::Undefined]),
            News::Seeked => ("seeked", [Value::Undefined, Value::Undefined]),
            News::Ended => ("ended", [Value::Undefined, Value::Undefined]),
            News::Progress => ("progress", [Value::Undefined, Value::Undefined]),
            News::Loaded => ("loaded", [Value::Undefined, Value::Undefined]),
            News::Failed(code, why) => ("failed", [u32::from(code).into(), why.into()]),
        };
        let [a, b] = args;
        let element = world.object(ctx, node).into();
        world.run(ctx, |ctx| world.hook(ctx, "media", &[element, kind.into(), a, b]).map(drop));
        if world.shift().is_over(|| world.core.borrow().has_media_news()) {
            return;
        }
    }
}

/// Pide el archivo de un reproductor desde una posición.
fn fetch(world: &World, node: NodeId, from: u64) {
    let mut core = world.core.borrow_mut();
    let Some(url) = core.players.get(&node).map(|media| media.url.clone()) else { return };
    let order = core.order(url, Purpose::Media);
    let Some(media) = core.players.get_mut(&node) else { return };
    let shared = media.player.shared().clone();
    let Some(download) = &mut media.player.download else { return };
    let sink = download.restart(&shared, from);
    // Pedir desde el principio con `Range` es como se averigua si el servidor sabe mandar solo una parte.
    let order = Order { headers: vec![("Range".to_owned(), format!("bytes={from}-"))], ..order };
    match world.place.tree.network.stream(order, sink) {
        Some(canceller) => download.set_canceller(canceller),
        None => shared.tell(News::Failed(4, "no hay conexión".to_owned())),
    }
}

fn is_media(document: &Document, node: NodeId) -> bool {
    document.is_html(node, &names::VIDEO) || document.is_html(node, &names::AUDIO)
}

/// Han metido nodos en el documento: los vídeos que haya, o los `<source>` de uno, pueden empezar a cargar.
pub(super) fn added(ctx: &mut Context, world: &World, tops: &[NodeId]) {
    let found: Vec<NodeId> = world.read(|d| {
        let all = tops.iter().flat_map(|top| d.inclusive_descendants(*top));
        let owner = |n: NodeId| match n {
            n if is_media(d, n) => Some(n),
            n if d.is_html(n, &names::SOURCE) || d.is_html(n, &names::TRACK) => {
                d.parent(n).filter(|parent| is_media(d, *parent))
            }
            _ => None,
        };
        all.filter_map(owner).collect()
    });
    call(ctx, world, "mediaAdded", &found);
}

/// Han quitado nodos: un vídeo fuera del documento se para.
pub(super) fn removed(ctx: &mut Context, world: &World, tops: &[NodeId]) {
    if world.core.borrow().players.is_empty() {
        return;
    }
    let found: Vec<NodeId> =
        world.read(|d| tops.iter().flat_map(|top| d.inclusive_descendants(*top)).filter(|n| is_media(d, *n)).collect());
    call(ctx, world, "mediaRemoved", &found);
}

/// Ha cambiado un atributo de uno.
pub(super) fn attribute_changed(ctx: &mut Context, world: &World, node: NodeId, name: &str) {
    if world.read(|d| is_media(d, node)) {
        match name {
            "src" => call(ctx, world, "mediaSource", &[node]),
            "autoplay" | "controls" => call(ctx, world, "mediaAdded", &[node]),
            _ => {}
        }
    }
}

fn call(ctx: &mut Context, world: &World, hook: &str, nodes: &[NodeId]) {
    for node in nodes {
        let element = world.object(ctx, *node).into();
        world.run(ctx, |ctx| world.hook(ctx, hook, &[element]));
    }
}

/// Lee algo de un reproductor, si lo hay.
fn ask(ctx: &Context, args: &[Value], read: impl FnOnce(&mut Player) -> Value) -> JsResult {
    let world = world(ctx);
    let Some(node) = as_node(ctx, args.arg(0)) else { return Ok(Value::Null) };
    let mut core = world.core.borrow_mut();
    Ok(core.players.get_mut(&node).map_or(Value::Null, |media| read(&mut media.player)))
}

/// El códec de un nombre de `codecs="…"` (RFC 6381). `None` si no se conoce.
fn codec(name: &str) -> Option<Codec> {
    let family = name.split('.').next().unwrap_or_default();
    Some(match family {
        "avc1" | "avc3" => Codec::H264,
        "hvc1" | "hev1" => Codec::Hevc,
        "vp9" | "vp09" => Codec::Vp9,
        "av01" => Codec::Av1,
        "opus" | "Opus" => Codec::Opus,
        "vorbis" => Codec::Vorbis,
        "flac" | "fLaC" => Codec::Flac,
        "mp3" => Codec::Mp3,
        "mp4a" => match name {
            "mp4a.69" | "mp4a.6B" | "mp4a.6b" | "mp4a.40.34" => Codec::Mp3,
            // Los perfiles de AAC que de verdad se usan: LC, SBR, PS y los que los combinan.
            "mp4a.40.2" | "mp4a.40.02" | "mp4a.40.5" | "mp4a.40.05" | "mp4a.40.29" | "mp4a.67" => Codec::Aac,
            _ => return None,
        },
        _ => return None,
    })
}

pub(super) const MEDIA: &[(&str, NativeFn)] = &[
    ("mediaOpen", |ctx, _, args| {
        // (elemento, dirección): si se ha podido empezar
        let world = world(ctx);
        let Some(node) = as_node(ctx, args.arg(0)) else { return Ok(false.into()) };
        let url = args.arg(1).to_std_string(ctx)?;
        let Ok(url) = Url::parse(&url) else { return Ok(false.into()) };
        let whole = match url.scheme() {
            "blob" => match super::frames::blob(ctx, &world, url.clone()) {
                Some(answer) => Some(answer.body),
                None => return Ok(false.into()),
            },
            "data" | "file" => {
                if !may_open(world.core.borrow().address(), &url) {
                    return Ok(false.into());
                }
                match read_local(&url) {
                    Ok(answer) => Some(answer.body),
                    Err(_) => return Ok(false.into()),
                }
            }
            _ => None,
        };
        let (wake, has_sound) = {
            let options = world.place.tree.options.borrow();
            (options.wake.clone(), options.has_sound)
        };
        {
            let mut core = world.core.borrow_mut();
            let is_new = !core.players.contains_key(&node);
            if is_new && core.players.len() >= MAX_PLAYERS {
                return Ok(false.into());
            }
            let mut player = Player::new(wake, has_sound);
            let download = Download::new();
            if let Some(bytes) = &whole {
                download.fill(player.shared(), bytes);
            }
            player.download = Some(download);
            player.shared().change(|state| state.is_hidden = world.is_hidden.get());
            core.open_player(node, player, url);
        }
        if whole.is_none() {
            fetch(&world, node, 0);
        }
        Ok(true.into())
    }),
    ("mediaFeed", |ctx, _, args| {
        // Uno al que le va a traer los datos la página: si se ha podido
        let world = world(ctx);
        let Some(node) = as_node(ctx, args.arg(0)) else { return Ok(false.into()) };
        let (wake, has_sound) = {
            let options = world.place.tree.options.borrow();
            (options.wake.clone(), options.has_sound)
        };
        let mut core = world.core.borrow_mut();
        if !core.players.contains_key(&node) && core.players.len() >= MAX_PLAYERS {
            return Ok(false.into());
        }
        let player = Player::new(wake, has_sound);
        let is_hidden = world.is_hidden.get();
        player.shared().change(|state| (state.is_held, state.is_hidden) = (true, is_hidden));
        let url = core.url.clone();
        core.open_player(node, player, url);
        Ok(true.into())
    }),
    ("feedAdd", |ctx, _, args| {
        // Otro `SourceBuffer`: su número
        ask(ctx, args, |player| {
            player.feeds.push(Feed::default());
            (player.feeds.len() as u32 - 1).into()
        })
    }),
    ("feedAppend", |ctx, _, args| {
        // (elemento, número, octetos, desplazamiento, desde, hasta, en secuencia): [error o null, hay cabecera, duración, final, desplazamiento]
        let index = args.arg(1).to_uint32(ctx)? as usize;
        let bytes = args.arg(2).to_js_string(ctx)?;
        let bytes: Vec<u8> = bytes.view().units().map(|unit| unit as u8).collect();
        let offset = (args.arg(3).to_number(ctx)?.clamp(-4e9, 4e9) * SECOND as f64).round() as Time;
        let window = time(args.arg(4).to_number(ctx)?)..time(args.arg(5).to_number(ctx)?);
        let placing = Placing { offset, window, is_sequence: args.arg(6).to_boolean() };
        let mut done = None;
        ask(ctx, args, |player| {
            let shared = player.shared().clone();
            done = player.feeds.get_mut(index).map(|feed| feed.append(&shared, &bytes, &placing));
            Value::Null
        })?;
        let list = match done {
            None => return Ok(Value::Null),
            Some(Ok(done)) => {
                if done.has_header
                    && let Some(node) = as_node(ctx, args.arg(0))
                {
                    world(ctx).core.borrow_mut().learn_media_size(node);
                }
                let duration = done.duration.map_or(Value::Null, |duration| seconds(duration).into());
                vec![
                    Value::Null,
                    done.has_header.into(),
                    duration,
                    seconds(done.end).into(),
                    seconds(done.offset).into(),
                ]
            }
            Some(Err(Refusal::Full)) => vec!["full".into()],
            Some(Err(Refusal::Broken(error))) => vec![error.to_string().into()],
        };
        Ok(ctx.new_array(list).into())
    }),
    ("feedChange", |ctx, _, args| {
        // (elemento, número, qué): «abort», «type» o «group»
        let (index, what) = (args.arg(1).to_uint32(ctx)? as usize, args.arg(2).to_std_string(ctx)?);
        ask(ctx, args, |player| {
            if let Some(feed) = player.feeds.get_mut(index) {
                match what.as_str() {
                    "type" => feed.change_type(),
                    "group" => feed.open_group(),
                    _ => feed.abort(),
                }
            }
            Value::Null
        })
    }),
    ("feedCut", |ctx, _, args| {
        // (elemento, número, desde, hasta)
        let index = args.arg(1).to_uint32(ctx)? as usize;
        let range = time(args.arg(2).to_number(ctx)?)..time(args.arg(3).to_number(ctx)?);
        ask(ctx, args, |player| {
            let lanes: Vec<usize> = player.feeds.get(index).map_or(Vec::new(), |feed| feed.lanes().collect());
            player.shared().change(|state| {
                for lane in lanes {
                    if let Some(lane) = &mut state.lanes[lane] {
                        lane.store.remove(range.clone());
                    }
                }
            });
            Value::Null
        })
    }),
    ("feedRanges", |ctx, _, args| {
        let index = args.arg(1).to_uint32(ctx)? as usize;
        let mut spans = Vec::new();
        ask(ctx, args, |player| {
            let lane = player.feeds.get(index).and_then(|feed| feed.lanes().next());
            let state = player.shared().lock();
            if let Some(lane) = lane.and_then(|lane| state.lanes[lane].as_ref()) {
                spans = lane.store.ranges().to_vec();
            }
            Value::Null
        })?;
        let list = spans.iter().flat_map(|s| [seconds(s.start.max(0)).into(), seconds(s.end).into()]).collect();
        Ok(ctx.new_array(list).into())
    }),
    ("feedState", |ctx, _, args| {
        // (elemento, duración, no va a llegar nada más, ya se sabe qué lleva)
        let duration = args.arg(1).to_number(ctx)?;
        let (is_complete, is_ready) = (args.arg(2).to_boolean(), args.arg(3).to_boolean());
        ask(ctx, args, |player| {
            player.shared().change(|state| {
                state.duration = duration.is_finite().then(|| time(duration));
                (state.is_complete, state.is_held) = (is_complete, !is_ready);
            });
            Value::Null
        })
    }),
    ("mediaClose", |ctx, _, args| {
        if let Some(node) = as_node(ctx, args.arg(0)) {
            world(ctx).core.borrow_mut().close_player(node);
        }
        Ok(Value::Undefined)
    }),
    ("mediaSet", |ctx, _, args| {
        // (elemento, en marcha, velocidad, volumen)
        let (is_playing, rate) = (args.arg(1).to_boolean(), args.arg(2).to_number(ctx)? as f32);
        let volume = args.arg(3).to_number(ctx)? as f32;
        ask(ctx, args, |player| {
            player.shared().change(|state| {
                state.set_playing(is_playing);
                (state.rate, state.volume) = (rate, volume);
            });
            Value::Undefined
        })
    }),
    ("mediaSeek", |ctx, _, args| {
        let at = time(args.arg(1).to_number(ctx)?);
        ask(ctx, args, |player| {
            player.seek(at);
            Value::Undefined
        })
    }),
    ("mediaTime", |ctx, _, args| ask(ctx, args, |player| seconds(player.shared().lock().now()).into())),
    ("mediaInfo", |ctx, _, args| {
        // [ancho, alto, duración, lleva imagen, lleva sonido]
        let mut found = None;
        ask(ctx, args, |player| {
            let state = player.shared().lock();
            let has = |index: usize| state.lanes[index].is_some();
            let size = player.size.or(state.size()).unwrap_or_default();
            found = Some((size, state.duration, has(VIDEO), has(AUDIO)));
            Value::Null
        })?;
        let Some(((width, height), duration, has_video, has_audio)) = found else { return Ok(Value::Null) };
        let duration = duration.map_or(f64::INFINITY, seconds);
        let list = vec![width.into(), height.into(), duration.into(), has_video.into(), has_audio.into()];
        Ok(ctx.new_array(list).into())
    }),
    ("mediaRanges", |ctx, _, args| {
        let mut spans = Vec::new();
        ask(ctx, args, |player| {
            spans = player.shared().lock().buffered();
            Value::Null
        })?;
        let list = spans.iter().flat_map(|span| [seconds(span.start).into(), seconds(span.end).into()]).collect();
        Ok(ctx.new_array(list).into())
    }),
    ("mediaBar", |ctx, _, args| {
        // (elemento, se ven los controles, parado, sin sonido, volumen, a pantalla completa o nada si no lleva el botón)
        let (is_shown, is_paused, is_muted) =
            (args.arg(1).to_boolean(), args.arg(2).to_boolean(), args.arg(3).to_boolean());
        let volume = args.arg(4).to_number(ctx)? as f32;
        let screen = Some(args.arg(5)).filter(|is_full| !is_full.is_nullish()).map(Value::to_boolean);
        let bar = is_shown.then(|| MediaBar { is_paused, is_muted, volume, screen, ..MediaBar::default() });
        if let Some(node) = as_node(ctx, args.arg(0)) {
            world(ctx).core.borrow_mut().set_media_bar(node, bar);
        }
        Ok(Value::Undefined)
    }),
    ("mediaCaption", |ctx, _, args| {
        // (elemento, lo que se lee encima)
        let text = args.arg(1).to_std_string(ctx)?;
        if let Some(node) = as_node(ctx, args.arg(0)) {
            world(ctx).core.borrow_mut().set_caption(node, text);
        }
        Ok(Value::Undefined)
    }),
    ("mediaHit", |ctx, _, args| {
        // (elemento, x, y): [qué parte de los controles hay ahí, por dónde de ella de 0 a 1], o null
        let at = Point::new(args.arg(1).to_number(ctx)? as f32, args.arg(2).to_number(ctx)? as f32);
        let Some(node) = as_node(ctx, args.arg(0)) else { return Ok(Value::Null) };
        let world = world(ctx);
        let found = world.core.borrow_mut().hit_media_bar(node, at);
        Ok(match found {
            Some((part, along)) => {
                let name = match part {
                    MediaPart::Play => "play",
                    MediaPart::Timeline => "timeline",
                    MediaPart::Mute => "mute",
                    MediaPart::Volume => "volume",
                    MediaPart::Screen => "screen",
                };
                ctx.new_array(vec![name.into(), f64::from(along).into()]).into()
            }
            None => Value::Null,
        })
    }),
    ("mediaAlong", |ctx, _, args| {
        // (elemento, parte, x): por dónde de esa parte cae, de 0 a 1, aunque se salga
        let part = if args.arg(1).to_std_string(ctx)? == "volume" { MediaPart::Volume } else { MediaPart::Timeline };
        let x = args.arg(2).to_number(ctx)? as f32;
        let Some(node) = as_node(ctx, args.arg(0)) else { return Ok(Value::Null) };
        let along = world(ctx).core.borrow_mut().along_media_bar(node, part, x);
        Ok(along.map_or(Value::Null, |along| f64::from(along).into()))
    }),
    ("mediaFrames", |ctx, _, args| {
        // [imágenes enseñadas o saltadas, saltadas]
        let mut counts = None;
        ask(ctx, args, |player| {
            let state = player.shared().lock();
            counts = Some((state.shown_frames + state.dropped_frames, state.dropped_frames));
            Value::Null
        })?;
        let Some((all, dropped)) = counts else { return Ok(Value::Null) };
        Ok(ctx.new_array(vec![all.into(), dropped.into()]).into())
    }),
    ("canDecode", |ctx, _, args| {
        let name = args.arg(0).to_std_string(ctx)?;
        Ok(codec(name.trim()).is_some_and(faro_codec::can_decode).into())
    }),
    ("wasActivated", |ctx, _, _| Ok(world(ctx).place.tree.was_activated().into())),
];

/// Un reproductor y de dónde sale lo que reproduce.
pub(crate) struct Media {
    pub player: Player,
    pub url: Url,
    /// Lo que va a medir el vídeo según su cabecera, desde que se le ha contado a la página.
    pub expected: Option<(u32, u32)>,
}

impl Media {
    /// Lo que mide el vídeo, si la página ya lo sabe. El reproductor lo averigua antes, en su hilo, y si se le preguntara a él podría cambiar a mitad de
    /// colocarla.
    pub fn size(&self) -> Option<(u32, u32)> {
        self.player.size.or(self.expected).filter(|(width, height)| *width > 0 && *height > 0)
    }
}
