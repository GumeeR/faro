//! Los estilos de lo que no se dibuja. Solo se calculan si alguien pregunta por ellos (`getComputedStyle`), y hacen falta los de todos los que lo
//! contienen.
//!
//! Una web pregunta muchas veces seguidas por lo mismo: desplazando YouTube, repetir estas cuentas era la quinta parte del trabajo de la página.
//! Se recuerda lo que salió y **con qué**: lo que cada elemento recibió de su padre. Si su padre da ahora otra cosa, o si a él le ha cambiado algo
//! ([`forget`](Apart::forget)), se vuelve a calcular. Como lo que recibe un hijo es un objeto nuevo cada vez que se calcula el padre, basta mirar
//! si sigue siendo el mismo objeto.

use std::rc::Rc;
use std::sync::Arc;

use faro_base::hash::HashMap;
use faro_css::{AncestorFilter, ComputedStyle, Dependencies, PseudoElement};
use faro_dom::{Document, NodeId, names};

use crate::Host;
use crate::compute::{Inherited, Look, Pass};
use crate::tree::StyleTree;

/// Elementos a partir de los cuales se empieza de cero.
const MOST: usize = 1 << 14;

/// Lo que se sabe de los elementos por los que se ha preguntado y de los que los contienen.
#[derive(Default)]
pub(crate) struct Apart {
    /// Lo que recibe la raíz del documento.
    top: Option<Rc<Inherited>>,
    /// Lo que recibe quien no cuelga de nadie al dibujarse, como lo que un componente no enseña en ningún hueco. Los selectores sí ven lo que lo contiene.
    loose: Option<Rc<Inherited>>,
    known: HashMap<NodeId, Known>,
}

struct Known {
    look: Look,
    /// Lo que recibió de su padre.
    from: Rc<Inherited>,
    /// Lo que da a sus hijos, si ha hecho falta.
    down: Option<Rc<Inherited>>,
}

impl Apart {
    /// Ha cambiado algo de un elemento, o de lo que lo rodea.
    pub fn forget(&mut self, node: NodeId) {
        self.known.remove(&node);
    }

    pub fn clear(&mut self) {
        (self.top, self.loose) = (None, None);
        self.known.clear();
    }

    /// Algún valor del estilo de ese elemento sale de sus atributos.
    pub fn reads_attributes(&self, node: NodeId) -> bool {
        self.known.get(&node).is_some_and(|known| known.look.own.dependencies().intersects(Dependencies::ATTRIBUTES))
    }

    fn top(&mut self) -> Rc<Inherited> {
        let top = || Rc::new(Inherited::top(Arc::new(ComputedStyle::initial().clone())));
        self.top.get_or_insert_with(top).clone()
    }

    fn loose(&mut self) -> Rc<Inherited> {
        let loose = || {
            let mut loose = Inherited::nothing(Arc::new(ComputedStyle::initial().clone()));
            loose.filter = AncestorFilter::FULL;
            Rc::new(loose)
        };
        self.loose.get_or_insert_with(loose).clone()
    }
}

impl StyleTree {
    /// Estilo de cualquier elemento, se dibuje o no: es lo que pregunta `getComputedStyle`. Con `pseudo`, el de ese pseudoelemento, o
    /// el que tendría si no se muestra.
    pub fn compute_for(
        &mut self,
        document: &Document,
        host: &dyn Host,
        node: NodeId,
        pseudo: Option<&PseudoElement>,
    ) -> Option<Arc<ComputedStyle>> {
        if let Some(entry) = self.styles.get(node) {
            match pseudo {
                None => return Some(entry.look.own.clone()),
                Some(which) => {
                    if let Some(look) = entry.pseudo(which) {
                        return Some(look.own.clone());
                    }
                }
            }
        }
        self.follow_quirks(document);
        // Toda la cadena de antepasados, de arriba abajo.
        let mut chain: Vec<NodeId> = std::iter::successors(Some(node), |n| document.flat_parent(*n))
            .filter(|n| document.element(*n).is_some())
            .collect();
        chain.reverse();
        if self.apart.known.len() > MOST {
            self.apart.clear();
        }
        #[cfg(debug_assertions)]
        self.begin(document);
        if pseudo.is_none()
            && let Some(style) = self.recall(document, &chain)
        {
            #[cfg(debug_assertions)]
            {
                let known = std::mem::take(&mut self.apart);
                let fresh = self.compute_chain(document, host, &chain, None);
                let is_same = |fresh: &ComputedStyle| {
                    fresh.is_identical(&style) || fresh.change_to(&style) == faro_css::properties::Change::None
                };
                assert!(fresh.as_deref().is_some_and(is_same), "{node:?} ya no tiene el estilo que se recordaba");
                self.apart = known;
            }
            return Some(style);
        }
        self.compute_chain(document, host, &chain, pseudo)
    }

    /// El estilo del último, si se sabe y todavía vale.
    fn recall(&self, document: &Document, chain: &[NodeId]) -> Option<Arc<ComputedStyle>> {
        let mut up = if is_whole(document, chain) { self.apart.top.as_ref() } else { self.apart.loose.as_ref() }?;
        let (last, above) = chain.split_last()?;
        for id in above {
            up = self.still_known(*id, up)?.down.as_ref()?;
        }
        self.still_known(*last, up).map(|known| known.look.own.clone())
    }

    /// Lo que se sabe de un elemento que recibe `up` de su padre, si vale.
    fn still_known(&self, id: NodeId, up: &Rc<Inherited>) -> Option<&Known> {
        let known = self.apart.known.get(&id).filter(|known| Rc::ptr_eq(&known.from, up))?;
        // El de los que se dibujan lo lleva el recorrido de siempre.
        self.styles.get(id).is_none_or(|entry| known.look.is_the_same(&entry.look)).then_some(known)
    }

    /// El estilo del último de una cadena de elementos en la que cada uno contiene al siguiente.
    fn compute_chain(
        &mut self,
        document: &Document,
        host: &dyn Host,
        chain: &[NodeId],
        pseudo: Option<&PseudoElement>,
    ) -> Option<Arc<ComputedStyle>> {
        self.begin(document);
        let mut pass = Pass::new(document, host);
        let mut up = if is_whole(document, chain) { self.apart.top() } else { self.apart.loose() };
        let mut last = None;
        for id in chain.iter().copied() {
            if self.still_known(id, &up).is_none() {
                let look = match self.styles.get(id) {
                    Some(entry) => entry.look.clone(),
                    None => self.compute_apart(&pass, id, &up),
                };
                self.apart.known.insert(id, Known { look, from: up.clone(), down: None });
            }
            let known = self.apart.known.get(&id)?;
            let (look, down) = (known.look.clone(), known.down.clone());
            if pass.root.is_none() {
                pass.root = Some(look.own.clone());
            }
            if document.is_html(id, &names::BODY) {
                pass.body = Some(look.own.clone());
            }
            if Some(&id) == chain.last() {
                last = Some((id, look.own));
                break;
            }
            up = down.unwrap_or_else(|| {
                let down = Rc::new(self.passed_down(&pass, id, &look, &up));
                if let Some(known) = self.apart.known.get_mut(&id) {
                    known.down = Some(down.clone());
                }
                down
            });
        }
        let (id, own) = last?;
        let Some(which) = pseudo else { return Some(own) };
        self.compute_pseudo(&pass, id, &up, &own, which, None).or_else(|| {
            self.with_request(&pass, id, &up, |stylist, request| {
                Arc::new(stylist.computed_pseudo_style(request, &own, which))
            })
        })
    }
}

/// Empieza en la raíz del documento.
fn is_whole(document: &Document, chain: &[NodeId]) -> bool {
    document.document_element(document.root()).as_ref() == chain.first()
}
