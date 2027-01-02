//! `<image>`: direcciones, degradados, colores lisos y conjuntos de imágenes (CSS Images 4 §2).

use super::generic::NonNegative;
use super::macros::staged;
use super::numeric::{NumberOrPercentage, Range, Ranged, Resolution};
use super::{Animate, Blend, CssWriter, Gradient, Parse, Specified, SpecifiedColor, Stage, ToCss};
use crate::context::ParseContext;
use crate::syntax::{Parser, Token};
use crate::values::url::SpecifiedUrl;

staged! {
    animated by hand;
    /// Una imagen.
    pub enum Image<S> {
        /// `url()`.
        Url(url: S::Url),
        /// Degradado.
        Gradient(gradient: Box<Gradient<S>>),
        /// `image(color)`: un color liso.
        Solid(color: S::Color),
        /// `-webkit-cross-fade()`, y también lo que hay a mitad de camino al animar de una imagen a otra: la mezcla de las dos. El número
        /// dice cuánto pesa la segunda.
        CrossFade(from: Box<Image<S>>, to: Box<Image<S>>, amount: S::Ratio),
        /// `image-set()`: la misma imagen a varias resoluciones.
        Set(options: Vec<ImageOption<S>>),
    }
}

impl Animate for Image {
    /// Una dirección se funde con otra. Lo demás, como en Chromium, cambia de golpe.
    fn animate(&self, to: &Image, blend: Blend) -> Option<Image> {
        let (Image::Url(_), Image::Url(_), Blend::Between(t)) = (self, to, blend) else {
            return (self == to).then(|| self.clone());
        };
        Some(if self == to || t <= 0.0 {
            self.clone()
        } else if t >= 1.0 {
            to.clone()
        } else {
            Image::CrossFade(Box::new(self.clone()), Box::new(to.clone()), t as f32)
        })
    }
}

staged! {
    /// Una de las alternativas de `image-set()`.
    pub struct ImageOption<S> {
        /// La imagen.
        pub image: Image<S>,
        /// Resolución para la que está hecha, en puntos por píxel CSS.
        pub resolution: S::Resolution,
        /// Tipo MIME declarado con `type()`.
        pub mime: Option<std::sync::Arc<str>>,
    }
}

impl Image {
    /// Da cada dirección que nombra, también las de las alternativas y las de lo que mezcla.
    pub fn each_url(&self, each: &mut dyn FnMut(&super::Url)) {
        match self {
            Image::Url(url) => each(url),
            Image::CrossFade(from, to, _) => {
                from.each_url(each);
                to.each_url(each);
            }
            Image::Set(options) => options.iter().for_each(|option| option.image.each_url(each)),
            Image::Gradient(_) | Image::Solid(_) => {}
        }
    }

    /// La imagen que hay que usar: ella misma, o la alternativa de `image-set()` que mejor va con la pantalla. `supported` dice
    /// si se entiende un tipo MIME. `None` si no sirve ninguna.
    pub fn select(&self, device_pixel_ratio: f32, supported: impl Fn(&str) -> bool) -> Option<(&Image, f32)> {
        let Image::Set(options) = self else { return Some((self, 1.0)) };
        let screen = super::Dppx(device_pixel_ratio);
        let usable = options.iter().filter(|o| o.mime.as_deref().is_none_or(&supported));
        // La menor que llegue a la densidad de la pantalla o, si no llega ninguna, la mayor.
        let best = usable.reduce(|best, option| {
            let better = if best.resolution >= screen {
                option.resolution >= screen && option.resolution < best.resolution
            } else {
                option.resolution > best.resolution
            };
            if better { option } else { best }
        })?;
        Some((&best.image, best.resolution.0))
    }
}

impl Parse for Image<Specified> {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        if let Some(url) = SpecifiedUrl::parse(p, cx) {
            return Some(Image::Url(url));
        }
        let Some(Token::Function(name)) = p.peek() else { return None };
        if name.eq_ignore_ascii_case("image-set") || name.eq_ignore_ascii_case("-webkit-image-set") {
            return p.attempt(|p| {
                let (_, mut args) = p.function()?;
                args.comma_list(|p| option(p, cx)).map(Image::Set)
            });
        }
        if let Some(mut args) = p.function_named("image") {
            let color = SpecifiedColor::parse(&mut args, cx)?;
            args.finish()?;
            return Some(Image::Solid(color));
        }
        if let Some(mut args) = p.function_named("-webkit-cross-fade") {
            let from = Image::parse(&mut args, cx)?;
            args.comma().then_some(())?;
            let to = Image::parse(&mut args, cx)?;
            args.comma().then_some(())?;
            let amount = NumberOrPercentage::parse_ranged(&mut args, cx, Range { min: 0.0, max: 1.0 })?;
            args.finish()?;
            return Some(Image::CrossFade(Box::new(from), Box::new(to), amount));
        }
        Gradient::parse(p, cx).map(|g| Image::Gradient(Box::new(g)))
    }
}

fn option(p: &mut Parser<'_>, cx: &ParseContext) -> Option<ImageOption<Specified>> {
    let image = match p.string() {
        Some(text) => Image::Url(SpecifiedUrl::new(text, cx)),
        None => Image::parse(p, cx).filter(|image| !matches!(image, Image::Set(_)))?,
    };
    let (mut resolution, mut mime) = (None, None);
    loop {
        if resolution.is_none()
            && let Some(NonNegative(found)) = NonNegative::<Resolution>::parse(p, cx)
        {
            resolution = Some(found);
        } else if mime.is_none()
            && let Some(mut args) = p.function_named("type")
        {
            mime = Some(args.string()?.into());
            args.finish()?;
        } else {
            break;
        }
    }
    Some(ImageOption { image, resolution: resolution.unwrap_or(Resolution::ONE), mime })
}

impl<S: Stage> ToCss for Image<S>
where
    Gradient<S>: ToCss,
{
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            Image::Url(url) => url.to_css(w),
            Image::Gradient(gradient) => gradient.to_css(w),
            Image::Solid(color) => {
                w.raw("image(");
                color.to_css(w);
                w.char(')');
            }
            Image::CrossFade(from, to, amount) => {
                w.raw("-webkit-cross-fade(");
                from.to_css(w);
                w.raw(", ");
                to.to_css(w);
                w.raw(", ");
                amount.to_css(w);
                w.char(')');
            }
            Image::Set(options) => {
                w.raw("image-set(");
                for (i, option) in options.iter().enumerate() {
                    if i > 0 {
                        w.raw(", ");
                    }
                    option.image.to_css(w);
                    w.part(&option.resolution);
                    if let Some(mime) = &option.mime {
                        w.raw(" type(");
                        w.string(mime);
                        w.char(')');
                    }
                }
                w.char(')');
            }
        }
    }
}
