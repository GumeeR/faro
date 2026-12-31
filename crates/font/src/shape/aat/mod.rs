//! Composición con las tablas de Apple.
//!
//! `morx` sustituye glifos y `kerx` los coloca, las dos con máquinas de estados. Aquí está el recorrido común; lo que
//! hace cada transición está en [`morx`] y [`kerx`](super::kern).

pub(crate) mod features;
pub(crate) mod morx;

use super::buffer::Buffer;
use crate::tables::aat::{DONT_ADVANCE, Entry, Machine, START_OF_TEXT, Wakers, class};

pub(crate) use features::Selection;

/// Lo que cambia de una tabla a otra al recorrer el texto con una máquina.
pub(crate) trait Transition {
    /// Verdadero si la tabla cambia los glifos en su sitio. Falso si puede poner o quitar.
    const IN_PLACE: bool;
    /// Verdadero si la transición hace algo más que cambiar de estado.
    fn acts(&self, buffer: &Buffer, entry: &Entry) -> bool;
    fn apply(&mut self, buffer: &mut Buffer, entry: &Entry);
}

/// Pasa todo el texto por una máquina.
pub(crate) fn drive<T: Transition>(machine: &Machine, wakers: &Wakers, buffer: &mut Buffer, table: &mut T) {
    if T::IN_PLACE {
        buffer.idx = 0;
    } else {
        buffer.begin_output();
    }
    let advance = |buffer: &mut Buffer| if T::IN_PLACE { buffer.idx += 1 } else { buffer.next_glyph() };
    let mut state = START_OF_TEXT;
    loop {
        if state == START_OF_TEXT && wakers.others_do_nothing {
            // Lo normal es que la máquina repose: a casi ninguna letra le afecta.
            while buffer.idx < buffer.len() && !wakers.glyphs.contains(buffer.cur().code) {
                advance(buffer);
            }
        }
        let at_end = buffer.idx >= buffer.len();
        let class = if at_end { class::END_OF_TEXT } else { machine.class(buffer.cur().code) };
        let entry = machine.entry(state, class);
        if !at_end && buffer.before_len() > 0 && !is_safe_to_break(machine, buffer, table, state, class, &entry) {
            buffer.unsafe_to_break_around(buffer.before_len() - 1, buffer.idx + 1);
        }
        table.apply(buffer, &entry);
        state = entry.next;
        if buffer.idx >= buffer.len() {
            break;
        }
        // Una fuente mal hecha puede no avanzar nunca: el presupuesto la obliga.
        if entry.flags & DONT_ADVANCE == 0 || !buffer.spend(1) {
            advance(buffer);
        }
    }
    if !T::IN_PLACE {
        buffer.end_output();
    }
}

/// Verdadero si partir el texto delante del glifo actual daría el mismo resultado.
fn is_safe_to_break<T: Transition>(
    machine: &Machine,
    buffer: &Buffer,
    table: &T,
    state: u16,
    class: u16,
    entry: &Entry,
) -> bool {
    if table.acts(buffer, entry) {
        return false;
    }
    // O la máquina ya estaba en reposo, o vuelve a él sin gastar el glifo, o desde el reposo acabaría igual.
    let waits = |e: &Entry| e.flags & DONT_ADVANCE;
    if state != START_OF_TEXT && !(waits(entry) != 0 && entry.next == START_OF_TEXT) {
        let fresh = machine.entry(START_OF_TEXT, class);
        if table.acts(buffer, &fresh) || fresh.next != entry.next || waits(&fresh) != waits(entry) {
            return false;
        }
    }
    // Y acabar el texto justo antes no hace nada.
    !table.acts(buffer, &machine.entry(state, class::END_OF_TEXT))
}
