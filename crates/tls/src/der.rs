//! Lector de DER, la codificación de los certificados (X.690).
//!
//! DER es BER con una sola forma válida para cada valor. Aquí se exige esa forma: longitudes mínimas, enteros sin ceros de sobra, booleanos
//! `00` o `FF`. Los analizadores permisivos son peligrosos porque dos programas pueden leer cosas distintas en los mismos bytes firmados.

/// Los bytes no son DER o no tienen la estructura que se espera.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct BadDer;

type Result<T> = std::result::Result<T, BadDer>;

pub(crate) mod tag {
    pub(crate) const BOOLEAN: u8 = 0x01;
    pub(crate) const INTEGER: u8 = 0x02;
    pub(crate) const BIT_STRING: u8 = 0x03;
    pub(crate) const OCTET_STRING: u8 = 0x04;
    pub(crate) const NULL: u8 = 0x05;
    pub(crate) const OID: u8 = 0x06;
    pub(crate) const UTC_TIME: u8 = 0x17;
    pub(crate) const GENERALIZED_TIME: u8 = 0x18;
    pub(crate) const SEQUENCE: u8 = 0x30;
    pub(crate) const SET: u8 = 0x31;

    /// Etiqueta de contexto `[n]` con un valor simple.
    pub(crate) const fn context(n: u8) -> u8 {
        0x80 | n
    }

    /// Etiqueta de contexto `[n]` con otros elementos dentro.
    pub(crate) const fn constructed(n: u8) -> u8 {
        0xa0 | n
    }
}

/// Un elemento: su etiqueta, su contenido y todos sus bytes.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Element<'a> {
    pub(crate) tag: u8,
    pub(crate) content: &'a [u8],
    pub(crate) raw: &'a [u8],
}

/// Recorre los elementos que hay en unos bytes.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    pub(crate) fn new(bytes: &'a [u8]) -> Reader<'a> {
        Reader(bytes)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Comprueba que no sobra nada: los bytes de más son un sitio donde esconder cosas.
    pub(crate) fn finish(self) -> Result<()> {
        if self.is_empty() { Ok(()) } else { Err(BadDer) }
    }

    /// El siguiente elemento, sea lo que sea.
    pub(crate) fn element(&mut self) -> Result<Element<'a>> {
        let [tag, first, after @ ..] = self.0 else { return Err(BadDer) };
        // Las etiquetas de más de un byte no aparecen en X.509.
        if tag & 0x1f == 0x1f {
            return Err(BadDer);
        }
        let (len, after) = match first {
            0..=0x7f => (usize::from(*first), after),
            // 0x80 es la longitud indefinida, que DER prohíbe; más de 4 bytes no cabe en ningún certificado.
            0x81..=0x84 => {
                let (bytes, after) = after.split_at_checked(usize::from(first & 0x7f)).ok_or(BadDer)?;
                let len = bytes.iter().fold(0_u64, |acc, b| acc << 8 | u64::from(*b));
                if bytes[0] == 0 || len < 0x80 {
                    return Err(BadDer);
                }
                (usize::try_from(len).map_err(|_| BadDer)?, after)
            }
            _ => return Err(BadDer),
        };
        let (content, rest) = after.split_at_checked(len).ok_or(BadDer)?;
        let raw = &self.0[..self.0.len() - rest.len()];
        self.0 = rest;
        Ok(Element { tag: *tag, content, raw })
    }

    /// El siguiente elemento, que tiene que llevar esta etiqueta. Devuelve su contenido.
    pub(crate) fn expect(&mut self, tag: u8) -> Result<&'a [u8]> {
        self.optional(tag)?.ok_or(BadDer)
    }

    /// Como [`Reader::expect`], pero si el siguiente es otro o no hay más, no avanza.
    pub(crate) fn optional(&mut self, tag: u8) -> Result<Option<&'a [u8]>> {
        if self.0.first() != Some(&tag) {
            return Ok(None);
        }
        self.element().map(|e| Some(e.content))
    }

    /// Un elemento con otros dentro.
    pub(crate) fn nested(&mut self, tag: u8) -> Result<Reader<'a>> {
        self.expect(tag).map(Reader)
    }

    pub(crate) fn sequence(&mut self) -> Result<Reader<'a>> {
        self.nested(tag::SEQUENCE)
    }

    /// `true` solo si está y vale cierto. Un `FALSE` escrito se admite: sobra, pero hay certificados que lo ponen.
    pub(crate) fn optional_boolean(&mut self) -> Result<bool> {
        match self.optional(tag::BOOLEAN)? {
            None | Some([0]) => Ok(false),
            Some([0xff]) => Ok(true),
            Some(_) => Err(BadDer),
        }
    }

    /// Un entero no negativo, sin el cero que DER pone delante para que no parezca negativo.
    pub(crate) fn unsigned(&mut self) -> Result<&'a [u8]> {
        match self.expect(tag::INTEGER)? {
            [] => Err(BadDer),
            [0, rest @ ..] if rest.first().is_some_and(|b| *b < 0x80) => Err(BadDer),
            [0, rest @ ..] => Ok(rest),
            [first, ..] if *first >= 0x80 => Err(BadDer),
            bytes => Ok(bytes),
        }
    }

    /// Un entero no negativo pequeño.
    pub(crate) fn small_unsigned(&mut self) -> Result<u32> {
        let bytes = self.unsigned()?;
        if bytes.len() > 4 {
            return Err(BadDer);
        }
        Ok(bytes.iter().fold(0, |acc, b| acc << 8 | u32::from(*b)))
    }

    /// Una cadena de bits con un número entero de bytes, como las claves y las firmas.
    pub(crate) fn bit_string_bytes(&mut self) -> Result<&'a [u8]> {
        match self.expect(tag::BIT_STRING)? {
            [0, bytes @ ..] => Ok(bytes),
            _ => Err(BadDer),
        }
    }

    /// Una cadena de bits con nombre: el bit `n` de la norma queda en el bit `n` del resultado. Los que pasan de 16 se ignoran.
    pub(crate) fn named_bits(&mut self) -> Result<u16> {
        let [unused, bytes @ ..] = self.expect(tag::BIT_STRING)? else { return Err(BadDer) };
        let last = bytes.last().copied().unwrap_or(0);
        // Los bits sobrantes tienen que ser cero, y no puede haberlos si no hay bytes.
        if *unused > 7 || (bytes.is_empty() && *unused != 0) || last & ((1_u8 << unused) - 1) != 0 {
            return Err(BadDer);
        }
        let high = bytes.first().copied().unwrap_or(0).reverse_bits();
        let low = bytes.get(1).copied().unwrap_or(0).reverse_bits();
        Ok(u16::from(high) | u16::from(low) << 8)
    }
}

/// Un identificador de objeto como texto, «1.2.840.113549», para los mensajes de error.
pub(crate) fn oid_to_string(oid: &[u8]) -> String {
    let mut arcs: Vec<u64> = Vec::new();
    let mut value = 0_u64;
    for byte in oid {
        value = value.saturating_mul(128).saturating_add(u64::from(byte & 0x7f));
        if byte & 0x80 == 0 {
            if arcs.is_empty() {
                // El primer valor junta los dos primeros números.
                let first = (value / 40).min(2);
                arcs.push(first);
                value -= first * 40;
            }
            arcs.push(value);
            value = 0;
        }
    }
    arcs.iter().map(u64::to_string).collect::<Vec<_>>().join(".")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(bytes: &[u8]) -> Result<&[u8]> {
        let mut reader = Reader::new(bytes);
        let content = reader.element()?.content;
        reader.finish().map(|()| content)
    }

    #[test]
    fn longitudes() {
        assert_eq!(read(&[4, 0]), Ok(&[][..]));
        assert_eq!(read(&[4, 2, 7, 8]), Ok(&[7, 8][..]));
        let long = [&[4, 0x81, 0x80][..], &[1; 128]].concat();
        assert_eq!(read(&long), Ok(&[1; 128][..]));
        for bad in [
            &[][..],
            &[4],
            &[4, 1],
            &[4, 0, 0],
            &[4, 0x80, 0, 0],                      // indefinida
            &[4, 0x81, 5, 1, 1, 1, 1, 1],          // no mínima
            &[4, 0x82, 0, 0x80, 0],                // con un cero delante
            &[4, 0x84, 0xff, 0xff, 0xff, 0xff, 1], // mayor que los datos
            &[4, 0x85, 1, 0, 0, 0, 0],             // demasiado larga
            &[0x1f, 1, 0],                         // etiqueta de varios bytes
        ] {
            assert_eq!(read(bad), Err(BadDer), "{bad:?}");
        }
    }

    #[test]
    fn enteros() {
        let read = |bytes: &'static [u8]| Reader::new(bytes).unsigned();
        assert_eq!(read(&[2, 1, 0]), Ok(&[][..]));
        assert_eq!(read(&[2, 1, 5]), Ok(&[5][..]));
        assert_eq!(read(&[2, 2, 0, 0x80]), Ok(&[0x80][..]));
        for bad in [&[2, 0][..], &[2, 1, 0x80], &[2, 2, 0, 5], &[4, 1, 5]] {
            assert_eq!(read(bad), Err(BadDer), "{bad:?}");
        }
    }

    #[test]
    fn booleanos_y_bits() {
        let boolean = |bytes: &'static [u8]| Reader::new(bytes).optional_boolean();
        assert_eq!(boolean(&[1, 1, 0xff]), Ok(true));
        assert_eq!(boolean(&[]), Ok(false));
        assert_eq!(boolean(&[1, 1, 1]), Err(BadDer));
        let bits = |bytes: &'static [u8]| Reader::new(bytes).named_bits();
        assert_eq!(bits(&[3, 2, 7, 0x80]), Ok(1));
        assert_eq!(bits(&[3, 2, 1, 0x06]), Ok(0b110_0000));
        assert_eq!(bits(&[3, 3, 7, 0, 0x80]), Ok(1 << 8));
        assert_eq!(bits(&[3, 1, 0]), Ok(0));
        for bad in [&[3, 0][..], &[3, 1, 1], &[3, 2, 8, 0], &[3, 2, 1, 1]] {
            assert_eq!(bits(bad), Err(BadDer), "{bad:?}");
        }
    }

    #[test]
    fn identificadores_como_texto() {
        assert_eq!(oid_to_string(&[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 1, 11]), "1.2.840.113549.1.1.11");
        assert_eq!(oid_to_string(&[0x55, 0x1d, 0x11]), "2.5.29.17");
        assert_eq!(oid_to_string(&[]), "");
        oid_to_string(&[0xff; 40]);
    }
}
