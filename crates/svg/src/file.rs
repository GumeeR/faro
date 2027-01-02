//! Lo que un `<use>` copia de otro archivo.
//!
//! Ese archivo es otro documento, con sus estilos, y lo recorre otro [`Builder`]. Hacia dentro pasan lo que se hereda y lo que se puede gastar. Lo que se
//! hereda puede nombrar algo de la página, como en `fill: url(#degradado)`, y entonces hay que volver a ella a buscarlo.

use std::rc::Rc;
use std::sync::Arc;

use faro_base::Rect;
use faro_css::ComputedStyle;
use faro_css::values::{NoneOr, Paint, Url};
use faro_dom::{Document, NodeId};

use crate::build::{Builder, Scope, Source};
use crate::drawing::{Group, Ink};
use crate::markers::Spot;

/// Lo que señala el `href` de un `<use>`.
pub enum Elsewhere {
    /// El elemento del propio documento que tiene ese `id`.
    Here(String),
    /// Un elemento de otro archivo.
    File(Rc<dyn File>, NodeId),
}

/// Un archivo con dibujos, ya leído.
pub trait File {
    /// Deja usar su documento, con sus estilos.
    fn open(&self, work: &mut dyn FnMut(&Document, &mut dyn Source));
}

/// Quien copia algo de otro archivo, y lo que ha dejado heredar.
pub(crate) struct Lender<'a> {
    page: &'a mut dyn Page,
    style: Arc<ComputedStyle>,
}

impl<'a> Lender<'a> {
    pub fn new(page: &'a mut (dyn Page + 'a), style: Arc<ComputedStyle>) -> Lender<'a> {
        Lender { page, style }
    }

    /// Esa dirección se escribió en la página. Al heredarse no se copia el texto: con ver que es el mismo basta, aunque el archivo diga otra igual.
    fn has_lent(&self, url: &Url) -> bool {
        let style = &self.style;
        let paints = [style.fill(), style.stroke()].map(|paint| match paint {
            Paint::Server(url, _) => Some(url),
            _ => None,
        });
        let markers = [style.marker_start(), style.marker_mid(), style.marker_end()].map(|marker| match marker {
            NoneOr::Value(url) => Some(url),
            NoneOr::None => None,
        });
        paints.into_iter().chain(markers).flatten().any(|lent| std::ptr::eq(lent.as_str(), url.as_str()))
    }
}

/// Con qué hay que pintar una figura.
pub(crate) struct Fill<'a> {
    pub paint: &'a Paint,
    pub opacity: f32,
    pub style: &'a Arc<ComputedStyle>,
    pub bounds: Rect,
}

/// Lo que se le puede pedir a la página desde dentro de un archivo. Lo gasta quien lo pide.
pub(crate) trait Page {
    fn page_ink(&mut self, asker: &mut Builder<'_>, fill: &Fill<'_>, scope: &Scope) -> Option<Ink>;

    fn page_marker(&mut self, asker: &mut Builder<'_>, url: &Url, spot: &Spot, scope: &Scope) -> Option<Group>;
}

impl Page for Builder<'_> {
    fn page_ink(&mut self, asker: &mut Builder<'_>, fill: &Fill<'_>, scope: &Scope) -> Option<Ink> {
        self.lend(asker, |b| b.ink(fill.paint, fill.opacity, fill.style, fill.bounds, scope))
    }

    fn page_marker(&mut self, asker: &mut Builder<'_>, url: &Url, spot: &Spot, scope: &Scope) -> Option<Group> {
        self.lend(asker, |b| b.marker(url, spot, scope))
    }
}

impl Builder<'_> {
    /// Sigue por donde iba otro: con lo que le queda por gastar y a la misma profundidad.
    pub fn take_over(&mut self, other: &Builder<'_>) {
        (self.left, self.depth, self.pictures) = (other.left, other.depth, other.pictures);
    }

    fn lend<T>(&mut self, asker: &mut Builder<'_>, work: impl FnOnce(&mut Self) -> T) -> T {
        let (depth, pictures) = (self.depth, self.pictures);
        self.take_over(asker);
        let out = work(self);
        (self.depth, self.pictures) = (depth, pictures);
        asker.left = self.left;
        out
    }

    /// Hace algo en la página, si esa dirección es suya. `None` si no lo es.
    pub fn in_page<T>(&mut self, url: &Url, work: impl FnOnce(&mut dyn Page, &mut Self) -> T) -> Option<T> {
        let lender = self.lender.take_if(|lender| lender.has_lent(url))?;
        let out = work(&mut *lender.page, self);
        self.lender = Some(lender);
        Some(out)
    }
}
