//! Leer las piezas pequeñas de XML.

use super::Outcome;

/// Un punto del texto.
#[derive(Debug, Clone)]
pub(super) struct Cursor<'t> {
    text: &'t str,
    at: usize,
}

impl<'t> Cursor<'t> {
    pub fn new(text: &'t str) -> Cursor<'t> {
        Cursor { text, at: 0 }
    }

    pub fn at(&self) -> usize {
        self.at
    }

    pub fn rest(&self) -> &'t str {
        &self.text[self.at..]
    }

    /// Lee los `n` bytes siguientes.
    pub fn take(&mut self, n: usize) -> &'t str {
        let taken = &self.rest()[..n];
        self.at += n;
        taken
    }

    /// Lee `expected`, si es lo que viene.
    pub fn eat(&mut self, expected: &str) -> bool {
        let found = self.rest().starts_with(expected);
        if found {
            self.at += expected.len();
        }
        found
    }

    /// Lee hasta `end`, que también se lee pero no se devuelve. Si no aparece no lee nada.
    pub fn until(&mut self, end: &str) -> Option<&'t str> {
        let found = self.rest().find(end)?;
        let taken = self.take(found);
        self.at += end.len();
        Some(taken)
    }

    /// Dice si había alguno.
    pub fn skip_spaces(&mut self) -> bool {
        let start = self.at;
        self.at = self.text.len() - self.rest().trim_start_matches([' ', '\t', '\n', '\r']).len();
        self.at > start
    }

    pub fn need_spaces(&mut self) -> Outcome<()> {
        if self.skip_spaces() { Ok(()) } else { Err("falta un espacio".into()) }
    }

    pub fn name(&mut self) -> Option<&'t str> {
        let rest = self.rest();
        let end = rest.find(|c| !is_name_char(c)).unwrap_or(rest.len());
        rest.starts_with(is_name_start).then(|| self.take(end))
    }

    /// Un texto entre comillas de cualquiera de las dos clases.
    pub fn quoted(&mut self) -> Option<&'t str> {
        let quote = if self.rest().starts_with('"') { "\"" } else { "'" };
        if self.eat(quote) { self.until(quote) } else { None }
    }

    /// `PUBLIC "…" "…"` o `SYSTEM "…"`: los dos identificadores.
    pub fn external_id(&mut self) -> Outcome<Option<(String, String)>> {
        let is_public = self.eat("PUBLIC");
        if !is_public && !self.eat("SYSTEM") {
            return Ok(None);
        }
        let mut next = || {
            self.need_spaces()?;
            self.quoted().map(str::to_owned).ok_or_else(|| "falta un identificador entre comillas".to_owned())
        };
        let public_id = if is_public { next()? } else { String::new() };
        Ok(Some((public_id, next()?)))
    }

    /// `#65;` o `#x41;`, sin el `&`. Nada si no empieza por `#`.
    pub fn character_reference(&mut self) -> Outcome<Option<char>> {
        if !self.eat("#") {
            return Ok(None);
        }
        let radix = if self.eat("x") { 16 } else { 10 };
        let digits = self.until(";").filter(|digits| digits.bytes().all(|b| b.is_ascii_alphanumeric()));
        let c = digits.and_then(|digits| u32::from_str_radix(digits, radix).ok()).and_then(char::from_u32);
        match c.filter(|&c| is_xml_char(c)) {
            Some(c) => Ok(Some(c)),
            None => Err("la referencia numérica no vale".into()),
        }
    }

    /// `nombre;`, sin el `&`.
    pub fn entity_name(&mut self) -> Outcome<&'t str> {
        self.name()
            .filter(|_| self.eat(";"))
            .ok_or_else(|| "& sin una referencia detrás: hay que escribir &amp;".into())
    }
}

/// Los caracteres que pueden aparecer en un documento.
pub(super) fn is_xml_char(c: char) -> bool {
    !matches!(c, '\0'..='\x08' | '\x0b' | '\x0c' | '\x0e'..='\x1f' | '\u{fffe}' | '\u{ffff}')
}

fn is_name_start(c: char) -> bool {
    c.is_ascii_alphabetic()
        || matches!(c, ':' | '_'
            | '\u{c0}'..='\u{d6}'
            | '\u{d8}'..='\u{f6}'
            | '\u{f8}'..='\u{2ff}'
            | '\u{370}'..='\u{37d}'
            | '\u{37f}'..='\u{1fff}'
            | '\u{200c}'..='\u{200d}'
            | '\u{2070}'..='\u{218f}'
            | '\u{2c00}'..='\u{2fef}'
            | '\u{3001}'..='\u{d7ff}'
            | '\u{f900}'..='\u{fdcf}'
            | '\u{fdf0}'..='\u{fffd}'
            | '\u{10000}'..='\u{effff}')
}

fn is_name_char(c: char) -> bool {
    is_name_start(c)
        || c.is_ascii_digit()
        || matches!(c, '-' | '.' | '\u{b7}' | '\u{300}'..='\u{36f}' | '\u{203f}'..='\u{2040}')
}
