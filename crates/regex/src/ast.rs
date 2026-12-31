//! El patrón ya entendido. Aquí no queda nada de su sintaxis: ni clases por resolver, ni nombres de grupo, ni marcas.

use std::ops::Range;

use faro_unicode::CodePointSet;

/// Repeticiones sin límite.
pub(crate) const UNLIMITED: u32 = u32::MAX;

#[derive(Clone, Debug)]
pub(crate) enum Node {
    Empty,
    /// Un carácter exacto: una unidad UTF-16 o, en modo Unicode, un código.
    Char(u32),
    /// Uno cualquiera de un conjunto. Ya incluye las variantes en mayúsculas si no hay que distinguirlas.
    Set(CodePointSet),
    /// Una de varias cadenas, la más larga primero, o un carácter del conjunto (solo con la marca `v`).
    Strings(StringChoice),
    Sequence(Vec<Node>),
    Alternatives(Vec<Node>),
    /// Grupo con captura. Se numeran desde el uno.
    Group(u32, Box<Node>),
    Repeat(Box<Repeat>),
    Look(Box<Look>),
    BackReference {
        /// Los grupos a los que puede referirse. Con un nombre repetido son varios, y cuenta el que haya participado.
        groups: Vec<u32>,
        ignore_case: bool,
    },
    Assert(Assertion),
}

#[derive(Clone, Debug)]
pub(crate) struct Repeat {
    pub node: Node,
    pub min: u32,
    pub max: u32,
    pub greedy: bool,
    /// Los grupos que hay dentro: cada vuelta empieza sin ellos.
    pub groups: Range<u32>,
}

#[derive(Clone, Debug)]
pub(crate) struct Look {
    pub node: Node,
    pub behind: bool,
    pub negated: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Assertion {
    TextStart,
    TextEnd,
    LineStart,
    LineEnd,
    WordBoundary {
        negated: bool,
        /// Con `i` y modo Unicode, `ſ` y `K` (kelvin) son letras de palabra porque equivalen a la ese y a la ka.
        folds: bool,
    },
}

/// Cadenas de una clase de la marca `v`.
#[derive(Clone, Debug, Default)]
pub(crate) struct StringChoice {
    pub singles: CodePointSet,
    /// Las de dos caracteres o más, y quizá la vacía. Plegadas si no se distinguen las mayúsculas.
    pub strings: Vec<Vec<u32>>,
    pub ignore_case: bool,
}

/// Un patrón entero.
#[derive(Debug)]
pub(crate) struct Pattern {
    pub node: Node,
    /// Cuántos grupos con captura hay, sin contar la coincidencia entera.
    pub group_count: u32,
    /// Los nombres, por orden de aparición, con los grupos que lo llevan.
    pub names: Vec<(String, Vec<u32>)>,
}
