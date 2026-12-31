//! Memoria en la que se puede escribir código y ejecutarlo.
//!
//! macOS no deja que una página se pueda escribir y ejecutar a la vez. Con `MAP_JIT`, cada hilo elige cuál de las dos cosas puede hacer con todas las suyas, y
//! solo se pueden escribir mientras dura [`Space::add`] o [`Space::redirect`].
//!
//! Cada hilo reserva un tramo de direcciones de una vez, y de ahí salen todos sus programas: así están siempre lo bastante cerca para saltar de uno a otro con
//! una sola instrucción. Reservar no gasta memoria; solo la gastan las páginas que se llegan a usar.

use std::cell::RefCell;
use std::ffi::{c_int, c_void};
use std::rc::Rc;

unsafe extern "C" {
    fn mmap(at: *mut c_void, size: usize, access: c_int, flags: c_int, file: c_int, offset: i64) -> *mut c_void;
    fn munmap(at: *mut c_void, size: usize) -> c_int;
    fn pthread_jit_write_protect_np(enabled: c_int);
    fn sys_icache_invalidate(start: *mut c_void, size: usize);
}

/// Lo que puede ocupar el código de un hilo. Un salto llega a cuatro veces más lejos.
const REGION: usize = 32 << 20;
/// Lo que se da de una vez a cada programa.
const BLOCK: usize = 4 << 10;

thread_local! {
    static ARENA: RefCell<Option<Rc<Arena>>> = const { RefCell::new(None) };
}

/// Las direcciones reservadas de un hilo.
#[derive(Debug)]
struct Arena {
    start: *mut c_void,
    blocks: RefCell<Blocks>,
}

#[derive(Debug, Default)]
struct Blocks {
    /// Los que ya se han dado alguna vez.
    used: usize,
    /// Los que se han devuelto.
    free: Vec<usize>,
}

impl Arena {
    /// La de este hilo. `None` si el sistema no la da.
    fn current() -> Option<Rc<Arena>> {
        ARENA.with_borrow_mut(|arena| {
            if arena.is_none() {
                const ALL: c_int = 1 | 2 | 4;
                /// Privada, sin archivo, y para código recién escrito.
                const FLAGS: c_int = 0x2 | 0x1000 | 0x800;
                // SAFETY: pide memoria nueva; no toca nada que ya exista.
                let start = unsafe { mmap(std::ptr::null_mut(), REGION, ALL, FLAGS, -1, 0) };
                if start.addr() == usize::MAX {
                    return None;
                }
                *arena = Some(Rc::new(Arena { start, blocks: RefCell::default() }));
            }
            arena.clone()
        })
    }

    fn take(&self) -> Option<usize> {
        let mut blocks = self.blocks.borrow_mut();
        if let Some(block) = blocks.free.pop() {
            return Some(block);
        }
        let block = blocks.used;
        if (block + 1) * BLOCK > REGION {
            return None;
        }
        blocks.used += 1;
        Some(block)
    }
}

impl Drop for Arena {
    fn drop(&mut self) {
        // SAFETY: es la memoria que se pidió, y cada programa que hay en ella la mantiene viva: ya no queda ninguno.
        unsafe { munmap(self.start, REGION) };
    }
}

/// Sitio para el código de un programa, que se puede ir escribiendo por partes. Al soltarlo, otro podrá usarlo.
#[derive(Debug)]
pub struct Space {
    arena: Rc<Arena>,
    blocks: Vec<usize>,
    /// Octetos usados del último bloque.
    used: usize,
}

impl Space {
    /// Lo más que puede ocupar cada parte.
    pub const MAX_PART: usize = BLOCK;

    /// Un sitio vacío. `None` si el sistema no deja ejecutar código recién escrito.
    pub fn new() -> Option<Space> {
        Some(Space { arena: Arena::current()?, blocks: Vec::new(), used: BLOCK })
    }

    /// Dónde empezará la próxima parte, si ocupa `size` octetos. `None` si no hay sitio.
    pub fn reserve(&mut self, size: usize) -> Option<usize> {
        if size > BLOCK {
            return None;
        }
        if self.used + size > BLOCK {
            self.blocks.push(self.arena.take()?);
            self.used = 0;
        }
        Some(self.arena.start.addr() + self.blocks.last()? * BLOCK + self.used)
    }

    /// Escribe la parte para la que se acaba de [reservar](Self::reserve) sitio.
    pub fn add(&mut self, code: &[u32]) -> Option<usize> {
        let size = size_of_val(code);
        let at = self.reserve(size)?;
        self.used += size;
        self.write(at, code);
        Some(at)
    }

    /// Cambia la instrucción que hay en `at` por un salto a `to`. Las dos direcciones tienen que ser de este hilo, y `at` de este programa.
    pub fn redirect(&mut self, at: usize, to: usize) {
        let start = self.arena.start.addr();
        assert!(self.blocks.contains(&(at.wrapping_sub(start) / BLOCK)), "la instrucción no es de este programa");
        assert!((start..start + REGION).contains(&to), "el destino no es código");
        let distance = (to as i64 - at as i64) / 4;
        self.write(at, &[0x1400_0000 | (distance as u32 & 0x03FF_FFFF)]);
    }

    fn write(&self, at: usize, code: &[u32]) {
        let size = size_of_val(code);
        let offset = at - self.arena.start.addr();
        assert!(at.is_multiple_of(4) && offset + size <= REGION);
        // SAFETY: cabe en la región, y esa parte es de este programa. Mientras se escribe, este hilo no ejecuta nada de ahí: solo copia. Después se vuelve a dejar
        // ejecutable y se avisa al procesador de que las instrucciones son otras.
        unsafe {
            let place = self.arena.start.byte_add(offset);
            pthread_jit_write_protect_np(0);
            place.cast::<u32>().copy_from_nonoverlapping(code.as_ptr(), code.len());
            pthread_jit_write_protect_np(1);
            sys_icache_invalidate(place, size);
        }
    }

    /// Llama a la función que empieza en `at`, con dos números en `x0` y `x1`. Devuelve `x0`.
    ///
    /// # Safety
    ///
    /// En `at` tiene que empezar algo escrito con [`add`](Self::add), en este hilo y en un programa que siga vivo, que se pueda llamar como una función de C con esos
    /// argumentos; y hay que cumplir lo que pida lo que haga con ellos.
    pub unsafe fn enter(at: usize, a: usize, b: usize) -> u64 {
        // SAFETY: lo promete quien llama.
        unsafe {
            let function: unsafe extern "C" fn(usize, usize) -> u64 =
                std::mem::transmute(std::ptr::with_exposed_provenance::<c_void>(at));
            function(a, b)
        }
    }

    /// Lo que ocupa.
    pub fn size(&self) -> usize {
        self.blocks.len() * BLOCK
    }
}

impl Drop for Space {
    fn drop(&mut self) {
        self.arena.blocks.borrow_mut().free.append(&mut self.blocks);
    }
}
