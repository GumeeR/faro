//! Los nodos que no están en la página: cuándo se sueltan.
//!
//! Lo que una página quita del documento sigue existiendo mientras JavaScript pueda llegar a ello. Un árbol suelto vive o muere entero, porque desde uno de
//! sus nodos se llega a todos, y vive si pasa alguna de estas cosas:
//!
//! - alguien tiene el objeto de uno de sus nodos: una variable, una propiedad, una función de un suceso…;
//! - algo que alguien tiene guarda el número de uno, como una lista de `querySelectorAll`;
//! - está a medias: una imagen que aún no ha dicho cómo acaba, lo que tiene el analizador, lo que tiene el foco ([`World::busy`]).
//!
//! Que el mundo recuerde los objetos ([`World::objects`]) no cuenta. Hay dos maneras de darse cuenta. La barata es mirar si alguno de los objetos lo tiene
//! alguien más que el mundo, y se hace cada poco ([`World::free_nodes`]). No ve lo que se sujeta en círculo, como un nodo con una propiedad que lleva a él,
//! y de eso se encarga el recolector cuando se le pide a fondo: cada árbol es un [`Group`].
//!
//! El recolector puede mirar solo lo reciente, y entonces de un árbol con algún objeto viejo no se sabe si vive: se queda. Una lista o un observador viejos
//! tampoco se recorren, y de los nodos que llevan apuntados responde el mundo.
//!
//! Las dos se hacen **con la pila vacía**, entre tarea y tarea. Así una función de Rust puede tener números de nodos en sus variables sin que nadie los suelte
//! por debajo, y solo hay que pensar en lo que se guarda para después: o guarda el objeto ([`Held`](super::held::Held)), o está a medias, o puede
//! encontrarse con que el nodo ya no existe.

use std::rc::Rc;

use faro_base::hash::HashSet;
use faro_dom::{NodeId, Trees};
use faro_js::{Group, Object, Trace, Tracer, WeakObject};

use super::list::NodeList;
use super::mutation::Observer;
use super::target::Target;
use super::world::World;
use crate::core::Core;

/// Con menos listas no compensa mirar cuáles siguen vivas.
const MIN_LISTS: usize = 64;

/// Las listas de nodos que no cambian. No las sujeta: solo sabe cuáles hay.
#[derive(Default)]
pub(super) struct Lists {
    all: Vec<WeakObject>,
    /// Con cuántas hay que quitar las que ya no existen.
    limit: usize,
}

impl Lists {
    fn living(&self) -> impl Iterator<Item = (Object, Rc<NodeList>)> + '_ {
        let living = self.all.iter().filter_map(WeakObject::upgrade);
        living.filter_map(|object| object.data::<NodeList>().map(|list| (object, list)))
    }
}

/// Con menos nodos sueltos no compensa buscar si sobra alguno.
const MIN_LOOSE: usize = 2000;
/// Lo que tienen que cambiar los nodos del documento para volver a contar los sueltos: hay que pasar por todos.
const FEW: usize = 1000;

/// Cuántos nodos sueltos se guardan. Un solo objeto puede sujetar un árbol enorme que no ha tocado nadie, así que en los objetos no se nota.
#[derive(Clone, Copy, Default)]
pub(super) struct Hoard {
    count: usize,
    /// Los que quedaron después de la última limpieza a fondo.
    left: usize,
    /// Los nodos que había en total cuando se contaron.
    all: usize,
}

/// Cómo están repartidos los nodos sueltos.
pub(super) struct Grove {
    /// Los árboles que se quedan: están a medias, o los lleva apuntados una lista que no se examina.
    kept: Vec<Group>,
    /// De cada árbol, el del documento al que pertenece, si no es el de la página.
    links: Vec<(Group, Group)>,
    /// De cada observador, los árboles sueltos que mira. Ninguno si mira algo que está en la página.
    watched: Vec<Option<Vec<Group>>>,
}

impl World {
    pub(super) fn watch_list(&self, list: &Object) {
        let mut lists = self.lists.borrow_mut();
        if lists.all.len() >= lists.limit {
            lists.all.retain(|list| list.upgrade().is_some());
            lists.limit = (lists.all.len() * 2).max(MIN_LISTS);
        }
        lists.all.push(list.downgrade());
    }

    /// Uno de los nodos de este documento se ha ido a otro. Las listas en las que estaba lo siguen teniendo.
    pub(super) fn note_moved(&self, node: NodeId, object: impl FnOnce() -> Object) {
        let lists: Vec<_> = {
            let lists = self.lists.borrow();
            lists.living().map(|(_, list)| list).filter(|list| list.fixed().contains(&node)).collect()
        };
        if !lists.is_empty() {
            let object = object();
            lists.iter().for_each(|list| list.note_moved(node, object.clone()));
        }
    }

    /// Los nodos que están a medias: aún tienen algo que contar, o algo que no es de JavaScript cuenta con ellos.
    fn busy(&self, core: &Core) -> HashSet<NodeId> {
        let mut busy = self.loader.borrow().retained();
        busy.extend(
            [self.focused.get(), self.hovered.get(), self.active.get(), self.asking.get()].into_iter().flatten(),
        );
        busy.extend(self.images.borrow().iter().copied());
        busy.extend(self.apart.borrow().iter().flat_map(|(_, parser)| parser.retained()));
        busy.extend(self.scrolls.borrow().nodes());
        busy.extend(core.noticed());
        busy.retain(|node| core.document.is_alive(*node));
        busy
    }

    /// Libera los árboles sueltos de los que no tiene nada nadie más que el mundo.
    pub(crate) fn free_nodes(&self) {
        let freed = {
            let mut core = self.core.borrow_mut();
            let mut kept = self.busy(&core);
            let lists = self.lists.borrow();
            for (_, list) in lists.living() {
                kept.extend(list.fixed().iter().filter(|node| !core.document.is_in_page(**node)));
            }
            let objects = self.objects.borrow();
            core.document.collect_garbage(|n| kept.contains(&n) || objects.get(&n).is_some_and(Object::is_shared))
        };
        if freed.is_empty() {
            return;
        }
        // Lo que estos objetos llevaban encima se va con ellos, y para entonces no puede haber nada prestado.
        let gone: Vec<Object> = {
            let mut objects = self.objects.borrow_mut();
            freed.iter().filter_map(|node| objects.remove(node)).collect()
        };
        self.core.borrow_mut().forget_freed();
        let idle = self.forget_freed();
        drop((gone, idle));
    }

    /// Cuenta los nodos sueltos, si puede haber cambiado mucho.
    pub(super) fn count_loose(&self) {
        let core = self.core.borrow();
        let (document, hoard) = (&core.document, self.hoard.get());
        if document.len().abs_diff(hoard.all) < FEW {
            return;
        }
        let mut trees = document.trees();
        let nodes = (0..document.capacity()).filter_map(|index| document.node_at(index));
        let count = nodes.filter(|node| trees.loose_root(*node).is_some()).count();
        self.hoard.set(Hoard { count, all: document.len(), ..hoard });
    }

    /// Se guardan muchos nodos sueltos, y el doble que la última vez que se miró si hacían falta.
    pub(crate) fn hoards(&self) -> bool {
        let hoard = self.hoard.get();
        hoard.count >= MIN_LOOSE && hoard.count >= hoard.left * 2
    }

    /// Los nodos sueltos que hay ahora hacen falta, o no se ha podido saber que no.
    pub(crate) fn note_swept(&self) {
        self.count_loose();
        let hoard = self.hoard.get();
        self.hoard.set(Hoard { left: hoard.count, ..hoard });
    }

    /// Quita de las demás cuentas los nodos que ya no existen. Devuelve los observadores que se han quedado sin nada que mirar.
    fn forget_freed(&self) -> Vec<Object> {
        let core = self.core.borrow();
        let is_alive = |node: NodeId| core.document.is_alive(node);
        self.slots.borrow_mut().retain(|slot, _| is_alive(*slot));
        self.slots_due.borrow_mut().retain(|root| is_alive(*root));
        self.apart.borrow_mut().retain(|(document, _)| is_alive(*document));
        let is_idle = |object: &mut Object| {
            object.data::<Observer>().is_none_or(|observer| !observer.forget_freed(self.realm, is_alive))
        };
        self.observers.borrow_mut().extract_if(.., is_idle).collect()
    }

    /// Comunica al recolector los objetos de los nodos y los observadores.
    pub(super) fn trace_nodes(&self, tracer: &mut Tracer<'_>) {
        let (Ok(objects), Ok(observers)) = (self.objects.try_borrow(), self.observers.try_borrow()) else { return };
        if tracer.is_deep() && tracer.is_counting() {
            let grove = self.sort_trees(tracer);
            self.grove.replace(grove);
            objects.values().chain(&*observers).for_each(|object| tracer.owns(object));
            return;
        }
        let grove = self.grove.borrow();
        let Some(grove) = grove.as_ref().filter(|_| tracer.is_deep()) else {
            objects.values().chain(&*observers).for_each(|object| object.trace(tracer));
            return;
        };
        for object in objects.values() {
            match object.data::<Target>().and_then(|target| target.group.get()) {
                Some(group) => tracer.member(group, object),
                None => object.trace(tracer),
            }
        }
        for (object, watched) in observers.iter().zip(&grove.watched) {
            match watched {
                Some(groups) => groups.iter().for_each(|group| tracer.member(*group, object)),
                None => object.trace(tracer),
            }
        }
        grove.links.iter().for_each(|(from, to)| tracer.link(*from, *to));
        grove.kept.iter().for_each(|group| tracer.reaches(*group));
    }

    /// Mira en qué árbol suelto está cada nodo, y se lo dice a su objeto. Nada si hay algo prestado: entonces se dan todos por vivos.
    fn sort_trees(&self, tracer: &Tracer<'_>) -> Option<Grove> {
        let (core, objects) = (self.core.try_borrow().ok()?, self.objects.borrow());
        let group = |root: NodeId| Group::new(self.realm, root.index() as u32);
        let mut trees = core.document.trees();
        let mut pending: Vec<NodeId> = Vec::new();
        for (node, object) in &*objects {
            let root = trees.loose_root(*node);
            if let Some(target) = object.data::<Target>() {
                target.group.set(root.map(group));
            }
            pending.extend(root);
        }
        let mut groups_of = |trees: &mut Trees<'_>, nodes: &mut dyn Iterator<Item = NodeId>| {
            let roots: HashSet<NodeId> = nodes.filter_map(|node| trees.loose_root(node)).collect();
            pending.extend(&roots);
            roots.into_iter().map(group).collect::<Vec<_>>()
        };
        let mut kept = Vec::new();
        for (object, list) in self.lists.borrow().living() {
            let mut nodes = list.fixed().iter().copied().filter(|node| core.document.is_alive(*node));
            let groups = groups_of(&mut trees, &mut nodes);
            if !tracer.examines(&object) {
                kept.extend(&groups);
            }
            list.set_groups(groups);
        }
        let observers = self.observers.borrow();
        let watched = observers.iter().map(|object| {
            let observer = object.data::<Observer>()?;
            let nodes = observer.targets_in(self.realm);
            let is_loose = !observer.has_records() && nodes.iter().all(|node| trees.loose_root(*node).is_some());
            is_loose.then(|| groups_of(&mut trees, &mut nodes.into_iter()))
        });
        let watched = watched.collect();
        // Un árbol puede no tener ningún objeto, y desde él también se sigue.
        let busy: HashSet<NodeId> = self.busy(&core).into_iter().filter_map(|node| trees.loose_root(node)).collect();
        pending.extend(&busy);
        let (mut seen, mut links) = (HashSet::default(), Vec::new());
        while let Some(root) = pending.pop() {
            if seen.insert(root) {
                for other in trees.carried(root) {
                    links.push((group(root), group(other)));
                    pending.push(other);
                }
            }
        }
        kept.extend(busy.into_iter().map(group));
        Some(Grove { kept, links, watched })
    }

    /// Después de una recolección a fondo: olvida los objetos que ya no tenía nadie. Sus nodos los libera el próximo [`World::free_nodes`].
    pub(super) fn purge_nodes(&self) {
        self.grove.take();
        let objects = self.objects.borrow_mut().extract_if(|_, object| !object.is::<Target>()).collect::<Vec<_>>();
        let observers = self.observers.borrow_mut().extract_if(.., |o| !o.is::<Observer>()).collect::<Vec<_>>();
        drop((objects, observers));
    }
}
