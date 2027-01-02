//! `CanvasRenderingContext2D`, `Path2D`, `CanvasGradient` y `CanvasPattern`. Va todo en Rust porque un juego hace miles de llamadas por fotograma.

mod image;
mod ink;
mod pen;
mod state;
mod text;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use faro_base::{Affine, Color, FillRule, Image, Path, PathCmd, Point, Rect};
use faro_css::ComputedStyle;
use faro_css::values::PathData;
use faro_dom::{Name, NodeId, names};
use faro_font::Direction;
use faro_gfx::{
    BlendMode, Canvas, Clip, Extend, Filter, Gradient, ImageOptions, Layer, LineCap, LineJoin, Paint, Pattern,
    Sampling, Shadow, Stop, Stroke, Surface,
};
use faro_js::{Args, Context, JsResult, JsString, NativeData, NativeFn, Object, Trace, Tracer, Value};
use faro_paint::Picture;
use faro_unicode::{BaseDirection, bidi_levels, visual_order};

use super::exception;
use super::held::Held;
use super::world::{World, world};
use crate::canvas::{CanvasFont, Sheet};
use crate::core::Core;
use image::*;
use ink::*;
use pen::*;
use state::*;
use text::*;

// ---------------------------------------------------------------------- pinturas

// ---------------------------------------------------------------------- trazados

// ---------------------------------------------------------------------- estado

// ---------------------------------------------------------------------- texto

// ---------------------------------------------------------------------- imágenes

/// Una propiedad con unas cuantas palabras posibles. Las demás no hacen nada.
macro_rules! word {
    ($builder:expr, $name:literal, [$($word:literal),+], |$s:ident| $place:expr) => {
        $builder.accessor(
            $name,
            |ctx, this, _| Ok(ctx.receiver::<Context2D>(this)?.read(|$s| $place).into()),
            |ctx, this, args| {
                let text = args.arg(0).to_std_string(ctx)?;
                let word = match &*text { $($word => $word,)+ _ => return Ok(Value::Undefined) };
                ctx.receiver::<Context2D>(this)?.change(|$s| $place = word);
                Ok(Value::Undefined)
            },
        )
    };
}

/// Una propiedad que es un número. Los que no cumplen la condición no hacen nada.
macro_rules! real {
    ($builder:expr, $name:literal, $valid:expr, |$s:ident| $place:expr) => {
        $builder.accessor(
            $name,
            |ctx, this, _| Ok(f64::from(ctx.receiver::<Context2D>(this)?.read(|$s| $place)).into()),
            |ctx, this, args| {
                let value = args.arg(0).to_number(ctx)? as f32;
                let is_valid: fn(f32) -> bool = $valid;
                if value.is_finite() && is_valid(value) {
                    ctx.receiver::<Context2D>(this)?.change(|$s| $place = value);
                }
                Ok(Value::Undefined)
            },
        )
    };
}

fn matrix_arg(ctx: &mut Context, args: &[Value]) -> JsResult<Option<Affine>> {
    if let Value::Object(o) = args.arg(0) {
        let mut m = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
        for (slot, name) in m.iter_mut().zip(["a", "b", "c", "d", "e", "f"]) {
            let value = o.get(ctx, name)?;
            if !value.is_undefined() {
                *slot = value.to_number(ctx)? as f32;
            }
        }
        let [a, b, c, d, e, f] = m;
        return Ok(m.iter().all(|v| v.is_finite()).then_some(Affine { a, b, c, d, e, f }));
    }
    if args.is_empty() {
        return Ok(Some(Affine::IDENTITY));
    }
    Ok(finite(ctx, args)?.map(|[a, b, c, d, e, f]| Affine { a, b, c, d, e, f }))
}

fn concat(ctx: &mut Context, this: &Value, m: Option<Affine>) -> JsResult {
    if let Some(m) = m {
        ctx.receiver::<Context2D>(this)?.change(|s| s.transform = s.transform.then_inner(&m));
    }
    Ok(Value::Undefined)
}

fn numbers(ctx: &mut Context, list: &[f32]) -> Value {
    let list = list.iter().map(|v| f64::from(*v).into()).collect();
    ctx.new_array(list).into()
}

/// Lo que se mira sin ir al mundo del primer argumento: si no es un contexto, el error es de quien lo usa.
pub(super) const CHECKS: &[(&str, NativeFn)] =
    &[("needContext", |ctx, _, args| ctx.receiver::<Context2D>(args.arg(0)).map(|_| Value::Undefined))];

/// Lo que mide un texto, para `measureText`: `(contexto, texto)`.
pub(super) fn measure(ctx: &mut Context, args: &[Value]) -> JsResult {
    // [ancho, izquierda, derecha, arriba, abajo, ascendente, descendente, em arriba, em abajo, base colgante, alfabética, ideográfica]
    let text = args.arg(1).to_std_string(ctx)?;
    let world = world(ctx);
    let context = ctx.receiver::<Context2D>(args.arg(0))?;
    let line = compose(&context, &world, &mut world.core.borrow_mut(), &text);
    let size = context.font(&mut world.core.borrow_mut()).request.size;
    let align = context.read(|s| shift(s.align, &line));
    let ink = line.path.bounds().unwrap_or_default();
    let em = size / (line.ascent + line.descent);
    let list = [
        line.width,
        align - ink.x,
        ink.x + ink.width - align,
        -ink.y - line.drop,
        ink.y + ink.height + line.drop,
        line.ascent - line.drop,
        line.descent + line.drop,
        line.ascent * em - line.drop,
        line.descent * em + line.drop,
        line.ascent * 0.8 - line.drop,
        -line.drop,
        -line.descent - line.drop,
    ];
    Ok(numbers(ctx, &list))
}

/// La transformación de un contexto.
pub(super) fn matrix(ctx: &mut Context, context: &Value) -> JsResult {
    let m = ctx.receiver::<Context2D>(context)?.read(|s| s.transform);
    Ok(numbers(ctx, &[m.a, m.b, m.c, m.d, m.e, m.f]))
}

/// Los píxeles de un contexto.
pub(super) fn sheet_of(ctx: &mut Context, context: &Value) -> JsResult<Rc<RefCell<Sheet>>> {
    let context = ctx.receiver::<Context2D>(context)?;
    context.fresh();
    Ok(context.sheet.clone())
}

/// Desde ahora hay que contar lo que se dibuje en él.
pub(super) fn link(ctx: &mut Context, context: &Value) -> JsResult<()> {
    ctx.receiver::<Context2D>(context)?.link.set(Link::Idle);
    Ok(())
}

/// `[ancho, alto, píxeles]`, como los da `getImageData`.
pub(super) fn pixels(ctx: &mut Context, context: &Value) -> JsResult {
    let context = ctx.receiver::<Context2D>(context)?;
    if context.link.get() == Link::Due {
        context.link.set(Link::Idle);
    }
    let sheet = context.sheet.borrow();
    let (width, height) = (sheet.surface().width(), sheet.surface().height());
    let image = sheet.surface().read(Rect::new(0, 0, width as i32, height as i32));
    let data = image.map_or_else(|| JsString::new(""), |image| JsString::from_latin1(image.data()));
    Ok(ctx.new_array(vec![width.into(), height.into(), data.into()]).into())
}

/// Cambia todo lo que hay dibujado, y las medidas.
pub(super) fn show(ctx: &mut Context, context: &Value, image: &Image) -> JsResult<()> {
    let context = ctx.receiver::<Context2D>(context)?;
    context.sheet.borrow_mut().show(image);
    context.changed(ctx);
    Ok(())
}

/// Se han escrito píxeles en un contexto sin dibujar con él.
pub(super) fn written(ctx: &mut Context, context: &Value) -> JsResult<()> {
    ctx.receiver::<Context2D>(context)?.changed(ctx);
    Ok(())
}

/// Crea el contexto de un lienzo. Quien llama se encarga de no pedirlo dos veces.
pub(super) fn open(ctx: &mut Context, node: NodeId, owner: Object) -> Value {
    let sheet = world(ctx).core.borrow_mut().canvas(node);
    let epoch = Cell::new(sheet.borrow().epoch);
    let element = Held::new(ctx, node);
    let (state, saved, pen) = (RefCell::default(), RefCell::default(), RefCell::default());
    let data = Context2D { element, owner, link: Cell::new(Link::None), sheet, epoch, state, saved, pen };
    ctx.new_instance(data).into()
}

pub(super) fn define(ctx: &mut Context) {
    let gradient = ctx
        .abstract_class::<CanvasGradient>("CanvasGradient")
        .method("addColorStop", 2, |ctx, this, args| {
            need(ctx, args, 2, "CanvasGradient", "addColorStop")?;
            let offset = args.arg(0).to_number(ctx)?;
            let text = args.arg(1).to_std_string(ctx)?;
            if !(0.0..=1.0).contains(&offset) {
                let message = format!("Failed to execute 'addColorStop' on 'CanvasGradient': The provided value ({offset}) is outside the range (0.0, 1.0).");
                return Err(exception(ctx, "IndexSizeError", &message));
            }
            let color = hex(&text).or_else(|| {
                let world = world(ctx);
                let mut core = world.core.borrow_mut();
                let fonts = core.fonts.clone();
                core.probe().color(&fonts, &Arc::new(ComputedStyle::initial().clone()), &text)
            });
            let Some(color) = color else {
                let message = format!("Failed to execute 'addColorStop' on 'CanvasGradient': The value provided ('{text}') could not be parsed as a color.");
                return Err(exception(ctx, "SyntaxError", &message));
            };
            let gradient = ctx.receiver::<CanvasGradient>(this)?;
            let mut stops = gradient.stops.borrow_mut();
            let offset = offset as f32;
            let at = stops.partition_point(|s| s.offset <= offset);
            stops.insert(at, Stop { offset, color });
            *gradient.ready.borrow_mut() = None;
            Ok(Value::Undefined)
        })
        .finish();
    let pattern = ctx
        .abstract_class::<CanvasPattern>("CanvasPattern")
        .method("setTransform", 0, |ctx, this, args| {
            if let Some(m) = matrix_arg(ctx, args)? {
                ctx.receiver::<CanvasPattern>(this)?.transform.set(m);
            }
            Ok(Value::Undefined)
        })
        .finish();
    let path = ctx.class::<Path2D>("Path2D", 0, |ctx, _, args| {
        let pen = match args.arg(0) {
            Value::Undefined => Pen::default(),
            Value::Object(o) if o.is::<Path2D>() => o.data::<Path2D>().expect("lo es").0.borrow().clone(),
            other => {
                let path = PathData::parse(&other.to_std_string(ctx)?).0.to_path();
                let start =
                    path.cmds().iter().rev().find_map(|c| if let PathCmd::MoveTo(p) = c { Some(*p) } else { None });
                Pen { path, start, ..Pen::default() }
            }
        };
        ctx.construct_instance(Path2D(RefCell::new(pen))).map(Value::from)
    });
    let path = path_methods!(path, Path2D)
        .method("addPath", 1, |ctx, this, args| {
            let m = matrix_arg(ctx, args.get(1..).unwrap_or(&[]))?;
            let other = ctx.receiver::<Path2D>(args.arg(0))?.0.borrow().clone();
            if let Some(m) = m {
                ctx.receiver::<Path2D>(this)?.pen(|pen| {
                    pen.path.extend(&other.path.transform(&m));
                    pen.start = other.start.map(|p| m.apply(p)).or(pen.start);
                });
            }
            Ok(Value::Undefined)
        })
        .finish();
    let class = context_class(ctx);
    let global = ctx.global();
    drop(
        ctx.define(&global)
            .value("CanvasGradient", gradient)
            .value("CanvasPattern", pattern)
            .value("Path2D", path)
            .value("CanvasRenderingContext2D", class),
    );
}

fn context_class(ctx: &mut Context) -> Object {
    let class = ctx.abstract_class::<Context2D>("CanvasRenderingContext2D");
    let class = path_methods!(class, Context2D)
        .method("beginPath", 0, |ctx, this, _| {
            let context = ctx.receiver::<Context2D>(this)?;
            context.fresh();
            *context.pen.borrow_mut() = Pen { space: context.state.borrow().transform, ..Pen::default() };
            Ok(Value::Undefined)
        })
        .method("save", 0, |ctx, this, _| {
            let context = ctx.receiver::<Context2D>(this)?;
            let state = context.read(State::clone);
            context.saved.borrow_mut().push(state);
            Ok(Value::Undefined)
        })
        .method("restore", 0, |ctx, this, _| {
            let context = ctx.receiver::<Context2D>(this)?;
            context.fresh();
            let state = context.saved.borrow_mut().pop();
            if let Some(state) = state {
                *context.state.borrow_mut() = state;
            }
            Ok(Value::Undefined)
        })
        .method("reset", 0, |ctx, this, _| {
            let context = ctx.receiver::<Context2D>(this)?;
            context.reset();
            context.sheet.borrow_mut().surface_mut().fill(Color::TRANSPARENT);
            context.changed(ctx);
            Ok(Value::Undefined)
        })
        .method("isContextLost", 0, |_, _, _| Ok(false.into()))
        // Transformación.
        .method("scale", 2, |ctx, this, args| {
            let m = finite(ctx, args)?.map(|[x, y]| Affine::scale(x, y));
            concat(ctx, this, m)
        })
        .method("rotate", 1, |ctx, this, args| {
            let m = finite(ctx, args)?.map(|[angle]| Affine::rotate(angle));
            concat(ctx, this, m)
        })
        .method("translate", 2, |ctx, this, args| {
            let m = finite(ctx, args)?.map(|[x, y]| Affine::translate(x, y));
            concat(ctx, this, m)
        })
        .method("transform", 6, |ctx, this, args| {
            need(ctx, args, 6, Context2D::NAME, "transform")?;
            let m = matrix_arg(ctx, args)?;
            concat(ctx, this, m)
        })
        .method("setTransform", 0, |ctx, this, args| {
            if let Some(m) = matrix_arg(ctx, args)? {
                ctx.receiver::<Context2D>(this)?.change(|s| s.transform = m);
            }
            Ok(Value::Undefined)
        })
        .method("resetTransform", 0, |ctx, this, _| {
            ctx.receiver::<Context2D>(this)?.change(|s| s.transform = Affine::IDENTITY);
            Ok(Value::Undefined)
        })
        // Rectángulos.
        .method("fillRect", 4, |ctx, this, args| {
            need(ctx, args, 4, Context2D::NAME, "fillRect")?;
            if let Some([x, y, w, h]) = finite(ctx, args)? {
                let area = Rect::new(x.min(x + w), y.min(y + h), w.abs(), h.abs());
                ctx.receiver::<Context2D>(this)?.draw(ctx, |canvas, state| {
                    state.fill.with(state.sampling(), |paint| canvas.fill_rect(area, paint));
                });
            }
            Ok(Value::Undefined)
        })
        .method("strokeRect", 4, |ctx, this, args| {
            need(ctx, args, 4, Context2D::NAME, "strokeRect")?;
            if let Some(numbers) = finite(ctx, args)? {
                ctx.receiver::<Context2D>(this)?.draw(ctx, |canvas, state| {
                    let mut pen = Pen::default();
                    pen.rect(numbers);
                    state.stroke.with(state.sampling(), |paint| canvas.stroke_path(&pen.path, &state.line, paint));
                });
            }
            Ok(Value::Undefined)
        })
        .method("clearRect", 4, |ctx, this, args| {
            need(ctx, args, 4, Context2D::NAME, "clearRect")?;
            if let Some([x, y, w, h]) = finite(ctx, args)? {
                let context = ctx.receiver::<Context2D>(this)?;
                context.fresh();
                {
                    let state = context.state.borrow();
                    let mut sheet = context.sheet.borrow_mut();
                    let mut canvas = Canvas::new(sheet.surface_mut());
                    if let Some(clip) = &state.clip {
                        canvas.set_clip(clip.clone());
                    }
                    canvas.set_transform(state.transform);
                    canvas.clear_rect(Rect::new(x.min(x + w), y.min(y + h), w.abs(), h.abs()));
                }
                context.changed(ctx);
            }
            Ok(Value::Undefined)
        })
        // Trazados.
        .method("fill", 0, |ctx, this, args| {
            let (path, rule) = path_and_rule(ctx, args, "fill")?;
            let context = ctx.receiver::<Context2D>(this)?;
            context.with_path(path.as_ref(), |path| {
                context.draw(ctx, |canvas, state| {
                    state.fill.with(state.sampling(), |paint| canvas.fill_path(path, rule, paint));
                });
            });
            Ok(Value::Undefined)
        })
        .method("stroke", 0, |ctx, this, args| {
            let (path, _) = path_and_rule(ctx, &args[..args.len().min(1)], "stroke")?;
            let context = ctx.receiver::<Context2D>(this)?;
            context.with_path(path.as_ref(), |path| {
                context.draw(ctx, |canvas, state| {
                    state.stroke.with(state.sampling(), |paint| canvas.stroke_path(path, &state.line, paint));
                });
            });
            Ok(Value::Undefined)
        })
        .method("clip", 0, |ctx, this, args| {
            let (path, rule) = path_and_rule(ctx, args, "clip")?;
            let context = ctx.receiver::<Context2D>(this)?;
            context.with_path(path.as_ref(), |path| {
                let mut state = context.state.borrow_mut();
                let mut sheet = context.sheet.borrow_mut();
                let mut canvas = Canvas::new(sheet.surface_mut());
                if let Some(clip) = &state.clip {
                    canvas.set_clip(clip.clone());
                }
                canvas.set_transform(state.transform);
                canvas.clip_path(path, rule);
                state.clip = Some(canvas.clip());
            });
            Ok(Value::Undefined)
        })
        .method("isPointInPath", 2, |ctx, this, args| {
            let skip = usize::from(matches!(args.first(), Some(Value::Object(o)) if o.is::<Path2D>()));
            let point = finite(ctx, &args[skip.min(args.len())..])?;
            let rule = args.get(skip + 2..).unwrap_or(&[]);
            let (_, rule) = path_and_rule(ctx, rule, "isPointInPath")?;
            let path = args.first().and_then(|a| if let Value::Object(o) = a { Some(o.clone()) } else { None });
            let context = ctx.receiver::<Context2D>(this)?;
            let Some([x, y]) = point else { return Ok(false.into()) };
            let Some(back) = context.read(|s| s.transform.invert()) else { return Ok(false.into()) };
            let inside = context.with_path(path.as_ref(), |path| path.contains(back.apply(Point::new(x, y)), rule));
            Ok(inside.into())
        })
        .method("isPointInStroke", 2, |ctx, this, args| {
            let skip = usize::from(matches!(args.first(), Some(Value::Object(o)) if o.is::<Path2D>()));
            let point = finite(ctx, &args[skip.min(args.len())..])?;
            let path = args.first().and_then(|a| if let Value::Object(o) = a { Some(o.clone()) } else { None });
            let context = ctx.receiver::<Context2D>(this)?;
            let Some([x, y]) = point else { return Ok(false.into()) };
            let (line, m) = context.read(|s| (s.line.clone(), s.transform));
            let inside = context.with_path(path.as_ref(), |path| line.contains(path, &m, Point::new(x, y)));
            Ok(inside.into())
        })
        .method("drawFocusIfNeeded", 1, |_, _, _| Ok(Value::Undefined))
        .method("setLineDash", 1, |ctx, this, args| {
            let list = ctx.list_from_iterable(args.arg(0))?;
            let mut dash = Vec::new();
            for item in &list {
                dash.push(item.to_number(ctx)? as f32);
            }
            if dash.iter().all(|v| v.is_finite() && *v >= 0.0) {
                if dash.len() % 2 == 1 {
                    dash.extend_from_within(..);
                }
                ctx.receiver::<Context2D>(this)?.change(|s| s.line.dash = dash);
            }
            Ok(Value::Undefined)
        })
        .method("getLineDash", 0, |ctx, this, _| {
            let dash = ctx.receiver::<Context2D>(this)?.read(|s| s.line.dash.clone());
            Ok(numbers(ctx, &dash))
        })
        // Pinturas.
        .method("createLinearGradient", 4, |ctx, _, args| {
            need(ctx, args, 4, Context2D::NAME, "createLinearGradient")?;
            let [x0, y0, x1, y1] = all_finite(ctx, args, "createLinearGradient")?;
            Ok(gradient(ctx, GradientKind::Linear(Point::new(x0, y0), Point::new(x1, y1))))
        })
        .method("createRadialGradient", 6, |ctx, _, args| {
            need(ctx, args, 6, Context2D::NAME, "createRadialGradient")?;
            let [x0, y0, r0, x1, y1, r1] = all_finite(ctx, args, "createRadialGradient")?;
            negative(ctx, r0, "r0", "createRadialGradient", Context2D::NAME)?;
            negative(ctx, r1, "r1", "createRadialGradient", Context2D::NAME)?;
            Ok(gradient(ctx, GradientKind::Radial(Point::new(x0, y0), r0, Point::new(x1, y1), r1)))
        })
        .method("createConicGradient", 3, |ctx, _, args| {
            need(ctx, args, 3, Context2D::NAME, "createConicGradient")?;
            let [start, x, y] = all_finite(ctx, args, "createConicGradient")?;
            Ok(gradient(ctx, GradientKind::Conic(Point::new(x, y), start)))
        })
        .method("createPattern", 2, create_pattern)
        .method("drawImage", 3, draw_image)
        .getter("canvas", |ctx, this, _| Ok(ctx.receiver::<Context2D>(this)?.owner.clone().into()))
        .method("fillText", 3, |ctx, this, args| draw_text(ctx, this, args, false))
        .method("strokeText", 3, |ctx, this, args| draw_text(ctx, this, args, true))
        .accessor(
            "fillStyle",
            |ctx, this, _| Ok(ctx.receiver::<Context2D>(this)?.read(|s| s.fill.value())),
            |ctx, this, args| set_ink(ctx, this, args.arg(0), |s, ink| s.fill = ink),
        )
        .accessor(
            "strokeStyle",
            |ctx, this, _| Ok(ctx.receiver::<Context2D>(this)?.read(|s| s.stroke.value())),
            |ctx, this, args| set_ink(ctx, this, args.arg(0), |s, ink| s.stroke = ink),
        )
        .accessor(
            "shadowColor",
            |ctx, this, _| Ok(ctx.receiver::<Context2D>(this)?.read(|s| serialize(s.shadow_color)).into()),
            |ctx, this, args| {
                let context = ctx.receiver::<Context2D>(this)?;
                if let Some(color) = parse_color(ctx, &context, args.arg(0))? {
                    context.change(|s| s.shadow_color = color);
                }
                Ok(Value::Undefined)
            },
        )
        .accessor(
            "globalCompositeOperation",
            |ctx, this, _| Ok(ctx.receiver::<Context2D>(this)?.read(|s| s.blend.name()).into()),
            |ctx, this, args| {
                let name = args.arg(0).to_std_string(ctx)?;
                if let Some(mode) = BlendMode::from_name(&name).filter(|_| name != "normal" && name != "plus-lighter") {
                    ctx.receiver::<Context2D>(this)?.change(|s| s.blend = mode);
                }
                Ok(Value::Undefined)
            },
        )
        .accessor(
            "imageSmoothingEnabled",
            |ctx, this, _| Ok(ctx.receiver::<Context2D>(this)?.read(|s| s.is_smooth).into()),
            |ctx, this, args| {
                let on = args.arg(0).to_boolean();
                ctx.receiver::<Context2D>(this)?.change(|s| s.is_smooth = on);
                Ok(Value::Undefined)
            },
        )
        .accessor(
            "font",
            |ctx, this, _| {
                let world = world(ctx);
                let context = ctx.receiver::<Context2D>(this)?;
                context.fresh();
                let font = context.font(&mut world.core.borrow_mut());
                Ok((&*font.text).into())
            },
            |ctx, this, args| {
                let text = args.arg(0).to_std_string(ctx)?;
                let world = world(ctx);
                let context = ctx.receiver::<Context2D>(this)?;
                let mut core = world.core.borrow_mut();
                let (parent, fonts) = (context.style(&world, &mut core), core.fonts.clone());
                if let Some(font) = core.probe().font(&fonts, &parent, &text) {
                    context.change(|s| {
                        (s.stretch, s.caps) = variants(&font.request);
                        s.font = Some(font);
                    });
                }
                Ok(Value::Undefined)
            },
        )
        .accessor(
            "filter",
            |ctx, this, _| Ok(ctx.receiver::<Context2D>(this)?.read(|s| Value::from(&*s.filter))),
            |ctx, this, args| {
                let text = args.arg(0).to_std_string(ctx)?;
                let world = world(ctx);
                let context = ctx.receiver::<Context2D>(this)?;
                let mut core = world.core.borrow_mut();
                let (parent, fonts) = (context.style(&world, &mut core), core.fonts.clone());
                if let Some(filters) = core.probe().filters(&fonts, &parent, &text) {
                    context.change(|s| (s.filters, s.filter) = (filters, text.into()));
                }
                Ok(Value::Undefined)
            },
        )
        .accessor(
            "letterSpacing",
            |ctx, this, _| Ok(ctx.receiver::<Context2D>(this)?.read(|s| Value::from(&*s.letter_spacing.1))),
            |ctx, this, args| set_spacing(ctx, this, args.arg(0), |s, value| s.letter_spacing = value),
        )
        .accessor(
            "wordSpacing",
            |ctx, this, _| Ok(ctx.receiver::<Context2D>(this)?.read(|s| Value::from(&*s.word_spacing.1))),
            |ctx, this, args| set_spacing(ctx, this, args.arg(0), |s, value| s.word_spacing = value),
        )
        .accessor(
            "lineCap",
            |ctx, this, _| {
                Ok(match ctx.receiver::<Context2D>(this)?.read(|s| s.line.cap) {
                    LineCap::Butt => "butt",
                    LineCap::Round => "round",
                    LineCap::Square => "square",
                }
                .into())
            },
            |ctx, this, args| {
                let cap = match &*args.arg(0).to_std_string(ctx)? {
                    "butt" => LineCap::Butt,
                    "round" => LineCap::Round,
                    "square" => LineCap::Square,
                    _ => return Ok(Value::Undefined),
                };
                ctx.receiver::<Context2D>(this)?.change(|s| s.line.cap = cap);
                Ok(Value::Undefined)
            },
        )
        .accessor(
            "lineJoin",
            |ctx, this, _| {
                Ok(match ctx.receiver::<Context2D>(this)?.read(|s| s.line.join) {
                    LineJoin::Round => "round",
                    LineJoin::Bevel => "bevel",
                    _ => "miter",
                }
                .into())
            },
            |ctx, this, args| {
                let join = match &*args.arg(0).to_std_string(ctx)? {
                    "miter" => LineJoin::Miter,
                    "round" => LineJoin::Round,
                    "bevel" => LineJoin::Bevel,
                    _ => return Ok(Value::Undefined),
                };
                ctx.receiver::<Context2D>(this)?.change(|s| s.line.join = join);
                Ok(Value::Undefined)
            },
        );
    let class = real!(class, "globalAlpha", |v| (0.0..=1.0).contains(&v), |s| s.alpha);
    let class = real!(class, "lineWidth", |v| v > 0.0, |s| s.line.width);
    let class = real!(class, "miterLimit", |v| v > 0.0, |s| s.line.miter_limit);
    let class = real!(class, "lineDashOffset", |_| true, |s| s.line.dash_offset);
    let class = real!(class, "shadowBlur", |v| v >= 0.0, |s| s.shadow_blur);
    let class = real!(class, "shadowOffsetX", |_| true, |s| s.shadow_offset.x);
    let class = real!(class, "shadowOffsetY", |_| true, |s| s.shadow_offset.y);
    let class = word!(class, "textAlign", ["start", "end", "left", "right", "center"], |s| s.align);
    let words =
        word!(class, "textBaseline", ["top", "hanging", "middle", "alphabetic", "ideographic", "bottom"], |s| s
            .baseline);
    let class = word!(words, "direction", ["ltr", "rtl", "inherit"], |s| s.direction);
    let class = word!(class, "fontKerning", ["auto", "normal", "none"], |s| s.kerning);
    let class = word!(
        class,
        "fontStretch",
        [
            "ultra-condensed",
            "extra-condensed",
            "condensed",
            "semi-condensed",
            "normal",
            "semi-expanded",
            "expanded",
            "extra-expanded",
            "ultra-expanded"
        ],
        |s| s.stretch
    );
    let class = word!(
        class,
        "fontVariantCaps",
        ["normal", "small-caps", "all-small-caps", "petite-caps", "all-petite-caps", "unicase", "titling-caps"],
        |s| s.caps
    );
    // Las letras se ajustan y se ligan siempre, así que lo que se pida aquí no cambia el dibujo.
    let class =
        word!(class, "textRendering", ["auto", "optimizeSpeed", "optimizeLegibility", "geometricPrecision"], |s| s
            .rendering);
    let class = class.accessor(
        "lang",
        |ctx, this, _| Ok(ctx.receiver::<Context2D>(this)?.read(|s| Value::from(&*s.lang))),
        |ctx, this, args| {
            let lang = args.arg(0).to_std_string(ctx)?;
            ctx.receiver::<Context2D>(this)?.change(|s| s.lang = lang.into());
            Ok(Value::Undefined)
        },
    );
    word!(class, "imageSmoothingQuality", ["low", "medium", "high"], |s| s.quality).finish()
}

fn set_spacing(ctx: &mut Context, this: &Value, value: &Value, put: fn(&mut State, (f32, Rc<str>))) -> JsResult {
    let text = value.to_std_string(ctx)?;
    let world = world(ctx);
    let context = ctx.receiver::<Context2D>(this)?;
    let mut core = world.core.borrow_mut();
    let (parent, fonts) = (context.style(&world, &mut core), core.fonts.clone());
    if let Some(length) = core.probe().length(&fonts, &parent, &text) {
        context.change(|s| put(s, (length, text.into())));
    }
    Ok(Value::Undefined)
}

/// Como [`finite`], pero en los degradados un número que no lo es sí que es un error.
fn all_finite<const N: usize>(ctx: &mut Context, args: &[Value], method: &str) -> JsResult<[f32; N]> {
    match finite(ctx, args)? {
        Some(numbers) => Ok(numbers),
        None => {
            let message = format!(
                "Failed to execute '{method}' on 'CanvasRenderingContext2D': The provided double value is non-finite."
            );
            Err(ctx.type_error(message))
        }
    }
}
