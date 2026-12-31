//! Lo que hay que preguntarle al aparato por el que se oye: si existe y cuánto tarda.

use std::ffi::c_void;
use std::ptr::null;

use faro_media::Time;

use crate::sound::to_time;

#[repr(C)]
struct Address {
    property: u32,
    scope: u32,
    element: u32,
}

#[link(name = "CoreAudio", kind = "framework")]
unsafe extern "C" {
    fn AudioObjectGetPropertyData(
        object: u32,
        address: *const Address,
        spec_size: u32,
        spec: *const c_void,
        size: *mut u32,
        out: *mut c_void,
    ) -> i32;
}

/// Un número de los que da CoreAudio, que vale con cualquier contenido.
trait Number: Copy + Default {}
impl Number for u32 {}
impl Number for f64 {}

/// Lee una propiedad: uno o varios números. Devuelve cuántos ha escrito. Si el aparato ya no existe, ninguno.
fn read<T: Number>(object: u32, property: &[u8; 4], scope: &[u8; 4], out: &mut [T]) -> usize {
    let address = Address { property: u32::from_be_bytes(*property), scope: u32::from_be_bytes(*scope), element: 0 };
    let mut size = size_of_val(out) as u32;
    // SAFETY: la dirección está viva, y `size` dice justo los octetos que caben en `out`, así que no se escribe más. `Number` garantiza que lo que se
    // escriba vale.
    let status = unsafe {
        AudioObjectGetPropertyData(object, &raw const address, 0, null(), &raw mut size, out.as_mut_ptr().cast())
    };
    if status == 0 { size as usize / size_of::<T>() } else { 0 }
}

fn number<T: Number>(object: u32, property: &[u8; 4], scope: &[u8; 4]) -> Option<T> {
    let mut value = [T::default()];
    (read(object, property, scope, &mut value) == 1).then_some(value[0])
}

/// El aparato por el que suena todo ahora, si hay alguno.
pub fn output() -> Option<u32> {
    const SYSTEM: u32 = 1;
    number(SYSTEM, b"dOut", b"glob").filter(|device| *device != 0)
}

/// Lo que tarda en oírse lo que el reloj de la cola dice que está sonando. Con unos auriculares inalámbricos puede pasar de una décima de segundo.
///
/// Es la suma de lo que declaran el aparato y su salida. El trozo que coge de cada vez y su margen de seguridad no se suman, porque el reloj de la cola ya
/// los descuenta.
pub fn latency() -> Time {
    let Some(device) = output() else { return 0 };
    let mut streams = [0u32; 8];
    let count = read(device, b"stm#", b"outp", &mut streams);
    let latency = |object, scope| number::<u32>(object, b"ltnc", scope).unwrap_or(0).min(1 << 20) as usize;
    let slowest = streams.iter().take(count).map(|stream| latency(*stream, b"glob")).max().unwrap_or(0);
    let rate = number::<f64>(device, b"nsrt", b"glob").filter(|rate| *rate >= 1.0).unwrap_or(48_000.0);
    to_time(latency(device, b"outp") + slowest, rate as u32)
}
