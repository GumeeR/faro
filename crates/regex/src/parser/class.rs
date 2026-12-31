//! Clases de caracteres: `[a-z]`, y los conjuntos de la marca `v`, como `[\p{L}--[a-z]]`.

use std::collections::HashSet;

use faro_unicode::CodePointSet;

use super::escape::{ClassContents, Place};
use super::{MAX_DEPTH, Parse, Parser};
use crate::ast::Node;
use crate::error::Problem;

/// Una pieza de una clase: un carácter, que puede ser extremo de un tramo, o algo que ya es un conjunto.
enum Atom {
    Single(u32),
    Contents(ClassContents),
}

impl Parser<'_> {
    /// Desde `[` hasta `]`.
    pub(super) fn class(&mut self) -> Parse<Node> {
        if self.sets {
            let contents = self.set_class()?;
            return Ok(self.strings(contents.singles, contents.strings));
        }
        self.at += 1;
        let negated = self.eat("^");
        let mut ranges = Vec::new();
        while !self.is_at(']') {
            let Some(_) = self.current() else { return Err(Problem::UnterminatedClass) };
            let first = self.class_atom()?;
            if !self.eat("-") {
                add(&mut ranges, first);
                continue;
            }
            if self.current().is_none() || self.is_at(']') {
                add(&mut ranges, first);
                add(&mut ranges, Atom::Single('-'.into()));
                continue;
            }
            match (first, self.class_atom()?) {
                (Atom::Single(first), Atom::Single(last)) if first > last => return Err(Problem::ClassRangeOutOfOrder),
                (Atom::Single(first), Atom::Single(last)) => ranges.push((first, last)),
                _ if self.unicode => return Err(Problem::InvalidClass),
                (first, last) => {
                    // `[\w-a]`: el guion no puede ser un tramo y se queda en guion.
                    add(&mut ranges, first);
                    add(&mut ranges, Atom::Single('-'.into()));
                    add(&mut ranges, last);
                }
            }
        }
        self.at += 1;
        let set = self.matching(CodePointSet::from_ranges(ranges));
        Ok(Node::Set(if negated { set.complement() } else { set }))
    }

    fn class_atom(&mut self) -> Parse<Atom> {
        if !self.is_at('\\') {
            let c = self.current().ok_or(Problem::UnterminatedClass)?;
            self.advance();
            return Ok(Atom::Single(c));
        }
        if self.eat("\\b") {
            return Ok(Atom::Single(0x8));
        }
        if self.unicode && self.eat("\\-") {
            return Ok(Atom::Single('-'.into()));
        }
        match self.class_escape(Place::Class)? {
            Some(contents) => Ok(Atom::Contents(contents)),
            None => self.character_escape(Place::Class).map(Atom::Single),
        }
    }

    /// Una clase con la marca `v`, que puede contener otras.
    fn set_class(&mut self) -> Parse<ClassContents> {
        self.at += 1;
        if self.class_depth == MAX_DEPTH / 4 {
            return Err(Problem::TooLarge);
        }
        self.class_depth += 1;
        let negated = self.eat("^");
        let contents = self.set_contents(negated)?;
        self.class_depth -= 1;
        self.at += 1;
        if !negated {
            return Ok(contents);
        }
        if contents.may_have_strings {
            return Err(Problem::NegatedStrings);
        }
        Ok(ClassContents::only(self.complement(&contents.singles)))
    }

    /// Lo de dentro de los corchetes, hasta el que cierra sin incluirlo.
    fn set_contents(&mut self, negated: bool) -> Parse<ClassContents> {
        if self.is_at(']') {
            return Ok(ClassContents::default());
        }
        let first = self.set_operand()?;
        for (operator, apply) in [("--", subtract as fn(&mut _, &_)), ("&&", intersect)] {
            if self.follows(operator) {
                let mut result = self.contents(first);
                if negated && operator == "--" && result.may_have_strings {
                    return Err(Problem::NegatedStrings);
                }
                while !self.is_at(']') {
                    if self.current().is_none() {
                        return Err(Problem::UnterminatedClass);
                    }
                    if !self.eat(operator) {
                        return Err(Problem::InvalidSetOperation);
                    }
                    if operator == "&&" && self.is_at('&') {
                        return Err(Problem::InvalidCharacterInClass);
                    }
                    let operand = self.set_operand()?;
                    apply(&mut result, &self.contents(operand));
                }
                return Ok(result);
            }
        }
        self.set_union(first)
    }

    fn set_union(&mut self, first: Atom) -> Parse<ClassContents> {
        let mut last = Some(first);
        let mut ranges = Vec::new();
        let mut result = ClassContents::default();
        loop {
            let Some(c) = self.current() else { return Err(Problem::UnterminatedClass) };
            if c == u32::from('-') {
                if self.follows("--") {
                    return Err(Problem::InvalidSetOperation);
                }
                self.at += 1;
                if self.current().is_none() {
                    return Err(Problem::UnterminatedClass);
                }
                let Some(Atom::Single(from)) = last.take() else { return Err(Problem::InvalidClass) };
                let Atom::Single(to) = self.set_operand()? else { return Err(Problem::InvalidClass) };
                if from > to {
                    return Err(Problem::ClassRangeOutOfOrder);
                }
                ranges.push((from, to));
                continue;
            }
            match last.take() {
                Some(Atom::Contents(contents)) => {
                    ranges.extend(contents.singles.ranges());
                    result.strings.extend(contents.strings);
                    result.may_have_strings |= contents.may_have_strings;
                }
                Some(Atom::Single(c)) => ranges.push((c, c)),
                None => {}
            }
            if c == u32::from(']') {
                break;
            }
            last = Some(self.set_operand()?);
        }
        result.singles = self.folded(CodePointSet::from_ranges(ranges));
        Ok(result)
    }

    fn contents(&self, atom: Atom) -> ClassContents {
        match atom {
            Atom::Single(c) => ClassContents::only(self.folded(CodePointSet::from_ranges([(c, c)]))),
            Atom::Contents(contents) => contents,
        }
    }

    fn set_operand(&mut self) -> Parse<Atom> {
        if self.is_at('[') {
            return self.set_class().map(Atom::Contents);
        }
        if self.is_at('\\') {
            if self.eat("\\q") {
                return self.string_literals().map(Atom::Contents);
            }
            if let Some(contents) = self.class_escape(Place::Class)? {
                return Ok(Atom::Contents(contents));
            }
        }
        self.set_character().map(Atom::Single)
    }

    fn set_character(&mut self) -> Parse<u32> {
        /// Los que hay que escribir con barra porque algún día pueden significar algo.
        const RESERVED: &str = "&-!#%,:;<=>@`~";
        /// Los que no pueden ir repetidos por el mismo motivo.
        const DOUBLED: &str = "&!#$%*+,.:;<=>?@^`~";
        let Some(code) = self.current() else { return Err(Problem::UnterminatedClass) };
        let c = char::from_u32(code).unwrap_or('\0');
        if c == '\\' {
            if self.eat("\\b") {
                return Ok(0x8);
            }
            if let Some(next) = self.peek(1).filter(|&n| char::from_u32(n).is_some_and(|n| RESERVED.contains(n))) {
                self.at += 2;
                return Ok(next);
            }
            return self.character_escape(Place::Class);
        }
        if "()[]{}/-|".contains(c) {
            return Err(Problem::InvalidCharacterInClass);
        }
        if DOUBLED.contains(c) && self.peek(1) == Some(code) {
            return Err(Problem::InvalidSetOperation);
        }
        self.advance();
        Ok(code)
    }

    /// Lo que sigue a `\q`: `{abc|d|}`.
    fn string_literals(&mut self) -> Parse<ClassContents> {
        if !self.eat("{") {
            return Err(Problem::InvalidEscape);
        }
        let mut result = ClassContents::default();
        let mut singles = Vec::new();
        let mut string = Vec::new();
        loop {
            // Si el patrón se acaba aquí, el error lo da quien espera el corchete de cierre.
            let c = self.current().map_or('}', |c| char::from_u32(c).unwrap_or('\0'));
            if c != '|' && c != '}' {
                string.push(self.set_character()?);
                continue;
            }
            self.advance();
            match std::mem::take(&mut string)[..] {
                [single] => singles.push((single, single)),
                ref several => {
                    result.strings.push(self.fold_string(several.iter().copied()));
                    result.may_have_strings = true;
                }
            }
            if c == '}' {
                result.singles = self.folded(CodePointSet::from_ranges(singles));
                return Ok(result);
            }
        }
    }
}

fn add(ranges: &mut Vec<(u32, u32)>, atom: Atom) {
    match atom {
        Atom::Single(c) => ranges.push((c, c)),
        Atom::Contents(contents) => ranges.extend(contents.singles.ranges()),
    }
}

fn subtract(from: &mut ClassContents, other: &ClassContents) {
    from.singles = from.singles.difference(&other.singles);
    let excluded: HashSet<_> = other.strings.iter().collect();
    from.strings.retain(|s| !excluded.contains(s));
}

fn intersect(with: &mut ClassContents, other: &ClassContents) {
    with.singles = with.singles.intersection(&other.singles);
    with.may_have_strings &= other.may_have_strings;
    let common: HashSet<_> = other.strings.iter().collect();
    with.strings.retain(|s| common.contains(s));
}
