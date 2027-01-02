//! De un texto a un programa en marcha: guiones, `eval` y `new Function`.

use std::rc::Rc;

use faro_base::lifespan::short_lived;
use faro_js_syntax::ast::{Name, Program};
use faro_js_syntax::{DynamicKind, ScriptOptions, SyntaxError, parse_function, parse_script};

use crate::code::{Origin, Source, TREE_BYTES};
use crate::compiler::{self, ProgramKind, Scope, ScopeKind, hidden};
use crate::env::{Env, Extra};
use crate::memory::TreeReservation;
use crate::object::Flags;
use crate::vm::Frame;
use crate::{Context, JsResult, JsString, Object, Value};

/// Guion que se va a ejecutar.
///
/// ```
/// use faro_js::{Context, Script};
///
/// let mut ctx = Context::new();
/// // Un `<script>` que empieza en la línea 12 de su documento.
/// let script = Script { source: "\nnoExiste()", name: "https://ejemplo.org/", first_line: 12 };
/// let error = ctx.run_script(&script).unwrap_err();
/// let place = ctx.error_location(&error).unwrap();
/// assert_eq!((place.name.as_str(), place.line, place.column), ("https://ejemplo.org/", 13, 1));
/// ```
#[derive(Debug, Clone, Copy)]
pub struct Script<'a> {
    /// El código.
    pub source: &'a str,
    /// De dónde ha salido: una ruta o una URL. Es lo que aparece en las trazas, y a partir de ella se resuelven sus
    /// `import()`.
    pub name: &'a str,
    /// Línea de ese documento en la que empieza, desde 1.
    pub first_line: u32,
}

/// Función que se crea a partir de textos, como las de los atributos `onclick` de HTML.
#[derive(Debug, Clone, Copy)]
pub struct HandlerSource<'a> {
    /// Nombre de la función.
    pub name: &'a str,
    /// Parámetros, separados por comas.
    pub params: &'a str,
    /// Cuerpo, sin las llaves.
    pub body: &'a str,
    /// De dónde ha salido.
    pub file: &'a str,
    /// Línea en la que empieza el cuerpo, desde 1.
    pub line: u32,
}

/// El texto de una cadena de JavaScript como código. Un sustituto suelto solo puede estar dentro de un literal, y allí su
/// escape significa lo mismo.
pub(crate) fn source_text(text: &JsString) -> String {
    let mut source = String::with_capacity(text.len());
    for point in text.view().code_points() {
        match char::from_u32(point) {
            Some(c) => source.push(c),
            None => source.push_str(&format!("\\u{point:04x}")),
        }
    }
    source
}

impl Context {
    /// Ejecuta un guion en el ámbito global y devuelve el valor de su última sentencia.
    ///
    /// Las microtareas que cree quedan pendientes hasta que se llame a [`run_jobs`](Context::run_jobs).
    ///
    /// ```
    /// use faro_js::Context;
    ///
    /// let mut ctx = Context::new();
    /// ctx.eval("const fib = n => n < 2 ? n : fib(n - 1) + fib(n - 2)").unwrap();
    /// assert_eq!(ctx.eval("fib(15)").unwrap().as_number(), Some(610.0));
    /// let error = ctx.eval("fib(").unwrap_err();
    /// assert_eq!(ctx.describe(&error), "SyntaxError: Unexpected end of input");
    /// ```
    ///
    /// # Errors
    ///
    /// La excepción que nadie haya capturado, o un `SyntaxError` si no se puede analizar.
    pub fn eval(&mut self, source: &str) -> JsResult {
        self.run_script(&Script { source, name: "<anonymous>", first_line: 1 })
    }

    /// Igual que [`eval`](Context::eval), diciendo de dónde sale el código.
    ///
    /// # Errors
    ///
    /// Los de [`eval`](Context::eval).
    pub fn run_script(&mut self, script: &Script<'_>) -> JsResult {
        let source = Source::at_line(script.name, script.source.to_owned(), script.first_line);
        let program = self.parse(&source, &ScriptOptions::default())?;
        self.run_program(&source, &program, ProgramKind::Script, None)
    }

    /// Como [`run_script`](Self::run_script), con un texto que está siempre en memoria y se va a ejecutar en varios mundos: solo se compila la primera vez. Es
    /// para lo que el anfitrión prepara igual en cada uno. Los campos privados de sus clases se ven también en los objetos que ha hecho otro mundo: en un
    /// navegador, un método de una ventana sirve para los objetos de las demás. Por eso, una clase escrita dentro de una función que se llame varias veces
    /// comparte los suyos con las otras veces.
    ///
    /// ```
    /// use faro_js::{Context, Script};
    ///
    /// let mut ctx = Context::new();
    /// let setup = Script { source: "globalThis.uno = 1", name: "preparación", first_line: 1 };
    /// ctx.run_shared(&setup).unwrap();
    /// let other = ctx.new_realm();
    /// ctx.in_realm(&other, |ctx| ctx.run_shared(&setup)).unwrap();
    /// let one = ctx.in_realm(&other, |ctx| ctx.eval("uno")).unwrap();
    /// assert_eq!(one.to_std_string(&mut ctx).unwrap(), "1");
    /// ```
    pub fn run_shared(&mut self, script: &Script<'static>) -> JsResult {
        let key = (script.source.as_ptr() as usize, script.source.len());
        if let Some(code) = self.shared.get(&key).cloned() {
            return self.run_frame(Frame::program(code, None));
        }
        let source = Source::at_line(script.name, script.source.to_owned(), script.first_line);
        source.is_shared.set(true);
        let program = self.parse(&source, &ScriptOptions::default())?;
        let heap = self.heap().clone();
        let code = compiler::compile_program(&self.compiler_env(&heap), &source, &program, ProgramKind::Script, None)
            .map_err(|error| self.compile_error(&source, &error))?;
        self.shared.insert(key, code.clone());
        self.run_frame(Frame::program(code, None))
    }

    /// Falla si no hay pila o memoria para analizar un texto de esa longitud, que ya tiene que estar apuntado.
    pub(crate) fn check_source(&mut self, length: usize) -> JsResult<()> {
        self.check_parser_stack(length)?;
        match self.reserve_memory(0) {
            Some(_) => Ok(()),
            None => Err(self.range_error("Source code is too large")),
        }
    }

    fn parse(&mut self, source: &Rc<Source>, options: &ScriptOptions) -> JsResult<Program> {
        self.check_source(source.text.len())?;
        short_lived(|| parse_script(&source.text, options)).map_err(|error| self.syntax_failure(source, &error))
    }

    /// El error de JavaScript que corresponde a uno del analizador.
    #[cold]
    pub(crate) fn syntax_failure(&mut self, source: &Rc<Source>, error: &SyntaxError) -> Value {
        if error.is_range_error() {
            return self.stack_overflow();
        }
        let value = self.syntax_error(error.message.clone());
        self.set_error_location(&value, source.clone(), error.span.start);
        value
    }

    fn compiler_env<'a>(&self, heap: &'a Rc<crate::gc::Heap>) -> compiler::Env<'a> {
        compiler::Env { heap, stack_limit: self.stack_limit() }
    }

    fn run_program(
        &mut self,
        source: &Rc<Source>,
        program: &Program,
        kind: ProgramKind,
        env: Option<&Env>,
    ) -> JsResult {
        let heap = self.heap().clone();
        let scope = env.map(|env| env.scope().clone());
        let code = compiler::compile_program(&self.compiler_env(&heap), source, program, kind, scope)
            .map_err(|error| self.compile_error(source, &error))?;
        self.run_frame(Frame::program(code, env.cloned()))
    }

    /// El punto del programa que está llamando a `eval`.
    fn origin(&self) -> Option<Origin> {
        let frame = self.frames.iter().rev().find(|frame| frame.code.is_some())?;
        let code = frame.code.as_ref()?;
        let at = code.position(frame.pc.saturating_sub(1) as usize).map_or(0, |position| position.at);
        let function = frame.function.as_ref().map(crate::describe::function_name).unwrap_or_else(JsString::empty);
        Some(Origin { source: code.source.clone(), at, function })
    }

    fn dynamic_source(&self, text: String) -> Rc<Source> {
        let origin = self.origin();
        let name = origin.as_ref().map_or_else(|| "<anonymous>".into(), |origin| origin.source.name.clone());
        Source::dynamic(text, name, origin)
    }

    /// Verdadero si es la función `eval` de siempre.
    pub(crate) fn is_eval(&self, function: &Value) -> bool {
        matches!(function, Value::Object(function) if *function == self.current_realm().intrinsics().eval)
    }

    /// `eval(texto)` escrito tal cual: ve las variables de quien lo llama.
    pub(crate) fn direct_eval(&mut self, value: &Value, env: Option<&Env>, strict: bool) -> JsResult {
        let Value::String(text) = value else { return Ok(value.clone()) };
        self.check_native_stack()?;
        let source = self.dynamic_source(source_text(text));
        let options = self.options_inside(env, strict);
        let program = self.parse(&source, &options)?;
        self.run_program(&source, &program, ProgramKind::Eval { direct: true }, env)
    }

    /// `eval` llamado de cualquier otra forma: solo ve las variables globales.
    pub(crate) fn indirect_eval(&mut self, value: &Value) -> JsResult {
        let Value::String(text) = value else { return Ok(value.clone()) };
        let source = self.dynamic_source(source_text(text));
        let program = self.parse(&source, &ScriptOptions::default())?;
        self.run_program(&source, &program, ProgramKind::Eval { direct: false }, None)
    }

    /// Qué se puede escribir en un `eval` directo, según lo que lo rodea.
    fn options_inside(&self, env: Option<&Env>, strict: bool) -> ScriptOptions {
        let mut options = ScriptOptions { strict, ..ScriptOptions::default() };
        let Some(env) = env else { return options };
        // Decide lo más cercano: una función normal dentro de un campo vuelve a tener su `arguments`.
        let mut forbids_arguments = None;
        for var in env.scope().chain().flat_map(|scope| &scope.vars) {
            match &*var.name {
                hidden::NO_ARGUMENTS => _ = forbids_arguments.get_or_insert(true),
                "arguments" => _ = forbids_arguments.get_or_insert(false),
                hidden::NEW_TARGET => options.allow_new_target = true,
                hidden::HOME => options.allow_super_property = true,
                hidden::CALLEE => options.allow_super_call = true,
                name => options.private_names.extend(name.strip_prefix('#').map(Name::from)),
            }
        }
        options.forbid_arguments = forbids_arguments == Some(true);
        options
    }

    /// `new Function(…params, body)` y sus variantes.
    pub(crate) fn dynamic_function(&mut self, kind: DynamicKind, args: &[Value]) -> JsResult<Object> {
        let mut texts = Vec::with_capacity(args.len());
        for arg in args {
            texts.push(source_text(&arg.to_js_string(self)?));
        }
        let length = texts.iter().map(String::len).sum();
        let _memory = TreeReservation::new(length * TREE_BYTES);
        self.check_source(length)?;
        let body = texts.pop().unwrap_or_default();
        let function = short_lived(|| parse_function(kind, "anonymous", &texts.join(","), &body));
        let source = match &function {
            Ok(function) => self.dynamic_source(function.source.clone()),
            Err(_) => self.dynamic_source(body),
        };
        let program = function.map_err(|error| self.syntax_failure(&source, &error))?.program;
        match self.run_program(&source, &program, ProgramKind::Function, None)? {
            Value::Object(function) => Ok(function),
            _ => Err(self.type_error("Function constructor did not produce a function")),
        }
    }

    /// Una función de la biblioteca escrita en JavaScript. `source` es la expresión que la crea.
    pub(crate) fn helper(&mut self, source: &'static str) -> JsResult<Object> {
        let realm = self.realm();
        if let Some(function) = realm.inner().helpers.borrow().get(source) {
            return Ok(function.clone());
        }
        let file = Source::at_line("<anonymous>", source.to_owned(), 1);
        let program = self.parse(&file, &ScriptOptions::default())?;
        match self.run_program(&file, &program, ProgramKind::Eval { direct: false }, None)? {
            Value::Object(function) => {
                function.set_flag(Flags::UNTRACED);
                realm.inner().helpers.borrow_mut().insert(source, function.clone());
                Ok(function)
            }
            _ => Err(self.type_error("Library helper did not produce a function")),
        }
    }

    /// Crea una función a partir de textos, con las propiedades de `scopes` a la vista como si fueran variables, igual que
    /// dentro de un `with`. El último objeto es el más cercano. Es lo que HTML pide para los atributos como `onclick`: ven
    /// las propiedades del elemento, de su formulario y del documento.
    ///
    /// ```
    /// use faro_js::{Context, HandlerSource, Value};
    ///
    /// let mut ctx = Context::new();
    /// let button = ctx.new_object();
    /// button.set(&mut ctx, "value", "Enviar").unwrap();
    /// let source = HandlerSource { name: "onclick", params: "event", body: "return value + event", file: "a.html", line: 3 };
    /// let handler = ctx.compile_handler(&source, &[button.clone()]).unwrap();
    /// let result = handler.call(&mut ctx, &Value::from(button), &[Value::from("!")]).unwrap();
    /// assert_eq!(result.to_std_string(&mut ctx).unwrap(), "Enviar!");
    /// ```
    ///
    /// # Errors
    ///
    /// Un `SyntaxError` si los textos no forman una función.
    pub fn compile_handler(&mut self, handler: &HandlerSource<'_>, scopes: &[Object]) -> JsResult<Object> {
        let HandlerSource { name, params, body, file, line } = *handler;
        let source =
            Source::at_line(file, format!("(function {name}({params}) {{\n{body}\n}})"), line.saturating_sub(1));
        self.check_source(source.text.len())?;
        // Cada texto tiene que ser correcto por su lado: un cuerpo no puede cerrar la función y abrir otra. El que analiza esto
        // tiene los mismos caracteres delante del cuerpo, así que los errores están en el mismo sitio.
        if let Err(error) = short_lived(|| parse_function(DynamicKind::Normal, name, params, body).map(drop)) {
            return Err(self.syntax_failure(&source, &error));
        }
        let program = self.parse(&source, &ScriptOptions::default())?;
        let mut env: Option<Env> = None;
        for object in scopes {
            let parent = env.as_ref().map(|env| env.scope().clone());
            let scope = Scope::new(parent, ScopeKind::With, Vec::new(), Vec::new());
            env = Some(Env::new(self.heap(), scope, env, Vec::new(), Some(Extra::With(object.clone()))));
        }
        match self.run_program(&source, &program, ProgramKind::Function, env.as_ref())? {
            Value::Object(function) => Ok(function),
            _ => Err(self.type_error("Handler source did not produce a function")),
        }
    }
}
