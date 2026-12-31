//! El descodificador de sonido: un `AudioConverter` que pasa de comprimido a muestras con decimales.

use std::ffi::c_void;
use std::fmt;
use std::mem::size_of_val;
use std::ptr::{NonNull, null, null_mut};
use std::sync::OnceLock;

use faro_media::{Codec, Sample, Time, Track};

use crate::cookie::{Description, describe, opus_frames};
use crate::sound::{RATES, to_frames, to_time};
use crate::{Error, Sound};

/// Un formato de sonido, tal como lo describe CoreAudio.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct StreamDescription {
    pub rate: f64,
    pub id: u32,
    pub flags: u32,
    pub bytes_per_packet: u32,
    pub frames_per_packet: u32,
    pub bytes_per_frame: u32,
    pub channels: u32,
    pub bits: u32,
    pub reserved: u32,
}

impl StreamDescription {
    /// Muestras de 32 bits con decimales, con los canales entrelazados.
    pub fn floats(rate: f64, channels: u32) -> StreamDescription {
        const FLOAT_PACKED: u32 = 1 | 8;
        StreamDescription {
            rate,
            id: u32::from_be_bytes(*b"lpcm"),
            flags: FLOAT_PACKED,
            bytes_per_packet: 4 * channels,
            frames_per_packet: 1,
            bytes_per_frame: 4 * channels,
            channels,
            bits: 32,
            reserved: 0,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct PacketDescription {
    start: i64,
    frames: u32,
    size: u32,
}

/// Una lista de búferes con un solo búfer.
#[repr(C)]
struct BufferList {
    count: u32,
    buffer: Buffer,
}

#[repr(C)]
struct Buffer {
    channels: u32,
    size: u32,
    data: *mut c_void,
}

#[repr(C)]
struct FormatInfo {
    stream: StreamDescription,
    cookie: *const c_void,
    cookie_size: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FormatListItem {
    stream: StreamDescription,
    layout: u32,
}

/// Qué canal es cada uno, dicho con un número.
#[repr(C)]
struct ChannelLayout {
    tag: u32,
    bitmap: u32,
    count: u32,
    unused: [u32; 5],
}

type Converter = *mut c_void;
type InputProc =
    unsafe extern "C" fn(Converter, *mut u32, *mut BufferList, *mut *const PacketDescription, *mut c_void) -> i32;

#[link(name = "AudioToolbox", kind = "framework")]
unsafe extern "C" {
    fn AudioConverterNew(from: *const StreamDescription, to: *const StreamDescription, out: *mut Converter) -> i32;
    fn AudioConverterDispose(converter: Converter) -> i32;
    fn AudioConverterReset(converter: Converter) -> i32;
    fn AudioConverterSetProperty(converter: Converter, id: u32, size: u32, data: *const c_void) -> i32;
    fn AudioConverterFillComplexBuffer(
        converter: Converter,
        input: InputProc,
        context: *mut c_void,
        frames: *mut u32,
        out: *mut BufferList,
        packets: *mut PacketDescription,
    ) -> i32;
    fn AudioFormatGetPropertyInfo(id: u32, spec_size: u32, spec: *const c_void, size: *mut u32) -> i32;
    fn AudioFormatGetProperty(id: u32, spec_size: u32, spec: *const c_void, size: *mut u32, out: *mut c_void) -> i32;
}

/// Muestras de cada canal que se piden de una vez.
const CHUNK: usize = 4096;

/// Las que puede dar como mucho un paquete. El que más, uno de FLAC, da 65.535.
const MAX_FRAMES: usize = 1 << 17;

/// Lo que puede ocupar un paquete.
const MAX_PACKET: usize = 16 << 20;

/// El error con el que se le dice al convertidor que por ahora no hay más, sin que lo tome por el final. Vale cualquiera que no sea suyo.
const NO_MORE: i32 = i32::from_be_bytes(*b"faro");

fn property(name: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*name)
}

/// Una lista de las que da AudioToolbox.
///
/// # Safety
///
/// `spec` tiene que ser lo que pide esa propiedad, y `T` el tipo de sus elementos, que tiene que valer con cualquier contenido.
unsafe fn format_list<T: Copy + Default>(name: &[u8; 4], spec: Option<&FormatInfo>) -> Vec<T> {
    let (spec_size, spec) = spec.map_or((0, null()), |spec| (size_of_val(spec) as u32, (&raw const *spec).cast()));
    let mut size = 0;
    // SAFETY: lo de `spec` lo garantiza quien llama; `size` es un entero nuestro.
    if unsafe { AudioFormatGetPropertyInfo(property(name), spec_size, spec, &raw mut size) } != 0 {
        return Vec::new();
    }
    let mut all = vec![T::default(); size as usize / size_of::<T>()];
    let mut size = size_of_val(&*all) as u32;
    // SAFETY: como arriba, y `all` tiene `size` octetos, que es lo que se le dice que puede escribir.
    let status =
        unsafe { AudioFormatGetProperty(property(name), spec_size, spec, &raw mut size, all.as_mut_ptr().cast()) };
    all.truncate(if status == 0 { size as usize / size_of::<T>() } else { 0 });
    all
}

/// Si AudioToolbox descodifica un códec.
pub fn is_known(codec: Codec) -> bool {
    static KNOWN: OnceLock<Vec<u32>> = OnceLock::new();
    let name = match codec {
        Codec::Aac => b"aac ",
        Codec::Opus => b"opus",
        Codec::Mp3 => b".mp3",
        Codec::Vorbis => b"vorb",
        Codec::Flac => b"flac",
        _ => return false,
    };
    // SAFETY: `acif` son los códecs que se saben descodificar. No pide nada y da números de 32 bits.
    KNOWN.get_or_init(|| unsafe { format_list(b"acif", None) }).contains(&property(name))
}

/// Descodifica una pista de sonido.
pub struct AudioDecoder {
    converter: NonNull<c_void>,
    description: Description,
    rate: u32,
    channels: u32,
    codec: Codec,
    /// Muestras de cada canal que da un paquete, si son siempre las mismas.
    frames: u32,
    /// Lo que hay que sumar a las horas del archivo. Se sabe con los primeros paquetes.
    shift: Time,
    /// Ha pasado el primer paquete de una pista de Vorbis.
    is_vorbis_start: bool,
    /// El siguiente paquete es el primero que ve el convertidor.
    is_fresh: bool,
    chunk: Vec<f32>,
}

// SAFETY: un convertidor se puede usar desde cualquier hilo, de uno en uno, y de eso se ocupa `&mut self`.
unsafe impl Send for AudioDecoder {}

impl fmt::Debug for AudioDecoder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "AudioDecoder({} canales a {} Hz)", self.channels, self.rate)
    }
}

impl AudioDecoder {
    /// Prepara el descodificador de una pista.
    ///
    /// # Errors
    ///
    /// Si no es de sonido, si este equipo no sabe descodificarla o si su configuración está rota.
    pub fn new(track: &Track) -> Result<AudioDecoder, Error> {
        if !is_known(track.codec) {
            return Err(Error::Unsupported);
        }
        let description = describe(track)?;
        let mut last = Error::Broken("la configuración del sonido");
        for stream in candidates(&description) {
            match AudioDecoder::open(track.codec, &description, stream) {
                Ok(decoder) => return Ok(decoder),
                Err(error) => last = error,
            }
        }
        Err(last)
    }

    fn open(codec: Codec, description: &Description, stream: StreamDescription) -> Result<AudioDecoder, Error> {
        let (rate, channels) = (stream.rate as u32, stream.channels);
        if !RATES.contains(&rate) || !(1..=8).contains(&channels) {
            return Err(Error::Unsupported);
        }
        let target = StreamDescription::floats(stream.rate, channels);
        let mut converter = null_mut();
        // SAFETY: las dos descripciones están vivas, y el convertidor las copia.
        let status = unsafe { AudioConverterNew(&raw const stream, &raw const target, &raw mut converter) };
        let converter = NonNull::new(converter).filter(|_| status == 0);
        let converter = converter.ok_or(if status == i32::from_be_bytes(*b"fmt?") {
            Error::Unsupported
        } else {
            Error::System("crear el descodificador de sonido", status)
        })?;
        let chunk = vec![0.0; CHUNK * channels as usize];
        let (description, frames) = (description.clone(), stream.frames_per_packet);
        let (shift, is_vorbis_start, is_fresh) = (0, false, true);
        let decoder = AudioDecoder {
            converter,
            description,
            rate,
            channels,
            codec,
            frames,
            shift,
            is_vorbis_start,
            is_fresh,
            chunk,
        };
        let cookie = &decoder.description.cookie;
        if !cookie.is_empty() {
            // SAFETY: el puntero y la medida son los de la galleta, que se copia.
            let status = unsafe { decoder.set(b"dmgc", cookie.as_ptr().cast(), cookie.len()) };
            if status != 0 {
                return Err(Error::Broken("la configuración del sonido"));
            }
        }
        // Los canales, siempre en el orden de WAV. Con uno o dos no hay duda.
        let tag = match channels {
            3 => 113 << 16 | 3,
            4 => 132 << 16 | 4,
            5 => 117 << 16 | 5,
            6 => 121 << 16 | 6,
            7 => 188 << 16 | 7,
            8 => 189 << 16 | 8,
            _ => 0,
        };
        if tag != 0 {
            let layout = ChannelLayout { tag, bitmap: 0, count: 0, unused: [0; 5] };
            // SAFETY: es un `AudioChannelLayout` completo. Si el códec no sabe reordenar da un error, y se queda con el orden que tuviera.
            unsafe { decoder.set(b"ocl ", (&raw const layout).cast(), size_of_val(&layout)) };
        }
        Ok(decoder)
    }

    /// # Safety
    ///
    /// `data` tiene que apuntar a `size` octetos con lo que pide esa propiedad.
    unsafe fn set(&self, name: &[u8; 4], data: *const c_void, size: usize) -> i32 {
        // SAFETY: el convertidor está vivo, y lo demás lo garantiza quien llama.
        unsafe { AudioConverterSetProperty(self.converter.as_ptr(), property(name), size as u32, data) }
    }

    /// Muestras por segundo de lo que sale. Puede no ser lo que dice la pista: el AAC de alta eficiencia (HE-AAC) dice la mitad.
    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// Canales de lo que sale.
    pub fn channels(&self) -> u32 {
        self.channels
    }

    /// Descodifica un paquete.
    ///
    /// Lo que caiga antes del momento cero no se devuelve: es lo que el códec necesita para coger carrerilla. Un paquete puede no dar ninguna muestra, sobre
    /// todo el primero. Después de un salto conviene empezar unos 80 ms antes y descartar lo que sobre, porque lo primero que sale no es bueno.
    ///
    /// # Errors
    ///
    /// Si el paquete está roto. Se puede seguir con el siguiente.
    pub fn decode(&mut self, sample: &Sample) -> Result<Sound, Error> {
        if sample.data.len() > MAX_PACKET {
            return Err(Error::TooLarge);
        }
        let mut sound = Sound { at: sample.at, rate: self.rate, channels: self.channels, samples: Vec::new() };
        if !sample.data.is_empty() {
            self.convert(&sample.data, &mut sound.samples)?;
        }
        let is_first = std::mem::replace(&mut self.is_fresh, false);
        let missing = if is_first { self.missing(&sample.data, sound.frames()) } else { 0 };
        let shift = self.shift(sample, sound.frames(), is_first);
        sound.at = sample.at.saturating_add(shift).saturating_add(missing);
        if sound.at < 0 {
            let frames = to_frames(sound.at.saturating_neg(), self.rate).min(sound.frames());
            sound.samples.drain(..frames * self.channels as usize);
            sound.at = (sound.at + to_time(frames, self.rate)).max(if sound.samples.is_empty() { sound.at } else { 0 });
        }
        Ok(sound)
    }

    /// Lo que el convertidor se come al empezar, si se come algo. Lo quita del principio, así que lo que da empieza más tarde.
    fn missing(&self, data: &[u8], frames: usize) -> Time {
        if frames == 0 {
            return 0;
        }
        let whole = match self.codec {
            Codec::Opus => opus_frames(data).unwrap_or(0),
            Codec::Aac | Codec::Mp3 => self.frames,
            _ => 0,
        };
        to_time((whole as usize).saturating_sub(frames), self.rate)
    }

    /// Lo que van retrasadas las horas del archivo.
    ///
    /// En Opus y en Vorbis lo primero que se descodifica no se oye. Si aun así la pista empieza en cero, es que el contenedor no lo ha descontado. En Opus la
    /// cabecera dice cuánto es; en Vorbis es el primer paquete, que no da nada.
    fn shift(&mut self, sample: &Sample, frames: usize, is_first: bool) -> Time {
        const NEAR: Time = 200_000;
        // Se puede haber empezado por el medio y volver luego al principio.
        let is_start = is_first && sample.at == 0;
        let shift = match self.codec {
            Codec::Opus if is_start => -to_time(self.description.skip as usize, self.rate),
            Codec::Vorbis if is_start && frames == 0 => {
                self.is_vorbis_start = true;
                return 0;
            }
            Codec::Vorbis if self.is_vorbis_start => {
                self.is_vorbis_start = false;
                if (0..NEAR).contains(&sample.at) { -sample.at } else { 0 }
            }
            _ => self.shift,
        };
        self.shift = shift;
        shift
    }

    fn convert(&mut self, data: &[u8], out: &mut Vec<f32>) -> Result<(), Error> {
        let packet = PacketDescription { start: 0, frames: 0, size: data.len() as u32 };
        let mut input = Input { data: data.as_ptr(), packet, is_given: false };
        let channels = self.channels as usize;
        loop {
            let mut frames = CHUNK as u32;
            let size = size_of_val(&*self.chunk) as u32;
            let mut list = BufferList {
                count: 1,
                buffer: Buffer { channels: self.channels, size, data: self.chunk.as_mut_ptr().cast() },
            };
            // SAFETY: el convertidor está vivo; `feed` recibe `input`, que es lo que espera y vive más que la llamada, igual que los datos a los que apunta; la
            // lista tiene un búfer con sitio para `frames` muestras de cada canal. Con muestras sin comprimir no hacen falta descripciones de salida.
            let status = unsafe {
                AudioConverterFillComplexBuffer(
                    self.converter.as_ptr(),
                    feed,
                    (&raw mut input).cast(),
                    &raw mut frames,
                    &raw mut list,
                    null_mut(),
                )
            };
            let count = (frames as usize * channels).min(self.chunk.len());
            if status == 0 || status == NO_MORE {
                out.extend_from_slice(&self.chunk[..count]);
            }
            match status {
                NO_MORE => return Ok(()),
                0 if count == 0 => return Ok(()),
                0 if out.len() < MAX_FRAMES * channels => {}
                0 => return Err(Error::TooLarge),
                _ => {
                    // Después de un error, el convertidor puede no querer seguir si no se le vacía.
                    self.restart();
                    return Err(Error::System("descodificar el sonido", status));
                }
            }
        }
    }

    fn restart(&mut self) {
        self.is_fresh = true;
        // SAFETY: el convertidor está vivo.
        unsafe { AudioConverterReset(self.converter.as_ptr()) };
    }

    /// Olvida lo anterior, para seguir en otro sitio.
    pub fn reset(&mut self) {
        self.restart();
    }
}

impl Drop for AudioDecoder {
    fn drop(&mut self) {
        // SAFETY: es el que creó `open`, y no se vuelve a usar.
        unsafe { AudioConverterDispose(self.converter.as_ptr()) };
    }
}

/// Las maneras de entender una pista, de la mejor a la peor. Un AAC de alta eficiencia también se puede leer como uno normal, que suena más apagado.
fn candidates(description: &Description) -> Vec<StreamDescription> {
    let stream = StreamDescription {
        rate: f64::from(description.rate),
        id: u32::from_be_bytes(description.id),
        flags: description.flags,
        frames_per_packet: description.frames,
        channels: description.channels,
        ..StreamDescription::default()
    };
    if description.id != *b"aac " {
        return vec![stream];
    }
    let cookie = &description.cookie;
    let stream = StreamDescription { id: stream.id, ..StreamDescription::default() };
    let info = FormatInfo { stream, cookie: cookie.as_ptr().cast(), cookie_size: cookie.len() as u32 };
    // SAFETY: `flst` pide el formato y su galleta, que están vivos, y da una lista de formatos, que son solo números.
    let all: Vec<FormatListItem> = unsafe { format_list(b"flst", Some(&info)) };
    all.into_iter().map(|item| item.stream).collect()
}

/// El paquete que se le está dando al convertidor.
struct Input {
    data: *const u8,
    packet: PacketDescription,
    is_given: bool,
}

/// Lo que llama el convertidor cuando necesita más: se le da el paquete la primera vez, y luego nada.
unsafe extern "C" fn feed(
    _converter: Converter,
    packets: *mut u32,
    list: *mut BufferList,
    descriptions: *mut *const PacketDescription,
    context: *mut c_void,
) -> i32 {
    // SAFETY: `context` es el `Input` que puso `convert`, que está esperando a que acabe esto y no lo toca. Los demás punteros son del convertidor y valen
    // durante la llamada; el de las descripciones puede ser nulo. Los datos no se escriben, aunque la lista los pida sin `const`.
    unsafe {
        let input = &mut *context.cast::<Input>();
        if input.is_given {
            *packets = 0;
            (*list).buffer.size = 0;
            return NO_MORE;
        }
        input.is_given = true;
        *packets = 1;
        (*list).count = 1;
        (*list).buffer.size = input.packet.size;
        (*list).buffer.data = input.data.cast_mut().cast();
        if !descriptions.is_null() {
            *descriptions = &raw const input.packet;
        }
        0
    }
}
