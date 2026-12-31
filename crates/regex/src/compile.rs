//! Del árbol al programa.

use faro_unicode::CodePointSet;

use crate::analysis;
use crate::ast::{Assertion, Look, Node, Pattern, Repeat, StringChoice, UNLIMITED};
use crate::program::{Branch, Class, Loop, Op, Pc, Program, Reference, Search, SimpleLoop, Single, StringSet};

pub(crate) fn compile(pattern: &Pattern, unicode: bool) -> Program {
    let mut compiler = Compiler {
        program: Program {
            ops: Vec::new(),
            classes: Vec::new(),
            branches: Vec::new(),
            literals: Vec::new(),
            simple_loops: Vec::new(),
            loops: Vec::new(),
            references: Vec::new(),
            strings: Vec::new(),
            registers: 2 * (pattern.group_count + 1),
            unicode,
            search: Search::Anywhere,
        },
        backward: false,
    };
    compiler.node(&pattern.node);
    compiler.emit(Op::Match);
    let mut program = compiler.program;
    analysis::annotate(&mut program, &pattern.node);
    program
}

struct Compiler {
    program: Program,
    /// Dentro de una mirada atrás.
    backward: bool,
}

impl Compiler {
    fn here(&self) -> Pc {
        self.program.ops.len() as Pc
    }

    fn emit(&mut self, op: Op) -> Pc {
        self.program.ops.push(op);
        self.here() - 1
    }

    fn register(&mut self) -> u32 {
        self.program.registers += 1;
        self.program.registers - 1
    }

    fn class(&mut self, set: &CodePointSet) -> u32 {
        let class = Class::new(set);
        let known = self.program.classes.iter().rposition(|other| *other == class);
        known.unwrap_or_else(|| {
            self.program.classes.push(class);
            self.program.classes.len() - 1
        }) as u32
    }

    fn node(&mut self, node: &Node) {
        match node {
            Node::Empty => {}
            Node::Char(c) => self.character(*c),
            Node::Set(set) => {
                let class = self.class(set);
                self.emit(if self.backward { Op::ClassBack(class) } else { Op::Class(class) });
            }
            Node::Strings(strings) => self.strings(strings),
            Node::Sequence(nodes) if self.backward => nodes.iter().rev().for_each(|node| self.node(node)),
            Node::Sequence(nodes) => self.sequence(nodes),
            Node::Alternatives(nodes) => self.alternatives(nodes),
            Node::Group(group, node) => {
                // Hacia atrás se llega antes al final que al principio.
                let (start, end) = (2 * group, 2 * group + 1);
                self.emit(Op::Save(if self.backward { end } else { start }));
                self.node(node);
                self.emit(Op::Save(if self.backward { start } else { end }));
            }
            Node::Repeat(repeat) => self.repeat(repeat),
            Node::Look(look) => self.look(look),
            Node::BackReference { groups, ignore_case } => {
                let reference =
                    Reference { groups: groups.as_slice().into(), ignore_case: *ignore_case, backward: self.backward };
                self.program.references.push(reference);
                self.emit(Op::Reference(self.program.references.len() as u32 - 1));
            }
            Node::Assert(assertion) => {
                self.emit(match *assertion {
                    Assertion::TextStart => Op::TextStart,
                    Assertion::TextEnd => Op::TextEnd,
                    Assertion::LineStart => Op::LineStart,
                    Assertion::LineEnd => Op::LineEnd,
                    Assertion::WordBoundary { negated, folds } => Op::WordBoundary { negated, folds },
                });
            }
        }
    }

    fn character(&mut self, c: u32) {
        let mut buffer = [0; 2];
        match char::from_u32(c) {
            Some(c) => {
                let units = c.encode_utf16(&mut buffer);
                if self.backward {
                    units.iter().rev().for_each(|&unit| _ = self.emit(Op::UnitBack(unit)));
                } else {
                    units.iter().for_each(|&unit| _ = self.emit(Op::Unit(unit)));
                }
            }
            // Media pareja: en modo Unicode no puede ser parte de una entera.
            None if self.program.unicode => {
                self.emit(if self.backward { Op::CodePointBack(c) } else { Op::CodePoint(c) });
            }
            None => {
                self.emit(if self.backward { Op::UnitBack(c as u16) } else { Op::Unit(c as u16) });
            }
        }
    }

    /// Las letras seguidas se comparan de una vez.
    fn sequence(&mut self, nodes: &[Node]) {
        let mut rest = nodes;
        while let Some(node) = rest.first() {
            let text: Vec<u16> = rest
                .iter()
                .map_while(|node| match node {
                    Node::Char(c) if char::from_u32(*c).is_some() || !self.program.unicode => Some(*c),
                    _ => None,
                })
                .flat_map(units_of)
                .collect();
            if text.len() < 2 {
                self.node(node);
                rest = &rest[1..];
                continue;
            }
            let start = self.program.literals.len() as u32;
            self.emit(Op::Literal(start, text.len() as u32));
            let characters = rest.iter().scan(0, |length, node| {
                let Node::Char(c) = node else { return None };
                *length += units_of(*c).count();
                (*length <= text.len()).then_some(())
            });
            rest = &rest[characters.count()..];
            self.program.literals.extend(text);
        }
    }

    fn alternatives(&mut self, nodes: &[Node]) {
        // `a|b|[cd]` es una clase escrita de otra manera.
        if let Some(set) = union_of_characters(nodes) {
            return self.node(&Node::Set(set));
        }
        let mut jumps = Vec::new();
        for (i, node) in nodes.iter().enumerate() {
            if i == nodes.len() - 1 {
                self.node(node);
                break;
            }
            let id = self.program.branches.len();
            let next = self.emit(Op::Branch(id as u32)) + 1;
            self.program.branches.push(Branch { next, other: 0, next_first: None, other_first: None });
            self.node(node);
            jumps.push(self.emit(Op::Jump(0)));
            self.program.branches[id].other = self.here();
        }
        let end = self.here();
        for jump in jumps {
            self.program.ops[jump as usize] = Op::Jump(end);
        }
    }

    fn repeat(&mut self, repeat: &Repeat) {
        let &Repeat { ref node, mut min, mut max, greedy, ref groups } = repeat;
        if is_always_empty(node) {
            // Todas las vueltas obligatorias dan lo mismo que una, y las demás no valen porque no avanzan.
            min = min.min(1);
            max = min;
        }
        if max == 0 {
            return;
        }
        if min == 1 && max == 1 {
            return self.node(node);
        }
        if !self.backward
            && let Some(single) = self.single(node)
        {
            self.program.simple_loops.push(SimpleLoop { single, min, max, greedy, next: None });
            self.emit(Op::Simple(self.program.simple_loops.len() as u32 - 1));
            return;
        }
        let id = self.program.loops.len() as u32;
        let is_counted = min > 0 || max != UNLIMITED;
        let counter = is_counted.then(|| self.register());
        let start = can_be_empty(node).then(|| self.register());
        let captures = 2 * groups.start..2 * groups.end;
        self.program.loops.push(Loop {
            min,
            max,
            greedy,
            counter,
            start,
            captures,
            head: 0,
            exit: 0,
            body_first: None,
            exit_first: None,
        });
        if is_counted {
            self.emit(Op::LoopInit(id));
        }
        let head = self.emit(Op::LoopHead(id));
        self.emit(Op::LoopBody(id));
        self.node(node);
        self.emit(Op::LoopBack(id));
        let exit = self.here();
        let entry = &mut self.program.loops[id as usize];
        (entry.head, entry.exit) = (head, exit);
    }

    /// `node`, si es un solo carácter.
    fn single(&mut self, node: &Node) -> Option<Single> {
        match node {
            Node::Char(c) if *c <= 0xffff && (!self.program.unicode || char::from_u32(*c).is_some()) => {
                Some(Single::Unit(*c as u16))
            }
            Node::Set(set) => Some(Single::Class(self.class(set))),
            Node::Alternatives(nodes) => union_of_characters(nodes).map(|set| Single::Class(self.class(&set))),
            _ => None,
        }
    }

    fn look(&mut self, look: &Look) {
        let register = self.register();
        self.register();
        let outside = std::mem::replace(&mut self.backward, look.behind);
        if look.negated {
            let enter = self.emit(Op::NotLookEnter { register, after: 0 });
            self.node(&look.node);
            self.emit(Op::NotLookFail(register));
            self.program.ops[enter as usize] = Op::NotLookEnter { register, after: self.here() };
        } else {
            let enter = self.emit(Op::LookEnter { register, after: 0 });
            self.node(&look.node);
            self.emit(Op::LookLeave(register));
            self.program.ops[enter as usize] = Op::LookEnter { register, after: self.here() };
        }
        self.backward = outside;
    }

    fn strings(&mut self, choice: &StringChoice) {
        let singles = self.class(&choice.singles);
        let mut strings: Vec<Vec<u32>> = choice.strings.iter().filter(|s| !s.is_empty()).cloned().collect();
        if self.backward {
            strings.iter_mut().for_each(|s| s.reverse());
        }
        strings.sort_unstable();
        strings.dedup();
        self.program.strings.push(StringSet {
            has_empty: choice.strings.iter().any(Vec::is_empty),
            strings,
            singles,
            ignore_case: choice.ignore_case,
            backward: self.backward,
        });
        self.emit(Op::Strings(self.program.strings.len() as u32 - 1));
    }
}

/// Un código en UTF-16. Las medias parejas se quedan como están.
fn units_of(c: u32) -> impl Iterator<Item = u16> {
    let mut buffer = [0; 2];
    let length = match char::from_u32(c) {
        Some(c) => c.encode_utf16(&mut buffer).len(),
        None => {
            buffer[0] = c as u16;
            1
        }
    };
    buffer.into_iter().take(length)
}

/// El conjunto equivalente a unas alternativas que son todas de un solo carácter.
fn union_of_characters(nodes: &[Node]) -> Option<CodePointSet> {
    let mut ranges = Vec::new();
    for node in nodes {
        match node {
            Node::Char(c) => ranges.push((*c, *c)),
            Node::Set(set) => ranges.extend(set.ranges()),
            _ => return None,
        }
    }
    Some(CodePointSet::from_ranges(ranges))
}

/// Si puede coincidir sin consumir nada. Ante la duda, sí: solo cuesta un registro.
fn can_be_empty(node: &Node) -> bool {
    match node {
        Node::Char(_) | Node::Set(_) => false,
        Node::Sequence(nodes) => nodes.iter().all(can_be_empty),
        Node::Alternatives(nodes) => nodes.iter().any(can_be_empty),
        Node::Group(_, node) => can_be_empty(node),
        Node::Repeat(repeat) => repeat.min == 0 || can_be_empty(&repeat.node),
        Node::Strings(choice) => choice.strings.iter().any(Vec::is_empty),
        Node::Empty | Node::Look(_) | Node::BackReference { .. } | Node::Assert(_) => true,
    }
}

/// Si no consume nunca nada.
fn is_always_empty(node: &Node) -> bool {
    match node {
        Node::Empty | Node::Look(_) | Node::Assert(_) => true,
        Node::Sequence(nodes) | Node::Alternatives(nodes) => nodes.iter().all(is_always_empty),
        Node::Group(_, node) => is_always_empty(node),
        Node::Repeat(repeat) => repeat.max == 0 || is_always_empty(&repeat.node),
        Node::Char(_) | Node::Set(_) | Node::Strings(_) | Node::BackReference { .. } => false,
    }
}
