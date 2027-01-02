//! Dibujar imágenes.

use super::*;
use crate::js::secret;
use crate::js::target::Target;
use faro_paint::Film as _;

/// Lo que se puede dibujar con `drawImage`, y lo que mide. `None` si todavía no hay nada que dibujar.
pub(super) fn picture(ctx: &mut Context, value: &Value, method: &str) -> JsResult<Option<(Picture, f32, f32)>> {
    // Puede ser de otro marco, y los que no están en ninguna página llevan dentro uno que sí es un elemento.
    let own = ["OffscreenCanvas", "ImageBitmap"].iter().find_map(|class| secret::read(value, class, 0));
    if own.as_ref().is_some_and(Value::is_nullish) {
        let message =
            format!("Failed to execute '{method}' on 'CanvasRenderingContext2D': The image source is detached.");
        return Err(exception(ctx, "InvalidStateError", &message));
    }
    let object = own.as_ref().unwrap_or(value).as_object().cloned();
    let world = match &object {
        Some(object) => ctx.at_home(object, |ctx| world(ctx)),
        None => world(ctx),
    };
    let node = object.and_then(|object| object.data::<Target>()?.node());
    let is = |name: &Name| node.is_some_and(|n| world.read(|d| d.is_html(n, name)));
    if let Some(node) = node {
        if is(&names::CANVAS) {
            let cell = world.core.borrow_mut().canvas(node);
            let sheet = cell.borrow();
            if sheet.width == 0 || sheet.height == 0 {
                let message = format!(
                    "Failed to execute '{method}' on 'CanvasRenderingContext2D': The image argument is a canvas element with a width or height of 0."
                );
                return Err(exception(ctx, "InvalidStateError", &message));
            }
            return Ok(Some((Picture::Bitmap(sheet.surface().clone()), sheet.width as f32, sheet.height as f32)));
        }
        if is(&names::IMG) {
            let (picture, natural, is_broken) = world.core.borrow_mut().element_picture(node);
            if is_broken {
                let message = format!(
                    "Failed to execute '{method}' on 'CanvasRenderingContext2D': The HTMLImageElement provided is in the 'broken' state."
                );
                return Err(exception(ctx, "InvalidStateError", &message));
            }
            let size = (natural.width.unwrap_or(0.0), natural.height.unwrap_or(0.0));
            return Ok(picture.map(|p| (p, size.0, size.1)));
        }
        if is(&names::VIDEO) {
            let core = world.core.borrow();
            let shown = core.players.get(&node).and_then(|media| media.player.picture());
            return Ok(shown.and_then(|shown| {
                let image = shown.bitmap()?;
                let (width, height) = (image.width() as f32, image.height() as f32);
                Some((Picture::Bitmap(image), width, height))
            }));
        }
    }
    let message = format!(
        "Failed to execute '{method}' on 'CanvasRenderingContext2D': The provided value is not of type '(CSSImageValue or HTMLCanvasElement or HTMLImageElement or HTMLVideoElement or ImageBitmap or OffscreenCanvas or SVGImageElement or VideoFrame)'."
    );
    Err(ctx.type_error(message))
}

pub(super) fn draw_image(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let found = picture(ctx, args.arg(0), "drawImage")?;
    let rest = args.get(1..).unwrap_or(&[]);
    let (src, dst) = match rest.len() {
        2 | 3 => (None, finite::<2>(ctx, rest)?.map(|[x, y]| [x, y, f32::NAN, f32::NAN])),
        4..=7 => (None, finite::<4>(ctx, rest)?),
        8.. => {
            let Some(src) = finite::<4>(ctx, rest)? else { return Ok(Value::Undefined) };
            (Some(src), finite::<4>(ctx, &rest[4..])?)
        }
        _ => return need(ctx, args, 3, Context2D::NAME, "drawImage").map(|()| Value::Undefined),
    };
    let (Some((picture, width, height)), Some(mut dst)) = (found, dst) else { return Ok(Value::Undefined) };
    if dst[2].is_nan() {
        (dst[2], dst[3]) = (width, height);
    }
    let straight = |[x, y, w, h]: [f32; 4]| Rect::new(x.min(x + w), y.min(y + h), w.abs(), h.abs());
    let (mut src, mut dst) = (straight(src.unwrap_or([0.0, 0.0, width, height])), straight(dst));
    if src.width == 0.0 || src.height == 0.0 || dst.width == 0.0 || dst.height == 0.0 {
        return Ok(Value::Undefined);
    }
    // De lo que se pida fuera de la imagen no se dibuja nada, ni ocupa sitio lo demás.
    let Some(inside) = src.intersect(&Rect::new(0.0, 0.0, width, height)) else { return Ok(Value::Undefined) };
    let (kx, ky) = (dst.width / src.width, dst.height / src.height);
    dst = Rect::new(
        dst.x + (inside.x - src.x) * kx,
        dst.y + (inside.y - src.y) * ky,
        inside.width * kx,
        inside.height * ky,
    );
    src = inside;
    ctx.receiver::<Context2D>(this)?.draw(ctx, |canvas, state| match &picture {
        Picture::Bitmap(image) => {
            // La imagen puede tener más píxeles que unidades: con `srcset`, por ejemplo.
            let (dx, dy) = (image.width() as f32 / width, image.height() as f32 / height);
            let src = Rect::new(src.x * dx, src.y * dy, src.width * dx, src.height * dy);
            canvas.draw_image(image, src, dst, &ImageOptions { sampling: state.sampling(), strict: false });
        }
        Picture::Drawing(drawing) => {
            canvas.save();
            canvas.clip_rect(dst);
            canvas.concat(&Affine::translate(dst.x - src.x * kx, dst.y - src.y * ky));
            drawing.draw(canvas, faro_base::Size::new(width * kx, height * ky));
            canvas.restore();
        }
        // De un vídeo ya se han pedido los píxeles, y las otras páginas no se pueden dibujar.
        Picture::Gradient(_) | Picture::Film(_) | Picture::Page { .. } => {}
    });
    Ok(Value::Undefined)
}
