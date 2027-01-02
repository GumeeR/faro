//! Módulos: qué son y cómo se consiguen los de los que dependen.
//!
//! El trabajo va en tres pasos, como en la norma: se carga el grafo entero (aquí), se enlazan las importaciones con las
//! exportaciones ([`link`]) y se ejecuta, primero lo que no depende de nadie ([`evaluate`]). Solo el primero espera al
//! anfitrión.

mod evaluate;
mod link;

use faro_base::hash::{HashMap, HashSet};
use faro_base::lifespan::short_lived;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use faro_js_syntax::parse_module;

use crate::builtins::{json, promise};
use crate::code::Source;
use crate::compiler::{self, BindingKind, Dependency, ModuleInfo, Scope, ScopeKind, ScopeVar};
use crate::env::{Env, Extra};
use crate::object::Object;
use crate::vm::new_slots;
use crate::{Context, JsResult, JsString, Realm, Trace, Tracer, Value};

/// Módulo cargado. Clonarlo da otra referencia al mismo.
///
/// Se consigue con [`Context::load_module`] o [`Context::load_module_source`].
#[derive(Clone)]
pub struct Module(Rc<ModuleInner>);

pub(crate) struct ModuleInner {
    url: String,
    body: Body,
    /// Sus variables. Existe desde el principio porque otros módulos pueden necesitar leerlas antes de que se ejecute.
    env: Env,
    /// Los módulos de los que depende, en el orden de `ModuleInfo::requests`. `None` si aún no se ha cargado.
    dependencies: RefCell<Vec<Option<Module>>>,
    namespace: RefCell<Option<Object>>,
    meta: RefCell<Option<Object>>,
    status: Cell<Status>,
    /// Orden en que se ha llegado a él y el menor de los que alcanza, para encontrar los ciclos (algoritmo de Tarjan).
    dfs: Cell<(u32, u32)>,
    /// Primer módulo del ciclo al que pertenece.
    cycle_root: RefCell<Option<Module>>,
    /// Con qué error ha terminado su ejecución.
    error: RefCell<Option<Value>>,
    /// Promesa de su ejecución, si alguien la ha pedido directamente.
    promise: RefCell<Option<Object>>,
    /// Puesto en el orden de los que esperan por un `await` de nivel superior; 0 si no espera.
    async_order: Cell<u32>,
    pending: Cell<usize>,
    waiting_parents: RefCell<Vec<Module>>,
}

enum Body {
    Script(Box<ModuleInfo>, Rc<Source>),
    /// Solo tiene una exportación, `default`, con un valor que ya se conoce.
    Json,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Status {
    Unlinked,
    Linking,
    Linked,
    Evaluating,
    /// Espera a que termine algún `await`, suyo o de los módulos de los que depende.
    EvaluatingAsync,
    Evaluated,
}

/// Clase de contenido que se pide con `with { type: … }`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum ModuleType {
    Script,
    Json,
}

type Loaded = Box<dyn FnOnce(&mut Context, JsResult<Module>)>;

/// Lo que se sabe de cada dirección.
enum Entry {
    Loading(Vec<Loaded>),
    Ready(Module),
    Failed(Value),
}

/// Los módulos de un mundo.
#[derive(Default)]
pub(crate) struct ModuleMap {
    entries: HashMap<(String, ModuleType), Entry>,
    /// Todos, también los que no tienen dirección propia. Es quien los comunica al recolector.
    all: Vec<Module>,
    /// Cuántos han llegado a esperar por un `await`.
    async_count: u32,
}

impl ModuleMap {
    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty() && self.all.is_empty()
    }
}

impl Trace for ModuleMap {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        for Module(module) in &self.all {
            tracer.env(&module.env);
            module.namespace.trace(tracer);
            module.meta.trace(tracer);
            module.error.trace(tracer);
            module.promise.trace(tracer);
        }
        for entry in self.entries.values() {
            if let Entry::Failed(error) = entry {
                error.trace(tracer);
            }
        }
    }
}

impl Drop for ModuleMap {
    // Los módulos se apuntan unos a otros con contadores que el recolector no ve.
    fn drop(&mut self) {
        for Module(module) in &self.all {
            module.cycle_root.take();
            module.waiting_parents.take();
            module.dependencies.take();
            // El anfitrión puede conservar alguno, pero ya no hay nada que ejecutar.
            module.status.set(Status::Evaluated);
        }
    }
}

/// Petición de un módulo al anfitrión.
///
/// Hay que contestarla con [`finish`](ModuleRequest::finish), en el momento o más tarde. Si se descarta sin contestar, quien
/// espera el módulo esperará para siempre.
pub struct ModuleRequest {
    url: String,
    kind: ModuleType,
    realm: Realm,
}

impl ModuleRequest {
    /// Dirección que hay que descargar: la que dio [`Host::resolve_module`](crate::Host::resolve_module).
    pub fn url(&self) -> &str {
        &self.url
    }

    /// Verdadero si se ha importado con `with { type: "json" }`. El anfitrión debe comprobar que el servidor dice lo mismo.
    pub fn is_json(&self) -> bool {
        self.kind == ModuleType::Json
    }

    /// Entrega el texto del módulo, o el error que deben recibir quienes lo importan.
    pub fn finish(self, ctx: &mut Context, source: JsResult<String>) {
        let ModuleRequest { url, kind, realm } = self;
        ctx.in_realm(&realm, |ctx| {
            let module = source.and_then(|text| match kind {
                ModuleType::Script => ctx.parse_module(&url, text, 1),
                ModuleType::Json => ctx.json_module(&url, &text),
            });
            let entry = match &module {
                Ok(module) => Entry::Ready(module.clone()),
                Err(error) => Entry::Failed(error.clone()),
            };
            let old = realm.inner().modules.borrow_mut().entries.insert((url, kind), entry);
            if let Some(Entry::Loading(waiting)) = old {
                waiting.into_iter().for_each(|loaded| loaded(ctx, module.clone()));
            }
        });
    }
}

impl Module {
    /// Su dirección.
    pub fn url(&self) -> &str {
        &self.0.url
    }

    fn ptr_eq(&self, other: &Module) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    fn info(&self) -> Option<&ModuleInfo> {
        match &self.0.body {
            Body::Script(info, _) => Some(info),
            Body::Json => None,
        }
    }

    fn requests(&self) -> &[Dependency] {
        self.info().map_or(&[], |info| &info.requests)
    }

    fn dependency(&self, index: usize) -> Module {
        self.0.dependencies.borrow()[index].clone().expect("solo se enlaza cuando se ha cargado el grafo entero")
    }

    fn dependencies(&self) -> Vec<Module> {
        (0..self.0.dependencies.borrow().len()).map(|index| self.dependency(index)).collect()
    }
}

/// Ejecuta un módulo cuando ya se tiene todo, y resuelve la promesa cuando acabe.
fn evaluate_into(ctx: &mut Context, promise: &Object, module: JsResult<Module>) {
    match module {
        Ok(module) => {
            let done = module.evaluate(ctx);
            promise::resolve(ctx, promise, Value::Object(done));
        }
        Err(error) => promise::reject(ctx, promise, error),
    }
}

/// Carga en marcha de un grafo.
struct Loading {
    root: Module,
    /// Módulos que faltan, contando el que se está mirando.
    pending: Cell<usize>,
    visited: RefCell<HashSet<*const ModuleInner>>,
    done: Cell<Option<Loaded>>,
}

impl Loading {
    fn finish(&self, ctx: &mut Context, result: JsResult<()>) {
        if let Some(done) = self.done.take() {
            done(ctx, result.map(|()| self.root.clone()));
        }
    }
}

/// Pide las dependencias de un módulo que forma parte de una carga.
fn visit(ctx: &mut Context, loading: &Rc<Loading>, module: &Module) {
    // Si el anfitrión contesta en el momento, una cadena de módulos gasta pila.
    if let Err(error) = ctx.check_native_stack() {
        return loading.finish(ctx, Err(error));
    }
    let is_new =
        module.0.status.get() == Status::Unlinked && loading.visited.borrow_mut().insert(Rc::as_ptr(&module.0));
    if is_new {
        let count = module.requests().len();
        loading.pending.set(loading.pending.get() + count);
        for index in 0..count {
            let known = module.0.dependencies.borrow()[index].clone();
            if let Some(dependency) = known {
                visit(ctx, loading, &dependency);
                continue;
            }
            let request = &module.requests()[index];
            let (loading, owner) = (loading.clone(), module.clone());
            let loaded: Loaded = Box::new(move |ctx, result| match result {
                Ok(dependency) => {
                    owner.0.dependencies.borrow_mut()[index] = Some(dependency.clone());
                    visit(ctx, &loading, &dependency);
                }
                Err(error) => loading.finish(ctx, Err(error)),
            });
            ctx.fetch(module.url(), &request.specifier, &request.attributes, loaded);
        }
    }
    loading.pending.set(loading.pending.get() - 1);
    if loading.pending.get() == 0 {
        loading.finish(ctx, Ok(()));
    }
}

impl Context {
    /// Compila un módulo y lo apunta en el mundo actual, sin mirar de qué depende.
    fn parse_module(&mut self, url: &str, text: String, first_line: u32) -> JsResult<Module> {
        let source = Source::at_line(url, text, first_line);
        source.is_module.set(true);
        self.check_source(source.text.len())?;
        let program =
            short_lived(|| parse_module(&source.text)).map_err(|error| self.syntax_failure(&source, &error))?;
        let heap = self.heap().clone();
        let env = compiler::Env { heap: &heap, stack_limit: self.stack_limit() };
        let info =
            compiler::compile_module(&env, &source, &program).map_err(|error| self.compile_error(&source, &error))?;
        let extra = Some(Extra::Imports(RefCell::default()));
        let env = Env::new(&heap, info.scope.clone(), None, new_slots(&info.scope), extra);
        Ok(self.register(url, Body::Script(Box::new(info), source), env))
    }

    fn json_module(&mut self, url: &str, text: &str) -> JsResult<Module> {
        let value = json::parse(self, &JsString::new(text))?;
        let env = self.single_env(value);
        Ok(self.register(url, Body::Json, env))
    }

    /// Un ámbito con una sola variable, ya inicializada.
    fn single_env(&self, value: Value) -> Env {
        let var = ScopeVar { name: "*default*".into(), kind: BindingKind::Const, starts_empty: false };
        let scope = Scope::new(None, ScopeKind::Module, vec![var], Vec::new());
        Env::new(self.heap(), scope, None, vec![value], None)
    }

    fn register(&mut self, url: &str, body: Body, env: Env) -> Module {
        let count = if let Body::Script(info, _) = &body { info.requests.len() } else { 0 };
        let module = Module(Rc::new(ModuleInner {
            url: url.to_owned(),
            body,
            env,
            dependencies: RefCell::new(vec![None; count]),
            namespace: RefCell::default(),
            meta: RefCell::default(),
            status: Cell::new(Status::Unlinked),
            dfs: Cell::default(),
            cycle_root: RefCell::default(),
            error: RefCell::default(),
            promise: RefCell::default(),
            async_order: Cell::default(),
            pending: Cell::default(),
            waiting_parents: RefCell::default(),
        }));
        self.current_realm().inner().modules.borrow_mut().all.push(module.clone());
        module
    }

    /// Consigue el módulo que alguien importa, sin sus dependencias.
    fn fetch(&mut self, referrer: &str, specifier: &JsString, attributes: &[(JsString, JsString)], loaded: Loaded) {
        let mut kind = ModuleType::Script;
        for (key, value) in attributes {
            if (key.to_std_string(), value.to_std_string()) != ("type".to_owned(), "json".to_owned()) {
                let error =
                    self.type_error(format!("Import attribute \"{key}\" with value \"{value}\" is not supported"));
                return loaded(self, Err(error));
            }
            kind = ModuleType::Json;
        }
        match self.host().resolve_module(self, &specifier.to_std_string(), Some(referrer)) {
            Ok(url) => self.fetch_url(url, kind, loaded),
            Err(error) => loaded(self, Err(error)),
        }
    }

    fn fetch_url(&mut self, url: String, kind: ModuleType, loaded: Loaded) {
        let realm = self.realm();
        let key = (url, kind);
        let known = match realm.inner().modules.borrow_mut().entries.get_mut(&key) {
            Some(Entry::Loading(waiting)) => return waiting.push(loaded),
            Some(Entry::Ready(module)) => Some(Ok(module.clone())),
            Some(Entry::Failed(error)) => Some(Err(error.clone())),
            None => None,
        };
        if let Some(known) = known {
            return loaded(self, known);
        }
        let url = key.0.clone();
        realm.inner().modules.borrow_mut().entries.insert(key, Entry::Loading(vec![loaded]));
        self.host().load_module(self, ModuleRequest { url, kind, realm });
    }

    fn load_graph(&mut self, module: Module, done: Loaded) {
        let loading = Rc::new(Loading {
            root: module.clone(),
            pending: Cell::new(1),
            visited: RefCell::default(),
            done: Cell::new(Some(done)),
        });
        visit(self, &loading, &module);
    }

    /// Consigue un módulo y todos aquellos de los que depende, sin ejecutarlos. `done` recibe el resultado, quizá antes de
    /// volver: depende de lo que tarde el anfitrión en dar cada uno.
    ///
    /// Un navegador lo usa con `<script type="module" src="…">`: el módulo se carga en paralelo y se ejecuta más tarde, con
    /// [`evaluate`](Module::evaluate), cuando le toca.
    pub fn load_module(&mut self, url: &str, done: impl FnOnce(&mut Context, JsResult<Module>) + 'static) {
        let loaded: Loaded = Box::new(move |ctx, result| match result {
            Ok(module) => ctx.load_graph(module, Box::new(done)),
            Err(error) => done(ctx, Err(error)),
        });
        self.fetch_url(url.to_owned(), ModuleType::Script, loaded);
    }

    /// Como [`load_module`](Context::load_module) cuando ya se tiene el código: el de un `<script type="module">` escrito en el
    /// propio documento. `url` es la del documento, y sirve para resolver lo que importe.
    pub fn load_module_source(
        &mut self,
        url: &str,
        source: &str,
        first_line: u32,
        done: impl FnOnce(&mut Context, JsResult<Module>) + 'static,
    ) {
        match self.parse_module(url, source.to_owned(), first_line) {
            Ok(module) => self.load_graph(module, Box::new(done)),
            Err(error) => done(self, Err(error)),
        }
    }

    /// Carga y ejecuta el módulo de una dirección, como `<script type="module" src="…">`. Devuelve una promesa que se cumple
    /// cuando termina.
    pub fn import_module(&mut self, url: &str) -> Object {
        let result = promise::new_pending(self);
        let promise = result.clone();
        self.load_module(url, move |ctx, module| evaluate_into(ctx, &promise, module));
        result
    }

    /// Carga y ejecuta un módulo a partir de su código. Devuelve una promesa que se cumple cuando termina.
    ///
    /// Si otro módulo importa `url`, se lo pedirá al anfitrión: este no cuenta, igual que en HTML no cuenta un
    /// `<script type="module">` escrito en el documento. Para uno que tenga su propia dirección,
    /// [`import_module`](Context::import_module).
    ///
    /// ```
    /// use faro_js::{Context, Host, JsResult, ModuleRequest};
    /// use std::rc::Rc;
    ///
    /// struct Library;
    /// impl Host for Library {
    ///     fn resolve_module(&self, _: &mut Context, specifier: &str, _: Option<&str>) -> JsResult<String> {
    ///         Ok(specifier.to_owned())
    ///     }
    ///     fn load_module(&self, ctx: &mut Context, request: ModuleRequest) {
    ///         request.finish(ctx, Ok("export let answer = await 42".to_owned()));
    ///     }
    /// }
    ///
    /// let mut ctx = Context::with_host(Rc::new(Library));
    /// ctx.eval_module("principal", "import { answer } from 'otro'; globalThis.result = answer");
    /// ctx.run_jobs();
    /// assert_eq!(ctx.eval("result").unwrap().as_number(), Some(42.0));
    /// ```
    pub fn eval_module(&mut self, url: &str, source: &str) -> Object {
        let result = promise::new_pending(self);
        let promise = result.clone();
        self.load_module_source(url, source, 1, move |ctx, module| evaluate_into(ctx, &promise, module));
        result
    }

    /// `import(specifier, options)`
    pub(crate) fn dynamic_import(&mut self, referrer: &Rc<Source>, specifier: &Value, options: &Value) -> Object {
        let result = promise::new_pending(self);
        let request = specifier.to_js_string(self).and_then(|specifier| {
            let attributes = self.import_attributes(options)?;
            Ok((specifier, attributes))
        });
        match request {
            Err(error) => promise::reject(self, &result, error),
            Ok((specifier, attributes)) => {
                let promise = result.clone();
                let loaded: Loaded = Box::new(move |ctx, module| match module {
                    Err(error) => promise::reject(ctx, &promise, error),
                    Ok(module) => {
                        ctx.load_graph(module, Box::new(move |ctx, module| finish_import(ctx, promise, module)))
                    }
                });
                self.fetch(&referrer.name.clone(), &specifier, &attributes, loaded);
            }
        }
        result
    }

    /// Los atributos de `import(x, { with: { type: "json" } })`.
    fn import_attributes(&mut self, options: &Value) -> JsResult<Vec<(JsString, JsString)>> {
        let options = match options {
            Value::Undefined => return Ok(Vec::new()),
            Value::Object(options) => options,
            _ => return Err(self.type_error("The second argument to import() must be an object")),
        };
        let attributes = match options.get(self, "with")? {
            Value::Undefined => return Ok(Vec::new()),
            Value::Object(attributes) => attributes,
            _ => return Err(self.type_error("The 'with' option must be an object")),
        };
        let mut list = Vec::new();
        for key in attributes.own_keys(self)? {
            let Some(name) = key.as_string() else { continue };
            if attributes.own_property(self, &key)?.is_none_or(|p| !p.attrs().is_enumerable()) {
                continue;
            }
            match attributes.get(self, &key)? {
                Value::String(value) => list.push((name, value)),
                _ => return Err(self.type_error("Import attribute value must be a string")),
            }
        }
        Ok(list)
    }

    /// `import.meta`
    pub(crate) fn import_meta(&mut self, source: &Rc<Source>) -> Object {
        let realm = self.realm();
        let module = realm
            .inner()
            .modules
            .borrow()
            .all
            .iter()
            .find(|module| matches!(&module.0.body, Body::Script(_, text) if Rc::ptr_eq(text, source)))
            .cloned();
        let known = module.as_ref().and_then(|module| module.0.meta.borrow().clone());
        if let Some(meta) = known {
            return meta;
        }
        let meta = self.new_object_with_proto(None);
        self.host().import_meta(self, &source.name.clone(), &meta);
        if let Some(module) = module {
            *module.0.meta.borrow_mut() = Some(meta.clone());
        }
        meta
    }
}

/// Último paso de `import()`: ejecuta el módulo y entrega su espacio de nombres.
fn finish_import(ctx: &mut Context, promise: Object, module: JsResult<Module>) {
    let module = match module {
        Ok(module) => module,
        Err(error) => return promise::reject(ctx, &promise, error),
    };
    let done = module.evaluate(ctx);
    promise::on_settled(ctx, &done, move |ctx, result| {
        match result.and_then(|_| module.namespace(ctx)) {
            Ok(namespace) => promise::fulfill(ctx, &promise, Value::Object(namespace)),
            Err(error) => promise::reject(ctx, &promise, error),
        }
        Ok(())
    });
}
