//! El patrón compilado: una lista de instrucciones para la máquina de [`exec`](crate::exec).

use faro_unicode::CodePointSet;

/// Posición de una instrucción.
pub(crate) type Pc = u32;

/// Conjunto de caracteres preparado para preguntar deprisa.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(crate) struct Class {
    /// Un bit por cada carácter hasta U+00FF.
    low: [u64; 4],
    /// Los demás, en tramos ordenados.
    high: Box<[(u32, u32)]>,
}

impl Class {
    pub(crate) fn new(set: &CodePointSet) -> Class {
        let mut class = Class::default();
        let mut high = Vec::new();
        for &(first, last) in set.ranges() {
            for c in first..=last.min(0xff) {
                class.low[c as usize / 64] |= 1 << (c % 64);
            }
            if last > 0xff {
                high.push((first.max(0x100), last));
            }
        }
        class.high = high.into();
        class
    }

    #[inline]
    pub(crate) fn contains(&self, c: u32) -> bool {
        if c < 0x100 { self.low[c as usize / 64] >> (c % 64) & 1 == 1 } else { self.contains_high(c) }
    }

    fn contains_high(&self, c: u32) -> bool {
        let after = self.high.partition_point(|&(first, _)| first <= c);
        after > 0 && c <= self.high[after - 1].1
    }
}

/// Qué unidades pueden venir a continuación si se toma un camino.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) struct First {
    pub low: [u64; 4],
    /// Las de fuera de Latin-1 no se distinguen: o puede ser cualquiera o ninguna.
    pub high: bool,
}

impl First {
    #[inline]
    pub(crate) fn contains(&self, unit: u16) -> bool {
        if unit < 0x100 { self.low[usize::from(unit) / 64] >> (unit % 64) & 1 == 1 } else { self.high }
    }

    pub(crate) fn add_unit(&mut self, unit: u16) {
        if unit < 0x100 {
            self.low[usize::from(unit) / 64] |= 1 << (unit % 64);
        } else {
            self.high = true;
        }
    }

    pub(crate) fn add_class(&mut self, class: &Class) {
        self.low.iter_mut().zip(class.low).for_each(|(bits, more)| *bits |= more);
        self.high |= !class.high.is_empty();
    }
}

/// Lo que acepta un bucle simple en cada vuelta.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Single {
    /// Una unidad exacta.
    Unit(u16),
    /// Una de una clase, como posición en [`Program::classes`].
    Class(u32),
}

/// Repetición de un solo carácter, como `\d+` o `.*`. No guarda un estado por vuelta: le basta con saber hasta dónde ha llegado.
#[derive(Clone, Debug)]
pub(crate) struct SimpleLoop {
    pub single: Single,
    pub min: u32,
    pub max: u32,
    pub greedy: bool,
    /// La unidad que viene justo detrás, si es siempre la misma: solo merece la pena probar donde esté.
    pub next: Option<u16>,
}

/// Repetición de cualquier otra cosa. Sus instrucciones son `LoopHead`, `LoopBody`, lo de dentro y `LoopBack`.
#[derive(Clone, Debug)]
pub(crate) struct Loop {
    pub min: u32,
    pub max: u32,
    pub greedy: bool,
    /// Registro con las vueltas dadas. No hace falta en `x*`.
    pub counter: Option<u32>,
    /// Registro con dónde empezó la vuelta, si puede no avanzar.
    pub start: Option<u32>,
    /// Registros de los grupos de dentro, que cada vuelta borra.
    pub captures: std::ops::Range<u32>,
    pub head: Pc,
    pub exit: Pc,
    /// Con qué tiene que seguir el texto para dar otra vuelta, si se sabe.
    pub body_first: Option<First>,
    /// Y para salir.
    pub exit_first: Option<First>,
}

/// Dos caminos. Se prueba `next`, y si más adelante falla, `other`.
#[derive(Clone, Debug)]
pub(crate) struct Branch {
    pub next: Pc,
    pub other: Pc,
    /// Con qué tiene que seguir el texto en cada uno, si se sabe.
    pub next_first: Option<First>,
    pub other_first: Option<First>,
}

/// `\1` o `\k<nombre>`.
#[derive(Clone, Debug)]
pub(crate) struct Reference {
    pub groups: Box<[u32]>,
    pub ignore_case: bool,
    pub backward: bool,
}

/// Varias cadenas posibles en el mismo sitio.
#[derive(Clone, Debug)]
pub(crate) struct StringSet {
    /// En orden. Si se lee hacia atrás, cada una está del revés.
    pub strings: Vec<Vec<u32>>,
    pub singles: u32,
    pub has_empty: bool,
    pub ignore_case: bool,
    pub backward: bool,
}

/// Una instrucción. Las que dicen «hacia atrás» son para las miradas atrás, que se evalúan de derecha a izquierda.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Op {
    /// Una unidad exacta.
    Unit(u16),
    UnitBack(u16),
    /// Varias seguidas: posición y longitud en [`Program::literals`].
    Literal(u32, u32),
    /// Un código exacto que podría ser la mitad de una pareja (solo en modo Unicode).
    CodePoint(u32),
    CodePointBack(u32),
    Class(u32),
    ClassBack(u32),
    /// Elige entre dos caminos.
    Branch(u32),
    Jump(Pc),
    /// Guarda la posición en un registro.
    Save(u32),
    Simple(u32),
    /// Pone a cero las vueltas.
    LoopInit(u32),
    LoopHead(u32),
    LoopBody(u32),
    LoopBack(u32),
    /// Empieza una mirada: guarda en dos registros seguidos la pila y la posición. Acaba justo antes de `after`.
    LookEnter {
        register: u32,
        after: Pc,
    },
    /// Acaba bien: vuelve a la posición y olvida las alternativas de dentro.
    LookLeave(u32),
    /// Empieza una negativa. Si lo de dentro falla, sigue en `after`.
    NotLookEnter {
        register: u32,
        after: Pc,
    },
    /// Lo de dentro ha coincidido, así que la negativa falla.
    NotLookFail(u32),
    Reference(u32),
    Strings(u32),
    TextStart,
    TextEnd,
    LineStart,
    LineEnd,
    WordBoundary {
        negated: bool,
        folds: bool,
    },
    Match,
}

/// Cómo encontrar deprisa dónde puede empezar una coincidencia.
#[derive(Clone, Debug)]
pub(crate) enum Search {
    /// En cualquier sitio.
    Anywhere,
    /// Solo al principio del texto.
    Start,
    /// Donde esté este texto.
    Literal(Box<[u16]>),
    /// Donde haya una de estas unidades.
    First(First),
}

#[derive(Debug)]
pub(crate) struct Program {
    pub ops: Vec<Op>,
    pub classes: Vec<Class>,
    pub branches: Vec<Branch>,
    pub literals: Vec<u16>,
    pub simple_loops: Vec<SimpleLoop>,
    pub loops: Vec<Loop>,
    pub references: Vec<Reference>,
    pub strings: Vec<StringSet>,
    /// Los dos primeros por cada grupo son su principio y su final. El grupo cero es la coincidencia entera.
    pub registers: u32,
    pub unicode: bool,
    pub search: Search,
}
