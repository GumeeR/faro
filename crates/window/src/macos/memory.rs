//! De dónde sale la memoria: cada pestaña tiene la suya.
//!
//! Con la del sistema, lo de unas pestañas y otras queda mezclado en las mismas hojas, y con que en una hoja quede un trozo en uso ya no se puede devolver:
//! al soltar once páginas de doce se quedaban ocupados 480 MB de huecos. Aquí cada pestaña reserva en sus propias hojas, así que al soltar la página se
//! vacían, y una hoja vacía se devuelve en el acto.
//!
//! - Todos los trozos de una hoja ([`Sheet`]) son del mismo tamaño. Hay hojas de cuatro medidas ([`TIERS`]), según lo que midan sus trozos. Salen de una sola
//!   región de direcciones, y así basta mirar una dirección para saber si es de aquí y dónde empieza su hoja.
//! - Un montón ([`Heap`]) son las hojas de una pestaña. Solo lo toca su hilo, sin cerrojos. Si otro hilo suelta un trozo, lo deja en una lista, `returned`,
//!   que el dueño recoge cuando le hace falta sitio.
//! - Lo que mide más de [`MAX_SIZE`], y todo lo de los hilos que no son de una pestaña, sigue saliendo del sistema.
//!
//! Los montones no se destruyen: puede quedar en ellos algo que la pestaña haya dejado a otros, como lo que va a la caché. Los hereda la siguiente.

use std::alloc::{GlobalAlloc, Layout};
use std::cell::{Cell, UnsafeCell};
use std::ffi::{c_int, c_void};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicPtr, AtomicU32, AtomicUsize, Ordering};

unsafe extern "C" {
    fn malloc(size: usize) -> *mut c_void;
    fn calloc(count: usize, size: usize) -> *mut c_void;
    fn realloc(at: *mut c_void, size: usize) -> *mut c_void;
    fn posix_memalign(out: *mut *mut c_void, align: usize, size: usize) -> c_int;
    fn free(at: *mut c_void);
    fn mmap(at: *mut c_void, size: usize, access: c_int, flags: c_int, file: c_int, offset: i64) -> *mut c_void;
    fn madvise(at: *mut c_void, size: usize, advice: c_int) -> c_int;
    fn os_unfair_lock_lock(lock: *mut u32);
    fn os_unfair_lock_unlock(lock: *mut u32);
}

/// Una medida de hoja.
struct Tier {
    /// Lo que mide, que es una potencia de dos.
    size: usize,
    /// Dónde empiezan las suyas en la región, y cuántas caben. Son solo direcciones: no ocupan nada hasta que se usan.
    start: usize,
    count: usize,
    /// La primera clase de trozos que va en ellas.
    first_class: usize,
    /// Hojas vacías que se guarda cada montón, para no pedir y devolver sin parar la misma.
    kept: usize,
    /// Dónde empiezan las suyas en [`Inside::free`].
    index: usize,
}

const GIB: usize = 1 << 30;
const TIERS: [Tier; 4] = [
    Tier { size: 64 << 10, start: 0, count: 512 << 10, first_class: 0, kept: 16, index: 0 },
    Tier { size: 1 << 20, start: 32 * GIB, count: 32 << 10, first_class: 32, kept: 4, index: 512 << 10 },
    Tier { size: 16 << 20, start: 64 * GIB, count: 4 << 10, first_class: LARGE, kept: 0, index: 544 << 10 },
    Tier { size: 256 << 20, start: 128 * GIB, count: 512, first_class: LARGE + 16, kept: 0, index: 548 << 10 },
];
const REGION_SIZE: usize = 256 * GIB;
/// Todas las hojas de la región.
const SHEETS: usize = (548 << 10) + 512;
/// Desde esta clase, un trozo que se suelta devuelve ya lo que ocupa, aunque en su hoja quede algo.
const LARGE: usize = 48;
/// Lo que ocupa la ficha de una hoja, al principio de ella.
const HEAD: usize = 64;
/// El trozo más grande. Los mayores se los devuelve el sistema a sí mismo sin ayuda.
const MAX_SIZE: usize = 32 << 20;
/// Lo que mide una página de memoria.
const PAGE: usize = 16 << 10;
/// Todos los trozos empiezan en un múltiplo de esto.
const ALIGN: usize = 16;
/// De 16 en 16 hasta 128, y después cuatro tamaños cada vez que se dobla.
const CLASSES: usize = 80;

/// En qué clase cae un tamaño, entre 1 y [`MAX_SIZE`].
const fn class_of(size: usize) -> usize {
    if size <= 128 {
        return size.div_ceil(16) - 1;
    }
    let last = size - 1;
    let power = last.ilog2() as usize;
    8 + (power - 7) * 4 + ((last >> (power - 2)) & 3)
}

/// Lo que miden los trozos de una clase.
const fn size_of_class(class: usize) -> usize {
    if class < 8 {
        return (class + 1) * 16;
    }
    let (power, quarter) = ((class - 8) / 4, (class - 8) % 4);
    (5 + quarter) << (power + 5)
}

/// Qué hojas usa una clase.
#[inline]
const fn tier_of(class: usize) -> usize {
    (class >= TIERS[1].first_class) as usize + (class >= LARGE) as usize + (class >= TIERS[3].first_class) as usize
}

/// Un trozo libre: guarda cuál es el siguiente.
struct Block {
    next: *mut Block,
}

/// La ficha de una hoja. Detrás van sus trozos.
struct Sheet {
    owner: *const Heap,
    /// Los que se han soltado.
    free: *mut Block,
    /// Dónde empieza lo que no se ha usado nunca.
    fresh: u32,
    /// Cuántos trozos hay en uso.
    used: u32,
    class: u32,
    /// Está en la lista de las que tienen sitio.
    is_listed: bool,
    previous: *mut Sheet,
    next: *mut Sheet,
}

const _: () = assert!(size_of::<Sheet>() <= HEAD && size_of_class(CLASSES - 1) == MAX_SIZE);

/// Las hojas de una pestaña.
struct Heap {
    /// Por clases, las que tienen sitio. Se usa la primera.
    open: [Cell<*mut Sheet>; CLASSES],
    /// Por medidas, las vacías que se guarda, enlazadas por `next`, y cuántas son.
    kept: [Cell<*mut Sheet>; TIERS.len()],
    kept_count: [Cell<usize>; TIERS.len()],
    /// Lo que han soltado otros hilos.
    returned: AtomicPtr<Block>,
    /// El siguiente montón sin dueño.
    next: Cell<*mut Heap>,
}

thread_local! {
    /// El montón de este hilo. Nulo, el del sistema.
    static HEAP: Cell<*const Heap> = const { Cell::new(null()) };
}

/// Dónde empieza la región. Cero si aún no se ha pedido, y uno si no se ha podido.
static REGION: AtomicUsize = AtomicUsize::new(0);

/// Lo que comparten todos los montones.
struct Common {
    lock: AtomicU32,
    inside: UnsafeCell<Inside>,
}

struct Inside {
    /// Por medidas, las hojas que se han usado alguna vez.
    count: [usize; TIERS.len()],
    /// Las que se han devuelto, por su número. No se enlazan entre ellas porque al devolverlas pierden lo que tenían.
    free: [u32; SHEETS],
    free_count: [usize; TIERS.len()],
    /// Montones sin dueño.
    heaps: *mut Heap,
}

// SAFETY: a `inside` solo se llega con el cerrojo echado.
unsafe impl Sync for Common {}

static COMMON: Common = Common {
    lock: AtomicU32::new(0),
    inside: UnsafeCell::new(Inside {
        count: [0; TIERS.len()],
        free: [0; SHEETS],
        free_count: [0; TIERS.len()],
        heaps: null_mut(),
    }),
};

/// Hace algo con lo que es de todos. `work` no puede reservar memoria ni fallar con un pánico.
fn with_common<T>(work: impl FnOnce(&mut Inside) -> T) -> T {
    // El `Mutex` de la biblioteca reserva memoria la primera vez, y aquí daría vueltas sin fin.
    // SAFETY: es un cerrojo del sistema bien iniciado (a cero), que suelta quien lo echa; con él echado nadie más ve `inside`.
    unsafe {
        os_unfair_lock_lock(COMMON.lock.as_ptr());
        let out = work(&mut *COMMON.inside.get());
        os_unfair_lock_unlock(COMMON.lock.as_ptr());
        out
    }
}

/// Pide las direcciones de todas las hojas. Todavía no ocupan memoria.
fn reserve_region() -> usize {
    /// La región empieza en un múltiplo de la hoja más grande, y así cada una empieza en un múltiplo de lo que mide.
    const LARGEST: usize = TIERS[3].size;
    const READ_WRITE: c_int = 1 | 2;
    /// Privada, sin archivo, y sin apartarle sitio en el disco.
    const FLAGS: c_int = 0x2 | 0x1000 | 0x40;
    // SAFETY: pide direcciones nuevas; no toca nada que ya exista.
    let at = unsafe { mmap(null_mut(), REGION_SIZE + LARGEST, READ_WRITE, FLAGS, -1, 0) } as usize;
    if at == usize::MAX { 1 } else { at.next_multiple_of(LARGEST) }
}

/// La hoja de un trozo y el propio trozo, si es de aquí.
///
/// De `at` solo se usa la dirección: los dos punteros salen de la región. Con el que se entregó al reservar no se puede tocar nada de fuera del trozo, y el
/// compilador cuenta con ello: si junta este código con el de quien suelta el trozo, puede cambiar de orden lo que se apunta en la ficha.
#[inline]
fn find(at: *mut u8) -> Option<(*mut Sheet, *mut Block)> {
    let region = REGION.load(Ordering::Relaxed);
    let offset = at.addr().wrapping_sub(region);
    if region <= 1 || offset >= REGION_SIZE {
        return None;
    }
    let tier =
        (offset >= TIERS[1].start) as usize + (offset >= TIERS[2].start) as usize + (offset >= TIERS[3].start) as usize;
    let region = std::ptr::with_exposed_provenance_mut::<u8>(region);
    let sheet = region.wrapping_add(offset & !(TIERS[tier].size - 1));
    Some((sheet.cast(), region.wrapping_add(offset).cast()))
}

const REUSABLE: c_int = 7;
const REUSE: c_int = 8;

/// Una hoja sin estrenar o que alguien ha devuelto. Nula si no quedan.
fn take_sheet(tier: usize) -> *mut Sheet {
    let Tier { size, start, count, index, .. } = TIERS[tier];
    let (at, is_old) = with_common(|common| {
        let mut region = REGION.load(Ordering::Relaxed);
        if region == 0 {
            region = reserve_region();
            REGION.store(region, Ordering::Relaxed);
        }
        if region == 1 {
            return (0, false);
        }
        if common.free_count[tier] > 0 {
            common.free_count[tier] -= 1;
            return (region + start + common.free[index + common.free_count[tier]] as usize * size, true);
        }
        if common.count[tier] == count {
            return (0, false);
        }
        common.count[tier] += 1;
        (region + start + (common.count[tier] - 1) * size, false)
    });
    let sheet = std::ptr::with_exposed_provenance_mut::<c_void>(at);
    if is_old {
        // SAFETY: la hoja es de la región y no la usa nadie más. Es para que el sistema vuelva a contarla.
        unsafe { madvise(sheet, size, REUSE) };
    }
    sheet.cast()
}

/// Devuelve al sistema lo que ocupa una hoja vacía. Sus direcciones quedan para la próxima.
fn give_back(sheet: *mut Sheet, tier: usize) {
    let Tier { size, start, index, .. } = TIERS[tier];
    // SAFETY: la hoja es de la región, y ya no hay en ella nada en uso.
    unsafe { madvise(sheet.cast(), size, REUSABLE) };
    let number = (sheet as usize - REGION.load(Ordering::Relaxed) - start) / size;
    with_common(|common| {
        common.free[index + common.free_count[tier]] = number as u32;
        common.free_count[tier] += 1;
    });
}

/// Devuelve lo que ocupa un trozo grande que está libre, o avisa de que se va a volver a usar. El principio no se toca: ahí está el enlace.
///
/// # Safety
///
/// El trozo está libre y es de esa clase.
unsafe fn advise(block: *mut u8, class: usize, advice: c_int) {
    let start = (block as usize).next_multiple_of(PAGE);
    let end = (block as usize + size_of_class(class)) & !(PAGE - 1);
    // SAFETY: son páginas enteras de dentro del trozo, que no usa nadie.
    unsafe { madvise(block.add(start - block as usize).cast(), end - start, advice) };
}

/// Lo que hay que cumplir para llamar a cualquiera de estas funciones: el montón es el de este hilo, o no es de ninguno y nadie más lo está mirando.
impl Heap {
    /// Un trozo de esa clase. Nulo si no queda memoria.
    #[inline]
    unsafe fn take(&self, class: usize) -> *mut u8 {
        let sheet = self.open[class].get();
        if !sheet.is_null() {
            // SAFETY: las hojas de la lista son de este montón, y solo las toca este hilo.
            let block = unsafe { take_from(sheet) };
            if !block.is_null() {
                return block;
            }
        }
        // SAFETY: lo mismo que se pide aquí.
        unsafe { self.take_slowly(class) }
    }

    #[cold]
    unsafe fn take_slowly(&self, class: usize) -> *mut u8 {
        // SAFETY: las hojas de la lista son de este montón; una recién pedida no la conoce nadie más.
        unsafe {
            self.collect();
            loop {
                let sheet = self.open[class].get();
                if sheet.is_null() {
                    break;
                }
                let block = take_from(sheet);
                if !block.is_null() {
                    return block;
                }
                // Está llena. Vuelve a la lista en cuanto se suelte algo de ella.
                self.unlist(sheet);
            }
            let tier = tier_of(class);
            let mut sheet = self.kept[tier].get();
            if sheet.is_null() {
                sheet = take_sheet(tier);
                if sheet.is_null() {
                    return null_mut();
                }
            } else {
                self.kept[tier].set((*sheet).next);
                self.kept_count[tier].set(self.kept_count[tier].get() - 1);
            }
            sheet.write(Sheet {
                owner: self,
                free: null_mut(),
                fresh: HEAD as u32,
                used: 0,
                class: class as u32,
                is_listed: false,
                previous: null_mut(),
                next: null_mut(),
            });
            self.list(sheet);
            take_from(sheet)
        }
    }

    /// Suelta un trozo de una hoja de este montón.
    #[inline]
    unsafe fn put(&self, sheet: *mut Sheet, block: *mut Block) {
        // SAFETY: el trozo estaba en uso y ya no, así que en él se puede guardar el enlace.
        unsafe {
            let class = (*sheet).class as usize;
            (*block).next = (*sheet).free;
            (*sheet).free = block;
            if class >= LARGE {
                advise(block.cast(), class, REUSABLE);
            }
            (*sheet).used -= 1;
            if !(*sheet).is_listed {
                self.list(sheet);
            }
            // La que se está usando se queda, aunque esté vacía.
            if (*sheet).used == 0 && self.open[class].get() != sheet {
                self.unlist(sheet);
                self.retire(sheet);
            }
        }
    }

    /// Recoge lo que han soltado otros hilos.
    unsafe fn collect(&self) {
        let mut block = self.returned.swap(null_mut(), Ordering::Acquire);
        while !block.is_null() {
            // SAFETY: quien lo soltó ya no lo usa, y el enlace lo escribió antes de dejarlo aquí.
            unsafe {
                let next = (*block).next;
                if let Some((sheet, block)) = find(block.cast()) {
                    self.put(sheet, block);
                }
                block = next;
            }
        }
    }

    /// Se guarda una hoja vacía o, si ya tiene bastantes, la devuelve.
    unsafe fn retire(&self, sheet: *mut Sheet) {
        // SAFETY: la hoja es de este montón y no está en ninguna lista.
        unsafe {
            let tier = tier_of((*sheet).class as usize);
            let count = &self.kept_count[tier];
            if count.get() >= TIERS[tier].kept {
                return give_back(sheet, tier);
            }
            count.set(count.get() + 1);
            (*sheet).next = self.kept[tier].replace(sheet);
        }
    }

    /// Devuelve todas las hojas en las que no quede nada.
    unsafe fn trim(&self) {
        // SAFETY: las hojas de las listas son de este montón. La siguiente se mira antes de soltar cada una.
        unsafe {
            self.collect();
            for (class, open) in self.open.iter().enumerate() {
                let mut sheet = open.get();
                while !sheet.is_null() {
                    let next = (*sheet).next;
                    if (*sheet).used == 0 {
                        self.unlist(sheet);
                        give_back(sheet, tier_of(class));
                    }
                    sheet = next;
                }
            }
            for (tier, kept) in self.kept.iter().enumerate() {
                while !kept.get().is_null() {
                    let sheet = kept.get();
                    kept.set((*sheet).next);
                    give_back(sheet, tier);
                }
                self.kept_count[tier].set(0);
            }
        }
    }

    /// La pone detrás de la que se está usando, para que esa se llene antes.
    unsafe fn list(&self, sheet: *mut Sheet) {
        // SAFETY: las hojas de la lista son de este montón, y `sheet` no está en ella.
        unsafe {
            let open = &self.open[(*sheet).class as usize];
            let first = open.get();
            (*sheet).is_listed = true;
            if first.is_null() {
                ((*sheet).previous, (*sheet).next) = (null_mut(), null_mut());
                open.set(sheet);
                return;
            }
            ((*sheet).previous, (*sheet).next) = (first, (*first).next);
            if !(*first).next.is_null() {
                (*(*first).next).previous = sheet;
            }
            (*first).next = sheet;
        }
    }

    unsafe fn unlist(&self, sheet: *mut Sheet) {
        // SAFETY: `sheet` está en la lista, y sus vecinas también son de este montón.
        unsafe {
            let (previous, next) = ((*sheet).previous, (*sheet).next);
            (*sheet).is_listed = false;
            if previous.is_null() {
                self.open[(*sheet).class as usize].set(next);
            } else {
                (*previous).next = next;
            }
            if !next.is_null() {
                (*next).previous = previous;
            }
        }
    }
}

/// Un trozo de esa hoja. Nulo si está llena.
///
/// # Safety
///
/// La hoja es de un montón de este hilo.
#[inline]
unsafe fn take_from(sheet: *mut Sheet) -> *mut u8 {
    // SAFETY: la ficha está iniciada, los trozos libres no los usa nadie, y lo que se estrena cabe en la hoja.
    unsafe {
        let (block, class) = ((*sheet).free, (*sheet).class as usize);
        if !block.is_null() {
            (*sheet).free = (*block).next;
            (*sheet).used += 1;
            if class >= LARGE {
                advise(block.cast(), class, REUSE);
            }
            return block.cast();
        }
        let (at, size) = ((*sheet).fresh as usize, size_of_class(class));
        if at + size > TIERS[tier_of(class)].size {
            return null_mut();
        }
        (*sheet).fresh = (at + size) as u32;
        (*sheet).used += 1;
        sheet.cast::<u8>().add(at)
    }
}

/// La memoria del programa.
#[derive(Debug)]
pub struct Memory;

// SAFETY: un trozo no se entrega dos veces mientras está en uso, mide al menos lo pedido y está alineado; lo demás lo hace el sistema. Aquí no se reserva
// memoria con el asignador ni se falla con un pánico: las cuentas no se desbordan si quien llama cumple lo suyo.
unsafe impl GlobalAlloc for Memory {
    #[inline]
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let (size, align) = (layout.size(), layout.align());
        // SAFETY: `size` no es cero, porque lo promete quien llama, y el montón es el de este hilo.
        unsafe {
            if align > ALIGN {
                let mut at = null_mut();
                return if posix_memalign(&raw mut at, align, size) == 0 { at.cast() } else { null_mut() };
            }
            if size <= MAX_SIZE
                && let Some(heap) = HEAP.get().as_ref()
            {
                let block = heap.take(class_of(size));
                if !block.is_null() {
                    return block;
                }
            }
            malloc(size).cast()
        }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: como en `alloc`. Lo recién reservado mide al menos `size`.
        unsafe {
            if layout.align() <= ALIGN && (layout.size() > MAX_SIZE || HEAP.get().is_null()) {
                // El sistema suele tener ya a cero lo grande.
                return calloc(1, layout.size()).cast();
            }
            let at = self.alloc(layout);
            if !at.is_null() {
                at.write_bytes(0, layout.size());
            }
            at
        }
    }

    #[inline]
    unsafe fn dealloc(&self, at: *mut u8, _: Layout) {
        // SAFETY: salió de `alloc` y nadie lo usa ya. Mientras un trozo está en uso su hoja no cambia de dueño, así que se puede mirar desde cualquier hilo;
        // y los montones no se destruyen nunca.
        unsafe {
            let Some((sheet, block)) = find(at) else { return free(at.cast()) };
            let owner = (*sheet).owner;
            if std::ptr::eq(owner, HEAP.get()) {
                return (*owner).put(sheet, block);
            }
            let returned = &(*owner).returned;
            let mut first = returned.load(Ordering::Relaxed);
            loop {
                (*block).next = first;
                match returned.compare_exchange_weak(first, block, Ordering::Release, Ordering::Relaxed) {
                    Ok(_) => return,
                    Err(now) => first = now,
                }
            }
        }
    }

    unsafe fn realloc(&self, at: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        // SAFETY: `at` salió de `alloc` con ese `layout`, y se copia lo que cabe en los dos.
        unsafe {
            let is_ours = find(at).is_some();
            if !is_ours && layout.align() <= ALIGN {
                return realloc(at.cast(), size).cast();
            }
            if is_ours && size <= MAX_SIZE && class_of(size) == class_of(layout.size()) {
                return at;
            }
            let new = self.alloc(Layout::from_size_align_unchecked(size, layout.align()));
            if !new.is_null() {
                new.copy_from_nonoverlapping(at, layout.size().min(size));
                self.dealloc(at, layout);
            }
            new
        }
    }
}

/// Mientras dure `work`, lo que reserve este hilo sale de un montón solo para él. Al terminar se devuelve lo que haya quedado libre.
pub fn with_own_memory<T>(work: impl FnOnce() -> T) -> T {
    /// Deja el montón para otro aunque falle lo de dentro.
    struct Loan(*mut Heap, *const Heap);
    impl Drop for Loan {
        fn drop(&mut self) {
            HEAP.set(self.1);
            // SAFETY: el montón ha dejado de ser de este hilo, y aún no se ha dejado a nadie.
            unsafe { (*self.0).trim() };
            leave(self.0);
        }
    }
    let heap = with_common(|common| {
        let heap = common.heaps;
        // SAFETY: los montones de la lista existen, y con el cerrojo echado nadie más la toca.
        unsafe { heap.as_ref() }.inspect(|heap| common.heaps = heap.next.get());
        heap
    });
    // SAFETY: a cero, un montón está vacío: listas nulas y ninguna cuenta.
    let heap = if heap.is_null() { unsafe { calloc(1, size_of::<Heap>()) }.cast() } else { heap };
    if heap.is_null() {
        return work();
    }
    let _loan = Loan(heap, HEAP.replace(heap));
    work()
}

/// Deja un montón para la próxima pestaña.
fn leave(heap: *mut Heap) {
    // SAFETY: el montón existe y es de quien llama hasta que queda en la lista.
    with_common(|common| unsafe { (*heap).next.set(std::mem::replace(&mut common.heaps, heap)) });
}

/// Devuelve lo que otros hayan soltado de las pestañas que ya no están.
pub(super) fn trim_spare() {
    let mut heap = with_common(|common| std::mem::replace(&mut common.heaps, null_mut()));
    while !heap.is_null() {
        // SAFETY: al sacarlos de la lista, los montones son de este hilo hasta que se dejan otra vez.
        let next = unsafe {
            (*heap).trim();
            (*heap).next.get()
        };
        leave(heap);
        heap = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    #[test]
    fn cada_tamano_cae_en_la_clase_mas_justa() {
        for size in (1..=20_000).chain((20_000..=MAX_SIZE).step_by(4061)).chain([MAX_SIZE]) {
            let class = class_of(size);
            assert!(class < CLASSES && size_of_class(class) >= size, "{size}");
            assert!(class == 0 || size_of_class(class - 1) < size, "{size}");
            assert_eq!(size_of_class(class) % ALIGN, 0);
        }
    }

    /// Un trozo relleno con su propio número, para ver si alguien lo pisa.
    struct Piece(*mut u8, Layout, u8);

    // SAFETY: es el único que conoce ese trozo.
    unsafe impl Send for Piece {}

    impl Piece {
        fn new(size: usize, align: usize, mark: u8) -> Piece {
            let layout = Layout::from_size_align(size, align).expect("vale");
            // SAFETY: el tamaño no es cero, y se escribe solo lo que se ha pedido.
            unsafe {
                let at = if mark.is_multiple_of(3) { Memory.alloc_zeroed(layout) } else { Memory.alloc(layout) };
                assert!(!at.is_null() && (at as usize).is_multiple_of(align));
                assert!(!mark.is_multiple_of(3) || (0..size).all(|i| *at.add(i) == 0), "tenía que estar a cero");
                at.write_bytes(mark, size);
                Piece(at, layout, mark)
            }
        }

        fn check(&self, size: usize) {
            // SAFETY: se lee lo que se escribió.
            assert!(unsafe { (0..size).all(|i| *self.0.add(i) == self.2) }, "alguien ha escrito encima");
        }

        fn resize(&mut self, size: usize) {
            // SAFETY: el trozo se reservó con ese `Layout`.
            unsafe { self.0 = Memory.realloc(self.0, self.1, size) };
            self.check(size.min(self.1.size()));
            self.1 = Layout::from_size_align(size, self.1.align()).expect("vale");
            // SAFETY: ahora mide eso.
            unsafe { self.0.write_bytes(self.2, size) };
        }
    }

    impl Drop for Piece {
        fn drop(&mut self) {
            self.check(self.1.size());
            // SAFETY: el trozo se reservó con ese `Layout`, y no se vuelve a usar.
            unsafe { Memory.dealloc(self.0, self.1) };
        }
    }

    /// Números que parecen al azar, siempre los mismos.
    struct Dice(u64);
    impl Dice {
        fn roll(&mut self, below: usize) -> usize {
            self.0 = self.0.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(0x1405_7B7E_F767_814F);
            (self.0 >> 33) as usize % below
        }
    }

    #[test]
    fn varios_hilos_reservan_y_sueltan_lo_suyo_y_lo_de_otros() {
        let (senders, receivers): (Vec<_>, Vec<_>) = (0..4).map(|_| channel::<Piece>()).unzip();
        std::thread::scope(|scope| {
            for (number, mail) in receivers.into_iter().enumerate() {
                let senders = senders.clone();
                scope.spawn(move || {
                    let work = || {
                        let mut dice = Dice(number as u64 + 1);
                        let mut held: Vec<Piece> = Vec::new();
                        for turn in 0..60_000 {
                            let size = 1 + match dice.roll(10) {
                                0 => {
                                    let most = [30_000, 300_000, 3_000_000][dice.roll(12).saturating_sub(9)];
                                    dice.roll(most)
                                }
                                1..4 => dice.roll(10_000),
                                _ => dice.roll(200),
                            };
                            match dice.roll(8) {
                                0..4 => held.push(Piece::new(size, 1 << dice.roll(8), turn as u8)),
                                4 if !held.is_empty() => {
                                    let at = dice.roll(held.len());
                                    held[at].resize(size);
                                }
                                5 if !held.is_empty() => {
                                    let piece = held.swap_remove(dice.roll(held.len()));
                                    let _ = senders[dice.roll(4)].send(piece);
                                }
                                _ if !held.is_empty() => drop(held.swap_remove(dice.roll(held.len()))),
                                _ => {}
                            }
                            if turn % 64 == 0 {
                                mail.try_iter().for_each(drop);
                            }
                            if held.len() > 3000 {
                                held.truncate(500);
                            }
                        }
                    };
                    // Uno de los cuatro usa la memoria del sistema.
                    if number == 0 { work() } else { with_own_memory(work) }
                });
            }
        });
    }

    #[test]
    fn lo_de_una_pestana_vuelve_aunque_otra_siga_y_lo_ultimo_lo_suelte_un_tercero() {
        let sheets = || with_common(|common| common.count[0] - common.free_count[0]);
        let (kept, left) = with_own_memory(|| {
            let other = std::thread::spawn(|| {
                with_own_memory(|| {
                    let mut all: Vec<Piece> = (0..200_000).map(|i| Piece::new(100, 8, i as u8)).collect();
                    let during = with_common(|common| common.count[0] - common.free_count[0]);
                    assert!(during >= 300, "20 MB en {during} hojas");
                    // Se queda uno de cada muchos, como lo que va a la caché.
                    let kept: Vec<Piece> = all.drain(..).step_by(20_000).collect();
                    kept
                })
            });
            (other.join().expect("no falla"), Piece::new(100, 8, 1))
        });
        // Otras pruebas usan sus hojas a la vez, así que solo se mira dónde han quedado estas.
        let mine: std::collections::BTreeSet<_> = kept.iter().filter_map(|piece| Some(find(piece.0)?.0)).collect();
        assert!(!mine.is_empty() && mine.len() <= kept.len());
        let before = sheets();
        drop((kept, left));
        trim_spare();
        let freed = |common: &mut Inside| {
            let region = REGION.load(Ordering::Relaxed);
            let numbers = &common.free[..common.free_count[0]];
            let number = |sheet: &*mut Sheet| ((*sheet as usize - region) / TIERS[0].size) as u32;
            mine.iter().map(number).filter(|number| numbers.contains(number)).count()
        };
        let freed = with_common(freed);
        assert!(freed > 0 || sheets() < before, "no se ha devuelto nada");
    }
}
