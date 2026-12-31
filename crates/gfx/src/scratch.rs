//! Memoria de trabajo que se reutiliza de un dibujo a otro.
//!
//! Crear un lienzo o una máscara no debe costar una docena de reservas: se hace para cada operación de un `<canvas>` y para
//! cada letra. La que se suelta queda en el hilo para quien venga después.

use std::cell::RefCell;
use std::ops::{Deref, DerefMut};

use crate::coverage::Row;
use crate::raster::Scanner;

/// Las listas que hacen falta para dibujar una figura.
#[derive(Debug, Default)]
pub(crate) struct Scratch {
    pub scanner: Scanner,
    pub row: Row,
    pub clipped: Row,
    pub bytes: Vec<u8>,
}

impl Scratch {
    fn recycle(&mut self) {
        let Scratch { scanner, row, clipped, bytes } = self;
        scanner.recycle();
        row.recycle();
        clipped.recycle();
        recycle(bytes);
    }
}

thread_local! {
    static IDLE: RefCell<Vec<Scratch>> = const { RefCell::new(Vec::new()) };
}

/// Memorias de trabajo que se guardan por hilo. Casi siempre hay un solo lienzo dibujando.
const MAX_IDLE: usize = 4;

/// Lo que puede ocupar, en bytes, cada lista que se conserva. Un dibujo enorme no debe dejar ocupada su memoria para siempre.
const MAX_KEPT: usize = 1 << 22;

/// Vacía una lista y la conserva, salvo que ocupe demasiado.
pub(crate) fn recycle<T>(list: &mut Vec<T>) {
    list.clear();
    if list.capacity() * size_of::<T>() > MAX_KEPT {
        *list = Vec::new();
    }
}

/// Tamaño, en bytes, a partir del cual no se deja que una lista crezca sola.
const LARGE: usize = 1 << 20;

/// Hace sitio para otros `more` elementos en una lista que puede llegar a ser grande.
///
/// `Vec` estira el bloque que tiene, y el asignador de macOS guarda sin reutilizarlos decenas de los bloques de varios megas
/// que se han estirado y después se sueltan: con una figura complicada que se dibuja en cada fotograma serían cientos de
/// megas. Aquí se pide otro bloque de un tamaño redondo y se copia, y así son siempre los mismos y vuelven a servir.
#[inline]
pub(crate) fn make_room<T>(list: &mut Vec<T>, more: usize) {
    let needed = list.len() + more;
    if needed > list.capacity() && needed * size_of::<T>() > LARGE {
        let mut larger = Vec::with_capacity(needed.next_power_of_two());
        larger.append(list);
        *list = larger;
    }
}

/// Una memoria de trabajo prestada, que se devuelve al soltarla.
pub(crate) struct Loan(Scratch);

impl Loan {
    pub fn new() -> Loan {
        Loan(IDLE.with_borrow_mut(Vec::pop).unwrap_or_default())
    }
}

impl Deref for Loan {
    type Target = Scratch;

    fn deref(&self) -> &Scratch {
        &self.0
    }
}

impl DerefMut for Loan {
    fn deref_mut(&mut self) -> &mut Scratch {
        &mut self.0
    }
}

impl Drop for Loan {
    fn drop(&mut self) {
        let mut scratch = std::mem::take(&mut self.0);
        scratch.recycle();
        // Si el hilo se está cerrando, la memoria se libera sin más.
        let _ = IDLE.try_with(|idle| {
            let mut idle = idle.borrow_mut();
            if idle.len() < MAX_IDLE {
                idle.push(scratch);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn se_reutiliza_la_memoria_pero_no_la_de_un_dibujo_enorme() {
        let mut loan = Loan::new();
        loan.bytes.reserve_exact(1000);
        drop(loan);
        let mut loan = Loan::new();
        assert!(loan.bytes.capacity() >= 1000, "es la misma");
        loan.bytes.resize(MAX_KEPT + 1, 0);
        drop(loan);
        let loan = Loan::new();
        assert_eq!(loan.bytes.capacity(), 0);
        let many: Vec<_> = (0..20).map(|_| Loan::new()).collect();
        drop(many);
        assert_eq!(IDLE.with_borrow(Vec::len), MAX_IDLE);
    }

    #[test]
    fn una_lista_grande_crece_en_tamanos_redondos() {
        let mut list: Vec<u64> = vec![1, 2, 3];
        make_room(&mut list, 100);
        assert!(list.capacity() < 100, "de las pequeñas se encarga `Vec`");
        make_room(&mut list, 200_000);
        assert_eq!((list.len(), list.capacity()), (3, 1 << 18));
        list.resize(1 << 18, 7);
        let before = list.as_ptr();
        make_room(&mut list, 0);
        assert_eq!(list.as_ptr(), before, "si cabe, no se toca");
        make_room(&mut list, 1);
        assert_eq!((list.len(), list.capacity(), list[2], list[3]), (1 << 18, 1 << 19, 3, 7));
    }
}
