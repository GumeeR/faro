//! Gramáticas de sílabas.
//!
//! Las escrituras de la India y sus parientes se componen sílaba a sílaba, y lo primero es encontrarlas. Las normas
//! dicen cómo es una sílaba con expresiones regulares sobre clases de letras, y aquí se escriben tal cual: `C (H C)*
//! M?` es una consonante, las que lleve enlazadas y tal vez una vocal. La primera vez que hace falta una gramática se
//! convierte en un autómata, que reconoce cada sílaba de una sola pasada.

use faro_base::hash::HashMap;

/// Estado del que no sale ninguna sílaba.
const NOWHERE: u16 = 0;

/// Una gramática lista para usar.
pub(super) struct Grammar {
    class_count: usize,
    /// A qué estado se pasa desde cada uno con cada clase.
    next: Vec<u16>,
    /// Qué tipo de sílaba está completa en cada estado.
    accepts: Vec<Option<u8>>,
}

impl Grammar {
    /// `classes` son los nombres de las clases, por orden de número. Cada definición puede usar las anteriores y `any`,
    /// que es una letra de cualquier clase, y `kinds` son los nombres de las que describen los tipos de sílaba: si una
    /// letra puede acabar dos, vale la primera de la lista.
    ///
    /// Una errata en las expresiones es un error de programación, y las pruebas las compilan todas.
    pub fn new(classes: &[&str], definitions: &[(&str, &str)], kinds: &[&str]) -> Grammar {
        let class = |i: usize| Node::Class(i as u8);
        let mut known: HashMap<&str, Node> = classes.iter().enumerate().map(|(i, name)| (*name, class(i))).collect();
        known.insert("any", Node::Either((0..classes.len()).map(class).collect()));
        for (name, expression) in definitions {
            let node = Parser { tokens: tokens(expression), known: &known }.whole();
            known.insert(name, node);
        }
        let mut automaton = Automaton { states: vec![State::default()] };
        for (kind, name) in kinds.iter().enumerate() {
            let last = automaton.add(&known[name], 0);
            automaton.states[last].accepts = Some(kind as u8);
        }
        automaton.determinize(classes.len())
    }

    /// La sílaba más larga con que empieza una lista de clases: su tipo y cuántas letras tiene.
    pub fn longest(&self, classes: impl Iterator<Item = u8>) -> Option<(u8, usize)> {
        let mut state = usize::from(NOWHERE) + 1;
        let mut found = None;
        for (i, class) in classes.enumerate() {
            state = self.next[state * self.class_count + usize::from(class)].into();
            if state == usize::from(NOWHERE) {
                break;
            }
            if let Some(kind) = self.accepts[state] {
                found = Some((kind, i + 1));
            }
        }
        found
    }
}

/// Una expresión.
#[derive(Clone)]
enum Node {
    Class(u8),
    Sequence(Vec<Node>),
    Either(Vec<Node>),
    /// Algo que se puede quitar si `optional` y repetir si `many`.
    Repeat {
        node: Box<Node>,
        optional: bool,
        many: bool,
    },
}

/// Nombres y signos de una expresión.
fn tokens(expression: &str) -> std::iter::Peekable<std::vec::IntoIter<&str>> {
    let mut out = Vec::new();
    for word in expression.split_whitespace() {
        let mut rest = word;
        while let Some(first) = rest.chars().next() {
            let name = rest.find(|c: char| !c.is_ascii_alphanumeric() && c != '_').unwrap_or(rest.len());
            let (token, tail) = rest.split_at(name.max(first.len_utf8()));
            out.push(token);
            rest = tail;
        }
    }
    out.into_iter().peekable()
}

struct Parser<'a> {
    tokens: std::iter::Peekable<std::vec::IntoIter<&'a str>>,
    known: &'a HashMap<&'a str, Node>,
}

impl Parser<'_> {
    fn whole(mut self) -> Node {
        let node = self.either();
        assert!(self.tokens.next().is_none(), "sobra algo en una gramática");
        node
    }

    fn either(&mut self) -> Node {
        let mut options = vec![self.sequence()];
        while self.tokens.next_if_eq(&"|").is_some() {
            options.push(self.sequence());
        }
        Node::Either(options)
    }

    fn sequence(&mut self) -> Node {
        let mut parts = Vec::new();
        while self.tokens.peek().is_some_and(|token| !matches!(*token, "|" | ")")) {
            parts.push(self.repeated());
        }
        Node::Sequence(parts)
    }

    fn repeated(&mut self) -> Node {
        let mut node = match self.tokens.next() {
            Some("(") => {
                let inside = self.either();
                assert_eq!(self.tokens.next(), Some(")"), "falta un paréntesis en una gramática");
                inside
            }
            name => name.and_then(|name| self.known.get(name)).expect("la gramática usa un nombre desconocido").clone(),
        };
        while let Some(sign) = self.tokens.next_if(|token| matches!(*token, "?" | "*" | "+")) {
            node = Node::Repeat { node: Box::new(node), optional: sign != "+", many: sign != "?" };
        }
        node
    }
}

/// Autómata en el que se puede estar en varios estados a la vez: es fácil de construir a partir de las expresiones.
struct Automaton {
    states: Vec<State>,
}

#[derive(Default)]
struct State {
    /// A dónde se pasa con una clase.
    on: Vec<(u8, usize)>,
    /// A dónde se pasa sin leer nada.
    free: Vec<usize>,
    accepts: Option<u8>,
}

impl Automaton {
    fn state(&mut self) -> usize {
        self.states.push(State::default());
        self.states.len() - 1
    }

    /// Añade una expresión que empieza en un estado. Devuelve en cuál acaba.
    fn add(&mut self, node: &Node, from: usize) -> usize {
        match node {
            Node::Class(class) => {
                let end = self.state();
                self.states[from].on.push((*class, end));
                end
            }
            Node::Sequence(parts) => parts.iter().fold(from, |from, part| self.add(part, from)),
            Node::Either(options) => {
                let ends: Vec<usize> = options.iter().map(|option| self.add(option, from)).collect();
                let end = self.state();
                ends.into_iter().for_each(|last| self.states[last].free.push(end));
                end
            }
            Node::Repeat { node, optional, many } => {
                // El principio y el final son estados propios para que repetir esto no repita también lo que haya antes
                // o después.
                let start = self.state();
                self.states[from].free.push(start);
                let last = self.add(node, start);
                let end = self.state();
                self.states[last].free.push(end);
                if *optional {
                    self.states[start].free.push(end);
                }
                if *many {
                    self.states[last].free.push(start);
                }
                end
            }
        }
    }

    /// Todos los estados a los que se llega desde unos sin leer nada, ordenados.
    fn reach(&self, mut pending: Vec<usize>) -> Vec<usize> {
        let mut seen = vec![false; self.states.len()];
        while let Some(state) = pending.pop() {
            if !std::mem::replace(&mut seen[state], true) {
                pending.extend(&self.states[state].free);
            }
        }
        (0..seen.len()).filter(|state| seen[*state]).collect()
    }

    /// Lo convierte en uno que está siempre en un solo estado: cada conjunto de estados de este es uno del nuevo.
    fn determinize(&self, class_count: usize) -> Grammar {
        let start = self.reach(vec![0]);
        let mut number = HashMap::from_iter([(Vec::new(), NOWHERE), (start.clone(), NOWHERE + 1)]);
        let mut sets = vec![Vec::new(), start];
        let mut grammar = Grammar { class_count, next: Vec::new(), accepts: Vec::new() };
        let mut done = 0;
        while done < sets.len() {
            let set = std::mem::take(&mut sets[done]);
            grammar.accepts.push(set.iter().filter_map(|state| self.states[*state].accepts).min());
            let mut targets = vec![Vec::new(); class_count];
            for (class, state) in set.iter().flat_map(|state| &self.states[*state].on) {
                targets[usize::from(*class)].push(*state);
            }
            for target in targets {
                let target = self.reach(target);
                let next = *number.entry(target).or_insert_with_key(|target| {
                    sets.push(target.clone());
                    (sets.len() - 1) as u16
                });
                grammar.next.push(next);
            }
            done += 1;
        }
        grammar
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find(grammar: &Grammar, text: &str) -> Option<(u8, usize)> {
        grammar.longest(text.bytes().map(|b| b - b'a'))
    }

    #[test]
    fn la_mas_larga_y_la_primera() {
        let classes = ["a", "b", "c", "d"];
        let grammar = Grammar::new(&classes, &[("ab", "a b"), ("many", "a (b | c)* d?")], &["ab", "many", "any"]);
        assert_eq!(find(&grammar, "ab"), Some((0, 2)), "valen las dos y la primera va delante");
        assert_eq!(find(&grammar, "abb"), Some((1, 3)));
        assert_eq!(find(&grammar, "abcbcda"), Some((1, 6)));
        assert_eq!(find(&grammar, "a"), Some((1, 1)));
        assert_eq!(find(&grammar, "dd"), Some((2, 1)));
        assert_eq!(find(&grammar, ""), None);
    }

    #[test]
    fn repeticiones_dentro_de_repeticiones() {
        let grammar = Grammar::new(&["a", "b"], &[("x", "(a* b?)+ b"), ("y", "a+")], &["x", "y"]);
        assert_eq!(find(&grammar, "aababb"), Some((0, 6)));
        assert_eq!(find(&grammar, "aab"), Some((0, 3)));
        assert_eq!(find(&grammar, "aa"), Some((1, 2)));
        assert_eq!(find(&grammar, "b"), Some((0, 1)));
    }

    #[test]
    fn se_vuelve_atras_hasta_la_ultima_completa() {
        let grammar = Grammar::new(&["a", "b", "c"], &[("long", "a b b c"), ("short", "a")], &["long", "short"]);
        assert_eq!(find(&grammar, "abbc"), Some((0, 4)));
        assert_eq!(find(&grammar, "abba"), Some((1, 1)));
    }
}
