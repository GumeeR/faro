//! Un dibujo que se puede desplazar sin volver a preguntar a la página.
//!
//! Lleva lo que se ve y lo que hay alrededor, y de cada cosa sabe con qué se mueve. Así, mientras la página está ocupada, otro hilo la desplaza.

use std::sync::Arc;

use faro_base::{Lu, Point, Rect, Size};
use faro_dom::NodeId;
use faro_layout::BoxId;

use crate::list::DisplayList;
use crate::painter::{Scene, write};
use crate::sheet::Sheet;

/// Una caja con barra de un [`Roll`], o la ventana.
#[derive(Clone, PartialEq, Debug)]
pub struct Scroller {
    /// De quién es. La ventana es la del documento.
    pub node: NodeId,
    /// En cuál de las otras está. Va siempre antes que ella.
    pub parent: Option<usize>,
    /// Por dónde iba al escribir el dibujo.
    pub offset: Point<Lu>,
    /// Entre qué puntos se puede mover.
    pub min: Point<Lu>,
    /// Ver [`min`](Self::min).
    pub max: Point<Lu>,
    /// Si la persona la puede mover a lo ancho y a lo alto. Con `overflow: hidden` solo la mueven los guiones.
    pub is_for_person: [bool; 2],
    /// Si se queda, a lo ancho y a lo alto, con el movimiento que le sobra en vez de dárselo a la de fuera (`overscroll-behavior`).
    pub keeps_rest: [bool; 2],
    /// Se puede mover sin la página. Si no, hay algo que al moverse cambia de otra manera, y tiene que volver a dibujarlo ella.
    pub is_free: bool,
}

/// Lo que se ve de una página y lo que hay alrededor.
///
/// Copiarlo no cuesta nada, y se puede usar desde varios hilos a la vez.
#[derive(Clone, Debug)]
pub struct Roll {
    kind: Kind,
    /// La hora a la que se mira, en milisegundos. `None` si a la que se escribió.
    at: Option<f64>,
}

#[derive(Clone, Debug)]
enum Kind {
    /// Ya se sabe dónde está todo.
    Fixed(DisplayList),
    Written(Arc<Sheet>),
}

/// Escribe lo que se ve de una página con `margin` de más por cada lado.
///
/// Cada caja con barra se podrá desplazar esa distancia desde donde está, a la vez que las demás, sin que falte nada. Más allá se sigue viendo el fondo de
/// la página, pero no lo que haya encima.
///
/// `asked` son los elementos en los que hay que preguntar a la página antes de mover nada, con todo lo que cuelga de ellos: ver [`Roll::asks`].
pub fn unroll(scene: &Scene<'_>, margin: Size, asked: &[NodeId]) -> Roll {
    Roll::written(write(scene, margin, asked))
}

impl Roll {
    /// Uno que no se puede mover, con lo que haya en una lista.
    pub fn fixed(list: DisplayList) -> Roll {
        Roll { kind: Kind::Fixed(list), at: None }
    }

    pub(crate) fn written(sheet: Sheet) -> Roll {
        Roll { kind: Kind::Written(Arc::new(sheet)), at: None }
    }

    fn sheet(&self) -> Option<&Sheet> {
        if let Kind::Written(sheet) = &self.kind { Some(sheet) } else { None }
    }

    /// El mismo a otra hora, en milisegundos del reloj de la página: lo que se mueve solo está donde le toca entonces.
    pub fn at(&self, hour: f64) -> Roll {
        Roll { kind: self.kind.clone(), at: Some(hour) }
    }

    /// Cuándo cambia, sin que nadie lo mueva, algo de lo que se ve con cada caja en esa posición. Es la hora a la que se mira si hay algo que no para, y
    /// `None` si todo lo que se ve está quieto.
    pub fn next_move(&self, offsets: &[Point<Lu>]) -> Option<f64> {
        let sheet = self.sheet().filter(|sheet| !sheet.moves.is_empty())?;
        sheet.next_move(offsets, self.at.unwrap_or(sheet.hour))
    }

    /// Las cajas que lleva y se mueven solas, y si lo hacen de verdad: de las que no, se sigue encargando la página. Puede salir alguna repetida.
    pub fn moving(&self) -> impl Iterator<Item = (BoxId, bool)> {
        let sheet = self.sheet();
        let moves = sheet.map_or(&[][..], |sheet| &sheet.moves).iter().map(|moving| (moving.id, !moving.is_held));
        moves.chain(sheet.map_or(&[][..], |sheet| &sheet.refused).iter().map(|id| (*id, false)))
    }

    /// Lo que se puede mover, de fuera adentro. La primera es la ventana.
    pub fn scrollers(&self) -> &[Scroller] {
        self.sheet().map_or(&[], |sheet| &sheet.scrollers)
    }

    /// Lo que se ve con cada caja en esa posición: una por cada una de [`scrollers`](Self::scrollers), y las que falten, donde estaban.
    ///
    /// Cada posición se ajusta a lo que se puede mover la caja y a píxeles enteros de la pantalla. Las que no son [libres](Scroller::is_free) se quedan
    /// donde estaban.
    pub fn through(&self, offsets: &[Point<Lu>]) -> DisplayList {
        match &self.kind {
            Kind::Fixed(list) => list.clone(),
            Kind::Written(sheet) => sheet.through(offsets, self.at),
        }
    }

    /// Verdadero si con cada caja en esa posición se ve justo lo mismo que dibujando allí la página. Lo que lleva una caja `sticky` se ajusta a los píxeles
    /// según dónde haya quedado: recién pegada, o recién suelta, puede haber algo a un píxel de su sitio hasta que se vuelva a escribir.
    pub fn is_exact(&self, offsets: &[Point<Lu>]) -> bool {
        self.sheet().is_none_or(|sheet| sheet.is_exact(offsets))
    }

    /// Cuánto se ha movido en la ventana lo que hay dentro de una caja, con cada una en esa posición, desde que se escribió el dibujo.
    pub fn shift(&self, scroller: usize, offsets: &[Point<Lu>]) -> Point {
        let Some((sheet, track)) = self.sheet().and_then(|sheet| Some((sheet, sheet.tracks.get(scroller)?))) else {
            return Point::default();
        };
        let at = |offsets: &[Point<Lu>]| {
            sheet.raise(track.content, Point::default(), &sheet.matrices(offsets, self.at)).unwrap_or_default()
        };
        at(offsets) - at(&[])
    }

    /// Por dónde se ve lo que hay dentro de una caja, con cada una en esa posición. `None` si no se ve.
    pub fn port(&self, scroller: usize, offsets: &[Point<Lu>]) -> Option<Rect> {
        let sheet = self.sheet()?;
        let track = sheet.tracks.get(scroller)?;
        let spaces = sheet.matrices(offsets, self.at);
        let seen = track.ports.iter().map(|port| sheet.limit(*port, &spaces)).reduce(|a, b| a.union(&b))?;
        (!seen.is_empty()).then_some(seen)
    }

    /// Verdadero si en un punto de la ventana, con cada caja en esa posición, puede haber algo por lo que haya que preguntar. Puede sobrar, nunca faltar.
    pub fn asks(&self, offsets: &[Point<Lu>], at: Point) -> bool {
        self.sheet().is_some_and(|sheet| sheet.asks(offsets, self.at, at))
    }

    /// La caja más interior que hay en un punto de la ventana, con cada una en esa posición. Solo mira dónde se ve cada una: algo que la tape y no se mueva
    /// con ella no cuenta.
    pub fn under(&self, offsets: &[Point<Lu>], at: Point) -> Option<usize> {
        let sheet = self.sheet()?;
        let spaces = sheet.matrices(offsets, self.at);
        // Las de dentro, y las que van por encima, están después.
        let is_there = |i: &usize| sheet.tracks[*i].ports.iter().any(|port| sheet.lets_see(*port, at, &spaces));
        (0..sheet.tracks.len()).rev().find(is_there)
    }
}
