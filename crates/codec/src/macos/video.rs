//! El descodificador de vídeo: decide qué se le manda a VideoToolbox y en qué orden sale.

use std::fmt;
use std::sync::Arc;

use faro_media::{Kind, Sample, Time, Track};

use super::picture::Picture;
use super::session::{Description, Session, Shared};
use crate::Error;
use crate::format::Format;
use crate::order::Next;
use crate::vp9::Joiner;

/// Imágenes que se le dan al chip sin esperar a que acabe las anteriores.
const MAX_DECODING: usize = 6;

/// A partir de cuántas a medias se espera a la siguiente en vez de decir que aún no está.
const PIPELINE: usize = 3;

/// Lo que puede ocupar una imagen comprimida.
const MAX_SAMPLE: usize = 64 << 20;

/// Memoria que pueden ocupar las imágenes que nadie ha recogido, salvo que sean tan grandes que haga falta más para ordenarlas.
const MAX_WAITING: usize = 512 << 20;

/// Una imagen descodificada.
///
/// Los píxeles siguen en la memoria del chip de vídeo hasta que se piden: descartar una imagen que ya llega tarde no cuesta nada. Conviene no guardar
/// muchas, porque cada una ocupa su sitio (12 MB en 4K).
pub struct Frame {
    /// Cuándo se enseña.
    pub at: Time,
    /// Cuánto dura. Cero si el archivo no lo dice: hasta la siguiente.
    pub duration: Time,
    /// Anchura en píxeles.
    pub width: u32,
    /// Altura en píxeles.
    pub height: u32,
    picture: Picture,
}

impl Frame {
    /// Los píxeles en RGBA, de arriba abajo y sin nada entre las filas. Son siempre opacos.
    pub fn to_rgba(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.write_rgba(&mut out);
        out
    }

    /// Como [`to_rgba`](Self::to_rgba), pero aprovecha la memoria de otra imagen, y así tarda una décima parte menos.
    pub fn write_rgba(&self, out: &mut Vec<u8>) {
        self.picture.to_rgba(out);
    }

    /// Lo que hay que poner como `contents` de una `CALayer` para que la enseñe el sistema sin pasar por el procesador. Es válido mientras viva el
    /// fotograma, y nulo si no se puede.
    pub fn layer_contents(&self) -> *const std::ffi::c_void {
        self.picture.layer_contents()
    }
}

impl fmt::Debug for Frame {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Frame({}×{} a {} dura {})", self.width, self.height, self.at, self.duration)
    }
}

/// Descodifica una pista de vídeo.
///
/// Las imágenes se mandan con [`decode`](Self::decode) en el orden del archivo, y salen de [`next_frame`](Self::next_frame) en el de enseñarlas. El chip
/// trabaja por su cuenta mientras tanto, así que lo que se manda ahora sale un poco después.
pub struct VideoDecoder {
    format: Format,
    session: Option<Session>,
    shared: Arc<Shared>,
    /// No se puede hacer nada hasta la siguiente imagen clave.
    needs_key: bool,
    /// Lo que se enseñe antes de este momento depende de imágenes que no se han visto.
    leading_before: Option<Time>,
    joiner: Joiner,
}

impl fmt::Debug for VideoDecoder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VideoDecoder").field("size", &self.format.size()).finish_non_exhaustive()
    }
}

impl VideoDecoder {
    /// Prepara el descodificador de una pista.
    ///
    /// # Errors
    ///
    /// Si no es de vídeo, si este equipo no sabe descodificarla o si su configuración está rota. Si la configuración viene con la primera imagen, como en VP9,
    /// el error puede salir al descodificarla.
    pub fn new(track: &Track) -> Result<VideoDecoder, Error> {
        if !matches!(track.kind, Kind::Video { .. }) || !super::can_decode(track.codec) {
            return Err(Error::Unsupported);
        }
        let mut decoder = VideoDecoder {
            format: Format::new(track.codec, &track.config)?,
            session: None,
            shared: Arc::new(Shared::new()),
            needs_key: true,
            leading_before: None,
            joiner: Joiner::default(),
        };
        if decoder.format.is_ready() {
            decoder.open()?;
        }
        Ok(decoder)
    }

    /// Abre una sesión nueva con el formato que hay.
    fn open(&mut self) -> Result<(), Error> {
        // La anterior se cierra primero, y al cerrarse acaba lo que tuviera a medias.
        self.session = None;
        *self.shared.health() = Default::default();
        self.shared.order().set_depth(self.format.reorder());
        let description = Description::new(&self.format)?;
        self.session = Some(Session::new(description, Arc::clone(&self.shared))?);
        Ok(())
    }

    /// Las imágenes que pueden estar esperando.
    fn capacity(&self) -> usize {
        let (width, height) = self.format.size();
        let bytes = (width as usize * height as usize * 3 / 2).max(1);
        (MAX_WAITING / bytes).min(64).max(self.format.reorder() + MAX_DECODING + 2)
    }

    /// Manda una imagen a descodificar.
    ///
    /// Al empezar y después de [`reset`](Self::reset) se salta lo que haya hasta la primera imagen clave. Una imagen estropeada no se enseña y ya está; solo hay
    /// error cuando fallan muchas seguidas.
    ///
    /// # Errors
    ///
    /// - [`Error::Full`] si hay demasiadas imágenes sin recoger. Esta no se ha tocado: hay que llamar a [`next_frame`](Self::next_frame) y repetir.
    /// - Los demás dicen que no se ha podido con esta. Se puede seguir con la siguiente.
    pub fn decode(&mut self, sample: &Sample) -> Result<(), Error> {
        if self.shared.order().len() >= self.capacity() {
            return Err(Error::Full);
        }
        if self.shared.health().is_lost {
            self.session = None;
            self.needs_key = true;
        }
        if self.needs_key && !sample.is_key {
            return Ok(());
        }
        let data = &*sample.data;
        if data.is_empty() {
            return Err(Error::Broken("una imagen vacía"));
        }
        if data.len() > MAX_SAMPLE {
            return Err(Error::TooLarge);
        }
        let has_changed = self.format.absorb(data, sample.is_key).inspect_err(|_| self.needs_key = true)?;
        if sample.is_key {
            let is_refresh = self.format.is_refresh(data);
            self.leading_before = (self.needs_key && !is_refresh).then_some(sample.at);
            if is_refresh {
                self.shared.order().cut();
            }
        } else if self.leading_before.is_some_and(|key| sample.at < key) {
            return Ok(());
        }
        if has_changed && let Some(session) = &mut self.session {
            // Hay cambios pequeños que la sesión admite sin perder las imágenes anteriores.
            let is_same = Description::new(&self.format).is_ok_and(|description| session.accept(description));
            if is_same {
                self.shared.order().set_depth(self.format.reorder());
            } else if sample.is_key {
                self.session = None;
            }
        }
        if self.session.is_none() {
            self.needs_key = true;
            self.open()?;
        }
        self.needs_key = false;

        let joined;
        let data = if let Format::Vp9 { .. } = self.format {
            let Some(all) = self.joiner.join(data)? else { return Ok(()) };
            joined = all;
            &joined
        } else {
            data
        };
        self.submit(data, sample);
        // Una sesión puede caducar en cualquier momento. Si le toca a una imagen clave, se repite con otra para no quedarse a oscuras hasta la siguiente.
        if sample.is_key && self.shared.health().is_lost {
            self.open()?;
            self.submit(data, sample);
        }
        let mut health = self.shared.health();
        // Si no ha salido bien ninguna, es que no puede con esta pista.
        if health.failures >= if health.has_worked { 30 } else { 4 } {
            health.failures = 0;
            return Err(Error::System("descodificar una imagen", health.last));
        }
        Ok(())
    }

    fn submit(&mut self, data: &[u8], sample: &Sample) {
        let Some(session) = &mut self.session else { return };
        let mut order = self.shared.order();
        while order.decoding() >= MAX_DECODING {
            let is_alive;
            (order, is_alive) = self.shared.wait(order);
            if !is_alive {
                order.abandon();
                self.shared.health().is_lost = true;
                return;
            }
        }
        let id = order.begin(sample.at, sample.duration);
        // Sin soltarlo, VideoToolbox no podría avisar.
        drop(order);
        if let Err(status) = session.decode(data, id) {
            self.shared.finish(id, status, None);
        }
    }

    /// La siguiente imagen en el orden de enseñarlas.
    ///
    /// `None` quiere decir que hay que mandar más, o que aún se está haciendo y hay que volver a preguntar luego. Si ya hay varias haciéndose, espera a que
    /// acabe la que toca, que son unos milisegundos.
    pub fn next_frame(&mut self) -> Option<Frame> {
        let mut order = self.shared.order();
        loop {
            match order.next() {
                Next::Ready(at, duration, picture) => {
                    let (width, height) = picture.size();
                    return Some(Frame { at, duration, width, height, picture });
                }
                Next::Decoding if order.decoding() >= PIPELINE => {
                    let is_alive;
                    (order, is_alive) = self.shared.wait(order);
                    if !is_alive {
                        order.abandon();
                        self.shared.health().is_lost = true;
                    }
                }
                Next::Decoding | Next::Unknown => return None,
            }
        }
    }

    /// No va a haber más imágenes: espera a las que estén a medias, y desde ahora [`next_frame`](Self::next_frame) las da todas.
    ///
    /// Después se puede seguir mandando.
    pub fn flush(&mut self) {
        if let Some(session) = &self.session {
            session.wait();
        }
        self.shared.order().cut();
    }

    /// Olvida todo lo que haya para seguir en otro sitio, que tiene que empezar por una imagen clave.
    pub fn reset(&mut self) {
        if let Some(session) = &self.session {
            session.wait();
        }
        self.shared.order().clear();
        self.shared.health().failures = 0;
        self.joiner.clear();
        self.needs_key = true;
        self.leading_before = None;
    }
}

const _: () = {
    const fn is_send<T: Send>() {}
    is_send::<VideoDecoder>();
    is_send::<Frame>();
};
