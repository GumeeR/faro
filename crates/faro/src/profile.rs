//! Lo que Faro recuerda de un día para otro: historial, marcadores, cookies y lo que guardan las páginas.

mod disk;
mod merge;
mod shield;

use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use faro_filter::Choice;
use faro_url::Url;
use faro_web::Vault;

pub(crate) use self::merge::cookie_key;
use self::merge::{Base, digest};

/// Páginas que se recuerdan.
const MAX_SEEN: usize = 5000;

/// Los archivos.
const HISTORY: &str = "historial";
const BOOKMARKS: &str = "marcadores";
const STORAGE: &str = "almacenes";
const COOKIES: &str = "cookies";
const NAMES: [&str; 4] = [HISTORY, BOOKMARKS, STORAGE, COOKIES];
/// Las pestañas abiertas. Al cerrar bien se borra, así que si está es que la última vez no se cerró bien.
const SESSION: &str = "sesion";
const MAX_TABS: usize = 500;

/// Una página visitada.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Seen {
    pub url: String,
    pub title: String,
    /// Cuándo fue la última vez, en segundos desde 1970.
    pub when: u64,
    pub times: u32,
}

/// Lo guardado por las páginas de un origen.
type Items = Vec<(String, String)>;

#[derive(Default)]
pub(crate) struct Profile {
    /// Dónde se guarda. Sin carpeta, no se guarda.
    dir: Option<PathBuf>,
    /// De la más antigua a la más reciente.
    pub seen: Vec<Seen>,
    /// Dirección y título.
    pub bookmarks: Vec<(String, String)>,
    storage: HashMap<String, Items>,
    pub cookies: String,
    /// Las pestañas que había cuando Faro se cerró de golpe.
    pub interrupted: Vec<(String, String)>,
    is_dirty: bool,
    /// Lo que había en el disco la última vez que se miró.
    base: Base,
    /// Cómo quedó cada archivo, y un resumen de lo que hay en él.
    known: [(disk::Stamp, u64); 4],
    /// Mientras esté abierto, las pestañas que se guardan son las de esta ventana.
    owner: Option<File>,
    /// Lo que hay en el archivo de las pestañas.
    session: String,
    /// Ya se ha dicho que no se puede guardar.
    has_complained: bool,
}

pub(crate) fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |t| t.as_secs())
}

/// Un campo en una línea: sin tabuladores ni saltos.
fn pack(text: &str) -> String {
    text.replace('\\', "\\\\").replace('\t', "\\t").replace('\n', "\\n").replace('\r', "\\r")
}

fn unpack(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some('t') => out.push('\t'),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some(other) => out.push(other),
                None => {}
            },
            c => out.push(c),
        }
    }
    out
}

/// La carpeta de siempre: `~/Library/Application Support/Faro`.
pub(crate) fn default_dir() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    Some(if cfg!(target_os = "macos") { home.join("Library/Application Support/Faro") } else { home.join(".faro") })
}

/// Los campos de una línea.
fn fields(line: &str) -> Vec<String> {
    line.split('\t').map(unpack).collect()
}

/// Las líneas de un archivo que se entienden. Las que no, se cuentan: antes de guardar encima hay que apartarlas. Los campos que sobren serán de
/// otra versión.
fn parse<T>(text: &str, bad: &mut usize, read: impl Fn(&[String]) -> Option<T>) -> Vec<T> {
    let all = text.lines().filter(|line| !line.is_empty()).map(|line| read(&fields(line)));
    all.inspect(|item| *bad += usize::from(item.is_none())).flatten().collect()
}

fn read_seen(fields: &[String]) -> Option<Seen> {
    let [when, times, url, title, ..] = fields else { return None };
    let (when, times) = (when.parse().ok()?, times.parse().ok()?);
    (!url.is_empty()).then(|| Seen { url: url.clone(), title: title.clone(), when, times })
}

fn read_pair(fields: &[String]) -> Option<(String, String)> {
    let [url, title, ..] = fields else { return None };
    (!url.is_empty()).then(|| (url.clone(), title.clone()))
}

fn read_item(fields: &[String]) -> Option<(String, (String, String))> {
    let [origin, key, value] = fields else { return None };
    Some((origin.clone(), (key.clone(), value.clone())))
}

fn group(items: Vec<(String, (String, String))>) -> HashMap<String, Items> {
    let mut out: HashMap<String, Items> = HashMap::new();
    for (origin, item) in items {
        out.entry(origin).or_default().push(item);
    }
    out
}

fn write_pairs(pairs: &[(String, String)]) -> String {
    pairs.iter().map(|(url, title)| format!("{}\t{}\n", pack(url), pack(title))).collect()
}

/// Lo que hay en el disco.
struct Stored {
    seen: Vec<Seen>,
    bookmarks: Vec<(String, String)>,
    storage: HashMap<String, Items>,
    cookies: String,
}

impl Stored {
    /// Lo que falte o no se entienda, se queda vacío.
    fn read(dir: &Path) -> Stored {
        let mut bad = [0; 3];
        let texts = NAMES.map(|name| disk::read(dir, name));
        let seen = parse(&texts[0], &mut bad[0], read_seen);
        let bookmarks = parse(&texts[1], &mut bad[1], read_pair);
        let storage = group(parse(&texts[2], &mut bad[2], read_item));
        for (name, _) in NAMES.into_iter().zip(bad).filter(|(_, bad)| *bad > 0) {
            disk::set_aside(dir, name);
        }
        let [.., cookies] = texts;
        Stored { seen, bookmarks, storage, cookies }
    }
}

impl Profile {
    /// Lee una carpeta. Lo que falte o no se entienda, se queda vacío.
    pub fn open(dir: Option<PathBuf>) -> Profile {
        let Some(dir) = dir else { return Profile::default() };
        // Con el cerrojo, para no leer entre dos archivos que está cambiando otra ventana. Si no se puede, se lee igual.
        let _lock = disk::lock(&dir).ok();
        let known = NAMES.map(|name| (disk::stamp(&dir, name), 0));
        let Stored { seen, bookmarks, storage, cookies } = Stored::read(&dir);
        let mut out = Profile { seen, bookmarks, storage, cookies, known, ..Profile::default() };
        out.owner = disk::own(&dir);
        if out.owner.is_some() {
            out.session = disk::read(&dir, SESSION);
            out.interrupted = parse(&out.session, &mut 0, read_pair);
        }
        out.dir = Some(dir);
        out.agree();
        out
    }

    /// Lo de aquí y lo del disco es lo mismo.
    fn agree(&mut self) {
        self.base = Base {
            seen: self.seen.iter().map(|seen| (seen.url.clone(), seen.when)).collect(),
            bookmarks: self.bookmarks.iter().map(|(url, _)| url.clone()).collect(),
            storage: self.storage.iter().map(|(origin, items)| (origin.clone(), digest(items))).collect(),
            cookies: self.cookies.lines().map(|line| digest(&line)).collect(),
        };
    }

    /// Guarda lo que haya cambiado. Devuelve las cookies que haya puesto otra ventana de Faro con el mismo perfil.
    pub fn save(&mut self) -> String {
        let Some(dir) = self.dir.clone().filter(|_| self.is_dirty) else { return String::new() };
        let mut cookies = String::new();
        match self.write(&dir, &mut cookies) {
            Ok(()) => (self.is_dirty, self.has_complained) = (false, false),
            // Se volverá a probar dentro de un rato.
            Err(error) => {
                if !std::mem::replace(&mut self.has_complained, true) {
                    eprintln!("faro: no se puede guardar en {}: {error}", dir.display());
                }
            }
        }
        cookies
    }

    fn write(&mut self, dir: &Path, cookies: &mut String) -> io::Result<()> {
        disk::create(dir)?;
        let _lock = disk::lock(dir)?;
        let has_changed = NAMES.iter().zip(&self.known).any(|(name, (stamp, _))| disk::stamp(dir, name) != *stamp);
        if has_changed {
            let theirs = Stored::read(dir);
            *cookies = merge::new_cookies(&self.base.cookies, &self.cookies, &theirs.cookies);
            self.seen = merge::seen(&self.base.seen, &self.seen, theirs.seen);
            self.seen.drain(..self.seen.len().saturating_sub(MAX_SEEN));
            self.bookmarks = merge::bookmarks(&self.base.bookmarks, &self.bookmarks, theirs.bookmarks);
            self.storage = merge::storage(&self.base.storage, &self.storage, theirs.storage);
            self.cookies.insert_str(0, cookies);
        }
        let mut history = String::new();
        for s in &self.seen {
            let _ = writeln!(history, "{}\t{}\t{}\t{}", s.when, s.times, pack(&s.url), pack(&s.title));
        }
        let mut origins: Vec<_> = self.storage.iter().collect();
        origins.sort_by_key(|(origin, _)| *origin);
        let mut storage = String::new();
        for (origin, items) in origins {
            for (key, value) in items {
                let _ = writeln!(storage, "{}\t{}\t{}", pack(origin), pack(key), pack(value));
            }
        }
        // Aunque uno falle, los demás se guardan.
        let mut done = Ok(());
        let texts = [&history, &write_pairs(&self.bookmarks), &storage, &self.cookies];
        for ((name, text), known) in NAMES.into_iter().zip(texts).zip(&mut self.known) {
            let summary = digest(text);
            if known.1 == summary && disk::stamp(dir, name) == known.0 {
                continue;
            }
            match disk::write(dir, name, text) {
                Ok(()) => *known = (disk::stamp(dir, name), summary),
                Err(error) => done = Err(io::Error::new(error.kind(), format!("{name}: {error}"))),
            }
        }
        if done.is_ok() {
            self.agree();
        }
        done
    }

    /// Apunta las pestañas abiertas, por si Faro no llega a cerrarse bien. Solo las de la primera ventana: dos no caben en un archivo.
    pub fn keep_session(&mut self, tabs: &[(String, String)]) {
        let Some(dir) = self.dir.as_ref().filter(|_| self.owner.is_some()) else { return };
        // Las de la otra vez siguen pendientes mientras no se cierre bien.
        let is_open = |url: &str| tabs.iter().any(|(open, _)| open == url);
        let old = self.interrupted.iter().filter(|(url, _)| !is_open(url)).take(MAX_TABS).cloned();
        let all: Vec<_> = tabs.iter().take(MAX_TABS).cloned().chain(old).collect();
        let text = write_pairs(&all);
        if text != self.session && disk::write(dir, SESSION, &text).is_ok() {
            self.session = text;
        }
    }

    /// Faro se cierra como es debido.
    pub fn end_session(&mut self) {
        if let Some(dir) = self.dir.as_ref().filter(|_| self.owner.is_some()) {
            disk::remove(dir, SESSION);
        }
    }

    pub fn touch(&mut self) {
        self.is_dirty = true;
    }

    /// Apunta una visita, o el título de la última si es la misma página.
    pub fn visit(&mut self, url: &str, title: &str, is_new: bool) {
        self.is_dirty = true;
        let known = self.seen.iter().rposition(|s| s.url == url).map(|at| self.seen.remove(at));
        let mut seen = known.unwrap_or(Seen { url: url.to_owned(), title: String::new(), when: 0, times: 0 });
        if !title.is_empty() {
            title.clone_into(&mut seen.title);
        }
        if is_new {
            seen.times += 1;
        }
        seen.when = now();
        self.seen.push(seen);
        if self.seen.len() > MAX_SEEN {
            self.seen.remove(0);
        }
    }

    /// Quita una visita que no ha hecho la persona.
    pub fn unvisit(&mut self, url: &str) {
        let Some(at) = self.seen.iter().rposition(|seen| seen.url == url) else { return };
        self.is_dirty = true;
        if self.seen[at].times <= 1 {
            self.seen.remove(at);
        } else {
            self.seen[at].times -= 1;
        }
    }

    pub fn is_bookmarked(&self, url: &str) -> bool {
        self.bookmarks.iter().any(|(u, _)| u == url)
    }

    /// Pone o quita un marcador.
    pub fn toggle_bookmark(&mut self, url: &str, title: &str) {
        self.is_dirty = true;
        if self.is_bookmarked(url) {
            self.bookmarks.retain(|(u, _)| u != url);
        } else {
            self.bookmarks.push((url.to_owned(), title.to_owned()));
        }
    }

    /// Las páginas que mejor encajan con lo que se está escribiendo: las que tienen todas las palabras, primero las más vistas.
    pub fn suggest(&self, text: &str, limit: usize) -> Vec<(String, String)> {
        let words: Vec<String> = text.to_lowercase().split_whitespace().map(str::to_owned).collect();
        if words.is_empty() {
            return Vec::new();
        }
        let marked = self.bookmarks.iter().map(|(url, title)| (url, title, 1_000_000));
        let seen = self.seen.iter().enumerate().map(|(i, s)| (&s.url, &s.title, s.times as usize * 50 + i / 10));
        let mut found: Vec<(usize, &String, &String)> = Vec::new();
        for (url, title, weight) in marked.chain(seen) {
            let whole = format!("{} {}", url.to_lowercase(), title.to_lowercase());
            let is_known = found.iter().any(|(_, u, _)| *u == url);
            if is_known || !words.iter().all(|w| whole.contains(w.as_str())) {
                continue;
            }
            let bare = url.split("://").last().unwrap_or(url).trim_start_matches("www.").to_lowercase();
            let bonus = if bare.starts_with(&words[0]) { 10_000_000 } else { 0 };
            found.push((weight + bonus, url, title));
        }
        found.sort_by_key(|(weight, ..)| std::cmp::Reverse(*weight));
        found.into_iter().take(limit).map(|(_, url, title)| (url.clone(), title.clone())).collect()
    }

    pub fn storage(&self, origin: &str) -> Items {
        self.storage.get(origin).cloned().unwrap_or_default()
    }

    pub fn set_storage(&mut self, origin: &str, items: Items) {
        self.is_dirty = true;
        if items.is_empty() {
            self.storage.remove(origin);
        } else {
            self.storage.insert(origin.to_owned(), items);
        }
    }

    /// Dónde guardan las páginas sus bases de datos. Si no se puede usar la carpeta, o ya la tiene otra ventana de Faro, duran lo que dure esta.
    pub fn vault(&self) -> Arc<Vault> {
        let Some(dir) = &self.dir else { return Vault::in_memory() };
        Vault::at(&dir.join("datos")).unwrap_or_else(|error| {
            eprintln!("faro: las bases de datos de las páginas no se van a guardar: {error}");
            Vault::in_memory()
        })
    }

    /// Hay un marcador de alguna página de ese origen.
    pub fn has_bookmark_in(&self, origin: &str) -> bool {
        let is_inside = |url: &str| Url::parse(url).is_ok_and(|url| url.origin().to_string() == origin);
        self.bookmarks.iter().any(|(url, _)| is_inside(url))
    }

    /// Olvida las páginas vistas, las cookies y lo que han guardado. Los marcadores se quedan.
    pub fn forget(&mut self) {
        self.is_dirty = true;
        self.seen.clear();
        let choice = self.shield();
        self.storage.clear();
        // Los sitios en los que no se bloquea dicen por dónde se ha pasado. Que no se bloquee en ninguno es un ajuste, y se queda.
        self.set_shield(&Choice { is_off: choice.is_off, ..Choice::default() });
        self.cookies.clear();
        self.interrupted.clear();
        if let Some(dir) = &self.dir {
            NAMES.iter().for_each(|name| disk::remove_spoiled(dir, name));
        }
    }
}

#[cfg(test)]
mod tests;
