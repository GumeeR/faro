//! Árbol sintáctico de ECMAScript 2024.
//!
//! Es el contrato entre el analizador y el compilador a bytecode. Reglas que respetan los dos:
//!
//! - **No hay nodos para lo que no cambia el significado.** Los paréntesis desaparecen: `(a) = 1` da el mismo árbol que
//!   `a = 1`, y los que sí importan (`(a, b) => …`, `(a?.b).c`) ya están resueltos en la forma del árbol.
//! - **Lo que el analizador rechaza no se vuelve a comprobar.** Todos los errores tempranos de la norma (declaraciones
//!   repetidas, `break` fuera de un bucle, `yield` como nombre en modo estricto, etiquetas desconocidas, nombres
//!   privados sin declarar, destinos de asignación imposibles…) salen al analizar.
//! - **Los textos son UTF-16** cuando JavaScript puede observar sustitutos sueltos (cadenas y plantillas) y UTF-8 cuando
//!   no (nombres).
//! - Un [`Function`] va en un `Rc` porque el motor lo compila la primera vez que se llama, no al cargar el guion.

use std::rc::Rc;

/// Nombre ya sin escapes: `\u0061` es `a`. El analizador comparte la memoria de los nombres repetidos.
pub type Name = Rc<str>;
/// Contenido de una cadena, en unidades UTF-16.
pub type Text = Rc<[u16]>;

/// Trozo del fuente, en **bytes** del texto UTF-8 original.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Span {
    /// Primer byte.
    pub start: u32,
    /// Byte siguiente al último.
    pub end: u32,
}

/// Guion o módulo entero.
#[derive(Debug, Clone, PartialEq)]
pub struct Program {
    /// Sentencias, en orden. En un módulo pueden incluir `Import` y `Export`.
    pub body: Vec<Stmt>,
    /// Verdadero si es un módulo (y por tanto estricto y con `await` en el nivel superior).
    pub is_module: bool,
    /// Modo estricto: por ser módulo, por `"use strict"` o heredado por un `eval` directo.
    pub strict: bool,
    /// Contiene un `await` fuera de cualquier función.
    pub has_top_level_await: bool,
    /// Qué usa el código de nivel superior, sin contar las funciones normales que contiene.
    pub facts: Facts,
}

/// Sentencia.
#[derive(Debug, Clone, PartialEq)]
pub struct Stmt {
    /// Qué es.
    pub kind: StmtKind,
    /// Dónde está.
    pub span: Span,
}

/// Clases de sentencia y de declaración.
#[derive(Debug, Clone, PartialEq)]
pub enum StmtKind {
    /// `;`
    Empty,
    /// `debugger;`
    Debugger,
    /// Expresión suelta. Su valor es el resultado de `eval`.
    Expr(Expr),
    /// `var`, `let` o `const`.
    Var(VarDecl),
    /// Declaración de función. `Function::name` siempre está, salvo en `export default function () {}`.
    Function(Rc<Function>),
    /// Declaración de clase. `Class::name` siempre está, salvo en `export default class {}`.
    Class(Box<Class>),
    /// `return`
    Return(Option<Expr>),
    /// `if`
    If(Expr, Box<Stmt>, Option<Box<Stmt>>),
    /// `for (init; test; update) body`. Con `let`, cada vuelta tiene su copia de las variables.
    For(Box<For>),
    /// `for (left in right) body`
    ForIn(Box<ForEach>),
    /// `for (left of right) body` y `for await (…)`
    ForOf(Box<ForEach>, IsAwait),
    /// `while (test) body`
    While(Expr, Box<Stmt>),
    /// `do body while (test)`
    DoWhile(Box<Stmt>, Expr),
    /// `{ … }`, con su propio ámbito léxico.
    Block(Vec<Stmt>),
    /// `break`, con o sin etiqueta.
    Break(Option<Name>),
    /// `continue`, con o sin etiqueta.
    Continue(Option<Name>),
    /// `throw`
    Throw(Expr),
    /// `try`
    Try(Box<Try>),
    /// `switch`. Todos los casos comparten un ámbito léxico.
    Switch(Expr, Vec<Case>),
    /// `etiqueta: sentencia`
    Labeled(Name, Box<Stmt>),
    /// `with (objeto) sentencia`, solo en modo no estricto.
    With(Expr, Box<Stmt>),
    /// `import … from`, solo en módulos.
    Import(Import),
    /// `export`, solo en módulos.
    Export(Box<Export>),
}

/// Si un `for…of` es `for await`.
pub type IsAwait = bool;

/// Clase de declaración de variables.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VarKind {
    /// Con ámbito de función.
    Var,
    /// Con ámbito de bloque.
    Let,
    /// Con ámbito de bloque y sin reasignación.
    Const,
}

/// `var a = 1, {b} = c`
#[derive(Debug, Clone, PartialEq)]
pub struct VarDecl {
    /// Palabra clave.
    pub kind: VarKind,
    /// Destino y valor inicial de cada una.
    pub items: Vec<(Pattern, Option<Expr>)>,
}

/// Bucle `for` clásico.
#[derive(Debug, Clone, PartialEq)]
pub struct For {
    /// Antes de empezar.
    pub init: Option<ForInit>,
    /// Condición; si falta, siempre cierta.
    pub test: Option<Expr>,
    /// Después de cada vuelta.
    pub update: Option<Expr>,
    /// Cuerpo.
    pub body: Stmt,
}

/// Primera parte de un `for` clásico.
#[derive(Debug, Clone, PartialEq)]
pub enum ForInit {
    /// `for (let i = 0; …`
    Var(VarDecl),
    /// `for (i = 0; …`
    Expr(Expr),
}

/// Bucle `for…in` o `for…of`.
#[derive(Debug, Clone, PartialEq)]
pub struct ForEach {
    /// Dónde va cada elemento.
    pub left: ForTarget,
    /// Qué se recorre.
    pub right: Expr,
    /// Cuerpo.
    pub body: Stmt,
}

/// Destino de cada vuelta de un `for…in` o `for…of`.
#[derive(Debug, Clone, PartialEq)]
pub enum ForTarget {
    /// `for (const x of …`. El valor inicial solo aparece en `for (var x = 1 in o)`, que el anexo B permite.
    Var(VarKind, Pattern, Option<Expr>),
    /// `for (a.b of …`: asigna a algo que ya existe.
    Pattern(Pattern),
}

/// `try { } catch (e) { } finally { }`
#[derive(Debug, Clone, PartialEq)]
pub struct Try {
    /// Bloque vigilado.
    pub block: Vec<Stmt>,
    /// `catch`, con su parámetro si lo tiene.
    pub handler: Option<(Option<Pattern>, Vec<Stmt>)>,
    /// `finally`
    pub finalizer: Option<Vec<Stmt>>,
}

/// Rama de un `switch`.
#[derive(Debug, Clone, PartialEq)]
pub struct Case {
    /// Valor, o `None` en `default`.
    pub test: Option<Expr>,
    /// Sentencias.
    pub body: Vec<Stmt>,
}

/// `import a, {b as c}, * as d from "m" with {type: "json"}`
#[derive(Debug, Clone, PartialEq)]
pub struct Import {
    /// Nombres importados; vacío en `import "m"`.
    pub items: Vec<ImportItem>,
    /// Módulo.
    pub source: Text,
    /// Atributos de `with`.
    pub attributes: Vec<(Text, Text)>,
}

/// Un nombre de una importación.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportItem {
    /// Qué se importa.
    pub imported: ImportName,
    /// Cómo se llama aquí.
    pub local: Name,
}

/// Qué se importa de un módulo.
#[derive(Debug, Clone, PartialEq)]
pub enum ImportName {
    /// `import a from`
    Default,
    /// `import * as a from`
    Namespace,
    /// `import {a} from` o `import {"a b" as c} from`
    Named(Text),
}

/// Exportación de un módulo.
#[derive(Debug, Clone, PartialEq)]
pub enum Export {
    /// `export let a = 1`, `export function f() {}`, `export class C {}`. La sentencia es `Var`, `Function` o `Class`.
    Declaration(Stmt),
    /// `export default expresión`
    DefaultExpr(Expr),
    /// `export default function f() {}` o `export default class C {}`, con o sin nombre.
    DefaultDeclaration(Stmt),
    /// `export {a as b}`: nombre local y nombre exportado.
    Names(Vec<(Name, Text)>),
    /// `export {a as b} from "m"`: nombre en el otro módulo y nombre exportado.
    From(Vec<(Text, Text)>, Text, Vec<(Text, Text)>),
    /// `export * from "m"` y `export * as ns from "m"`.
    All(Option<Text>, Text, Vec<(Text, Text)>),
}

/// Expresión.
#[derive(Debug, Clone, PartialEq)]
pub struct Expr {
    /// Qué es.
    pub kind: ExprKind,
    /// Dónde está. Los errores en ejecución señalan aquí.
    pub span: Span,
}

/// Clases de expresión.
#[derive(Debug, Clone, PartialEq)]
pub enum ExprKind {
    /// `null`
    Null,
    /// `true` o `false`
    Bool(bool),
    /// Número
    Number(f64),
    /// Entero grande: sus cifras en base 10, sin separadores ni la `n`.
    BigInt(Name),
    /// Cadena
    String(Text),
    /// `/patrón/marcas`. El analizador solo comprueba dónde acaba y que las marcas valgan; el patrón lo valida quien lo
    /// compila, que también debe hacerlo **al cargar** el guion, porque un patrón incorrecto es un error temprano.
    Regex(Text, Name),
    /// `` `a${b}c` ``
    Template(Template),
    /// `` f`a${b}c` ``
    TaggedTemplate(Box<Expr>, Template),
    /// Variable
    Ident(Name),
    /// `this`
    This,
    /// `[a, , ...b]`
    Array(Vec<Element>),
    /// `{a, b: 1, [c]: 2, get d() {}, ...e}`
    Object(Vec<Property>),
    /// Función o función flecha.
    Function(Rc<Function>),
    /// Clase
    Class(Box<Class>),
    /// `-a`, `typeof a`, `delete a.b`…
    Unary(UnaryOp, Box<Expr>),
    /// `++a`, `a--`. El operando es `Ident` o un acceso a propiedad.
    Update {
        /// `++` (verdadero) o `--`.
        increment: bool,
        /// Antes del operando: el resultado es el valor nuevo.
        prefix: bool,
        /// Qué se modifica.
        target: Box<Expr>,
    },
    /// Operador que evalúa siempre sus dos operandos.
    Binary(BinaryOp, Box<Expr>, Box<Expr>),
    /// `#x in objeto`
    PrivateIn(Name, Box<Expr>),
    /// `&&`, `||`, `??`
    Logical(LogicalOp, Box<Expr>, Box<Expr>),
    /// `patrón = valor`. Para un destino sencillo, el patrón es `Ident` o `Expr`.
    Assign(Box<Pattern>, Box<Expr>),
    /// `a += b`. El destino es `Ident` o un acceso a propiedad.
    AssignOp(BinaryOp, Box<Expr>, Box<Expr>),
    /// `a ||= b`: solo evalúa y asigna si hace falta.
    AssignLogical(LogicalOp, Box<Expr>, Box<Expr>),
    /// `a ? b : c`
    Conditional(Box<Expr>, Box<Expr>, Box<Expr>),
    /// `f(a, ...b)`. Si `callee` es un acceso a propiedad, su objeto es el `this`. `eval(…)` directo es una llamada
    /// normal cuyo `callee` es `Ident("eval")`.
    Call(Box<Expr>, Vec<Element>),
    /// `new C(a)`
    New(Box<Expr>, Vec<Element>),
    /// `super(a)`
    SuperCall(Vec<Element>),
    /// `a.b`
    Member(Box<Expr>, Name),
    /// `a[b]`
    Index(Box<Expr>, Box<Expr>),
    /// `a.#b`
    PrivateMember(Box<Expr>, Name),
    /// `super.b`
    SuperMember(Name),
    /// `super[b]`
    SuperIndex(Box<Expr>),
    /// Cadena opcional entera, `a?.b.c(d)`: si algún eslabón [`Optional`](ExprKind::Optional) de dentro vale `null` o
    /// `undefined`, toda ella vale `undefined`.
    Chain(Box<Expr>),
    /// El objeto (o la función) que va delante de un `?.`. Solo aparece dentro de un `Chain`, en el lugar del objeto de un
    /// acceso o de una llamada: `a?.b` es `Chain(Member(Optional(a), "b"))` y `a.b?.(c)` es
    /// `Chain(Call(Optional(Member(a, "b")), [c]))`, que conserva `a` como `this`.
    Optional(Box<Expr>),
    /// `a, b, c`
    Sequence(Vec<Expr>),
    /// `yield a`
    Yield(Option<Box<Expr>>),
    /// `yield* a`
    YieldStar(Box<Expr>),
    /// `await a`
    Await(Box<Expr>),
    /// `new.target`
    NewTarget,
    /// `import.meta`
    ImportMeta,
    /// `import(a)` e `import(a, opciones)`
    ImportCall(Box<Expr>, Option<Box<Expr>>),
}

/// Elemento de una lista o argumento de una llamada.
#[derive(Debug, Clone, PartialEq)]
pub enum Element {
    /// Un valor.
    Expr(Expr),
    /// `...lista`
    Spread(Expr),
    /// El hueco de `[a, , b]`. No aparece en las llamadas.
    Hole,
}

/// Operador de un operando.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum UnaryOp {
    Neg,
    Plus,
    Not,
    BitNot,
    Typeof,
    Void,
    Delete,
}

/// Operador de dos operandos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Exp,
    Shl,
    Shr,
    /// `>>>`
    UShr,
    BitAnd,
    BitOr,
    BitXor,
    /// `==`
    Eq,
    /// `!=`
    Ne,
    /// `===`
    StrictEq,
    /// `!==`
    StrictNe,
    Lt,
    Le,
    Gt,
    Ge,
    In,
    InstanceOf,
}

/// Operador que puede no evaluar su segundo operando.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum LogicalOp {
    And,
    Or,
    /// `??`
    Nullish,
}

/// Plantilla. Hay siempre un trozo más que expresiones.
#[derive(Debug, Clone, PartialEq)]
pub struct Template {
    /// Trozos de texto.
    pub parts: Vec<TemplatePart>,
    /// Lo que va entre `${` y `}`.
    pub exprs: Vec<Expr>,
}

/// Trozo de texto de una plantilla.
#[derive(Debug, Clone, PartialEq)]
pub struct TemplatePart {
    /// Con los escapes resueltos. `None` si alguno es incorrecto, cosa que solo se permite en las etiquetadas.
    pub cooked: Option<Text>,
    /// Tal como está escrito, con los finales de línea normalizados.
    pub raw: Text,
}

/// Nombre de una propiedad.
#[derive(Debug, Clone, PartialEq)]
pub enum PropertyName {
    /// `{a: …}`
    Ident(Name),
    /// `{"a b": …}`
    String(Text),
    /// `{1.5: …}`
    Number(f64),
    /// `{1n: …}`: sus cifras en base 10.
    BigInt(Name),
    /// `{[expresión]: …}`
    Computed(Box<Expr>),
    /// `#a`, solo en las clases.
    Private(Name),
}

/// Propiedad de un objeto literal.
#[derive(Debug, Clone, PartialEq)]
pub enum Property {
    /// `clave: valor`, y también `{a}`, que es `a: a`. `{__proto__: v}` cambia el prototipo; `{__proto__}` y
    /// `{["__proto__"]: v}` no. El tercer campo dice si se escribió en forma abreviada.
    Value(PropertyName, Expr, IsShorthand),
    /// `clave() {}`
    Method(PropertyName, Rc<Function>),
    /// `get clave() {}`
    Getter(PropertyName, Rc<Function>),
    /// `set clave(v) {}`
    Setter(PropertyName, Rc<Function>),
    /// `...objeto`
    Spread(Expr),
}

/// Si una propiedad se escribió `{a}`.
pub type IsShorthand = bool;

/// Destino de una declaración, de un parámetro o de una asignación.
#[derive(Debug, Clone, PartialEq)]
pub struct Pattern {
    /// Qué es.
    pub kind: PatternKind,
    /// Dónde está.
    pub span: Span,
}

/// Clases de destino.
#[derive(Debug, Clone, PartialEq)]
pub enum PatternKind {
    /// Una variable.
    Ident(Name),
    /// Un acceso a propiedad (`Member`, `Index`, `PrivateMember`, `SuperMember` o `SuperIndex`). Solo en asignaciones.
    Expr(Box<Expr>),
    /// `{a, b: c = 1, ...d}`
    Object(Vec<PatternProperty>, Option<Box<Pattern>>),
    /// `[a, , b = 1, ...c]`. `None` es un hueco.
    Array(Vec<Option<PatternItem>>, Option<Box<Pattern>>),
}

/// Destino con valor por defecto: `a = 1`.
#[derive(Debug, Clone, PartialEq)]
pub struct PatternItem {
    /// Dónde va el valor.
    pub target: Pattern,
    /// Se evalúa solo si el valor es `undefined`.
    pub default: Option<Expr>,
}

/// Propiedad de un patrón de objeto.
#[derive(Debug, Clone, PartialEq)]
pub struct PatternProperty {
    /// Qué propiedad se lee.
    pub key: PropertyName,
    /// Dónde va.
    pub item: PatternItem,
}

/// Qué clase de función es. De ella dependen `this`, `super`, `new` y `arguments`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FunctionKind {
    /// `function`: tiene `prototype` y se puede usar con `new` (salvo que sea asíncrona o generadora).
    Normal,
    /// `=>`: toma `this`, `arguments`, `super` y `new.target` de fuera.
    Arrow,
    /// Método de un objeto o de una clase: tiene `super` y no admite `new`.
    Method,
    /// `get`
    Getter,
    /// `set`
    Setter,
    /// `constructor` de una clase sin `extends`.
    Constructor,
    /// `constructor` de una clase con `extends`: `this` no existe hasta llamar a `super()`.
    DerivedConstructor,
    /// Valor inicial de un campo de una clase. Sin parámetros; el cuerpo es una expresión y `this` es la instancia.
    FieldInit,
    /// `static { }`. Sin parámetros; `this` es la clase.
    StaticBlock,
}

/// Función de cualquier clase.
#[derive(Debug, Clone, PartialEq)]
pub struct Function {
    /// Nombre escrito. El que se deduce de `let f = () => {}` lo pone el compilador.
    pub name: Option<Name>,
    /// Qué clase de función es.
    pub kind: FunctionKind,
    /// `async`
    pub is_async: bool,
    /// `function*`
    pub is_generator: bool,
    /// Modo estricto, propio o heredado.
    pub strict: bool,
    /// Parámetros, sin contar el `...resto`.
    pub params: Vec<PatternItem>,
    /// `...resto`
    pub rest: Option<Pattern>,
    /// Cuerpo.
    pub body: FunctionBody,
    /// Qué usa.
    pub facts: Facts,
    /// Texto completo, el que devuelve `toString()`: en un método incluye su nombre y `static` no.
    pub span: Span,
    /// Dónde está el paréntesis de los parámetros. En una flecha, donde empieza `span`. En lo que no está escrito como una función, `u32::MAX`.
    pub params_start: u32,
}

impl Function {
    /// Verdadero si todos los parámetros son nombres sin valor por defecto ni desestructurar. Solo así `arguments` está
    /// enlazado con ellos en modo no estricto, y solo así comparten ámbito con el cuerpo.
    pub fn has_simple_params(&self) -> bool {
        self.rest.is_none()
            && self.params.iter().all(|p| p.default.is_none() && matches!(p.target.kind, PatternKind::Ident(_)))
    }

    /// El `length` de la función: parámetros anteriores al primero con valor por defecto.
    pub fn length(&self) -> usize {
        self.params.iter().take_while(|p| p.default.is_none()).count()
    }
}

/// Cuerpo de una función.
#[derive(Debug, Clone, PartialEq)]
pub enum FunctionBody {
    /// `{ … }`
    Block(Vec<Stmt>),
    /// `=> expresión` y los valores iniciales de los campos.
    Expr(Box<Expr>),
}

/// Lo que el analizador ha visto en una función **y en las flechas que contiene**, que toman estas cosas de ella. No
/// cuenta lo que hay en las demás funciones anidadas, salvo donde se dice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Facts {
    /// Menciona `this` (o `super`, que lo necesita).
    pub uses_this: bool,
    /// Menciona `arguments` como variable.
    pub uses_arguments: bool,
    /// Usa `super.x` o `super()`.
    pub uses_super: bool,
    /// Usa `new.target`.
    pub uses_new_target: bool,
    /// Llama directamente a `eval(…)`, que puede mencionar cualquier variable visible.
    pub has_direct_eval: bool,
    /// Alguna función anidada, de cualquier clase y a cualquier profundidad, llama directamente a `eval(…)`.
    pub inner_direct_eval: bool,
    /// Contiene una sentencia `with`.
    pub has_with: bool,
}

/// Clase.
#[derive(Debug, Clone, PartialEq)]
pub struct Class {
    /// Nombre escrito.
    pub name: Option<Name>,
    /// `extends`
    pub superclass: Option<Expr>,
    /// `constructor`, si está escrito.
    pub constructor: Option<Rc<Function>>,
    /// Lo demás, en orden.
    pub members: Vec<ClassMember>,
    /// Texto completo, el que devuelve `toString()`.
    pub span: Span,
}

/// Miembro de una clase.
#[derive(Debug, Clone, PartialEq)]
pub struct ClassMember {
    /// Va en la clase y no en las instancias.
    pub is_static: bool,
    /// Qué es.
    pub kind: ClassMemberKind,
}

/// Clases de miembro.
#[derive(Debug, Clone, PartialEq)]
pub enum ClassMemberKind {
    /// `m() {}`
    Method(PropertyName, Rc<Function>),
    /// `get x() {}`
    Getter(PropertyName, Rc<Function>),
    /// `set x(v) {}`
    Setter(PropertyName, Rc<Function>),
    /// `x = valor`. La función es de clase [`FieldInit`](FunctionKind::FieldInit).
    Field(PropertyName, Option<Rc<Function>>),
    /// `static { }`. La función es de clase [`StaticBlock`](FunctionKind::StaticBlock).
    StaticBlock(Rc<Function>),
}
