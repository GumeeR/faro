//! Cabeceras: una lista con orden en la que los nombres no distinguen mayúsculas y se pueden repetir.

use crate::syntax;

/// Cabeceras de una petición o de una respuesta.
///
/// Los valores son bytes, pero se guardan en un `String` con un carácter por byte (`U+0000` a `U+00FF`), que es como los ve JavaScript.
/// [`get_utf8`](Self::get_utf8) los lee como UTF-8 para las pocas cabeceras en las que los navegadores lo hacen.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Headers(Vec<(String, String)>);

impl Headers {
    /// Ninguna.
    pub fn new() -> Headers {
        Headers::default()
    }

    /// Si un nombre sirve para una cabecera.
    pub fn is_valid_name(name: &str) -> bool {
        syntax::is_token(name)
    }

    /// Si un valor se puede mandar: un carácter por byte, sin saltos de línea que colarían otra cabecera y sin espacios en los extremos.
    pub fn is_valid_value(value: &str) -> bool {
        value.chars().all(|c| c <= '\u{ff}' && !matches!(c, '\0' | '\r' | '\n')) && syntax::trim(value) == value
    }

    /// Añade una, aunque ya haya otra con ese nombre. No comprueba nada: las peticiones se validan enteras antes de salir.
    pub fn append(&mut self, name: &str, value: &str) {
        self.0.push((name.to_owned(), value.to_owned()));
    }

    /// Deja solo este valor para el nombre.
    pub fn set(&mut self, name: &str, value: &str) {
        match self.0.iter().position(|(n, _)| n.eq_ignore_ascii_case(name)) {
            Some(first) => {
                self.0[first].1 = value.to_owned();
                let mut index = 0;
                self.0.retain(|(n, _)| {
                    index += 1;
                    index <= first + 1 || !n.eq_ignore_ascii_case(name)
                });
            }
            None => self.append(name, value),
        }
    }

    /// Pone el valor solo si no había ninguno.
    pub(crate) fn set_default(&mut self, name: &str, value: &str) {
        if !self.contains(name) {
            self.append(name, value);
        }
    }

    /// Quita todas las de ese nombre.
    pub fn remove(&mut self, name: &str) {
        self.0.retain(|(n, _)| !n.eq_ignore_ascii_case(name));
    }

    /// Se queda con las que cumplen una condición.
    pub fn retain(&mut self, mut keep: impl FnMut(&str, &str) -> bool) {
        self.0.retain(|(name, value)| keep(name, value));
    }

    /// Si hay alguna con ese nombre.
    pub fn contains(&self, name: &str) -> bool {
        self.get(name).is_some()
    }

    /// El primer valor.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.get_all(name).next()
    }

    /// Todos los valores, cada uno como llegó.
    pub fn get_all(&self, name: &str) -> impl Iterator<Item = &str> {
        self.0.iter().filter(move |(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, value)| value.as_str())
    }

    /// Todos los valores unidos por comas, que es lo que significa repetir una cabecera (y lo que devuelve `Headers.get` en JavaScript).
    pub fn get_joined(&self, name: &str) -> Option<String> {
        let mut values = self.get_all(name);
        let mut joined = values.next()?.to_owned();
        for value in values {
            joined.push_str(", ");
            joined.push_str(value);
        }
        Some(joined)
    }

    /// El primer valor leído como UTF-8, si lo es; si no, como está. Muchos servidores mandan así `Location`.
    pub fn get_utf8(&self, name: &str) -> Option<String> {
        let value = self.get(name)?;
        let bytes: Option<Vec<u8>> = value.chars().map(|c| u8::try_from(c).ok()).collect();
        Some(bytes.and_then(|b| String::from_utf8(b).ok()).unwrap_or_else(|| value.to_owned()))
    }

    /// Los elementos de una cabecera que es una lista, sin distinguir si vienen en una línea o en varias.
    pub(crate) fn list(&self, name: &str) -> impl Iterator<Item = &str> {
        self.get_all(name).flat_map(syntax::list)
    }

    /// Si una lista contiene un símbolo, sin distinguir mayúsculas.
    pub(crate) fn has_token(&self, name: &str, token: &str) -> bool {
        self.list(name).any(|item| item.eq_ignore_ascii_case(token))
    }

    /// Nombre y valor de cada una, en orden.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0.iter().map(|(name, value)| (name.as_str(), value.as_str()))
    }

    /// Cuántas hay.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Si no hay ninguna.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// El último valor, para añadirle lo que venga en una línea de continuación.
    pub(crate) fn last_value_mut(&mut self) -> Option<&mut String> {
        self.0.last_mut().map(|(_, value)| value)
    }
}

impl<N: AsRef<str>, V: AsRef<str>> FromIterator<(N, V)> for Headers {
    fn from_iter<I: IntoIterator<Item = (N, V)>>(pairs: I) -> Headers {
        Headers(pairs.into_iter().map(|(n, v)| (n.as_ref().to_owned(), v.as_ref().to_owned())).collect())
    }
}

impl<N: AsRef<str>, V: AsRef<str>, const LEN: usize> From<[(N, V); LEN]> for Headers {
    fn from(pairs: [(N, V); LEN]) -> Headers {
        pairs.into_iter().collect()
    }
}

/// Un carácter por byte.
pub(crate) fn from_bytes(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| char::from(b)).collect()
}

/// Lo contrario de [`from_bytes`]. Lo que no cabe en un byte no puede llegar aquí: la petición no habría pasado la validación.
pub(crate) fn push_bytes(out: &mut Vec<u8>, text: &str) {
    out.extend(text.chars().map(|c| u8::try_from(c).unwrap_or(b'?')));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn se_repiten_y_no_distinguen_mayusculas() {
        let mut h = Headers::from([("Vary", "a, b"), ("ETag", "1"), ("vary", "c")]);
        assert_eq!(h.get_joined("VARY").as_deref(), Some("a, b, c"));
        assert_eq!(h.list("vary").collect::<Vec<_>>(), ["a", "b", "c"]);
        h.set("VARY", "z");
        assert_eq!(h.iter().collect::<Vec<_>>(), [("Vary", "z"), ("ETag", "1")]);
        h.remove("etag");
        assert_eq!(h.len(), 1);
    }

    #[test]
    fn un_valor_no_puede_colar_otra_cabecera() {
        for bad in ["a\r\nb: c", "a\nb", "\0", "ñandú 水", " a", "a\t"] {
            assert!(!Headers::is_valid_value(bad), "{bad:?}");
        }
        assert!(Headers::is_valid_value("ñ, \t\u{1}"));
        assert!(!Headers::is_valid_name("a b") && !Headers::is_valid_name("") && Headers::is_valid_name("X-1"));
    }

    #[test]
    fn location_en_utf8() {
        let h = Headers::from([("location", from_bytes("/ñ".as_bytes())), ("x", from_bytes(b"/\xf1"))]);
        assert_eq!(h.get_utf8("location").as_deref(), Some("/ñ"));
        assert_eq!(h.get_utf8("x").as_deref(), Some("/ñ"));
    }
}
