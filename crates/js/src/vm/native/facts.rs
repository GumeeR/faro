//! Lo que se averigua de una función antes de traducirla: dónde empieza cada bloque y qué valores hacen falta más adelante.

use super::registers::{reads, targets, writes};
use crate::code::{Code, Op};

/// Instrucciones que puede tener una función para que se traduzca.
const MAX_OPS: usize = 12_000;

pub(super) struct Facts {
    /// Palabras que ocupa el conjunto de registros vivos de cada instrucción.
    width: usize,
    live: Vec<u64>,
    /// Se puede llegar saltando.
    leaders: Vec<bool>,
    /// Se puede llegar saltando hacia atrás.
    loops: Vec<bool>,
}

impl Facts {
    /// `None` si la función es demasiado grande.
    pub fn new(code: &Code) -> Option<Facts> {
        let (count, registers) = (code.ops.len(), usize::from(code.registers));
        if count > MAX_OPS || registers > super::MAX_REGISTERS {
            return None;
        }
        let width = registers.div_ceil(64);
        let mut facts = Facts {
            width,
            live: vec![0; (count + 1) * width],
            leaders: vec![false; count + 1],
            loops: vec![false; count + 1],
        };
        for (pc, op) in code.ops.iter().enumerate() {
            if let Some(to) = targets(*op, pc).0 {
                facts.leaders[to] = true;
                facts.loops[to] |= to <= pc;
            }
            if matches!(op, Op::IterNext { .. }) {
                facts.leaders[pc + 3] = true;
            }
        }
        for handler in &code.handlers {
            facts.leaders[handler.target as usize] = true;
        }
        while facts.spread(code) {}
        Some(facts)
    }

    /// Una pasada de atrás adelante. Verdadero si algo ha cambiado.
    fn spread(&mut self, code: &Code) -> bool {
        let mut has_changed = false;
        let mut now = vec![0_u64; self.width];
        for pc in (0..code.ops.len()).rev() {
            let op = code.ops[pc];
            let (to, falls) = targets(op, pc);
            now.fill(0);
            let join = |now: &mut [u64], live: &[u64], at: usize| {
                now.iter_mut().zip(&live[at * self.width..]).for_each(|(a, b)| *a |= b);
            };
            if falls {
                join(&mut now, &self.live, pc + 1);
            }
            if let Some(to) = to {
                join(&mut now, &self.live, to);
            }
            if matches!(op, Op::IterNext { .. }) {
                join(&mut now, &self.live, pc + 3);
            }
            let limit = code.registers;
            writes(code, pc, |write| {
                if write.always {
                    (write.first..write.first.saturating_add(write.count).min(limit)).for_each(|reg| {
                        now[usize::from(reg / 64)] &= !(1 << (reg % 64));
                    });
                }
            });
            // Lo que escribe el que captura un error no cuenta; lo demás que use puede hacer falta en cualquier momento.
            for handler in code.handlers.iter().filter(|h| (h.start as usize..h.end as usize).contains(&pc)) {
                let at = handler.target as usize * self.width;
                for (word, live) in self.live[at..at + self.width].iter().enumerate() {
                    let dst = if usize::from(handler.dst / 64) == word { 1 << (handler.dst % 64) } else { 0 };
                    now[word] |= live & !dst;
                }
            }
            reads(code, op, |first, count| {
                (first..first.saturating_add(count).min(limit)).for_each(|reg| {
                    now[usize::from(reg / 64)] |= 1 << (reg % 64);
                });
            });
            let old = &mut self.live[pc * self.width..(pc + 1) * self.width];
            if *old != *now {
                old.copy_from_slice(&now);
                has_changed = true;
            }
        }
        has_changed
    }

    pub fn is_live(&self, pc: usize, reg: u16) -> bool {
        self.live[pc * self.width + usize::from(reg / 64)] >> (reg % 64) & 1 == 1
    }

    pub fn is_leader(&self, pc: usize) -> bool {
        self.leaders[pc]
    }

    pub fn is_loop(&self, pc: usize) -> bool {
        self.loops[pc]
    }
}
