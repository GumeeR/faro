//! Ámbitos en ejecución: las variables que sobreviven al bloque o a la función que las creó.
//!
//! La mayoría de las variables vive en registros y no pasa por aquí. Solo van a un [`Env`] las que captura una función
//! interior y las que podría mencionar un `eval` o un `with`. Cada `Env` corresponde a un [`Scope`] del compilador, que dice
//! cómo se llama lo que hay en cada hueco.

use std::cell::{Ref, RefCell};
use std::rc::Rc;

use crate::compiler::Scope;
use crate::gc::{Alloc, Header, Heap, Node, NodeKind};
use crate::key::PropertyKey;
use crate::memory::List;
use crate::{Object, Trace, Tracer, Value};

/// Ámbito en ejecución.
#[derive(Clone)]
pub(crate) struct Env(Rc<EnvInner>);

pub(crate) struct EnvInner {
    header: Header,
    scope: Rc<Scope>,
    pub(crate) parent: Option<Env>,
    pub(crate) slots: RefCell<List<Value>>,
    extra: Option<Box<Extra>>,
}

/// Lo que solo tienen algunos ámbitos.
pub(crate) enum Extra {
    /// El objeto de un `with`.
    With(Object),
    /// Variables que ha creado un `eval` directo no estricto dentro de la función.
    Dynamic(RefCell<Vec<(PropertyKey, Value)>>),
    /// En un módulo, dónde está cada nombre importado: el ámbito del otro módulo y su hueco.
    Imports(RefCell<Vec<(Env, u32)>>),
}

impl Env {
    pub(crate) fn new(
        heap: &Rc<Heap>,
        scope: Rc<Scope>,
        parent: Option<Env>,
        slots: Vec<Value>,
        extra: Option<Extra>,
    ) -> Env {
        let extra = extra.map(Box::new);
        Env(heap.alloc(|header| EnvInner { header, scope, parent, slots: RefCell::new(slots.into()), extra }))
    }

    /// Uno con dos variables y sin padre, para averiguar cómo queda en la memoria.
    pub(crate) fn sample(heap: &Rc<Heap>) -> Env {
        let scope = Scope::new(None, crate::compiler::ScopeKind::Block, Vec::new(), Vec::new());
        Env::new(heap, scope, None, vec![Value::Undefined; 2], None)
    }

    pub(crate) fn inner(&self) -> &EnvInner {
        &self.0
    }

    pub(crate) fn header(&self) -> &Header {
        &self.0.header
    }

    pub(crate) fn scope(&self) -> &Rc<Scope> {
        &self.0.scope
    }

    pub(crate) fn parent(&self) -> Option<&Env> {
        self.0.parent.as_ref()
    }

    pub(crate) fn extra(&self) -> Option<&Extra> {
        self.0.extra.as_deref()
    }

    /// El ámbito que está `depth` niveles por encima.
    #[inline]
    pub(crate) fn up(&self, depth: u16) -> &Env {
        let mut env = self;
        for _ in 0..depth {
            env = env.0.parent.as_ref().expect("el compilador cuenta los niveles que hay");
        }
        env
    }

    #[inline]
    pub(crate) fn get(&self, slot: usize) -> Value {
        // Un ámbito vaciado por el recolector ya no tiene huecos, pero entonces nadie puede llegar a él.
        self.0.slots.borrow().get(slot).cloned().unwrap_or_default()
    }

    /// Una variable, o `None` si aún está sin inicializar.
    #[inline(always)]
    pub(crate) fn initialized(&self, slot: usize) -> Option<Ref<'_, Value>> {
        Ref::filter_map(self.0.slots.borrow(), |slots| slots.get(slot).filter(|value| !value.is_empty_marker())).ok()
    }

    #[inline]
    pub(crate) fn set(&self, slot: usize, value: Value) {
        let old = match self.0.slots.borrow_mut().get_mut(slot) {
            Some(place) => std::mem::replace(place, value),
            None => return,
        };
        drop(old);
    }

    /// Escribe en una variable que ya tiene valor. Falso si aún está sin inicializar.
    #[inline]
    pub(crate) fn replace(&self, slot: usize, value: &Value) -> bool {
        let old = match self.0.slots.borrow_mut().get_mut(slot) {
            Some(place) if !place.is_empty_marker() => std::mem::replace(place, value.clone()),
            _ => return false,
        };
        drop(old);
        true
    }

    /// Copia con los mismos valores: cada vuelta de `for (let i…)` tiene sus propias variables.
    pub(crate) fn duplicate(&self) -> Env {
        let slots = self.0.slots.borrow().to_vec();
        Env::new(&self.0.header.heap, self.0.scope.clone(), self.0.parent.clone(), slots, None)
    }

    pub(crate) fn ptr_eq(&self, other: &Env) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Alloc for EnvInner {
    const KIND: NodeKind = NodeKind::Env;
}

impl Node for EnvInner {
    fn header(&self) -> &Header {
        &self.header
    }

    fn trace(&self, tracer: &mut Tracer<'_>) {
        if let Some(parent) = &self.parent {
            tracer.env(parent);
        }
        self.slots.trace(tracer);
        match self.extra.as_deref() {
            None => {}
            Some(Extra::With(object)) => object.trace(tracer),
            Some(Extra::Dynamic(vars)) => {
                if let Ok(vars) = vars.try_borrow() {
                    vars.iter().for_each(|(_, value)| value.trace(tracer));
                }
            }
            Some(Extra::Imports(imports)) => {
                if let Ok(imports) = imports.try_borrow() {
                    imports.iter().for_each(|(env, _)| tracer.env(env));
                }
            }
        }
    }

    // Basta con los valores: una cadena de ámbitos solo se puede cerrar en círculo pasando por alguno. Dos módulos que se
    // importan entre sí son la excepción.
    fn touch(&self) -> bool {
        self.slots.try_borrow().is_ok_and(|slots| matches!(slots.first(), Some(Value::Object(_))))
    }

    fn clear(&self) {
        let slots = self.slots.take();
        let imports = match self.extra.as_deref() {
            Some(Extra::Imports(imports)) => imports.take(),
            Some(Extra::Dynamic(vars)) => {
                let vars = vars.take();
                drop(vars);
                Vec::new()
            }
            _ => Vec::new(),
        };
        drop((slots, imports));
    }
}

impl Drop for EnvInner {
    fn drop(&mut self) {
        let heap = &self.header.heap;
        if heap.enter_drop() {
            self.slots.get_mut().clear();
            self.parent = None;
            self.extra = None;
            heap.leave_drop();
        } else {
            heap.discard(Box::new((self.slots.take(), self.parent.take(), self.extra.take())));
        }
    }
}
