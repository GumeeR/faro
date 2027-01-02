//! El bytecode: qué instrucciones hay y qué acompaña a cada función compilada.
//!
//! Es una máquina de registros. Cada función numera los suyos desde 0: el 0 es `this`, luego van los parámetros, luego las
//! variables que nadie captura y por último los temporales. Una llamada pone la función, `this` y los argumentos en
//! registros seguidos, y la función llamada usa esos mismos como sus primeros registros: pasar argumentos no copia nada.

mod op;
mod source;

use std::cell::{Cell, OnceCell, RefCell};
use std::ops::Range;
use std::rc::Rc;

use faro_js_syntax::FunctionPlace;
use faro_js_syntax::ast::{self, Span};

pub(crate) use op::{MethodKind, NO_REG, Near, Op, Reg};
pub(crate) use source::{Origin, Source, TREE_BYTES};

use crate::builtins::regexp::RegexLiteral;
use crate::compiler::{Analysis, Scope};
use crate::gc::Heap;
use crate::key::PropertyKey;
use crate::memory::{Reservation, TreeReservation};
use crate::shape::Shape;
use crate::vm::native::{NativeSlot, reads, writes};
use crate::{JsString, Value};

/// Función compilada.
pub(crate) struct Code {
    pub(crate) ops: Box<[Op]>,
    /// Números, textos y BigInt. Nunca objetos: el recolector no mira aquí.
    pub(crate) constants: Box<[Value]>,
    pub(crate) caches: Box<[PropCache]>,
    pub(crate) functions: Box<[Rc<Template>]>,
    pub(crate) scopes: Box<[Rc<Scope>]>,
    pub(crate) literals: Box<[Literal]>,
    pub(crate) templates: Box<[Rc<TaggedTemplate>]>,
    pub(crate) regexes: Box<[RegexLiteral]>,
    pub(crate) declarations: Box<[Declarations]>,
    pub(crate) errors: Box<[(ErrorKind, String)]>,
    /// Tramos vigilados por un `try`, del más interior al más exterior.
    pub(crate) handlers: Box<[Handler]>,
    /// En orden de instrucción.
    pub(crate) positions: Box<[Position]>,
    /// Registros que usa, incluidos `this` y los parámetros.
    pub(crate) registers: u16,
    pub(crate) params: u16,
    /// Si `arguments` está enlazado con los parámetros, el hueco del ámbito en el que está cada uno.
    pub(crate) mapped_params: Option<Box<[Option<u16>]>>,
    pub(crate) strict: bool,
    /// En una función que no es estricta, las instrucciones de las clases, que sí lo son: lo que hay en su `extends` y en las
    /// claves calculadas de sus miembros.
    pub(crate) strict_parts: Box<[Range<u32>]>,
    pub(crate) is_async: bool,
    pub(crate) is_generator: bool,
    /// Usa `arguments`, `...resto` o el constructor por defecto: hay que guardar los argumentos que sobren.
    pub(crate) needs_arguments: bool,
    /// El registro de la variable `...resto`, si tiene uno suyo. [`NO_REG`] si no.
    pub(crate) rest: Reg,
    /// Constructor de una clase con `extends`: `this` lo crea `super()`.
    pub(crate) is_derived: bool,
    pub(crate) source: Rc<Source>,
    /// Lo que ocupa.
    pub(crate) _memory: Reservation,
    /// Cuánto se usa, y su traducción a código máquina si compensa tenerla.
    pub(crate) native: NativeSlot,
}

impl Code {
    /// Verdadero si es estricta la instrucción en marcha. `pc` ya apunta a la siguiente.
    pub(crate) fn is_strict_at(&self, pc: usize) -> bool {
        self.strict || self.strict_parts.iter().any(|part| part.contains(&(pc.saturating_sub(1) as u32)))
    }

    /// No crea los objetos `arguments` ni los arrays de `...resto` que solo se usan para pasarle los argumentos a otra función: esas instrucciones saben
    /// hacerlo sin ellos. En una llamada, en vez de la lista va si son los de `...resto`.
    pub(crate) fn skip_unread_arguments(&mut self) {
        let is_mapped = self.mapped_params.as_ref().is_some_and(|slots| slots.iter().any(Option::is_some));
        for at in 0..self.ops.len() {
            let dst = match self.ops[at] {
                Op::MakeArguments { dst } if !is_mapped => dst,
                Op::MakeRest { dst } => dst,
                _ => continue,
            };
            let (mut is_spread, mut is_forwarded, mut is_used) = (false, false, false);
            for (pc, op) in self.ops.iter().enumerate() {
                match *op {
                    Op::SpreadLast { src, .. } if src == dst => is_spread = true,
                    Op::CallForward { list, .. } if list == dst => is_forwarded = true,
                    _ if pc == at => {}
                    op => {
                        reads(self, op, |first, count| is_used |= (first..first + count).contains(&dst));
                        // Con otro valor dentro, la variable ya no son los argumentos.
                        writes(self, pc, |w| is_used |= (w.first..w.first + w.count).contains(&dst));
                    }
                }
            }
            // `f.apply(x, arguments)` lo crea si `apply` no es la del lenguaje, y quien lo reciba puede cambiarlo: lo que se pase después tiene que ser eso.
            if is_used || is_spread && is_forwarded {
                continue;
            }
            let is_rest = matches!(self.ops[at], Op::MakeRest { .. });
            self.ops[at] = Op::LoadEmpty { dst };
            for op in &mut self.ops {
                if let Op::SpreadLast { dst: list, src } = *op
                    && src == dst
                {
                    *op = Op::LoadBool { dst: list, value: is_rest };
                }
            }
        }
    }

    /// Qué parte del fuente corresponde a la instrucción `pc`.
    pub(crate) fn position(&self, pc: usize) -> Option<&Position> {
        let after = self.positions.partition_point(|p| p.pc as usize <= pc);
        self.positions[..after].last()
    }
}

/// Tramo vigilado: si algo lanza entre `start` y `end`, se sigue en `target` con la excepción en `dst`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Handler {
    pub(crate) start: u32,
    pub(crate) end: u32,
    pub(crate) target: u32,
    pub(crate) dst: Reg,
    /// Profundidad del ámbito en el que estaba el `try`.
    pub(crate) env_depth: u32,
}

/// Lo que da cada vuelta de un bucle: no está escrito en el programa, pero los mensajes de V8 lo llaman `.for`.
pub(crate) const LOOP_VALUE: Span = Span { start: u32::MAX, end: 0 };
/// Lo que ha capturado un `catch`, que se llama `.catch`.
pub(crate) const CAUGHT_VALUE: Span = Span { start: u32::MAX, end: 1 };
/// Un argumento que tiene un valor por defecto.
pub(crate) const OPTIONAL_ARGUMENT: Span = Span { start: u32::MAX, end: 2 };
/// Una parte de otro patrón: se cuenta como si se leyera una propiedad.
pub(crate) const PATTERN_PART: Span = Span { start: u32::MAX, end: 3 };
/// El valor de `yield*`.
pub(crate) const DELEGATED_VALUE: Span = Span { start: u32::MAX, end: 4 };
/// Lo que se llama con algún `...` que no es el último argumento.
pub(crate) const SPREAD_CALL: Span = Span { start: u32::MAX, end: 6 };
/// Una expresión de la que V8 no dice nada, aunque esté en el programa.
pub(crate) const INTERMEDIATE_VALUE: Span = Span { start: u32::MAX, end: 5 };

/// Qué parte del fuente corresponde a una instrucción.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Position {
    pub(crate) pc: u32,
    /// Punto que señala la traza de la pila.
    pub(crate) at: u32,
    /// Expresión de la que se habla en el mensaje de error: en una llamada, la función.
    pub(crate) span: Span,
}

/// Clases de error que lanza el código compilado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ErrorKind {
    Type,
    Reference,
}

/// Claves de un objeto literal sencillo, y la forma que acaba teniendo.
pub(crate) struct Literal {
    pub(crate) keys: Box<[PropertyKey]>,
    /// Con el [`id`](crate::Realm::id) del mundo en el que se calculó: la forma también dice quién es el prototipo, y en otro mundo es otro.
    pub(crate) shape: RefCell<Option<(u32, Rc<Shape>)>>,
}

/// Textos de una plantilla etiquetada. Cada sitio del programa que tenga una es distinto, aunque los textos sean iguales.
pub(crate) struct TaggedTemplate {
    pub(crate) cooked: Vec<Option<JsString>>,
    pub(crate) raw: Vec<JsString>,
}

/// Variables que crea un guion o un `eval` en su entorno.
#[derive(Default)]
pub(crate) struct Declarations {
    /// Funciones del nivel superior: nombre y puesto en `functions`.
    pub(crate) functions: Vec<(PropertyKey, u32)>,
    pub(crate) vars: Vec<PropertyKey>,
    /// `let`, `const` y `class`; verdadero si es constante.
    pub(crate) lexicals: Vec<(PropertyKey, bool)>,
    /// Funciones dentro de bloques que además crean una variable si nada lo impide (anexo B).
    pub(crate) annex_b: Vec<PropertyKey>,
    /// Las crea un `eval`: se pueden borrar, y si es directo van a la función que lo llama.
    pub(crate) from_eval: bool,
}

/// Caché de un acceso a propiedad: recuerda qué forma tenía el objeto y dónde estaba la propiedad.
pub(crate) struct PropCache {
    pub(crate) key: PropertyKey,
    pub(crate) state: Cell<CacheState>,
    /// Al añadir una propiedad, la forma que queda.
    pub(crate) next: RefCell<Option<Rc<Shape>>>,
}

/// Forma que no tiene ningún objeto: la de una caché vacía.
pub(crate) const NO_SHAPE: u64 = u64::MAX;

/// Lo que recuerda una caché.
#[derive(Clone, Copy)]
pub(crate) struct CacheState {
    /// Número de la forma, o [`NO_SHAPE`].
    pub(crate) shape: u64,
    pub(crate) slot: u32,
    /// Cuántos prototipos hay que subir.
    pub(crate) hops: u8,
    pub(crate) kind: CacheKind,
    /// La última época (`Heap::proto_epoch`) en la que se sabe que valía. Solo importa si depende de los prototipos. En una variable
    /// [léxica](CacheKind::Lexical), el [`id`](crate::Realm::id) de su mundo.
    pub(crate) epoch: u64,
}

const _: () = assert!(size_of::<CacheState>() == 24);

/// Qué encontró el acceso que llenó una caché.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum CacheKind {
    /// Una propiedad del propio objeto. Si tiene funciones de acceso, `slot` lleva a ellas y no a un valor.
    Own,
    /// Una propiedad de un prototipo.
    Inherited,
    /// Un `let` o `const` global: `slot` es su puesto y no hace falta comparar nada.
    Lexical,
    /// Una propiedad que no existía: `next` es la forma que queda al añadirla.
    Add,
    /// Una propiedad que no existe ni en el objeto ni en sus prototipos.
    Absent,
    /// La función de acceso `length` de los arrays con tipo, la de siempre: se sabe lo que da sin llamarla.
    TypedLength,
}

impl PropCache {
    pub(crate) fn new(key: PropertyKey) -> PropCache {
        let empty = CacheState { shape: NO_SHAPE, slot: 0, hops: 0, epoch: 0, kind: CacheKind::Own };
        PropCache { key, state: Cell::new(empty), next: RefCell::new(None) }
    }
}

/// Función del programa antes de crear ningún objeto con ella. Se compila la primera vez que se llama: en una página
/// normal, la mayor parte del código que se descarga no llega a ejecutarse.
pub(crate) struct Template {
    pub(crate) name: JsString,
    pub(crate) length: u32,
    pub(crate) kind: ast::FunctionKind,
    pub(crate) is_async: bool,
    pub(crate) is_generator: bool,
    /// Texto que devuelve `toString()`.
    pub(crate) span: Span,
    pub(crate) source: Rc<Source>,
    /// Ámbitos que rodean a la función.
    pub(crate) scope: Option<Rc<Scope>>,
    /// De dónde sale su código. Nada cuando ya está compilada.
    pub(crate) tree: RefCell<Option<Tree>>,
    pub(crate) code: OnceCell<Rc<Code>>,
    /// La clase crea campos o métodos privados en sus instancias: el constructor tiene que llamar a la función que lo hace.
    pub(crate) has_fields: bool,
}

/// Lo que se guarda de una función hasta que se compila.
pub(crate) enum Tree {
    /// Su árbol, y lo que se sabe de las variables del programa en el que está.
    Whole { body: Body, analysis: Rc<Analysis>, _memory: TreeReservation },
    /// Nada más que su sitio en el texto: hay que analizarla otra vez.
    Released {
        place: FunctionPlace,
        /// Puede usar su propio nombre, y lo hace.
        names_itself: bool,
    },
}

impl Tree {
    /// El de una función escrita en el programa.
    pub(crate) fn of(function: &Rc<ast::Function>, analysis: &Rc<Analysis>) -> Tree {
        let length = (function.span.end - function.span.start) as usize;
        let _memory = TreeReservation::new(length * TREE_BYTES);
        Tree::Whole { body: Body::Function(function.clone()), analysis: analysis.clone(), _memory }
    }
}

/// De dónde sale el código de una función.
#[derive(Clone)]
pub(crate) enum Body {
    Function(Rc<ast::Function>),
    /// Constructor de una clase que no escribe ninguno. Verdadero si tiene `extends`.
    DefaultConstructor(bool),
    /// Función que crea los campos de una clase, los de las instancias o los estáticos.
    Fields(Rc<[Field]>),
}

/// Algo que hay que hacer con cada instancia, o con la clase si es estático.
pub(crate) enum Field {
    /// Campo: su clave y su valor inicial.
    Value(FieldKey, Option<Rc<ast::Function>>),
    /// Método privado: el nombre y la variable oculta de la clase donde está la función.
    PrivateMethod(MethodKind, ast::Name, ast::Name),
    /// `static { }`
    Block(Rc<ast::Function>),
}

/// Clave de un campo de clase.
pub(crate) enum FieldKey {
    Static(PropertyKey),
    /// Variable oculta de la clase donde se guardó la clave calculada.
    Computed(ast::Name),
    Private(ast::Name),
}

impl Template {
    /// Verdadero si se puede usar con `new`.
    pub(crate) fn is_constructor(&self) -> bool {
        use ast::FunctionKind::{Constructor, DerivedConstructor, Normal};
        match self.kind {
            Normal => !self.is_async && !self.is_generator,
            Constructor | DerivedConstructor => true,
            _ => false,
        }
    }

    pub(crate) fn is_class(&self) -> bool {
        matches!(self.kind, ast::FunctionKind::Constructor | ast::FunctionKind::DerivedConstructor)
    }

    pub(crate) fn is_strict(&self) -> bool {
        match (self.code.get(), &*self.tree.borrow()) {
            (Some(code), _) => code.strict,
            (None, Some(Tree::Whole { body: Body::Function(function), .. })) => function.strict,
            (None, Some(Tree::Released { place, .. })) => place.strict,
            (None, _) => true,
        }
    }

    /// Tiene un árbol y se puede volver a sacar del texto.
    pub(crate) fn is_releasable(&self) -> bool {
        matches!(&*self.tree.borrow(), Some(Tree::Whole { body: Body::Function(function), .. })
                if function.params_start != u32::MAX)
    }

    /// Suelta el árbol: si al final se llama, se analiza otra vez.
    pub(crate) fn release_tree(&self, heap: &Heap) {
        let mut tree = self.tree.borrow_mut();
        let Some(Tree::Whole { body: Body::Function(function), analysis, .. }) = &*tree else { return };
        let mut place = FunctionPlace::of(function);
        debug_assert_eq!(
            faro_js_syntax::parse_again(&self.source.text, self.source.is_module.get(), &place).ok().as_ref(),
            Some(function),
            "no se recuperaría el mismo árbol"
        );
        place.name = place.name.map(|name| heap.lasting_name(&name));
        let names_itself = analysis.names_itself(function);
        *tree = Some(Tree::Released { place, names_itself });
    }

    /// Verdadero si los objetos función tienen una propiedad `prototype`.
    pub(crate) fn has_prototype(&self) -> bool {
        self.is_constructor() || self.is_generator
    }
}
