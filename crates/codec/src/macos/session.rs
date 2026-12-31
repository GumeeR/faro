//! Una sesión de VideoToolbox: recibe imágenes comprimidas y avisa, desde otro hilo, según las va teniendo.

use std::ffi::{c_int, c_void};
use std::ptr::{null, null_mut};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use faro_media::Codec;

use super::cf::{self, Owned, Ref};
use super::picture::{self, Picture};
use crate::Error;
use crate::format::{Color, Format};
use crate::order::Order;
use crate::vp9;

/// Un momento de CoreMedia. Aquí solo se usa el que no dice nada, con todo a cero: el orden se lleva aparte.
#[repr(C, packed(4))]
#[derive(Clone, Copy, Default)]
struct CmTime {
    value: i64,
    timescale: i32,
    flags: u32,
    epoch: i64,
}

type Callback = unsafe extern "C" fn(*mut c_void, *mut c_void, i32, u32, Ref, CmTime, CmTime);

#[repr(C)]
struct CallbackRecord {
    callback: Callback,
    context: *mut c_void,
}

#[link(name = "CoreMedia", kind = "framework")]
unsafe extern "C" {
    fn CMVideoFormatDescriptionCreate(
        allocator: Ref,
        codec: u32,
        width: i32,
        height: i32,
        extensions: Ref,
        out: *mut Ref,
    ) -> i32;
    fn CMVideoFormatDescriptionCreateFromH264ParameterSets(
        allocator: Ref,
        count: usize,
        sets: *const *const u8,
        sizes: *const usize,
        length_size: c_int,
        out: *mut Ref,
    ) -> i32;
    fn CMVideoFormatDescriptionCreateFromHEVCParameterSets(
        allocator: Ref,
        count: usize,
        sets: *const *const u8,
        sizes: *const usize,
        length_size: c_int,
        extensions: Ref,
        out: *mut Ref,
    ) -> i32;
    fn CMBlockBufferCreateWithMemoryBlock(
        allocator: Ref,
        memory: *mut c_void,
        len: usize,
        block_allocator: Ref,
        source: *const c_void,
        offset: usize,
        data_len: usize,
        flags: u32,
        out: *mut Ref,
    ) -> i32;
    fn CMBlockBufferReplaceDataBytes(source: *const c_void, buffer: Ref, offset: usize, len: usize) -> i32;
    fn CMSampleBufferCreateReady(
        allocator: Ref,
        data: Ref,
        description: Ref,
        samples: isize,
        timing_count: isize,
        timing: *const c_void,
        size_count: isize,
        sizes: *const usize,
        out: *mut Ref,
    ) -> i32;
    static kCMFormatDescriptionExtension_SampleDescriptionExtensionAtoms: Ref;
    static kCMFormatDescriptionExtension_YCbCrMatrix: Ref;
    static kCMFormatDescriptionExtension_FullRangeVideo: Ref;
}

#[link(name = "CoreVideo", kind = "framework")]
unsafe extern "C" {
    static kCVPixelBufferPixelFormatTypeKey: Ref;
}

#[link(name = "VideoToolbox", kind = "framework")]
unsafe extern "C" {
    fn VTRegisterSupplementalVideoDecoderIfAvailable(codec: u32);
    fn VTIsHardwareDecodeSupported(codec: u32) -> u8;
    fn VTDecompressionSessionCreate(
        allocator: Ref,
        description: Ref,
        decoder: Ref,
        attributes: Ref,
        callback: *const CallbackRecord,
        out: *mut Ref,
    ) -> i32;
    fn VTDecompressionSessionDecodeFrame(
        session: Ref,
        sample: Ref,
        flags: u32,
        context: *mut c_void,
        info: *mut u32,
    ) -> i32;
    fn VTDecompressionSessionCanAcceptFormatDescription(session: Ref, description: Ref) -> u8;
    fn VTDecompressionSessionWaitForAsynchronousFrames(session: Ref) -> i32;
    fn VTDecompressionSessionInvalidate(session: Ref);
}

/// El nombre de cuatro letras de un códec de vídeo.
fn name(codec: Codec) -> u32 {
    u32::from_be_bytes(match codec {
        Codec::Hevc => *b"hvc1",
        Codec::Vp9 => *b"vp09",
        Codec::Av1 => *b"av01",
        _ => *b"avc1",
    })
}

/// Si el chip descodifica VP9 o AV1.
pub fn has_hardware(codec: Codec) -> bool {
    // SAFETY: las dos admiten cualquier número. La primera se puede llamar las veces que se quiera, y hace falta para que la segunda diga la verdad.
    unsafe {
        VTRegisterSupplementalVideoDecoderIfAvailable(name(codec));
        VTIsHardwareDecodeSupported(name(codec)) != 0
    }
}

/// Lo que comparten el descodificador y el hilo de VideoToolbox.
pub struct Shared {
    order: Mutex<Order<Picture>>,
    changed: Condvar,
    health: Mutex<Health>,
}

/// Cómo está yendo.
#[derive(Clone, Copy, Default)]
pub struct Health {
    /// Imágenes seguidas que han fallado.
    pub failures: u32,
    /// El último error.
    pub last: i32,
    /// Ya ha salido alguna bien.
    pub has_worked: bool,
    /// La sesión ya no sirve: hay que crear otra.
    pub is_lost: bool,
}

impl Shared {
    pub fn new() -> Shared {
        Shared { order: Mutex::new(Order::new()), changed: Condvar::new(), health: Mutex::default() }
    }

    /// Las imágenes. Un pánico con el candado echado no puede dejarlas a medias, así que se sigue como si nada.
    pub fn order(&self) -> MutexGuard<'_, Order<Picture>> {
        self.order.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn health(&self) -> MutexGuard<'_, Health> {
        self.health.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Espera a que cambie algo. Falso si pasa demasiado tiempo sin que cambie nada.
    pub fn wait<'a>(&self, order: MutexGuard<'a, Order<Picture>>) -> (MutexGuard<'a, Order<Picture>>, bool) {
        let result = self.changed.wait_timeout(order, Duration::from_secs(2));
        let (order, timeout) = result.unwrap_or_else(PoisonError::into_inner);
        (order, !timeout.timed_out())
    }

    pub fn finish(&self, id: u64, status: i32, picture: Option<Picture>) {
        {
            let mut health = self.health();
            // Los números de los errores que dejan la sesión inservible: caducada, averiada, descodificador retirado y sin comunicación con él.
            health.is_lost |= matches!(status, -12903 | -12911 | -17690 | -17695);
            if status != 0 {
                health.failures += 1;
                health.last = status;
            } else if picture.is_some() {
                health.failures = 0;
                health.has_worked = true;
            }
        }
        self.order().finish(id, picture);
        self.changed.notify_all();
    }
}

/// Lo que llama VideoToolbox, desde un hilo suyo, al acabar con una imagen.
unsafe extern "C" fn finished(
    context: *mut c_void,
    id: *mut c_void,
    status: i32,
    _info: u32,
    image: Ref,
    _at: CmTime,
    _duration: CmTime,
) {
    // SAFETY: `context` es el puntero del `Arc` que guarda la sesión, que no lo suelta hasta haber esperado a todas las imágenes y haberla cerrado. `image`
    // es nula o un búfer de imagen que vive mientras dure esta llamada.
    let (shared, picture) = unsafe { (&*context.cast::<Shared>().cast_const(), Picture::new(image)) };
    // `id` no es un puntero: es el número que se le dio a la imagen.
    shared.finish(id.addr() as u64, status, picture);
}

/// Qué lleva una pista, dicho como lo entiende CoreMedia.
#[derive(Debug)]
pub struct Description(Owned);

impl Description {
    pub fn new(format: &Format) -> Result<Description, Error> {
        match format {
            Format::H264(sets) => Description::from_sets(&sets.all(), sets.length_size(), false),
            Format::Hevc(sets) => Description::from_sets(&sets.all(), sets.length_size(), true),
            Format::Vp9 { key: Some(key), .. } => {
                Description::from_atom(Codec::Vp9, c"vpcC", &vp9::config(key)?, format)
            }
            Format::Av1(Some(sequence)) => Description::from_atom(Codec::Av1, c"av1C", &sequence.config, format),
            _ => Err(Error::Broken("no hay configuración")),
        }
    }

    fn from_sets(sets: &[&[u8]], length_size: usize, is_hevc: bool) -> Result<Description, Error> {
        let (data, sizes): (Vec<*const u8>, Vec<usize>) = sets.iter().map(|set| (set.as_ptr(), set.len())).unzip();
        let (count, size, mut out) = (sets.len(), length_size as c_int, null());
        // SAFETY: las dos listas miden `count` y describen trozos vivos, que CoreMedia copia. El resultado es nuestro.
        unsafe {
            let status = if is_hevc {
                CMVideoFormatDescriptionCreateFromHEVCParameterSets(
                    null(),
                    count,
                    data.as_ptr(),
                    sizes.as_ptr(),
                    size,
                    null(),
                    &raw mut out,
                )
            } else {
                CMVideoFormatDescriptionCreateFromH264ParameterSets(
                    null(),
                    count,
                    data.as_ptr(),
                    sizes.as_ptr(),
                    size,
                    &raw mut out,
                )
            };
            let out = Owned::from_new(out);
            if status != 0 {
                return Err(Error::Broken("los parámetros del vídeo"));
            }
            created(out, "la descripción").map(Description)
        }
    }

    fn from_atom(
        codec: Codec,
        atom: &'static std::ffi::CStr,
        config: &[u8],
        format: &Format,
    ) -> Result<Description, Error> {
        let (width, height) = format.size();
        let what = "la descripción";
        let key = created(cf::string(atom), what)?;
        let config = created(cf::data(config), what)?;
        let atoms = created(cf::dictionary(&[(key.get(), config.get())]), what)?;
        // SAFETY: son constantes que CoreMedia rellena al cargarse, antes de que se ejecute nada nuestro.
        let (atoms_key, matrix_key, full_key) = unsafe {
            (
                kCMFormatDescriptionExtension_SampleDescriptionExtensionAtoms,
                kCMFormatDescriptionExtension_YCbCrMatrix,
                kCMFormatDescriptionExtension_FullRangeVideo,
            )
        };
        let mut pairs = vec![(atoms_key, atoms.get())];
        if let Some(Color { matrix, is_full }) = format.color() {
            pairs.push((full_key, cf::boolean(is_full)));
            pairs.extend(picture::matrix_name(matrix).map(|name| (matrix_key, name)));
        }
        let extensions = created(cf::dictionary(&pairs), what)?;
        let mut out = null();
        // SAFETY: el diccionario está vivo y es del tipo que se pide; las medidas caben porque `Format` les pone un tope. El resultado es nuestro.
        unsafe {
            let status = CMVideoFormatDescriptionCreate(
                null(),
                name(codec),
                width as i32,
                height as i32,
                extensions.get(),
                &raw mut out,
            );
            let out = Owned::from_new(out);
            check(status, what)?;
            created(out, what).map(Description)
        }
    }
}

fn check(status: i32, what: &'static str) -> Result<(), Error> {
    match status {
        0 => Ok(()),
        // Los que quieren decir «no sé descodificar esto»: no hay descodificador, no admite el formato, o no lo admite el chip.
        -12906 | -12910 | -12912 | -8970 => Err(Error::Unsupported),
        _ => Err(Error::System(what, status)),
    }
}

/// Lo recién creado, o un error si por falta de memoria no hay nada.
fn created(object: Option<Owned>, what: &'static str) -> Result<Owned, Error> {
    object.ok_or(Error::System(what, 0))
}

/// Una sesión abierta.
pub struct Session {
    session: Owned,
    description: Description,
    /// Es lo que VideoToolbox tiene como puntero. Se suelta después de cerrar la sesión.
    _shared: Arc<Shared>,
}

impl Session {
    pub fn new(description: Description, shared: Arc<Shared>) -> Result<Session, Error> {
        let what = "crear el descodificador de vídeo";
        let formats: Vec<Owned> =
            picture::formats().map(|format| created(cf::number(format), what)).collect::<Result<_, Error>>()?;
        let formats: Vec<Ref> = formats.iter().map(Owned::get).collect();
        let formats = created(cf::array(&formats), what)?;
        // SAFETY: es una constante que CoreVideo rellena al cargarse.
        let key = unsafe { kCVPixelBufferPixelFormatTypeKey };
        let attributes = created(cf::dictionary(&[(key, formats.get())]), what)?;
        let record = CallbackRecord { callback: finished, context: Arc::as_ptr(&shared).cast_mut().cast() };
        let mut out = null();
        // SAFETY: la descripción y el diccionario están vivos, y VideoToolbox copia `record`. El contexto vive lo que `shared`, que se queda la sesión y se
        // suelta después de cerrarla. El resultado es nuestro.
        unsafe {
            let status = VTDecompressionSessionCreate(
                null(),
                description.0.get(),
                null(),
                attributes.get(),
                &raw const record,
                &raw mut out,
            );
            let session = Owned::from_new(out);
            check(status, what)?;
            Ok(Session { session: created(session, what)?, description, _shared: shared })
        }
    }

    /// Cambia la descripción sin empezar de cero, si la sesión puede. Si no, no hace nada y lo dice.
    pub fn accept(&mut self, description: Description) -> bool {
        // SAFETY: los dos objetos están vivos y son de su tipo.
        let can =
            unsafe { VTDecompressionSessionCanAcceptFormatDescription(self.session.get(), description.0.get()) != 0 };
        if can {
            self.description = description;
        }
        can
    }

    /// Empieza a descodificar una imagen. Al acabar llama a [`Shared::finish`] con ese número, salvo que esto dé un error.
    pub fn decode(&mut self, data: &[u8], id: u64) -> Result<(), i32> {
        const NOW: u32 = 1;
        const ASYNCHRONOUS: u32 = 1;
        let ok = |status: i32| if status == 0 { Ok(()) } else { Err(status) };
        let (mut block, mut sample) = (null(), null());
        // SAFETY: con la memoria nula, CoreMedia reserva `data.len()` octetos (ya, por `NOW`) con su reserva normal, y se copian ahí justo los de `data`, que no
        // está vacío. Las muestras no llevan horas, así que la lista de horas puede ser nula; la de medidas tiene un elemento. Los dos objetos nuevos son
        // nuestros, y el descodificador retiene lo que necesita. El último argumento de `DecodeFrame` puede ser nulo, y el penúltimo es un número.
        unsafe {
            let len = data.len();
            ok(CMBlockBufferCreateWithMemoryBlock(
                null(),
                null_mut(),
                len,
                null(),
                null(),
                0,
                len,
                NOW,
                &raw mut block,
            ))?;
            let block = Owned::from_new(block).ok_or(-1)?;
            ok(CMBlockBufferReplaceDataBytes(data.as_ptr().cast(), block.get(), 0, len))?;
            ok(CMSampleBufferCreateReady(
                null(),
                block.get(),
                self.description.0.get(),
                1,
                0,
                null(),
                1,
                &raw const len,
                &raw mut sample,
            ))?;
            let sample = Owned::from_new(sample).ok_or(-1)?;
            let id = std::ptr::without_provenance_mut(id as usize);
            ok(VTDecompressionSessionDecodeFrame(self.session.get(), sample.get(), ASYNCHRONOUS, id, null_mut()))
        }
    }

    /// Espera a que acaben todas las que están a medias.
    pub fn wait(&self) {
        // SAFETY: la sesión está viva. No se tiene echado ningún candado que necesite `finished`.
        unsafe { VTDecompressionSessionWaitForAsynchronousFrames(self.session.get()) };
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.wait();
        // SAFETY: está viva y no se vuelve a usar. Ya no queda ninguna imagen a medias, y una sesión cerrada no llama a nadie: después se puede soltar `_shared`.
        unsafe { VTDecompressionSessionInvalidate(self.session.get()) };
    }
}
