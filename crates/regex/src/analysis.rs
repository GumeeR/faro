//! Lo que se puede saber de un patrón sin ejecutarlo: por qué unidades puede seguir cada camino, qué texto fijo hay delante.
//!
//! Con esto la máquina descarta un camino mirando una sola unidad, y ni siquiera lo apunta para después. En `(?:[^"\\]|\\.)*"`, por
//! ejemplo, en cada vuelta solo es posible una de las tres salidas, así que no se acumula nada en la pila.

use crate::ast::{Assertion, Node};
use crate::program::{First, Op, Pc, Program, Search, Single};

/// Cuántas instrucciones se miran como mucho para cada camino.
const MAX_LOOKED: u32 = 200;

/// Completa el programa con lo que se averigua de él.
pub(crate) fn annotate(program: &mut Program, node: &Node) {
    let mut walk = Walk { seen: vec![0; program.ops.len()], round: 0, pending: Vec::new() };
    for i in 0..program.branches.len() {
        let (next, other) = (program.branches[i].next, program.branches[i].other);
        program.branches[i].next_first = walk.first(program, next);
        program.branches[i].other_first = walk.first(program, other);
    }
    for i in 0..program.loops.len() {
        let (head, exit) = (program.loops[i].head, program.loops[i].exit);
        program.loops[i].body_first = walk.first(program, head + 2);
        program.loops[i].exit_first = walk.first(program, exit);
    }
    for pc in 0..program.ops.len() {
        if let Op::Simple(id) = program.ops[pc] {
            program.simple_loops[id as usize].next = unit_after(program, pc);
        }
    }
    program.search = search(program, node, &mut walk);
}

/// La unidad fija que sigue a un bucle simple, saltando el cierre de los grupos.
fn unit_after(program: &Program, pc: usize) -> Option<u16> {
    match *program.ops[pc + 1..].iter().find(|op| !matches!(op, Op::Save(_)))? {
        Op::Unit(unit) => Some(unit),
        Op::Literal(start, _) => Some(program.literals[start as usize]),
        _ => None,
    }
}

/// Recorre las instrucciones por las que se puede pasar antes de consumir nada.
struct Walk {
    /// En qué ronda se vio por última vez cada instrucción.
    seen: Vec<u32>,
    round: u32,
    pending: Vec<Pc>,
}

impl Walk {
    /// Las unidades con las que se puede seguir desde `start`, o `None` si se puede seguir sin ninguna o no se sabe.
    fn first(&mut self, program: &Program, start: Pc) -> Option<First> {
        let mut first = First::default();
        let mut left = MAX_LOOKED;
        self.round += 1;
        self.pending.clear();
        self.pending.push(start);
        while let Some(pc) = self.pending.pop() {
            if std::mem::replace(&mut self.seen[pc as usize], self.round) == self.round {
                continue;
            }
            left = left.checked_sub(1)?;
            match program.ops[pc as usize] {
                Op::Unit(unit) => first.add_unit(unit),
                Op::Literal(start, _) => first.add_unit(program.literals[start as usize]),
                // Es media pareja, y quedan fuera de Latin-1.
                Op::CodePoint(_) => first.high = true,
                Op::Class(class) => first.add_class(&program.classes[class as usize]),
                Op::Simple(id) => {
                    let entry = &program.simple_loops[id as usize];
                    match entry.single {
                        Single::Unit(unit) => first.add_unit(unit),
                        Single::Class(class) => first.add_class(&program.classes[class as usize]),
                    }
                    if entry.min == 0 {
                        self.pending.push(pc + 1);
                    }
                }
                Op::Branch(id) => {
                    let branch = &program.branches[id as usize];
                    self.pending.extend([branch.next, branch.other]);
                }
                Op::Jump(to) => self.pending.push(to),
                Op::LoopHead(id) => self.pending.extend([pc + 1, program.loops[id as usize].exit]),
                Op::LoopBack(id) => self.pending.push(program.loops[id as usize].head),
                // Lo que exija una mirada se comprueba al llegar a ella.
                Op::LookEnter { after, .. } | Op::NotLookEnter { after, .. } => self.pending.push(after),
                Op::Save(_)
                | Op::LoopInit(_)
                | Op::LoopBody(_)
                | Op::TextStart
                | Op::LineStart
                | Op::WordBoundary { .. } => self.pending.push(pc + 1),
                Op::UnitBack(_)
                | Op::CodePointBack(_)
                | Op::ClassBack(_)
                | Op::LookLeave(_)
                | Op::NotLookFail(_)
                | Op::Reference(_)
                | Op::Strings(_)
                | Op::TextEnd
                | Op::LineEnd
                | Op::Match => return None,
            }
        }
        Some(first)
    }
}

fn search(program: &Program, node: &Node, walk: &mut Walk) -> Search {
    if is_anchored(node) {
        return Search::Start;
    }
    let mut prefix = Vec::new();
    collect_prefix(node, &mut prefix);
    if !prefix.is_empty() {
        return Search::Literal(prefix.into());
    }
    walk.first(program, 0).map_or(Search::Anywhere, Search::First)
}

/// Si solo puede coincidir al principio del texto.
fn is_anchored(node: &Node) -> bool {
    match node {
        Node::Assert(Assertion::TextStart) => true,
        Node::Sequence(nodes) => nodes.first().is_some_and(is_anchored),
        Node::Alternatives(nodes) => nodes.iter().all(is_anchored),
        Node::Group(_, node) => is_anchored(node),
        _ => false,
    }
}

/// Añade las unidades por las que empieza siempre. Devuelve `true` si detrás de `node` puede seguir añadiendo.
fn collect_prefix(node: &Node, prefix: &mut Vec<u16>) -> bool {
    match node {
        Node::Char(c) => {
            match char::from_u32(*c) {
                Some(c) => prefix.extend(c.encode_utf16(&mut [0; 2]).iter()),
                // En modo Unicode, media pareja no coincide con la mitad de una entera, pero buscarla no deja escapar ninguna.
                None => prefix.push(*c as u16),
            }
            true
        }
        Node::Empty | Node::Assert(_) | Node::Look(_) => true,
        Node::Sequence(nodes) => nodes.iter().all(|node| collect_prefix(node, prefix)),
        Node::Group(_, node) => collect_prefix(node, prefix),
        Node::Repeat(repeat) if repeat.min > 0 => {
            collect_prefix(&repeat.node, prefix);
            false
        }
        _ => false,
    }
}
