//! Análisis previo: qué variables declara cada ámbito y cuáles captura una función interior.
//!
//! Se recorre el programa una sola vez, antes de compilar nada, porque el compilador necesita saber al entrar en una
//! función si alguna de las que contiene va a usar sus variables: de eso depende que vivan en un registro o en un
//! [`Env`](crate::env::Env). También averigua qué variables se podrían usar antes de su declaración, para que las demás no
//! paguen la comprobación.
//!
//! Cada ámbito acumula los nombres que se mencionan en él. Al cerrarlo, los que declara se resuelven y los demás pasan al de
//! fuera; así no importa que una función o un `var` se usen antes de aparecer.

use faro_base::hash::{HashMap, HashSet};
use std::rc::Rc;

use faro_js_syntax::ast::*;
use faro_regex::Flags;

use super::class::MemberKey;
use super::declared::{
    field_key, is_direct_eval, lexical_names, params_have_expressions, pattern_names, private_method, private_name,
};
use super::scope::{BindingKind, hidden};
use super::{CompileError, Env, ProgramKind, Result};
use crate::JsString;
use crate::code::{Body, Field};

/// Resultado del análisis de un programa.
#[derive(Default)]
pub(crate) struct Analysis {
    scopes: HashMap<NodeKey, Vec<Binding>>,
    /// Funciones declaradas en un bloque que además crean una variable en la función (anexo B).
    hoisted: HashSet<usize>,
    /// En un guion o un `eval` no estricto, los nombres que declara con `var` en el entorno de fuera, sin repetir.
    pub(super) vars: Vec<Name>,
    /// Los que crean allí las funciones declaradas en bloques.
    pub(super) hoisted_names: Vec<Name>,
}

/// Variable de un módulo con lo que exporta como `default`, si no tiene nombre.
pub(super) const DEFAULT_EXPORT: &str = "*default*";

/// Identifica el nodo del árbol que abre un ámbito: su dirección, que no cambia mientras el árbol viva, y qué parte de él.
/// La parte hace falta porque un nodo y su primer campo pueden tener la misma dirección.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct NodeKey(usize, Part);

/// Qué ámbito abre un nodo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Part {
    Program,
    /// Parámetros de una función y, si no llevan expresiones, también las variables de su cuerpo.
    Params,
    /// Cuerpo de una función cuyos parámetros llevan expresiones.
    Body,
    Block,
    Switch,
    Loop,
    Catch,
    Class,
}

impl NodeKey {
    pub(crate) fn new<T>(node: &T, part: Part) -> NodeKey {
        NodeKey(std::ptr::from_ref(node) as usize, part)
    }
}

/// Variable de un ámbito.
#[derive(Debug, Clone)]
pub(crate) struct Binding {
    pub(crate) name: Name,
    pub(crate) kind: BindingKind,
    /// La usa una función interior, o podría hacerlo un `eval`: tiene que vivir en un `Env`.
    pub(crate) captured: bool,
    /// Se podría usar antes de inicializarla.
    pub(crate) needs_check: bool,
    /// Se le asigna algo en algún sitio además de su declaración.
    pub(crate) assigned: bool,
}

impl Analysis {
    /// Variables del ámbito que abre un nodo.
    pub(crate) fn bindings(&self, key: NodeKey) -> &[Binding] {
        self.scopes.get(&key).map_or(&[], Vec::as_slice)
    }

    /// Verdadero si una función declarada en un bloque también se copia a la variable de la función.
    pub(crate) fn is_hoisted(&self, function: &Rc<Function>) -> bool {
        self.hoisted.contains(&(Rc::as_ptr(function) as usize))
    }

    /// Verdadero si esa función menciona su propio nombre, que solo ve ella.
    pub(crate) fn names_itself(&self, function: &Function) -> bool {
        self.bindings(NodeKey::new(function, Part::Params)).iter().any(|b| b.kind == BindingKind::FunctionName)
    }

    /// Analiza una sola función. Lo que se sabe de sus variables depende de lo que lleva dentro y de nada más, así que sale lo mismo que con el
    /// programa entero.
    pub(crate) fn of_function(function: &Rc<Function>, names_itself: bool, env: &Env<'_>) -> Result<Analysis> {
        let mut resolver = Resolver {
            out: Analysis::default(),
            scopes: Vec::new(),
            seen_vars: HashSet::default(),
            env,
            problem: None,
        };
        resolver.function(function, names_itself);
        resolver.problem.map_or(Ok(resolver.out), Err)
    }

    /// Analiza las funciones que lleva dentro una que no está escrita en el programa.
    pub(crate) fn of_steps(body: &Body, env: &Env<'_>) -> Result<Analysis> {
        let mut out = Analysis::default();
        let Body::Fields(steps) = body else { return Ok(out) };
        for step in steps.iter() {
            if let Field::Value(_, Some(function)) | Field::Block(function) = step {
                let own = Analysis::of_function(function, false, env)?;
                out.scopes.extend(own.scopes);
                out.hoisted.extend(own.hoisted);
            }
        }
        Ok(out)
    }

    /// Analiza un programa. Con `eval`, las variables `var` del nivel superior son de quien llama, salvo en modo estricto.
    pub(crate) fn of(program: &Program, kind: ProgramKind, env: &Env<'_>) -> Result<Analysis> {
        let is_eval = kind != ProgramKind::Script;
        let mut resolver = Resolver {
            out: Analysis::default(),
            scopes: Vec::new(),
            seen_vars: HashSet::default(),
            env,
            problem: None,
        };
        let owns_vars = program.is_module || (is_eval && program.strict);
        resolver.open(NodeKey::new(program, Part::Program), OpenKind::Program { owns_vars });
        if program.is_module || is_eval {
            resolver.declare_lexicals(&program.body, true);
        }
        if !program.strict {
            // En un guion los `let` globales no son variables suyas, pero impiden igual que una función salga de su bloque.
            let mut blocked = HashSet::default();
            lexical_names(&program.body, &mut |name, _| {
                blocked.insert(name.clone());
            });
            resolver.top().blocked = blocked;
        }
        match program.body.first().map(|stmt| &stmt.kind) {
            Some(StmtKind::Expr(Expr { kind: ExprKind::Function(function), .. })) if kind == ProgramKind::Function => {
                resolver.function(function, false);
            }
            _ => resolver.statements(&program.body),
        }
        if program.is_module {
            resolver.share_exports(&program.body);
        }
        resolver.close();
        resolver.problem.map_or(Ok(resolver.out), Err)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum OpenKind {
    Program {
        owns_vars: bool,
    },
    /// Función que tiene su propio `this`.
    Function(FunctionKind),
    Arrow,
    /// Cuerpo de función con ámbito aparte.
    Body,
    Block,
    /// Los casos comparten ámbito, y se puede entrar en uno saltándose las declaraciones de los anteriores.
    Switch,
    With,
}

/// Ámbito que se está recorriendo.
struct Open {
    key: NodeKey,
    kind: OpenKind,
    bindings: Vec<Binding>,
    /// Desde qué punto del texto está inicializada cada variable.
    ready: Vec<u32>,
    names: HashMap<Name, usize>,
    refs: HashMap<Name, Reference>,
    has_eval: bool,
    /// Nombres que impiden que una función salga de su bloque sin ser variables de este ámbito.
    blocked: HashSet<Name>,
}

/// Cómo se menciona un nombre.
#[derive(Clone, Copy)]
struct Reference {
    /// Primera aparición.
    first: u32,
    captured: bool,
    assigned: bool,
}

struct Resolver<'a> {
    out: Analysis,
    scopes: Vec<Open>,
    seen_vars: HashSet<Name>,
    env: &'a Env<'a>,
    /// Lo primero que impide compilar el programa.
    problem: Option<CompileError>,
}

impl Resolver<'_> {
    fn open(&mut self, key: NodeKey, kind: OpenKind) {
        self.scopes.push(Open {
            key,
            kind,
            bindings: Vec::new(),
            ready: Vec::new(),
            names: HashMap::default(),
            refs: HashMap::default(),
            has_eval: false,
            blocked: HashSet::default(),
        });
    }

    fn top(&mut self) -> &mut Open {
        self.scopes.last_mut().expect("siempre hay un ámbito abierto")
    }

    fn close(&mut self) {
        let mut scope = self.scopes.pop().expect("cada cierre corresponde a una apertura");
        let is_function = matches!(scope.kind, OpenKind::Function(_) | OpenKind::Arrow);
        let hides_uses = is_function || scope.kind == OpenKind::With;
        for (name, reference) in std::mem::take(&mut scope.refs) {
            if let Some(&at) = scope.names.get(&name) {
                let binding = &mut scope.bindings[at];
                binding.captured |= reference.captured;
                binding.assigned |= reference.assigned;
                binding.needs_check |=
                    reference.first < scope.ready[at] || reference.captured || scope.kind == OpenKind::Switch;
                continue;
            }
            if matches!(scope.kind, OpenKind::Function(_)) && hidden::ALL.contains(&&*name) {
                continue;
            }
            if let Some(outer) = self.scopes.last_mut() {
                let captured = reference.captured || hides_uses;
                outer.mention(&name, Reference { captured, ..reference });
            }
        }
        if scope.has_eval {
            for binding in &mut scope.bindings {
                binding.captured = true;
                binding.assigned = true;
                binding.needs_check = true;
            }
            if let Some(outer) = self.scopes.last_mut() {
                outer.has_eval = true;
            }
        }
        for binding in &mut scope.bindings {
            binding.needs_check &= binding.kind.is_lexical() || binding.kind == BindingKind::Param;
            binding.needs_check |= binding.kind == BindingKind::DerivedThis;
        }
        if !scope.bindings.is_empty() {
            self.out.scopes.insert(scope.key, scope.bindings);
        }
    }

    /// Declara una variable en el ámbito actual. Repetirla no cambia nada: los casos prohibidos no llegan aquí.
    fn declare(&mut self, name: &Name, kind: BindingKind, ready: u32) {
        self.top().declare(name, kind, ready);
    }

    /// Declara una variable oculta que usará otra función.
    fn declare_captured(&mut self, name: &Name) {
        let scope = self.top();
        scope.declare(name, BindingKind::Hidden, 0);
        if let Some(&at) = scope.names.get(name) {
            scope.bindings[at].captured = true;
        }
    }

    /// Declara una variable `var`, que es de la función entera.
    fn declare_var(&mut self, name: &Name) {
        let Some(owner) = self.scopes.iter_mut().rev().find(|s| s.owns_vars()) else { return };
        if owner.kind != (OpenKind::Program { owns_vars: false }) {
            owner.declare(name, BindingKind::Var, 0);
        } else if self.seen_vars.insert(name.clone()) {
            self.out.vars.push(name.clone());
        }
    }

    fn mention(&mut self, name: &Name, at: u32, assigned: bool) {
        self.top().mention(name, Reference { first: at, captured: false, assigned });
    }

    fn mention_hidden(&mut self, name: &str, at: u32) {
        self.mention(&Name::from(name), at, false);
    }

    /// Declara lo que un bloque declara directamente. En el nivel superior de una función, las funciones son variables.
    fn declare_lexicals(&mut self, body: &[Stmt], is_top: bool) {
        for stmt in body {
            let stmt = match &stmt.kind {
                StmtKind::Export(export) => match &**export {
                    Export::Declaration(stmt) => stmt,
                    Export::DefaultDeclaration(stmt) => {
                        match &stmt.kind {
                            StmtKind::Function(f) if f.name.is_none() => {
                                self.declare(&Name::from(DEFAULT_EXPORT), BindingKind::Var, 0);
                            }
                            StmtKind::Class(c) if c.name.is_none() => {
                                self.declare(&Name::from(DEFAULT_EXPORT), BindingKind::Let, c.span.end);
                            }
                            _ => {}
                        }
                        stmt
                    }
                    Export::DefaultExpr(e) => {
                        self.declare(&Name::from(DEFAULT_EXPORT), BindingKind::Let, e.span.end);
                        continue;
                    }
                    _ => continue,
                },
                _ => stmt,
            };
            match &stmt.kind {
                StmtKind::Var(decl) if decl.kind != VarKind::Var => {
                    let kind = if decl.kind == VarKind::Const { BindingKind::Const } else { BindingKind::Let };
                    for (pattern, init) in &decl.items {
                        let ready = init.as_ref().map_or(pattern.span.end, |e| e.span.end);
                        pattern_names(pattern, &mut |name| self.top().declare(name, kind, ready));
                    }
                }
                StmtKind::Class(class) => {
                    if let Some(name) = &class.name {
                        self.declare(name, BindingKind::Class, class.span.end);
                    }
                }
                StmtKind::Function(function) => {
                    let owner = self.scopes.last().map(|s| s.kind);
                    if let Some(name) = &function.name
                        && owner != Some(OpenKind::Program { owns_vars: false })
                    {
                        self.declare(name, if is_top { BindingKind::Var } else { BindingKind::Function }, 0);
                    }
                }
                _ => {}
            }
        }
    }

    fn block(&mut self, body: &Vec<Stmt>) {
        self.open(NodeKey::new(body, Part::Block), OpenKind::Block);
        self.declare_lexicals(body, false);
        self.statements(body);
        self.close();
    }

    fn statements(&mut self, body: &[Stmt]) {
        body.iter().for_each(|stmt| self.stmt(stmt));
    }

    /// Verdadero si aún queda pila para seguir bajando.
    fn can_descend(&mut self) -> bool {
        if crate::context::stack_pointer() < self.env.stack_limit {
            self.problem = Some(CompileError::TooDeep);
        }
        self.problem.is_none()
    }

    fn stmt(&mut self, stmt: &Stmt) {
        if !self.can_descend() {
            return;
        }
        match &stmt.kind {
            StmtKind::Empty | StmtKind::Debugger | StmtKind::Break(_) | StmtKind::Continue(_) => {}
            // Los nombres importados son variables de otro módulo: los conoce el enlazador.
            StmtKind::Import(_) => {}
            StmtKind::Expr(e) | StmtKind::Throw(e) => self.expr(e),
            StmtKind::Var(decl) => self.var_decl(decl),
            StmtKind::Function(function) => {
                self.hoist(function);
                self.function(function, false);
            }
            StmtKind::Class(class) => self.class(class),
            StmtKind::Return(e) => self.maybe(e.as_ref()),
            StmtKind::If(test, yes, no) => {
                self.expr(test);
                self.branch(yes);
                no.iter().for_each(|no| self.branch(no));
            }
            StmtKind::For(node) => {
                self.open(NodeKey::new(&**node, Part::Loop), OpenKind::Block);
                match &node.init {
                    Some(ForInit::Var(decl)) => {
                        self.declare_decl(decl, None);
                        self.var_decl(decl);
                    }
                    Some(ForInit::Expr(e)) => self.expr(e),
                    None => {}
                }
                self.maybe(node.test.as_ref());
                self.maybe(node.update.as_ref());
                self.stmt(&node.body);
                self.close();
            }
            StmtKind::ForIn(node) | StmtKind::ForOf(node, _) => self.for_each(node),
            StmtKind::While(test, body) => {
                self.expr(test);
                self.stmt(body);
            }
            StmtKind::DoWhile(body, test) => {
                self.stmt(body);
                self.expr(test);
            }
            StmtKind::Block(body) => self.block(body),
            StmtKind::Try(node) => {
                self.block(&node.block);
                if let Some((param, body)) = &node.handler {
                    self.open(NodeKey::new(&**node, Part::Catch), OpenKind::Block);
                    if let Some(param) = param {
                        // Un `var` puede llamarse como el parámetro de `catch (e)`, pero no como los de `catch ({e})`.
                        let (kind, ready) = match &param.kind {
                            PatternKind::Ident(_) => (BindingKind::CatchParam, 0),
                            _ => (BindingKind::Let, param.span.end),
                        };
                        pattern_names(param, &mut |name| self.top().declare(name, kind, ready));
                        self.pattern(param, true);
                    }
                    self.block(body);
                    self.close();
                }
                node.finalizer.iter().for_each(|body| self.block(body));
            }
            StmtKind::Switch(value, cases) => {
                self.expr(value);
                self.open(NodeKey::new(cases, Part::Switch), OpenKind::Switch);
                cases.iter().for_each(|case| self.declare_lexicals(&case.body, false));
                for case in cases {
                    self.maybe(case.test.as_ref());
                    self.statements(&case.body);
                }
                self.close();
            }
            StmtKind::Labeled(_, body) => self.branch(body),
            StmtKind::With(object, body) => {
                self.expr(object);
                self.open(NodeKey::new(&**body, Part::Block), OpenKind::With);
                self.stmt(body);
                self.close();
            }
            StmtKind::Export(export) => match &**export {
                Export::Declaration(stmt) | Export::DefaultDeclaration(stmt) => self.stmt(stmt),
                Export::DefaultExpr(e) => self.expr(e),
                Export::Names(names) => names.iter().for_each(|(local, _)| self.mention(local, stmt.span.end, false)),
                Export::From(..) | Export::All(..) => {}
            },
        }
    }

    /// Cuerpo de un `if` o de una etiqueta: si es una declaración de función, tiene su propio bloque.
    fn branch(&mut self, stmt: &Stmt) {
        if let StmtKind::Function(function) = &stmt.kind {
            self.open(NodeKey::new(stmt, Part::Block), OpenKind::Block);
            if let Some(name) = &function.name {
                self.declare(name, BindingKind::Function, 0);
            }
            self.stmt(stmt);
            self.close();
        } else {
            self.stmt(stmt);
        }
    }

    /// Anexo B: en modo no estricto, una función declarada en un bloque también crea una variable en la función que lo
    /// contiene, si con un `var` en su lugar el programa seguiría siendo correcto.
    fn hoist(&mut self, function: &Rc<Function>) {
        let Some(name) = &function.name else { return };
        if function.strict || function.is_async || function.is_generator {
            return;
        }
        let Some(owner) = self.scopes.iter().rposition(Open::owns_vars) else { return };
        if owner == self.scopes.len() - 1 {
            return;
        }
        let blocks = &self.scopes[owner + 1..self.scopes.len() - 1];
        let conflicts = blocks
            .iter()
            .any(|scope| scope.names.get(name).is_some_and(|&at| scope.bindings[at].kind != BindingKind::CatchParam));
        let vars = &self.scopes[owner];
        let conflicts = conflicts
            || vars.blocked.contains(name)
            || vars.names.get(name).is_some_and(|&at| {
                let kind = vars.bindings[at].kind;
                kind.is_lexical() || kind == BindingKind::Param
            })
            // Los parámetros están en un ámbito aparte si llevan expresiones.
            || (vars.kind == OpenKind::Body && self.scopes[owner - 1].names.contains_key(name));
        if conflicts {
            return;
        }
        self.out.hoisted.insert(Rc::as_ptr(function) as usize);
        if vars.kind != (OpenKind::Program { owns_vars: false }) {
            self.declare_var(name);
        } else if !self.out.hoisted_names.contains(name) {
            self.out.hoisted_names.push(name.clone());
        }
    }

    /// Las variables que un módulo exporta, y sus funciones, tienen que vivir en un ámbito: otros módulos las leen
    /// directamente y pueden usarlas antes de que este se ejecute.
    fn share_exports(&mut self, body: &[Stmt]) {
        let mut shared = Vec::new();
        for stmt in body {
            match &stmt.kind {
                StmtKind::Function(function) => shared.extend(function.name.clone()),
                StmtKind::Export(export) => match &**export {
                    Export::Declaration(stmt) | Export::DefaultDeclaration(stmt) => {
                        shared.push(Name::from(DEFAULT_EXPORT));
                        match &stmt.kind {
                            StmtKind::Var(decl) => decl
                                .items
                                .iter()
                                .for_each(|(pattern, _)| pattern_names(pattern, &mut |name| shared.push(name.clone()))),
                            StmtKind::Function(function) => shared.extend(function.name.clone()),
                            StmtKind::Class(class) => shared.extend(class.name.clone()),
                            _ => {}
                        }
                    }
                    Export::DefaultExpr(_) => shared.push(Name::from(DEFAULT_EXPORT)),
                    Export::Names(names) => shared.extend(names.iter().map(|(local, _)| local.clone())),
                    Export::From(..) | Export::All(..) => {}
                },
                _ => {}
            }
        }
        let scope = self.top();
        for name in shared {
            if let Some(&at) = scope.names.get(&name) {
                scope.bindings[at].captured = true;
                scope.bindings[at].needs_check = true;
            }
        }
    }

    fn for_each(&mut self, node: &ForEach) {
        self.open(NodeKey::new(node, Part::Loop), OpenKind::Block);
        match &node.left {
            ForTarget::Var(kind, pattern, init) => {
                if *kind == VarKind::Var {
                    pattern_names(pattern, &mut |name| self.declare_var(name));
                } else {
                    let binding = if *kind == VarKind::Const { BindingKind::Const } else { BindingKind::Let };
                    // `for (const x of x)`: la segunda `x` es la nueva, y aún no tiene valor.
                    let ready = node.right.span.end;
                    pattern_names(pattern, &mut |name| self.top().declare(name, binding, ready));
                }
                self.maybe(init.as_ref());
                self.pattern(pattern, *kind != VarKind::Var);
            }
            ForTarget::Pattern(pattern) => self.pattern(pattern, false),
        }
        self.expr(&node.right);
        self.stmt(&node.body);
        self.close();
    }

    /// Declara lo que declara un `let`, `const` o `var` suelto.
    fn declare_decl(&mut self, decl: &VarDecl, ready: Option<u32>) {
        let kind = match decl.kind {
            VarKind::Var => return,
            VarKind::Let => BindingKind::Let,
            VarKind::Const => BindingKind::Const,
        };
        for (pattern, init) in &decl.items {
            let ready = ready.unwrap_or_else(|| init.as_ref().map_or(pattern.span.end, |e| e.span.end));
            pattern_names(pattern, &mut |name| self.top().declare(name, kind, ready));
        }
    }

    fn var_decl(&mut self, decl: &VarDecl) {
        for (pattern, init) in &decl.items {
            if decl.kind == VarKind::Var {
                pattern_names(pattern, &mut |name| self.declare_var(name));
            }
            self.maybe(init.as_ref());
            if decl.kind != VarKind::Var || init.is_some() {
                self.pattern(pattern, decl.kind != VarKind::Var);
            }
        }
    }

    /// Recorre un patrón. Si `declares`, sus nombres se están inicializando y no cuentan como menciones.
    fn pattern(&mut self, pattern: &Pattern, declares: bool) {
        match &pattern.kind {
            PatternKind::Ident(name) => {
                if !declares {
                    self.mention(name, pattern.span.start, true);
                }
            }
            PatternKind::Expr(e) => self.expr(e),
            PatternKind::Object(props, rest) => {
                for prop in props {
                    self.property_name(&prop.key);
                    self.pattern_item(&prop.item, declares);
                }
                rest.iter().for_each(|p| self.pattern(p, declares));
            }
            PatternKind::Array(items, rest) => {
                items.iter().flatten().for_each(|item| self.pattern_item(item, declares));
                rest.iter().for_each(|p| self.pattern(p, declares));
            }
        }
    }

    fn pattern_item(&mut self, item: &PatternItem, declares: bool) {
        self.maybe(item.default.as_ref());
        self.pattern(&item.target, declares);
    }

    fn property_name(&mut self, name: &PropertyName) {
        if let PropertyName::Computed(e) = name {
            self.expr(e);
        }
    }

    fn function(&mut self, function: &Rc<Function>, is_expression: bool) {
        let kind = match function.kind {
            FunctionKind::Arrow => OpenKind::Arrow,
            kind => OpenKind::Function(kind),
        };
        self.open(NodeKey::new(&**function, Part::Params), kind);
        let separate = params_have_expressions(function);
        for param in &function.params {
            let ready = param.default.as_ref().map_or(param.target.span.end, |e| e.span.end);
            let ready = if separate { ready } else { 0 };
            pattern_names(&param.target, &mut |name| self.top().declare(name, BindingKind::Param, ready));
        }
        if let Some(rest) = &function.rest {
            pattern_names(rest, &mut |name| self.top().declare(name, BindingKind::Param, 0));
        }
        function.params.iter().for_each(|param| self.pattern_item(param, true));
        function.rest.iter().for_each(|rest| self.pattern(rest, true));
        if separate {
            self.open(NodeKey::new(&**function, Part::Body), OpenKind::Body);
        }
        match &function.body {
            FunctionBody::Block(body) => {
                self.declare_lexicals(body, true);
                self.statements(body);
            }
            FunctionBody::Expr(e) => self.expr(e),
        }
        if separate {
            // Con ámbitos separados, esa variable es otra que empieza valiendo lo mismo.
            let redeclares = self.top().names.contains_key("arguments");
            self.close();
            if redeclares {
                self.mention_hidden("arguments", 0);
            }
        }
        self.declare_implicit(function, is_expression);
        self.close();
    }

    /// Declara lo que una función tiene sin escribirlo, si se usa: su nombre, `this`, `arguments`…
    fn declare_implicit(&mut self, function: &Function, is_expression: bool) {
        use FunctionKind::{Arrow, DerivedConstructor, FieldInit, Normal, StaticBlock};
        let kind = function.kind;
        let scope = self.top();
        let mut implicit = |name: &str, kind: BindingKind, always: bool| {
            if always || scope.has_eval || scope.refs.contains_key(name) {
                scope.declare(&Name::from(name), kind, 0);
            }
        };
        if kind != Arrow {
            if kind == DerivedConstructor {
                implicit(hidden::THIS, BindingKind::DerivedThis, true);
                implicit(hidden::CALLEE, BindingKind::Callee, true);
                implicit(hidden::NEW_TARGET, BindingKind::NewTarget, false);
            } else {
                implicit(hidden::THIS, BindingKind::This, false);
                implicit(hidden::NEW_TARGET, BindingKind::NewTarget, false);
            }
            if kind != Normal {
                implicit(hidden::HOME, BindingKind::Home, false);
            }
            if matches!(kind, FieldInit | StaticBlock) {
                implicit(hidden::NO_ARGUMENTS, BindingKind::Hidden, false);
            } else {
                implicit("arguments", BindingKind::Arguments, false);
            }
        }
        if is_expression && let Some(name) = &function.name {
            implicit(name, BindingKind::FunctionName, false);
        }
        // `var arguments;` no crea otra variable: sigue siendo la de siempre.
        if !matches!(kind, Arrow | FieldInit | StaticBlock)
            && let Some(&at) = scope.names.get("arguments")
            && scope.bindings[at].kind == BindingKind::Var
        {
            scope.bindings[at].kind = BindingKind::Arguments;
        }
    }

    fn class(&mut self, class: &Class) {
        self.open(NodeKey::new(class, Part::Class), OpenKind::Block);
        if let Some(name) = &class.name {
            self.declare(name, BindingKind::Const, class.span.end);
        }
        for (i, member) in class.members.iter().enumerate() {
            let key = member.kind.key();
            if let Some(PropertyName::Private(name)) = key {
                self.declare(&private_name(name), BindingKind::Private, 0);
            }
            // Lo que usará la función que crea los campos, que no está escrita en ninguna parte.
            match (&member.kind, key) {
                (ClassMemberKind::Field(..), Some(PropertyName::Computed(_))) => self.declare_captured(&field_key(i)),
                (ClassMemberKind::Field(..), Some(PropertyName::Private(name))) => {
                    self.declare_captured(&private_name(name));
                }
                (ClassMemberKind::StaticBlock(_) | ClassMemberKind::Field(..), _) => {}
                (_, Some(PropertyName::Private(name))) => {
                    self.declare_captured(&private_name(name));
                    self.declare_captured(&private_method(i));
                }
                _ => {}
            }
        }
        self.maybe(class.superclass.as_ref());
        class.constructor.iter().for_each(|f| self.function(f, false));
        for member in &class.members {
            member.kind.key().into_iter().for_each(|key| self.property_name(key));
            match &member.kind {
                ClassMemberKind::Method(_, f)
                | ClassMemberKind::Getter(_, f)
                | ClassMemberKind::Setter(_, f)
                | ClassMemberKind::Field(_, Some(f))
                | ClassMemberKind::StaticBlock(f) => self.function(f, false),
                ClassMemberKind::Field(_, None) => {}
            }
        }
        self.close();
    }

    fn maybe(&mut self, e: Option<&Expr>) {
        if let Some(e) = e {
            self.expr(e);
        }
    }

    fn elements(&mut self, items: &[Element]) {
        for item in items {
            match item {
                Element::Expr(e) | Element::Spread(e) => self.expr(e),
                Element::Hole => {}
            }
        }
    }

    fn expr(&mut self, e: &Expr) {
        if !self.can_descend() {
            return;
        }
        let at = e.span.start;
        match &e.kind {
            ExprKind::Null
            | ExprKind::Bool(_)
            | ExprKind::Number(_)
            | ExprKind::BigInt(_)
            | ExprKind::String(_)
            | ExprKind::ImportMeta => {}
            ExprKind::Regex(pattern, flags) => {
                // Una expresión incorrecta es un error del programa entero, aunque no se llegue a ella.
                let flags = Flags::parse(flags).unwrap_or_default();
                if let Err(message) = self.env.heap.compile_regex(&JsString::from_utf16(pattern), flags) {
                    self.problem.get_or_insert(CompileError::BadRegex(message, at));
                }
            }
            ExprKind::Template(template) => template.exprs.iter().for_each(|e| self.expr(e)),
            ExprKind::TaggedTemplate(tag, template) => {
                self.expr(tag);
                template.exprs.iter().for_each(|e| self.expr(e));
            }
            ExprKind::Ident(name) => self.mention(name, at, false),
            ExprKind::This => self.mention_hidden(hidden::THIS, at),
            ExprKind::Array(items) => self.elements(items),
            ExprKind::Object(props) => {
                for prop in props {
                    match prop {
                        Property::Value(key, value, _) => {
                            self.property_name(key);
                            self.expr(value);
                        }
                        Property::Method(key, f) | Property::Getter(key, f) | Property::Setter(key, f) => {
                            self.property_name(key);
                            self.function(f, false);
                        }
                        Property::Spread(e) => self.expr(e),
                    }
                }
            }
            ExprKind::Function(f) => self.function(f, true),
            ExprKind::Class(class) => self.class(class),
            ExprKind::Unary(_, a)
            | ExprKind::Chain(a)
            | ExprKind::Optional(a)
            | ExprKind::YieldStar(a)
            | ExprKind::Await(a)
            | ExprKind::Member(a, _) => self.expr(a),
            ExprKind::Update { target, .. } => self.assign_target(target),
            ExprKind::Binary(_, a, b) | ExprKind::Logical(_, a, b) | ExprKind::Index(a, b) => {
                self.expr(a);
                self.expr(b);
            }
            ExprKind::PrivateIn(name, object) => {
                self.mention(&private_name(name), at, false);
                self.expr(object);
            }
            ExprKind::PrivateMember(object, name) => {
                self.expr(object);
                self.mention(&private_name(name), at, false);
            }
            ExprKind::Assign(target, value) => {
                self.pattern(target, false);
                self.expr(value);
            }
            ExprKind::AssignOp(_, target, value) | ExprKind::AssignLogical(_, target, value) => {
                self.assign_target(target);
                self.expr(value);
            }
            ExprKind::Conditional(a, b, c) => {
                self.expr(a);
                self.expr(b);
                self.expr(c);
            }
            ExprKind::Call(callee, args) => {
                if is_direct_eval(callee) {
                    self.top().has_eval = true;
                    for name in hidden::ALL {
                        self.mention_hidden(name, at);
                    }
                    self.mention_hidden("arguments", at);
                }
                self.expr(callee);
                self.elements(args);
            }
            ExprKind::New(callee, args) => {
                self.expr(callee);
                self.elements(args);
            }
            ExprKind::SuperCall(args) => {
                self.elements(args);
                for name in [hidden::CALLEE, hidden::NEW_TARGET, hidden::THIS] {
                    self.mention_hidden(name, at);
                }
            }
            ExprKind::SuperMember(_) => {
                self.mention_hidden(hidden::HOME, at);
                self.mention_hidden(hidden::THIS, at);
            }
            ExprKind::SuperIndex(key) => {
                self.mention_hidden(hidden::HOME, at);
                self.mention_hidden(hidden::THIS, at);
                self.expr(key);
            }
            ExprKind::Sequence(items) => items.iter().for_each(|e| self.expr(e)),
            ExprKind::Yield(value) => self.maybe(value.as_deref()),
            ExprKind::NewTarget => self.mention_hidden(hidden::NEW_TARGET, at),
            ExprKind::ImportCall(source, options) => {
                self.expr(source);
                self.maybe(options.as_deref());
            }
        }
    }

    fn assign_target(&mut self, target: &Expr) {
        match &target.kind {
            ExprKind::Ident(name) => self.mention(name, target.span.start, true),
            _ => self.expr(target),
        }
    }
}

impl Open {
    /// Verdadero si los `var` que contiene son suyos.
    fn owns_vars(&self) -> bool {
        matches!(self.kind, OpenKind::Program { .. } | OpenKind::Function(_) | OpenKind::Arrow | OpenKind::Body)
    }

    fn declare(&mut self, name: &Name, kind: BindingKind, ready: u32) {
        if self.names.contains_key(name) {
            return;
        }
        self.names.insert(name.clone(), self.bindings.len());
        self.ready.push(ready);
        self.bindings.push(Binding { name: name.clone(), kind, captured: false, needs_check: false, assigned: false });
    }

    fn mention(&mut self, name: &Name, new: Reference) {
        self.refs
            .entry(name.clone())
            .and_modify(|old| {
                old.first = old.first.min(new.first);
                old.captured |= new.captured;
                old.assigned |= new.assigned;
            })
            .or_insert(new);
    }
}
