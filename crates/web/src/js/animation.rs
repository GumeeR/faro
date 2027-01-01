//! Las animaciones de cara a los guiones: lo que hay que hacer en cada fotograma y las funciones sueltas que usa `prelude/animation.js`.

use std::sync::Arc;

use faro_css::values::{AnimationComposition, AnimationDirection, AnimationFillMode, Easing, ToCss};
use faro_css::{DeclarationBlock, Keyframe, Keyframes, PseudoElement};
use faro_dom::NodeId;
use faro_js::{Args, Context, JsResult, NativeData, NativeFn, Object, Value};

use super::style::css_name;
use super::world::{World, world};
use super::{as_node, text_or_null};
use crate::animation::{Frames, Handle, NoticeKind, Owner, PlayState, Refusal, Timing};

faro_js::no_trace!(Handle);

impl NativeData for Handle {
    fn class_name(&self) -> &'static str {
        "Object"
    }
}

/// Lleva el reloj de las animaciones a esa hora, en milisegundos, y cuenta lo que haya pasado. Va antes de `requestAnimationFrame` (HTML §8.1.7.3).
pub(super) fn run_step(ctx: &mut Context, world: &World, now: f64) {
    let step = world.core.borrow_mut().step(now);
    tell(ctx, world, &step.watched);
    if step.notices.is_empty() {
        return;
    }
    for notice in step.notices {
        let args = match notice.kind {
            NoticeKind::Event { event, place: (node, pseudo), name, elapsed } => {
                let target = world.object(ctx, node);
                let pseudo = pseudo.as_ref().map_or(String::new(), pseudo_text);
                vec![event.into(), target.into(), Value::from(&*name), elapsed.into(), pseudo.into()]
            }
            NoticeKind::Playback { event, id, time } => vec![event.into(), id.into(), number_or_null(time)],
        };
        world.run(ctx, |ctx| world.hook(ctx, "motionEvent", &args));
    }
    // Las que ya no hacen nada solo viven mientras la página las tenga cogidas.
    let idle = world.core.borrow().animations.idle();
    if !idle.is_empty() {
        let idle = ids(ctx, &idle);
        world.run(ctx, |ctx| world.hook(ctx, "motionIdle", &[idle]));
    }
}

/// Lo que ha empezado al preparar un fotograma cuenta desde él.
pub(crate) fn get_ready(ctx: &mut Context) {
    let world = world(ctx);
    let watched = world.core.borrow_mut().animations.get_ready();
    tell(ctx, &world, &watched);
}

/// Cumple las promesas de unas animaciones.
fn tell(ctx: &mut Context, world: &World, watched: &[u32]) {
    if !watched.is_empty() {
        let list = ids(ctx, watched);
        world.run(ctx, |ctx| world.hook(ctx, "motionStep", &[list]));
    }
}

fn ids(ctx: &mut Context, list: &[u32]) -> Value {
    let list = list.iter().map(|id| Value::from(*id)).collect();
    ctx.new_array(list).into()
}

fn number_or_null(value: Option<f64>) -> Value {
    value.map_or(Value::Null, Value::from)
}

fn pseudo_text(pseudo: &PseudoElement) -> String {
    format!("::{}", pseudo.name())
}

fn handle(args: &[Value]) -> u32 {
    args.arg(0).as_object().and_then(Object::data::<Handle>).map_or(0, |handle| handle.id)
}

/// Un número, o `None` si es `null`.
fn optional_number(ctx: &mut Context, value: &Value) -> JsResult<Option<f64>> {
    if value.is_nullish() { Ok(None) } else { value.to_number(ctx).map(Some) }
}

fn list(ctx: &mut Context, value: &Value) -> JsResult<Vec<Value>> {
    ctx.list_from_iterable(value)
}

/// Los tiempos, en el orden en el que los escribe [`timing_list`].
fn timing_arg(ctx: &mut Context, value: &Value) -> JsResult<Timing> {
    let parts = list(ctx, value)?;
    let mut numbers = [0.0; 5];
    for (i, number) in numbers.iter_mut().enumerate() {
        *number = parts.arg(i).to_number(ctx)?;
    }
    let [delay, end_delay, iteration_start, iterations, duration] = numbers;
    let mut words = [String::new(), String::new(), String::new()];
    for (i, word) in words.iter_mut().enumerate() {
        *word = parts.arg(5 + i).to_std_string(ctx)?;
    }
    let [direction, fill, easing] = words;
    Ok(Timing {
        delay,
        end_delay,
        iteration_start,
        iterations,
        duration,
        direction: AnimationDirection::from_keyword(&direction).unwrap_or(AnimationDirection::Normal),
        fill: AnimationFillMode::from_keyword(&fill).unwrap_or(AnimationFillMode::None),
        easing: Easing::from_text(&easing).unwrap_or(Easing::LINEAR),
    })
}

fn timing_list(ctx: &mut Context, timing: &Timing) -> Value {
    let mut out: Vec<Value> =
        [timing.delay, timing.end_delay, timing.iteration_start, timing.iterations, timing.duration]
            .into_iter()
            .map(Value::from)
            .collect();
    let words = [timing.direction.to_css_string(), timing.fill.to_css_string(), timing.easing.to_css_string()];
    out.extend(words.map(Value::from));
    ctx.new_array(out).into()
}

/// Los fotogramas de un guion: `[momento, ritmo, composición o nada, [[propiedad, valor], …]]` cada uno.
fn frames_arg(ctx: &mut Context, value: &Value) -> JsResult<Option<Frames>> {
    let frames = list(ctx, value)?;
    let cx = world(ctx).core.borrow().style_context();
    let mut out: Vec<Keyframe> = Vec::with_capacity(frames.len());
    for frame in &frames {
        let parts = list(ctx, frame)?;
        let offset = parts.arg(0).to_number(ctx)? as f32;
        let mut block = DeclarationBlock::default();
        let mut properties = Vec::new();
        for pair in list(ctx, parts.arg(3))? {
            let pair = list(ctx, &pair)?;
            properties.push((pair.arg(0).to_std_string(ctx)?, pair.arg(1).to_std_string(ctx)?));
        }
        // Una abreviada no pisa a las suyas aunque vaya después (Web Animations 1 §5.3).
        properties.sort_by_cached_key(|(name, _)| {
            let longhands = cx_longhands(name, &cx);
            (std::cmp::Reverse(longhands), name.clone())
        });
        for (name, value) in &properties {
            block.set_property(name, value, false, &cx);
        }
        if block.is_empty() {
            continue;
        }
        for (name, i) in [("animation-timing-function", 1), ("animation-composition", 2)] {
            if !parts.arg(i).is_nullish() {
                let value = parts.arg(i).to_std_string(ctx)?;
                block.set_property(name, &value, false, &cx);
            }
        }
        out.push(Keyframe { offset, declarations: Arc::new(block) });
    }
    spread_repeated(&mut out);
    Ok((!out.is_empty()).then(|| Frames::of_script(Keyframes(out))))
}

/// Cuántas propiedades fija un nombre.
fn cx_longhands(name: &str, cx: &faro_css::ParseContext) -> usize {
    let mut block = DeclarationBlock::default();
    block.set_property(name, "initial", false, cx);
    block.len()
}

/// Varios fotogramas en el mismo momento son un salto. Para el motor solo vale el último de cada momento, así que se separan lo mínimo.
fn spread_repeated(frames: &mut [Keyframe]) {
    for i in (1..frames.len()).rev() {
        // En el principio no hay antes que valga, y se queda el último.
        if frames[i - 1].offset >= frames[i].offset && frames[i].offset > 0.0 {
            frames[i - 1].offset = frames[i].offset.next_down();
        }
    }
}

/// Lo que se fija en cada fotograma de una regla, como lo enseña `getKeyframes()`.
fn frames_list(ctx: &mut Context, frames: &Frames) -> Value {
    let mut out: Vec<Value> = Vec::new();
    for frame in &frames.list.0 {
        let block = &frame.declarations;
        let (mut easing, mut composition) = (frames.easing.to_css_string(), None);
        let mut pairs = Vec::new();
        for name in (0..block.len()).filter_map(|i| block.item(i)) {
            let value = block.property_value(name);
            match name {
                "animation-timing-function" => easing = value,
                "animation-composition" => composition = Some(value),
                _ => pairs.push(ctx.new_array(vec![name.into(), value.into()]).into()),
            }
        }
        let pairs = ctx.new_array(pairs);
        let parts = vec![f64::from(frame.offset).into(), easing.into(), text_or_null(composition), pairs.into()];
        out.push(ctx.new_array(parts).into());
    }
    ctx.new_array(out).into()
}

fn refusal(reason: Refusal) -> (&'static str, &'static str) {
    match reason {
        Refusal::NoTime => ("TypeError", "currentTime may not be changed from resolved to unresolved"),
        Refusal::EndlessFinish => ("InvalidStateError", "Cannot finish Animation with an infinite target effect end."),
        Refusal::StillFinish => ("InvalidStateError", "Cannot finish Animation with a playbackRate of 0."),
        Refusal::EndlessReverse => {
            ("InvalidStateError", "Cannot play reversed Animation with infinite target effect end.")
        }
        Refusal::NoTimeline => ("InvalidStateError", "Cannot reverse an animation with no active timeline"),
    }
}

/// Una animación con los estilos al día si depende de ellos: lo que diga una regla que se acaba de cambiar ya cuenta.
fn refresh(world: &World, id: u32) {
    let mut core = world.core.borrow_mut();
    if core.animations.get(id).is_some_and(|animation| animation.owner != Owner::Script) {
        core.current_animations();
    } else {
        core.look_at_clock();
    }
}

fn hold(ctx: &mut Context, world: &World, id: u32) -> Value {
    let handle = world.core.borrow_mut().animations.hold(id);
    let Some(handle) = handle else { return Value::Null };
    let proto = ctx.new_object();
    ctx.new_object_with(&proto, handle).into()
}

pub(super) const ANIMATION: &[(&str, NativeFn)] = &[
    ("motionNow", |ctx, _, _| {
        let world = world(ctx);
        let mut core = world.core.borrow_mut();
        core.look_at_clock();
        Ok(core.animations.now.into())
    }),
    ("motionCreate", |ctx, _, _| {
        let world = world(ctx);
        let id = world.core.borrow_mut().animations.create();
        let handle = hold(ctx, &world, id);
        Ok(ctx.new_array(vec![id.into(), handle]).into())
    }),
    ("motionHold", |ctx, _, args| {
        // [qué es, asidero] de una que ya existe.
        let id = args.arg(0).to_uint32(ctx)?;
        let world = world(ctx);
        let kind = world.core.borrow().animations.get(id).map(|animation| match animation.owner {
            Owner::Script => "Animation",
            Owner::Rule(_) => "CSSAnimation",
            Owner::Transition(_) => "CSSTransition",
        });
        let Some(kind) = kind else { return Ok(Value::Null) };
        let handle = hold(ctx, &world, id);
        Ok(ctx.new_array(vec![kind.into(), handle]).into())
    }),
    ("motionPlace", |ctx, _, args| {
        // (asidero, elemento o nada, pseudoelemento o nada)
        let pseudo = if args.arg(2).is_nullish() { String::new() } else { args.arg(2).to_std_string(ctx)? };
        let pseudo = PseudoElement::from_name(pseudo.trim_start_matches(':'));
        let place = as_node(ctx, args.arg(1)).map(|node| (node, pseudo));
        world(ctx).core.borrow_mut().animations.set_place(handle(args), place);
        Ok(Value::Undefined)
    }),
    ("motionTiming", |ctx, _, args| {
        let timing = timing_arg(ctx, args.arg(1))?;
        world(ctx).core.borrow_mut().animations.set_timing(handle(args), timing);
        Ok(Value::Undefined)
    }),
    ("motionFrames", |ctx, _, args| {
        // (asidero, fotogramas, composición)
        let frames = frames_arg(ctx, args.arg(1))?;
        let composition = AnimationComposition::from_keyword(&args.arg(2).to_std_string(ctx)?);
        let world = world(ctx);
        let animations = &mut world.core.borrow_mut().animations;
        animations.set_frames(handle(args), frames);
        animations.change(handle(args), |a, _| a.composition = composition.unwrap_or(AnimationComposition::Replace));
        Ok(Value::Undefined)
    }),
    ("motionDo", |ctx, _, args| {
        // (asidero, qué, valor). Devuelve el nombre y el texto del error, si lo hay.
        let (id, what) = (handle(args), args.arg(1).to_std_string(ctx)?);
        let value = if what == "timeline" || what == "persist" { None } else { optional_number(ctx, args.arg(2))? };
        let flag = args.arg(2).to_boolean();
        let world = world(ctx);
        refresh(&world, id);
        let mut core = world.core.borrow_mut();
        let animations = &mut core.animations;
        let mut is_over = false;
        let result = animations.change(id, |animation, now| {
            let end = animation.timing.end();
            let playback = &mut animation.playback;
            match what.as_str() {
                "play" => playback.play(now, end, true)?,
                "pause" => playback.pause(now, end)?,
                "reverse" => playback.reverse(now, end)?,
                "finish" => is_over = playback.finish(now, end)?,
                "time" => playback.set_time(now, end, value)?,
                "start" => playback.set_start(now, end, value),
                "rate" => playback.set_rate(now, end, value.unwrap_or(1.0)),
                "change" => playback.change_rate(now, end, value.unwrap_or(1.0))?,
                "timeline" => playback.has_timeline = flag,
                "persist" => (animation.persists, animation.is_replaced) = (true, false),
                _ => {}
            }
            animation.has_own_state |= matches!(what.as_str(), "play" | "pause" | "reverse" | "finish" | "start");
            Ok(())
        });
        if what == "cancel" {
            animations.cancel(id, true);
        }
        if is_over {
            animations.note_over(id);
        }
        drop(core);
        let Some(Err(reason)) = result else { return Ok(Value::Undefined) };
        let (name, message) = refusal(reason);
        Ok(ctx.new_array(vec![name.into(), message.into()]).into())
    }),
    ("motionConclude", |ctx, _, args| {
        let id = handle(args);
        let world = world(ctx);
        let animations = &mut world.core.borrow_mut().animations;
        let is_over = animations.change(id, |a, now| a.playback.conclude(now, a.timing.end())).unwrap_or(false);
        if is_over {
            animations.note_over(id);
        }
        Ok(is_over.into())
    }),
    ("motionState", |ctx, _, args| {
        // [instante, hora de inicio, velocidad, estado, pendiente, promesas `ready` y `finished`, sustituida]
        let world = world(ctx);
        refresh(&world, handle(args));
        let parts = {
            let core = world.core.borrow();
            let Some(animation) = core.animations.get(handle(args)) else { return Ok(Value::Null) };
            let (now, playback) = (core.animations.now, &animation.playback);
            let state = match animation.state(now) {
                PlayState::Idle => "idle",
                PlayState::Running => "running",
                PlayState::Paused => "paused",
                PlayState::Finished => "finished",
            };
            vec![
                number_or_null(playback.time(now)),
                number_or_null(playback.start_time()),
                playback.rate().into(),
                state.into(),
                playback.is_pending().into(),
                playback.ready.turn.into(),
                playback.ready.is_kept.into(),
                playback.finished.turn.into(),
                playback.finished.is_kept.into(),
                animation.is_replaced.into(),
            ]
        };
        Ok(ctx.new_array(parts).into())
    }),
    ("motionMoment", |ctx, _, args| {
        // [avance, repetición, lo que dura en marcha, final]
        let world = world(ctx);
        refresh(&world, handle(args));
        let parts = {
            let core = world.core.borrow();
            let Some(animation) = core.animations.get(handle(args)) else { return Ok(Value::Null) };
            let moment = animation.moment(core.animations.now);
            [moment.progress, moment.iteration, Some(animation.timing.active_duration()), Some(animation.timing.end())]
        };
        Ok(ctx.new_array(parts.map(number_or_null).to_vec()).into())
    }),
    ("timingEnds", |ctx, _, args| {
        // Lo que dura en marcha y el final de unos tiempos que no son de ninguna animación.
        let timing = timing_arg(ctx, args.arg(0))?;
        Ok(ctx.new_array(vec![timing.active_duration().into(), timing.end().into()]).into())
    }),
    ("motionAbout", |ctx, _, args| {
        // [nombre, elemento, pseudoelemento, tiempos, fotogramas, composición] de una que viene de las reglas.
        let id = handle(args);
        let world = world(ctx);
        refresh(&world, id);
        let found = {
            let core = world.core.borrow();
            core.animations.get(id).map(|a| {
                let name = match &a.owner {
                    Owner::Script => String::new(),
                    Owner::Rule(name) | Owner::Transition(name) => name.to_string(),
                };
                let frames = a.frames.clone();
                (name, a.place.clone(), a.timing.clone(), frames, a.composition, core.animations.transition_ends(id))
            })
        };
        let Some((name, place, timing, frames, composition, ends)) = found else { return Ok(Value::Null) };
        let (node, pseudo) = place.map_or((None, None), |(node, pseudo)| (Some(node), pseudo));
        let frames = match (frames, ends) {
            (Some(frames), _) => frames_list(ctx, &frames),
            (None, Some(ends)) => {
                let mut out = Vec::new();
                for (offset, value) in [0.0, 1.0].into_iter().zip(ends) {
                    let pair = ctx.new_array(vec![name.as_str().into(), value.into()]).into();
                    let pairs = ctx.new_array(vec![pair]).into();
                    out.push(ctx.new_array(vec![Value::from(offset), "linear".into(), Value::Null, pairs]).into());
                }
                ctx.new_array(out).into()
            }
            _ => ctx.new_array(Vec::new()).into(),
        };
        let node = world.object_or_null(ctx, node);
        let timing = timing_list(ctx, &timing);
        let pseudo = text_or_null(pseudo.as_ref().map(pseudo_text));
        let composition = composition.to_css_string().into();
        Ok(ctx.new_array(vec![name.into(), node, pseudo, timing, frames, composition]).into())
    }),
    ("motionNames", |ctx, _, args| {
        let world = world(ctx);
        let names = {
            let mut core = world.core.borrow_mut();
            core.current_animations().names(handle(args))
        };
        let names = names.into_iter().map(Value::from).collect();
        Ok(ctx.new_array(names).into())
    }),
    ("motionList", |ctx, _, args| {
        // (nodo o nada si es todo el documento, también lo de dentro, solo ese pseudoelemento)
        let (top, is_deep) = (as_node(ctx, args.arg(0)), args.arg(1).to_boolean());
        let pseudo = if args.arg(2).is_nullish() { String::new() } else { args.arg(2).to_std_string(ctx)? };
        let pseudo = PseudoElement::from_name(pseudo.trim_start_matches(':'));
        let world = world(ctx);
        let found = {
            let mut core = world.core.borrow_mut();
            core.current_animations();
            let document = &core.document;
            let is_inside = |node: NodeId| match top {
                // Fuera del documento no se dibuja nada, y Chromium tampoco las da.
                _ if !document.is_connected(node) => false,
                None => true,
                Some(top) if is_deep => document.inclusive_ancestors(node).any(|n| n == top),
                Some(top) => node == top,
            };
            core.animations
                .list(document, |(node, own)| is_inside(*node) && (is_deep || top.is_none() || *own == pseudo))
        };
        Ok(ids(ctx, &found))
    }),
    ("easingText", |ctx, _, args| {
        // Cómo se escribe un ritmo, o `null` si no se entiende.
        let text = args.arg(0).to_std_string(ctx)?;
        Ok(text_or_null(Easing::from_text(&text).map(|easing| easing.to_css_string())))
    }),
    ("keyframeValue", |ctx, _, args| {
        // [nombre en CSS, valor] de una propiedad de un fotograma, o `null` si no la conoce nadie. El valor es `null` si no vale.
        let name = args.arg(0).to_std_string(ctx)?;
        let name = if name.starts_with("--") { Some(name) } else { css_name(&name) };
        let Some(name) = name else { return Ok(Value::Null) };
        let value = args.arg(1).to_std_string(ctx)?;
        let mut block = DeclarationBlock::default();
        let cx = world(ctx).core.borrow().style_context();
        let text = block.set_property(&name, &value, false, &cx).then(|| block.property_value(&name));
        Ok(ctx.new_array(vec![name.into(), text_or_null(text)]).into())
    }),
];
