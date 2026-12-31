//! Las fuentes instaladas en el equipo.
//!
//! La primera vez que hace falta una se echa un vistazo a todas ([`scan`]) y se apuntan sus nombres. El archivo de cada
//! una no se abre de verdad hasta que alguien la usa.

mod cascade;
pub(crate) mod scan;

use faro_base::hash::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

use crate::file::FontFile;
use crate::matching::BOLD;
use crate::tables::cmap::Pages;
use crate::{Face, Tag};
use scan::{Scanned, Style, Traits, scan};

/// Hilos que leen archivos a la vez. Con más no va más rápido: el disco no da para tanto.
const READERS: usize = 4;
/// Carpetas dentro de carpetas que se recorren.
const MAX_DEPTH: u32 = 6;

/// Todas las fuentes de unas carpetas.
#[derive(Default)]
pub(crate) struct Catalog {
    entries: Vec<Entry>,
    /// Por nombre de familia en minúsculas. Las internas de Apple empiezan por un punto.
    families: HashMap<String, Vec<EntryId>>,
    /// Por nombre PostScript, también en minúsculas. Aquí no están las internas.
    postscript_names: HashMap<String, EntryId>,
    /// Por nombre completo: «Helvetica Neue Light».
    full_names: HashMap<String, EntryId>,
    /// Todas, en el orden en que se prueban para un carácter que no tiene ninguna de las habituales.
    by_script: Vec<EntryId>,
}

/// Una fuente del catálogo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct EntryId(u32);

pub(crate) struct Entry {
    file: Arc<LazyFile>,
    info: Scanned,
}

/// Un archivo que se abre la primera vez que se usa.
struct LazyFile {
    path: PathBuf,
    file: OnceLock<Option<Arc<FontFile>>>,
    /// Las fuentes que contiene. Las variantes de una variable comparten la suya.
    faces: Vec<LazyFace>,
}

#[derive(Default)]
struct LazyFace {
    face: OnceLock<Option<Arc<Face>>>,
    /// Qué caracteres puede tener. Se averigua sin abrir la fuente.
    pages: OnceLock<Option<Pages>>,
}

impl Catalog {
    /// Las fuentes del equipo. Todos los que las piden comparten la misma lista.
    pub fn system() -> &'static Catalog {
        static SYSTEM: OnceLock<Catalog> = OnceLock::new();
        SYSTEM.get_or_init(|| Catalog::read(&directories()))
    }

    /// Mira todas las fuentes de unas carpetas y de las que tengan dentro.
    pub fn read(directories: &[PathBuf]) -> Catalog {
        let mut paths = Vec::new();
        for directory in directories {
            collect_files(directory, 0, &mut paths);
        }
        // Que el resultado no dependa del orden en que el disco devuelve los archivos.
        paths.sort();
        paths.dedup();
        let mut catalog = Catalog::default();
        for (path, scanned) in paths.iter().zip(scan_all(&paths)) {
            catalog.add(path, scanned);
        }
        // Si dos fuentes de una familia se parecen lo mismo a lo pedido, gana la corriente.
        let entries = &catalog.entries;
        catalog.families.values_mut().for_each(|f| f.sort_by_key(|id| !entries[id.0 as usize].info.is_regular));
        // LastResort tiene un dibujo para cada carácter, pero solo dice de qué bloque es.
        catalog.by_script = catalog.ids().filter(|id| catalog.entry(*id).family() != ".LastResort").collect();
        // Primero las hechas para una sola escritura, y las demás por su nombre, como CoreText.
        catalog.by_script.sort_by_key(|id| {
            let name = entries[id.0 as usize].postscript_name();
            (!name.starts_with("Noto"), name.starts_with(".."), name)
        });
        catalog
    }

    fn add(&mut self, path: &Path, scanned: Vec<Scanned>) {
        let Some(count) = scanned.iter().map(|s| s.index as usize + 1).max() else { return };
        let faces = (0..count).map(|_| LazyFace::default()).collect();
        let file = Arc::new(LazyFile { path: path.to_owned(), file: OnceLock::new(), faces });
        for info in scanned {
            let id = EntryId(self.entries.len() as u32);
            let is_internal = info.is_internal();
            // A las internas a veces les ponen el nombre corriente en algún idioma. Que no se mezclen con las que se
            // pueden pedir.
            for family in info.families.iter().filter(|family| !is_internal || family.starts_with('.')) {
                let members = self.families.entry(family.to_lowercase()).or_default();
                // Un nombre puede repetirse en varios idiomas.
                if members.last() != Some(&id) {
                    members.push(id);
                }
            }
            if !is_internal {
                self.postscript_names.entry(info.postscript_name.to_lowercase()).or_insert(id);
                self.full_names.entry(info.full_name.to_lowercase()).or_insert(id);
            }
            self.entries.push(Entry { file: file.clone(), info });
        }
    }

    /// Las fuentes de una familia; ninguna si no está instalada.
    pub fn family(&self, name: &str) -> &[EntryId] {
        self.families.get(&name.to_lowercase()).map_or(&[], Vec::as_slice)
    }

    /// Una fuente por su nombre PostScript: `HelveticaNeue-Light`.
    pub fn by_postscript_name(&self, name: &str) -> Option<EntryId> {
        self.postscript_names.get(&name.to_lowercase()).copied()
    }

    /// Una fuente por su nombre PostScript o por el completo, que es como las busca `local()`.
    pub fn by_name(&self, name: &str) -> Option<EntryId> {
        self.by_postscript_name(name).or_else(|| self.full_names.get(&name.to_lowercase()).copied())
    }

    pub fn entry(&self, id: EntryId) -> &Entry {
        &self.entries[id.0 as usize]
    }

    pub fn ids(&self) -> impl Iterator<Item = EntryId> {
        (0..self.entries.len() as u32).map(EntryId)
    }
}

impl Entry {
    pub fn traits(&self) -> Traits {
        self.info.traits
    }

    pub fn style(&self) -> Style {
        self.info.style
    }

    pub fn postscript_name(&self) -> &str {
        &self.info.postscript_name
    }

    /// Un nombre de su familia con el que se la puede encontrar.
    pub fn family(&self) -> &str {
        let is_internal = self.info.is_internal();
        self.info.families.iter().find(|family| !is_internal || family.starts_with('.')).map_or("", String::as_str)
    }

    /// Lo gruesa que se ve, en la escala de CoreText.
    fn heaviness(&self) -> f32 {
        self.info.heaviness
    }

    /// Verdadero si no hace falta fingir la negrita.
    pub fn is_bold(&self) -> bool {
        self.info.heaviness >= cascade::heaviness(BOLD)
    }

    /// Valores de los ejes con los que se obtiene.
    pub fn axes(&self) -> &[(Tag, f32)] {
        &self.info.axes
    }

    /// La fuente, abierta. `None` si el archivo ya no está o tiene roto algo imprescindible.
    pub fn face(&self) -> Option<Arc<Face>> {
        let LazyFile { path, file, faces } = &*self.file;
        let open = || {
            let file = file.get_or_init(|| FontFile::open(path).ok().map(Arc::new)).as_ref()?;
            Face::new(file, self.info.index).ok().map(Arc::new)
        };
        faces.get(self.info.index as usize)?.face.get_or_init(open).clone()
    }

    /// Si tiene un carácter. No abre la fuente mientras pueda descartarla sin hacerlo.
    pub fn has(&self, c: char) -> bool {
        let pages = |lazy: &LazyFace| lazy.pages.get_or_init(|| scan::pages(&self.file.path, self.info.index)).clone();
        let may_have =
            self.file.faces.get(self.info.index as usize).and_then(pages).is_some_and(|pages| pages.may_have(c));
        may_have && self.face().is_some_and(|face| face.cmap().lookup(c.into()).is_some())
    }
}

/// Mira los archivos entre varios hilos. Devuelve lo que hay en cada uno, en el mismo orden.
fn scan_all(paths: &[PathBuf]) -> Vec<Vec<Scanned>> {
    let next = AtomicUsize::new(0);
    // Un archivo que no es una fuente, o que no se puede leer, no estropea los demás.
    let work = || {
        let mut found = Vec::new();
        while let Some((i, path)) = Some(next.fetch_add(1, Ordering::Relaxed)).and_then(|i| Some((i, paths.get(i)?))) {
            found.push((i, scan(path).unwrap_or_default()));
        }
        found
    };
    let mut results = vec![Vec::new(); paths.len()];
    std::thread::scope(|scope| {
        let readers: Vec<_> = (0..READERS.min(paths.len())).map(|_| scope.spawn(work)).collect();
        for (i, scanned) in readers.into_iter().filter_map(|r| r.join().ok()).flatten() {
            results[i] = scanned;
        }
    });
    results
}

fn collect_files(directory: &Path, depth: u32, paths: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(directory) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        // Se pregunta por el destino y no por el enlace: en Linux muchas fuentes son enlaces simbólicos.
        match std::fs::metadata(&path) {
            Ok(m) if m.is_dir() && depth < MAX_DEPTH => collect_files(&path, depth + 1, paths),
            Ok(m) if m.is_file() && has_font_extension(&path) => paths.push(path),
            _ => {}
        }
    }
}

fn has_font_extension(path: &Path) -> bool {
    let extension = path.extension().and_then(|e| e.to_str()).unwrap_or_default();
    ["ttf", "ttc", "otf", "otc"].iter().any(|known| extension.eq_ignore_ascii_case(known))
}

/// Dónde guardan las fuentes macOS y las distribuciones de Linux.
fn directories() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    if cfg!(target_os = "macos") {
        return vec![
            "/System/Library/Fonts".into(),
            "/Library/Fonts".into(),
            home.join("Library/Fonts"),
            // PingFang, la fuente de los textos en chino, no está con las demás desde macOS 15.
            "/System/Library/PrivateFrameworks/FontServices.framework/Resources/Reserved".into(),
        ];
    }
    let mut list = vec![home.join(".fonts")];
    let data_home = std::env::var_os("XDG_DATA_HOME").map_or_else(|| home.join(".local/share"), PathBuf::from);
    let shared = std::env::var_os("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    list.extend(std::iter::once(data_home).chain(std::env::split_paths(&shared)).map(|data| data.join("fonts")));
    list
}
