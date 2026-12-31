//! Quién ha declarado qué, para detectar las declaraciones repetidas.
//!
//! Solo se siguen las declaraciones, no los usos: resolver variables es cosa del compilador. La norma lo define con listas
//! de nombres (`LexicallyDeclaredNames`, `VarDeclaredNames`…) que se calculan recorriendo el árbol; aquí se comprueba
//! sobre la marcha y en tiempo constante por declaración, con dos datos por nombre:
//!
//! - la pila de declaraciones **léxicas** visibles (`let`, `const`, `class`, parámetros…), encadenadas de dentro afuera;
//! - el último `var` de la función en curso. Un `var` atraviesa los bloques hasta la función, de modo que choca con
//!   cualquier declaración léxica por la que pase; y un `let` posterior choca con él si el `var` se escribió dentro del
//!   mismo bloque.

use crate::names::NameId;

/// Cómo se declara un nombre léxico.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Lexical {
    /// `let`, `const`, `class`, `import`, o una función dentro de un bloque.
    Plain,
    /// Función corriente dentro de un bloque en modo no estricto, donde el anexo B permite repetirla.
    SloppyFunction,
    /// Parámetro de una función. No impide un `var` con su nombre, pero sí un `let`.
    Param,
    /// Parámetro sencillo de `catch`, que el anexo B trata igual.
    CatchParam,
}

/// Declaración léxica visible.
struct Declaration {
    name: NameId,
    kind: Lexical,
    /// Un `var` con este nombre chocaría con ella o con alguna de las que tapa en la misma función. Se calcula al declararla
    /// para no recorrerlas en cada `var`: puede haber miles de `catch (e)` anidados.
    blocks_var: bool,
    /// Posición de su ámbito en la pila.
    scope: u32,
    /// Declaración del mismo nombre que esta tapa, más uno.
    shadowed: u32,
}

/// Un ámbito abierto.
struct Scope {
    /// Declaraciones que había al abrirlo.
    declarations: u32,
    /// Hora de apertura.
    opened: u32,
}

/// Una función abierta (o el guion entero).
struct Function {
    /// Posición de su ámbito más externo.
    scope: u32,
    /// Hora de apertura, que la identifica.
    opened: u32,
    /// `var` de otras funciones que había que recordar al abrirla.
    saved: u32,
}

/// Último `var` de un nombre.
#[derive(Clone, Copy, Default)]
struct LastVar {
    /// Función a la que pertenece.
    function: u32,
    /// Hora en que se declaró; 0 si no hay ninguno.
    declared: u32,
    /// Dónde está escrito.
    at: u32,
}

#[derive(Clone, Copy, Default)]
struct NameState {
    /// Su declaración léxica más interna, más uno; 0 si no tiene.
    lexical: u32,
    var: LastVar,
}

/// Por qué no se puede declarar un nombre.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Conflict {
    /// Ya está declarado, y el error es de la declaración nueva.
    Here,
    /// Ya está declarado por el `var` que empieza en este byte, que es el que sobra.
    EarlierVar(u32),
}

#[derive(Default)]
pub(crate) struct Scopes {
    names: Vec<NameState>,
    declarations: Vec<Declaration>,
    scopes: Vec<Scope>,
    functions: Vec<Function>,
    saved: Vec<(NameId, LastVar)>,
    /// Avanza con cada ámbito y con cada `var`: compara qué se escribió antes.
    clock: u32,
}

impl Scopes {
    fn tick(&mut self) -> u32 {
        self.clock += 1;
        self.clock
    }

    pub(crate) fn enter_block(&mut self) {
        let opened = self.tick();
        self.scopes.push(Scope { declarations: self.declarations.len() as u32, opened });
    }

    pub(crate) fn leave_block(&mut self) {
        let Some(scope) = self.scopes.pop() else { return };
        while self.declarations.len() > scope.declarations as usize {
            if let Some(gone) = self.declarations.pop() {
                self.names[gone.name.index()].lexical = gone.shadowed;
            }
        }
    }

    pub(crate) fn enter_function(&mut self) {
        self.enter_block();
        let (scope, saved) = (self.scopes.len() as u32 - 1, self.saved.len() as u32);
        self.functions.push(Function { scope, opened: self.clock, saved });
    }

    pub(crate) fn leave_function(&mut self) {
        self.leave_block();
        let Some(function) = self.functions.pop() else { return };
        while self.saved.len() > function.saved as usize {
            if let Some((name, var)) = self.saved.pop() {
                self.names[name.index()].var = var;
            }
        }
    }

    fn state(&mut self, name: NameId) -> &mut NameState {
        if name.index() >= self.names.len() {
            self.names.resize((name.index() + 1).next_power_of_two(), NameState::default());
        }
        &mut self.names[name.index()]
    }

    /// Ámbito y función en curso.
    fn current(&self) -> (u32, &Function) {
        let function = self.functions.last().expect("el guion entero cuenta como una función y siempre está abierto");
        (self.scopes.len() as u32 - 1, function)
    }

    /// Verdadero si el ámbito en curso es el más externo de la función: ahí las funciones se declaran como un `var`.
    pub(crate) fn is_function_top(&self) -> bool {
        let (scope, function) = self.current();
        scope == function.scope
    }

    /// Declara un nombre en el ámbito en curso.
    pub(crate) fn declare_lexical(&mut self, name: NameId, kind: Lexical) -> Result<(), Conflict> {
        let state = *self.state(name);
        let (scope, function) = self.current();
        let first_scope = function.scope;
        let is_top = scope == first_scope;
        if let Some(previous) = self.previous(state.lexical)
            && previous.scope == scope
            && (previous.kind, kind) != (Lexical::SloppyFunction, Lexical::SloppyFunction)
        {
            return Err(Conflict::Here);
        }
        if state.var.function == function.opened && state.var.declared > self.scopes[scope as usize].opened {
            return Err(if is_top { Conflict::Here } else { Conflict::EarlierVar(state.var.at) });
        }
        let blocks_var = matches!(kind, Lexical::Plain | Lexical::SloppyFunction)
            || self
                .previous(state.lexical)
                .is_some_and(|shadowed| shadowed.scope >= first_scope && shadowed.blocks_var);
        self.declarations.push(Declaration { name, kind, blocks_var, scope, shadowed: state.lexical });
        self.names[name.index()].lexical = self.declarations.len() as u32;
        Ok(())
    }

    /// Declara un `var` escrito en el byte `at`.
    pub(crate) fn declare_var(&mut self, name: NameId, at: u32) -> Result<(), Conflict> {
        let state = *self.state(name);
        let (_, function) = self.current();
        let (first_scope, function) = (function.scope, function.opened);
        if self.previous(state.lexical).is_some_and(|visible| visible.scope >= first_scope && visible.blocks_var) {
            return Err(Conflict::Here);
        }
        if state.var.function != function {
            self.saved.push((name, state.var));
        }
        let declared = self.tick();
        self.names[name.index()].var = LastVar { function, declared, at };
        Ok(())
    }

    fn previous(&self, link: u32) -> Option<&Declaration> {
        self.declarations.get((link as usize).wrapping_sub(1))
    }

    /// Verdadero si la función en curso declara el nombre en su ámbito más externo o con un `var`. Solo se usa al acabar
    /// un módulo, cuando no queda ningún otro ámbito abierto.
    pub(crate) fn is_declared_at_top(&self, name: NameId) -> bool {
        self.names.get(name.index()).is_some_and(|state| state.lexical != 0 || state.var.declared != 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::names::Names;

    fn names() -> (NameId, NameId) {
        let mut names = Names::new();
        (names.intern("a"), names.intern("b"))
    }

    #[test]
    fn let_y_var_en_bloques() {
        let (a, b) = names();
        let mut scopes = Scopes::default();
        scopes.enter_function();
        assert_eq!(scopes.declare_lexical(a, Lexical::Plain), Ok(()));
        assert_eq!(scopes.declare_lexical(a, Lexical::Plain), Err(Conflict::Here));
        assert_eq!(scopes.declare_var(b, 1), Ok(()));
        assert_eq!(scopes.declare_var(b, 2), Ok(()));
        assert_eq!(scopes.declare_lexical(b, Lexical::Plain), Err(Conflict::Here));
        scopes.enter_block();
        assert_eq!(scopes.declare_lexical(a, Lexical::Plain), Ok(()), "un bloque puede tapar");
        assert_eq!(scopes.declare_lexical(b, Lexical::Plain), Ok(()), "el var es de fuera del bloque");
        scopes.enter_block();
        assert_eq!(scopes.declare_var(b, 3), Err(Conflict::Here), "atraviesa el bloque de fuera");
        scopes.leave_block();
        scopes.leave_block();
        scopes.enter_block();
        scopes.enter_block();
        assert_eq!(scopes.declare_var(b, 7), Ok(()));
        scopes.leave_block();
        assert_eq!(scopes.declare_lexical(b, Lexical::Plain), Err(Conflict::EarlierVar(7)));
        scopes.leave_block();
    }

    #[test]
    fn cada_funcion_tiene_sus_var() {
        let (a, _) = names();
        let mut scopes = Scopes::default();
        scopes.enter_function();
        assert_eq!(scopes.declare_var(a, 1), Ok(()));
        scopes.enter_function();
        assert_eq!(scopes.declare_lexical(a, Lexical::Param), Ok(()));
        assert_eq!(scopes.declare_var(a, 2), Ok(()), "un parámetro no estorba a un var");
        assert_eq!(scopes.declare_lexical(a, Lexical::Plain), Err(Conflict::Here));
        scopes.leave_function();
        assert_eq!(scopes.declare_lexical(a, Lexical::Plain), Err(Conflict::Here), "sigue el var de fuera");
    }

    #[test]
    fn anexo_b() {
        let (a, _) = names();
        let mut scopes = Scopes::default();
        scopes.enter_function();
        scopes.enter_block();
        assert_eq!(scopes.declare_lexical(a, Lexical::SloppyFunction), Ok(()));
        assert_eq!(scopes.declare_lexical(a, Lexical::SloppyFunction), Ok(()));
        assert_eq!(scopes.declare_lexical(a, Lexical::Plain), Err(Conflict::Here));
        scopes.leave_block();
        scopes.enter_block();
        assert_eq!(scopes.declare_lexical(a, Lexical::CatchParam), Ok(()));
        assert_eq!(scopes.declare_var(a, 9), Ok(()));
        scopes.leave_block();
    }

    #[test]
    fn el_parametro_de_un_catch_no_esconde_lo_que_choca_con_un_var() {
        let (a, _) = names();
        let mut scopes = Scopes::default();
        scopes.enter_function();
        assert_eq!(scopes.declare_lexical(a, Lexical::Plain), Ok(()));
        scopes.enter_block();
        assert_eq!(scopes.declare_lexical(a, Lexical::CatchParam), Ok(()));
        assert_eq!(scopes.declare_var(a, 1), Err(Conflict::Here), "llega hasta el `let` de fuera");
        scopes.enter_function();
        assert_eq!(scopes.declare_lexical(a, Lexical::Param), Ok(()));
        assert_eq!(scopes.declare_var(a, 2), Ok(()), "el `let` es de otra función");
    }
}
