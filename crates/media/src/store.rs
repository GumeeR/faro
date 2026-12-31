//! Lo que ya se ha cargado de una pista, ordenado por cuándo se descodifica.

use std::cell::OnceCell;
use std::collections::BTreeMap;
use std::ops::Range;

use crate::{Sample, Time};

/// Hueco entre dos muestras que no se considera un corte: muchas pistas redondean las horas, y el sonido y la imagen no empiezan a la vez.
const SLACK: Time = 100_000;

/// Las muestras de una pista que se tienen.
///
/// Se llenan en cualquier orden, porque la persona salta de un sitio a otro y porque una página puede cambiar lo que ya había por otra calidad.
#[derive(Default, Debug)]
pub struct Store {
    samples: BTreeMap<Time, Sample>,
    bytes: usize,
    /// Los intervalos seguidos, mientras no cambie nada: se preguntan muchas veces por segundo.
    spans: OnceCell<Vec<Range<Time>>>,
}

impl Store {
    /// Uno vacío.
    pub fn new() -> Store {
        Store::default()
    }

    /// Lo que ocupan los datos.
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// Verdadero si no hay nada.
    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    /// Añade una muestra. Si ya había otra a esa hora, la sustituye.
    pub fn insert(&mut self, sample: Sample) {
        self.spans.take();
        self.bytes += sample.data.len();
        if let Some(old) = self.samples.insert(sample.order, sample) {
            self.bytes -= old.data.len();
        }
    }

    /// Quita lo que se enseña en un intervalo. Lo que dependía de lo quitado tampoco sirve: se va todo hasta la siguiente muestra clave.
    pub fn remove(&mut self, range: Range<Time>) {
        self.spans.take();
        let mut is_orphan = false;
        let bytes = &mut self.bytes;
        self.samples.retain(|_, sample| {
            let is_gone = range.contains(&sample.at) || (is_orphan && !sample.is_key);
            is_orphan = is_gone;
            if is_gone {
                *bytes -= sample.data.len();
            }
            !is_gone
        });
    }

    /// Deja sitio quitando lo que quedó muy atrás. No toca lo que hay desde `keep`, ni la muestra clave desde la que se llega a ello.
    pub fn forget_before(&mut self, keep: Time) {
        let Some(first) = self.start_for(keep) else { return };
        self.spans.take();
        let kept = self.samples.split_off(&first);
        self.samples = kept;
        self.bytes = self.samples.values().map(|sample| sample.data.len()).sum();
    }

    /// Desde qué muestra hay que empezar a descodificar para enseñar un momento: la última clave que no pasa de él. Si no hay ninguna, la primera
    /// clave, siempre que empiece casi ahí.
    pub fn start_for(&self, at: Time) -> Option<Time> {
        // Una imagen se descodifica antes de enseñarse, así que las que interesan no van más allá de esa hora.
        let before = self.samples.range(..=at).rev().find(|(_, sample)| sample.is_key && sample.at <= at);
        let first = || self.samples.iter().find(|(_, sample)| sample.is_key && sample.at <= at + SLACK);
        before.or_else(first).map(|(order, _)| *order)
    }

    /// La muestra que va después de una hora de descodificación, si sigue sin cortes. Con `None`, la primera.
    pub fn next(&self, after: Option<Time>) -> Option<&Sample> {
        let Some(after) = after else { return self.samples.values().next() };
        let old = self.samples.get(&after);
        let next = self.samples.range(after + 1..).next()?.1;
        let end = old.map_or(after, |old| old.order + old.duration.max(0));
        (next.order <= end + SLACK || (old.is_some_and(|old| old.duration == 0) && next.order <= end + 10 * SLACK))
            .then_some(next)
    }

    /// La muestra que se descodifica a esa hora.
    pub fn get(&self, order: Time) -> Option<&Sample> {
        self.samples.get(&order)
    }

    /// Los intervalos que se pueden ver seguidos.
    pub fn ranges(&self) -> &[Range<Time>] {
        self.spans.get_or_init(|| self.find_spans())
    }

    /// Hasta cuándo se puede ver seguido desde un momento, si se tiene.
    pub fn end_from(&self, at: Time) -> Option<Time> {
        self.ranges().iter().find(|span| span.start <= at + SLACK && at < span.end).map(|span| span.end)
    }

    /// La hora de descodificación de la última muestra.
    pub fn last(&self) -> Option<Time> {
        self.samples.last_key_value().map(|(order, _)| *order)
    }

    fn find_spans(&self) -> Vec<Range<Time>> {
        // Lo que se perdona entre dos muestras: lo que duran un par de ellas (MSE §3.10, «max frame duration»).
        // Si alguna no dice cuánto dura, que en WebM es lo corriente, no se puede afinar.
        let durations = || self.samples.values().map(|sample| sample.duration);
        let is_known = durations().all(|duration| duration > 0);
        let slack = if is_known { SLACK.min(2 * durations().max().unwrap_or(0)) } else { SLACK };
        let mut spans: Vec<Range<Time>> = Vec::new();
        for sample in self.samples.values() {
            let span = sample.at..sample.at + sample.duration.max(0);
            match spans.last_mut() {
                // Las imágenes que dependen de una posterior se enseñan antes que ella: los intervalos se van llenando sin orden.
                Some(last) if span.start <= last.end + slack && span.end >= last.start - slack => {
                    last.start = last.start.min(span.start);
                    last.end = last.end.max(span.end);
                }
                _ => spans.push(span),
            }
        }
        spans.sort_by_key(|span| span.start);
        let mut out: Vec<Range<Time>> = Vec::with_capacity(spans.len());
        for span in spans {
            match out.last_mut() {
                Some(last) if span.start <= last.end + slack => last.end = last.end.max(span.end),
                _ => out.push(span),
            }
        }
        out
    }
}

/// Lo que tienen en común dos listas de intervalos: lo que se puede ver es lo que está en todas las pistas.
pub fn intersect(a: &[Range<Time>], b: &[Range<Time>]) -> Vec<Range<Time>> {
    let mut out = Vec::new();
    let (mut i, mut j) = (0, 0);
    while let (Some(one), Some(other)) = (a.get(i), b.get(j)) {
        let common = one.start.max(other.start)..one.end.min(other.end);
        if common.start < common.end {
            out.push(common);
        }
        if one.end < other.end { i += 1 } else { j += 1 }
    }
    out
}

#[cfg(test)]
#[allow(clippy::single_range_in_vec_init, reason = "son listas de un solo intervalo")]
mod tests {
    use super::*;

    /// Una imagen cada 40 ms, clave cada cinco. Se enseñan 80 ms después de descodificarse.
    fn fill(store: &mut Store, numbers: Range<i64>) {
        for n in numbers {
            let (order, data) = (n * 40_000, vec![n as u8; 10].into());
            store.insert(Sample { track: 1, at: order + 80_000, order, duration: 40_000, is_key: n % 5 == 0, data });
        }
    }

    #[test]
    fn se_ve_seguido_lo_que_se_toca() {
        let mut store = Store::new();
        fill(&mut store, 0..10);
        fill(&mut store, 50..60);
        assert_eq!(store.ranges(), [80_000..480_000, 2_080_000..2_480_000]);
        fill(&mut store, 10..50);
        assert_eq!(store.ranges(), [80_000..2_480_000]);
        assert_eq!(store.bytes(), 600);
        fill(&mut store, 0..60);
        assert_eq!(store.bytes(), 600, "lo repetido sustituye");
    }

    #[test]
    fn para_ver_un_momento_se_empieza_por_la_clave_de_antes() {
        let mut store = Store::new();
        fill(&mut store, 0..20);
        assert_eq!(store.start_for(80_000), Some(0));
        assert_eq!(store.start_for(500_000), Some(400_000), "la clave 10 se enseña en 480 000");
        assert_eq!(store.start_for(470_000), Some(200_000));
        assert_eq!(store.start_for(0), Some(0), "al principio la primera imagen puede llegar un poco tarde");
        assert_eq!(Store::new().start_for(0), None);
    }

    #[test]
    fn no_se_salta_un_hueco() {
        let mut store = Store::new();
        fill(&mut store, 0..3);
        fill(&mut store, 20..23);
        let orders: Vec<_> =
            std::iter::successors(store.next(None), |s| store.next(Some(s.order))).map(|s| s.order).collect();
        assert_eq!(orders, [0, 40_000, 80_000]);
    }

    #[test]
    fn al_quitar_algo_se_va_lo_que_dependia_de_ello() {
        let mut store = Store::new();
        fill(&mut store, 0..15);
        store.remove(280_000..320_000);
        assert_eq!(store.ranges(), [80_000..280_000, 480_000..680_000], "de la 5 a la 9 no queda ninguna");
        store.forget_before(600_000);
        assert_eq!(store.ranges(), [480_000..680_000]);
        assert_eq!(store.bytes(), 50);
    }

    #[test]
    fn se_puede_ver_lo_que_esta_en_todas() {
        assert_eq!(intersect(&[0..10, 20..30], &[5..25]), [5..10, 20..25]);
        assert!(intersect(&[0..10], &[]).is_empty());
    }
}
