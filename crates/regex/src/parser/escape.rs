//! Lo que puede haber detrás de una barra invertida.

use faro_unicode::{CodePointSet, property_set, string_property};

use super::{PENDING, Parse, Parser, join_surrogates, line_terminators};
use crate::ast::Node;
use crate::error::Problem;
use crate::fold;

/// Lo que abarca un escape de clase como `\d` o `\p{…}`.
#[derive(Clone, Default)]
pub(super) struct ClassContents {
    pub singles: CodePointSet,
    /// De dos caracteres o más, y quizá la vacía. Solo con la marca `v`.
    pub strings: Vec<Vec<u32>>,
    /// Si por cómo está escrito podría tener cadenas, aunque luego no quede ninguna. Es lo que decide si se puede negar.
    pub may_have_strings: bool,
}

impl ClassContents {
    pub(super) fn only(singles: CodePointSet) -> ClassContents {
        ClassContents { singles, ..ClassContents::default() }
    }
}

/// Dónde está el escape: el anexo B admite cosas distintas dentro y fuera de los corchetes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Place {
    Term,
    Class,
}

impl Parser<'_> {
    /// Un escape fuera de los corchetes. No es ni `\b` ni `\B`.
    pub(super) fn atom_escape(&mut self) -> Parse<Node> {
        let Some(next) = self.peek(1) else { return Err(Problem::EscapeAtEnd) };
        let next = char::from_u32(next).unwrap_or('\0');
        match next {
            '1'..='9' => {
                if let Some(group) = self.numeric_reference() {
                    return Ok(Node::BackReference { groups: vec![group], ignore_case: self.modifiers.ignore_case });
                }
                if self.unicode {
                    return Err(Problem::InvalidEscape);
                }
                self.at += 1;
                if next >= '8' {
                    self.at += 1;
                    return Ok(self.character(next.into()));
                }
                let c = self.octal();
                Ok(self.character(c))
            }
            '0' => {
                self.at += 1;
                if self.unicode && self.peek(1).and_then(char::from_u32).is_some_and(|c| c.is_ascii_digit()) {
                    return Err(Problem::InvalidDecimalEscape);
                }
                let c = self.octal();
                Ok(self.character(c))
            }
            'k' if self.unicode || self.scan_groups().1 => {
                self.at += 2;
                if !self.eat("<") {
                    return Err(Problem::InvalidNamedReference);
                }
                let name = self.group_name()?;
                self.references.push(name);
                let groups = vec![PENDING + self.references.len() as u32 - 1];
                Ok(Node::BackReference { groups, ignore_case: self.modifiers.ignore_case })
            }
            _ => {
                if let Some(contents) = self.class_escape(Place::Term)? {
                    return Ok(self.strings(contents.singles, contents.strings));
                }
                let c = self.character_escape(Place::Term)?;
                Ok(self.character(c))
            }
        }
    }

    /// `\12` es una referencia si hay al menos doce grupos en el patrón. Si no lo es, no se mueve.
    fn numeric_reference(&mut self) -> Option<u32> {
        let start = self.at;
        self.at += 1;
        let group = self.digits()?;
        if group > self.groups && group > self.scan_groups().0 {
            self.at = start;
            return None;
        }
        Some(group)
    }

    /// Hasta tres cifras octales que no pasen de `\377`.
    fn octal(&mut self) -> u32 {
        let mut value = 0;
        for _ in 0..3 {
            let Some(digit) = self.current().and_then(char::from_u32).and_then(|c| c.to_digit(8)) else { break };
            if value * 8 + digit > 0o377 {
                break;
            }
            value = value * 8 + digit;
            self.at += 1;
        }
        value
    }

    /// `\d`, `\s`, `\w`, `\p{…}` y sus contrarios. `None`, sin moverse, si el escape es de otra clase.
    pub(super) fn class_escape(&mut self, place: Place) -> Parse<Option<ClassContents>> {
        let kind = self.peek(1).and_then(char::from_u32).unwrap_or('\0');
        let set = match kind.to_ascii_lowercase() {
            'd' => CodePointSet::from_ranges([('0'.into(), '9'.into())]),
            's' => white_space(),
            'w' => self.word_characters(),
            'p' if self.unicode => {
                self.at += 2;
                let problem = if place == Place::Class {
                    Problem::InvalidClassPropertyName
                } else {
                    Problem::InvalidPropertyName
                };
                return self.property(kind == 'P').ok_or(problem).map(Some);
            }
            _ => return Ok(None),
        };
        self.at += 2;
        let singles = if kind.is_ascii_uppercase() { self.complement(&self.folded(set)) } else { self.folded(set) };
        Ok(Some(ClassContents::only(singles)))
    }

    /// Los que cuentan como letra de palabra.
    fn word_characters(&self) -> CodePointSet {
        let words = CodePointSet::from_ranges(
            [('0', '9'), ('A', 'Z'), ('_', '_'), ('a', 'z')].map(|(a, b)| (a.into(), b.into())),
        );
        if self.unicode && self.modifiers.ignore_case { fold::close(&words, true) } else { words }
    }

    /// Con las marcas `v` e `i`, los conjuntos se operan ya plegados, y al final se les añaden las mayúsculas.
    pub(super) fn folded(&self, set: CodePointSet) -> CodePointSet {
        if self.sets && self.modifiers.ignore_case { fold::fold_set(&set) } else { set }
    }

    pub(super) fn complement(&self, set: &CodePointSet) -> CodePointSet {
        if self.sets && self.modifiers.ignore_case { fold::folded_universe().difference(set) } else { set.complement() }
    }

    /// `{nombre}` o `{nombre=valor}`, y el conjunto que le corresponde. `None` si algo está mal.
    fn property(&mut self, negated: bool) -> Option<ClassContents> {
        if !self.eat("{") {
            return None;
        }
        let length = self.units[self.at..].iter().position(|&u| u == u16::from(b'}'))?;
        let text = String::from_utf16(&self.units[self.at..self.at + length]).ok()?;
        self.at += length + 1;
        let (name, value) = match text.split_once('=') {
            Some((name, value)) => (name, Some(value)),
            None => (text.as_str(), None),
        };
        if let Some(set) = property_set(name, value) {
            let set = self.folded(set);
            return Some(ClassContents::only(if negated { self.complement(&set) } else { set }));
        }
        if !self.sets || negated || value.is_some() {
            return None;
        }
        let set = string_property(name)?;
        let strings =
            set.strings.iter().flat_map(|list| list.iter()).map(|s| self.fold_string(s.chars().map(u32::from)));
        Some(ClassContents { strings: strings.collect(), singles: self.folded(set.singles), may_have_strings: true })
    }

    /// Una cadena de una clase, plegada si no se distinguen las mayúsculas.
    pub(super) fn fold_string(&self, text: impl Iterator<Item = u32>) -> Vec<u32> {
        text.map(|c| if self.modifiers.ignore_case { fold::canonicalize(c, true) } else { c }).collect()
    }

    /// El carácter que representa un escape.
    pub(super) fn character_escape(&mut self, place: Place) -> Parse<u32> {
        self.at += 1;
        let Some(c) = self.current() else { return Err(Problem::EscapeAtEnd) };
        self.advance();
        Ok(match char::from_u32(c).unwrap_or('\0') {
            'f' => 0xc,
            'n' => 0xa,
            'r' => 0xd,
            't' => 0x9,
            'v' => 0xb,
            'c' => {
                let letter = self.current().and_then(char::from_u32).unwrap_or('\0');
                // Dentro de una clase, el anexo B admite también cifras y el guion bajo.
                let is_control = letter.is_ascii_alphabetic()
                    || place == Place::Class && !self.unicode && (letter.is_ascii_digit() || letter == '_');
                if is_control {
                    self.at += 1;
                    return Ok(u32::from(letter) & 0x1f);
                }
                if self.unicode {
                    return Err(Problem::InvalidUnicodeEscape);
                }
                // La barra se queda en nada más que una barra, y la `c` se lee después.
                self.at -= 1;
                '\\'.into()
            }
            '0' if !self.current().and_then(char::from_u32).is_some_and(|c| c.is_ascii_digit()) => 0,
            '0'..='7' => {
                if self.unicode {
                    return Err(Problem::InvalidDecimalEscape);
                }
                self.at -= 1;
                self.octal()
            }
            'x' => match self.hexadecimal(2) {
                Some(value) => value,
                None if self.unicode => return Err(Problem::InvalidEscape),
                None => c,
            },
            'u' => match self.unicode_escape(self.unicode) {
                Some(value) => value,
                None if self.unicode => return Err(Problem::InvalidUnicodeEscape),
                None => c,
            },
            escaped => {
                let is_syntax = "^$\\.*+?()[]{}|/".contains(escaped) && escaped != '\0';
                let is_named = escaped == 'k' && self.scan_groups().1;
                if self.unicode && !is_syntax || is_named {
                    return Err(Problem::InvalidEscape);
                }
                c
            }
        })
    }

    /// Exactamente `length` cifras hexadecimales. Si no las hay, no se mueve.
    fn hexadecimal(&mut self, length: usize) -> Option<u32> {
        let digits = self.units.get(self.at..self.at + length)?;
        let value =
            digits.iter().try_fold(0, |value, &unit| Some(value * 16 + char::from_u32(unit.into())?.to_digit(16)?))?;
        self.at += length;
        Some(value)
    }

    /// Lo que sigue a `\u`. Con `braces` valen también `\u{1F600}` y las dos mitades de un carácter, cada una con su `\u`.
    pub(super) fn unicode_escape(&mut self, braces: bool) -> Option<u32> {
        let start = self.at;
        if braces && self.eat("{") {
            let mut value = 0u32;
            let mut length = 0;
            while let Some(digit) = self.current().and_then(char::from_u32).and_then(|c| c.to_digit(16)) {
                value = value * 16 + digit;
                length += 1;
                self.at += 1;
                if value > 0x10_ffff {
                    break;
                }
            }
            if value <= 0x10_ffff && length > 0 && self.eat("}") {
                return Some(value);
            }
            self.at = start;
            return None;
        }
        let lead = self.hexadecimal(4)?;
        let after_lead = self.at;
        if braces && (0xd800..0xdc00).contains(&lead) && self.eat("\\u") {
            if let Some(trail @ 0xdc00..0xe000) = self.hexadecimal(4) {
                return Some(join_surrogates(lead as u16, trail as u16));
            }
            self.at = after_lead;
        }
        Some(lead)
    }
}

/// Los espacios de JavaScript: los de Unicode, los saltos de línea y U+FEFF.
fn white_space() -> CodePointSet {
    let spaces = property_set("Zs", None).expect("es una categoría");
    spaces.union(&line_terminators()).union(&CodePointSet::from_ranges([(0x9, 0x9), (0xb, 0xc), (0xfeff, 0xfeff)]))
}
