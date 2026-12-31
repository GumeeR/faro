//! La ordenación de los arrays: TimSort, paso a paso como lo hace V8.
//!
//! Cualquier algoritmo estable da el mismo resultado si la función que compara es coherente, pero hay páginas con funciones
//! que no lo son (`() => Math.random() - 0.5`, `(a, b) => a < b`) y que cuentan con lo que salga. Por eso se hacen las mismas
//! comparaciones, en el mismo orden y con los argumentos en el mismo orden que V8, que a su vez sigue a Python.
//!
//! La idea es aprovechar los tramos que ya vengan ordenados: se buscan, se alargan con inserción los que sean cortos y se
//! mezclan de dos en dos. Al mezclar, si un tramo gana muchas veces seguidas se pasa a «galopar»: buscar de golpe, con
//! saltos cada vez mayores, cuántos elementos suyos van delante.

use crate::{Context, JsResult};

/// Victorias seguidas a partir de las que compensa galopar.
const MIN_GALLOP: usize = 7;

/// Una lista más corta es corta para [`Short`].
const MIN_LENGTH: usize = 8;

/// Cómo se ordena una lista corta. V8 no lo hace igual en todos los métodos.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Short {
    /// Por inserción, sin buscar tramos: `sort`.
    Insertion,
    /// Como las demás: `toSorted`.
    Runs,
}

/// Un elemento: el puesto que tenía al empezar. Mover un número es más barato que mover un valor, que obliga a cambiar la cuenta de dueños de un objeto que
/// puede no estar en la caché.
pub(super) type Item = u32;

/// Compara: negativo si el primero va antes.
pub(super) type Compare<'a> = dyn FnMut(&mut Context, Item, Item) -> JsResult<f64> + 'a;

/// Ordena la lista.
///
/// # Errors
///
/// Lo que lance `compare`. La lista queda entonces a medio ordenar, y puede tener elementos repetidos.
pub(super) fn sort(ctx: &mut Context, items: &mut [Item], short: Short, compare: &mut Compare<'_>) -> JsResult<()> {
    let min_run = min_run_length(items.len());
    let mut sorter = Sorter { ctx, items, compare, min_gallop: MIN_GALLOP, runs: Vec::new() };
    if sorter.items.len() < MIN_LENGTH && short == Short::Insertion {
        return sorter.insert(0, 1, sorter.items.len());
    }
    let mut low = 0;
    while low < sorter.items.len() {
        let remaining = sorter.items.len() - low;
        let mut length = sorter.find_run(low)?;
        if length < min_run {
            let forced = min_run.min(remaining);
            sorter.insert(low, low + length, low + forced)?;
            length = forced;
        }
        sorter.runs.push(Run { start: low, length });
        sorter.merge_unbalanced()?;
        low += length;
    }
    sorter.merge_all()
}

/// Longitud mínima de un tramo: entre 32 y 64, para que el número de tramos sea casi una potencia de dos.
fn min_run_length(mut n: usize) -> usize {
    let mut any_lost_bit = 0;
    while n >= 64 {
        any_lost_bit |= n & 1;
        n >>= 1;
    }
    n + any_lost_bit
}

/// Tramo ya ordenado que está pendiente de mezclar.
#[derive(Clone, Copy)]
struct Run {
    start: usize,
    length: usize,
}

struct Sorter<'a, 'b> {
    ctx: &'a mut Context,
    items: &'a mut [Item],
    compare: &'a mut Compare<'b>,
    /// Se adapta a los datos: baja mientras galopar vaya bien.
    min_gallop: usize,
    runs: Vec<Run>,
}

/// Cómo acaba una mezcla.
enum End {
    /// Uno de los dos tramos se ha terminado.
    Done,
    /// Del tramo copiado queda un solo elemento, que va al otro lado de todo lo que falta.
    Last,
}

impl Sorter<'_, '_> {
    fn order_at(&mut self, a: usize, b: Item) -> JsResult<f64> {
        (self.compare)(self.ctx, self.items[a], b)
    }

    /// Longitud del tramo ordenado que empieza en `low`. Si es descendente, le da la vuelta.
    fn find_run(&mut self, low: usize) -> JsResult<usize> {
        if low + 1 == self.items.len() {
            return Ok(1);
        }
        // Solo cuenta como descendente si lo es estrictamente: al dar la vuelta a dos iguales dejaría de ser estable.
        let is_descending = (self.compare)(self.ctx, self.items[low + 1], self.items[low])? < 0.0;
        let mut end = low + 2;
        while end < self.items.len() {
            let order = (self.compare)(self.ctx, self.items[end], self.items[end - 1])?;
            if (order < 0.0) != is_descending {
                break;
            }
            end += 1;
        }
        if is_descending {
            self.items[low..end].reverse();
        }
        Ok(end - low)
    }

    /// Inserción binaria. Lo que hay entre `low` y `start` ya está ordenado.
    fn insert(&mut self, low: usize, start: usize, high: usize) -> JsResult<()> {
        for at in start.max(low + 1)..high {
            let pivot = self.items[at];
            let (mut left, mut right) = (low, at);
            while left < right {
                let middle = left + (right - left) / 2;
                if (self.compare)(self.ctx, pivot, self.items[middle])? < 0.0 {
                    right = middle;
                } else {
                    left = middle + 1;
                }
            }
            self.items[left..=at].rotate_right(1);
        }
        Ok(())
    }

    /// Verdadero si el tramo `n` cumple lo que hace falta para que las mezclas estén equilibradas.
    fn is_balanced(&self, n: usize) -> bool {
        n < 2 || self.runs[n - 2].length > self.runs[n - 1].length + self.runs[n].length
    }

    fn merge_unbalanced(&mut self) -> JsResult<()> {
        while self.runs.len() > 1 {
            let mut n = self.runs.len() - 2;
            if !self.is_balanced(n + 1) || !self.is_balanced(n) {
                if self.runs[n - 1].length < self.runs[n + 1].length {
                    n -= 1;
                }
            } else if self.runs[n].length > self.runs[n + 1].length {
                break;
            }
            self.merge_at(n)?;
        }
        Ok(())
    }

    fn merge_all(&mut self) -> JsResult<()> {
        while self.runs.len() > 1 {
            let mut n = self.runs.len() - 2;
            if n > 0 && self.runs[n - 1].length < self.runs[n + 1].length {
                n -= 1;
            }
            self.merge_at(n)?;
        }
        Ok(())
    }

    /// Mezcla los tramos `n` y `n + 1`, que son seguidos.
    fn merge_at(&mut self, n: usize) -> JsResult<()> {
        let (mut a, mut b) = (self.runs[n], self.runs[n + 1]);
        self.runs[n].length += b.length;
        self.runs.remove(n + 1);

        // Lo primero de `a` que ya va delante de todo `b`, y lo último de `b` que ya va detrás de todo `a`, no se mueve.
        let key = self.items[b.start];
        let skip = gallop_right(self.ctx, self.compare, &self.items[a.start..a.start + a.length], key, 0)?;
        a.start += skip;
        a.length -= skip;
        if a.length == 0 {
            return Ok(());
        }
        let key = self.items[a.start + a.length - 1];
        let rest = &self.items[b.start..b.start + b.length];
        b.length = gallop_left(self.ctx, self.compare, rest, key, b.length - 1)?;
        if b.length == 0 {
            return Ok(());
        }
        if a.length <= b.length { self.merge_low(a, b) } else { self.merge_high(a, b) }
    }

    /// Copia valores dentro de la lista, aunque los dos trozos se solapen.
    fn shift(&mut self, from: usize, to: usize, count: usize) {
        if from > to {
            (0..count).for_each(|i| self.items[to + i] = self.items[from + i]);
        } else {
            (0..count).rev().for_each(|i| self.items[to + i] = self.items[from + i]);
        }
    }

    /// Mezcla hacia delante, con una copia de `a`.
    fn merge_low(&mut self, a: Run, b: Run) -> JsResult<()> {
        let copy = self.items[a.start..a.start + a.length].to_vec();
        let mut m = Merge { copy, at: 0, left: a.length, other: b.start, other_left: b.length, to: a.start };
        match self.run_low(&mut m)? {
            End::Done => self.items[m.to..m.to + m.left].copy_from_slice(&m.copy[m.at..m.at + m.left]),
            End::Last => {
                self.shift(m.other, m.to, m.other_left);
                self.items[m.to + m.other_left] = m.copy[m.at];
            }
        }
        Ok(())
    }

    fn run_low(&mut self, m: &mut Merge) -> JsResult<End> {
        if let Some(end) = m.take_other_forward(self.items) {
            return Ok(end);
        }
        if m.left == 1 {
            return Ok(End::Last);
        }
        let mut min_gallop = self.min_gallop;
        loop {
            let (mut wins, mut other_wins) = (0, 0);
            // De uno en uno, hasta que un tramo gane muchas veces seguidas.
            loop {
                if self.order_at(m.other, m.copy[m.at])? < 0.0 {
                    other_wins += 1;
                    wins = 0;
                    if let Some(end) = m.take_other_forward(self.items) {
                        return Ok(end);
                    }
                    if other_wins >= min_gallop {
                        break;
                    }
                } else {
                    wins += 1;
                    other_wins = 0;
                    if let Some(end) = m.take_copy_forward(self.items) {
                        return Ok(end);
                    }
                    if wins >= min_gallop {
                        break;
                    }
                }
            }
            min_gallop += 1;
            loop {
                min_gallop = (min_gallop - 1).max(1);
                self.min_gallop = min_gallop;
                let key = self.items[m.other];
                wins = gallop_right(self.ctx, self.compare, &m.copy[m.at..m.at + m.left], key, 0)?;
                if wins > 0 {
                    self.items[m.to..m.to + wins].copy_from_slice(&m.copy[m.at..m.at + wins]);
                    m.to += wins;
                    m.at += wins;
                    m.left -= wins;
                    match m.left {
                        1 => return Ok(End::Last),
                        // Solo puede pasar si la función que compara no es coherente.
                        0 => return Ok(End::Done),
                        _ => {}
                    }
                }
                if let Some(end) = m.take_other_forward(self.items) {
                    return Ok(end);
                }
                let rest = &self.items[m.other..m.other + m.other_left];
                other_wins = gallop_left(self.ctx, self.compare, rest, m.copy[m.at], 0)?;
                if other_wins > 0 {
                    self.shift(m.other, m.to, other_wins);
                    m.to += other_wins;
                    m.other += other_wins;
                    m.other_left -= other_wins;
                    if m.other_left == 0 {
                        return Ok(End::Done);
                    }
                }
                if let Some(end) = m.take_copy_forward(self.items) {
                    return Ok(end);
                }
                if wins < MIN_GALLOP && other_wins < MIN_GALLOP {
                    break;
                }
            }
            // Dejar de galopar tiene un precio, para no estar cambiando siempre.
            min_gallop += 1;
            self.min_gallop = min_gallop;
        }
    }

    /// Mezcla hacia atrás, con una copia de `b`. Las posiciones de [`Merge`] son aquí una más que las del elemento.
    fn merge_high(&mut self, a: Run, b: Run) -> JsResult<()> {
        let copy = self.items[b.start..b.start + b.length].to_vec();
        let mut m = Merge {
            copy,
            at: b.length,
            left: b.length,
            other: a.start + a.length,
            other_left: a.length,
            to: b.start + b.length,
        };
        match self.run_high(&mut m, a.start)? {
            End::Done => self.items[m.to - m.left..m.to].copy_from_slice(&m.copy[..m.left]),
            End::Last => {
                self.shift(m.other - m.other_left, m.to - m.other_left, m.other_left);
                self.items[m.to - m.other_left - 1] = m.copy[m.at - 1];
            }
        }
        Ok(())
    }

    fn run_high(&mut self, m: &mut Merge, start: usize) -> JsResult<End> {
        if let Some(end) = m.take_other_backward(self.items) {
            return Ok(end);
        }
        if m.left == 1 {
            return Ok(End::Last);
        }
        let mut min_gallop = self.min_gallop;
        loop {
            let (mut wins, mut other_wins) = (0, 0);
            loop {
                let last = m.copy[m.at - 1];
                if (self.compare)(self.ctx, last, self.items[m.other - 1])? < 0.0 {
                    other_wins += 1;
                    wins = 0;
                    if let Some(end) = m.take_other_backward(self.items) {
                        return Ok(end);
                    }
                    if other_wins >= min_gallop {
                        break;
                    }
                } else {
                    wins += 1;
                    other_wins = 0;
                    if let Some(end) = m.take_copy_backward(self.items) {
                        return Ok(end);
                    }
                    if wins >= min_gallop {
                        break;
                    }
                }
            }
            min_gallop += 1;
            loop {
                min_gallop = (min_gallop - 1).max(1);
                self.min_gallop = min_gallop;
                let rest = &self.items[start..start + m.other_left];
                let kept = gallop_right(self.ctx, self.compare, rest, m.copy[m.at - 1], m.other_left - 1)?;
                other_wins = m.other_left - kept;
                if other_wins > 0 {
                    m.to -= other_wins;
                    m.other -= other_wins;
                    m.other_left -= other_wins;
                    self.shift(m.other, m.to, other_wins);
                    if m.other_left == 0 {
                        return Ok(End::Done);
                    }
                }
                if let Some(end) = m.take_copy_backward(self.items) {
                    return Ok(end);
                }
                let key = self.items[m.other - 1];
                let kept = gallop_left(self.ctx, self.compare, &m.copy[..m.left], key, m.left - 1)?;
                wins = m.left - kept;
                if wins > 0 {
                    m.to -= wins;
                    m.at -= wins;
                    m.left -= wins;
                    self.items[m.to..m.to + wins].copy_from_slice(&m.copy[m.at..m.at + wins]);
                    match m.left {
                        1 => return Ok(End::Last),
                        0 => return Ok(End::Done),
                        _ => {}
                    }
                }
                if let Some(end) = m.take_other_backward(self.items) {
                    return Ok(end);
                }
                if wins < MIN_GALLOP && other_wins < MIN_GALLOP {
                    break;
                }
            }
            min_gallop += 1;
            self.min_gallop = min_gallop;
        }
    }
}

/// Mezcla en marcha de dos tramos: uno está copiado aparte y el otro sigue en la lista.
struct Merge {
    copy: Vec<Item>,
    at: usize,
    left: usize,
    other: usize,
    other_left: usize,
    to: usize,
}

impl Merge {
    fn take_other_forward(&mut self, items: &mut [Item]) -> Option<End> {
        items[self.to] = items[self.other];
        self.to += 1;
        self.other += 1;
        self.other_left -= 1;
        (self.other_left == 0).then_some(End::Done)
    }

    fn take_copy_forward(&mut self, items: &mut [Item]) -> Option<End> {
        items[self.to] = self.copy[self.at];
        self.to += 1;
        self.at += 1;
        self.left -= 1;
        (self.left == 1).then_some(End::Last)
    }

    fn take_other_backward(&mut self, items: &mut [Item]) -> Option<End> {
        self.to -= 1;
        self.other -= 1;
        self.other_left -= 1;
        items[self.to] = items[self.other];
        (self.other_left == 0).then_some(End::Done)
    }

    fn take_copy_backward(&mut self, items: &mut [Item]) -> Option<End> {
        self.to -= 1;
        self.at -= 1;
        self.left -= 1;
        items[self.to] = self.copy[self.at];
        (self.left == 1).then_some(End::Last)
    }
}

/// Dónde iría `key` en un tramo ordenado, delante de los que sean iguales. Empieza a buscar en `hint` y se aleja de ahí con
/// saltos que se van doblando.
fn gallop_left(
    ctx: &mut Context,
    compare: &mut Compare<'_>,
    items: &[Item],
    key: Item,
    hint: usize,
) -> JsResult<usize> {
    gallop(items.len(), hint, |at| Ok(compare(ctx, items[at], key)? < 0.0))
}

/// Igual, pero detrás de los que sean iguales.
fn gallop_right(
    ctx: &mut Context,
    compare: &mut Compare<'_>,
    items: &[Item],
    key: Item,
    hint: usize,
) -> JsResult<usize> {
    gallop(items.len(), hint, |at| Ok(compare(ctx, key, items[at])? >= 0.0))
}

/// Cuántos elementos van delante, sabiendo que `is_before` es cierto en los primeros y falso en los demás.
fn gallop(length: usize, hint: usize, mut is_before: impl FnMut(usize) -> JsResult<bool>) -> JsResult<usize> {
    let (mut last, mut offset) = (0, 1);
    let (mut low, mut high);
    if is_before(hint)? {
        let max = length - hint;
        while offset < max && is_before(hint + offset)? {
            last = offset;
            offset = offset * 2 + 1;
        }
        low = hint + last + 1;
        high = hint + offset.min(max);
    } else {
        let max = hint + 1;
        while offset < max && !is_before(hint - offset)? {
            last = offset;
            offset = offset * 2 + 1;
        }
        low = max - offset.min(max);
        high = hint - last;
    }
    while low < high {
        let middle = low + (high - low) / 2;
        if is_before(middle)? {
            low = middle + 1;
        } else {
            high = middle;
        }
    }
    Ok(high)
}
