//! Bloques uno debajo de otro: márgenes que se juntan, flotantes y despejes (CSS 2 §8.3.1, §9.4.1, §9.5 y §10).
//!
//! # Márgenes que se juntan
//!
//! El margen superior de un bloque se funde con el de su primer hijo, el de este con el de su primer nieto, y así hasta que algo los
//! separa: un borde, un relleno, una línea de texto. Para saber a qué altura empieza el bloque hay que haber mirado toda esa cadena, y sus
//! flotantes no se pueden colocar hasta saberlo.
//!
//! Aquí se mira la cadena por adelantado ([`Flow::leading_margin`]), sin colocar nada. Es posible porque lo que separa dos márgenes se sabe
//! solo con los estilos y con si hay texto. Al empezar un bloque, por tanto, su posición ya es la definitiva.
//!
//! # Letras
//!
//! De un bloque ya colocado, su contenedor solo necesita saber con qué márgenes empieza, cuánto mide y con cuáles acaba. Eso es su [`Letter`], y
//! poner una detrás de otra es una operación asociativa: da igual en qué orden se junten. Si un hermano cambia, los demás se vuelven a colocar con
//! su letra, sin mirar qué llevan dentro. Solo se tienen donde no hay flotantes, que se meten entre los bloques sin preguntar.
//!
//! # Coordenadas
//!
//! Dentro de un contexto de formato todo se mide desde la caja de borde de la caja que lo establece, para poder comparar con los
//! flotantes. Al guardar una caja se resta la posición de su contenedor.

use std::ops::Range;

use faro_base::{Lu, Point, Size};
use faro_css::values::{AutoOr, BoxSize, Direction, HorizontalSide, TextAlign};

use crate::engine::{Baselines, Edge, Engine, Filled, Frame, MinMax, Outcome, Space, StaticPosition};
use crate::floats::{Band, Floats};
use crate::inline::Clamp;
use crate::sizing::{self, Edges};
use crate::tree::{BoxId, BoxKind, LayoutBox, LayoutTree, Source};
use crate::trim::Trim;
use crate::{absolute, align, inline, replaced};

/// Márgenes que se han juntado: gana el mayor de los positivos y se le resta el mayor de los negativos.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub(crate) struct Margin {
    positive: Lu,
    negative: Lu,
    /// El mayor de los positivos que una página antigua no cuenta al principio ni al final de una celda. Ver [`crate::quirks`].
    quirky: Lu,
    /// El mayor de los positivos que no cuenta al principio, pero sí al final.
    quirky_start: Lu,
    /// Está al principio de una de esas celdas, o del `<body>`.
    drops_quirky: bool,
}

impl Margin {
    pub fn of(margin: Lu) -> Margin {
        Margin { positive: margin.non_negative(), negative: (-margin).non_negative(), ..Margin::default() }
    }

    /// Uno que no cuenta al principio de una celda ni de la página.
    pub fn quirky_start(margin: Lu) -> Margin {
        Margin { quirky_start: margin.non_negative(), ..Margin::default() }
    }

    /// Uno que tampoco cuenta al final de una celda.
    pub fn quirky(margin: Lu) -> Margin {
        Margin { quirky: margin.non_negative(), ..Margin::default() }
    }

    /// Los dos juntos.
    #[must_use]
    pub fn with(self, other: Margin) -> Margin {
        let drops_quirky = self.drops_quirky || other.drops_quirky;
        Margin {
            positive: self.positive.max(other.positive),
            negative: self.negative.max(other.negative),
            quirky: if drops_quirky { Lu::ZERO } else { self.quirky.max(other.quirky) },
            quirky_start: if drops_quirky { Lu::ZERO } else { self.quirky_start.max(other.quirky_start) },
            drops_quirky,
        }
    }

    pub fn total(self) -> Lu {
        self.positive.max(self.quirky).max(self.quirky_start) - self.negative
    }
}

/// Lo que un contenedor sabe de un hijo que ya ha colocado: con esto lo pone en otro sitio sin mirar dentro.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Letter {
    /// El ancho y el alto del contenedor cuando se colocó.
    width: Lu,
    percent_height: Option<Lu>,
    /// Dónde empieza, desde donde empieza el contenido de su contenedor.
    left: Lu,
    /// Los márgenes con los que empieza. Faltan si no ha hecho falta mirarlos: el del primer hijo ya cuenta en la posición del contenedor.
    lead: Option<Margin>,
    height: Lu,
    /// Los márgenes con los que acaba o, si no hay nada en él, todos los que tiene.
    trail: Margin,
    is_hollow: bool,
    /// Desde su borde de arriba.
    baselines: Baselines,
    /// Lo de dentro está en su sitio, y no solo medido.
    is_settled: bool,
    /// También lo que está fuera del flujo.
    is_final: bool,
}

/// Un contexto de formato de bloque en marcha: lo que comparten todos los bloques que hay dentro.
#[derive(Default)]
pub(crate) struct Flow {
    /// En las coordenadas de la caja que establece el contexto.
    pub floats: Floats,
    /// A qué lados hay flotantes colocados desde que empezó la cadena de márgenes en curso. Lo que se despeje de ellos no puede juntar su margen con
    /// el de sus contenedores, porque los flotantes ya se han puesto sin contarlo.
    adjoining: (bool, bool),
    /// Cuántas líneas se ven, si hay un límite.
    pub clamp: Option<Clamp>,
}

/// Lo que ha resultado de colocar un bloque que participa en el contexto de su contenedor.
struct Placed {
    /// Borde inferior.
    bottom: Lu,
    /// Márgenes que todavía se pueden juntar con lo que venga detrás.
    trailing: Margin,
    /// No ocupa nada y sus márgenes de arriba y de abajo son uno solo. En `trailing` están entonces solo los de lo que lleva dentro.
    collapsed_through: bool,
    /// En las coordenadas del contexto.
    baselines: Baselines,
}

/// Por dónde va un contenedor mientras coloca a sus hijos.
struct Cursor {
    /// Donde acaba lo último que ocupa sitio.
    y: Lu,
    /// Margen pendiente, por debajo de `y`.
    pending: Margin,
    /// Todavía no hay nada que separe el borde superior del contenedor de lo que venga: su margen ya cuenta en la posición del contenedor.
    at_top: bool,
    /// Lo último es un bloque vacío que ha bajado para despejar flotantes. Su margen ya no se puede juntar con el inferior del contenedor.
    cleared: bool,
}

impl Cursor {
    /// Donde empezaría algo sin margen propio.
    fn next(&self) -> Lu {
        if self.at_top { self.y } else { self.y + self.pending.total() }
    }
}

/// Coloca solo unos cuantos hijos seguidos de una caja que establece un contexto de formato.
pub(crate) fn layout_run(engine: &mut Engine<'_>, frame: &Frame, run: Range<usize>) -> Filled {
    let mut flow = Flow::default();
    let origin = frame.content_origin();
    let inside = flow.fill_run(engine, frame, frame.percent(), Point::default(), false, run);
    let floats = flow.floats.bottom().map_or(Lu::ZERO, |bottom| bottom - origin.y);
    Filled { height: (inside.end - origin.y).max(floats).non_negative(), baselines: inside.baselines }
}

/// Coloca el contenido de una caja que establece un contexto de formato.
pub(crate) fn layout_root(engine: &mut Engine<'_>, frame: &Frame) -> Filled {
    let mut flow = Flow { clamp: Clamp::of(&engine.tree[frame.id], frame), ..Flow::default() };
    let origin = frame.content_origin();
    let inside = flow.fill(engine, frame, frame.percent(), Point::default(), false);
    // Un contexto de formato contiene sus flotantes.
    let floats = flow.floats.bottom().map_or(Lu::ZERO, |bottom| bottom - origin.y);
    let mut filled = Filled { height: (inside.end - origin.y).max(floats).non_negative(), baselines: inside.baselines };
    if let Some(end) = flow.clamp.and_then(Clamp::end) {
        filled.height = end - origin.y;
    }

    let indent = engine.tree[frame.id].content_indent;
    if indent != Lu::ZERO {
        let rtl = *engine.tree[frame.id].style.direction() == Direction::Rtl;
        engine.shift_content(frame.id, Point::new(if rtl { -indent } else { indent }, Lu::ZERO));
    }
    let shift = content_shift(&engine.tree[frame.id], frame, filled.height);
    if shift != Lu::ZERO {
        engine.shift_content(frame.id, Point::new(Lu::ZERO, shift));
        engine.tree[frame.id].flow_end = engine.tree[frame.id].flow_end.map(|end| end + shift);
        filled.baselines = filled.baselines.shifted(shift);
    }
    filled
}

/// Cuánto baja lo de dentro de una caja, que mide `height`, para quedar donde tiene que ir.
pub(crate) fn content_shift(b: &LayoutBox, frame: &Frame, height: Lu) -> Lu {
    let free = frame.used_height(height) - height;
    align::offset(b.content_edge, if b.content_spills { free } else { free.non_negative() })
}

/// Lo que ha resultado de colocar el contenido de un bloque.
struct Inside {
    /// Donde acaba, contando ya los márgenes que no se pueden juntar con nada de fuera.
    end: Lu,
    /// Márgenes que se juntan con el inferior del bloque.
    trailing: Margin,
    /// No hay nada que ocupe sitio, y todos los márgenes de dentro son ya uno solo con el superior del bloque.
    is_empty: bool,
    /// En las coordenadas del contexto.
    baselines: Baselines,
}

/// Lo que sabe de un bloque con líneas quien lo contiene, medido desde su borde de arriba.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct FillAnswer {
    end: Lu,
    trailing: Margin,
    is_empty: bool,
    baselines: Baselines,
}

/// Vuelve a llenar un bloque con líneas sin contar con lo que tiene alrededor. `None` si eso ya no se puede hacer.
pub(crate) fn fill_again(engine: &mut Engine<'_>, frame: &Frame) -> Option<FillAnswer> {
    let mut flow = Flow::default();
    let inside = flow.fill(engine, frame, frame.percent(), Point::default(), true);
    flow.answer(engine, frame.id, &inside, Lu::ZERO)
}

impl Flow {
    /// No hay flotantes ni límite de líneas: un bloque sale igual esté donde esté.
    fn is_free(&self) -> bool {
        self.floats.is_empty() && self.clamp.is_none()
    }

    fn answer(&self, engine: &Engine<'_>, id: BoxId, inside: &Inside, top: Lu) -> Option<FillAnswer> {
        // Los márgenes de los bloques de dentro se miran desde fuera uno a uno.
        (self.is_free() && engine.tree.has_inline_content(id)).then(|| FillAnswer {
            end: inside.end - top,
            trailing: inside.trailing,
            is_empty: inside.is_empty,
            baselines: inside.baselines.shifted(-top),
        })
    }

    /// Coloca lo que lleva dentro un bloque. `at` es la esquina de su caja de borde en el contexto; `joins`, si los márgenes de sus hijos
    /// se pueden juntar con los suyos, cosa que nunca pasa en la caja que establece el contexto.
    fn fill(
        &mut self,
        engine: &mut Engine<'_>,
        frame: &Frame,
        percent: Size<Option<Lu>>,
        at: Point<Lu>,
        joins: bool,
    ) -> Inside {
        let all = 0..engine.tree[frame.id].children().len();
        self.fill_run(engine, frame, percent, at, joins, all)
    }

    /// Lo mismo con parte de los hijos. Si contiene líneas van siempre todos.
    fn fill_run(
        &mut self,
        engine: &mut Engine<'_>,
        frame: &Frame,
        percent: Size<Option<Lu>>,
        at: Point<Lu>,
        joins: bool,
        run: Range<usize>,
    ) -> Inside {
        let insets = frame.insets();
        let origin = at + frame.content_origin();
        if engine.tree.has_inline_content(frame.id) {
            let filled = inline::layout(engine, frame, self, at);
            let mut inside = Inside {
                end: origin.y + filled.height,
                trailing: Margin::default(),
                is_empty: inline::is_empty(&engine.tree, frame.id),
                baselines: filled.baselines.shifted(at.y),
            };
            if let Some(marker) = engine.tree[frame.id].children().iter().copied().find(|c| engine.tree[*c].is_marker) {
                self.place_marker(engine, marker, frame, at, &mut inside);
            }
            return inside;
        }

        let top_joins = joins && insets.top == Lu::ZERO;
        let pending = Margin { drops_quirky: engine.drops_quirky_margins(frame.id), ..Margin::default() };
        let mut cursor = Cursor { y: origin.y, pending, at_top: top_joins, cleared: false };
        let mut end = None;
        // Un trozo vacío de una caja en línea partida va con el bloque que la parte, salvo que en el contenedor no haya más que líneas.
        let has_blocks = {
            let tree = &engine.tree;
            let mut children = tree[frame.id].children()[run.clone()].iter().map(|c| (*c, &tree[*c]));
            children.any(|(c, b)| {
                !b.is_out_of_flow() && b.float.is_none() && !b.is_apart() && !b.splits_inline && !is_piece(tree, c)
            })
        };
        let ends = {
            let b = &engine.tree[frame.id];
            Trim::of(b, frame).ends(&engine.tree, b, &run)
        };
        // Sin nadie que recorte, mirarlo en cada hija sería lo que más cuesta al volver a sumarlas.
        let trims = engine.tree.has_trims || ends != (None, None);
        let mut baselines = Baselines::default();
        let mut marker = None;
        let within = Band { left: origin.x, right: origin.x + frame.width };
        for i in run {
            let child = engine.tree[frame.id].children()[i];
            if trims {
                let trimmed = Trim::for_child(&engine.tree[child], i, ends);
                if engine.tree[child].trimmed != trimmed {
                    engine.set_trimmed(child, trimmed);
                }
            }
            let b = &engine.tree[child];
            if b.is_marker {
                marker = Some(child);
            } else if b.is_legend {
                // Ya está puesta.
            } else if b.is_out_of_flow() {
                self.note_static_position(engine, child, frame, at, cursor.next());
            } else if let Some(side) = b.float {
                let y = cursor.next();
                self.place_float(engine, child, side, y, within, percent, at);
            } else {
                let index = has_blocks.then_some(i);
                let mut own = match self.recall(engine, child, frame, percent, at, &mut cursor) {
                    Some(own) => own,
                    None => self.place_child(engine, child, index, frame, percent, at, within, &mut cursor),
                };
                if matches!(engine.tree[child].kind, BoxKind::Flex | BoxKind::Grid) {
                    // De un contenedor flexible o de una rejilla solo cuenta la primera.
                    own.last = own.first;
                }
                baselines.extend(own);
                end = end.max(Some(cursor.next() - at.y));
            }
        }
        engine.tree[frame.id].flow_end = end;

        let mut inside = Inside { end: cursor.y, trailing: cursor.pending, is_empty: cursor.at_top, baselines };
        if let Some(marker) = marker {
            self.place_marker(engine, marker, frame, at, &mut inside);
        }
        if cursor.at_top {
            // Todo está vacío: sus márgenes son uno solo con el de arriba, que ya se ha contado.
            return inside;
        }
        let content = inside.end - origin.y;
        if !joins || insets.bottom != Lu::ZERO || cursor.cleared {
            // El margen del último hijo se queda dentro.
            if engine.drops_quirky_margins(frame.id) {
                inside.trailing.quirky = Lu::ZERO;
            }
            inside.end += inside.trailing.total();
            inside.trailing = Margin::default();
        } else if frame.height.is_some() || frame.used_height(content) != content {
            // La altura la decide otra cosa que el contenido, así que ese margen no toca el del contenedor ni cambia nada.
            inside.trailing = Margin::default();
        }
        inside
    }

    /// Pone en su sitio un hijo del que ya se sabe todo lo que hace falta, y avanza. `None` si hay que mirar dentro.
    fn recall(
        &mut self,
        engine: &mut Engine<'_>,
        child: BoxId,
        frame: &Frame,
        percent: Size<Option<Lu>>,
        at: Point<Lu>,
        cursor: &mut Cursor,
    ) -> Option<Baselines> {
        let letter = engine.tree.letters[child.index()].filter(|_| self.is_free())?;
        let is_same_height = letter.percent_height == percent.height || !engine.tree[child].traits.minds_height;
        if letter.width != frame.width || !is_same_height {
            return None;
        }
        if !letter.is_settled || !letter.is_final && engine.holds_out_of_flow(child) {
            if !engine.is_measuring() {
                return None;
            }
            if !letter.is_settled {
                engine.note_unsettled();
            }
        }
        let top = if cursor.at_top {
            cursor.y
        } else {
            let lead = letter.lead.unwrap_or_else(|| {
                let ahead = &mut Ahead::new(cursor.y);
                let lead = self.leading_margin(engine, child, percent, Margin::default(), ahead).above;
                engine.tree.letters[child.index()] = Some(Letter { lead: Some(lead), ..letter });
                lead
            });
            cursor.y + cursor.pending.with(lead).total()
        };
        engine.place(child, Point::new(frame.content_origin().x + letter.left, top - at.y), percent);
        if letter.is_hollow {
            cursor.pending = cursor.pending.with(letter.trail);
        } else {
            *cursor = Cursor { y: top + letter.height, pending: letter.trail, at_top: false, cleared: false };
        }
        Some(letter.baselines.shifted(top))
    }

    /// Coloca un hijo que está en el flujo y avanza. `index` es su número si es de un contenedor en el que hay bloques de verdad y no solo los que
    /// parten una caja en línea. Devuelve sus líneas base.
    #[expect(clippy::too_many_arguments, reason = "es un paso del bucle de `fill` y todo son variables suyas")]
    fn place_child(
        &mut self,
        engine: &mut Engine<'_>,
        child: BoxId,
        index: Option<usize>,
        frame: &Frame,
        percent: Size<Option<Lu>>,
        at: Point<Lu>,
        within: Band,
        cursor: &mut Cursor,
    ) -> Baselines {
        // Donde no hay nada raro, los márgenes de un hijo son los mismos se junten antes o después con lo que tiene encima.
        let has_letter = self.is_free()
            && !engine.is_quirky()
            && !engine.tree[child].splits_inline
            && !is_piece(&engine.tree, child);
        let mut lead = None;
        let before = engine.unsettled();
        // Si aún no hay nada que los separe, el margen del hijo ya se contó al colocar el contenedor.
        let top = if cursor.at_top {
            cursor.y
        } else {
            self.adjoining = (false, false);
            let mut ahead = Ahead::new(cursor.y);
            let own = has_letter.then(|| self.leading_margin(engine, child, percent, Margin::default(), &mut ahead));
            let chain = match own.filter(|_| ahead.floats.is_empty()) {
                Some(own) => {
                    lead = Some(own.above);
                    let whole = own.whole.map(|whole| cursor.pending.with(whole));
                    Chain { above: cursor.pending.with(own.above), whole }
                }
                None => {
                    ahead = Ahead::new(cursor.y);
                    self.leading_margin(engine, child, percent, cursor.pending, &mut ahead)
                }
            };
            let above = match (chain.whole, index) {
                (Some(whole), Some(index)) if goes_on(&engine.tree, child) => {
                    self.join_siblings(engine, frame.id, index, percent, whole, &mut ahead)
                }
                _ => chain.above,
            };
            cursor.y + above.total()
        };
        let wanted = top;
        let (left, right) = engine.tree[child].clears();
        let is_adjoining = cursor.at_top && (left && self.adjoining.0 || right && self.adjoining.1);
        let edge = self.floats.clear(left, right).filter(|edge| is_adjoining || *edge > top);
        let top = edge.map_or(top, |edge| edge.max(top));

        let placed = if engine.tree[child].establishes_context() {
            self.place_independent(engine, child, frame, percent, at, within, top)
        } else {
            self.place_block(engine, child, frame, percent, at, within, top)
        };
        let b = &mut engine.tree[child];
        b.pushed = b.rect.y - b.offset.y - b.carried.y + at.y - wanted;
        let letter = Letter {
            width: frame.width,
            percent_height: percent.height,
            left: b.rect.x - b.offset.x - b.carried.x - frame.content_origin().x,
            lead,
            height: placed.bottom - top,
            trail: placed.trailing,
            is_hollow: placed.collapsed_through,
            baselines: placed.baselines.shifted(-top),
            is_settled: engine.unsettled() == before,
            is_final: !engine.is_measuring(),
        };
        // Los flotantes que llevara dentro ya no lo dejan solo.
        let has_letter = has_letter && self.is_free();
        if !placed.collapsed_through {
            engine.tree.letters[child.index()] = has_letter.then_some(letter);
            *cursor = Cursor { y: placed.bottom, pending: placed.trailing, at_top: false, cleared: false };
            return placed.baselines;
        }
        let margin = engine.tree[child].margin;
        let above = engine.margin_above(child, margin.top).with(placed.trailing);
        let own = above.with(engine.margin_below(child, margin.bottom));
        engine.tree.letters[child.index()] = has_letter.then_some(Letter { trail: own, ..letter });
        if edge.is_some() {
            // Al despejar, sus márgenes dejan de tocar lo que había encima: se cuentan desde donde tendrían que haber empezado para que él esté
            // donde está (CSS 2 §9.5.2).
            *cursor = Cursor { y: top - above.total(), pending: own, at_top: false, cleared: true };
        } else {
            cursor.pending = cursor.pending.with(own);
        }
        placed.baselines
    }

    /// Un bloque corriente, que comparte flotantes y márgenes con su contenedor.
    #[expect(clippy::too_many_arguments, reason = "es un paso del bucle de `fill` y todo son variables suyas")]
    fn place_block(
        &mut self,
        engine: &mut Engine<'_>,
        child: BoxId,
        parent: &Frame,
        percent: Size<Option<Lu>>,
        at: Point<Lu>,
        within: Band,
        top: Lu,
    ) -> Placed {
        let mut space = Space::new(parent.width, percent);
        space.shrink = align::block_position(&engine.tree[parent.id], &engine.tree[child]).is_some();
        let mut frame = sizing::frame(engine, child, &space);
        let outer = frame.width + frame.insets().horizontal();
        let left = align(&engine.tree[parent.id], &engine.tree[child], &mut frame.edges, within, outer);

        // Los porcentajes de altura atraviesan las cajas anónimas: para la hoja de estilos no existen.
        if engine.tree[child].source == Source::Anonymous {
            frame.percent_height = percent.height;
        }
        let was_free = self.is_free();
        let inside = self.fill(engine, &frame, frame.percent(), Point::new(left, top), true);
        engine.note_fill(&frame, was_free.then(|| self.answer(engine, child, &inside, top)).flatten());
        let insets = frame.insets();
        let mut content = (inside.end - top - insets.top).non_negative();
        if let Some(window) = percent.height.filter(|_| engine.fills_window(child)) {
            let end = at.y + parent.content_origin().y + window;
            // Si está vacío, lo que lleva dentro ya ha contado por arriba.
            let trailing = if inside.is_empty { Margin::default() } else { inside.trailing };
            content = content.max(engine.stretched_body(&frame, top, end, trailing));
        }
        let height = frame.used_height(content) + insets.vertical();
        engine.set_box(child, &frame.edges, Size::new(outer, height));
        engine.place(child, Point::new(left, top) - at, percent);
        engine.place_out_of_flow(child);

        let own = engine.margin_below(child, frame.edges.margin.bottom);
        let collapsed_through = inside.is_empty && height == Lu::ZERO;
        engine.tree[child].is_collapsed = collapsed_through;
        let trailing = match inside.is_empty {
            true if collapsed_through => inside.trailing,
            // Lo vacío que aun así tiene altura ya ha contado por arriba los márgenes que lleva dentro.
            true => own,
            false => own.with(inside.trailing),
        };
        Placed { bottom: top + height, trailing, collapsed_through, baselines: inside.baselines }
    }

    /// Una caja con su propio contexto de formato. No puede pisar los flotantes: se estrecha para caber a su lado o baja (CSS 2 §9.5).
    #[expect(clippy::too_many_arguments, reason = "es un paso del bucle de `fill` y todo son variables suyas")]
    fn place_independent(
        &mut self,
        engine: &mut Engine<'_>,
        child: BoxId,
        parent: &Frame,
        percent: Size<Option<Lu>>,
        at: Point<Lu>,
        within: Band,
        mut top: Lu,
    ) -> Placed {
        let mut edges = sizing::edges(&engine.tree[child], percent.width);
        let margins = edges.margin.horizontal();
        let shrinks = align::block_position(&engine.tree[parent.id], &engine.tree[child]).is_some();
        // Los márgenes se cuentan desde el contenedor y sí pueden quedar debajo de un flotante; lo que no puede pisarlo es el borde. Al lado de
        // uno, un margen negativo no saca la caja del contenedor.
        let own = Band { left: within.left + edges.margin.left, right: within.right - edges.margin.right };
        // Lo que le toca y, si hay flotantes, lo que dejan libre: para saber si cabe cuenta esto último.
        let free = |floats: &Floats, y: Lu, height: Lu| {
            let band = floats.band(y, height, within);
            let beside = Band { left: own.left.max(band.left), right: own.right.min(band.right) };
            if band == within { (own, None) } else { (beside, Some(band.width())) }
        };
        let space_in = |band: Band| {
            let mut space = Space::new((band.width() + margins).non_negative(), percent);
            space.height = parent.percent_height;
            space.shrink = shrinks;
            space
        };
        let (space, band) = if self.floats.is_empty() {
            (space_in(own), own)
        } else {
            loop {
                let mut now = free(&self.floats, top, Lu::ZERO);
                let fits = loop {
                    let size = engine.measure(child, space_in(now.0)).size;
                    // Con la altura que ha salido puede tocar otros flotantes más estrechos que los de arriba.
                    let real = free(&self.floats, top, size.height);
                    if real != now && real.0.width() < now.0.width() {
                        now = real;
                        continue;
                    }
                    break now.1.is_none_or(|room| size.width <= room);
                };
                match self.floats.next_edge(top) {
                    Some(next) if !fits => top = next,
                    _ => break (space_in(now.0), now.0),
                }
            }
        };

        let Outcome { size, baselines } = engine.layout(child, space);
        let b = &engine.tree[child];
        let left = if band == own {
            align(&engine.tree[parent.id], b, &mut edges, within, size.width)
        } else {
            // Junto a un flotante se alinea dentro de lo que queda libre.
            let mut inside = Edges { margin: Default::default(), ..edges };
            align(&engine.tree[parent.id], b, &mut inside, band, size.width)
        };
        let mut baselines = baselines.shifted(top);
        match b.kind {
            // Un `inline-block` se apoya en su última línea, pero no en la de una tabla, y de una caja con barra no se sabe qué línea se ve: hace de
            // línea su borde de abajo.
            BoxKind::Table(_) => baselines.last = None,
            BoxKind::Block if b.is_scroll_container() => baselines.last = Some(top + size.height + edges.margin.bottom),
            _ => {}
        }
        engine.tree[child].margin = edges.margin;
        engine.place(child, Point::new(left, top) - at, percent);
        Placed {
            bottom: top + size.height,
            trailing: engine.margin_below(child, edges.margin.bottom),
            collapsed_through: false,
            baselines,
        }
    }

    /// Coloca un flotante lo más arriba posible, sin subir de `y`. `at` es la esquina de su contenedor en el contexto.
    #[expect(clippy::too_many_arguments, reason = "lo llaman los bloques y las líneas con variables de su bucle")]
    pub fn place_float(
        &mut self,
        engine: &mut Engine<'_>,
        id: BoxId,
        side: HorizontalSide,
        y: Lu,
        within: Band,
        percent: Size<Option<Lu>>,
        at: Point<Lu>,
    ) {
        let space = Space::new(within.width(), percent).shrinking();
        let size = engine.layout(id, space).size;
        let margin = engine.tree[id].margin;
        let outer = Size::new(size.width + margin.horizontal(), size.height + margin.vertical());
        let (left, right) = engine.tree[id].clears();
        let y = self.floats.clear(left, right).map_or(y, |edge| y.max(edge));
        let corner = self.floats.place(side, outer, y, within);
        *if side == HorizontalSide::Left { &mut self.adjoining.0 } else { &mut self.adjoining.1 } = true;
        // Las cajas en línea en las que está también lo mueven.
        let carried = sizing::inline_offset(&engine.tree, id, percent);
        engine.place(id, corner + carried + Point::new(margin.left, margin.top) - at, percent);
    }

    /// Dónde quedaría una caja fuera del flujo: al principio de lo que venga ahora.
    fn note_static_position(&self, engine: &mut Engine<'_>, id: BoxId, frame: &Frame, at: Point<Lu>, y: Lu) {
        if frame.id == engine.tree.root() && engine.tree[frame.id].children().first() != Some(&id) {
            // Lo de la capa superior no va detrás de la página, sino en su esquina.
            engine.set_static_position(id, StaticPosition::default());
            return;
        }
        let origin = frame.content_origin();
        let rtl = *engine.tree[frame.id].style.direction() == Direction::Rtl;
        let mut position = StaticPosition::at(Point::new(origin.x, y - at.y));
        if engine.tree[id].was_inline {
            // Habría empezado una línea: junto a los flotantes, con su sangría y donde la alineación ponga una línea vacía.
            let left = at.x + origin.x;
            let band = self.floats.band(y, Lu::ZERO, Band { left, right: left + frame.width });
            position.area.x = inline::empty_line_start(&engine.tree, frame.id, band, frame.width) - at.x;
            position.x = if rtl { Edge::End } else { Edge::Start };
        } else {
            let (across, down) = absolute::own_edges(engine.tree.base_style(id), rtl);
            if rtl || across.is_some() {
                position.area.width = frame.width;
                position.x = across.unwrap_or(Edge::End);
            }
            position.y = down.unwrap_or_default();
        }
        engine.set_static_position(id, position);
    }

    /// Margen superior de un bloque junto con `before`, los que lo tocan por encima, y con el de su primer hijo, el del primero de este…
    ///
    /// La cadena se corta en cuanto hay algo que ocupe sitio. También si un hijo tiene que bajar por culpa de los flotantes: su margen deja de
    /// tocar el de su contenedor.
    fn leading_margin(
        &self,
        engine: &mut Engine<'_>,
        id: BoxId,
        percent: Size<Option<Lu>>,
        before: Margin,
        ahead: &mut Ahead,
    ) -> Chain {
        let edges = sizing::edges(&engine.tree[id], percent.width);
        let insets = edges.insets();
        let mut chain = Chain { above: before.with(engine.margin_above(id, edges.margin.top)), whole: None };
        if engine.tree[id].establishes_context() {
            return chain;
        }
        let mut goes_through = true;
        if insets.top == Lu::ZERO {
            chain.above.drops_quirky |= engine.drops_quirky_margins(id);
            (chain.above, goes_through) = self.join_children(engine, id, percent, chain.above, ahead);
        }
        // Vacío por dentro, sin borde ni altura: el margen inferior también entra.
        if goes_through && insets.vertical() == Lu::ZERO && has_no_height(&engine.tree[id], percent.height) {
            chain.whole = Some(chain.above.with(engine.margin_below(id, edges.margin.bottom)));
        }
        chain
    }

    /// `own` junto con los márgenes de los hijos que lo tocan, y si no hay nada en toda la caja que los separe del margen inferior.
    fn join_children(
        &self,
        engine: &mut Engine<'_>,
        id: BoxId,
        percent: Size<Option<Lu>>,
        own: Margin,
        ahead: &mut Ahead,
    ) -> (Margin, bool) {
        if engine.tree.has_inline_content(id) {
            return (own, inline::is_empty(&engine.tree, id));
        }
        let mut margin = own;
        let mut has_marker = false;
        let mut inner = None;
        for i in 0..engine.tree[id].children().len() {
            let child = engine.tree[id].children()[i];
            let b = &engine.tree[child];
            // Una viñeta es una línea aunque no haya nada más.
            has_marker |= b.is_marker;
            if b.is_apart() || b.is_out_of_flow() {
                continue;
            }
            let inner = *inner.get_or_insert_with(|| {
                sizing::frame(engine, id, &Space::new(percent.width.unwrap_or_default(), percent)).percent()
            });
            let goes_through;
            (margin, goes_through) = self.join(engine, child, inner, margin, ahead);
            if !goes_through {
                return (margin, false);
            }
        }
        (margin, !has_marker)
    }

    /// `margin` junto con los márgenes de los hermanos que siguen a un trozo vacío de una caja en línea partida, hasta su último trozo.
    fn join_siblings(
        &self,
        engine: &mut Engine<'_>,
        parent: BoxId,
        piece: usize,
        percent: Size<Option<Lu>>,
        mut margin: Margin,
        ahead: &mut Ahead,
    ) -> Margin {
        for i in piece + 1..engine.tree[parent].children().len() {
            let child = engine.tree[parent].children()[i];
            if engine.tree[child].is_apart() || engine.tree[child].is_out_of_flow() {
                continue;
            }
            let goes_through;
            (margin, goes_through) = self.join(engine, child, percent, margin, ahead);
            if !goes_through || !(engine.tree[child].splits_inline || goes_on(&engine.tree, child)) {
                break;
            }
        }
        margin
    }

    /// `margin` junto con los márgenes de arriba de una caja del flujo o de un flotante, y si se juntan también con lo que venga detrás.
    fn join(
        &self,
        engine: &mut Engine<'_>,
        id: BoxId,
        percent: Size<Option<Lu>>,
        margin: Margin,
        ahead: &mut Ahead,
    ) -> (Margin, bool) {
        let b = &engine.tree[id];
        let ((left, right), establishes) = (b.clears(), b.establishes_context());
        if let Some(side) = b.float {
            ahead.floats.push((id, side, percent));
            return (margin, true);
        }
        if ahead.has_floats(left, right) {
            return (margin, false);
        }
        let chain = self.leading_margin(engine, id, percent, margin, ahead);
        let is_pushed = self.floats.clear(left, right).is_some_and(|edge| edge > ahead.from + chain.above.total())
            || establishes && !ahead.leaves_room(engine, id, percent);
        match chain {
            _ if is_pushed => (margin, false),
            Chain { whole: Some(whole), .. } => (whole, true),
            Chain { above, whole: None } => (above, false),
        }
    }

    /// Coloca la viñeta de una lista a la izquierda de la primera línea, fuera de la caja (CSS Lists 3 §4).
    fn place_marker(
        &mut self,
        engine: &mut Engine<'_>,
        marker: BoxId,
        frame: &Frame,
        at: Point<Lu>,
        inside: &mut Inside,
    ) {
        let space = Space::new(frame.width, frame.percent()).shrinking();
        let Outcome { size, baselines } = engine.layout(marker, space);
        let origin = at + frame.content_origin();
        let own = baselines.first.unwrap_or(size.height);
        // A la altura de la primera línea de lo que haya dentro. Si no hay ninguna, la viñeta hace de línea y da altura a la caja.
        let (above, below) = inline::strut(engine.fonts, &engine.tree[marker].style);
        let (above, below) = (above.max(own), below.max(size.height - own));
        let baseline = inside.baselines.first.unwrap_or(origin.y + above);
        if inside.baselines.first.is_none() {
            let is_block = |b: &LayoutBox| !b.is_apart() && !b.inline_level && b.float.is_none() && !b.is_out_of_flow();
            let has_blocks = engine.tree[frame.id].children().iter().any(|c| is_block(&engine.tree[*c]));
            // Con bloques dentro, aunque estén vacíos, no hace de línea: solo tiene que caber en la caja, con su relleno y todo.
            let end = if has_blocks { at.y + above + below - frame.edges.insets().bottom } else { baseline + below };
            inside.end = inside.end.max(end);
            inside.baselines = Baselines { first: Some(baseline), last: Some(baseline) };
            inside.is_empty = false;
        }
        let gap = replaced::marker_gap(engine, marker);
        let rtl = *engine.tree[frame.id].style.direction() == Direction::Rtl;
        let left = if rtl { origin.x + frame.width + gap } else { origin.x - size.width - gap };
        engine.place(marker, Point::new(left, baseline - own) - at, frame.percent());
    }
}

/// Es una caja anónima que acaba en un trozo de una caja en línea que sigue detrás del bloque que la ha partido.
pub(crate) fn goes_on(tree: &LayoutTree, id: BoxId) -> bool {
    tree[id].source == Source::Anonymous && tree[id].children().last().is_some_and(|c| tree[*c].continues.1)
}

/// Es una caja anónima con algún trozo de una caja en línea partida.
pub(crate) fn is_piece(tree: &LayoutTree, id: BoxId) -> bool {
    goes_on(tree, id)
        || tree[id].source == Source::Anonymous && tree[id].children().first().is_some_and(|c| tree[*c].continues.0)
}

/// Lo que se sabe al mirar por adelantado una cadena de márgenes.
struct Ahead {
    /// La altura a la que se suman.
    from: Lu,
    /// Los flotantes que hay en la cadena, con la base de sus porcentajes. No se pueden colocar hasta saber cuánto suman los márgenes.
    floats: Vec<(BoxId, HorizontalSide, Size<Option<Lu>>)>,
}

impl Ahead {
    fn new(from: Lu) -> Ahead {
        Ahead { from, floats: Vec::new() }
    }

    fn has_floats(&self, left: bool, right: bool) -> bool {
        self.floats.iter().any(|(_, side, _)| if *side == HorizontalSide::Left { left } else { right })
    }

    /// Una caja con su propio contexto cabe al lado de los flotantes de la cadena. Si no cabe tendrá que ponerse debajo.
    fn leaves_room(&self, engine: &mut Engine<'_>, id: BoxId, percent: Size<Option<Lu>>) -> bool {
        if self.floats.is_empty() {
            return true;
        }
        let width = percent.width.unwrap_or_default();
        let mut taken = Lu::ZERO;
        for &(float, _, percent) in &self.floats {
            let space = Space::new(percent.width.unwrap_or_default(), percent).shrinking();
            let (size, margin) =
                (engine.measure(float, space).size, sizing::edges(&engine.tree[float], percent.width).margin);
            // Uno sin altura no estorba a nadie.
            if size.height + margin.vertical() > Lu::ZERO {
                taken += size.width + margin.horizontal();
            }
        }
        let margins = sizing::edges(&engine.tree[id], percent.width).margin.horizontal();
        let room = (width - taken).min(width - margins).non_negative();
        taken <= Lu::ZERO || engine.measure(id, Space::new(room + margins, percent)).size.width <= room
    }
}

/// Resultado de mirar una cadena de márgenes.
#[derive(Clone, Copy)]
struct Chain {
    /// Los que quedan por encima del borde superior de la caja: con este se coloca.
    above: Margin,
    /// Todos, incluido el inferior, si no hay nada en la caja que los separe.
    whole: Option<Margin>,
}

/// La caja no mide nada si su contenido tampoco. `percent` es la altura a la que se refieren los porcentajes, si se sabe.
fn has_no_height(b: &LayoutBox, percent: Option<Lu>) -> bool {
    let is_zero = |size: &BoxSize, unset: bool| match size {
        BoxSize::Length(v) if v.has_percentage() && percent.is_none() => true,
        BoxSize::Length(v) => sizing::length(v, percent) <= Lu::ZERO,
        _ => unset,
    };
    let s = &*b.style;
    let no_ratio = s.aspect_ratio().value().is_none();
    is_zero(s.max_height(), false)
        || is_zero(s.height(), no_ratio && size_is_auto(s.height()))
            && is_zero(s.min_height(), size_is_auto(s.min_height()))
}

fn size_is_auto(size: &BoxSize) -> bool {
    matches!(size, BoxSize::Keyword(_))
}

/// Reparte los márgenes `auto` y devuelve dónde empieza la caja de borde, de ancho `width`, dentro de `within` (CSS 2 §10.3.3).
pub(crate) fn align(parent: &LayoutBox, b: &LayoutBox, edges: &mut Edges, within: Band, width: Lu) -> Lu {
    let s = &*b.style;
    let free = within.right - within.left - width - edges.margin.horizontal();
    let rtl = *parent.style.direction() == Direction::Rtl;
    let is_auto = |m: &AutoOr<_>| matches!(m, AutoOr::Auto);
    match (is_auto(s.margin_left()), is_auto(s.margin_right())) {
        // Si no cabe, los márgenes `auto` valen cero y se sale por el final.
        _ if free < Lu::ZERO => {}
        (true, true) => {
            edges.margin.left = free / 2;
            edges.margin.right = free - free / 2;
        }
        (true, false) => edges.margin.left = free,
        (false, true) => edges.margin.right = free,
        (false, false) => {}
    }
    if !(is_auto(s.margin_left()) || is_auto(s.margin_right())) {
        let start = within.left + edges.margin.left;
        match align::block_position(parent, b) {
            Some((_, true)) if free < Lu::ZERO => {}
            Some((edge, _)) => return start + align::offset(edge, free),
            // `<center>` y `align=center` colocan también los bloques, no solo el texto.
            None if free >= Lu::ZERO => match parent.style.text_align() {
                TextAlign::WebkitCenter => return start + free / 2,
                TextAlign::WebkitRight => return start + free,
                TextAlign::WebkitLeft => return start,
                _ => {}
            },
            None => {}
        }
    }
    if rtl { within.right - edges.margin.right - width } else { within.left + edges.margin.left }
}

/// Anchos de la caja de contenido de un bloque que contiene bloques.
pub(crate) fn intrinsic(engine: &mut Engine<'_>, id: BoxId, height: Option<Lu>) -> MinMax {
    let mut out = MinMax::default();
    // Los flotantes seguidos caben en la misma fila que el bloque que los rodea.
    let mut floats = (Lu::ZERO, Lu::ZERO);
    for i in 0..engine.tree[id].children().len() {
        let child = engine.tree[id].children()[i];
        let b = &engine.tree[child];
        if b.is_out_of_flow() || b.is_apart() {
            continue;
        }
        let (float, (left, right), establishes) = (b.float, b.clears(), b.establishes_context());
        let widths = engine.contribution(child, height, None);
        if left {
            floats.0 = Lu::ZERO;
        }
        if right {
            floats.1 = Lu::ZERO;
        }
        out.min = out.min.max(widths.min);
        match float {
            Some(HorizontalSide::Left) => floats.0 += widths.max.non_negative(),
            Some(HorizontalSide::Right) => floats.1 += widths.max.non_negative(),
            None if establishes => {
                // Se pone al lado de los flotantes, y lo que venga después, debajo. Un margen queda por debajo del flotante que tiene al lado,
                // salvo que sea negativo y lo que haga sea acercarse a él.
                let margin = sizing::edges(&engine.tree[child], None).margin;
                let beside = |float: Lu, margin: Lu| if margin > Lu::ZERO { float.max(margin) } else { float + margin };
                let border_box = widths.max - margin.horizontal();
                out.max = out.max.max(border_box + beside(floats.0, margin.left) + beside(floats.1, margin.right));
                floats = Default::default();
                continue;
            }
            None => {
                out.max = out.max.max(widths.max);
                floats = Default::default();
                continue;
            }
        }
        out.max = out.max.max(floats.0 + floats.1);
    }
    MinMax { min: out.min.non_negative(), max: out.max.max(out.min).non_negative() }
}
