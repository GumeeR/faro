//! Leer caracteres del texto: uno, una repetición de uno, una cadena de un conjunto o lo que encontró un grupo.

use super::{Machine, Pending, UNSET};
use crate::ast::UNLIMITED;
use crate::error::MatchError;
use crate::fold::canonicalize;
use crate::input::Text;
use crate::parser::{is_lead, is_trail, join_surrogates};
use crate::program::{Op, Pc, Reference, SimpleLoop, Single, StringSet};

impl<T: Text> Machine<'_, T> {
    /// El carácter que empieza en `at` y dónde acaba: una unidad o, en modo Unicode, un código.
    #[inline]
    pub(super) fn item(&self, at: usize) -> Option<(u32, usize)> {
        if at >= self.text.len() {
            return None;
        }
        let unit = self.text.unit(at);
        if self.program.unicode && is_lead(unit) && at + 1 < self.text.len() {
            let trail = self.text.unit(at + 1);
            if is_trail(trail) {
                return Some((join_surrogates(unit, trail), at + 2));
            }
        }
        Some((unit.into(), at + 1))
    }

    /// El que acaba en `at` y dónde empieza.
    #[inline]
    pub(super) fn item_before(&self, at: usize) -> Option<(u32, usize)> {
        let unit = self.text.unit(at.checked_sub(1)?);
        if self.program.unicode && is_trail(unit) && at >= 2 {
            let lead = self.text.unit(at - 2);
            if is_lead(lead) {
                return Some((join_surrogates(lead, unit), at - 2));
            }
        }
        Some((unit.into(), at - 1))
    }

    /// Si `at` parte por la mitad un carácter de los que ocupan dos unidades. En modo Unicode nada puede empezar ni acabar ahí.
    pub(super) fn is_inside_item(&self, at: usize) -> bool {
        self.program.unicode
            && at > 0
            && at < self.text.len()
            && is_trail(self.text.unit(at))
            && is_lead(self.text.unit(at - 1))
    }

    /// El final de la siguiente vuelta de un bucle simple, si puede darla.
    #[inline]
    fn step(&self, single: Single, at: usize) -> Option<usize> {
        match single {
            Single::Unit(unit) => (at < self.text.len() && self.text.unit(at) == unit).then_some(at + 1),
            Single::Class(class) => {
                let (c, after) = self.item(at)?;
                self.program.classes[class as usize].contains(c).then_some(after)
            }
        }
    }

    pub(super) fn simple_loop(&mut self, pc: Pc, id: u32, start: usize) -> Result<Option<(Pc, usize)>, MatchError> {
        let entry = &self.program.simple_loops[id as usize];
        let mut at = start;
        for _ in 0..entry.min {
            let Some(after) = self.step(entry.single, at) else { return Ok(None) };
            at = after;
        }
        let low = at;
        if !entry.greedy {
            let left = if entry.max == UNLIMITED { UNLIMITED } else { entry.max - entry.min };
            self.spend((at - start) as u64)?;
            return Ok(self.settle_lazy(entry, pc, at, left));
        }
        let mut left = if entry.max == UNLIMITED { UNLIMITED } else { entry.max - entry.min };
        while left > 0
            && let Some(after) = self.step(entry.single, at)
        {
            at = after;
            left -= u32::from(left != UNLIMITED);
        }
        self.spend((at - start) as u64)?;
        Ok(self.settle_greedy(entry, pc, low, at))
    }

    /// El último sitio entre `low` y `at` donde merece la pena seguir. Apunta los que quedan por debajo.
    fn settle_greedy(&mut self, entry: &SimpleLoop, pc: Pc, low: usize, mut at: usize) -> Option<(Pc, usize)> {
        if let Some(next) = entry.next {
            while at == self.text.len() || self.text.unit(at) != next {
                if at <= low {
                    return None;
                }
                at = self.item_before(at)?.1;
            }
        }
        if at > low {
            self.pending.push(Pending::Greedy { pc, low: low as u32, at: at as u32 });
        }
        Some((pc + 1, at))
    }

    pub(super) fn shrink_greedy(&mut self, pc: Pc, low: usize, at: usize) -> Option<(Pc, usize)> {
        let before = self.item_before(at)?.1;
        self.settle_greedy(self.entry(pc), pc, low, before)
    }

    /// El primer sitio a partir de `at` donde merece la pena seguir. Apunta que puede haber más.
    fn settle_lazy(&mut self, entry: &SimpleLoop, pc: Pc, mut at: usize, mut left: u32) -> Option<(Pc, usize)> {
        if let Some(next) = entry.next {
            // Cada carácter recorrido cuenta como un paso. Si se acaban, lo descubre la siguiente instrucción.
            while at == self.text.len() || self.text.unit(at) != next {
                if left == 0 {
                    return None;
                }
                self.steps_left = self.steps_left.saturating_sub(1);
                at = self.step(entry.single, at)?;
                left -= u32::from(left != UNLIMITED);
            }
        }
        if left > 0 {
            self.pending.push(Pending::Lazy { pc, at: at as u32, left });
        }
        Some((pc + 1, at))
    }

    pub(super) fn grow_lazy(&mut self, pc: Pc, at: usize, left: u32) -> Option<(Pc, usize)> {
        let entry = self.entry(pc);
        let after = self.step(entry.single, at)?;
        self.settle_lazy(entry, pc, after, left - u32::from(left != UNLIMITED))
    }

    pub(super) fn strings(&mut self, set: &StringSet, next: Pc, start: usize) -> Option<usize> {
        // Se avanza letra a letra estrechando el tramo de cadenas que empiezan así. Cada vez que una acaba, es un final posible.
        let mut best = set.has_empty.then_some(start);
        let mut candidates = &set.strings[..];
        let mut at = start;
        let mut length = 0;
        while let Some((c, after)) = if set.backward { self.item_before(at) } else { self.item(at) } {
            let is_single = length == 0 && self.program.classes[set.singles as usize].contains(c);
            let c = if set.ignore_case { canonicalize(c, true) } else { c };
            let from = candidates.partition_point(|s| s.get(length).is_none_or(|&other| other < c));
            let to = candidates.partition_point(|s| s.get(length).is_none_or(|&other| other <= c));
            candidates = &candidates[from..to];
            at = after;
            length += 1;
            if is_single || candidates.first().is_some_and(|s| s.len() == length) {
                // Los más cortos se prueban después, así que van antes a la pila.
                if let Some(shorter) = best.replace(at) {
                    self.pending.push(Pending::Resume { pc: next, at: shorter as u32 });
                }
            }
            if candidates.is_empty() {
                break;
            }
        }
        best
    }

    /// Lee otra vez lo que encontró un grupo. Si no ha participado, vale por el texto vacío.
    pub(super) fn reference(&mut self, reference: &Reference, at: usize) -> Result<Option<usize>, MatchError> {
        let ranges = reference.groups.iter().map(|&group| {
            let register = 2 * group as usize;
            (self.registers[register], self.registers[register + 1])
        });
        let Some((start, end)) = ranges.into_iter().find(|&(start, end)| start != UNSET && end != UNSET) else {
            return Ok(Some(at));
        };
        let (start, length) = (start as usize, (end - start) as usize);
        let from = if reference.backward { at.checked_sub(length) } else { Some(at) };
        let Some(from) = from.filter(|from| from + length <= self.text.len()) else { return Ok(None) };
        self.spend(length as u64)?;
        let is_same = if !reference.ignore_case {
            (0..length).all(|i| self.text.unit(start + i) == self.text.unit(from + i))
        } else if self.program.unicode {
            self.are_equivalent(start, from, length)
        } else {
            let folded = |at| canonicalize(self.text.unit(at).into(), false);
            (0..length).all(|i| folded(start + i) == folded(from + i))
        };
        let to = if reference.backward { from } else { from + length };
        Ok((is_same && !self.is_inside_item(to)).then_some(to))
    }

    /// Compara dos trozos sin distinguir mayúsculas, carácter a carácter. Los equivalentes ocupan siempre lo mismo.
    fn are_equivalent(&self, mut a: usize, mut b: usize, length: usize) -> bool {
        let end = a + length;
        while a < end {
            match (self.item(a), self.item(b)) {
                (Some((x, after_a)), Some((y, after_b))) if canonicalize(x, true) == canonicalize(y, true) => {
                    (a, b) = (after_a, after_b);
                }
                _ => return false,
            }
        }
        a == end
    }
}

impl<'a, T> Machine<'a, T> {
    /// El bucle simple que hay en la instrucción `pc`.
    fn entry(&self, pc: Pc) -> &'a SimpleLoop {
        let Op::Simple(id) = self.program.ops[pc as usize] else {
            unreachable!("solo los bucles simples se apuntan así")
        };
        &self.program.simple_loops[id as usize]
    }
}
