//! Las bases de datos de las páginas: lo que hay debajo de `indexedDB` y de `caches`.
//!
//! Hay un almacén ([`Vault`]) para todo el programa, que comparten las pestañas y los `Worker`, cada uno en su hilo. Dentro, cada origen tiene su sitio
//! ([`site`]) con su cerrojo, y en él están sus bases ([`book`]), que se guardan en el disco como un diario ([`journal`]). Quien las usa lo hace a través
//! de un mostrador ([`Desk`]): pide abrir, empieza transacciones y lee y escribe en ellas. Lo que no puede contestarse en el acto (que otra pestaña
//! cierre su conexión, que acabe una transacción que va delante) llega después como una noticia ([`News`]).
//!
//! Aquí no se sabe nada de JavaScript: las claves y los valores son octetos.

mod book;
mod desk;
mod journal;
mod site;

#[cfg(test)]
mod tests;

use faro_base::hash::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::SystemTime;

pub(crate) use book::{IndexPlan, Range};
pub(crate) use desk::{Desk, Walk};
pub(crate) use site::{Mode, News, Plan};

use site::Site;

/// Lo que puede guardar un origen, y lo que pueden guardar entre todos.
const MAX_STORED: usize = 256 << 20;
const MAX_ALL_STORED: usize = 2 << 30;

/// Lo mismo cuando no hay disco y todo está en memoria.
const MAX_STORED_HERE: usize = 64 << 20;
const MAX_ALL_STORED_HERE: usize = 256 << 20;

/// La memoria que pueden ocupar las claves de un origen y lo que tenga a medio escribir, y las de todos.
const MAX_HELD: usize = 128 << 20;
const MAX_ALL_HELD: usize = 384 << 20;

/// Lo que cuenta una base por existir. Impide que haya muchísimas vacías.
const BASE_WEIGHT: usize = 32 << 10;

/// Por qué no se ha podido hacer algo.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Trouble {
    /// Lo que se nombra ya no existe.
    Gone,
    /// Ya hay un registro con esa clave.
    Exists,
    /// Ya hay otro registro con la misma clave en un índice que no lo permite. Lleva su nombre.
    Repeated(Box<[u8]>),
    /// No cabe.
    Full,
    /// Se pide una versión anterior a la que hay, que es esta.
    Older(u64),
    /// El disco no deja.
    Disk(String),
}

impl From<io::Error> for Trouble {
    fn from(error: io::Error) -> Trouble {
        match error.kind() {
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Trouble::Full,
            _ => Trouble::Disk(error.to_string()),
        }
    }
}

/// Los topes. En las pruebas son otros.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Limits {
    pub stored: usize,
    pub all_stored: usize,
    pub held: usize,
    pub all_held: usize,
}

/// Dónde se guardan las bases de datos de las páginas. Se comparte entre todas las pestañas: [`Options::vault`](crate::Options::vault).
pub struct Vault {
    /// La carpeta. Sin ella no se guarda nada cuando se cierra el programa.
    dir: Option<PathBuf>,
    limits: Limits,
    /// Los sitios, por su nombre. Con esto cerrado nunca se espera al cerrojo de un sitio, solo se prueba.
    sites: Mutex<HashMap<String, Arc<Mutex<Site>>>>,
    is_read: OnceLock<()>,
    stored: AtomicUsize,
    held: AtomicUsize,
    /// Mientras esté abierto, ningún otro programa usa la carpeta.
    _lock: Option<std::fs::File>,
}

impl std::fmt::Debug for Vault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Vault").field("dir", &self.dir).finish_non_exhaustive()
    }
}

/// Un cerrojo que no se queda cerrado para siempre si falla quien lo tenía.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Vault {
    fn new(dir: Option<PathBuf>, limits: Limits, lock: Option<std::fs::File>) -> Arc<Vault> {
        Arc::new(Vault {
            dir,
            limits,
            sites: Mutex::default(),
            is_read: OnceLock::new(),
            stored: AtomicUsize::new(0),
            held: AtomicUsize::new(0),
            _lock: lock,
        })
    }

    /// Uno que solo dura lo que dure el programa, como el de la navegación privada.
    pub fn in_memory() -> Arc<Vault> {
        let (stored, all_stored) = (MAX_STORED_HERE, MAX_ALL_STORED_HERE);
        Vault::new(None, Limits { stored, all_stored, held: MAX_HELD, all_held: MAX_ALL_HELD }, None)
    }

    /// Uno que guarda en una carpeta. La crea si no existe.
    ///
    /// # Errors
    /// Si no se puede usar, o si ya la está usando otro programa.
    pub fn at(dir: &Path) -> io::Result<Arc<Vault>> {
        let limits = Limits { stored: MAX_STORED, all_stored: MAX_ALL_STORED, held: MAX_HELD, all_held: MAX_ALL_HELD };
        Vault::with_limits(dir, limits)
    }

    pub(crate) fn with_limits(dir: &Path, limits: Limits) -> io::Result<Arc<Vault>> {
        site::create_private(dir)?;
        let lock = std::fs::File::create(dir.join("en-uso"))?;
        lock.try_lock().map_err(|_| io::Error::new(io::ErrorKind::ResourceBusy, "ya la usa otro programa"))?;
        Ok(Vault::new(Some(dir.to_owned()), limits, Some(lock)))
    }

    /// El sitio con ese nombre. Si no existe, se crea.
    fn site(&self, name: &str) -> Arc<Mutex<Site>> {
        self.is_read.get_or_init(|| self.read_sites());
        let mut sites = lock(&self.sites);
        if let Some(site) = sites.get(name) {
            return site.clone();
        }
        let dir = self.dir.as_ref().map(|dir| dir.join(site::folder(name)));
        let site = Arc::new(Mutex::new(Site::new(name.to_owned(), dir)));
        sites.insert(name.to_owned(), site.clone());
        site
    }

    /// Los que había guardados de otras veces.
    fn read_sites(&self) {
        let Some(dir) = &self.dir else { return };
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        let mut sites = lock(&self.sites);
        for entry in entries.flatten() {
            if let Some(site) = Site::read(&entry.path()) {
                self.stored.fetch_add(site.size.stored, Ordering::Relaxed);
                sites.insert(site.name.clone(), Arc::new(Mutex::new(site)));
            }
        }
    }

    /// Hace sitio en el disco borrando lo de los orígenes que hace más que no se usan, menos los que hayan pedido que no se les borre. Falso si no puede.
    fn make_room(&self, needed: usize) -> bool {
        let has_room = || self.stored.load(Ordering::Relaxed) + needed <= self.limits.all_stored;
        while !has_room() {
            let sites = lock(&self.sites);
            let mut oldest: Option<(SystemTime, MutexGuard<'_, Site>)> = None;
            for site in sites.values() {
                let Ok(site) = site.try_lock() else { continue };
                let may_go = !site.is_open() && !site.is_persisted && site.size.stored > 0;
                if may_go && oldest.as_ref().is_none_or(|(when, _)| site.used < *when) {
                    oldest = Some((site.used, site));
                }
            }
            let Some((_, mut site)) = oldest else { return false };
            let before = site.size.stored;
            site.clear(self);
            if site.size.stored >= before {
                return false;
            }
        }
        true
    }

    /// Suelta la memoria de las bases que nadie tiene abiertas. Falso si no basta.
    fn free_memory(&self, needed: usize) -> bool {
        let has_room = || self.held.load(Ordering::Relaxed) + needed <= self.limits.all_held;
        if !has_room() {
            let sites = lock(&self.sites);
            for mut site in sites.values().filter_map(|site| site.try_lock().ok()) {
                site.close_idle(self, 0);
            }
        }
        has_room()
    }

    /// Borra todo lo guardado. A quien tenga algo abierto se le cierra.
    pub fn clear(&self) {
        self.is_read.get_or_init(|| self.read_sites());
        let all: Vec<_> = lock(&self.sites).values().cloned().collect();
        for site in all {
            let mut site = lock(&site);
            site.clear(self);
            site.is_persisted = false;
        }
    }
}

impl Drop for Vault {
    fn drop(&mut self) {
        // Al cerrar bien, que quede todo de verdad en el disco.
        for site in lock(&self.sites).values() {
            if let Ok(mut site) = site.try_lock() {
                site.close_idle(self, 0);
            }
        }
    }
}
