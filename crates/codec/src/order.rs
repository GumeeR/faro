//! Devolver las imágenes en el orden de enseñarlas, que no es siempre el de descodificarlas.
//!
//! Una imagen B depende de otra que se enseña después, así que esa otra va antes en el archivo. Cada pista dice cuántas imágenes puede haber en ese caso: en
//! cuanto hay más esperando, la que se enseña antes ya no puede ser adelantada por ninguna.

use faro_media::Time;

struct Entry<T> {
    id: u64,
    /// Sube cada vez que se empieza de cero: lo de antes va siempre delante.
    epoch: u64,
    at: Time,
    duration: Time,
    /// `None` mientras se está descodificando.
    picture: Option<T>,
}

/// Las imágenes que se están descodificando y las que esperan su turno.
pub struct Order<T> {
    entries: Vec<Entry<T>>,
    /// Cuántas pueden ir delante de otra al descodificar y detrás al enseñar.
    depth: usize,
    epoch: u64,
    next_id: u64,
    /// La última que ha salido.
    last: Option<(u64, Time)>,
}

/// Qué pasa con la siguiente imagen.
#[derive(PartialEq, Debug)]
pub enum Next<T> {
    /// Aquí está: cuándo se enseña, cuánto dura y ella.
    Ready(Time, Time, T),
    /// Se sabe cuál es, pero no ha terminado de descodificarse.
    Decoding,
    /// Hacen falta más datos para saberlo.
    Unknown,
}

impl<T> Order<T> {
    pub fn new() -> Order<T> {
        Order { entries: Vec::new(), depth: 0, epoch: 0, next_id: 0, last: None }
    }

    pub fn set_depth(&mut self, depth: usize) {
        self.depth = depth;
    }

    /// Apunta una imagen que se va a descodificar, y le da un número.
    pub fn begin(&mut self, at: Time, duration: Time) -> u64 {
        self.next_id += 1;
        self.entries.push(Entry { id: self.next_id, epoch: self.epoch, at, duration, picture: None });
        self.next_id
    }

    /// Ha terminado la de ese número, con imagen o sin ella.
    pub fn finish(&mut self, id: u64, picture: Option<T>) {
        // Si no está es que se ha saltado a otro sitio mientras tanto.
        let Some(i) = self.entries.iter().position(|entry| entry.id == id) else { return };
        let entry = &self.entries[i];
        let is_late = self.last.is_some_and(|last| (entry.epoch, entry.at) < last);
        if picture.is_none() || is_late {
            self.entries.remove(i);
            // La pista miente: se desordenan más de las que dice. Esta ya no se puede enseñar, pero las siguientes sí.
            if is_late && self.depth < 16 {
                self.depth += 1;
            }
        } else {
            self.entries[i].picture = picture;
        }
    }

    /// Lo que venga después no puede ir delante de nada de lo que hay.
    pub fn cut(&mut self) {
        self.epoch += 1;
    }

    /// Olvida todo, también lo que se esté descodificando.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.last = None;
    }

    /// Da por perdidas las que se están descodificando.
    pub fn abandon(&mut self) {
        self.entries.retain(|entry| entry.picture.is_some());
    }

    /// Las que hay, terminadas o no.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Las que se están descodificando.
    pub fn decoding(&self) -> usize {
        self.entries.iter().filter(|entry| entry.picture.is_none()).count()
    }

    /// Saca la siguiente en el orden de enseñarlas, si ya se sabe cuál es y está lista.
    pub fn next(&mut self) -> Next<T> {
        let Some(i) = (0..self.entries.len()).min_by_key(|i| (self.entries[*i].epoch, self.entries[*i].at)) else {
            return Next::Unknown;
        };
        let first = &self.entries[i];
        if first.epoch == self.epoch && self.entries.len() <= self.depth {
            return Next::Unknown;
        }
        if first.picture.is_none() {
            return Next::Decoding;
        }
        let first = self.entries.remove(i);
        self.last = Some((first.epoch, first.at));
        first.picture.map_or(Next::Decoding, |picture| Next::Ready(first.at, first.duration, picture))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Descodifica en este orden y devuelve lo que va saliendo tras cada una.
    fn run(order: &mut Order<Time>, times: &[Time]) -> Vec<Vec<Time>> {
        let mut out = Vec::new();
        for at in times {
            let id = order.begin(*at, 1);
            order.finish(id, Some(*at));
            out.push(drain(order));
        }
        out
    }

    fn drain(order: &mut Order<Time>) -> Vec<Time> {
        std::iter::from_fn(|| if let Next::Ready(at, _, _) = order.next() { Some(at) } else { None }).collect()
    }

    #[test]
    fn las_imagenes_b_salen_en_su_sitio() {
        let mut order = Order::new();
        order.set_depth(2);
        let out = run(&mut order, &[0, 4, 2, 1, 3, 8, 6, 5, 7]);
        assert_eq!(out.concat(), [0, 1, 2, 3, 4, 5, 6]);
        order.cut();
        assert_eq!(drain(&mut order), [7, 8]);
    }

    #[test]
    fn sin_imagenes_b_no_hay_retraso() {
        let mut order = Order::new();
        assert_eq!(run(&mut order, &[0, 1, 2]), [[0], [1], [2]]);
    }

    #[test]
    fn se_espera_a_la_que_toca_aunque_otras_ya_esten() {
        let mut order = Order::new();
        let (a, b) = (order.begin(0, 1), order.begin(1, 1));
        order.finish(b, Some(1));
        assert_eq!((order.next(), order.decoding()), (Next::Decoding, 1));
        order.finish(a, None);
        assert_eq!(order.next(), Next::Ready(1, 1, 1));
        assert_eq!(order.next(), Next::Unknown);
    }

    #[test]
    fn si_la_pista_miente_se_aprende() {
        let mut order = Order::new();
        let out = run(&mut order, &[0, 4, 2, 1, 3, 8, 6, 5, 7, 12, 10, 9, 11]).concat();
        assert!(out.is_sorted(), "{out:?}");
        assert!(out.ends_with(&[5, 6, 7, 8, 9]) || out.ends_with(&[8, 9, 10]), "{out:?}");
    }

    #[test]
    fn tras_un_corte_se_puede_volver_atras() {
        let mut order = Order::new();
        order.set_depth(1);
        assert_eq!(run(&mut order, &[100, 101]).concat(), [100]);
        order.cut();
        assert_eq!(run(&mut order, &[0, 1]).concat(), [101, 0]);
        order.clear();
        order.finish(1, Some(5));
        assert_eq!(order.len(), 0);
    }
}
