//! El hilo que lee los píxeles de las imágenes mientras la página sigue a lo suyo. Hay uno para todas.
//!
//! Se pone en marcha con el primer encargo, y dormido no gasta nada. Lee primero lo último que se ha encargado, que es lo que se tiene delante. Lo que encarga un
//! documento sustituye a lo que hubiera encargado antes: lo que ya no quiere nadie no se lee.

use std::cell::Cell;
use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};

use crate::images::Animation;

/// Algo que leer.
#[derive(Clone)]
pub(crate) struct Errand {
    pub url: Arc<str>,
    pub body: Arc<Vec<u8>>,
}

/// Algo ya leído, o que no se ha podido leer.
pub(crate) struct Finding {
    pub errand: Errand,
    pub image: Option<Animation>,
}

/// Lo que falta por leer para un documento.
struct Pile {
    owner: u64,
    errands: VecDeque<Errand>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

#[derive(Default)]
struct Inside {
    /// El último es el que va primero.
    piles: Vec<Pile>,
    /// Lo que se está leyendo.
    current: Option<(u64, Arc<Vec<u8>>)>,
    findings: Vec<(u64, Finding)>,
}

#[derive(Default)]
struct Reader {
    inside: Mutex<Inside>,
    bell: Condvar,
}

/// El de este proceso. `None` si no se ha podido poner en marcha.
fn reader() -> Option<&'static Reader> {
    static READER: OnceLock<Option<Arc<Reader>>> = OnceLock::new();
    let start = || {
        let reader = Arc::new(Reader::default());
        let own = reader.clone();
        let thread = std::thread::Builder::new().name("imágenes".into()).spawn(move || own.run());
        thread.is_ok().then_some(reader)
    };
    READER.get_or_init(start).as_deref()
}

impl Reader {
    fn lock(&self) -> MutexGuard<'_, Inside> {
        self.inside.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn run(&self) {
        let mut inside = self.lock();
        loop {
            let Some((owner, errand, wake)) = inside.next() else {
                inside = self.bell.wait(inside).unwrap_or_else(PoisonError::into_inner);
                continue;
            };
            inside.current = Some((owner, errand.body.clone()));
            drop(inside);
            // Un archivo que haga fallar a quien lo lee no puede dejar sin imágenes a las demás pestañas.
            let image = catch_unwind(AssertUnwindSafe(|| Animation::decode(&errand.body))).unwrap_or_default();
            inside = self.lock();
            // Puede que entretanto haya dejado de quererlo.
            if inside.current.take().is_some() {
                inside.findings.push((owner, Finding { errand, image }));
                drop(inside);
                wake();
                inside = self.lock();
            }
        }
    }
}

impl Inside {
    fn next(&mut self) -> Option<(u64, Errand, Arc<dyn Fn() + Send + Sync>)> {
        let pile = self.piles.last_mut()?;
        let (owner, errand, wake) = (pile.owner, pile.errands.pop_front(), pile.wake.clone());
        if pile.errands.is_empty() {
            self.piles.pop();
        }
        Some((owner, errand?, wake))
    }

    /// Olvida lo que le faltaba a un documento, y de lo que ya ha empezado, lo que no quiera.
    fn forget(&mut self, owner: u64, is_wanted: impl Fn(&Arc<Vec<u8>>) -> bool) {
        self.piles.retain(|pile| pile.owner != owner);
        self.findings.retain(|(other, finding)| *other != owner || is_wanted(&finding.errand.body));
        self.current.take_if(|(other, body)| *other == owner && !is_wanted(body));
    }

    /// Ya se está leyendo, o está leído y su documento aún no lo ha recogido.
    fn has_begun(&self, owner: u64, errand: &Errand) -> bool {
        let is_same = |other: u64, body: &Arc<Vec<u8>>| other == owner && Arc::ptr_eq(body, &errand.body);
        self.current.as_ref().is_some_and(|(other, body)| is_same(*other, body))
            || self.findings.iter().any(|(other, finding)| is_same(*other, &finding.errand.body))
    }
}

/// Por dónde encarga un documento lo suyo. Al soltarlo se olvida lo que quede.
pub(crate) struct Counter {
    owner: u64,
    /// Ha encargado algo alguna vez.
    is_known: Cell<bool>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl Counter {
    /// A `wake` se la llama, desde el otro hilo, cada vez que hay algo que recoger.
    pub fn new(wake: Arc<dyn Fn() + Send + Sync>) -> Counter {
        static LAST: AtomicU64 = AtomicU64::new(0);
        Counter { owner: LAST.fetch_add(1, Ordering::Relaxed), is_known: Cell::new(false), wake }
    }

    /// Encarga esto, por ese orden, en lugar de lo que quedara de antes. Falso si no hay quien lo lea.
    pub fn ask(&self, errands: Vec<Errand>) -> bool {
        if errands.is_empty() && !self.is_known.get() {
            return true;
        }
        let Some(reader) = reader() else { return false };
        self.is_known.set(true);
        let mut inside = reader.lock();
        inside.forget(self.owner, |body| errands.iter().any(|errand| Arc::ptr_eq(&errand.body, body)));
        let errands: VecDeque<Errand> =
            errands.into_iter().filter(|errand| !inside.has_begun(self.owner, errand)).collect();
        if !errands.is_empty() {
            inside.piles.push(Pile { owner: self.owner, errands, wake: self.wake.clone() });
            reader.bell.notify_one();
        }
        true
    }

    /// Recoge lo que ya esté.
    pub fn collect(&self) -> Vec<Finding> {
        let Some(reader) = reader() else { return Vec::new() };
        let mut inside = reader.lock();
        inside.findings.extract_if(.., |(owner, _)| *owner == self.owner).map(|(_, finding)| finding).collect()
    }
}

impl Drop for Counter {
    fn drop(&mut self) {
        // Despedirse no es motivo para poner el hilo en marcha.
        let Some(reader) = self.is_known.get().then(reader).flatten() else { return };
        reader.lock().forget(self.owner, |_| false);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;
    use std::time::Duration;

    use super::*;

    fn errand(name: &str, side: u32) -> Errand {
        let body = faro_image::png::encode(&faro_base::Image::new(side, side));
        Errand { url: name.into(), body: Arc::new(body) }
    }

    #[test]
    fn lee_lo_ultimo_y_no_lo_que_ya_no_se_quiere() {
        // Sin el hilo: lo que sale y por qué orden.
        let mut inside = Inside::default();
        let quiet: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
        let pile = |owner, names: &[&str]| Pile {
            owner,
            errands: names.iter().map(|name| errand(name, 1)).collect(),
            wake: quiet.clone(),
        };
        inside.piles = vec![pile(1, &["a", "b"]), pile(2, &["c", "d"])];
        let names: Vec<String> =
            std::iter::from_fn(|| inside.next()).map(|(owner, errand, _)| format!("{owner}{}", errand.url)).collect();
        assert_eq!(names, ["2c", "2d", "1a", "1b"]);
    }

    #[test]
    fn se_recoge_cada_cosa_una_vez_y_solo_lo_propio() {
        let (sender, receiver) = channel();
        let [own, other] = [1, 2].map(|name| {
            let sender = Mutex::new(sender.clone());
            Counter::new(Arc::new(move || sender.lock().expect("nadie falla").send(name).expect("alguien escucha")))
        });
        let bad = Errand { url: "mal".into(), body: Arc::new(b"esto no es una imagen".to_vec()) };
        let good = errand("bien", 3);
        assert!(own.ask(vec![good.clone(), bad]));
        let mut found = Vec::new();
        while found.len() < 2 {
            assert_eq!(receiver.recv_timeout(Duration::from_secs(20)).expect("avisa"), 1);
            found.extend(own.collect());
            assert!(other.collect().is_empty());
        }
        let sizes: Vec<_> = found.iter().map(|f| (&*f.errand.url, f.image.as_ref().map(Animation::size))).collect();
        assert_eq!(sizes, [("bien", Some(faro_base::Size::new(3.0, 3.0))), ("mal", None)]);
        assert!(own.collect().is_empty());
        // Lo de un documento cerrado no se queda en ningún sitio.
        own.ask((0..50).map(|i| errand(&i.to_string(), 200)).collect());
        let owner = own.owner;
        drop(own);
        let inside = reader().expect("ya está en marcha").lock();
        assert!(inside.piles.iter().all(|pile| pile.owner != owner));
        assert!(inside.findings.iter().all(|(other, _)| *other != owner));
    }
}
