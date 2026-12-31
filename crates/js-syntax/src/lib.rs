//! Analizador léxico y sintáctico de ECMAScript 2024, con el anexo B y los atributos de importación.
//!
//! Convierte texto en el árbol de [`ast`] y rechaza todo lo que la norma llama *error temprano*, con el mensaje y el sitio que
//! darían V8 y Chromium. Quien recibe un [`Program`] no tiene que volver a comprobar nada, salvo el patrón de las
//! expresiones regulares.
//!
//! ```
//! use faro_js_syntax::ast::{ExprKind, StmtKind};
//! use faro_js_syntax::{ScriptOptions, parse_module, parse_script};
//!
//! let program = parse_script("let doble = x => x * 2; doble(21)", &ScriptOptions::default())?;
//! assert_eq!(program.body.len(), 2);
//! let StmtKind::Expr(call) = &program.body[1].kind else { panic!("es una llamada") };
//! assert!(matches!(call.kind, ExprKind::Call(..)));
//!
//! // `await` fuera de una función solo vale en un módulo.
//! let source = "const datos = await cargar()";
//! let error = parse_script(source, &ScriptOptions::default()).unwrap_err();
//! assert_eq!(error.message, "await is only valid in async functions and the top level bodies of modules");
//! assert_eq!((error.line, error.column), (1, 15));
//! assert!(parse_module(source)?.has_top_level_await);
//! # Ok::<(), faro_js_syntax::SyntaxError>(())
//! ```
//!
//! # Lo que el árbol no dice por sí solo
//!
//! - **Los nombres privados van sin almohadilla**: `this.#x` es `PrivateMember(_, "x")`. También en
//!   [`ScriptOptions::private_names`].
//! - **`(a?.b)()` conserva `a` como `this`**, y su árbol es una llamada cuyo `callee` es un `Chain`. Quien la compile tiene
//!   que mirar dentro.
//! - **`f() = 1` no es un error temprano**, ni `f()++` ni `for (f() of x)`: hay páginas antiguas que lo tienen y los
//!   navegadores solo fallan al llegar a él. Se traduce a un acceso cuya clave es una llamada que lanza el
//!   `ReferenceError`, después de llamar a `f`. En los patrones y con `&&=`, `||=` y `??=` sí es un error.
//! - **Menciona `arguments`** ([`Facts::uses_arguments`](ast::Facts)) quien lo usa y también quien lo declara.
//! - **Una función con `eval` directo no marca lo demás**: puede usar `this`, `arguments`, `super` o `new.target`, y hay que
//!   suponer que lo hace. Una flecha con `eval` marca `has_direct_eval` e `inner_direct_eval` en la función que la contiene.
//! - **El `extends` y las claves calculadas de una clase** son código de la función en la que está la clase.
//!
//! # Límites
//!
//! Un programa puede anidar 16 000 construcciones y encadenar 100 000 operadores o accesos en un mismo camino del árbol. Si se
//! pasa, el error cumple [`SyntaxError::is_range_error`]. Analizarlo, y liberar el árbol, necesita un hilo con 256 MB de
//! pila; quien lo recorra tiene que contar con lo mismo, o seguir en un bucle las cadenas `a + b + c…`, que crecen hacia la
//! izquierda. Un `BigInt` en hexadecimal, octal o binario admite 65 536 caracteres.
//!
//! # Lo que no hace
//!
//! - **No comprueba el patrón de las expresiones regulares**: solo dónde acaba y que las marcas valgan.
//! - **No conoce lo posterior a ECMAScript 2024**, aunque V8 ya lo tenga: `using`, `await using`, `import defer`,
//!   `import source` y los decoradores.
//! - **No imita tres descuidos de V8**, que acepta `super()++`, `new import(a).b` y un `return` en un bloque `static` que siga
//!   a un campo sin valor; ni un cuarto, que rechaza `static a = await` en un guion, donde `await` es un nombre cualquiera.
//! - **No calcula a qué variable se refiere cada nombre**: eso es cosa del compilador.

pub mod ast;
mod error;
mod lexer;
mod names;
mod parser;
mod scopes;
mod token;

use std::rc::Rc;

use ast::{Function, FunctionKind, Name, Program, Span};

pub use error::SyntaxError;

/// Lo que rodea a un guion. Con los valores por defecto es un `<script>` corriente o un `eval` indirecto; los demás
/// campos describen el sitio desde el que se llama a un `eval` directo.
#[derive(Debug, Clone, Default)]
pub struct ScriptOptions {
    /// Es estricto aunque no lo diga: quien llama a `eval` lo es.
    pub strict: bool,
    /// Permite `new.target`: `eval` se llama dentro de una función que no sea flecha (o de una flecha que esté dentro
    /// de una), de un campo de clase o de un bloque `static`.
    pub allow_new_target: bool,
    /// Permite `super.x`: `eval` se llama dentro de un método, un campo o un bloque `static`.
    pub allow_super_property: bool,
    /// Permite `super()`: `eval` se llama dentro del constructor de una clase con `extends`.
    pub allow_super_call: bool,
    /// Prohíbe mencionar `arguments`: `eval` se llama dentro del valor inicial de un campo o de un bloque `static`.
    pub forbid_arguments: bool,
    /// Nombres privados de las clases que rodean a `eval`, sin la almohadilla: con `x`, `eval("this.#x")` vale.
    pub private_names: Vec<Name>,
}

/// Qué función construye [`parse_function`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DynamicKind {
    /// `new Function(…)`
    Normal,
    /// El constructor de `function* () {}`.
    Generator,
    /// El constructor de `async function () {}`.
    Async,
    /// El constructor de `async function* () {}`.
    AsyncGenerator,
}

/// Función creada a partir de textos sueltos.
#[derive(Debug, Clone)]
pub struct DynamicFunction {
    /// Texto completo de la función. A él se refieren las posiciones del árbol, y es lo que devuelve `toString()`.
    pub source: String,
    /// Guion de una sola sentencia: la función, como expresión. Su valor al ejecutarlo es la función nueva.
    pub program: Program,
}

/// Lo que hay que recordar de una función para volver a analizarla sin el resto del programa.
#[derive(Debug, Clone, PartialEq)]
pub struct FunctionPlace {
    /// Su texto.
    pub span: Span,
    /// Como [`Function::params_start`].
    pub params_start: u32,
    /// Su nombre escrito.
    pub name: Option<Name>,
    /// Qué clase de función es.
    pub kind: FunctionKind,
    /// `async`
    pub is_async: bool,
    /// `function*`
    pub is_generator: bool,
    /// Modo estricto, propio o heredado.
    pub strict: bool,
}

impl FunctionPlace {
    /// El de una función que ya está analizada.
    pub fn of(function: &Function) -> FunctionPlace {
        let Function { span, params_start, kind, is_async, is_generator, strict, .. } = *function;
        FunctionPlace { span, params_start, name: function.name.clone(), kind, is_async, is_generator, strict }
    }
}

/// Analiza otra vez una función de un programa, sin el resto. Da el mismo árbol que la primera vez, con las mismas posiciones. Así quien ejecuta
/// un programa puede soltar los árboles de lo que no usa, que ocupan mucho más que el texto.
///
/// ```
/// use faro_js_syntax::ast::{ExprKind, StmtKind};
/// use faro_js_syntax::{FunctionPlace, ScriptOptions, parse_again, parse_script};
///
/// let source = "let a = 1; (function (b) { return a + b })";
/// let program = parse_script(source, &ScriptOptions::default()).unwrap();
/// let StmtKind::Expr(value) = &program.body[1].kind else { panic!() };
/// let ExprKind::Function(function) = &value.kind else { panic!() };
/// assert_eq!(parse_again(source, false, &FunctionPlace::of(function)).unwrap(), *function);
/// ```
///
/// # Errors
///
/// Si `source` no es el mismo texto en el que estaba.
pub fn parse_again(source: &str, is_module: bool, place: &FunctionPlace) -> Result<Rc<Function>, SyntaxError> {
    parser::parse_again(source, is_module, place)
}

/// Analiza un guion o el código de un `eval`.
///
/// # Errors
///
/// Si no es un guion válido o si anida demasiado.
pub fn parse_script(source: &str, options: &ScriptOptions) -> Result<Program, SyntaxError> {
    parser::parse_script(source, options)
}

/// Analiza un módulo.
///
/// # Errors
///
/// Si no es un módulo válido o si anida demasiado.
pub fn parse_module(source: &str) -> Result<Program, SyntaxError> {
    parser::parse_module(source)
}

/// Analiza `new Function(params, body)` y sus variantes. `params` son los parámetros ya unidos con comas, y `name` es
/// `anonymous` salvo en los atributos de HTML como `onclick`, donde es el nombre del atributo.
///
/// Los parámetros y el cuerpo tienen que ser válidos cada uno por su lado: `new Function("/*", "*/){")` es un error
/// aunque la unión de los dos textos no lo sea.
///
/// # Errors
///
/// Si alguno de los dos textos no es válido o si juntos no forman una función.
pub fn parse_function(kind: DynamicKind, name: &str, params: &str, body: &str) -> Result<DynamicFunction, SyntaxError> {
    parser::parse_function(kind, name, params, body)
}
