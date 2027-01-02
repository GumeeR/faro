//! La copia de un objeto, para [copiar el mundo](crate::Context::fork_realm) en el que está.

use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;

use super::{Dense, Kind, Object, ObjectInner, Props, Sparse};
use crate::Forker;
use crate::gc::Node;
use crate::memory::List;
use crate::shape::Shape;

impl Object {
    /// Una copia que todavía no tiene nada.
    pub(crate) fn blank_fork(&self) -> Object {
        let (own, heap) = (&*self.0, self.heap());
        let props = Props { shape: own.props.borrow().shape.clone(), slots: List::default(), proto: None };
        Object(heap.alloc(|header| ObjectInner {
            header,
            methods: own.methods.clone(),
            shape_id: Cell::new(0),
            flags: own.flags.clone(),
            home: Cell::new(0),
            props: RefCell::new(props),
            kind: RefCell::default(),
            annex: OnceCell::new(),
        }))
    }

    /// Llena la copia. `None` si tiene algo que no se puede copiar.
    pub(crate) fn fill_fork(&self, copy: &Object, forker: &mut Forker) -> Option<()> {
        let (own, new) = (&*self.0, &*copy.0);
        new.home.set(forker.home(self.home())?.map_or(0, |id| id + 1));
        {
            let props = own.props.borrow();
            let shape = forker.shape(&props.shape, props.proto.as_ref());
            let slots: Vec<_> = props.slots.iter().map(|slot| forker.slot(slot)).collect();
            let proto = props.proto.as_ref().map(|proto| forker.object(proto));
            copy.shape_changed(shape.id);
            *new.props.borrow_mut() = Props { shape, slots: slots.into(), proto };
        }
        let kind = own.kind.borrow().fork(forker)?;
        *new.kind.borrow_mut() = kind;
        if let Some(annex) = own.annex.get() {
            let rare = annex.rare.borrow();
            if !rare.finalizers.0.is_empty() {
                return None;
            }
            for (map, value) in &rare.weak_entries {
                forker.weak_entry(copy, *map, value);
            }
            if !rare.elements.is_empty() || rare.fields.is_some() {
                let mut new = copy.rare().borrow_mut();
                new.elements =
                    rare.elements.iter().map(|(at, (slot, attrs))| (*at, (forker.slot(slot), *attrs))).collect();
                new.fields = rare.fields.as_ref().map(|fields| forker.object(fields));
            }
        }
        Some(())
    }

    /// Verdadero si es la forma con la que empiezan los objetos que tienen a este por prototipo.
    pub(crate) fn is_root_shape(&self, shape: &Rc<Shape>) -> bool {
        self.existing_rare()
            .is_some_and(|rare| rare.borrow().root_shape.as_ref().is_some_and(|own| Rc::ptr_eq(own, shape)))
    }

    /// Suelta todo lo que tiene, aunque alguien lo esté usando.
    pub(crate) fn vacate(&self) {
        self.0.clear();
    }
}

impl Kind {
    fn fork(&self, forker: &mut Forker) -> Option<Kind> {
        Some(match self {
            Kind::Dense(dense) => {
                let data: Vec<_> = dense.data.iter().map(|value| forker.value(value)).collect();
                Kind::Dense(Dense { data: data.into(), ..*dense })
            }
            Kind::Sparse(sparse) => {
                let items = sparse.items.iter().map(|(at, (slot, attrs))| (*at, (forker.slot(slot), *attrs))).collect();
                Kind::Sparse(Sparse { items, ..*sparse })
            }
            Kind::Closure(closure) => Kind::Closure(closure.fork(forker)?),
            Kind::Native(native) => Kind::Native(native.fork(forker)?),
            Kind::Data(data) => Kind::Data(data.fork(forker)?),
            Kind::Typed(_) | Kind::Arguments(_) => return None,
        })
    }
}
