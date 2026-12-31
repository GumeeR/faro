//! De texto a [`Pattern`] (ECMA-262 §22.2.1 y anexo B.1.2).
//!
//! Hay dos sintaxis. Con las marcas `u` y `v`, todo lo que no tiene sentido es un error. Sin ellas valen además las rarezas que las páginas
//! llevan décadas usando: `]` y `{` sueltos, `\1` como octal si no hay tal grupo, `\c` a medias… El orden de las comprobaciones es el de
//! V8, porque de él depende qué error se da cuando hay varios.
//!
//! Los paréntesis no se tratan con recursión sino con una pila, y tienen un máximo de profundidad: el resto de la crate sí recorre el árbol
//! de forma recursiva, y un patrón hostil no debe poder agotar la pila del programa.

mod class;
mod escape;
mod group;

use faro_unicode::CodePointSet;

use crate::Flags;
use crate::ast::{Assertion, Look, Node, Pattern, Repeat, StringChoice, UNLIMITED};
use crate::error::Problem;
use crate::fold;

type Parse<T> = Result<T, Problem>;

/// Cuántos paréntesis, o corchetes con la marca `v`, pueden estar abiertos a la vez.
const MAX_DEPTH: usize = 1000;

/// Cuántos grupos con captura puede haber. Es el máximo de V8.
const MAX_GROUPS: u32 = 1 << 15;

pub(crate) fn parse(pattern: &[u16], flags: Flags) -> Parse<Pattern> {
    let modifiers = Modifiers { ignore_case: flags.ignore_case, multiline: flags.multiline, dot_all: flags.dot_all };
    let mut parser = Parser {
        units: pattern,
        at: 0,
        unicode: flags.is_unicode(),
        sets: flags.unicode_sets,
        modifiers,
        groups: 0,
        scanned: None,
        names: Vec::new(),
        references: Vec::new(),
        disjunctions: 0,
        class_depth: 0,
    };
    let mut node = parser.disjunction()?;
    let groups = parser.references.iter().map(|name| parser.groups_named(name).ok_or(Problem::UnknownNamedReference));
    let references = groups.collect::<Parse<Vec<_>>>()?;
    if !references.is_empty() {
        resolve_references(&mut node, &references);
    }
    // Se apuntan al cerrarlos, y hacen falta en el orden en que se abren.
    parser.names.sort_by_key(|n| n.groups[0]);
    let names = parser.names.into_iter().map(|n| (n.name, n.groups)).collect();
    Ok(Pattern { node, group_count: parser.groups, names })
}

/// Las marcas que un grupo como `(?i:…)` puede cambiar.
#[derive(Clone, Copy)]
struct Modifiers {
    ignore_case: bool,
    multiline: bool,
    dot_all: bool,
}

/// En qué alternativa está un grupo de cada disyunción que lo contiene.
type Path = Vec<(u32, usize)>;

/// Un nombre de grupo y dónde se ha usado.
struct GroupName {
    name: String,
    groups: Vec<u32>,
    paths: Vec<Path>,
}

struct Parser<'a> {
    units: &'a [u16],
    at: usize,
    /// Marcas `u` o `v`.
    unicode: bool,
    /// Marca `v`.
    sets: bool,
    modifiers: Modifiers,
    /// Grupos con captura empezados hasta ahora.
    groups: u32,
    /// Cuántos grupos hay en todo el patrón y si alguno tiene nombre. Se averigua cuando hace falta.
    scanned: Option<(u32, bool)>,
    names: Vec<GroupName>,
    /// Nombres a los que se refieren los `\k<…>`. El grupo puede venir después, así que se resuelven al final.
    references: Vec<String>,
    /// Disyunciones empezadas, para numerarlas.
    disjunctions: u32,
    class_depth: usize,
}

/// Qué clase de paréntesis se ha abierto.
enum Opened {
    /// El patrón entero.
    Whole,
    Plain,
    Capture {
        number: u32,
        name: Option<String>,
    },
    Look {
        behind: bool,
        negated: bool,
    },
}

/// Una disyunción a medias.
struct Level {
    opened: Opened,
    id: u32,
    done: Vec<Node>,
    terms: Vec<Node>,
    /// Grupos que había antes de abrirla.
    groups_before: u32,
    /// Las marcas de fuera, que vuelven al cerrarla.
    outer: Modifiers,
}

impl Level {
    fn next_alternative(&mut self) {
        let mut terms = std::mem::take(&mut self.terms);
        self.done.push(match terms.len() {
            0 => Node::Empty,
            1 => terms.remove(0),
            _ => Node::Sequence(terms),
        });
    }

    fn finish(mut self) -> Node {
        self.next_alternative();
        let node = if self.done.len() == 1 { self.done.remove(0) } else { Node::Alternatives(self.done) };
        match self.opened {
            Opened::Whole | Opened::Plain => node,
            Opened::Capture { number, .. } => Node::Group(number, Box::new(node)),
            Opened::Look { behind, negated } => Node::Look(Box::new(Look { node, behind, negated })),
        }
    }
}

impl Parser<'_> {
    /// El carácter actual: una unidad o, en modo Unicode, un código.
    fn current(&self) -> Option<u32> {
        self.peek(0)
    }

    fn peek(&self, ahead: usize) -> Option<u32> {
        let mut at = self.at;
        for _ in 0..ahead {
            at += self.width_at(at);
        }
        let first = *self.units.get(at)?;
        if self.width_at(at) == 2 { Some(join_surrogates(first, self.units[at + 1])) } else { Some(first.into()) }
    }

    /// Cuántas unidades ocupa el carácter que hay en `at`.
    fn width_at(&self, at: usize) -> usize {
        let is_pair =
            self.unicode && at + 1 < self.units.len() && is_lead(self.units[at]) && is_trail(self.units[at + 1]);
        1 + usize::from(is_pair)
    }

    fn advance(&mut self) {
        self.at = (self.at + self.width_at(self.at)).min(self.units.len());
    }

    fn is_at(&self, c: char) -> bool {
        self.current() == Some(c.into())
    }

    fn follows(&self, text: &str) -> bool {
        let rest = &self.units[self.at..];
        rest.len() >= text.len() && text.bytes().zip(rest).all(|(a, &b)| u16::from(a) == b)
    }

    /// Si lo siguiente es ese texto ASCII, lo salta.
    fn eat(&mut self, text: &str) -> bool {
        let found = self.follows(text);
        if found {
            self.at += text.len();
        }
        found
    }

    fn disjunction(&mut self) -> Parse<Node> {
        let mut levels = vec![self.level(Opened::Whole, self.groups, self.modifiers)];
        loop {
            let level = levels.last_mut().expect("el patrón entero no se cierra");
            let groups_before = self.groups;
            let Some(c) = self.current() else {
                if levels.len() > 1 {
                    return Err(Problem::UnterminatedGroup);
                }
                return Ok(levels.remove(0).finish());
            };
            let c = char::from_u32(c).unwrap_or('\0');
            let (atom, groups_before) = match c {
                ')' => {
                    if levels.len() == 1 {
                        return Err(Problem::UnmatchedParen);
                    }
                    self.at += 1;
                    let mut level = levels.pop().expect("hay más de uno");
                    if let Opened::Capture { number, name: name @ Some(_) } = &mut level.opened
                        && let Some(name) = name.take()
                    {
                        self.declare(name, *number, &levels)?;
                    }
                    self.modifiers = level.outer;
                    let groups_before = level.groups_before;
                    // El anexo B deja repetir una mirada adelante, pero no una atrás.
                    let is_final = matches!(level.opened, Opened::Look { behind, .. } if behind || self.unicode);
                    let node = level.finish();
                    if is_final {
                        if self.quantifier()?.is_some() {
                            return Err(Problem::InvalidQuantifier);
                        }
                        levels.last_mut().expect("queda el de fuera").terms.push(node);
                        continue;
                    }
                    (node, groups_before)
                }
                '|' => {
                    self.at += 1;
                    level.next_alternative();
                    continue;
                }
                '*' | '+' | '?' => return Err(Problem::NothingToRepeat),
                '^' | '$' => {
                    self.at += 1;
                    level.terms.push(Node::Assert(match (c, self.modifiers.multiline) {
                        ('^', false) => Assertion::TextStart,
                        ('^', true) => Assertion::LineStart,
                        (_, false) => Assertion::TextEnd,
                        (_, true) => Assertion::LineEnd,
                    }));
                    continue;
                }
                '(' => {
                    let outer = self.modifiers;
                    let opened = self.open_group()?;
                    if levels.len() > MAX_DEPTH {
                        return Err(Problem::TooLarge);
                    }
                    let level = self.level(opened, groups_before, outer);
                    levels.push(level);
                    continue;
                }
                '[' => (self.class()?, groups_before),
                '\\' if self.follows("\\b") || self.follows("\\B") => {
                    let negated = self.follows("\\B");
                    self.at += 2;
                    let folds = self.unicode && self.modifiers.ignore_case;
                    level.terms.push(Node::Assert(Assertion::WordBoundary { negated, folds }));
                    continue;
                }
                '\\' => (self.atom_escape()?, groups_before),
                '.' => {
                    self.at += 1;
                    (Node::Set(self.dot()), groups_before)
                }
                '{' if self.interval().is_some() => return Err(Problem::NothingToRepeat),
                '{' | '}' | ']' if self.unicode => return Err(Problem::LoneQuantifierBrackets),
                _ => {
                    let c = self.current().expect("ya se ha visto");
                    self.advance();
                    (self.character(c), groups_before)
                }
            };
            let atom = self.quantified(atom, groups_before)?;
            levels.last_mut().expect("el patrón entero no se cierra").terms.push(atom);
        }
    }

    fn level(&mut self, opened: Opened, groups_before: u32, outer: Modifiers) -> Level {
        self.disjunctions += 1;
        Level { opened, id: self.disjunctions, done: Vec::new(), terms: Vec::new(), groups_before, outer }
    }

    /// El cuantificador que haya detrás de `atom`, aplicado.
    fn quantified(&mut self, atom: Node, groups_before: u32) -> Parse<Node> {
        let Some((min, max)) = self.quantifier()? else { return Ok(atom) };
        let greedy = !self.eat("?");
        let groups = groups_before + 1..self.groups + 1;
        Ok(Node::Repeat(Box::new(Repeat { node: atom, min, max, greedy, groups })))
    }

    /// Cuántas repeticiones pide lo que viene, si es un cuantificador.
    fn quantifier(&mut self) -> Parse<Option<(u32, u32)>> {
        for (sign, limits) in [("*", (0, UNLIMITED)), ("+", (1, UNLIMITED)), ("?", (0, 1))] {
            if self.eat(sign) {
                return Ok(Some(limits));
            }
        }
        if !self.is_at('{') {
            return Ok(None);
        }
        match self.interval() {
            Some((min, max)) if max < min => Err(Problem::QuantifierOutOfOrder),
            None if self.unicode => Err(Problem::IncompleteQuantifier),
            limits => Ok(limits),
        }
    }

    /// `{n}`, `{n,}` o `{n,m}`. Si no lo es, no se mueve.
    fn interval(&mut self) -> Option<(u32, u32)> {
        let start = self.at;
        self.at += 1;
        let limits = self.digits().and_then(|min| {
            if self.eat("}") {
                Some((min, min))
            } else if self.eat(",}") {
                Some((min, UNLIMITED))
            } else if self.eat(",") {
                self.digits().filter(|_| self.eat("}")).map(|max| (min, max))
            } else {
                None
            }
        });
        if limits.is_none() {
            self.at = start;
        }
        limits
    }

    /// Un número decimal. Los que no caben valen por infinito.
    fn digits(&mut self) -> Option<u32> {
        let mut value = None;
        while let Some(digit) = self.current().and_then(char::from_u32).and_then(|c| c.to_digit(10)) {
            value = Some(value.unwrap_or(0u32).saturating_mul(10).saturating_add(digit));
            self.at += 1;
        }
        value
    }

    /// Un carácter que se representa a sí mismo.
    fn character(&self, c: u32) -> Node {
        if !self.modifiers.ignore_case {
            return Node::Char(c);
        }
        match fold::equivalents(c, self.unicode).as_slice() {
            [_] => Node::Char(c),
            several => Node::Set(CodePointSet::from_ranges(several.iter().map(|&c| (c, c)))),
        }
    }

    fn dot(&self) -> CodePointSet {
        if self.modifiers.dot_all { CodePointSet::all() } else { line_terminators().complement() }
    }

    /// El conjunto tal como hay que compararlo: con las variantes en mayúsculas si no se distinguen.
    fn matching(&self, set: CodePointSet) -> CodePointSet {
        if self.modifiers.ignore_case { fold::close(&set, self.unicode) } else { set }
    }

    fn strings(&self, singles: CodePointSet, strings: Vec<Vec<u32>>) -> Node {
        let singles = self.matching(singles);
        if strings.is_empty() {
            return Node::Set(singles);
        }
        Node::Strings(StringChoice { singles, strings, ignore_case: self.modifiers.ignore_case })
    }
}

/// `\n`, `\r`, U+2028 y U+2029.
pub(crate) fn line_terminators() -> CodePointSet {
    CodePointSet::from_ranges([(0xa, 0xa), (0xd, 0xd), (0x2028, 0x2029)])
}

pub(crate) fn is_lead(unit: u16) -> bool {
    unit & 0xfc00 == 0xd800
}

pub(crate) fn is_trail(unit: u16) -> bool {
    unit & 0xfc00 == 0xdc00
}

pub(crate) fn join_surrogates(lead: u16, trail: u16) -> u32 {
    0x1_0000 + ((u32::from(lead) & 0x3ff) << 10) + (u32::from(trail) & 0x3ff)
}

/// Pone los grupos de verdad donde los `\k<…>` han dejado su número de orden.
fn resolve_references(node: &mut Node, references: &[Vec<u32>]) {
    match node {
        Node::BackReference { groups, .. } => {
            if let [group] = groups[..]
                && let Some(index) = group.checked_sub(PENDING)
            {
                groups.clone_from(&references[index as usize]);
            }
        }
        Node::Sequence(nodes) | Node::Alternatives(nodes) => {
            nodes.iter_mut().for_each(|node| resolve_references(node, references));
        }
        Node::Group(_, node) => resolve_references(node, references),
        Node::Repeat(repeat) => resolve_references(&mut repeat.node, references),
        Node::Look(look) => resolve_references(&mut look.node, references),
        Node::Empty | Node::Char(_) | Node::Set(_) | Node::Strings(_) | Node::Assert(_) => {}
    }
}

/// A partir de aquí un número de grupo es la posición de un nombre pendiente de resolver.
const PENDING: u32 = 1 << 31;
