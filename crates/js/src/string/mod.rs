//! Cadenas de JavaScript: secuencias inmutables de unidades UTF-16.
//!
//! Lo que JavaScript observa es siempre UTF-16, pero casi todo el texto de la web cabe en Latin-1 y ahí ocupa la mitad.
//! Por eso cada cadena se guarda con uno o dos bytes por unidad, y la diferencia no sale de este módulo: quien lee el
//! contenido recibe una [`StrView`].
//!
//! Concatenar no copia: `a + b` guarda una *cuerda* con las dos mitades, y el texto seguido se construye la primera vez
//! que alguien lo lee. Sin eso, `s += x` en un bucle sería cuadrático. Cortar un trozo largo tampoco copia: la cadena
//! nueva apunta a la original.

mod builder;
mod view;

use std::cell::{Cell, OnceCell, RefCell};
use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::rc::{Rc, Weak};

use crate::memory;

pub use builder::StringBuilder;
pub use view::StrView;
pub(crate) use view::{hash_units, is_whitespace};

/// Unidades que caben sin reservar memoria aparte.
const INLINE: usize = 23;
/// Por debajo de esta longitud, copiar es más barato que crear una cuerda y volver a aplanarla.
const MIN_ROPE: usize = 24;
/// Por debajo de esta longitud, cortar copia: no compensa retener la cadena original.
const MIN_SLICE: usize = 64;
/// Una cuerda más corta se crea sin preguntar si el texto cabrá cuando haya que construirlo.
const MIN_CHECKED: usize = 1 << 16;

/// Cadena de JavaScript. Clonarla solo aumenta un contador.
#[derive(Clone)]
pub struct JsString(Rc<Inner>);

struct Inner {
    len: u32,
    /// Resumen del contenido; 0 si aún no se ha calculado.
    hash: Cell<u32>,
    /// Es la copia única de su contenido en la tabla de átomos: dos átomos son iguales si son el mismo puntero.
    atom: Cell<bool>,
    /// Alguna unidad puede no caber en Latin-1.
    wide: bool,
    /// El texto seguido. Vacío mientras la cadena sea una cuerda sin aplanar.
    flat: OnceCell<Flat>,
    /// Las dos mitades de una cuerda. Se sueltan al aplanar.
    rope: Cell<Option<(JsString, JsString)>>,
}

impl JsString {
    /// Dónde está la longitud dentro de lo que guarda, para el código máquina.
    pub(crate) const LENGTH_AT: usize = std::mem::offset_of!(Inner, len);
}

enum Flat {
    Inline([u8; INLINE]),
    Latin1(Box<[u8]>),
    Utf16(Box<[u16]>),
    /// Trozo de otra cadena, que nunca es a su vez un trozo ni una cuerda, y dónde empieza.
    Slice(JsString, u32),
}

impl Flat {
    /// Memoria que ocupa fuera de la cadena.
    fn weight(&self) -> usize {
        match self {
            Flat::Inline(_) | Flat::Slice(..) => 0,
            Flat::Latin1(bytes) => bytes.len(),
            Flat::Utf16(units) => units.len() * 2,
        }
    }
}

/// Memoria de una cadena, sin contar su texto si está aparte.
const BYTES: usize = size_of::<Inner>() + 2 * size_of::<usize>();

const _: () = assert!(size_of::<Flat>() == 24);

thread_local! {
    /// Las cadenas de una sola unidad Latin-1 y la vacía. `s[i]` y `split("")` las piden sin parar.
    static UNITS: [OnceCell<JsString>; 257] = const { [const { OnceCell::new() }; 257] };
}

impl JsString {
    /// Longitud máxima, la misma que en V8. Lo que la supere es un `RangeError`.
    pub const MAX_LENGTH: usize = (1 << 29) - 24;

    fn from_flat(len: usize, wide: bool, flat: Flat) -> JsString {
        debug_assert!(len <= Self::MAX_LENGTH);
        memory::add(BYTES + flat.weight());
        JsString(Rc::new(Inner {
            len: len as u32,
            hash: Cell::new(0),
            atom: Cell::new(false),
            wide,
            flat: OnceCell::from(flat),
            rope: Cell::new(None),
        }))
    }

    /// Copia un texto de Rust. También existe como `From<&str>`.
    pub fn new(text: &str) -> JsString {
        if text.is_ascii() {
            return JsString::from_latin1(text.as_bytes());
        }
        let mut builder = StringBuilder::with_capacity(text.len());
        builder.push_str(text);
        builder.finish_truncated()
    }

    /// La cadena vacía.
    pub fn empty() -> JsString {
        JsString::cached(256)
    }

    fn cached(index: usize) -> JsString {
        let make = || {
            let mut bytes = [0; INLINE];
            bytes[0] = index as u8;
            JsString::from_flat(usize::from(index < 256), false, Flat::Inline(bytes))
        };
        // Si el hilo se está cerrando la tabla ya no existe, y una cadena suelta vale igual.
        UNITS.try_with(|units| units[index].get_or_init(make).clone()).unwrap_or_else(|_| make())
    }

    /// Cadena de una unidad UTF-16.
    pub fn from_unit(unit: u16) -> JsString {
        if unit < 256 {
            return JsString::cached(usize::from(unit));
        }
        JsString::from_flat(1, true, Flat::Utf16(Box::new([unit])))
    }

    /// Cadena de un punto de código, que puede ser un sustituto suelto. Por encima de `0x10FFFF` da U+FFFD.
    pub fn from_code_point(code: u32) -> JsString {
        let mut units = [0; 2];
        JsString::from_utf16(encode_code_point(code, &mut units))
    }

    /// Copia unidades de Latin-1, una por byte.
    pub fn from_latin1(bytes: &[u8]) -> JsString {
        match bytes {
            [] => JsString::empty(),
            &[one] => JsString::cached(usize::from(one)),
            _ if bytes.len() <= INLINE => {
                let mut inline = [0; INLINE];
                inline[..bytes.len()].copy_from_slice(bytes);
                JsString::from_flat(bytes.len(), false, Flat::Inline(inline))
            }
            _ => JsString::from_flat(bytes.len(), false, Flat::Latin1(bytes.into())),
        }
    }

    /// Igual que [`from_latin1`](JsString::from_latin1), aprovechando la memoria que ya hay.
    fn from_latin1_vec(bytes: Vec<u8>) -> JsString {
        if bytes.len() <= INLINE {
            return JsString::from_latin1(&bytes);
        }
        JsString::from_flat(bytes.len(), false, Flat::Latin1(bytes.into_boxed_slice()))
    }

    /// Copia unidades UTF-16. Se guardan en Latin-1 si todas caben.
    pub fn from_utf16(units: &[u16]) -> JsString {
        if units.iter().all(|&u| u < 256) {
            if units.len() <= INLINE {
                let mut inline = [0; INLINE];
                for (to, &from) in inline.iter_mut().zip(units) {
                    *to = from as u8;
                }
                return JsString::from_latin1(&inline[..units.len()]);
            }
            return JsString::from_latin1_vec(units.iter().map(|&u| u as u8).collect());
        }
        JsString::from_flat(units.len(), true, Flat::Utf16(units.into()))
    }

    /// Copia una vista.
    pub fn from_view(view: StrView<'_>) -> JsString {
        match view {
            StrView::Latin1(bytes) => JsString::from_latin1(bytes),
            StrView::Utf16(units) => JsString::from_utf16(units),
        }
    }

    /// Número de unidades UTF-16.
    #[inline]
    pub fn len(&self) -> usize {
        self.0.len as usize
    }

    /// Verdadero si no tiene ninguna unidad.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.0.len == 0
    }

    /// El contenido. Si la cadena es una cuerda, la aplana.
    #[inline]
    pub fn view(&self) -> StrView<'_> {
        let flat = match self.0.flat.get() {
            Some(flat) => flat,
            None => self.flatten(),
        };
        match flat {
            Flat::Inline(bytes) => StrView::Latin1(&bytes[..self.len()]),
            Flat::Latin1(bytes) => StrView::Latin1(bytes),
            Flat::Utf16(units) => StrView::Utf16(units),
            Flat::Slice(parent, start) => {
                let start = *start as usize;
                parent.view().slice(start, start + self.len())
            }
        }
    }

    /// Construye el texto seguido de una cuerda.
    ///
    /// Se recorre de derecha a izquierda porque `s += x` produce cuerdas que solo crecen hacia la izquierda: así la pila
    /// de pendientes no pasa de dos elementos.
    ///
    /// Las cuerdas no ocupan nada, así que se pueden tener muchas de cientos de megas cada una, y lo que hay que construir al leerlas
    /// podría no caber. Aquí no se puede fallar: se da un texto en blanco de la misma longitud, y el programa se para enseguida.
    #[cold]
    #[inline(never)]
    fn flatten(&self) -> &Flat {
        if !memory::must_fit(self.len() * if self.0.wide { 2 } else { 1 }) {
            return self.0.flat.get_or_init(|| Flat::Slice(JsString::blank(self.len()), 0));
        }
        fn fill<T: Copy + Default>(root: &JsString, write: impl Fn(StrView<'_>, &mut [T])) -> Vec<T> {
            let mut out = vec![T::default(); root.len()];
            let mut end = out.len();
            let mut pending = Vec::new();
            pending.extend(root.0.rope.take().map(|(l, r)| [l, r]).into_iter().flatten());
            while let Some(node) = pending.pop() {
                if node.0.flat.get().is_some() {
                    let start = end - node.len();
                    write(node.view(), &mut out[start..end]);
                    end = start;
                } else if let Some((left, right)) = node.0.rope.take() {
                    if Rc::strong_count(&node.0) > 1 {
                        node.0.rope.set(Some((left.clone(), right.clone())));
                    }
                    pending.push(left);
                    pending.push(right);
                }
            }
            out
        }
        let flat = if self.0.wide {
            Flat::Utf16(
                fill(self, |view, out: &mut [u16]| match view {
                    StrView::Latin1(bytes) => out.iter_mut().zip(bytes).for_each(|(o, &b)| *o = u16::from(b)),
                    StrView::Utf16(units) => out.copy_from_slice(units),
                })
                .into(),
            )
        } else {
            Flat::Latin1(
                fill(self, |view, out: &mut [u8]| {
                    if let StrView::Latin1(bytes) = view {
                        out.copy_from_slice(bytes);
                    }
                })
                .into(),
            )
        };
        memory::add(flat.weight());
        self.0.flat.get_or_init(|| flat)
    }

    /// Un texto de ceros de al menos esa longitud. Siempre el mismo mientras alguien lo use.
    fn blank(len: usize) -> JsString {
        thread_local! {
            static LAST: RefCell<Weak<Inner>> = const { RefCell::new(Weak::new()) };
        }
        let last = LAST.with_borrow(Weak::upgrade).map(JsString).filter(|last| last.len() >= len);
        last.unwrap_or_else(|| {
            let new = JsString::from_latin1_vec(vec![0; len]);
            LAST.set(Rc::downgrade(&new.0));
            new
        })
    }

    /// Una unidad.
    #[inline]
    pub fn unit(&self, index: usize) -> Option<u16> {
        self.view().get(index)
    }

    /// Une dos cadenas sin copiarlas. `None` si el resultado pasaría de [`MAX_LENGTH`](JsString::MAX_LENGTH).
    pub fn concat(&self, other: &JsString) -> Option<JsString> {
        if self.is_empty() {
            return Some(other.clone());
        }
        if other.is_empty() {
            return Some(self.clone());
        }
        let len = self.len() + other.len();
        let wide = self.0.wide || other.0.wide;
        if len < MIN_ROPE {
            if let (StrView::Latin1(a), StrView::Latin1(b)) = (self.view(), other.view()) {
                let mut inline = [0; INLINE];
                inline[..a.len()].copy_from_slice(a);
                inline[a.len()..len].copy_from_slice(b);
                return Some(JsString::from_flat(len, false, Flat::Inline(inline)));
            }
            let units: Vec<u16> = self.view().units().chain(other.view().units()).collect();
            return Some(JsString::from_utf16(&units));
        }
        if len > Self::MAX_LENGTH || (len > MIN_CHECKED && !memory::fits(len * if wide { 2 } else { 1 })) {
            return None;
        }
        memory::add(BYTES);
        Some(JsString(Rc::new(Inner {
            len: len as u32,
            hash: Cell::new(0),
            atom: Cell::new(false),
            wide,
            flat: OnceCell::new(),
            rope: Cell::new(Some((self.clone(), other.clone()))),
        })))
    }

    /// Lo mismo, con unos pocos octetos de Latin-1 que aún no son una cadena.
    pub(crate) fn concat_latin1(&self, other: &[u8]) -> Option<JsString> {
        let len = self.len() + other.len();
        if len < MIN_ROPE
            && let StrView::Latin1(text) = self.view()
        {
            let mut inline = [0; INLINE];
            inline[..text.len()].copy_from_slice(text);
            inline[text.len()..len].copy_from_slice(other);
            return Some(JsString::from_latin1(&inline[..len]));
        }
        self.concat(&JsString::from_latin1(other))
    }

    /// Las unidades `start..end`. Los extremos se recortan a la longitud, y si `start >= end` da la vacía.
    pub fn substring(&self, start: usize, end: usize) -> JsString {
        let end = end.min(self.len());
        if start >= end {
            return JsString::empty();
        }
        let len = end - start;
        if len == self.len() {
            return self.clone();
        }
        let view = self.view().slice(start, end);
        if len < MIN_SLICE {
            return JsString::from_view(view);
        }
        let (parent, start) = match self.0.flat.get() {
            Some(Flat::Slice(parent, base)) => (parent.clone(), *base as usize + start),
            _ => (self.clone(), start),
        };
        // Un trozo pequeño de un texto enorme lo mantendría vivo entero.
        if parent.len() / 16 > len {
            return JsString::from_view(view);
        }
        JsString::from_flat(len, self.0.wide, Flat::Slice(parent, start as u32))
    }

    /// La misma cadena, o una copia si es un trozo de otra: lo que se va a guardar mucho tiempo no debe retenerla.
    pub(crate) fn detached(&self) -> JsString {
        match self.0.flat.get() {
            Some(Flat::Slice(..)) => JsString::from_view(self.view()),
            _ => self.clone(),
        }
    }

    /// Posición de la primera aparición de `needle` a partir de `from`.
    pub fn index_of(&self, needle: &JsString, from: usize) -> Option<usize> {
        self.view().find(needle.view(), from)
    }

    /// Resumen del contenido. No depende de si se guarda con uno o dos bytes por unidad, y nunca es 0.
    pub(crate) fn hash_code(&self) -> u32 {
        match self.0.hash.get() {
            0 => {
                let hash = self.view().hash_code();
                self.0.hash.set(hash);
                hash
            }
            hash => hash,
        }
    }

    pub(crate) fn is_atom(&self) -> bool {
        self.0.atom.get()
    }

    pub(crate) fn mark_atom(&self) {
        self.0.atom.set(true);
    }

    /// Verdadero si las dos son la misma memoria.
    #[inline]
    pub(crate) fn ptr_eq(&self, other: &JsString) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    /// Dirección que identifica a esta copia mientras viva.
    pub(crate) fn address(&self) -> usize {
        Rc::as_ptr(&self.0) as usize
    }

    /// Cuántos dueños tiene.
    pub(crate) fn owners(&self) -> usize {
        Rc::strong_count(&self.0)
    }

    /// Copia a UTF-8. Los sustitutos sueltos, que UTF-8 no puede representar, salen como U+FFFD.
    pub fn to_std_string(&self) -> String {
        self.view().to_std_string()
    }

    /// Las unidades UTF-16.
    pub fn to_vec(&self) -> Vec<u16> {
        self.view().units().collect()
    }
}

/// Escribe un punto de código en UTF-16 y devuelve las unidades usadas.
pub(crate) fn encode_code_point(code: u32, units: &mut [u16; 2]) -> &[u16] {
    match code {
        0..=0xffff => {
            units[0] = code as u16;
            &units[..1]
        }
        0x1_0000..=0x10_ffff => {
            let c = code - 0x1_0000;
            *units = [0xd800 | (c >> 10) as u16, 0xdc00 | (c & 0x3ff) as u16];
            &units[..]
        }
        _ => {
            units[0] = 0xfffd;
            &units[..1]
        }
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        memory::remove(BYTES + self.flat.get().map_or(0, Flat::weight));
        let Some(rope) = self.rope.take() else { return };
        // Una cuerda de un millón de trozos es una lista enlazada: soltarla recursivamente agotaría la pila.
        let mut pending = vec![rope];
        while let Some((left, right)) = pending.pop() {
            for half in [left, right] {
                if let Some(inner) = Rc::into_inner(half.0) {
                    pending.extend(inner.rope.take());
                }
            }
        }
    }
}

impl From<&str> for JsString {
    fn from(text: &str) -> JsString {
        JsString::new(text)
    }
}

impl From<String> for JsString {
    fn from(text: String) -> JsString {
        JsString::new(&text)
    }
}

impl PartialEq for JsString {
    fn eq(&self, other: &JsString) -> bool {
        if self.ptr_eq(other) {
            return true;
        }
        if self.0.len != other.0.len || (self.is_atom() && other.is_atom()) {
            return false;
        }
        let (a, b) = (self.0.hash.get(), other.0.hash.get());
        (a == b || a == 0 || b == 0) && self.view() == other.view()
    }
}

impl Eq for JsString {}

impl PartialEq<str> for JsString {
    fn eq(&self, other: &str) -> bool {
        self.view() == *other
    }
}

impl PartialEq<&str> for JsString {
    fn eq(&self, other: &&str) -> bool {
        self.view() == **other
    }
}

impl PartialOrd for JsString {
    fn partial_cmp(&self, other: &JsString) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for JsString {
    /// Por unidades UTF-16, como `<` en JavaScript. No es el orden de los puntos de código.
    fn cmp(&self, other: &JsString) -> Ordering {
        self.view().cmp(&other.view())
    }
}

impl Hash for JsString {
    fn hash<H: Hasher>(&self, state: &mut H) {
        state.write_u32(self.hash_code());
    }
}

impl fmt::Display for JsString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.view().fmt(f)
    }
}

impl fmt::Debug for JsString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.to_std_string(), f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guarda_en_latin1_lo_que_cabe() {
        for (text, latin1) in [("", true), ("hola", true), ("ñandú", true), ("€", false), ("a😀", false)] {
            let s = JsString::new(text);
            assert_eq!(matches!(s.view(), StrView::Latin1(_)), latin1, "{text:?}");
            assert_eq!(s.to_std_string(), text);
            assert_eq!(s.len(), text.encode_utf16().count());
            assert_eq!(JsString::from_utf16(&s.to_vec()), s);
        }
    }

    #[test]
    fn las_cuerdas_equivalen_a_copiar() {
        let pieces = ["a", "ñ", "", "un trozo bastante más largo que veinticuatro", "😀", "z"];
        let (mut rope, mut plain) = (JsString::empty(), String::new());
        for i in 0..200 {
            let piece = pieces[i * 7 % pieces.len()];
            if i % 3 == 0 {
                rope = JsString::new(piece).concat(&rope).unwrap();
                plain.insert_str(0, piece);
            } else {
                rope = rope.concat(&JsString::new(piece)).unwrap();
                plain.push_str(piece);
            }
            // Leer a veces por el camino mezcla cuerdas aplanadas y sin aplanar.
            if i % 11 == 0 {
                assert_eq!(rope, JsString::new(&plain));
            }
        }
        assert_eq!(rope.to_std_string(), plain);
        assert_eq!(rope.hash_code(), JsString::new(&plain).hash_code());
    }

    #[test]
    fn una_cuerda_larguisima_no_agota_la_pila() {
        const PIECES: usize = 300_000;
        let piece = JsString::new("abcdefghijklmnopqrstuvwxyz");
        let build = || (0..PIECES).fold(JsString::empty(), |s, _| s.concat(&piece).unwrap_or(s));
        drop(build());
        let long = build();
        let copy = long.concat(&piece).unwrap();
        assert_eq!(long.unit(long.len() - 1), Some(u16::from(b'z')));
        assert_eq!(copy.unit(26 * PIECES), Some(u16::from(b'a')));
    }

    #[test]
    fn duplicar_comparte_las_mitades() {
        let mut s = JsString::new("0123456789012345678901234567890123456789");
        for _ in 0..12 {
            s = s.concat(&s).unwrap();
        }
        assert_eq!(s.len(), 40 << 12);
        assert_eq!(s.unit(41), Some(u16::from(b'1')));
    }

    #[test]
    fn limites_de_longitud() {
        let mut s = JsString::from_latin1(&[b'x'; 1 << 10]);
        while let Some(next) = s.concat(&s) {
            s = next;
        }
        assert_eq!(s.len(), 1 << 28);
    }

    #[test]
    fn cortar_comparte_o_copia_con_el_mismo_resultado() {
        let text: String = (0..500).map(|i| char::from(b'a' + (i % 26) as u8)).collect();
        let s = JsString::new(&text);
        for (start, end) in [(0, 500), (0, 499), (3, 300), (10, 20), (400, 900), (20, 10), (500, 501)] {
            let expected = text.get(start..end.min(500)).unwrap_or("");
            let piece = s.substring(start, end);
            assert_eq!(piece, expected, "{start}..{end}");
            assert_eq!(piece.substring(1, 90), JsString::new(expected).substring(1, 90));
        }
    }

    #[test]
    fn compara_por_unidades_y_no_por_puntos_de_codigo() {
        // U+FF61 va antes que U+1F600 como punto de código, pero después de su sustituto alto.
        assert!(JsString::new("\u{ff61}") > JsString::new("😀"));
        assert!(JsString::new("a") < JsString::new("aa"));
        assert!(JsString::new("ÿ") < JsString::new("Ā"));
        assert_eq!(JsString::from_utf16(&[0xd83d]).to_std_string(), "\u{fffd}");
    }
}
