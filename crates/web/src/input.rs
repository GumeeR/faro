//! Lo que le cuentan a una página de la persona que la usa, y las posiciones del cursor y de lo seleccionado.

use faro_base::hash::HashMap;
use std::ops::Range;
use std::time::Duration;

use faro_base::{Color, Lu, Point, Rect};
use faro_css::values::{Direction, TextAlign};
use faro_dom::{NodeId, Position, names};
use faro_layout::BoxKind;

use crate::core::Core;
use crate::fields::{self, input_type};
use crate::pickers::{Calendar, Suggestion};

/// Las teclas que se mantienen pulsadas a la vez que otra cosa.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Modifiers {
    /// ⇧
    pub shift: bool,
    /// ⌃
    pub control: bool,
    /// ⌥
    pub alt: bool,
    /// ⌘
    pub meta: bool,
}

impl Modifiers {
    /// Como las entiende la parte escrita en JavaScript.
    pub(crate) fn bits(self) -> u32 {
        u32::from(self.shift) | u32::from(self.control) << 1 | u32::from(self.alt) << 2 | u32::from(self.meta) << 3
    }
}

/// Algo que ha hecho el ratón.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mouse {
    /// Se ha movido.
    Move,
    /// Se ha pulsado un botón: 0 es el principal, 1 la rueda y 2 el secundario.
    Down {
        /// Cuál.
        button: u8,
        /// 1 en un clic normal, 2 en uno doble, 3 en uno triple.
        clicks: u32,
    },
    /// Se ha soltado.
    Up {
        /// Cuál.
        button: u8,
        /// Los de la pulsación.
        clicks: u32,
    },
    /// Ha salido de la página.
    Leave,
}

/// Lo que ha hecho la rueda, o unos dedos en el panel táctil.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Wheel {
    /// El número de su gesto. Los pasos de uno son todos para quien estaba bajo el ratón al empezar, y mueven la misma caja. Con 0, va por su cuenta.
    pub gesture: u64,
    /// Dónde estaba el ratón, en la ventana.
    pub at: Point,
    /// Lo que pide mover, en píxeles.
    pub delta: Point,
    /// Las muescas que son. La página las pregunta con `wheelDelta`.
    pub notches: Point,
    /// Va a saltos, así que lo que mueva tiene que llegar poco a poco.
    pub is_smooth: bool,
    /// Si pasa esto sin que llegue otro paso, se acabó. Ninguno si cuando se acabe lo va a decir [`Page::lift`](crate::Page::lift).
    pub pause: Option<Duration>,
    /// Las teclas pulsadas.
    pub modifiers: Modifiers,
}

impl Wheel {
    /// Los píxeles de una muesca, como en Chromium.
    pub const NOTCH: f32 = 40.0;

    /// Lo de unos dedos, que se mueve tal cual.
    pub fn fine(at: Point, delta: Point, modifiers: Modifiers) -> Wheel {
        let notches = Point::new(delta.x / Wheel::NOTCH, delta.y / Wheel::NOTCH);
        Wheel { gesture: 0, at, delta, notches, is_smooth: false, pause: None, modifiers }
    }
}

/// Lo que ha pasado al mover la rueda.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Wheeled {
    /// La página se ha encargado ella.
    Taken,
    /// Mueve esta caja con barra. Ninguna si es de un marco.
    Moved(Option<NodeId>),
    /// Nada: no había a dónde ir.
    Nothing,
}

impl Wheeled {
    /// Ha servido para algo.
    pub fn is_done(self) -> bool {
        self != Wheeled::Nothing
    }
}

/// Lo que movería la rueda en un punto de la ventana.
#[derive(Clone, PartialEq, Eq, Default, Debug)]
pub struct Slope {
    /// Las cajas con barra que hay ahí, de dentro afuera. La ventana es la del documento.
    pub chain: Vec<NodeId>,
    /// Antes de mover nada hay que preguntarle a la página con [`Page::wheel`](crate::Page::wheel): alguien escucha la rueda y puede quedársela, hay un
    /// marco que la aprovecharía, o el último rollo no dice lo mismo que ella de esas cajas.
    pub asks: bool,
}

/// Algo que la rueda mueve sin esperar a la página.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Glide {
    /// Lo que ha hecho la rueda. Nada en los pasos que van después de una muesca, hasta que llega.
    pub wheel: Option<Wheel>,
    /// La caja con barra que mueve. La ventana es la del documento.
    pub node: NodeId,
    /// Lo que la ha movido ya, que puede ser menos de lo que se pedía.
    pub by: Point<Lu>,
}

/// Una orden de edición.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Edit {
    /// Copiar.
    Copy,
    /// Cortar.
    Cut,
    /// Pegar.
    Paste,
    /// Seleccionarlo todo.
    SelectAll,
    /// Deshacer.
    Undo,
    /// Rehacer.
    Redo,
}

impl Edit {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Edit::Copy => "copy",
            Edit::Cut => "cut",
            Edit::Paste => "paste",
            Edit::SelectAll => "selectAll",
            Edit::Undo => "undo",
            Edit::Redo => "redo",
        }
    }
}

/// La raya que dice dónde se escribe, en las coordenadas de la ventana.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Caret {
    /// Dónde está.
    pub rect: Rect,
    /// De qué color.
    pub color: Color,
    /// La caja con barra con la que se mueve. Ninguna si al desplazar la página se queda donde está.
    pub scroller: Option<NodeId>,
}

/// Algo que la página pide abrir por encima de ella. Lo enseña quien la enseña a ella.
#[derive(Clone, PartialEq, Debug)]
pub enum Popup {
    /// La lista de un `<select>`. Lo elegido se dice con [`Page::choose`](crate::Page::choose).
    Options {
        /// El `<select>`.
        node: NodeId,
        /// Lo que ocupa en la ventana.
        rect: Rect,
        /// Las opciones, en orden.
        options: Vec<Choice>,
        /// La que está elegida.
        selected: Option<usize>,
    },
    /// El calendario, o la lista de horas, de un campo de fecha. Lo elegido se dice con [`Page::pick`](crate::Page::pick).
    Date {
        /// El `<input>`.
        node: NodeId,
        /// Lo que ocupa en la ventana.
        rect: Rect,
        /// Qué se puede elegir.
        calendar: Calendar,
        /// Lo que propone su `<datalist>`.
        suggestions: Vec<Suggestion>,
    },
    /// El selector de color. Lo elegido se dice con [`Page::pick`](crate::Page::pick), también mientras se busca.
    Color {
        /// El `<input>`.
        node: NodeId,
        /// Lo que ocupa en la ventana.
        rect: Rect,
        /// El de ahora, como `#rrggbb`.
        value: String,
        /// Los que propone su `<datalist>`.
        suggestions: Vec<Suggestion>,
    },
    /// Lo que se propone en un campo de texto mientras se escribe. El teclado sigue siendo de la página, que manda la lista otra vez cada vez que
    /// cambia: vacía si hay que quitarla. Pulsar en una se dice con [`Page::pick`](crate::Page::pick).
    Suggestions {
        /// El `<input>`.
        node: NodeId,
        /// Lo que ocupa en la ventana.
        rect: Rect,
        /// Lo que se propone.
        suggestions: Vec<Suggestion>,
        /// La que está marcada.
        selected: Option<usize>,
    },
    /// El selector de archivos. Lo elegido se dice con [`Page::give_files`](crate::Page::give_files).
    Files {
        /// El `<input type=file>`.
        node: NodeId,
        /// Se puede elegir más de uno.
        is_multiple: bool,
    },
}

impl Popup {
    /// El elemento que lo pide.
    pub(crate) fn node(&self) -> NodeId {
        match self {
            Popup::Options { node, .. }
            | Popup::Date { node, .. }
            | Popup::Color { node, .. }
            | Popup::Suggestions { node, .. }
            | Popup::Files { node, .. } => *node,
        }
    }
}

/// Una opción de una lista.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Choice {
    /// Lo que se lee.
    pub label: String,
    /// No se puede elegir.
    pub is_disabled: bool,
    /// El título de su grupo.
    pub group: Option<String>,
}

/// La posición en bytes de una que está en unidades UTF-16.
pub(crate) fn byte_at(text: &str, units: usize) -> usize {
    let mut seen = 0;
    for (at, c) in text.char_indices() {
        if seen >= units {
            return at;
        }
        seen += c.len_utf16();
    }
    text.len()
}

/// Y al revés.
pub(crate) fn units_at(text: &str, byte: usize) -> usize {
    text.char_indices().take_while(|(at, _)| *at < byte).map(|(_, c)| c.len_utf16()).sum()
}

/// Lo que se ve en un campo de texto y cómo se corresponde con lo que vale.
struct Shown {
    text: String,
    is_masked: bool,
}

/// Lo que ocupa cada círculo de una contraseña.
const DOT: usize = '•'.len_utf8();

impl Shown {
    fn byte(&self, units: usize) -> usize {
        let byte = byte_at(&self.text, units);
        if self.is_masked { self.text[..byte].chars().count() * DOT } else { byte }
    }

    fn units(&self, byte: usize) -> usize {
        if self.is_masked {
            self.text.chars().take(byte / DOT).map(char::len_utf16).sum()
        } else {
            units_at(&self.text, byte)
        }
    }
}

impl Core {
    fn shown(&self, field: NodeId) -> Shown {
        let is_masked = self.document.is_html(field, &names::INPUT) && input_type(&self.document, field) == "password";
        Shown { text: self.fields.typed(&self.document, field), is_masked }
    }

    /// El sitio del texto más cercano a un punto de la ventana: el nodo y la posición, en unidades UTF-16.
    pub fn text_at(&mut self, point: Point) -> Option<(NodeId, usize)> {
        let hit = self.first_hit(point)?;
        self.with_view(|core, view| {
            let found = view.tree.text_position_near(hit.id, hit.local)?;
            let text = core.document.text(found.node)?;
            Some((found.node, units_at(text, found.offset as usize)))
        })?
    }

    /// En ese punto hay letras.
    pub fn is_over_text(&mut self, point: Point) -> bool {
        let Some(hit) = self.first_hit(point) else { return false };
        self.view.as_ref().is_some_and(|view| matches!(view.tree[hit.id].kind, BoxKind::Text(_)))
    }

    /// La posición de un campo de texto más cercana a un punto, que puede estar fuera de él.
    pub fn field_at(&mut self, field: NodeId, point: Point) -> usize {
        let shown = self.shown(field);
        self.with_view(|core, view| {
            let id = view.tree.box_of(field)?;
            let area = view.tree.bounding_rect(field, &core.scroll);
            // Al arrastrar fuera del campo cuenta el borde.
            let near = |v: f32, from: f32, size: f32| v.max(from + 2.0).min(from + (size - 2.0).max(2.0));
            let inside = Point::new(near(point.x, area.x, area.width), near(point.y, area.y, area.height));
            let local = view.tree.from_viewport(id, inside, &core.scroll)?;
            let scrolled = core.scroll.get(field).to_f32();
            let local = Point::new(local.x + scrolled.x, local.y + scrolled.y);
            let found = view.tree.text_position_near(id, local).filter(|found| found.node == field)?;
            Some(shown.units(found.offset as usize))
        })
        .flatten()
        .unwrap_or(0)
    }

    /// Dónde está el cursor en una posición de un campo de texto.
    pub fn caret_in_field(&mut self, field: NodeId, units: usize) -> Rect {
        let shown = self.shown(field);
        let byte = shown.byte(units);
        self.with_view(|core, view| {
            let rects = |at: usize| view.tree.text_rects(field, at as u32..at as u32, &core.scroll);
            let height = |style: &faro_css::ComputedStyle| {
                let font = core.fonts.primary(&faro_layout::font_request(style));
                font.metrics().ascent + font.metrics().descent
            };
            let Some(id) = view.tree.box_of(field) else { return Rect::default() };
            let style = &view.tree[id].style;
            // Después de un salto de línea el cursor está ya en la siguiente, aunque aún no tenga letras.
            let is_new_line = !shown.is_masked && shown.text[..byte].ends_with('\n');
            if !is_new_line
                && !shown.text.is_empty()
                && let Some(rect) = rects(byte).last()
            {
                return *rect;
            }
            let inner = view
                .tree
                .to_viewport(id, view.tree[id].content_box(), &core.scroll)
                .first()
                .copied()
                .unwrap_or_default();
            let height = height(style);
            if !is_new_line {
                let is_line = core.document.is_html(field, &names::INPUT);
                let y = if is_line { inner.y + (inner.height - height) / 2.0 } else { inner.y };
                // Sin nada escrito, está donde saldría la primera letra.
                let rtl = *style.direction() == Direction::Rtl;
                let x = match style.text_align() {
                    TextAlign::Center | TextAlign::WebkitCenter => inner.x + inner.width / 2.0,
                    TextAlign::Right | TextAlign::WebkitRight => inner.right(),
                    TextAlign::Left | TextAlign::WebkitLeft => inner.x,
                    TextAlign::End if !rtl => inner.right(),
                    TextAlign::End => inner.x,
                    _ if rtl => inner.right(),
                    _ => inner.x,
                };
                return Rect::new(x, y, 0.0, height);
            }
            if let Some(rect) =
                rects(byte).into_iter().find(|_| byte < shown.text.len() && !shown.text[byte..].starts_with('\n'))
            {
                return rect;
            }
            let lines = shown.text[..byte].bytes().rev().take_while(|b| *b == b'\n').count();
            let start = byte - lines;
            let above = if start == 0 { None } else { rects(start).last().copied() };
            let top = above.map_or(inner.y - height, |r| r.y);
            Rect::new(inner.x, top + height * lines as f32, 0.0, height)
        })
        .unwrap_or_default()
    }

    /// Mueve lo de dentro de un campo para que se vea el cursor.
    pub fn reveal_caret(&mut self, field: NodeId, units: usize) {
        let caret = self.caret_in_field(field, units);
        let inner = self.with_view(|core, view| {
            let id = view.tree.box_of(field)?;
            // Lo de dentro se mueve; por donde se ve, no.
            let area = view.tree[id].view_box();
            view.tree.to_viewport(id, area, &core.scroll).first().copied()
        });
        let Some(inner) = inner.flatten() else { return };
        let off = |from: f32, to: f32, low: f32, high: f32| {
            if from < low {
                from - low
            } else if to > high {
                to - high
            } else {
                0.0
            }
        };
        let (dx, dy) = if self.document.is_html(field, &names::TEXTAREA) {
            let dx = off(caret.x, caret.x + 1.0, inner.x + 1.0, inner.x + inner.width - 1.0);
            (dx, off(caret.y, caret.y + caret.height, inner.y, inner.y + inner.height))
        } else if caret.x < inner.x || caret.x > inner.x + inner.width {
            // En una sola línea, si se sale va al centro: así se ve lo que tiene a los dos lados.
            (caret.x - inner.x - (inner.width / 2.0).floor(), 0.0)
        } else {
            (0.0, 0.0)
        };
        if dx != 0.0 || dy != 0.0 {
            let now = self.scroll_offset(field);
            self.scroll_node(field, Point::new(now.x + dx, now.y + dy));
        }
        self.stale = self.stale.max(faro_css::properties::Change::Paint);
    }

    /// Se empieza a escribir en un campo, o se deja. Uno de una línea vuelve entonces al principio, y mientras se escribe en él no se recorta con puntos
    /// suspensivos.
    pub fn turn_field(&mut self, field: NodeId, is_typing: bool) {
        if !self.document.is_html(field, &names::INPUT) {
            return;
        }
        // Sin poner al día nada: puede que lo estén quitando de la página.
        if !is_typing {
            self.put(field, Point::default());
        }
        let clips = |style: &faro_css::ComputedStyle| *style.text_overflow() == faro_css::values::TextOverflow::Clip;
        if self.styles.style(field).is_some_and(|style| !clips(style)) {
            self.relayout_contents(field);
        }
    }

    /// La raya del cursor, si hay dónde escribir y no hay nada seleccionado.
    pub fn caret(&mut self, focused: Option<NodeId>) -> Option<Caret> {
        let field = focused?;
        let is_field = fields::is_text(&self.document, field);
        let rect = if is_field {
            let (from, to) = self.fields.selection(field);
            let is_disabled = self.document.attr(field, &names::DISABLED).is_some();
            if from != to || is_disabled {
                return None;
            }
            let caret = self.caret_in_field(field, to);
            let area = self.with_view(|core, view| {
                let id = view.tree.box_of(field)?;
                view.tree.to_viewport(id, view.tree[id].view_box(), &core.scroll).first().copied()
            })??;
            // Al final de un texto que no cabe, la raya va sobre el último píxel del campo.
            let last = area.right() - 1.0;
            let x = if caret.x <= area.right() + 1.0 { caret.x.min(last) } else { caret.x };
            Rect { x, width: 1.0, ..caret }.intersect(&area)?
        } else {
            let (node, byte) = self.caret_at?;
            if !self.document.inclusive_ancestors(node).any(|n| n == field) {
                return None;
            }
            let rects = self.with_view(|core, view| view.tree.text_rects(node, byte..byte, &core.scroll))?;
            Rect { width: 1.0, ..*rects.last()? }
        };
        let rect = self.visible_part(field, rect)?;
        let style = self.style_of(field)?;
        let color = match style.caret_color() {
            faro_css::values::AutoOr::Auto => style.color().to_srgb(),
            faro_css::values::AutoOr::Value(color) => color.to_srgb(*style.color()),
        };
        let scroller = self.carrier(if is_field { field } else { self.caret_at?.0 });
        Some(Caret { rect, color, scroller })
    }

    /// Selecciona lo que hay entre dos puntos del documento, cada uno un nodo y una posición en él. Si son el mismo, solo es un cursor.
    pub fn select_text(&mut self, range: Option<((NodeId, usize), (NodeId, usize))>) {
        self.selected.clear();
        self.caret_at = None;
        self.stale = self.stale.max(faro_css::properties::Change::Paint);
        let Some((start, end)) = range else { return };
        let document = &self.document;
        if start == end {
            self.caret_at = document.text(start.0).map(|text| (start.0, byte_at(text, start.1) as u32));
            return;
        }
        let root = document.tree_root(start.0);
        // En un elemento, la posición es la de un hijo; tras el último, se sigue con lo que haya detrás del elemento.
        let child = |(node, at): (NodeId, usize)| document.children(node).nth(at);
        let follows = |a: NodeId, b: NodeId| document.compare_position(a, b).contains(Position::PRECEDING);
        let mut has_started = false;
        for node in document.inclusive_descendants(root) {
            if document.text(end.0).is_none() && child(end) == Some(node) {
                break;
            }
            let is_after = |(place, at): (NodeId, usize)| {
                document.text(place).is_none()
                    && child((place, at)).is_none()
                    && node != place
                    && !document.inclusive_ancestors(node).any(|n| n == place)
            };
            if has_started && is_after(end) && follows(node, end.0) {
                break;
            }
            has_started |= node == start.0 && document.text(start.0).is_some()
                || document.text(start.0).is_none() && child(start) == Some(node)
                || is_after(start) && follows(node, start.0);
            let Some(text) = document.text(node).filter(|_| has_started) else { continue };
            let from = if node == start.0 { byte_at(text, start.1) } else { 0 };
            let to = if node == end.0 { byte_at(text, end.1) } else { text.len() };
            if from < to {
                self.selected.insert(node, from as u32..to as u32);
            }
            if node == end.0 {
                break;
            }
        }
    }

    /// Lo que se está componiendo: en qué campo o nodo de texto, y de dónde a dónde en unidades UTF-16.
    pub fn set_composing(&mut self, range: Option<(NodeId, usize, usize)>) {
        self.composing = range.map(|(node, from, to)| {
            let bytes = match self.document.text(node) {
                Some(text) => (byte_at(text, from), byte_at(text, to)),
                None => {
                    let shown = self.shown(node);
                    (shown.byte(from), shown.byte(to))
                }
            };
            (node, bytes.0 as u32..bytes.1 as u32)
        });
        self.stale = self.stale.max(faro_css::properties::Change::Paint);
    }

    /// Lo seleccionado de un nodo de texto o, si es un campo, de lo que hay en él.
    pub fn selected_in(&self, node: NodeId) -> Option<Range<u32>> {
        if let Some(range) = self.selected.get(&node) {
            return Some(range.clone());
        }
        let (from, to) = self.fields.selection(node);
        let is_field = from != to && self.focused == Some(node) && fields::is_text(&self.document, node);
        is_field.then(|| {
            let shown = self.shown(node);
            shown.byte(from) as u32..shown.byte(to) as u32
        })
    }

    /// Las opciones de una lista, para enseñarlas.
    pub fn options_popup(&mut self, node: NodeId) -> Popup {
        let rect = self.bounding_rect(node);
        let document = &self.document;
        let list = fields::options(document, node);
        let chosen = self.fields.selected(document, node);
        let selected = list.iter().position(|o| Some(*o) == chosen);
        let clean = |text: &str| text.split_ascii_whitespace().collect::<Vec<_>>().join(" ");
        let options = list
            .iter()
            .map(|&option| {
                let own = document.attr(option, &names::LABEL).map(str::to_owned);
                let group = document.parent(option).filter(|p| document.is_html(*p, &names::OPTGROUP));
                let is_off = |n: NodeId| document.attr(n, &names::DISABLED).is_some();
                Choice {
                    label: clean(&own.unwrap_or_else(|| document.text_content(option).unwrap_or_default())),
                    is_disabled: is_off(option) || group.is_some_and(is_off),
                    group: group.map(|g| clean(document.attr(g, &names::LABEL).unwrap_or(""))),
                }
            })
            .collect();
        Popup::Options { node, rect, options, selected }
    }
}

/// Lo que está seleccionado, por nodos.
pub(crate) type Selected = HashMap<NodeId, Range<u32>>;
