//! En qué parte de las líneas está cada caja en línea y cada texto.
//!
//! Las líneas dicen qué cajas hay en ellas, pero no al revés. Una página que pregunta por la posición de cada uno de diez mil `<span>` de un
//! párrafo, o que los pinta uno a uno porque son `position: relative`, recorrería el párrafo entero diez mil veces.

use std::sync::OnceLock;

use faro_base::{Lu, Point, Rect};

use crate::tree::{BoxId, InlineFragment, LayoutTree, Line, LineItem};

/// Los trozos de todas las cajas que hay en unas líneas. Se ordenan la primera vez que alguien pregunta, y valen mientras las líneas sean las mismas,
/// aunque se muevan.
#[derive(Clone, Debug, Default)]
pub(crate) struct Places(OnceLock<Vec<Place>>);

/// Dónde está un trozo. Se ordenan por caja y, dentro de ella, como están en las líneas.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
struct Place {
    id: BoxId,
    line: u32,
    /// Es de los que tapan los puntos suspensivos, que van delante.
    is_shown: bool,
    item: u32,
}

impl Places {
    /// Las cajas han cambiado de número, pero no de orden.
    pub fn renumber(&mut self, change: impl Fn(&mut BoxId)) {
        self.0.get_mut().into_iter().flatten().for_each(|place| change(&mut place.id));
    }

    fn of<'a>(&'a self, lines: &[Line], id: BoxId) -> &'a [Place] {
        let all = self.0.get_or_init(|| {
            let mut all = Vec::with_capacity(lines.iter().map(|l| l.items.len() + l.concealed.len()).sum());
            for (n, line) in lines.iter().enumerate() {
                for (items, is_shown) in [(&line.concealed, false), (&line.items, true)] {
                    all.extend(items.iter().enumerate().filter_map(|(i, item)| {
                        let id = match item {
                            LineItem::Text(text) => text.id,
                            LineItem::Inline(fragment) => fragment.id,
                            LineItem::Atomic(_) => return None,
                        };
                        Some(Place { id, line: n as u32, is_shown, item: i as u32 })
                    }));
                }
            }
            all.sort_unstable();
            all
        });
        let from = all.partition_point(|place| place.id < id);
        let count = all[from..].partition_point(|place| place.id == id);
        &all[from..from + count]
    }
}

impl LayoutTree {
    /// Cambia las líneas de una caja.
    pub(crate) fn set_lines(&mut self, id: BoxId, lines: Vec<Line>) {
        self[id].places = Places::default();
        self[id].lines = lines;
    }

    /// Los trozos de una caja en línea o de un texto que se ven en las líneas de su contenedor: qué línea, y qué elemento de ella.
    pub fn places(&self, id: BoxId) -> impl Iterator<Item = (usize, usize)> + '_ {
        let places = self.container(id).map_or(&[][..], |c| self[c].places.of(&self[c].lines, id));
        places.iter().filter(|place| place.is_shown).map(|place| (place.line as usize, place.item as usize))
    }

    /// Las cajas en línea en las que está un elemento de una línea de `owner`, de fuera adentro, y dónde acaba cada una dentro de la línea. `id` es
    /// la caja de ese elemento.
    pub fn open_at(&self, owner: BoxId, line: usize, item: usize, id: BoxId) -> Vec<(&InlineFragment, usize)> {
        let items = &self[owner].lines[line].items;
        let around = self.ancestors(id).take_while(|a| *a != owner);
        let mut open: Vec<(&InlineFragment, usize)> = around
            .filter_map(|a| {
                let places = self[owner].places.of(&self[owner].lines, a);
                let from = places.partition_point(|place| (place.line as usize) < line);
                let here = places[from..].iter().take_while(|place| place.line as usize == line);
                here.filter(|place| place.is_shown).find_map(|place| match &items[place.item as usize] {
                    LineItem::Inline(fragment) => {
                        let start = place.item as usize + 1;
                        let end = start + fragment.inside as usize;
                        (start..end).contains(&item).then_some((fragment, end))
                    }
                    _ => None,
                })
            })
            .collect();
        open.reverse();
        open
    }

    /// Los trozos de una caja en línea, de un texto o de un `<br>`, cada uno con su línea. También los que tapan los puntos suspensivos.
    pub(crate) fn pieces_in_lines(&self, id: BoxId) -> impl Iterator<Item = (&Line, &LineItem)> + '_ {
        let container = self.container(id);
        let places = container.map_or(&[][..], |c| self[c].places.of(&self[c].lines, id));
        places.iter().filter_map(move |place| {
            let line = &self[container?].lines[place.line as usize];
            let items = if place.is_shown { &line.items } else { &line.concealed };
            Some((line, &items[place.item as usize]))
        })
    }

    /// Lo que ocupa cada uno de esos trozos, con la altura a la que empieza su línea.
    pub(crate) fn fragment_lines(&self, id: BoxId) -> impl Iterator<Item = (Lu, Rect<Lu>)> + '_ {
        self.pieces_in_lines(id).filter_map(|(line, item)| match item {
            LineItem::Text(text) => Some((line.rect.y, text.rect)),
            LineItem::Inline(fragment) => Some((line.rect.y, fragment.rect)),
            LineItem::Atomic(_) => None,
        })
    }

    /// Dónde hay algo de una caja en línea posicionada, desde su primer trozo hasta el último que no está vacío, en las coordenadas de su
    /// [`whole_container`](Self::whole_container) (CSS 2 §10.1).
    pub(crate) fn inline_area(&self, inline: BoxId) -> Option<Rect<Lu>> {
        let single = [inline];
        let pieces = match self.pieces_of(inline) {
            [] => &single,
            pieces => pieces,
        };
        let is_split = pieces.len() > 1;
        let mut found: Option<(Rect<Lu>, Rect<Lu>)> = None;
        for &piece in pieces {
            let Some(lines) = self.container(piece) else { continue };
            let at = if is_split { self[lines].rect.origin() } else { Point::default() };
            for (line, item) in self.places(piece) {
                let LineItem::Inline(fragment) = &self[lines].lines[line].items[item] else { continue };
                let mut border = self[piece].border;
                border.left = if fragment.has_left { border.left } else { Lu::ZERO };
                border.right = if fragment.has_right { border.right } else { Lu::ZERO };
                let rect = fragment.rect.inset(border).translate(at);
                let is_empty = fragment.rect.width == Lu::ZERO && fragment.rect.height == Lu::ZERO;
                found = Some(match found {
                    None => (rect, rect),
                    Some((first, last)) => (first, if is_empty { last } else { rect }),
                });
            }
        }
        let (first, last) = found?;
        Some(Rect::from_edges(first.x, first.y, last.right().max(first.x), last.bottom().max(first.y)))
    }
}
