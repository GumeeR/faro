//! El tipo [`Name`]: nombres que se comparan como enteros.

use std::borrow::Borrow;
use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::ops::Deref;
use std::sync::Arc;

use crate::names::KNOWN;

/// Nombre local de un elemento o de un atributo, o prefijo de un espacio de nombres.
///
/// Los corrientes (los de [`names`](crate::names)) son un número: compararlos o copiarlos cuesta lo que un entero. Los demás guardan
/// su texto y lo comparten entre copias. Distingue mayúsculas: quien siga las reglas de HTML ha de pasar antes a minúsculas.
///
/// ```
/// use faro_dom::{Name, names};
///
/// let name = Name::new("table");
/// assert_eq!(name, names::TABLE);
/// assert!(matches!(name, names::TABLE | names::TBODY));
/// assert_eq!(Name::new("mi-boton"), "mi-boton");
/// ```
#[derive(Clone, PartialEq, Eq)]
pub struct Name(Repr);

/// Un texto de la tabla **siempre** se guarda como `Known`. Por eso comparar las dos variantes entre sí no hace falta.
#[derive(Clone, PartialEq, Eq)]
enum Repr {
    Known(u16),
    Other(Arc<str>),
}

impl Name {
    /// El nombre que se escribe `text`.
    pub fn new(text: &str) -> Name {
        match find(text) {
            Some(index) => Name(Repr::Known(index)),
            None => Name(Repr::Other(Arc::from(text))),
        }
    }

    pub(crate) const fn known(index: u16) -> Name {
        Name(Repr::Known(index))
    }

    /// Su texto.
    pub fn as_str(&self) -> &str {
        match &self.0 {
            Repr::Known(index) => KNOWN[*index as usize],
            Repr::Other(text) => text,
        }
    }
}

impl Deref for Name {
    type Target = str;
    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl AsRef<str> for Name {
    fn as_ref(&self) -> &str {
        self
    }
}

impl Borrow<str> for Name {
    fn borrow(&self) -> &str {
        self
    }
}

impl Hash for Name {
    // Como `str`, que es lo que exige `Borrow`: así un `HashMap<Name, _>` se consulta con un `&str`.
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_str().hash(state);
    }
}

impl Ord for Name {
    fn cmp(&self, other: &Name) -> Ordering {
        self.as_str().cmp(other)
    }
}

impl PartialOrd for Name {
    fn partial_cmp(&self, other: &Name) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq<str> for Name {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}

impl PartialEq<&str> for Name {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

impl From<&str> for Name {
    fn from(text: &str) -> Name {
        Name::new(text)
    }
}

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self)
    }
}

impl fmt::Debug for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_str(), f)
    }
}

/// Declara una constante por nombre y la tabla [`KNOWN`] con todos los textos en el mismo orden.
macro_rules! known_names {
    ($($constant:ident = $text:literal,)*) => {
        #[allow(non_camel_case_types, clippy::upper_case_acronyms)]
        #[repr(u16)]
        enum Index { $($constant),* }

        pub(crate) static KNOWN: &[&str] = &[$($text),*];

        $(
            #[doc = concat!("`", $text, "`")]
            pub const $constant: crate::Name = crate::Name::known(Index::$constant as u16);
        )*
    };
}
pub(crate) use known_names;

/// Casillas de la tabla de dispersión. Con unos 800 nombres quedan cuatro de cada cinco vacías y casi siempre se acierta a la primera.
const SLOTS: usize = 4096;
const EMPTY: u16 = u16::MAX;

/// Se calcula al compilar: encontrar un nombre no exige preparar nada al arrancar.
static TABLE: [u16; SLOTS] = build_table();

const fn build_table() -> [u16; SLOTS] {
    let mut table = [EMPTY; SLOTS];
    let mut index = 0;
    while index < KNOWN.len() {
        let mut slot = summary(KNOWN[index].as_bytes()) % SLOTS;
        while table[slot] != EMPTY {
            slot = (slot + 1) % SLOTS;
        }
        table[slot] = index as u16;
        index += 1;
    }
    table
}

/// Resume un texto mirando solo su longitud y cinco de sus letras. Reparte los nombres conocidos tan bien como FNV-1a y tarda lo
/// mismo con cinco letras que con cinco mil.
const fn summary(text: &[u8]) -> usize {
    let len = text.len();
    let mut hash = len as u32;
    if len > 0 {
        let picks = [0, len / 4, len / 2, len - 1 - len / 4, len - 1];
        let mut i = 0;
        while i < picks.len() {
            hash = hash.wrapping_mul(0x0100_0193).wrapping_add(text[picks[i]] as u32);
            i += 1;
        }
    }
    (hash ^ (hash >> 15)) as usize
}

fn find(text: &str) -> Option<u16> {
    let mut slot = summary(text.as_bytes()) % SLOTS;
    loop {
        let index = TABLE[slot];
        if index == EMPTY {
            return None;
        }
        if KNOWN[index as usize] == text {
            return Some(index);
        }
        slot = (slot + 1) % SLOTS;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::names;

    #[test]
    fn todos_los_conocidos_se_encuentran_y_no_se_repiten() {
        for (index, text) in KNOWN.iter().enumerate() {
            assert_eq!(find(text), Some(index as u16), "{text}");
        }
        assert_eq!(Name::new("div"), names::DIV);
        assert_eq!(names::VIEW_BOX, "viewBox");
        assert_eq!(names::CLIP_PATH, "clip-path");
        assert_eq!(names::CLIP_PATH_ELEMENT, "clipPath");
    }

    #[test]
    fn los_desconocidos_se_comparan_por_su_texto() {
        assert_eq!(Name::new("x-boton"), Name::new("x-boton"));
        assert_ne!(Name::new("x-boton"), Name::new("X-boton"));
        assert_ne!(Name::new(""), names::A);
        assert_eq!(Name::new(""), "");
        assert_ne!(Name::new("DIV"), names::DIV);
    }

    #[test]
    fn un_mapa_de_nombres_se_consulta_con_un_texto() {
        let map = faro_base::hash::HashMap::from_iter([(names::DIV, 1), (Name::new("x-y"), 2)]);
        assert_eq!((map.get("div"), map.get("x-y"), map.get("p")), (Some(&1), Some(&2), None));
    }

    #[test]
    fn ocupa_dos_palabras() {
        assert_eq!(size_of::<Name>(), 16);
    }
}
