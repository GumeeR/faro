//! Dos ventanas de Faro con el mismo perfil: lo que ha guardado la otra se junta con lo de esta.
//!
//! Se comparan tres cosas: lo que había la última vez que las dos estaban de acuerdo, lo que hay aquí y lo que hay en el disco. Lo que falta en un lado
//! y estaba al principio es que se ha quitado; lo que no estaba es que es nuevo.

use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher as _, BuildHasherDefault, DefaultHasher};

use super::{Items, Seen};

pub(super) fn digest<T: std::hash::Hash>(value: &T) -> u64 {
    BuildHasherDefault::<DefaultHasher>::default().hash_one(value)
}

/// En qué estaban de acuerdo.
#[derive(Default)]
pub(super) struct Base {
    /// Las páginas vistas, y cuándo.
    pub seen: HashMap<String, u64>,
    pub bookmarks: HashSet<String>,
    /// Lo de cada origen, resumido.
    pub storage: HashMap<String, u64>,
    pub cookies: HashSet<u64>,
}

pub(super) fn seen(base: &HashMap<String, u64>, ours: &[Seen], theirs: Vec<Seen>) -> Vec<Seen> {
    let mut theirs: HashMap<String, Seen> = theirs.into_iter().map(|seen| (seen.url.clone(), seen)).collect();
    let mut all = Vec::with_capacity(ours.len());
    for own in ours {
        match theirs.remove(&own.url) {
            Some(other) => {
                let times = own.times.max(other.times);
                all.push(Seen { times, ..if other.when > own.when { other } else { own.clone() } });
            }
            // La otra la ha quitado, y aquí no se ha vuelto a ver.
            None if base.get(&own.url).is_some_and(|when| own.when <= *when) => {}
            None => all.push(own.clone()),
        }
    }
    all.extend(theirs.into_values().filter(|other| base.get(&other.url).is_none_or(|when| other.when > *when)));
    all.sort_by(|a, b| (a.when, &a.url).cmp(&(b.when, &b.url)));
    all
}

pub(super) fn bookmarks(
    base: &HashSet<String>,
    ours: &[(String, String)],
    theirs: Vec<(String, String)>,
) -> Vec<(String, String)> {
    let has = |list: &[(String, String)], url: &str| list.iter().any(|(other, _)| other == url);
    let mut all: Vec<_> = ours.iter().filter(|(url, _)| has(&theirs, url) || !base.contains(url)).cloned().collect();
    all.extend(theirs.into_iter().filter(|(url, _)| !has(ours, url) && !base.contains(url)));
    all
}

/// De cada origen se queda entero lo de quien lo haya cambiado; si han sido los dos, lo de aquí.
pub(super) fn storage(
    base: &HashMap<String, u64>,
    ours: &HashMap<String, Items>,
    mut theirs: HashMap<String, Items>,
) -> HashMap<String, Items> {
    let origins: HashSet<String> = ours.keys().chain(theirs.keys()).cloned().collect();
    let pick = |origin: String| {
        let own = ours.get(&origin);
        let items = if own.map(digest).as_ref() == base.get(&origin) { theirs.remove(&origin) } else { own.cloned() };
        Some((origin, items?))
    };
    origins.into_iter().filter_map(pick).collect()
}

/// De qué cookie es una línea: su dominio, su ruta y su nombre.
pub(crate) fn cookie_key(line: &str) -> Option<[&str; 3]> {
    let mut fields = line.splitn(7, '\t').skip(3);
    Some([fields.next()?, fields.next()?, fields.next()?])
}

/// Las cookies que ha puesto o cambiado la otra ventana, menos las que también han cambiado aquí.
pub(super) fn new_cookies(base: &HashSet<u64>, ours: &str, theirs: &str) -> String {
    let own: HashMap<_, _> = ours.lines().filter_map(|line| Some((cookie_key(line)?, line))).collect();
    let is_new = |line: &&str| {
        let known = cookie_key(line).and_then(|key| own.get(&key));
        !base.contains(&digest(line)) && known.is_none_or(|own| own != line && base.contains(&digest(own)))
    };
    theirs.lines().filter(is_new).map(|line| format!("{line}\n")).collect()
}
