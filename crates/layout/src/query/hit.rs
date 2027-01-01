//! Qué hay debajo de un punto.

use std::ops::Range;

use faro_base::{Point, Rect};
use faro_css::values::{PointerEvents, Visibility};

use super::Spot;
use super::descent::Descent;
use crate::block::{goes_on, is_piece};
use crate::scroll::ScrollOffsets;
use crate::stacking::{Broods, LayerId, Phases, StackingTree, paint_order_children};
use crate::tree::{BoxId, BoxKind, Columns, LayoutBox, LayoutTree, Line, LineItem, ReplacedKind, Source};

/// Una caja que está debajo de un punto.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Hit {
    /// La caja. Si es de texto, el elemento es su padre en el documento.
    pub id: BoxId,
    /// El punto, en las coordenadas de la caja. Si está hecha de trozos, en las de su [contenedor](LayoutTree::container).
    pub local: Point,
}

impl LayoutTree {
    /// Lo primero que se encuentra en un punto de la ventana mirando desde delante (`elementFromPoint`). `None` fuera de la ventana.
    pub fn hit_test(&self, stacking: &StackingTree, scroll: &ScrollOffsets, point: Point) -> Option<Hit> {
        self.search(stacking, scroll, point, false, false).first().copied()
    }

    /// Todo lo que hay en un punto, de delante hacia atrás (`elementsFromPoint`). Una misma caja no sale dos veces seguidas.
    pub fn hit_test_all(&self, stacking: &StackingTree, scroll: &ScrollOffsets, point: Point) -> Vec<Hit> {
        self.search(stacking, scroll, point, true, false)
    }

    /// Igual, con los `<svg>` aunque ellos no atrapen el ratón: puede que sí lo haga alguna de sus figuras, y eso lo sabe quien los dibuja.
    pub fn hit_test_drawings(&self, stacking: &StackingTree, scroll: &ScrollOffsets, point: Point) -> Vec<Hit> {
        self.search(stacking, scroll, point, true, true)
    }

    fn search(
        &self,
        stacking: &StackingTree,
        scroll: &ScrollOffsets,
        at: Point,
        all: bool,
        drawings: bool,
    ) -> Vec<Hit> {
        let (spot, found) = (Spot::pixel(at), Vec::new());
        Search { tree: self, stacking, scroll, spot, descent: Descent::new(self, scroll, spot), all, drawings, found }
            .run()
    }

    /// La caja atrapa el ratón (`pointer-events` y `visibility`).
    pub fn is_touchable(&self, id: BoxId) -> bool {
        let s = &self[id].style;
        *s.pointer_events() != PointerEvents::None && *s.visibility() == Visibility::Visible
    }
}

struct Search<'a> {
    tree: &'a LayoutTree,
    stacking: &'a StackingTree,
    scroll: &'a ScrollOffsets,
    /// El sitio de la ventana por el que se pregunta.
    spot: Spot,
    /// Ese sitio visto desde cada capa.
    descent: Descent<'a>,
    /// Busca todas en vez de quedarse con la primera.
    all: bool,
    /// Cuentan todos los `<svg>`.
    drawings: bool,
    found: Vec<Hit>,
}

/// Lo que queda por mirar, de lo más cercano a lo más lejano.
enum Step {
    Layer(LayerId),
    /// Lo que contiene una capa, sin las otras que lleva dentro.
    Content(LayerId),
    /// La caja que la crea: su fondo y su borde.
    Own(LayerId),
}

impl Search<'_> {
    fn run(mut self) -> Vec<Hit> {
        let view = self.tree[self.tree.root()].rect.to_f32();
        if !view.contains(self.spot.at) {
            return Vec::new();
        }
        let mut pending = vec![Step::Layer(self.stacking.root())];
        while let Some(step) = pending.pop() {
            match step {
                Step::Layer(id) => {
                    let layer = self.stacking.layer(id);
                    if !self.is_in_clip_path(layer.root) {
                        continue;
                    }
                    if self.begins_solid(layer.root) {
                        self.solid(id, &mut pending);
                        continue;
                    }
                    // Lo último en entrar es lo primero en mirarse.
                    pending.push(Step::Own(id));
                    pending.extend(layer.below.iter().map(|l| Step::Layer(*l)));
                    pending.push(Step::Content(id));
                    pending.extend(layer.above.iter().map(|l| Step::Layer(*l)));
                }
                Step::Content(id) => {
                    let layer = self.stacking.layer(id);
                    let parts: Vec<_> =
                        layer.parts.iter().filter_map(|part| Some((*part, self.enter(*part)?))).collect();
                    self.content(layer.root, &parts);
                }
                Step::Own(id) => {
                    let layer = self.stacking.layer(id);
                    if self.tree[layer.root].is_fragmented() {
                        self.around(&layer.parts);
                    } else if let Some(local) = self.enter(layer.root) {
                        self.own(layer.root, local);
                    }
                }
            }
            if self.is_done() {
                break;
            }
        }
        self.found
    }

    /// Con una caja empieza un contexto 3D: lo que lleva está cada cosa a su profundidad.
    fn begins_solid(&self, root: BoxId) -> bool {
        let tree = self.tree;
        tree.keeps_depth(root) && !tree.container(root).is_some_and(|around| tree.keeps_depth(around))
    }

    /// Lo que hay que mirar de un contexto 3D, con lo que queda más cerca por ese punto al final. A la misma profundidad va como siempre.
    fn solid(&mut self, id: LayerId, pending: &mut Vec<Step>) {
        let (stacking, tree) = (self.stacking, self.tree);
        let mut steps: Vec<(f64, Step)> = Vec::new();
        let mut open = vec![Step::Layer(id)];
        while let Some(step) = open.pop() {
            let (Step::Layer(at) | Step::Content(at) | Step::Own(at)) = step;
            let layer = stacking.layer(at);
            // Lo que está en una caja que aplasta lo que lleva queda a la profundidad de ella, aunque dentro haya otro contexto 3D.
            let is_deep = tree.container(layer.root).is_some_and(|around| tree.keeps_depth(around));
            if matches!(step, Step::Layer(_)) && tree.keeps_depth(layer.root) && (is_deep || at == id) {
                // De lo más lejano a lo más cercano, que es como van a quedar.
                open.extend(layer.above.iter().rev().map(|l| Step::Layer(*l)));
                open.push(Step::Content(at));
                open.extend(layer.below.iter().rev().map(|l| Step::Layer(*l)));
                open.push(Step::Own(at));
                continue;
            }
            let is_own = (is_deep || at == id) && !tree[layer.root].is_fragmented();
            let plane = if is_own { Some(layer.root) } else { tree.container(layer.root) };
            let depth = plane.and_then(|plane| self.descent.depth(plane)).filter(|depth| !depth.is_nan());
            // Dos planos que son el mismo no dan justo el mismo número.
            steps.push((depth.map_or(f64::NEG_INFINITY, |depth| (depth * 64.0).round() + 0.0), step));
        }
        steps.sort_by(|a, b| a.0.total_cmp(&b.0));
        pending.extend(steps.into_iter().map(|(_, step)| step));
    }

    fn is_done(&self) -> bool {
        !self.all && !self.found.is_empty()
    }

    fn add(&mut self, id: BoxId, local: &Spot) {
        let is_drawing = |b: &LayoutBox| matches!(&b.kind, BoxKind::Replaced(r) if r.kind == ReplacedKind::Svg);
        if (self.tree.is_touchable(id) || (self.drawings && is_drawing(&self.tree[id])))
            && self.found.last().is_none_or(|last| last.id != id)
        {
            self.found.push(Hit { id, local: local.at });
        }
    }

    /// El punto en las coordenadas de la caja de una capa, si nadie lo tapa.
    fn enter(&mut self, root: BoxId) -> Option<Spot> {
        let tree = self.tree;
        if !tree[root].is_fragmented() {
            return self.descent.to(root);
        }
        let container = tree.container(root)?;
        let p = self.descent.to(container)?;
        let p = tree.to_flow(container, self.contents(container, p)?)?;
        Some(p.moved(-tree.stuck_offset(root, self.scroll).to_f32()))
    }

    /// El punto como lo ve el contenido de una caja, que puede estar desplazado. `None` si ahí lo recorta.
    fn contents(&self, id: BoxId, p: Spot) -> Option<Spot> {
        let tree = self.tree;
        tree.shows(id, &p).then(|| p.moved(tree.scroll_offset(id, self.scroll).to_f32()))
    }

    /// Lo que contiene una caja que se pinta entera, sin contar sus capas: primero las líneas, luego los flotantes y por último los fondos. `parts`
    /// son sus partes, casi siempre solo ella misma. En las que son trozos de una caja en línea, el punto va en las coordenadas de su contenedor.
    fn content(&mut self, root: BoxId, parts: &[(BoxId, Spot)]) {
        let tree = self.tree;
        let phases: Vec<Phases<Spot>> = parts.iter().map(|(part, p)| self.phases(*part, *p)).collect();
        for ((part, p), phases) in parts.iter().zip(&phases).rev() {
            for (id, p) in phases.blocks.iter().rev() {
                self.foreground(*id, *p, root);
                if self.is_done() {
                    return;
                }
            }
            if tree[*part].is_fragmented() {
                self.lines(*part, *p, Some(*part));
            }
            if self.is_done() {
                return;
            }
        }
        for (id, p) in phases.iter().flat_map(|phases| &phases.floats).rev() {
            self.whole(*id, *p);
        }
        for phases in phases.iter().rev() {
            self.backgrounds(&phases.blocks, root);
        }
    }

    /// Una caja en línea con capa propia es también los bloques que la han partido, y va detrás de todos ellos.
    fn around(&mut self, parts: &[BoxId]) {
        let tree = self.tree;
        for part in parts.iter().rev().filter(|part| tree[**part].is_fragmented() && tree[**part].continues.1) {
            if !self.is_done()
                && let Some(before) = tree.container(*part)
                && let Some(container) = tree.container(before)
                && let Some(p) = self.enter(container)
            {
                self.strip(before, container, p.moved(-tree.stuck_offset(*part, self.scroll).to_f32()), true);
            }
        }
    }

    /// Lo que se pinta de una parte, con el punto en las coordenadas de cada caja. Se salta lo que no lo toca.
    fn phases(&self, part: BoxId, p: Spot) -> Phases<Spot> {
        let tree = self.tree;
        // Buscar la columna en la que cae el punto cuesta mirarlas todas, y es la misma para todas las hijas.
        let mut known: Option<(BoxId, Option<Spot>)> = None;
        self.stacking.phases(
            tree,
            part,
            p,
            &mut Broods::default(),
            |_, _| None,
            |parent, p, child| {
                let mut inside = if tree[parent].is_fragmented() { *p } else { self.contents(parent, *p)? };
                if tree.flows_in_columns(child, parent) {
                    if known.as_ref().is_none_or(|(of, _)| *of != parent) {
                        known = Some((parent, tree.to_flow(parent, inside)));
                    }
                    inside = known.as_ref().and_then(|(_, spot)| *spot)?;
                }
                if tree[child].is_fragmented() {
                    return Some(inside);
                }
                // Si no toca nada de lo suyo no hace falta mirar dentro.
                let p = inside.moved(-tree[child].rect.origin().to_f32());
                let is_split = tree[child].splits_inline || is_piece(tree, child) || goes_on(tree, child);
                (is_split || p.touches(&tree[child].extent.to_f32())).then_some(p)
            },
        )
    }

    /// Las líneas de un bloque, o los elementos si es un contenedor flexible o una rejilla.
    fn foreground(&mut self, id: BoxId, p: Spot, root: BoxId) {
        let tree = self.tree;
        if matches!(tree[id].kind, BoxKind::Replaced(_)) && id != root {
            // Una imagen se pinta con el texto aunque sea un bloque.
            self.own(id, p);
            return;
        }
        let Some(inside) = self.contents(id, p) else { return };
        if matches!(tree[id].kind, BoxKind::Flex | BoxKind::Grid) {
            for child in paint_order_children(tree, id).into_iter().rev() {
                if self.stacking.layer_at(child).is_none() && !tree[child].is_fragmented() {
                    self.whole(child, inside.moved(-tree[child].rect.origin().to_f32()));
                }
            }
        }
        if let Some(inside) = tree.to_flow(id, inside) {
            self.lines(id, inside, None);
        }
    }

    /// Los fondos de unos bloques, menos el de la caja que se está pintando.
    fn backgrounds(&mut self, blocks: &[(BoxId, Spot)], root: BoxId) {
        let tree = self.tree;
        for (i, (id, p)) in blocks.iter().enumerate().rev().filter(|(_, (id, _))| *id != root) {
            if self.is_done() {
                return;
            }
            let is_first = |id: BoxId| tree[id].children().first().is_some_and(|c| !tree[*c].continues.0);
            if goes_on(tree, *id) && is_first(*id) {
                // Justo delante de las cajas anónimas van las franjas de la caja en línea que contienen.
                let container = tree[*id].parent();
                if let Some((container, p)) = blocks[..i].iter().rev().find(|(b, _)| Some(*b) == container) {
                    self.strips(*id, *container, *p);
                }
            }
            if !self.is_done() {
                self.own(*id, *p);
            }
        }
    }

    /// Las franjas de una caja en línea partida, de la última a la primera. `first` es la caja anónima con su primer trozo.
    fn strips(&mut self, first: BoxId, container: BoxId, p: Spot) {
        let tree = self.tree;
        let siblings = tree[container].children();
        let group = siblings.iter().position(|c| *c == first).map_or(&[][..], |at| &siblings[at..]);
        let end = group.iter().position(|c| is_piece(tree, *c) && !goes_on(tree, *c)).unwrap_or(group.len());
        for piece in group[..end].iter().rev().filter(|c| goes_on(tree, **c)) {
            self.strip(*piece, container, p, false);
            if self.is_done() {
                return;
            }
        }
    }

    /// Los bloques que parten una caja en línea son también parte de ella, con todo el ancho de su contenedor y los huecos que hay entre ellos.
    /// `piece` es la caja anónima con el trozo que tienen delante. Si la caja en línea tiene capa propia se mira en ella, y entonces `in_layer` es
    /// verdadero.
    fn strip(&mut self, piece: BoxId, container: BoxId, p: Spot, in_layer: bool) {
        let tree = self.tree;
        let siblings = tree[container].children();
        let after = siblings.iter().skip_while(|c| **c != piece).skip(1).find(|c| is_piece(tree, **c));
        let Some(after) = after.and_then(|next| tree[*next].children().first()) else { return };
        // La de más adentro es la que está delante.
        let mut before = piece;
        while let Some(inner) = tree[before].children().last().filter(|c| tree[**c].continues.1) {
            before = *inner;
        }
        let has_layer = std::iter::successors(Some(before), |b| tree[*b].parent().filter(|p| tree[*p].is_fragmented()))
            .any(|inline| self.stacking.layer_at(inline).is_some());
        if has_layer != in_layer {
            return;
        }
        let Some(p) = self.contents(container, p).and_then(|p| tree.to_flow(container, p)) else { return };
        let Some((_, strips)) = tree.blocks_between(before, *after) else { return };
        if strips.iter().any(|strip| p.touches(&strip.to_f32())) {
            self.add(before, &p);
        }
    }

    /// Lo que rodea a los bloques que parten una caja en línea va en una caja anónima, salvo que su contenedor no tenga nada más.
    fn is_wrapped(&self, piece: BoxId) -> bool {
        let tree = self.tree;
        let is_plain_block = |b: &LayoutBox| {
            b.source != Source::Anonymous
                && !b.splits_inline
                && !b.is_apart()
                && b.float.is_none()
                && !b.is_out_of_flow()
        };
        tree[piece].parent().is_some_and(|p| tree[p].children().iter().any(|c| is_plain_block(&tree[*c])))
    }

    /// Las cajas anónimas que rodean a los bloques que parten una caja en línea hacen de una sola, que está detrás de todos ellos. La representa la
    /// primera: esta es su altura.
    fn group_height(&self, first: BoxId) -> f32 {
        let tree = self.tree;
        let own = tree[first].rect;
        let Some(container) = tree.container(first) else { return own.height.to_f32() };
        let siblings = tree[container].children();
        let at = siblings.iter().position(|c| *c == first).unwrap_or_default();
        let last = siblings[at..].iter().find(|c| is_piece(tree, **c) && !goes_on(tree, **c));
        last.map_or(own.height, |last| tree[*last].rect.bottom() - own.y).to_f32()
    }

    /// Una caja con todo lo suyo.
    fn whole(&mut self, id: BoxId, p: Spot) {
        if !self.is_done() {
            self.content(id, &[(id, p)]);
        }
        if !self.is_done() {
            self.own(id, p);
        }
    }

    /// Las líneas de una caja o, con `only`, lo que hay en las de su contenedor dentro de una caja en línea.
    fn lines(&mut self, id: BoxId, p: Spot, only: Option<BoxId>) {
        let tree = self.tree;
        let owner = if only.is_some() { tree.container(id).unwrap_or(id) } else { id };
        let mut here: Vec<(BoxId, bool)> = Vec::new();
        // Qué parte de cada línea hay que mirar.
        let mut spans: Vec<(&Line, Range<usize>)> = Vec::new();
        if only.is_some() {
            // Las de una caja en línea con capa propia se miran de arriba abajo, como en Chromium.
            for (n, item) in tree.places(id) {
                let line = &tree[owner].lines[n];
                match spans.last_mut() {
                    Some((last, span)) if std::ptr::eq(*last, line) => span.end = item + 1,
                    _ => spans.push((line, item..item + 1)),
                }
            }
        } else {
            spans.extend(tree[owner].lines.iter().rev().map(|line| (line, 0..line.items.len())));
        }
        for (line, span) in spans {
            let (mut own, mut is_taken) = (false, false);
            here.clear();
            let mut i = span.start;
            while let Some(item) = line.items.get(i).filter(|_| i < span.end) {
                i += 1;
                let (id, is_here, inside): (BoxId, bool, u32) = match item {
                    LineItem::Text(text) => (text.id, p.touches_text(&text.rect.to_f32()), 0),
                    LineItem::Inline(fragment) => (fragment.id, p.touches(&fragment.rect.to_f32()), fragment.inside),
                    LineItem::Atomic(id) => (*id, true, 0),
                };
                if only == Some(id) {
                    // Desde aquí es suyo todo lo que lleva dentro.
                    own |= is_here;
                    self.collect(&line.items[i..i + inside as usize], &p, &mut here);
                    i += inside as usize;
                } else if only.is_some() {
                    continue;
                } else if self.stacking.layer_at(id).is_some() {
                    is_taken |= is_here
                        && (inside > 0 || p.touches(&tree[id].border_box().translate(tree[id].rect.origin()).to_f32()));
                    i += inside as usize;
                } else if is_here {
                    here.push((id, matches!(item, LineItem::Atomic(_))));
                }
            }
            for &(id, is_atomic) in here.iter().rev() {
                if is_atomic {
                    self.whole(id, p.moved(-tree[id].rect.origin().to_f32()));
                } else {
                    self.add(id, &p);
                }
                if self.is_done() {
                    return;
                }
            }
            if own {
                self.add(id, &p);
                if self.is_done() {
                    return;
                }
            }
            // Donde no hay nada escrito, la línea es de quien la contiene, y tapa los fondos de lo que tenga debajo. En Chromium no llega más allá
            // de lo que mide su contenedor, contado desde donde empieza ella, ni cuenta donde hay algo que está en otra capa.
            let (x, width) = line.filled;
            let most = tree[owner].rect.size();
            let area = Rect::new(x, line.rect.y, width.min(most.width), line.rect.height.min(most.height));
            if only.is_none() && !is_taken && p.touches(&area.to_f32()) {
                self.add(owner, &p);
                if self.is_done() {
                    return;
                }
            }
        }
    }

    /// Lo que hay en el punto de una parte de una línea, sin contar lo que está en otras capas.
    fn collect(&self, items: &[LineItem], p: &Spot, out: &mut Vec<(BoxId, bool)>) {
        let mut i = 0;
        while let Some(item) = items.get(i) {
            i += 1;
            let (id, inside, is_here) = match item {
                LineItem::Text(text) => (text.id, 0, p.touches_text(&text.rect.to_f32())),
                LineItem::Inline(fragment) => (fragment.id, fragment.inside, p.touches(&fragment.rect.to_f32())),
                LineItem::Atomic(id) => (*id, 0, true),
            };
            if self.stacking.layer_at(id).is_some() {
                i += inside as usize;
            } else if is_here {
                out.push((id, matches!(item, LineItem::Atomic(_))));
            }
        }
    }

    /// El fondo y el borde de una caja.
    fn own(&mut self, id: BoxId, p: Spot) {
        let tree = self.tree;
        let b = &tree[id];
        if b.is_fragmented() {
            // Ya se ha mirado con lo que contiene.
            return;
        }
        // Las filas no se tocan: se tocan sus celdas, y entre ellas, la tabla.
        let is_structure = matches!(
            b.kind,
            BoxKind::TableRow | BoxKind::TableRowGroup | BoxKind::TableColumn | BoxKind::TableColumnGroup
        );
        if is_piece(tree, id) {
            let is_first = b.children().first().is_some_and(|c| !tree[*c].continues.0);
            if is_first
                && self.is_wrapped(id)
                && p.touches(&Rect::new(0.0, 0.0, b.rect.width.to_f32(), self.group_height(id)))
            {
                self.add(id, &p);
            }
            return;
        }
        // Las columnas que no caben se salen de la caja, pero siguen siendo suyas.
        let in_column = |columns: &Columns| {
            let mut areas = columns
                .slices
                .iter()
                .map(|s| Rect::new(s.flow.x, s.flow.y, s.flow.width, s.height).translate(s.shift).to_f32());
            areas.any(|area| p.touches(&area))
        };
        if b.columns.as_deref().is_some_and(in_column) {
            self.add(id, &p);
            return;
        }
        // En una tabla también cuenta lo que ocupan los títulos, con sus márgenes.
        if !is_structure && p.touches(&b.border_box().to_f32()) && tree.is_in_corners(id, &p, Default::default()) {
            self.add(id, &p);
        }
    }

    /// El punto está dentro del `clip-path` de una caja, si tiene alguno.
    fn is_in_clip_path(&self, id: BoxId) -> bool {
        let Some((path, rule)) = self.tree.clip_path(id) else { return true };
        self.tree.from_viewport(id, self.spot.at, self.scroll).is_some_and(|p| path.contains(p, rule))
    }
}
