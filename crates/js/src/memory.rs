//! Cuánta memoria ocupan los programas: para recolectar a tiempo y para pararlos antes de que acaben con la del equipo.
//!
//! Una página hostil, o con un error de lo más corriente, puede pedir memoria sin fin: `while (true) lista.push(lista.slice())`.
//! Quien la abre tiene que sobrevivir, así que se lleva la cuenta de todo lo que puede crecer:
//!
//! - los objetos y los ámbitos cuentan todos lo mismo, una estimación que incluye sus pocas propiedades;
//! - las cadenas, los enteros grandes y las listas de más de un kilobyte cuentan lo que ocupan;
//! - los programas cuentan lo que ocupa su árbol, que es mucho más que su texto;
//! - el anfitrión apunta lo suyo con [`Context::reserve_memory`].
//!
//! La cuenta es de cada hilo y no de cada contexto, porque una cadena no sabe a cuál pertenece.
//!
//! Casi nada de lo que crece está en un sitio que pueda fallar. Por eso, al pasar de cierto nivel solo se adelanta el próximo
//! control: en el siguiente salto o llamada, el motor recolecta y, si no basta, para el programa. Lo que se pide de una vez y puede ser
//! enorme, como un texto, pregunta antes si cabe.

use std::cell::Cell;
use std::ops::{Deref, DerefMut};
use std::rc::Rc;

use crate::gc::Scope;
use crate::{Context, Trace, Tracer};

/// Cada cuántos saltos hacia atrás o llamadas se mira si hay que parar o recolectar, si no se dice otra cosa.
const CHECKPOINT_INTERVAL: u32 = 4096;
/// Memoria nueva que hace falta para que compense buscar basura en ella.
const NEW_ALARM: usize = 8 << 20;
/// Memoria en uso que hace falta para que compense buscarla en toda.
const MIN_FULL_ALARM: usize = 32 << 20;
/// Memoria que puede ocupar un hilo si no se dice otra cosa.
const DEFAULT_LIMIT: usize = 1 << 30;
/// Una lista más pequeña ya va incluida en la estimación del objeto que la tiene.
const MIN_COUNTED: usize = 1024;

/// La cuenta de un hilo.
pub(crate) struct Meter {
    used: Cell<usize>,
    /// Al pasar de aquí toca recolectar. Nunca es más que `full_alarm`.
    alarm: Cell<usize>,
    /// Y al pasar de aquí hay que mirarlo todo, no solo lo nuevo.
    full_alarm: Cell<usize>,
    limit: Cell<usize>,
    /// Saltos y llamadas que faltan para el próximo control.
    pub(crate) fuel: Cell<u32>,
    /// Los que hay entre un control y el siguiente.
    interval: Cell<u32>,
    /// Un programa ha recibido algo falso porque lo de verdad no cabía: no puede seguir.
    is_broken: Cell<bool>,
}

thread_local! {
    static METER: Rc<Meter> = Rc::new(Meter {
        used: Cell::new(0),
        alarm: Cell::new(NEW_ALARM),
        full_alarm: Cell::new(MIN_FULL_ALARM),
        limit: Cell::new(DEFAULT_LIMIT),
        fuel: Cell::new(CHECKPOINT_INTERVAL),
        interval: Cell::new(CHECKPOINT_INTERVAL),
        is_broken: Cell::new(false),
    });
}

impl Meter {
    /// La cuenta de este hilo.
    pub(crate) fn current() -> Rc<Meter> {
        METER.with(Rc::clone)
    }

    /// Descuenta un salto o una llamada. Verdadero si toca control.
    #[inline(always)]
    pub(crate) fn burn(&self) -> bool {
        let left = self.fuel.get().saturating_sub(1);
        self.fuel.set(left);
        left == 0
    }

    pub(crate) fn refuel(&self) {
        self.fuel.set(self.interval.get());
    }

    #[inline]
    pub(crate) fn add(&self, bytes: usize) {
        let used = self.used.get() + bytes;
        self.used.set(used);
        if used > self.alarm.get() {
            // El próximo salto es el del control.
            self.fuel.set(1);
        }
    }

    #[inline]
    pub(crate) fn remove(&self, bytes: usize) {
        self.used.set(self.used.get() - bytes);
    }

    /// Verdadero si hay sitio para `bytes` más.
    pub(crate) fn fits(&self, bytes: usize) -> bool {
        self.used.get().saturating_add(bytes) <= self.limit.get()
    }

    /// Qué toca recolectar.
    pub(crate) fn due(&self) -> Option<Scope> {
        match self.used.get() {
            used if used > self.full_alarm.get() => Some(Scope::All),
            used if used > self.alarm.get() => Some(Scope::New),
            _ => None,
        }
    }

    /// Memoria a partir de la cual hay que parar el programa. No se espera a que se llene del todo: con lo último que queda se pasaría el
    /// tiempo recolectando.
    fn exhaustion(&self) -> usize {
        self.limit.get() - self.limit.get() / 16
    }

    /// Verdadero si hay que parar el programa. Antes de decirlo ya se habrá recolectado todo: `full_alarm` no pasa de ese nivel.
    pub(crate) fn is_exhausted(&self) -> bool {
        self.is_broken.take() || self.used.get() > self.exhaustion()
    }

    /// Verdadero si un programa ha recibido algo falso y aún no se ha parado.
    pub(crate) fn is_broken(&self) -> bool {
        self.is_broken.get()
    }

    /// Decide cuándo volver a recolectar, después de haberlo hecho. Todo, cuando haya el doble de lo que ha quedado: así cada nodo se
    /// examina de media un número fijo de veces, por muchos que haya.
    pub(crate) fn rearm(&self, scope: Scope) {
        if scope == Scope::All {
            self.full_alarm.set((self.used.get() * 2).max(MIN_FULL_ALARM).min(self.exhaustion()));
        }
        self.alarm.set((self.used.get() + NEW_ALARM).min(self.full_alarm.get()));
    }

    fn set_limit(&self, bytes: usize) {
        self.limit.set(bytes);
        self.full_alarm.set(self.full_alarm.get().min(self.exhaustion()));
        self.alarm.set(self.alarm.get().min(self.full_alarm.get()));
    }
}

/// Apunta memoria desde un sitio que no conoce su contexto.
#[inline]
pub(crate) fn add(bytes: usize) {
    // Si el hilo se está cerrando la cuenta ya no existe, y da igual.
    let _ = METER.try_with(|meter| meter.add(bytes));
}

/// Deja de contar una memoria apuntada con [`add`].
#[inline]
pub(crate) fn remove(bytes: usize) {
    let _ = METER.try_with(|meter| meter.remove(bytes));
}

/// Verdadero si hay sitio para `bytes` más.
pub(crate) fn fits(bytes: usize) -> bool {
    METER.try_with(|meter| meter.fits(bytes)).unwrap_or(true)
}

/// Como [`fits`], para lo que no puede fallar: se deja pasar un poco del límite, porque quizá basta con recolectar. Si ni así cabe,
/// devuelve falso, y entonces se puede dar cualquier cosa por resultado: el programa se va a parar en el próximo salto.
pub(crate) fn must_fit(bytes: usize) -> bool {
    let check = |meter: &Rc<Meter>| {
        let is_possible = meter.used.get().saturating_add(bytes) <= meter.limit.get().saturating_mul(3) / 2;
        if !is_possible {
            meter.is_broken.set(true);
            meter.fuel.set(1);
        }
        is_possible
    };
    METER.try_with(check).unwrap_or(true)
}

/// Memoria apuntada a mano, porque el motor no puede saber que existe. Deja de contar al soltarla.
#[derive(Debug)]
pub struct Reservation(usize);

impl Reservation {
    /// Apunta sin preguntar si cabe.
    pub(crate) fn new(bytes: usize) -> Reservation {
        add(bytes);
        Reservation(bytes)
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        remove(self.0);
    }
}

/// Una lista que apunta lo que ocupa. Se lee como cualquier otra; lo que pueda cambiar su capacidad pasa por
/// [`edit`](List::edit).
#[derive(Debug)]
#[repr(transparent)]
pub(crate) struct List<T>(Vec<T>);

impl<T> List<T> {
    /// Lo que hay que apuntar por ella.
    #[inline(always)]
    fn weight(&self) -> usize {
        let bytes = self.0.capacity() * size_of::<T>();
        if bytes < MIN_COUNTED { 0 } else { bytes }
    }

    /// Hace un cambio en la lista.
    #[inline]
    pub(crate) fn edit<R>(&mut self, change: impl FnOnce(&mut Vec<T>) -> R) -> R {
        let before = self.weight();
        let result = change(&mut self.0);
        let after = self.weight();
        if after > before {
            add(after - before);
        } else if after < before {
            remove(before - after);
        }
        result
    }

    #[inline]
    pub(crate) fn push(&mut self, value: T) {
        if self.0.len() < self.0.capacity() {
            self.0.push(value);
        } else {
            self.edit(|items| items.push(value));
        }
    }

    /// Añade varios elementos.
    pub(crate) fn extend(&mut self, items: impl Iterator<Item = T>) {
        self.edit(|list| list.extend(items));
    }

    pub(crate) fn extend_from_slice(&mut self, items: &[T])
    where
        T: Clone,
    {
        self.edit(|list| list.extend_from_slice(items));
    }

    pub(crate) fn capacity(&self) -> usize {
        self.0.capacity()
    }

    pub(crate) fn pop(&mut self) -> Option<T> {
        self.0.pop()
    }

    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }

    /// La vacía. Conserva su memoria si no tiene sitio para más de `max_room` elementos, y devuelve para cuántos. `is_heap` dice si soltar un elemento tiene
    /// algún efecto: casi siempre son todos números, y entonces no hace falta ir de uno en uno.
    #[inline(always)]
    pub(crate) fn empty(&mut self, max_room: usize, is_heap: impl Fn(&T) -> bool) -> usize {
        let room = self.0.capacity();
        if room == 0 {
            return 0;
        }
        if room > max_room {
            drop(self.take());
            return 0;
        }
        if self.0.iter().any(is_heap) {
            self.0.clear();
        } else {
            while let Some(item) = self.0.pop() {
                std::mem::forget(item);
            }
        }
        room
    }

    /// Se asegura de que quepan `needed` elementos en una lista vacía.
    #[inline]
    pub(crate) fn make_room(&mut self, needed: usize) {
        if self.0.capacity() < needed {
            self.edit(|list| list.reserve_exact(needed));
        }
    }

    /// Llena una lista vacía, con sitio para `needed` elementos.
    #[inline]
    pub(crate) fn fill(&mut self, needed: usize, items: impl ExactSizeIterator<Item = T>) {
        self.make_room(needed.max(items.len()));
        self.0.extend(items);
    }

    /// Se la lleva entera y deja una vacía.
    pub(crate) fn take(&mut self) -> Vec<T> {
        self.edit(std::mem::take)
    }
}

impl<T> Default for List<T> {
    fn default() -> List<T> {
        List(Vec::new())
    }
}

impl<T> From<Vec<T>> for List<T> {
    #[inline]
    fn from(items: Vec<T>) -> List<T> {
        let list = List(items);
        let weight = list.weight();
        if weight > 0 {
            add(weight);
        }
        list
    }
}

impl<T> Drop for List<T> {
    #[inline]
    fn drop(&mut self) {
        let weight = self.weight();
        if weight > 0 {
            remove(weight);
        }
    }
}

impl<T> Deref for List<T> {
    type Target = [T];

    #[inline(always)]
    fn deref(&self) -> &[T] {
        &self.0
    }
}

impl<T> DerefMut for List<T> {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut [T] {
        &mut self.0
    }
}

impl<T: Trace> Trace for List<T> {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.0.trace(tracer);
    }
}

impl Context {
    /// Cambia cuánta memoria pueden ocupar los programas de este hilo, sumando todos sus contextos. Al principio es un gigabyte.
    ///
    /// Si uno la pasa y no basta con soltar lo que ya nadie usa, se para igual que cuando lo pide
    /// [`Host::should_stop`](crate::Host::should_stop): ningún `catch` puede seguir pidiendo. Un texto que no cabe es solo un
    /// `RangeError`, como los que pasan de la longitud máxima.
    ///
    /// ```
    /// use faro_js::Context;
    ///
    /// let mut ctx = Context::new();
    /// ctx.set_memory_limit(20 << 20);
    /// let error = ctx.eval("const all = []; for (;;) try { all.push([all.length, {}]); } catch {}").unwrap_err();
    /// assert_eq!(error.to_std_string(&mut ctx).unwrap(), "Out of memory");
    /// assert!(ctx.was_stopped());
    /// ```
    pub fn set_memory_limit(&mut self, bytes: usize) {
        self.meter.set_limit(bytes);
    }

    /// Con `true`, de una función que no se ha llamado solo se guarda su sitio en el texto, y se analiza otra vez si hace falta. Ocupa menos y tarda más. Sin
    /// esto se hace lo mismo, pero solo cuando la memoria crece y con las que llevan un rato sin usarse.
    pub fn set_frugal(&mut self, is_frugal: bool) {
        self.heap().is_frugal.set(is_frugal);
    }

    /// Cambia cada cuántos saltos y llamadas se mira si hay que recolectar y se pregunta a
    /// [`Host::should_stop`](crate::Host::should_stop). Al principio son 4096, que son unas decenas de microsegundos: con menos se puede parar
    /// antes un programa, y todos van más despacio. Vale para todos los contextos de este hilo.
    pub fn set_checkpoint_interval(&mut self, jumps: u32) {
        self.meter.interval.set(jumps.max(1));
        self.meter.refuel();
    }

    /// Memoria que ocupan ahora los programas de este hilo. Es una estimación.
    pub fn memory_used(&self) -> usize {
        self.meter.used.get()
    }

    /// Aparta memoria para algo que el motor no ve, como el contenido de una imagen que solo suelta un objeto de JavaScript. Quien lo
    /// tenga debe conservar la [`Reservation`], y soltarla con él.
    ///
    /// `None` si no cabe, ni siquiera después de recolectar.
    ///
    /// ```
    /// use faro_js::Context;
    ///
    /// let mut ctx = Context::new();
    /// let before = ctx.memory_used();
    /// let pixels = ctx.reserve_memory(64 << 20).unwrap();
    /// assert_eq!(ctx.memory_used(), before + (64 << 20));
    /// drop(pixels);
    /// assert_eq!(ctx.memory_used(), before);
    /// assert!(ctx.reserve_memory(1 << 40).is_none());
    /// ```
    pub fn reserve_memory(&mut self, bytes: usize) -> Option<Reservation> {
        if !self.meter.fits(bytes) {
            self.collect_garbage();
        }
        self.meter.fits(bytes).then(|| Reservation::new(bytes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn used() -> usize {
        Meter::current().used.get()
    }

    #[test]
    fn las_listas_cuentan_su_capacidad() {
        let start = used();
        let mut list = List::default();
        list.push(1_u64);
        assert_eq!(used(), start);
        (0..1000).for_each(|n| list.push(n));
        assert_eq!(used() - start, list.0.capacity() * 8);
        list.edit(|items| items.truncate(3));
        list.edit(Vec::shrink_to_fit);
        assert_eq!(used(), start);
        list.edit(|items| items.resize(5000, 0));
        assert_eq!(used() - start, list.0.capacity() * 8);
        assert_eq!(list.take().len(), 5000);
        assert_eq!(used(), start);
        drop(List::from(vec![0_u8; 1 << 20]));
        assert_eq!(used(), start);
    }

    #[test]
    fn al_pasarse_se_adelanta_el_control() {
        let meter = Meter::current();
        meter.refuel();
        assert!(!meter.burn());
        let held = Reservation::new(NEW_ALARM + 1);
        assert!(meter.due() == Some(Scope::New) && meter.burn());
        meter.rearm(Scope::New);
        meter.refuel();
        assert!(meter.due().is_none() && !meter.burn());
        let more = Reservation::new(MIN_FULL_ALARM);
        assert!(meter.due() == Some(Scope::All) && meter.burn());
        meter.rearm(Scope::All);
        assert!(meter.due().is_none());
        drop((held, more));
    }
}
