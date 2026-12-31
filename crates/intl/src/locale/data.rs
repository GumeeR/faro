//! Lectura de los datos de idiomas.
//!
//! Los archivos de `datos/` son texto: secciones con líneas `clave<TAB>valor` ordenadas por bytes. Aquí solo se parten en
//! trozos (nada se copia: todo son vistas de los archivos incluidos en el programa) y se buscan recorriendo la herencia de
//! cada idioma. El formato lo define `herramientas/intl-datos.mjs`.

use super::files::{FILES, WORLD};
use crate::Width;
use std::sync::OnceLock;

/// Pares de clave y valor en orden de bytes.
type Section = Vec<(&'static str, &'static str)>;

/// Un archivo ya partido.
#[derive(Debug)]
struct Table {
    sections: Vec<(&'static str, Section)>,
}

impl Table {
    fn parse(text: &'static str) -> Table {
        let mut sections: Vec<(&'static str, Section)> = Vec::new();
        for line in text.lines() {
            if let Some((key, value)) = line.split_once('\t') {
                if let Some((_, section)) = sections.last_mut() {
                    section.push((key, value));
                }
            } else if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                sections.push((name, Vec::new()));
            }
        }
        Table { sections }
    }

    fn section(&self, name: &str) -> &[(&'static str, &'static str)] {
        self.sections.iter().find(|(n, _)| *n == name).map_or(&[], |(_, s)| s)
    }

    fn get(&self, section: &str, key: &str) -> Option<&'static str> {
        let section = self.section(section);
        section.binary_search_by(|(k, _)| (*k).cmp(key)).ok().map(|i| section[i].1)
    }
}

/// Los datos de un idioma, con lo que hereda de sus padres.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LocaleData {
    index: usize,
}

impl PartialEq for LocaleData {
    fn eq(&self, other: &LocaleData) -> bool {
        self.index == other.index
    }
}

fn table(index: usize) -> &'static Table {
    static TABLES: [OnceLock<Table>; FILES.len()] = [const { OnceLock::new() }; FILES.len()];
    TABLES[index].get_or_init(|| Table::parse(FILES[index].2))
}

impl LocaleData {
    /// El inglés: aquí se cae cuando no hay nada mejor.
    pub(crate) fn english() -> LocaleData {
        LocaleData::find("en").expect("el inglés va siempre en el programa")
    }

    /// Los datos de una etiqueta exacta (`es-CO`), si se tienen.
    pub(crate) fn find(name: &str) -> Option<LocaleData> {
        // El primero es la raíz, que no es un idioma.
        FILES.iter().skip(1).position(|(n, ..)| *n == name).map(|i| LocaleData { index: i + 1 })
    }

    pub(crate) fn all() -> impl Iterator<Item = LocaleData> {
        (1..FILES.len()).map(|index| LocaleData { index })
    }

    pub(crate) fn name(self) -> &'static str {
        FILES[self.index].0
    }

    /// Posición en la tabla de idiomas: sirve de clave a las cachés.
    pub(crate) fn index(self) -> usize {
        self.index
    }

    pub(crate) const COUNT: usize = FILES.len();

    /// Este idioma, su padre, el padre de su padre… hasta la raíz.
    fn chain(self) -> impl Iterator<Item = usize> {
        std::iter::successors(Some(self.index), |i| FILES[*i].1)
    }

    /// El valor de una clave, o vacío si no lo define nadie. Un valor vacío en un hijo tapa el de su padre.
    pub(crate) fn get(self, section: &str, key: &str) -> &'static str {
        self.chain().find_map(|i| table(i).get(section, key)).unwrap_or("")
    }

    /// Los campos de un valor, separados por `|`. Los que faltan al final salen vacíos.
    pub(crate) fn fields<const N: usize>(self, section: &str, key: &str) -> [&'static str; N] {
        split(self.get(section, key))
    }

    /// Las entradas de una sección, primero las propias y luego las heredadas que no estén ya: el orden en que las ve ICU.
    pub(crate) fn entries(self, section: &str) -> Section {
        let mut out: Section = Vec::new();
        for i in self.chain() {
            let known = out.len();
            for &(key, value) in table(i).section(section) {
                if !out[..known].iter().any(|(k, _)| *k == key) {
                    out.push((key, value));
                }
            }
        }
        out
    }

    /// `long`, `short` y `narrow` repiten muchas veces lo mismo: un ancho vacío toma el anterior.
    pub(crate) fn by_width(self, section: &str, prefix: &str, width: Width) -> &'static str {
        let widths = [Width::Narrow, Width::Short, Width::Long];
        let skip = widths.iter().position(|w| *w == width).unwrap_or(0);
        let mut key = String::with_capacity(prefix.len() + 8);
        for w in &widths[skip..] {
            key.clear();
            key.push_str(prefix);
            key.push('/');
            key.push_str(w.as_str());
            let value = self.get(section, &key);
            if !value.is_empty() {
                return value;
            }
        }
        ""
    }

    /// Un valor que depende del sistema de cifras. Si el sistema no tiene uno propio vale el de «casi todos» (`*`), y los campos
    /// que queden vacíos son los de las cifras latinas.
    pub(crate) fn by_digits<const N: usize>(self, section: &str, system: &str, rest: &str) -> [&'static str; N] {
        let latin = split::<N>(self.get(section, &format!("latn{rest}")));
        if system == "latn" {
            return latin;
        }
        let mut own = self.get(section, &format!("{system}{rest}"));
        if own.is_empty() {
            own = self.get(section, &format!("*{rest}"));
        }
        let own = split::<N>(own);
        std::array::from_fn(|i| if own[i].is_empty() { latin[i] } else { own[i] })
    }
}

/// Un valor de `world.txt`: lo que no depende del idioma.
pub(crate) fn world(section: &str, key: &str) -> Option<&'static str> {
    world_table().get(section, key)
}

/// Una sección entera de `world.txt`.
pub(crate) fn world_section(section: &str) -> &'static [(&'static str, &'static str)] {
    world_table().section(section)
}

fn world_table() -> &'static Table {
    static TABLE: OnceLock<Table> = OnceLock::new();
    TABLE.get_or_init(|| Table::parse(WORLD))
}

/// Un valor de `lugares.txt`: lo que se sabe de cada lengua y de cada país aunque no haya textos suyos.
pub(super) fn place(section: &str, key: &str) -> Option<&'static str> {
    static TABLE: OnceLock<Table> = OnceLock::new();
    TABLE.get_or_init(|| Table::parse(include_str!("../../datos/lugares/lugares.txt"))).get(section, key)
}

/// Parte por `|` en exactamente `N` campos.
pub(crate) fn split<const N: usize>(value: &'static str) -> [&'static str; N] {
    let mut parts = value.split('|');
    std::array::from_fn(|_| parts.next().unwrap_or(""))
}
