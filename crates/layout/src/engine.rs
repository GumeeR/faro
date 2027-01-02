//! El motor: reparte el trabajo entre los algoritmos y recuerda lo ya medido.
//!
//! # Cómo se maqueta una caja
//!
//! Cada caja que establece su propio **contexto de formato** (un flotante, un `inline-block`, un elemento flexible, una celda, un
//! contenedor `flex`…) se maqueta con independencia de lo que tenga alrededor. Quien la contiene decide cuánto sitio hay ([`Space`]) y
//! llama a:
//!
//! - [`Engine::layout`] **una sola vez**, la definitiva: coloca todo lo que hay dentro y devuelve sus medidas ([`Outcome`]).
//! - [`Engine::measure`] antes, tantas veces como haga falta: solo interesa el resultado, que se recuerda.
//! - [`Engine::intrinsic`] y [`Engine::contribution`] para saber cuánto ocupa como poco y como mucho sin elegir todavía un ancho.
//!
//! Las que no lo establecen (un `<p>` corriente dentro de un `<div>`) comparten flotantes y márgenes con su contenedor, y las maqueta
//! [`block`] por dentro.
//!
//! La regla de una sola llamada definitiva es la que evita que cada nivel de `flex` anidado multiplique el trabajo por dos: las medidas
//! de prueba salen de la memoria a partir de la primera.
//!
//! # Quién escribe qué
//!
//! | Campo de [`LayoutBox`] | Lo escribe |
//! |---|---|
//! | `rect.width`, `rect.height`, `border`, `padding`, `margin` | el motor, al terminar la caja |
//! | `rect.x`, `rect.y` | quien la contiene, con [`Engine::place`] |
//! | márgenes `auto` ya repartidos | quien la contiene |
//! | `lines` | [`inline`] |
//! | `scrollable` | [`overflow`], cuando todo está colocado |
//! | `sticky` | [`overflow`] |

use faro_base::hash::HashMap;
use std::ops::{Index, IndexMut, Range};
use std::rc::Rc;
use std::sync::Arc;

use faro_base::{Lu, Point, Rect, Sides, Size};
use faro_css::ComputedStyle;
use faro_css::values::{AutoOr, BoxSize, Clear, PositionScheme, SizeKeyword};
use faro_dom::Document;
use faro_font::FontContext;

use crate::anchored::{self, Around};
use crate::block::FillAnswer;
use crate::grid::Lent;
use crate::inline::{Paragraph, TextMemory};
use crate::sizing::{self, Edges};
use crate::table::Table;
use crate::tree::{BoxId, BoxKind, LayoutBox, LayoutTree, Source, Traits};
use crate::trim::Trim;
use crate::{absolute, block, columns, fieldset, flex, grid, inline, replaced, table};

/// El sitio que un contenedor ofrece a una caja.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Space {
    /// Ancho para la caja de margen.
    pub width: Lu,
    /// Alto para la caja de margen, si está limitado. Solo lo usan `stretch` y los contenedores flexibles en columna.
    pub height: Option<Lu>,
    /// Base de los porcentajes: la caja de contenido del bloque contenedor. El alto falta si depende de su contenido, y entonces una altura
    /// en porcentaje vale `auto`.
    pub percent: Size<Option<Lu>>,
    /// Medida de la caja de **borde** que impone el contenedor, diga lo que diga el estilo.
    pub forced: Size<Option<Lu>>,
    /// Los porcentajes de altura de los hijos se pueden referir a la altura impuesta. Una celda de tabla estirada, no.
    pub forced_height_is_definite: bool,
    /// Con ancho `auto` se ajusta a su contenido en vez de llenar el sitio.
    pub shrink: bool,
    /// Su `height` no cuenta: se quiere saber cuánto mide lo que lleva dentro.
    pub ignores_height: bool,
    /// Su `aspect-ratio` tampoco, así que lo de dentro no tiene a qué referir sus porcentajes de alto.
    pub ignores_ratio: bool,
}

impl Space {
    /// El de un hijo corriente: `width` de ancho y porcentajes referidos a `percent`.
    pub fn new(width: Lu, percent: Size<Option<Lu>>) -> Space {
        Space {
            width,
            height: None,
            percent,
            forced: Size::new(None, None),
            forced_height_is_definite: true,
            shrink: false,
            ignores_height: false,
            ignores_ratio: false,
        }
    }

    /// El mismo, ajustándose al contenido.
    #[must_use]
    pub fn shrinking(mut self) -> Space {
        self.shrink = true;
        self
    }

    /// El mismo, con el ancho de la caja de borde ya decidido.
    #[must_use]
    pub fn with_width(mut self, width: Lu) -> Space {
        self.forced.width = Some(width);
        self
    }

    /// El mismo, con el alto de la caja de borde ya decidido.
    #[must_use]
    pub fn with_height(mut self, height: Lu, definite: bool) -> Space {
        self.forced.height = Some(height);
        self.forced_height_is_definite = definite;
        self
    }
}

/// Alturas de la primera y la última línea base, desde el borde superior de la caja de borde.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub(crate) struct Baselines {
    pub first: Option<Lu>,
    pub last: Option<Lu>,
}

impl Baselines {
    /// Las mismas, vistas desde un origen que está `dy` más arriba.
    #[must_use]
    pub fn shifted(self, dy: Lu) -> Baselines {
        Baselines { first: self.first.map(|b| b + dy), last: self.last.map(|b| b + dy) }
    }

    /// Añade las de algo que está más abajo.
    pub fn extend(&mut self, below: Baselines) {
        self.first = self.first.or(below.first);
        self.last = below.last.or(self.last);
    }
}

/// Lo que ha resultado de maquetar una caja.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub(crate) struct Outcome {
    /// Caja de borde.
    pub size: Size<Lu>,
    pub baselines: Baselines,
}

/// Una caja de la que ya se saben el ancho y, a veces, el alto. Es lo que recibe cada algoritmo.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Frame {
    pub id: BoxId,
    /// Márgenes, bordes y rellenos.
    pub edges: Edges,
    /// Ancho de la caja de contenido.
    pub width: Lu,
    /// Alto de la caja de contenido, si no depende de lo que lleva dentro.
    pub height: Option<Lu>,
    /// Base de los porcentajes de altura de los hijos. No siempre es `height`: una celda estirada no la da, y una caja con `aspect-ratio` la da
    /// aunque luego pueda crecer.
    pub percent_height: Option<Lu>,
    /// Límites del alto de la caja de contenido.
    pub min_height: Lu,
    pub max_height: Lu,
}

impl Frame {
    /// Borde y relleno de cada lado.
    pub fn insets(&self) -> Sides<Lu> {
        self.edges.border + self.edges.padding
    }

    /// Esquina de la caja de contenido, vista desde la de borde.
    pub fn content_origin(&self) -> Point<Lu> {
        let insets = self.insets();
        Point::new(insets.left, insets.top)
    }

    /// Alto definitivo de la caja de contenido cuando lo que lleva dentro mide `auto`.
    pub fn used_height(&self, auto: Lu) -> Lu {
        self.height.unwrap_or_else(|| auto.min(self.max_height).max(self.min_height))
    }

    /// Base de los porcentajes de los hijos.
    pub fn percent(&self) -> Size<Option<Lu>> {
        Size::new(Some(self.width), self.percent_height)
    }

    /// El sitio de un hijo que puede ocupar todo el ancho.
    pub fn child_space(&self) -> Space {
        Space::new(self.width, self.percent())
    }
}

/// Lo que ocupa el contenido de una caja.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub(crate) struct Filled {
    /// Alto que necesita la caja de contenido.
    pub height: Lu,
    /// Desde el borde superior de la caja de **borde**.
    pub baselines: Baselines,
}

/// Anchos que puede tomar una caja según su contenido.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub(crate) struct MinMax {
    /// El menor en el que nada se sale (`min-content`).
    pub min: Lu,
    /// El menor en el que ninguna línea se parte (`max-content`).
    pub max: Lu,
}

impl MinMax {
    /// Los dos iguales.
    pub fn both(width: Lu) -> MinMax {
        MinMax { min: width, max: width }
    }

    /// El que se usa cuando hay `available` de sitio: ni menos que el mínimo ni más que el máximo (`fit-content`).
    pub fn fit(self, available: Lu) -> Lu {
        available.min(self.max).max(self.min)
    }

    /// Los mayores de los dos: cosas que van una debajo de otra.
    #[must_use]
    pub fn stack(self, other: MinMax) -> MinMax {
        MinMax { min: self.min.max(other.min), max: self.max.max(other.max) }
    }
}

impl std::ops::Add<Lu> for MinMax {
    type Output = MinMax;
    fn add(self, extra: Lu) -> MinMax {
        MinMax { min: self.min + extra, max: self.max + extra }
    }
}

/// Lado al que se pega algo dentro de una zona más grande. `Start` es la izquierda o arriba.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum Edge {
    #[default]
    Start,
    Center,
    End,
}

/// Donde habría quedado una caja fuera del flujo si estuviera en él.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub(crate) struct StaticPosition {
    /// La zona, en las coordenadas de su [contenedor](LayoutTree::container). En un bloque es solo un punto.
    pub area: Rect<Lu>,
    /// Cómo se coloca en ella la caja de margen, a lo ancho y a lo alto.
    pub x: Edge,
    pub y: Edge,
    /// Zona de una rejilla que hace de bloque contenedor en lugar de la caja entera, en las coordenadas de la rejilla.
    pub containing: Option<Rect<Lu>>,
}

impl StaticPosition {
    /// Con la esquina superior izquierda en un punto.
    pub fn at(point: Point<Lu>) -> StaticPosition {
        StaticPosition { area: Rect::from_parts(point, Size::default()), ..StaticPosition::default() }
    }
}

/// Lo que se recuerda de una caja: lo que se le ha preguntado desde fuera, y lo que ha contestado.
#[derive(Clone, Default, Debug)]
pub(crate) struct Memo {
    /// Resultados anteriores. Una caja se prueba con tres o cuatro sitios como mucho; de ahí que baste una lista corta.
    outcomes: Vec<(Space, Outcome)>,
    /// Sitio con el que se colocó por última vez lo que hay dentro.
    last: Option<Space>,
    /// Con ese sitio quedó colocado de verdad todo lo que contiene, y no solo medido.
    is_settled: bool,
    /// Además no era una prueba: lo que está fuera del flujo también está en su sitio.
    is_final: bool,
    /// Cuánto se ha bajado el contenido después de colocarlo.
    shift: Lu,
    intrinsic: Vec<(Option<Lu>, MinMax)>,
    /// Las veces que la ha llenado su contenedor, si es un bloque corriente con líneas. La última es la definitiva.
    fills: Vec<(Frame, FillAnswer)>,
    /// Se le ha preguntado algo que no está aquí.
    is_partial: bool,
}

impl Memo {
    /// Está todo lo que se le ha preguntado a esta caja, y se le puede volver a preguntar.
    pub fn is_whole(&self, b: &LayoutBox) -> bool {
        let is_answered = if b.establishes_context() { self.last.is_some() } else { !self.fills.is_empty() };
        !self.is_partial && is_answered
    }
}

/// Lo que se apunta de cada caja mientras se maqueta.
enum PerBox<T> {
    /// De todas las de un tramo del árbol, desde la primera.
    Dense { from: usize, items: Vec<T>, other: T },
    /// Solo de las que tienen algo.
    Sparse { items: HashMap<BoxId, T>, other: T },
}

impl<T: Clone> PerBox<T> {
    fn dense(range: &Range<usize>, value: T) -> PerBox<T> {
        PerBox::Dense { from: range.start, items: vec![value.clone(); range.len()], other: value }
    }

    fn sparse(value: T) -> PerBox<T> {
        PerBox::Sparse { items: HashMap::default(), other: value }
    }
}

impl<T> Index<BoxId> for PerBox<T> {
    type Output = T;
    fn index(&self, id: BoxId) -> &T {
        match self {
            PerBox::Dense { from, items, other } => {
                let found = id.index().checked_sub(*from).and_then(|i| items.get(i));
                debug_assert!(found.is_some(), "la caja {id:?} no es de la rama");
                found.unwrap_or(other)
            }
            PerBox::Sparse { items, other } => items.get(&id).unwrap_or(other),
        }
    }
}

impl<T: Clone> IndexMut<BoxId> for PerBox<T> {
    fn index_mut(&mut self, id: BoxId) -> &mut T {
        match self {
            PerBox::Dense { from, items, other } => {
                let found = id.index().checked_sub(*from).and_then(|i| items.get_mut(i));
                debug_assert!(found.is_some(), "la caja {id:?} no es de la rama");
                found.unwrap_or(other)
            }
            PerBox::Sparse { items, other } => items.entry(id).or_insert_with(|| other.clone()),
        }
    }
}

/// Resultados que se recuerdan por caja.
const MEMO_LIMIT: usize = 8;

/// Una maquetación en marcha.
pub(crate) struct Engine<'a> {
    pub tree: LayoutTree,
    pub document: &'a Document,
    pub fonts: &'a FontContext,
    /// Cajas fuera del flujo de las que cada una es bloque contenedor, en el orden del árbol.
    out_of_flow: PerBox<Vec<BoxId>>,
    /// Cajas con alguna fuera del flujo cuyo bloque contenedor está dentro de ellas.
    holds_out_of_flow: PerBox<bool>,
    tables: HashMap<BoxId, Rc<Table>>,
    paragraphs: HashMap<BoxId, Paragraph>,
    memory: &'a mut TextMemory,
    /// Solo se vuelve a colocar lo que ha cambiado: hay que apuntar por dónde se pasa.
    is_along: bool,
    /// Se está probando: lo que está fuera del flujo no cambia ninguna medida y se deja para la definitiva.
    measuring: bool,
    /// Cuántas cosas se han dado por buenas al medir sin dejarlas en su sitio.
    unsettled: u64,
    /// Alguna caja de la rama se coloca respecto a otra de fuera.
    has_escapes: bool,
}

impl<'a> Engine<'a> {
    pub fn new(
        mut tree: LayoutTree,
        document: &'a Document,
        fonts: &'a FontContext,
        memory: &'a mut TextMemory,
    ) -> Engine<'a> {
        memory.start(fonts);
        let all = 0..tree.len();
        (tree.memos, tree.letters) = (vec![None; tree.len()], vec![None; tree.len()]);
        tree.take_stock(all.clone());
        let tables = table::prepare(&mut tree, document, all.clone());
        Engine::with(tree, all, tables, document, fonts, memory)
    }

    /// Uno que vuelve a colocar una página ya maquetada en la que ha cambiado algo. Lo que se sepa de una caja está en el árbol; de las que han
    /// cambiado, y de las que las contienen, no se sabe nada.
    pub fn along(
        tree: LayoutTree,
        document: &'a Document,
        fonts: &'a FontContext,
        memory: &'a mut TextMemory,
    ) -> Engine<'a> {
        let (out_of_flow, holds_out_of_flow) = (PerBox::sparse(Vec::new()), PerBox::sparse(false));
        let mut engine = Engine {
            document,
            fonts,
            out_of_flow,
            holds_out_of_flow,
            tables: HashMap::default(),
            paragraphs: HashMap::default(),
            memory,
            is_along: true,
            measuring: false,
            unsettled: 0,
            has_escapes: false,
            tree,
        };
        engine.note_out_of_flow(0..engine.tree.len());
        engine
    }

    /// Un motor que solo va a maquetar lo que contiene una caja.
    pub fn for_branch(
        tree: LayoutTree,
        id: BoxId,
        document: &'a Document,
        fonts: &'a FontContext,
        memory: &'a mut TextMemory,
    ) -> Engine<'a> {
        let branch = tree.branch(id);
        Engine::with(tree, branch, HashMap::default(), document, fonts, memory)
    }

    fn with(
        tree: LayoutTree,
        range: Range<usize>,
        tables: HashMap<BoxId, Rc<Table>>,
        document: &'a Document,
        fonts: &'a FontContext,
        memory: &'a mut TextMemory,
    ) -> Engine<'a> {
        let mut engine = Engine {
            document,
            fonts,
            out_of_flow: PerBox::dense(&range, Vec::new()),
            holds_out_of_flow: PerBox::dense(&range, false),
            tables,
            paragraphs: HashMap::default(),
            memory,
            is_along: false,
            measuring: false,
            unsettled: 0,
            has_escapes: false,
            tree,
        };
        engine.note_out_of_flow(range);
        engine
    }

    /// Reparte las cajas fuera del flujo de un tramo del árbol entre las que son su bloque contenedor.
    fn note_out_of_flow(&mut self, range: Range<usize>) {
        // La de arriba de una rama la coloca quien la contiene.
        let inside = range.start + usize::from(range.start > 0)..range.end;
        let from = self.tree.adrift.partition_point(|(id, _)| id.index() < inside.start);
        let to = self.tree.adrift.partition_point(|(id, _)| id.index() < inside.end);
        for i in from..to {
            let (id, container) = self.tree.adrift[i];
            if !range.contains(&container.index()) {
                self.has_escapes = true;
                continue;
            }
            self.out_of_flow[container].push(id);
            for a in std::iter::once(container).chain(self.tree.ancestors(container)) {
                if !range.contains(&a.index()) || std::mem::replace(&mut self.holds_out_of_flow[a], true) {
                    break;
                }
            }
        }
    }

    fn known(&self, id: BoxId) -> Option<&Memo> {
        self.tree.memos[id.index()].as_deref()
    }

    fn notes(&mut self, id: BoxId) -> &mut Memo {
        self.tree.memos[id.index()].get_or_insert_default()
    }

    /// Coloca todo el documento y devuelve el árbol.
    pub fn run(mut self, around: Around<'_>) -> LayoutTree {
        let root = self.tree.root();
        let size = self.tree[root].rect.size();
        let space = Space::new(size.width, Size::new(Some(size.width), Some(size.height)))
            .with_width(size.width)
            .with_height(size.height, true);
        self.layout(root, space);
        if !self.is_along {
            crate::overflow::finish(&mut self.tree);
        }
        self.settle_anchored(around)
    }

    /// Coloca las cajas ancladas, que van después de todo lo demás, y devuelve el árbol.
    pub fn settle_anchored(mut self, around: Around<'_>) -> LayoutTree {
        if anchored::has_any(&self.tree) {
            anchored::place_all(&mut self, around);
            crate::overflow::finish_stale(&mut self.tree);
        }
        self.tree
    }

    /// Desde aquí se apunta por dónde se pasa.
    pub fn go_along(&mut self) {
        self.is_along = true;
    }

    /// Ha cambiado el estilo de una caja y no el de lo que lleva dentro: hay que volver a medirla.
    pub fn disown(&mut self, id: BoxId) {
        self.tree.memos[id.index()] = None;
        self.tree.letters[id.index()] = None;
    }

    /// Vuelve a preguntar a una caja lo mismo que la otra vez. Devuelve el árbol, y si contesta lo mismo.
    pub fn ask_again(mut self, id: BoxId, before: &Memo) -> (LayoutTree, bool) {
        let b = &self.tree[id];
        let (old, letter) = ((b.rect, b.margin, b.border, b.padding), self.tree.letters[id.index()]);
        let is_same = !self.has_escapes && self.answers_the_same(id, before);
        if is_same {
            let b = &mut self.tree[id];
            (b.rect, b.margin, b.border, b.padding) = old;
            self.tree.letters[id.index()] = letter;
        }
        (self.tree, is_same)
    }

    fn answers_the_same(&mut self, id: BoxId, before: &Memo) -> bool {
        if before.intrinsic.iter().any(|(height, widths)| self.intrinsic(id, *height) != *widths) {
            return false;
        }
        if self.tree[id].establishes_context() {
            let Some(last) = before.last else { return false };
            let others = before.outcomes.iter().filter(|(space, _)| *space != last);
            if others.into_iter().any(|(space, outcome)| self.measure(id, *space) != *outcome) {
                return false;
            }
            let outcome = self.layout(id, last);
            return before.outcomes.iter().any(|(space, known)| *space == last && *known == outcome);
        }
        // Desde entonces puede haber cambiado de número.
        let mut fills = before.fills.clone();
        fills.iter_mut().for_each(|(frame, _)| frame.id = id);
        let Some(((frame, answer), tries)) = fills.split_last() else { return false };
        if !self.tree.has_inline_content(id) {
            return false;
        }
        if tries.iter().any(|(frame, answer)| self.trying(|engine| block::fill_again(engine, frame)) != Some(*answer)) {
            return false;
        }
        if block::fill_again(self, frame) != Some(*answer) {
            return false;
        }
        self.notes(id).fills = fills;
        self.place_out_of_flow(id);
        true
    }

    /// Apunta que el contenedor de un bloque corriente lo ha llenado, y con qué resultado. `None` si no se puede repetir sin él.
    pub fn note_fill(&mut self, frame: &Frame, answer: Option<FillAnswer>) {
        let memo = self.notes(frame.id);
        let Some(answer) = answer else {
            memo.is_partial = true;
            memo.fills = Vec::new();
            return;
        };
        if memo.is_partial {
            return;
        }
        memo.fills.retain(|(known, _)| known != frame);
        if memo.fills.len() == MEMO_LIMIT {
            memo.is_partial = true;
        }
        memo.fills.push((*frame, answer));
    }

    /// Maqueta una caja con todo lo que contiene. La posición se la da después quien la contiene, con [`place`](Self::place).
    pub fn layout(&mut self, id: BoxId, space: Space) -> Outcome {
        let known = self.known(id).and_then(|memo| {
            let (_, outcome) = memo.outcomes.iter().find(|(s, _)| *s == space)?;
            Some((*outcome, memo.last == Some(space) && memo.is_settled, memo.is_final))
        });
        if self.measuring {
            if let Some((_, false, _)) = known {
                // Se sabe lo que mide, pero lo de dentro está como lo dejó otra prueba.
                self.note_unsettled();
            }
            return self.measure(id, space);
        }
        match known {
            // La última vez fue justo con este sitio: lo de dentro ya está colocado.
            Some((outcome, true, is_final)) if is_final || !self.holds_out_of_flow[id] => {
                self.set_outside(id, &space, outcome.size);
                outcome
            }
            _ => self.run_box(id, space),
        }
    }

    /// Quien la contiene le pide a una caja que recorte sus líneas por otro sitio que antes: lo que se sabía de ella ya no vale.
    pub fn set_trimmed(&mut self, id: BoxId, trimmed: Trim) {
        self.tree[id].trimmed = trimmed;
        self.tree.has_trims = true;
        self.tree.memos[id.index()] = None;
        self.tree.letters[id.index()] = None;
    }

    /// A una rejilla le cambian las pistas que usa de la que la contiene: lo que se sabía de ella con las de antes ya no vale, salvo los anchos que pide
    /// su contenido si son las mismas y solo han cambiado de sitio.
    pub fn set_lent(&mut self, id: BoxId, lent: Lent, keeps_widths: bool) {
        self.tree[id].lent = Some(Arc::new(lent));
        self.tree.letters[id.index()] = None;
        let Some(memo) = self.tree.memos[id.index()].take() else { return };
        if keeps_widths && !memo.intrinsic.is_empty() {
            let (intrinsic, is_partial) = (memo.intrinsic, memo.is_partial);
            self.tree.memos[id.index()] = Some(Box::new(Memo { intrinsic, is_partial, ..Memo::default() }));
        }
    }

    /// Se va a medir por su cuenta lo que lleva dentro una caja: habrá que volver a colocarlo.
    pub fn disturb(&mut self, id: BoxId) {
        if let Some(memo) = &mut self.tree.memos[id.index()] {
            memo.is_settled = false;
        }
    }

    /// Lo que se está midiendo tendrá que volver a colocarse aunque mida lo mismo.
    pub fn note_unsettled(&mut self) {
        self.unsettled += 1;
    }

    /// Cuántas veces se ha avisado de eso.
    pub fn unsettled(&self) -> u64 {
        self.unsettled
    }

    /// Contiene alguna caja fuera del flujo que se coloca al terminar otra que está dentro de ella, o ella misma.
    pub fn holds_out_of_flow(&self, id: BoxId) -> bool {
        self.holds_out_of_flow[id]
    }

    /// Hace algo que puede tener que repetirse: lo que se coloque solo se mide. Sin esto, con flotantes unos dentro de otros cada nivel multiplicaría
    /// las veces que se coloca lo de dentro.
    pub fn trying<R>(&mut self, work: impl FnOnce(&mut Self) -> R) -> R {
        let before = std::mem::replace(&mut self.measuring, true);
        let out = work(self);
        self.measuring = before;
        out
    }

    /// Hace algo cuando después se va a mirar dónde ha quedado lo de dentro. Si se está midiendo y hay algo que sigue como lo dejó otra prueba, se
    /// repite colocándolo de verdad.
    pub fn settled<R>(&mut self, work: impl Fn(&mut Self) -> R) -> R {
        let before = self.unsettled;
        let out = work(self);
        if !self.measuring || self.unsettled == before {
            return out;
        }
        self.measuring = false;
        let out = work(self);
        (self.measuring, self.unsettled) = (true, before);
        out
    }

    /// Lo que mediría una caja en un sitio. Lo de dentro queda colocado de cualquier manera: después hace falta [`layout`](Self::layout).
    pub fn measure(&mut self, id: BoxId, space: Space) -> Outcome {
        if let Some((_, outcome)) = self.known(id).and_then(|m| m.outcomes.iter().find(|(s, _)| *s == space)) {
            let outcome = *outcome;
            self.set_outside(id, &space, outcome.size);
            return outcome;
        }
        self.trying(|engine| engine.run_box(id, space))
    }

    /// Los márgenes y el tamaño de una caja de la que ya se sabe lo que mide: los que tiene apuntados pueden ser de otra prueba, con otro ancho.
    fn set_outside(&mut self, id: BoxId, space: &Space, size: Size<Lu>) {
        let b = &mut self.tree[id];
        b.margin = sizing::edges(b, space.percent.width).margin;
        (b.rect.width, b.rect.height) = (size.width, size.height);
    }

    fn run_box(&mut self, id: BoxId, space: Space) -> Outcome {
        if let Some(memo) = &mut self.tree.memos[id.index()] {
            memo.shift = Lu::ZERO;
        }
        let before = self.unsettled;
        let outcome = match self.tree[id].kind {
            // Los dos deciden su tamaño a su manera.
            BoxKind::Table(_) => table::layout(self, id, space),
            BoxKind::Replaced(_) | BoxKind::Marker(_) => {
                let edges = sizing::edges(&self.tree[id], space.percent.width);
                let size = replaced::size(self, id, &space, &edges);
                let baselines = replaced::baselines(self, id, size.height, &edges);
                self.finish(id, &edges, size, baselines)
            }
            _ => {
                if self.tree[id].is_fieldset {
                    fieldset::place_legend(self, id, &space);
                }
                let frame = sizing::frame(self, id, &space);
                let filled = self.fill(&frame);
                let insets = frame.insets();
                let size =
                    Size::new(frame.width + insets.horizontal(), frame.used_height(filled.height) + insets.vertical());
                self.finish(id, &frame.edges, size, filled.baselines)
            }
        };
        let (is_settled, is_final) = (self.unsettled == before, !self.measuring);
        let memo = self.notes(id);
        (memo.last, memo.is_settled, memo.is_final) = (Some(space), is_settled, is_final);
        if !memo.outcomes.iter().any(|(s, _)| *s == space) {
            if memo.outcomes.len() == MEMO_LIMIT {
                memo.is_partial = true;
                memo.outcomes.remove(0);
            }
            memo.outcomes.push((space, outcome));
        }
        outcome
    }

    /// Coloca el contenido de una caja con el algoritmo que le toca.
    fn fill(&mut self, frame: &Frame) -> Filled {
        let b = &self.tree[frame.id];
        match b.kind {
            BoxKind::Flex => flex::layout(self, frame),
            BoxKind::Grid => grid::layout(self, frame),
            _ if columns::is_multicol(b) => columns::layout(self, frame),
            _ => block::layout_root(self, frame),
        }
    }

    /// Apunta las medidas de una caja ya terminada y coloca lo que está fuera del flujo y la tiene por bloque contenedor.
    pub fn finish(&mut self, id: BoxId, edges: &Edges, size: Size<Lu>, baselines: Baselines) -> Outcome {
        self.set_box(id, edges, size);
        self.place_out_of_flow(id);
        if !self.tree[id].is_scroll_container() {
            return Outcome { size, baselines };
        }
        // La línea base de lo que se desplaza no se sale de su caja.
        let inside = |baseline: Option<Lu>| baseline.map(|y| y.min(size.height).non_negative());
        Outcome { size, baselines: Baselines { first: inside(baselines.first), last: inside(baselines.last) } }
    }

    /// Solo apunta las medidas. Para las cajas que no establecen un contexto de formato, que maqueta [`block`].
    pub fn set_box(&mut self, id: BoxId, edges: &Edges, size: Size<Lu>) {
        let b = &mut self.tree[id];
        (b.margin, b.border, b.padding) = (edges.margin, edges.border, edges.padding);
        (b.rect.width, b.rect.height) = (size.width, size.height);
        if self.is_along {
            self.tree.stale.push(id);
        }
    }

    /// Coloca las cajas fuera del flujo que tienen a esta por bloque contenedor. Su tamaño tiene que ser ya el definitivo, y también la
    /// posición de lo que hay entre las dos. Si la caja está hecha de trozos, lo hace quien contiene sus líneas.
    pub fn place_out_of_flow(&mut self, id: BoxId) {
        if self.measuring {
            return;
        }
        // Las cajas en línea que ha partido un bloque esperan a que estén en su sitio todos sus trozos. Lo que cuelga de ellas va antes que lo de esta:
        // puede llevar dentro algo que se coloca desde aquí.
        let has_split = !self.tree[id].is_fragmented() && self.holds_out_of_flow[id];
        for i in 0..if has_split { self.tree[id].children().len() } else { 0 } {
            let mut at = self.tree[id].children()[i];
            while let Some(&inner) = self.tree[at].children().last().filter(|c| self.tree[**c].continues.1) {
                if !self.tree[inner].continues.0 {
                    self.place_out_of_flow(inner);
                }
                at = inner;
            }
        }
        for i in 0..self.out_of_flow[id].len() {
            let child = self.out_of_flow[id][i];
            if !anchored::is_anchored(&self.tree[child].style) {
                absolute::layout(self, child, id);
            }
        }
    }

    /// Pone una caja en su sitio: `at` es la esquina de su caja de borde en las coordenadas de su contenedor. Suma aquí el desplazamiento de
    /// `position: relative`, de modo que quien coloca no tiene que saber nada de él.
    pub fn place(&mut self, id: BoxId, at: Point<Lu>, percent: Size<Option<Lu>>) {
        let offset = sizing::relative_offset(&self.tree, id, percent);
        let carried = sizing::carried_offset(&self.tree, id, percent);
        let b = &mut self.tree[id];
        (b.offset, b.carried) = (offset, carried);
        let corner = at + offset + carried;
        (b.rect.x, b.rect.y) = (corner.x, corner.y);
    }

    /// Mueve todo lo que contiene una caja, líneas incluidas, sin mover la caja. Lo usan las celdas para centrar su contenido.
    pub fn shift_content(&mut self, id: BoxId, by: Point<Lu>) {
        if by == Point::default() {
            return;
        }
        if self.is_along {
            self.tree.stale.push(id);
        }
        for line in &mut self.tree[id].lines {
            line.translate(by);
        }
        // Las que están dentro de una caja en línea también se miden desde esta.
        let mut pending = self.tree[id].children().to_vec();
        while let Some(child) = pending.pop() {
            if self.tree[child].is_fragmented() {
                pending.extend_from_slice(self.tree[child].children());
                continue;
            }
            let b = &mut self.tree[child];
            (b.rect.x, b.rect.y) = (b.rect.x + by.x, b.rect.y + by.y);
            if let Some(StaticPosition { area, .. }) = b.resting.as_deref_mut() {
                (area.x, area.y) = (area.x + by.x, area.y + by.y);
            }
        }
    }

    /// Baja el contenido de una caja ya maquetada hasta que quede `by` por debajo de donde lo dejó su algoritmo. Se puede repetir: si la
    /// caja no se ha vuelto a maquetar desde la última vez, no se mueve dos veces.
    pub fn set_content_shift(&mut self, id: BoxId, by: Lu) {
        let before = std::mem::replace(&mut self.notes(id).shift, by);
        self.shift_content(id, Point::new(Lu::ZERO, by - before));
    }

    /// Lo que se averiguó de una tabla al empezar.
    pub fn table(&mut self, id: BoxId) -> Rc<Table> {
        if !self.tables.contains_key(&id) {
            self.tables.extend(table::prepare(&mut self.tree, self.document, id.index()..id.index() + 1));
        }
        self.tables[&id].clone()
    }

    /// El texto de un bloque, ya compuesto. No depende del ancho: se prepara la primera vez que hace falta.
    pub fn paragraph(&mut self, id: BoxId) -> Paragraph {
        let (tree, fonts, memory) = (&self.tree, self.fonts, &mut *self.memory);
        self.paragraphs.entry(id).or_insert_with(|| Paragraph::new(tree, fonts, id, memory)).clone()
    }

    /// Dice dónde habría quedado una caja fuera del flujo.
    pub fn set_static_position(&mut self, id: BoxId, position: StaticPosition) {
        self.tree[id].resting = Some(Box::new(position));
    }

    /// Dónde habría quedado una caja fuera del flujo.
    pub fn static_position(&self, id: BoxId) -> StaticPosition {
        self.tree[id].resting.as_deref().copied().unwrap_or_default()
    }

    /// Anchos de la caja de **borde** según su contenido, sin mirar su `width` ni sus límites.
    ///
    /// `height` es el alto de su caja de contenido si se conoce de antemano: con `aspect-ratio`, o en una fila de imágenes de alto fijo,
    /// el ancho depende de él.
    pub fn intrinsic(&mut self, id: BoxId, height: Option<Lu>) -> MinMax {
        if let Some((_, known)) = self.known(id).and_then(|m| m.intrinsic.iter().find(|(h, _)| *h == height)) {
            return *known;
        }
        let b = &self.tree[id];
        let fixed = b.auto_size.width.or_else(|| sizing::contained_width(b));
        let widths = match b.kind {
            BoxKind::Table(_) => table::intrinsic(self, id),
            BoxKind::Replaced(_) | BoxKind::Marker(_) => replaced::intrinsic(self, id, height),
            _ => {
                let insets = sizing::edges(b, None).insets().horizontal();
                let content = match b.kind {
                    _ if let Some(width) = fixed => MinMax::both(width),
                    BoxKind::Flex => flex::intrinsic(self, id, height),
                    BoxKind::Grid => grid::intrinsic(self, id, height),
                    _ if columns::is_multicol(b) => columns::intrinsic(self, id),
                    _ => self.flow_intrinsic(id, height),
                };
                fieldset::with_legend(self, id, content) + insets
            }
        };
        // Para saberlo puede haberse medido lo de dentro con otros sitios.
        self.tree.letters[id.index()] = None;
        let memo = self.notes(id);
        memo.is_settled = false;
        if memo.intrinsic.len() == MEMO_LIMIT {
            memo.is_partial = true;
            memo.intrinsic.remove(0);
        }
        memo.intrinsic.push((height, widths));
        widths
    }

    /// Anchos de la caja de contenido de un bloque, contenga bloques o líneas. `height` es su alto, si se conoce: de él sale el de una imagen con
    /// `height: 50%`, y de ese, su ancho.
    pub fn flow_intrinsic(&mut self, id: BoxId, height: Option<Lu>) -> MinMax {
        if self.tree.has_inline_content(id) {
            inline::intrinsic(self, id, height)
        } else {
            block::intrinsic(self, id, height)
        }
    }

    /// Lo que una caja aporta al ancho de su contenedor: su caja de **margen**, contando ya con `width`, `min-width` y `max-width`
    /// (CSS Sizing 3 §5.2). Los porcentajes no se pueden resolver todavía: los de `width` y `max-width` no cuentan, y los de márgenes,
    /// rellenos y `min-width` valen cero.
    ///
    /// `percent_height` es el alto de su contenedor, si se sabe, y `stretched`, el de su propia caja de borde cuando se estira para llenarlo.
    pub fn contribution(&mut self, id: BoxId, percent_height: Option<Lu>, stretched: Option<Lu>) -> MinMax {
        let border_box = sizing::contribution(self, id, percent_height, stretched);
        border_box + sizing::edges(&self.tree[id], None).margin.horizontal()
    }

    /// Lo que mide a lo ancho una caja cambia si se sabe el alto de su contenedor, porque tiene proporción, o la tiene algo de lo que lleva dentro,
    /// y su alto es un porcentaje o puede estirarse. Solo hay que volver a preguntar por estas.
    pub fn follows_height(&self, id: BoxId) -> bool {
        self.tree[id].traits.follows_height
    }

    /// Se está probando una medida: lo que se coloque ahora no es definitivo.
    pub fn is_measuring(&self) -> bool {
        self.measuring
    }
}

/// Lo que se sabe de una caja con solo mirar los estilos, si de las que lleva dentro se sabe `inside`.
fn traits(b: &LayoutBox, s: &ComputedStyle, inside: Traits) -> Traits {
    // Las cajas anónimas dejan pasar los porcentajes.
    let is_open = b.source == Source::Anonymous || b.is_fragmented();
    let heights = [s.height(), s.min_height(), s.max_height()];
    let is_relative = heights.iter().any(|size| size.has_percentage());
    let stretches =
        heights.iter().any(|size| matches!(size, BoxSize::Keyword(SizeKeyword::Stretch) | BoxSize::CalcSize(_)));
    let has_ratio = sizing::has_ratio(b);
    Traits {
        follows_height: has_ratio || inside.passes_height,
        passes_height: (is_relative && has_ratio) || ((is_relative || is_open) && inside.passes_height),
        minds_height: has_ratio
            || is_relative
            || stretches
            || matches!(b.kind, BoxKind::Table(_))
            || is_open && inside.minds_height,
    }
}

impl LayoutTree {
    pub(crate) fn traits_of(&self, id: BoxId) -> Traits {
        let inside = self[id].children().iter().fold(Traits::default(), |all, c| {
            let own = self[*c].traits;
            Traits {
                follows_height: all.follows_height | own.follows_height,
                passes_height: all.passes_height | own.passes_height,
                minds_height: all.minds_height | own.minds_height,
            }
        });
        // El que lleva puesto una caja anclada depende de dónde está su ancla, y esto se averigua antes.
        traits(&self[id], self.base_style(id), inside)
    }

    /// Averigua lo que se puede saber de las cajas de un tramo antes de colocarlas.
    pub(crate) fn take_stock(&mut self, range: Range<usize>) {
        use faro_css::values::ContainerType;
        // Los hijos van siempre detrás de su madre.
        for i in range.clone().rev() {
            self.boxes[i].traits = self.traits_of(self.id_at(i));
        }
        let from = self.adrift.partition_point(|(id, _)| id.index() < range.start);
        let (mut adrift, mut pegged) = (Vec::new(), Vec::new());
        for i in range.clone() {
            let (id, b) = (self.id_at(i), &self.boxes[i]);
            self.has_query_boxes |= *b.style.container_type() != ContainerType::default();
            if b.is_out_of_flow() {
                adrift.extend(self.containing_block(id).map(|container| (id, container)));
            } else if b.position() == PositionScheme::Sticky && b.has_insets() {
                pegged.push(id);
            }
        }
        self.adrift.splice(from..from, adrift);
        let from = self.pegged.partition_point(|id| id.index() < range.start);
        self.pegged.splice(from..from, pegged);
    }

    /// Lo mismo de las que contienen a una que ha cambiado.
    pub(crate) fn take_stock_above(&mut self, id: BoxId) {
        let mut above = self[id].parent;
        while let Some(id) = above {
            let traits = self.traits_of(id);
            if self[id].traits == traits {
                break;
            }
            self[id].traits = traits;
            above = self[id].parent;
        }
    }
}

impl LayoutTree {
    /// Su contenido va en líneas y no en bloques. Un bloque sin nada dentro no tiene líneas.
    pub(crate) fn has_inline_content(&self, id: BoxId) -> bool {
        // La construcción del árbol garantiza que no se mezclan con bloques en el flujo.
        self[id].has_inline
    }
}

impl LayoutBox {
    /// Se puede rehacer con lo que lleva dentro sin que quien la contiene tenga que volver a repartir sus hijos.
    ///
    /// Con `subgrid` no: quien la contiene mira lo que lleva dentro para medir sus pistas.
    pub(crate) fn can_stand_alone(&self) -> bool {
        use faro_css::values::GridTemplate::Subgrid;
        let templates = (self.style.grid_template_columns(), self.style.grid_template_rows());
        !matches!(templates, (Subgrid(_), _) | (_, Subgrid(_)))
            && matches!(self.kind, BoxKind::Block | BoxKind::Flex | BoxKind::Grid)
            && matches!(self.source, Source::Element(_))
            && !(self.is_topmost() || self.is_fieldset || self.is_apart() || self.splits_inline)
            && self.continues == (false, false)
    }

    /// Establece un contexto de formato: ni sus flotantes salen ni entran los de fuera, y sus márgenes no se juntan con los de sus hijos
    /// (CSS Display 3 §2.1, CSS Overflow 3 §3.1).
    pub(crate) fn establishes_context(&self) -> bool {
        use faro_css::values::{AlignKeyword, ColumnSpan, Contain, DisplayInside};
        let s = &*self.style;
        !matches!(self.kind, BoxKind::Block)
            || self.is_topmost()
            || self.is_fieldset
            // Lo que separa el texto de una lista de su borde se aplica al acabar de colocarlo.
            || self.content_indent != Lu::ZERO
            || self.float.is_some()
            || self.is_out_of_flow()
            || self.is_scroll_container()
            || s.display().inside() == Some(DisplayInside::FlowRoot)
            || self.inline_level
            || columns::is_multicol(self)
            || *s.column_span() == ColumnSpan::All
            || s.contain().contains(Contain::LAYOUT)
            || s.contain().contains(Contain::PAINT)
            || s.align_content().keyword != AlignKeyword::Normal
    }

    /// Lados por debajo de cuyos flotantes tiene que bajar: izquierda y derecha.
    pub(crate) fn clears(&self) -> (bool, bool) {
        let rtl = *self.style.direction() == faro_css::values::Direction::Rtl;
        match self.style.clear() {
            Clear::None => (false, false),
            Clear::Both => (true, true),
            Clear::Left => (true, false),
            Clear::Right => (false, true),
            Clear::InlineStart => (!rtl, rtl),
            Clear::InlineEnd => (rtl, !rtl),
        }
    }

    /// Tiene `top`, `right`, `bottom` o `left`.
    pub(crate) fn has_insets(&self) -> bool {
        let s = &*self.style;
        *s.position() != PositionScheme::Static
            && [s.top(), s.right(), s.bottom(), s.left()].iter().any(|v| !matches!(v, AutoOr::Auto))
    }
}
