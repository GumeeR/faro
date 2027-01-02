//! Lo que las animaciones y las transiciones ponen en los estilos.
//!
//! Aquí no hay relojes ni listas de animaciones: eso es de quien implementa [`Mover`]. Al recalcular un elemento se le enseña un [`Moment`],
//! con el estilo que tendría si nada se moviera, y contesta con lo que hay que imponerle ahora mismo ([`Imposed`]), que entra en la cascada en
//! su sitio: las animaciones por debajo de lo que es `!important`, y las transiciones por encima de todo.
//!
//! Cada elemento lleva por eso tres estilos, que en casi todos son el mismo:
//!
//! - el que se ve;
//! - el **de partida**, que hereda de lo que se ve de su padre pero no tiene lo suyo animado: sobre él se calculan los fotogramas;
//! - el **quieto**, en el que no se mueve ni él ni nadie de quien hereda. Una transición empieza cuando cambia este. Si mirara el que se ve,
//!   todo lo que hereda un color que está cambiando empezaría una transición nueva en cada fotograma.

use faro_css::values::Easing;
use faro_css::{AnimatedValues, ComputedStyle, Keyframes, PseudoElement, StyleRequest, Stylist, Timeline};
use faro_dom::{Document, NodeId};

use crate::compute::{Inherited, Pass};
use crate::tree::StyleTree;

/// Quien sabe qué se mueve y por dónde va.
pub trait Mover {
    /// Lo que se le impone a un elemento o a un pseudoelemento en este momento, o `None` si no se mueve. Se pregunta cada vez que se recalcula su
    /// estilo, y nunca por lo que no se dibuja.
    fn settle(&mut self, moment: &Moment<'_>) -> Option<Imposed>;
}

/// Una página en la que no se mueve nada.
pub(crate) struct Still;

impl Mover for Still {
    fn settle(&mut self, _: &Moment<'_>) -> Option<Imposed> {
        None
    }
}

/// Valores que mandan sobre los de las reglas.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Imposed {
    /// Los de las animaciones.
    pub animations: AnimatedValues,
    /// Los de las transiciones.
    pub transitions: AnimatedValues,
}

/// Por qué se recalcula un estilo.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cause {
    /// Solo ha pasado el tiempo, para él o para alguien de quien hereda. Así no empieza ninguna transición.
    Time,
    /// Ha cambiado algo: una regla, un atributo, un estado…
    Change,
}

/// Un elemento, o uno de sus pseudoelementos, cuyo estilo se está recalculando.
pub struct Moment<'a> {
    /// El elemento.
    pub node: NodeId,
    /// El pseudoelemento, si es uno.
    pub pseudo: Option<&'a PseudoElement>,
    /// Por qué se recalcula.
    pub cause: Cause,
    /// El estilo quieto que tenía. `None` si no se dibujaba.
    pub before: Option<&'a ComputedStyle>,
    /// El estilo quieto que tiene ahora.
    pub plain: &'a ComputedStyle,
    /// El estilo de partida que tiene ahora.
    pub base: &'a ComputedStyle,
    /// El de partida es nuevo: lo que se haya calculado sobre el anterior ya no vale.
    pub is_base_new: bool,
    pub(crate) tree: &'a StyleTree,
    pub(crate) pass: &'a Pass<'a>,
    pub(crate) up: &'a Inherited,
    /// Lo que se ve del elemento, y su estilo quieto, si se trata de uno de sus pseudoelementos.
    pub(crate) owner: Option<(&'a ComputedStyle, &'a ComputedStyle)>,
}

impl<'a> Moment<'a> {
    /// Quien da los estilos.
    pub fn stylist(&self) -> &'a Stylist {
        &self.tree.stylist
    }

    /// El documento.
    pub fn document(&self) -> &'a Document {
        self.pass.document
    }

    /// Los fotogramas de la animación que el elemento conoce por ese nombre: la del árbol en el que está, la de su propio árbol de sombra o la
    /// del documento.
    pub fn keyframes(&self, name: &str) -> Option<&'a Keyframes> {
        let document = self.pass.document;
        let places =
            [document.containing_shadow_root(self.node), document.shadow_root(self.node), Some(document.root())];
        places.into_iter().flatten().find_map(|scope| self.tree.scopes.get(&scope)?.keyframes(name))
    }

    /// Calcula por dónde pasan unos fotogramas en este elemento. `easing` es el ritmo de los que no dicen el suyo.
    pub fn timeline(&self, keyframes: &Keyframes, easing: &Easing) -> Timeline {
        let found = self.tree.with_request(self.pass, self.node, self.up, |stylist, request| {
            let parent = self.owner.map_or(request.parent, |(own, _)| Some(own));
            stylist.timeline(&StyleRequest { parent, ..*request }, self.base, keyframes, easing)
        });
        found.unwrap_or_default()
    }

    /// Verdadero si alguna regla `!important` fija una de esas propiedades, así que las animaciones no la mueven.
    pub fn insists_on(&self, names: &[&str]) -> bool {
        let found = self.tree.with_request(self.pass, self.node, self.up, |stylist, request| {
            let parent = self.owner.map_or(request.parent, |(own, _)| Some(own));
            stylist.insists_on(&StyleRequest { parent, ..*request }, self.pseudo, names)
        });
        found.unwrap_or(false)
    }

    /// El estilo del que parte un elemento que acaba de aparecer, si hay algún `@starting-style`.
    pub fn starting_style(&self) -> Option<ComputedStyle> {
        if !self.tree.has_starting {
            return None;
        }
        let found = self.tree.with_request(self.pass, self.node, self.up, |stylist, request| {
            let parent = request.parent.map(|_| &*self.up.plain);
            let request = StyleRequest { parent, starting: true, ..*request };
            if !stylist.has_starting_style(&request, self.pseudo) {
                // Casi todos los que aparecen: ninguna habla de ellos.
                return Some(self.plain.clone());
            }
            match (self.pseudo, self.owner) {
                (Some(which), Some((_, plain))) => stylist.pseudo_style(&request, plain, which),
                _ => Some(stylist.style(&request)),
            }
        });
        found.flatten()
    }
}
