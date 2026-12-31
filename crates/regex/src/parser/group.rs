//! Lo que puede haber detrás de un paréntesis, y los nombres de los grupos.

use super::{GroupName, Level, MAX_GROUPS, Opened, Parse, Parser, Path, is_lead, is_trail, join_surrogates};
use crate::error::Problem;

impl Parser<'_> {
    /// Desde `(` hasta donde empieza lo de dentro.
    pub(super) fn open_group(&mut self) -> Parse<Opened> {
        self.at += 1;
        if !self.eat("?") {
            return self.open_capture(false);
        }
        if self.eat(":") {
            return Ok(Opened::Plain);
        }
        for (start, behind, negated) in
            [("=", false, false), ("!", false, true), ("<=", true, false), ("<!", true, true)]
        {
            if self.eat(start) {
                return Ok(Opened::Look { behind, negated });
            }
        }
        if self.eat("<") {
            // El número se reserva antes de leer el nombre, así que el límite de grupos se comprueba primero.
            return self.open_capture(true);
        }
        match self.current().and_then(char::from_u32) {
            Some('-' | 'i' | 'm' | 's') => self.modifiers().map(|()| Opened::Plain),
            _ => Err(Problem::InvalidGroup),
        }
    }

    fn open_capture(&mut self, has_name: bool) -> Parse<Opened> {
        if self.groups >= MAX_GROUPS {
            return Err(Problem::TooManyCaptures);
        }
        self.groups += 1;
        let number = self.groups;
        let name = if has_name { Some(self.group_name()?) } else { None };
        Ok(Opened::Capture { number, name })
    }

    /// Las marcas de `(?i-m:`, hasta los dos puntos incluidos. Las de detrás del guion se quitan.
    fn modifiers(&mut self) -> Parse<()> {
        let mut seen = Vec::new();
        let mut enable = true;
        while !self.eat(":") {
            let c = self.current().and_then(char::from_u32);
            match c {
                Some('-') if enable => enable = false,
                Some('-') => return Err(Problem::MultipleFlagDashes),
                Some('i' | 'm' | 's') if seen.contains(&c) => return Err(Problem::RepeatedFlag),
                Some('i') => self.modifiers.ignore_case = enable,
                Some('m') => self.modifiers.multiline = enable,
                Some('s') => self.modifiers.dot_all = enable,
                _ => return Err(Problem::InvalidGroup),
            }
            if c != Some('-') {
                seen.push(c);
            }
            self.at += 1;
        }
        if seen.is_empty() { Err(Problem::InvalidFlagGroup) } else { Ok(()) }
    }

    /// Un nombre de grupo y el `>` que lo cierra.
    pub(super) fn group_name(&mut self) -> Parse<String> {
        let mut name = String::new();
        loop {
            // Aquí se leen caracteres enteros aunque el resto del patrón vaya por unidades.
            let mut c = match self.units[self.at..] {
                [] => return Err(Problem::InvalidGroupName),
                [lead, trail, ..] if is_lead(lead) && is_trail(trail) => {
                    self.at += 2;
                    join_surrogates(lead, trail)
                }
                [unit, ..] => {
                    self.at += 1;
                    u32::from(unit)
                }
            };
            if c == u32::from('>') && !name.is_empty() {
                return Ok(name);
            }
            if c == u32::from('\\') {
                if !self.eat("u") {
                    return Err(Problem::InvalidGroupName);
                }
                c = self.unicode_escape(true).ok_or(Problem::InvalidUnicodeEscape)?;
            }
            let c = char::from_u32(c).ok_or(Problem::InvalidGroupName)?;
            let is_valid = match c {
                '$' | '_' => true,
                '\u{200c}' | '\u{200d}' => !name.is_empty(),
                _ if name.is_empty() => faro_unicode::is_id_start(c),
                _ => faro_unicode::is_id_continue(c),
            };
            if !is_valid {
                return Err(Problem::InvalidGroupName);
            }
            name.push(c);
        }
    }

    /// Apunta el nombre de un grupo al cerrarlo. `outside` son los paréntesis que siguen abiertos.
    ///
    /// Un nombre solo se puede repetir en alternativas distintas, donde no pueden participar los dos grupos a la vez.
    pub(super) fn declare(&mut self, name: String, number: u32, outside: &[Level]) -> Parse<()> {
        let is_same =
            |level: &Level| matches!(&level.opened, Opened::Capture { name: Some(other), .. } if *other == name);
        if outside.iter().any(is_same) {
            return Err(Problem::DuplicateGroupName);
        }
        let path: Path = outside.iter().map(|level| (level.id, level.done.len())).collect();
        let is_exclusive = |other: &Path| other.iter().zip(&path).any(|(a, b)| a.0 == b.0 && a.1 != b.1);
        match self.names.iter_mut().find(|n| n.name == name) {
            Some(known) if !known.paths.iter().all(is_exclusive) => return Err(Problem::DuplicateGroupName),
            Some(known) => {
                known.groups.push(number);
                known.paths.push(path);
            }
            None => self.names.push(GroupName { name, groups: vec![number], paths: vec![path] }),
        }
        Ok(())
    }

    pub(super) fn groups_named(&self, name: &str) -> Option<Vec<u32>> {
        self.names.iter().find(|n| n.name == name).map(|n| n.groups.clone())
    }

    /// Cuántos grupos con captura hay en todo el patrón y si alguno tiene nombre, mirando solo los paréntesis.
    pub(super) fn scan_groups(&mut self) -> (u32, bool) {
        if let Some(found) = self.scanned {
            return found;
        }
        let (mut count, mut has_names) = (0, false);
        let mut units = self.units.iter().map(|&u| char::from_u32(u.into()).unwrap_or('\0')).peekable();
        while let Some(c) = units.next() {
            match c {
                '\\' => {
                    units.next();
                }
                '[' => {
                    while let Some(c) = units.next() {
                        match c {
                            '\\' => {
                                units.next();
                            }
                            ']' => break,
                            _ => {}
                        }
                    }
                }
                '(' => {
                    if units.next_if_eq(&'?').is_some() {
                        if units.next_if_eq(&'<').is_none() || matches!(units.peek(), Some('=' | '!')) {
                            continue;
                        }
                        has_names = true;
                    }
                    count += 1;
                }
                _ => {}
            }
        }
        self.scanned = Some((count, has_names));
        (count, has_names)
    }
}
