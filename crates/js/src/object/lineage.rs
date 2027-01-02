//! Qué versión de sí mismos ven los que heredan de un objeto.
//!
//! Una caché que recuerda «con esta forma, `f` está dos prototipos más arriba» vale mientras no cambie ninguno de los del camino. La forma ya dice cuál es el
//! primero, así que basta con preguntarle a él: cada prototipo lleva apuntada la [época](crate::gc::Heap::proto_epoch) en la que cambió por última vez algo
//! suyo o de aquellos de los que hereda. Lo que se supo después de esa época sigue siendo cierto, cambien lo que cambien los demás.
//!
//! Para que un cambio llegue a los de abajo, cada uno apunta a sus herederos, pero solo a los **vigilados**: los que tienen alguna caché que depende de
//! ellos. Definir una clase, que es cambiar muchas veces un prototipo que aún no ha usado nadie, no avisa ni apunta nada. Y un aviso deja de vigilar a todos
//! los que alcanza, así que cuesta como mucho lo que costó empezar a hacerlo.
//!
//! Un prototipo vigilado tiene vigilados a todos los suyos, y está en la lista de cada uno el siguiente.

use std::cell::{Cell, RefCell};
use std::ptr;

use super::{Object, WeakObject};

#[derive(Default)]
pub(crate) struct Lineage {
    /// La época del último cambio que pudo importarle a alguien.
    changed: Cell<u64>,
    /// Hay cachés que dependen de él.
    is_watched: Cell<bool>,
    /// Está en la lista de su prototipo.
    is_listed: Cell<bool>,
    /// Los prototipos que heredan directamente de este y que han estado vigilados desde su último aviso. No los sujeta, pero cada uno retiene la memoria de
    /// un objeto: los muertos se quitan antes de que la lista crezca.
    heirs: RefCell<Vec<WeakObject>>,
}

impl Lineage {
    fn add_heir(&self, heir: &Object) {
        let mut heirs = self.heirs.borrow_mut();
        if heirs.len() == heirs.capacity() {
            heirs.retain(WeakObject::is_alive);
            // Si casi ninguno había muerto, el sitio se dobla; así quitarlos no cuesta nada a la larga.
            let room = heirs.len().max(1);
            heirs.reserve_exact(room);
        }
        heirs.push(heir.downgrade());
    }

    fn remove_heir(&self, heir: &Object) {
        let mut heirs = self.heirs.borrow_mut();
        if let Some(at) = heirs.iter().position(|other| other.is(heir)) {
            heirs.swap_remove(at);
        }
    }

    /// El objeto se ha vaciado.
    pub(super) fn clear(&self) {
        self.is_watched.set(false);
        self.is_listed.set(false);
        self.heirs.take();
    }
}

impl Object {
    /// La época del último cambio que han podido notar los que heredan de él.
    #[inline]
    pub(crate) fn changed_at(&self) -> u64 {
        self.existing_lineage().map_or(0, |lineage| lineage.changed.get())
    }

    /// Verdadero si lo que se supo de sus prototipos en esa época, estando [vigilados](Object::watch_protos), sigue siendo cierto.
    #[inline]
    pub(crate) fn inherits_as_in(&self, epoch: u64) -> bool {
        self.props().borrow().proto.as_ref().is_none_or(|proto| proto.changed_at() <= epoch)
    }

    /// Hay que llamarla antes de apuntar en una caché algo que dependa de sus prototipos.
    #[inline]
    pub(crate) fn watch_protos(&self) {
        if let Some(proto) = &self.props().borrow().proto {
            proto.watch();
        }
    }

    /// Desde ahora, cualquier cambio en este prototipo o en los suyos cambia lo que da [`changed_at`](Object::changed_at).
    #[inline]
    pub(crate) fn watch(&self) {
        if !self.existing_lineage().is_some_and(|lineage| lineage.is_watched.get()) {
            self.start_watching();
        }
    }

    /// Dónde está lo que da [`changed_at`](Object::changed_at), para el código máquina. No se mueve mientras viva el objeto.
    pub(crate) fn watched_place(&self) -> *const Cell<u64> {
        self.watch();
        ptr::from_ref(&self.lineage().changed)
    }

    #[cold]
    fn start_watching(&self) {
        let mut heir = self.clone();
        while !heir.lineage().is_watched.replace(true) {
            let Some(proto) = heir.raw_proto() else { return };
            if !heir.lineage().is_listed.replace(true) {
                proto.lineage().add_heir(&heir);
            }
            heir = proto;
        }
    }

    /// Algo de este prototipo va a cambiar: lo que recordaran las cachés que dependen de él ya no vale.
    pub(super) fn lineage_changed(&self) {
        if !self.existing_lineage().is_some_and(|lineage| lineage.is_watched.get()) {
            return;
        }
        let epoch = self.heap().next_proto_epoch();
        let mut reached = vec![self.clone()];
        while let Some(object) = reached.pop() {
            let lineage = object.lineage();
            if !lineage.is_watched.replace(false) {
                continue;
            }
            lineage.changed.set(epoch);
            for heir in lineage.heirs.take().iter().filter_map(WeakObject::upgrade) {
                heir.lineage().is_listed.set(false);
                reached.push(heir);
            }
        }
    }

    /// Ha dejado de heredar de `old`.
    pub(super) fn leave_lineage(&self, old: &Object) {
        if self.existing_lineage().is_some_and(|lineage| lineage.is_listed.replace(false)) {
            old.lineage().remove_heir(self);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{Context, Object};

    fn heirs(object: &Object) -> usize {
        object.lineage().heirs.borrow().len()
    }

    fn family(ctx: &mut Context, count: usize) -> Vec<Object> {
        let mut all = vec![ctx.new_object()];
        for _ in 1..count {
            let next = ctx.new_object_with_proto(all.last());
            all.push(next);
        }
        all
    }

    #[test]
    fn un_cambio_llega_a_los_de_abajo_y_a_nadie_mas() {
        let mut ctx = Context::new();
        let all = family(&mut ctx, 5);
        let cousin = ctx.new_object_with_proto(Some(&all[1]));
        let child = ctx.new_object_with_proto(Some(&cousin));
        // Sin nadie que mire, los cambios no cuentan.
        let epoch = ctx.heap().proto_epoch.get();
        all[2].set(&mut ctx, "x", 1).unwrap();
        assert_eq!((ctx.heap().proto_epoch.get(), heirs(&all[1])), (epoch, 0));

        all[4].watch_protos();
        child.watch_protos();
        assert_eq!([0, 1, 2, 3].map(|at| heirs(&all[at])), [1, 2, 1, 0]);
        let now = |ctx: &Context| ctx.heap().proto_epoch.get();
        let before = now(&ctx);
        all[2].set(&mut ctx, "y", 1).unwrap();
        assert!(now(&ctx) > before && !all[4].inherits_as_in(before) && !all[3].inherits_as_in(before));
        assert!(all[2].inherits_as_in(before) && child.inherits_as_in(before) && all[4].inherits_as_in(now(&ctx)));
        // Ya no los vigila nadie: otro cambio no es noticia hasta que alguien vuelva a mirar.
        let before = now(&ctx);
        all[3].set(&mut ctx, "z", 1).unwrap();
        assert_eq!(now(&ctx), before);
        all[4].watch_protos();
        assert_eq!([0, 1, 2, 3].map(|at| heirs(&all[at])), [1, 2, 1, 0]);
        // Cambiar solo un valor no cambia dónde está.
        all[3].set(&mut ctx, "z", 2).unwrap();
        assert!(all[4].inherits_as_in(before));
        all[0].set(&mut ctx, "w", 1).unwrap();
        assert!(!all[4].inherits_as_in(before) && !child.inherits_as_in(before));
        assert_eq!([0, 1, 2, 3].map(|at| heirs(&all[at])), [0; 4]);
    }

    #[test]
    fn quien_cambia_de_prototipo_cambia_de_lista() {
        let mut ctx = Context::new();
        let (first, second) = (family(&mut ctx, 4), family(&mut ctx, 2));
        first[3].watch_protos();
        let before = ctx.heap().proto_epoch.get();
        for _ in 0..3 {
            for (from, to) in [(&first[1], &second[1]), (&second[1], &first[1])] {
                assert!(first[2].set_prototype(&mut ctx, Some(to.clone())).unwrap());
                assert!(!first[3].inherits_as_in(before) && heirs(from) == 0);
                first[3].watch_protos();
                assert_eq!((heirs(to), heirs(&first[2])), (1, 0));
            }
        }
        // Lo que le pase al que dejó no es cosa suya.
        assert!(first[2].set_prototype(&mut ctx, Some(second[1].clone())).unwrap());
        first[3].watch_protos();
        let before = ctx.heap().proto_epoch.get();
        first[0].set(&mut ctx, "x", 1).unwrap();
        assert!(first[3].inherits_as_in(before));
        second[0].set(&mut ctx, "x", 1).unwrap();
        assert!(!first[3].inherits_as_in(before));
    }

    #[test]
    fn los_herederos_que_mueren_no_se_acumulan() {
        let mut ctx = Context::new();
        let base = ctx.new_object();
        let kept: Vec<_> = (0..10).map(|_| ctx.new_object_with_proto(Some(&base))).collect();
        kept.iter().for_each(Object::watch);
        for _ in 0..1000 {
            ctx.new_object_with_proto(Some(&base)).watch();
        }
        assert!((10..=40).contains(&heirs(&base)), "{}", heirs(&base));
        let before = ctx.heap().proto_epoch.get();
        base.set(&mut ctx, "x", 1).unwrap();
        assert!(kept.iter().all(|heir| heir.changed_at() > before));
    }
}
