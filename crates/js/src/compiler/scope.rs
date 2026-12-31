//! Ámbitos vistos por el compilador: qué hay en cada hueco de los que existirán en ejecución.

use faro_base::hash::HashMap;
use std::cell::OnceCell;
use std::rc::Rc;

use faro_js_syntax::ast::Name;

/// Con más variables que estas, el ámbito se busca con una tabla.
const LINEAR: usize = 12;

/// Descripción de un [`Env`](crate::env::Env): el hueco `i` guarda `vars[i]`.
///
/// La cadena de `parent` es idéntica a la de los ámbitos en ejecución, y por eso el compilador puede decir «sube dos
/// niveles y toma el hueco 3».
pub(crate) struct Scope {
    pub(crate) parent: Option<Rc<Scope>>,
    /// Cuántos ámbitos hay desde fuera hasta este, incluido él.
    pub(crate) depth: u32,
    pub(crate) kind: ScopeKind,
    pub(crate) vars: Vec<ScopeVar>,
    /// En un módulo, los nombres importados: el puesto en esta lista es el que tienen en `Extra::Imports`.
    pub(crate) imports: Vec<Name>,
    index: OnceCell<HashMap<Name, u32>>,
}

/// Clase de ámbito.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScopeKind {
    /// Bloque, bucle, clase, `catch`…
    Block,
    /// Donde van las variables `var` de una función o de un `eval` estricto. Si `dynamic`, un `eval` puede añadirle otras.
    Function {
        dynamic: bool,
    },
    Module,
    With,
}

impl ScopeKind {
    /// Verdadero si un `eval` puede crear una variable que tape a una de esta clase. El nombre de una expresión de función es
    /// en realidad de un ámbito que rodea al de la función: aquí van juntos porque ninguna otra cosa puede distinguirlos.
    pub(crate) fn can_shadow(self, kind: BindingKind) -> bool {
        self == ScopeKind::Function { dynamic: true } && kind == BindingKind::FunctionName
    }
}

/// Variable de un ámbito.
#[derive(Debug, Clone)]
pub(crate) struct ScopeVar {
    pub(crate) name: Name,
    pub(crate) kind: BindingKind,
    /// Empieza sin inicializar: usarla antes de tiempo es un error.
    pub(crate) starts_empty: bool,
}

/// Clase de variable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BindingKind {
    Var,
    Param,
    /// Función declarada en un bloque.
    Function,
    Let,
    Const,
    Class,
    CatchParam,
    /// Nombre de una expresión de función dentro de ella: asignarle algo no hace nada, o falla en modo estricto.
    FunctionName,
    Arguments,
    /// `this` de una función normal. Las flechas que contiene lo capturan como si fuera una variable más.
    This,
    /// `this` de un constructor derivado, que no existe hasta que `super()` lo crea.
    DerivedThis,
    NewTarget,
    /// Objeto en el que está definido el método, para `super.x`.
    Home,
    /// La propia función, para `super()`.
    Callee,
    /// Nombre privado de una clase: la variable `#x` guarda el símbolo privado que se usa como clave.
    Private,
    /// Dato que el compilador guarda para sí.
    Hidden,
}

impl BindingKind {
    /// Falso si no se le puede dar otro valor.
    pub(crate) fn is_assignable(self) -> bool {
        !matches!(self, BindingKind::Const | BindingKind::FunctionName)
    }

    /// Verdadero si existe pero no se puede usar hasta que se ejecuta su declaración.
    pub(crate) fn is_lexical(self) -> bool {
        matches!(self, BindingKind::Let | BindingKind::Const | BindingKind::Class)
    }
}

/// Nombres de las variables que JavaScript no puede escribir. Ninguno es un identificador válido.
pub(crate) mod hidden {
    pub(crate) const THIS: &str = "this";
    pub(crate) const NEW_TARGET: &str = "new.target";
    pub(crate) const HOME: &str = "%home";
    pub(crate) const CALLEE: &str = "%callee";
    /// Señala, para un `eval`, que en los campos y los bloques estáticos de una clase no se puede escribir `arguments`.
    pub(crate) const NO_ARGUMENTS: &str = "%no-arguments";
    pub(crate) const ALL: [&str; 4] = [THIS, NEW_TARGET, HOME, CALLEE];
}

impl Scope {
    pub(crate) fn new(
        parent: Option<Rc<Scope>>,
        kind: ScopeKind,
        vars: Vec<ScopeVar>,
        imports: Vec<Name>,
    ) -> Rc<Scope> {
        let depth = parent.as_ref().map_or(0, |p| p.depth) + 1;
        Rc::new(Scope { parent, depth, kind, vars, imports, index: OnceCell::new() })
    }

    /// Hueco de una variable.
    pub(crate) fn find(&self, name: &str) -> Option<usize> {
        if self.vars.len() <= LINEAR {
            return self.vars.iter().position(|v| &*v.name == name);
        }
        let index = self.index.get_or_init(|| (0..).zip(&self.vars).map(|(i, v)| (v.name.clone(), i)).collect());
        index.get(name).map(|&i| i as usize)
    }

    /// Hueco de una variable que se pueda redeclarar con un `var` de un `eval`.
    pub(crate) fn find_var(&self, name: &str) -> Option<usize> {
        self.find(name).filter(|&slot| !self.kind.can_shadow(self.vars[slot].kind))
    }

    /// Verdadero si un nombre que se busque a través de este ámbito puede estar en sitios que el compilador no conoce.
    pub(crate) fn is_dynamic(&self) -> bool {
        matches!(self.kind, ScopeKind::With | ScopeKind::Function { dynamic: true })
    }

    /// Este ámbito y los que lo rodean, de dentro afuera.
    pub(crate) fn chain(self: &Rc<Scope>) -> impl Iterator<Item = &Rc<Scope>> {
        std::iter::successors(Some(self), |scope| scope.parent.as_ref())
    }
}
