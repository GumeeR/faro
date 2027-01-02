//! Claves de propiedad y la tabla de átomos.
//!
//! Buscar una propiedad compara claves sin parar, y comparar textos sería lento. Por eso cada texto que se usa como clave
//! tiene una copia única, su *átomo*: dos claves son iguales si son el mismo puntero.

use std::fmt;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use faro_base::hash::HashSet;
use faro_js_syntax::ast::Name;

use crate::gc::Heap;
use crate::memory::List;
use crate::string::{StrView, StringBuilder, hash_units};
use crate::{Context, JsString, Symbol, Value};

/// Copia única de un texto que se usa como clave y no es un índice.
#[derive(Clone)]
pub struct Atom(JsString);

impl Atom {
    /// El texto.
    pub fn as_string(&self) -> &JsString {
        &self.0
    }
}

impl PartialEq for Atom {
    #[inline]
    fn eq(&self, other: &Atom) -> bool {
        self.0.ptr_eq(&other.0)
    }
}

impl Eq for Atom {}

/// Clave de una propiedad.
///
/// Los textos que son índices de array (`"0"`, `"17"`… hasta 2³²−2) se representan siempre como [`Index`](Self::Index), así
/// que comparar dos claves nunca necesita mirar el texto.
#[derive(Clone, PartialEq, Eq)]
pub enum PropertyKey {
    /// Índice de array.
    Index(u32),
    /// Cualquier otro texto.
    String(Atom),
    /// Símbolo.
    Symbol(Symbol),
}

impl PropertyKey {
    /// Número que distingue a esta clave de cualquier otra viva.
    #[inline]
    pub(crate) fn address(&self) -> usize {
        match self {
            PropertyKey::Index(index) => *index as usize,
            PropertyKey::String(atom) => atom.0.address(),
            PropertyKey::Symbol(symbol) => symbol.address(),
        }
    }

    /// La clave como valor de JavaScript: un texto o un símbolo.
    pub fn to_value(&self) -> Value {
        match self {
            PropertyKey::Index(index) => Value::String(index_to_string(*index)),
            PropertyKey::String(atom) => Value::String(atom.0.clone()),
            PropertyKey::Symbol(symbol) => Value::Symbol(symbol.clone()),
        }
    }

    /// El texto de la clave, o `None` si es un símbolo.
    pub fn as_string(&self) -> Option<JsString> {
        match self {
            PropertyKey::Index(index) => Some(index_to_string(*index)),
            PropertyKey::String(atom) => Some(atom.0.clone()),
            PropertyKey::Symbol(_) => None,
        }
    }

    /// El texto de una clave que ya se sabe que no es un símbolo.
    pub(crate) fn text(&self) -> JsString {
        self.as_string().unwrap_or_else(JsString::empty)
    }

    /// Verdadero si es un símbolo.
    pub fn is_symbol(&self) -> bool {
        matches!(self, PropertyKey::Symbol(_))
    }

    pub(crate) fn is_private(&self) -> bool {
        matches!(self, PropertyKey::Symbol(symbol) if symbol.is_private())
    }

    /// Nombre de una función que se llama como esta clave: los símbolos van entre corchetes.
    pub(crate) fn function_name(&self) -> JsString {
        match self {
            PropertyKey::Symbol(symbol) => match symbol.description() {
                Some(text) if symbol.is_private() => text.clone(),
                Some(text) => {
                    let mut name = StringBuilder::new();
                    name.push_str("[");
                    name.push_js(text);
                    name.push_str("]");
                    name.finish().unwrap_or_else(JsString::empty)
                }
                None => JsString::empty(),
            },
            _ => self.as_string().unwrap_or_else(JsString::empty),
        }
    }
}

pub(crate) fn index_to_string(index: u32) -> JsString {
    JsString::from_latin1(index.to_string().as_bytes())
}

impl Hash for PropertyKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.address().hash(state);
    }
}

impl fmt::Display for PropertyKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PropertyKey::Index(index) => write!(f, "{index}"),
            PropertyKey::String(atom) => atom.0.fmt(f),
            PropertyKey::Symbol(symbol) if symbol.is_private() => {
                symbol.description().map_or(Ok(()), |text| text.fmt(f))
            }
            PropertyKey::Symbol(symbol) => symbol.fmt(f),
        }
    }
}

impl fmt::Debug for PropertyKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// Lo que se puede usar como clave en la API de Rust: `obj.get(ctx, "nombre")`, `obj.get(ctx, 3)`…
pub trait ToKey {
    /// Convierte en clave.
    fn to_key(self, ctx: &Context) -> PropertyKey;
}

impl ToKey for PropertyKey {
    fn to_key(self, _: &Context) -> PropertyKey {
        self
    }
}

impl ToKey for &PropertyKey {
    fn to_key(self, _: &Context) -> PropertyKey {
        self.clone()
    }
}

impl ToKey for &str {
    fn to_key(self, ctx: &Context) -> PropertyKey {
        ctx.heap().key_from_str(self)
    }
}

impl ToKey for &JsString {
    fn to_key(self, ctx: &Context) -> PropertyKey {
        ctx.heap().key(self)
    }
}

impl ToKey for u32 {
    fn to_key(self, ctx: &Context) -> PropertyKey {
        ctx.heap().index_key(u64::from(self))
    }
}

impl ToKey for usize {
    fn to_key(self, ctx: &Context) -> PropertyKey {
        ctx.heap().index_key(self as u64)
    }
}

impl ToKey for u64 {
    fn to_key(self, ctx: &Context) -> PropertyKey {
        ctx.heap().index_key(self)
    }
}

impl ToKey for &Symbol {
    fn to_key(self, _: &Context) -> PropertyKey {
        PropertyKey::Symbol(self.clone())
    }
}

/// El índice de array que representa un texto, si es su forma canónica: `"1"` sí, `"01"` no.
fn array_index(view: StrView<'_>) -> Option<u32> {
    let len = view.len();
    let first = view.get(0)?;
    if len > 10 || !(0x30..=0x39).contains(&first) || (first == 0x30 && len > 1) {
        return None;
    }
    let mut value = 0_u64;
    for unit in view.units() {
        if !(0x30..=0x39).contains(&unit) {
            return None;
        }
        value = value * 10 + u64::from(unit - 0x30);
    }
    // 2³²−1 no es un índice: sería la longitud, que no cabría.
    u32::try_from(value).ok().filter(|&index| index != u32::MAX)
}

impl Heap {
    /// La clave que corresponde a un trozo de texto. Si ya se conoce, no se crea ninguna cadena.
    pub(crate) fn key_from_view(&self, view: StrView<'_>) -> PropertyKey {
        if let Some(index) = array_index(view) {
            return PropertyKey::Index(index);
        }
        if let Some(atom) = self.atoms.borrow().find(view) {
            return PropertyKey::String(atom);
        }
        PropertyKey::String(self.atom(&JsString::from_view(view)))
    }

    /// La clave que corresponde a un texto.
    pub(crate) fn key(&self, text: &JsString) -> PropertyKey {
        if text.is_atom() {
            return PropertyKey::String(Atom(text.clone()));
        }
        match array_index(text.view()) {
            Some(index) => PropertyKey::Index(index),
            None => PropertyKey::String(self.atom(text)),
        }
    }

    pub(crate) fn key_from_str(&self, text: &str) -> PropertyKey {
        if text.is_ascii()
            && let Some(atom) = self.atoms.borrow().find_ascii(text)
        {
            return PropertyKey::String(atom);
        }
        self.key(&JsString::new(text))
    }

    pub(crate) fn index_key(&self, index: u64) -> PropertyKey {
        match u32::try_from(index) {
            Ok(index) if index != u32::MAX => PropertyKey::Index(index),
            _ => PropertyKey::String(self.atom(&JsString::new(&index.to_string()))),
        }
    }

    fn atom(&self, text: &JsString) -> Atom {
        self.atoms.borrow_mut().intern(text)
    }
}

/// Tabla de átomos: direccionamiento abierto con sondeo lineal.
///
/// Los átomos que ya nadie usa se quitan al recolectar, no antes; si no, borrar una propiedad y volver a crearla obligaría
/// a buscar el texto cada vez.
#[derive(Default)]
pub(crate) struct AtomTable {
    slots: List<Option<JsString>>,
    len: usize,
}

impl AtomTable {
    fn probe(&self, hash: u32, same: impl Fn(&JsString) -> bool) -> Result<&JsString, usize> {
        let mask = self.slots.len() - 1;
        let mut at = spread(hash as usize) & mask;
        loop {
            match &self.slots[at] {
                None => return Err(at),
                Some(atom) if atom.hash_code() == hash && same(atom) => return Ok(atom),
                Some(_) => at = (at + 1) & mask,
            }
        }
    }

    fn find_ascii(&self, text: &str) -> Option<Atom> {
        if self.slots.is_empty() {
            return None;
        }
        let hash = hash_units(text.bytes().map(u32::from));
        self.probe(hash, |atom| atom.view() == StrView::Latin1(text.as_bytes())).ok().cloned().map(Atom)
    }

    fn find(&self, view: StrView<'_>) -> Option<Atom> {
        if self.slots.is_empty() {
            return None;
        }
        self.probe(view.hash_code(), |atom| atom.view() == view).ok().cloned().map(Atom)
    }

    fn intern(&mut self, text: &JsString) -> Atom {
        if (self.len + 1) * 2 > self.slots.len() {
            self.rebuild((self.slots.len() * 2).max(256));
        }
        match self.probe(text.hash_code(), |atom| atom.view() == text.view()) {
            Ok(atom) => Atom(atom.clone()),
            Err(at) => {
                let atom = text.detached();
                atom.mark_atom();
                self.slots[at] = Some(atom.clone());
                self.len += 1;
                Atom(atom)
            }
        }
    }

    fn rebuild(&mut self, capacity: usize) {
        let old = std::mem::replace(&mut self.slots, vec![None; capacity].into()).take();
        for atom in old.into_iter().flatten() {
            // Ya se sabe que son distintos: basta con el primer hueco.
            if let Err(at) = self.probe(atom.hash_code(), |_| false) {
                self.slots[at] = Some(atom);
            }
        }
    }

    /// Quita los átomos que solo conoce la tabla.
    pub(crate) fn sweep(&mut self) {
        let before = self.len;
        for slot in self.slots.iter_mut() {
            slot.take_if(|atom| atom.owners() == 1);
        }
        self.len = self.slots.iter().flatten().count();
        if self.len < before {
            self.rebuild((self.len * 4).next_power_of_two().max(256));
        }
    }
}

/// Los nombres de variables y de funciones que siguen haciendo falta cuando ya no está el árbol. En un programa se repiten mucho, y más si está comprimido.
#[derive(Default)]
pub(crate) struct NameTable(HashSet<Name>);

impl NameTable {
    /// Los más largos no se buscan: se copian y ya está.
    const LONGEST: usize = 64;

    /// El mismo nombre, reservado aquí y no con el árbol.
    pub(crate) fn keep(&mut self, name: &Name) -> Name {
        if name.len() > Self::LONGEST {
            return Name::from(&**name);
        }
        if let Some(known) = self.0.get(name) {
            return known.clone();
        }
        // Un programa que se escribe a sí mismo puede usar nombres nuevos sin parar: antes de crecer se quitan los que sobran.
        if self.0.len() == self.0.capacity() {
            self.sweep();
            self.0.reserve(self.0.len() + 1);
        }
        let kept = Name::from(&**name);
        self.0.insert(kept.clone());
        kept
    }

    /// Quita los que solo conoce la tabla.
    pub(crate) fn sweep(&mut self) {
        self.0.retain(|name| Rc::strong_count(name) > 1);
        self.0.shrink_to(self.0.len() * 2);
    }
}

/// Reparte los bits de un resumen: el sondeo solo mira los de menor peso.
#[inline]
pub(crate) fn spread(hash: usize) -> usize {
    let mixed = (hash as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    (mixed ^ (mixed >> 32)) as usize
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gc::Scope;

    #[test]
    fn los_nombres_se_comparten_y_los_que_sobran_no_se_acumulan() {
        let mut names = NameTable::default();
        let name = Name::from("contador");
        let kept = names.keep(&name);
        assert!(!Rc::ptr_eq(&kept, &name), "sería el del árbol");
        assert!(Rc::ptr_eq(&kept, &names.keep(&Name::from("contador"))));
        for i in 0..100_000 {
            names.keep(&Name::from(format!("nombre{i}")));
        }
        assert!(names.0.capacity() < 1000, "{}", names.0.capacity());
        assert!(Rc::ptr_eq(&kept, &names.keep(&name)), "se ha quitado uno que se usa");
        let long = Name::from("x".repeat(1000));
        assert!(!Rc::ptr_eq(&names.keep(&long), &long) && !names.0.contains(&long));
        drop(kept);
        names.sweep();
        assert!(names.0.is_empty());
    }

    #[test]
    fn solo_la_forma_canonica_es_un_indice() {
        for (text, expected) in [
            ("0", Some(0)),
            ("7", Some(7)),
            ("4294967294", Some(4_294_967_294)),
            ("4294967295", None),
            ("4294967296", None),
            ("01", None),
            ("-1", None),
            ("1.0", None),
            ("", None),
            ("1e3", None),
            ("99999999999", None),
        ] {
            assert_eq!(array_index(JsString::new(text).view()), expected, "{text:?}");
        }
    }

    #[test]
    fn un_atomo_por_texto() {
        let heap = Heap::new();
        let first = heap.key(&JsString::new("clave"));
        assert!(first == heap.key(&JsString::new("clave")));
        assert!(first == heap.key_from_str("clave"));
        assert!(first != heap.key_from_str("Clave"));
        assert!(heap.key_from_str("ñu") == heap.key(&JsString::from_latin1(&[0xf1, 0x75])));
        let keys: Vec<_> = (0..5000).map(|i| heap.key_from_str(&format!("k{i}"))).collect();
        assert!(keys.iter().enumerate().all(|(i, k)| *k == heap.key_from_str(&format!("k{i}"))));
    }

    #[test]
    fn los_atomos_sin_uso_se_quitan() {
        let heap = Heap::new();
        let kept = heap.key_from_str("se queda");
        for i in 0..10_000 {
            heap.key_from_str(&format!("temporal {i}"));
        }
        heap.collect(Scope::All, &|| false);
        assert_eq!(heap.atoms.borrow().len, 1);
        assert!(kept == heap.key_from_str("se queda"));
    }

    #[test]
    fn un_trozo_de_texto_da_la_misma_clave() {
        let heap = Heap::new();
        for text in ["nombre", "€uro", "17", "017", "", "4294967295"] {
            let text = JsString::new(text);
            let first = heap.key_from_view(text.view());
            assert!(first == heap.key(&text) && first == heap.key_from_view(text.view()), "{text}");
        }
        assert!(heap.key_from_view(StrView::Latin1(b"17")) == PropertyKey::Index(17));
        assert!(heap.key_from_view(StrView::Utf16(&[0x61, 0x62])) == heap.key_from_view(StrView::Latin1(b"ab")));
    }
}
