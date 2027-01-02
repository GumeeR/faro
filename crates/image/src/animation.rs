//! Recorrido de los fotogramas de PNG, GIF y WebP.

use std::sync::Arc;
use std::time::Duration;

use crate::canvas::{Blend, Canvas, Dispose};
use crate::exif::Orientation;
use crate::{Area, Decoded, Error, Format, Frame, Options, Result, gif, png, webp};

/// Un fotograma recién leído, antes de componerlo.
pub(crate) struct RawFrame {
    pub image: faro_base::Image,
    pub area: Area,
    pub duration: Duration,
    pub dispose: Dispose,
    pub blend: Blend,
    /// Falso si se ha decodificado solo una parte: no puede haber más detrás.
    pub complete: bool,
}

/// Lo que hace falta para leer fotogramas de un formato. Guarda posiciones dentro del archivo, no referencias a él.
#[derive(Debug, Clone)]
pub(crate) enum Source {
    Png(png::Source),
    Gif(gif::Source),
    WebP(webp::Source),
}

impl Source {
    fn open(data: &[u8], format: Format, options: &Options) -> Result<Source> {
        let source = match format {
            Format::Png => Source::Png(png::Source::open(data)?),
            Format::Gif => Source::Gif(gif::Source::open(data, options)?),
            Format::WebP => Source::WebP(webp::Source::open(data)?),
            _ => return Err(Error::Unsupported("este formato no tiene animaciones")),
        };
        let (width, height) = source.size();
        options.check(width, height)?;
        Ok(source)
    }

    /// Cómo hay que girar lo que resulte. En GIF no se puede decir, y en WebP los navegadores no hacen caso.
    fn orientation(&self) -> Orientation {
        match self {
            Source::Png(s) => s.orientation(),
            _ => Orientation::NORMAL,
        }
    }

    /// Medidas del lienzo, sin girar.
    fn size(&self) -> (u32, u32) {
        match self {
            Source::Png(s) => s.size(),
            Source::Gif(s) => s.size(),
            Source::WebP(s) => s.size(),
        }
    }

    fn plays(&self) -> Option<u32> {
        match self {
            Source::Png(s) => s.plays(),
            Source::Gif(s) => s.plays(),
            Source::WebP(s) => s.plays(),
        }
    }

    /// Verdadero si es seguro que no hay más de un fotograma. En GIF no se sabe hasta el final.
    fn is_still(&self) -> bool {
        match self {
            Source::Png(s) => s.is_still(),
            Source::Gif(_) => false,
            Source::WebP(s) => s.is_still(),
        }
    }

    /// El siguiente, o `None` si ya no hay más.
    fn next(&mut self, data: &[u8]) -> Result<Option<RawFrame>> {
        match self {
            Source::Png(s) => s.next(data),
            Source::Gif(s) => s.next(data),
            Source::WebP(s) => s.next(data),
        }
    }
}

/// Una animación que se decodifica según se va viendo. Solo tiene en memoria el archivo y un fotograma.
///
/// ```
/// # let bytes = faro_image::png::encode(&faro_base::Image::new(2, 2));
/// let mut animation = faro_image::Animation::new(bytes.into(), &Default::default())?;
/// while let Some(frame) = animation.next_frame()? {
///     println!("{} ms", frame.duration.as_millis());
/// }
/// animation.rewind(); // y otra vuelta
/// # Ok::<(), faro_image::Error>(())
/// ```
#[derive(Debug)]
pub struct Animation {
    data: Arc<[u8]>,
    format: Format,
    start: Source,
    player: Player,
}

impl Animation {
    /// Lee la cabecera de un PNG, un GIF o un WebP. Los demás formatos no tienen animaciones y dan un error.
    pub fn new(data: Arc<[u8]>, options: &Options) -> Result<Animation> {
        let format = Format::detect(&data).ok_or(Error::UnknownFormat)?;
        let start = Source::open(&data, format, options)?;
        let player = Player::new(start.clone());
        Ok(Animation { data, format, start, player })
    }

    /// De qué formato es.
    pub fn format(&self) -> Format {
        self.format
    }

    /// Ancho y alto.
    pub fn size(&self) -> (u32, u32) {
        let (width, height) = self.start.size();
        self.start.orientation().size(width, height)
    }

    /// Cuántas veces se reproduce; `None` si no para nunca. En GIF puede venir detrás del primer fotograma, así que solo es seguro tras
    /// leerlo.
    pub fn plays(&self) -> Option<u32> {
        self.player.source.plays()
    }

    /// Decodifica el fotograma siguiente. `None` si no quedan. Tras un error tampoco hay más, pero los anteriores siguen siendo buenos.
    pub fn next_frame(&mut self) -> Result<Option<Frame>> {
        Ok(self.player.next(&self.data)?.map(|(frame, _)| frame))
    }

    /// Vuelve al principio.
    pub fn rewind(&mut self) {
        self.player = Player::new(self.start.clone());
    }
}

/// Compone los fotogramas que va leyendo.
#[derive(Debug)]
struct Player {
    source: Source,
    canvas: Option<Canvas>,
    ended: bool,
}

impl Player {
    fn new(source: Source) -> Player {
        Player { source, canvas: None, ended: false }
    }

    /// El fotograma siguiente y si está entero.
    fn next(&mut self, data: &[u8]) -> Result<Option<(Frame, bool)>> {
        if self.ended {
            return Ok(None);
        }
        let (width, height) = self.source.size();
        let raw = match self.source.next(data) {
            Ok(Some(raw)) => raw,
            other => {
                self.ended = true;
                return other.map(|_| None);
            }
        };
        self.ended = !raw.complete;
        let whole = Area { x: 0, y: 0, width, height };
        let orientation = self.source.orientation();
        let turned = |image, area| Frame {
            image: orientation.apply(image),
            duration: raw.duration,
            area: orientation.area(area, width, height),
        };
        // Una imagen fija no necesita lienzo: ya está compuesta.
        if self.source.is_still() && raw.area == whole {
            return Ok(Some((turned(raw.image, whole), raw.complete)));
        }
        let canvas = self.canvas.get_or_insert_with(|| Canvas::new(width, height));
        canvas.begin(raw.area, raw.dispose);
        canvas.draw(raw.area, &raw.image, raw.blend);
        Ok(Some((turned(canvas.image.clone(), canvas.clip(raw.area)), raw.complete)))
    }

    /// Si ya no queda nada. Gasta el fotograma siguiente, pero no lo compone: en una imagen grande serían cientos de megas para nada.
    fn is_finished(&mut self, data: &[u8]) -> bool {
        self.ended || matches!(self.source.next(data), Ok(None))
    }
}

/// Decodifica todos los fotogramas que quepan en el límite.
pub(crate) fn decode_all(data: &[u8], format: Format, options: &Options) -> Result<Decoded> {
    let mut player = Player::new(Source::open(data, format, options)?);
    let (width, height) = player.source.size();
    let fit = (options.max_animation_pixels / (u64::from(width) * u64::from(height))).max(1);
    let (mut frames, mut complete) = (Vec::new(), true);
    loop {
        if frames.len() as u64 == fit {
            complete &= player.is_finished(data);
            break;
        }
        match player.next(data) {
            Ok(Some((frame, whole))) => {
                frames.push(frame);
                complete &= whole;
            }
            Ok(None) => break,
            // Un fotograma dañado no estropea los anteriores.
            Err(e) if frames.is_empty() => return Err(e),
            Err(_) => {
                complete = false;
                break;
            }
        }
    }
    if frames.is_empty() {
        return Err(Error::Truncated);
    }
    if frames.len() == 1 && complete {
        frames[0].duration = Duration::ZERO;
    }
    let plays = player.source.plays();
    Ok(Decoded { format, frames, plays, complete, hotspot: None })
}

/// Las medidas, si [`decode_all`] va a poder dar al menos un fotograma.
pub(crate) fn foresee(data: &[u8], format: Format, options: &Options) -> Option<(u32, u32)> {
    let size = match format {
        Format::Png => png::Source::foresee(data)?,
        Format::Gif => {
            let mut source = gif::Source::open(data, options).ok()?;
            options.check(source.size().0, source.size().1).ok()?;
            source.next(data).ok()??;
            source.size()
        }
        Format::WebP => webp::Source::open(data).ok().filter(|source| source.is_sure(data))?.size(),
        _ => return None,
    };
    options.check(size.0, size.1).ok().map(|()| size)
}

/// La duración que usan los navegadores: hay muchas animaciones antiguas que piden cero y contaban con que nadie corría tanto.
pub(crate) fn frame_duration(milliseconds: u64) -> Duration {
    Duration::from_millis(if milliseconds <= 10 { 100 } else { milliseconds })
}
