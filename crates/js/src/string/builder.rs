//! Construcción de cadenas por trozos.

use super::{JsString, StrView, encode_code_point};
use crate::memory::{self, List};
use crate::{Context, JsResult, Value, number};

/// Acumula trozos y produce una [`JsString`]. Empieza con un byte por unidad y pasa a dos si aparece algo que no cabe.
///
/// Al superar [`JsString::MAX_LENGTH`], o la memoria que queda (ver [`Context::set_memory_limit`]), deja de guardar:
/// `x.repeat(1e9)` no llega a pedirla.
///
/// [`Context::set_memory_limit`]: crate::Context::set_memory_limit
///
/// ```
/// use faro_js::StringBuilder;
///
/// let mut b = StringBuilder::new();
/// b.push_str("precio: ");
/// b.push_str("5 €");
/// assert_eq!(b.finish().unwrap(), "precio: 5 €");
/// ```
#[derive(Debug, Default)]
pub struct StringBuilder {
    latin1: List<u8>,
    /// Tiene todo el texto en cuanto deja de caber en `latin1`.
    utf16: Option<List<u16>>,
    overflow: bool,
}

impl StringBuilder {
    /// Vacío.
    pub fn new() -> StringBuilder {
        StringBuilder::default()
    }

    /// Vacío, con sitio para `units` unidades Latin-1.
    pub fn with_capacity(units: usize) -> StringBuilder {
        StringBuilder { latin1: Vec::with_capacity(units.min(1 << 20)).into(), ..StringBuilder::default() }
    }

    /// Unidades guardadas.
    pub fn len(&self) -> usize {
        self.utf16.as_ref().map_or(self.latin1.len(), |units| units.len())
    }

    /// Verdadero si aún no se ha guardado nada.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Hace sitio para `extra` unidades. Falso si no lo hay: entonces, el resultado final será un error.
    #[inline]
    fn room(&mut self, extra: usize) -> bool {
        let spare = match &self.utf16 {
            Some(units) => units.capacity() - units.len(),
            None => self.latin1.capacity() - self.latin1.len(),
        };
        !self.overflow && (extra <= spare || self.grow(extra))
    }

    #[inline(never)]
    fn grow(&mut self, extra: usize) -> bool {
        let len = self.len();
        let width = if self.utf16.is_some() { 2 } else { 1 };
        // Se crece como lo haría la lista por su cuenta, pero sin pasar de lo que puede medir una cadena.
        let wanted = extra.max(len).max(32).min(JsString::MAX_LENGTH - len);
        self.overflow = extra > wanted || !memory::fits(wanted * width);
        if !self.overflow {
            match &mut self.utf16 {
                Some(units) => units.edit(|units| units.reserve_exact(wanted)),
                None => self.latin1.edit(|bytes| bytes.reserve_exact(wanted)),
            }
        }
        !self.overflow
    }

    /// Pasa a dos bytes por unidad. `None` si no hay sitio.
    fn widen(&mut self) -> Option<&mut List<u16>> {
        if self.utf16.is_none() {
            if !memory::fits(self.latin1.capacity() * 2) {
                self.overflow = true;
                return None;
            }
            let mut units = Vec::with_capacity(self.latin1.capacity());
            units.extend(self.latin1.take().into_iter().map(u16::from));
            self.utf16 = Some(units.into());
        }
        self.utf16.as_mut()
    }

    /// Añade una unidad UTF-16.
    #[inline]
    pub fn push_unit(&mut self, unit: u16) {
        if !self.room(1) {
            return;
        }
        match (&mut self.utf16, u8::try_from(unit)) {
            (Some(units), _) => units.push(unit),
            (None, Ok(byte)) => self.latin1.push(byte),
            (None, Err(_)) => {
                if let Some(units) = self.widen() {
                    units.push(unit);
                }
            }
        }
    }

    /// Añade un punto de código, que puede ser un sustituto suelto.
    pub fn push_code_point(&mut self, code: u32) {
        let mut units = [0; 2];
        for &unit in encode_code_point(code, &mut units) {
            self.push_unit(unit);
        }
    }

    /// Añade un carácter ASCII.
    #[inline]
    pub(crate) fn push_byte(&mut self, byte: u8) {
        if self.utf16.is_none() && self.latin1.len() < self.latin1.capacity() && !self.overflow {
            self.latin1.push(byte);
        } else {
            self.push_unit(u16::from(byte));
        }
    }

    /// Añade un entero escrito en decimal.
    pub(crate) fn push_int(&mut self, n: i32) {
        self.push_view(StrView::Latin1(number::write_int(n, &mut Default::default())));
    }

    /// Añade un texto de Rust.
    pub fn push_str(&mut self, text: &str) {
        if text.is_ascii() {
            return self.push_view(StrView::Latin1(text.as_bytes()));
        }
        text.encode_utf16().for_each(|unit| self.push_unit(unit));
    }

    /// Añade una cadena de JavaScript.
    pub fn push_js(&mut self, text: &JsString) {
        self.push_view(text.view());
    }

    /// Añade una vista.
    pub fn push_view(&mut self, view: StrView<'_>) {
        if !self.room(view.len()) {
            return;
        }
        match (view, &mut self.utf16) {
            (StrView::Latin1(bytes), None) => self.latin1.extend_from_slice(bytes),
            (StrView::Latin1(bytes), Some(units)) => units.extend(bytes.iter().map(|&b| u16::from(b))),
            (StrView::Utf16(new), Some(units)) => units.extend_from_slice(new),
            (StrView::Utf16(new), None) if new.iter().all(|&u| u < 256) => {
                self.latin1.extend(new.iter().map(|&u| u as u8));
            }
            (StrView::Utf16(new), None) => {
                if let Some(units) = self.widen() {
                    units.extend_from_slice(new);
                }
            }
        }
    }

    /// Verdadero si ya no ha cabido algo. El resultado será un error: seguir añadiendo es perder el tiempo.
    pub fn is_full(&self) -> bool {
        self.overflow
    }

    /// La cadena, o `None` si se ha pasado de la longitud máxima.
    pub fn finish(self) -> Option<JsString> {
        (!self.overflow).then(|| self.finish_truncated())
    }

    /// La cadena. Si se ha pasado de la longitud máxima, solo la parte que cabía.
    pub(super) fn finish_truncated(self) -> JsString {
        let StringBuilder { mut latin1, utf16, .. } = self;
        match utf16 {
            None => JsString::from_latin1_vec(latin1.take()),
            Some(units) => JsString::from_utf16(&units),
        }
    }
}

impl Context {
    /// La cadena que se ha construido o, si no cabía, el error que da JavaScript.
    ///
    /// ```
    /// use faro_js::{Context, StringBuilder};
    ///
    /// let mut ctx = Context::new();
    /// let mut builder = StringBuilder::new();
    /// while !builder.is_full() {
    ///     builder.push_str(&"x".repeat(1 << 24));
    /// }
    /// let error = ctx.finish_string(builder).unwrap_err();
    /// assert_eq!(ctx.describe(&error), "RangeError: Invalid string length");
    /// ```
    ///
    /// # Errors
    ///
    /// El `RangeError` de las cadenas demasiado largas.
    pub fn finish_string(&mut self, builder: StringBuilder) -> JsResult<JsString> {
        builder.finish().ok_or_else(|| self.string_too_long())
    }

    #[cold]
    pub(crate) fn string_too_long(&mut self) -> Value {
        self.range_error("Invalid string length")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mezcla_de_anchos() {
        let mut b = StringBuilder::new();
        b.push_str("año ");
        b.push_js(&JsString::new("€ y "));
        b.push_unit(0x7a);
        b.push_view(StrView::Latin1(&[0xf1]));
        b.push_code_point(0x1f600);
        assert_eq!(b.len(), 12);
        assert_eq!(b.finish().unwrap(), "año € y zñ😀");
    }

    #[test]
    fn no_pasa_de_la_memoria_que_hay() {
        let mut ctx = Context::new();
        let limit = ctx.memory_used() + (20 << 20);
        ctx.set_memory_limit(limit);
        let big = JsString::from_latin1(&[b'x'; 1 << 20]);
        for wide in [false, true] {
            let mut b = StringBuilder::new();
            b.push_unit(if wide { 0x20ac } else { 0x61 });
            for _ in 0..1000 {
                b.push_js(&big);
                assert!(ctx.memory_used() <= limit);
            }
            assert!(b.is_full() && b.len() > 4 << 20);
            assert!(b.finish().is_none());
        }
    }
}
