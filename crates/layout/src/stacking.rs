//! Qué se pinta encima de qué: contextos de apilamiento (CSS 2 apéndice E, CSS Positioned Layout 3 §9).
//!
//! El pintado recorre este árbol de atrás hacia delante y la búsqueda de qué hay bajo el ratón, de delante hacia atrás. Que las dos usen
//! el mismo es lo que garantiza que se pulse lo que se ve.

use faro_base::hash::HashMap;

use faro_base::Lu;
use faro_css::Stirring;
use faro_css::values::{AutoOr, Contain, PositionScheme, TransformStyle};

use crate::tree::{BoxId, BoxKind, LayoutBox, LayoutTree};

/// Identifica una capa dentro de su [`StackingTree`].
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct LayerId(u32);

impl LayerId {
    fn index(self) -> usize {
        self.0 as usize
    }
}

/// Una caja que se pinta de una vez, con todo lo que contiene menos las demás capas.
///
/// Son capas los contextos de apilamiento y las cajas posicionadas. Para pintar una:
///
/// 1. El fondo y el borde de [`root`](Self::root), si no es una caja en línea.
/// 2. Las capas de [`below`](Self::below), en orden.
/// 3. Los fondos y bordes de los bloques en flujo que contiene, en el orden del árbol.
/// 4. Los flotantes, cada uno entero (pasos 1, 3, 4 y 5) antes que el siguiente.
/// 5. Las líneas: cajas en línea, texto, y cada caja atómica (`inline-block`, una imagen…) entera. Después, los contornos.
/// 6. Las capas de [`above`](Self::above), en orden.
///
/// En los pasos 3 a 5 se salta cualquier caja que sea parte de otra capa ([`StackingTree::layer_at`]): le toca en la suya. Los trozos de una
/// caja en línea están en las líneas de su contenedor.
#[derive(Clone, PartialEq, Debug)]
pub struct Layer {
    /// La caja que la crea. De una caja en línea partida, el primer trozo.
    pub root: BoxId,
    /// Todas las partes de la caja, en orden. Casi siempre es solo la raíz. Una caja en línea que ha partido algún bloque se pinta de una vez, con
    /// todos sus trozos y con esos bloques, aunque en el árbol no cuelguen de ella: cada paso se da en todas las partes antes que el siguiente.
    pub parts: Vec<BoxId>,
    /// Es un contexto de apilamiento. Las que no lo son tienen `z-index: auto`: se pintan enteras, pero las capas que llevan dentro
    /// compiten en el contexto de fuera, así que `below` y `above` están vacías.
    pub is_context: bool,
    /// Contextos con `z-index` negativo, de atrás hacia delante.
    pub below: Vec<LayerId>,
    /// Las demás capas del contexto, de atrás hacia delante.
    pub above: Vec<LayerId>,
}

/// Todas las capas de un documento.
#[derive(Clone, PartialEq, Debug)]
pub struct StackingTree {
    layers: Vec<Layer>,
    /// Capa de la que es parte cada caja.
    of_box: Vec<Option<LayerId>>,
}

/// Lo que solo hace falta mientras se construye el árbol, por capa.
struct Draft {
    /// El contexto en el que compiten las capas que lleva dentro: ella misma si lo es, y si no, el suyo.
    context: LayerId,
    /// Las capas que compiten en ella, con su `z-index`, en el orden del árbol.
    inside: Vec<(i32, LayerId)>,
}

impl StackingTree {
    /// Ordena las cajas de un documento.
    pub fn new(tree: &LayoutTree) -> StackingTree {
        let mut out = StackingTree { layers: Vec::new(), of_box: vec![None; tree.len()] };
        let root = out.add(tree.root(), true);
        let mut drafts = vec![Draft { context: root, inside: Vec::new() }];

        // Recorrido con pila propia: cada caja lleva el contexto en el que compite.
        let mut pending: Vec<(BoxId, LayerId)> = Vec::new();
        let queue = |id: BoxId, context: LayerId, pending: &mut Vec<(BoxId, LayerId)>| {
            pending.extend(paint_order_children(tree, id).into_iter().rev().map(|child| (child, context)));
        };
        queue(tree.root(), root, &mut pending);
        while let Some((id, outer)) = pending.pop() {
            // Un bloque que ha partido una caja en línea no cuelga de ella en el árbol, pero está dentro.
            let around = tree.enclosing_inlines(id).find_map(|inline| out.layer_at(inline));
            let context = around.map_or(outer, |layer| drafts[layer.index()].context);
            let first_piece = tree.pieces_of(id).first().filter(|first| **first != id);
            let own = if let Some(layer) = first_piece.and_then(|first| out.layer_at(*first)) {
                out.join(layer, id);
                Some(layer)
            } else if let Some(z) = stack_level(tree, id) {
                let is_context = creates_stacking_context(tree, id);
                let layer = out.add(id, is_context);
                drafts.push(Draft { context: if is_context { layer } else { context }, inside: Vec::new() });
                if tree.is_withheld(id) {
                    // Nadie llega hasta ella, ni a lo que lleva dentro.
                    continue;
                }
                drafts[context.index()].inside.push((z, layer));
                Some(layer)
            } else {
                around.inspect(|layer| out.join(*layer, id))
            };
            queue(id, own.map_or(context, |layer| drafts[layer.index()].context), &mut pending);
        }

        for (layer, Draft { mut inside, .. }) in out.layers.iter_mut().zip(drafts) {
            // Con el mismo `z-index` manda el orden del árbol, que es el que ya tienen.
            inside.sort_by_key(|(z, _)| *z);
            let split = inside.partition_point(|(z, _)| *z < 0);
            layer.above = inside.split_off(split).into_iter().map(|(_, layer)| layer).collect();
            layer.below = inside.into_iter().map(|(_, layer)| layer).collect();
        }
        out
    }

    fn add(&mut self, root: BoxId, is_context: bool) -> LayerId {
        let id = LayerId(self.layers.len() as u32);
        self.layers.push(Layer { root, parts: Vec::new(), is_context, below: Vec::new(), above: Vec::new() });
        self.join(id, root);
        id
    }

    fn join(&mut self, layer: LayerId, part: BoxId) {
        self.layers[layer.index()].parts.push(part);
        self.of_box[part.index()] = Some(layer);
    }

    /// La capa de la ventana, por la que se empieza.
    pub fn root(&self) -> LayerId {
        LayerId(0)
    }

    /// Una capa.
    pub fn layer(&self, id: LayerId) -> &Layer {
        &self.layers[id.index()]
    }

    /// La capa de la que es parte una caja: la que crea ella misma o, si parte una caja en línea, la de esta. `None` si va en la de quien la contiene.
    pub fn layer_at(&self, id: BoxId) -> Option<LayerId> {
        self.of_box[id.index()]
    }

    /// Reparte lo que hay dentro de una caja que se pinta entera (una parte de una capa, un flotante o una caja atómica) entre los pasos en los
    /// que se pinta. No entra en otras capas ni en otras cajas que también se pintan enteras.
    ///
    /// Cada caja va con un dato que se calcula al bajar: su posición, qué la recorta… `at` es el de la raíz, y `child` da el de una hija a partir
    /// de su madre y del de su madre. Si no devuelve ninguno se salta la hija con todo lo que contiene, y si devuelve varios la hija sale varias
    /// veces: la que está repartida en columnas se pinta una vez en cada una.
    ///
    /// `span` dice en qué parte de una caja se puede ver algo de lo que contiene, si se sabe: con miles de hijas no se pueden mirar todas en cada
    /// dibujo, ni en cada columna. `broods` se guarda entre una llamada y otra del mismo dibujo.
    pub fn phases<T, I: IntoIterator<Item = T>>(
        &self,
        tree: &LayoutTree,
        root: BoxId,
        at: T,
        broods: &mut Broods<'_>,
        span: impl Fn(BoxId, &T) -> Option<Span>,
        mut child: impl FnMut(BoxId, &T, BoxId) -> I,
    ) -> Phases<T> {
        let mut out = Phases { blocks: Vec::new(), floats: Vec::new() };
        let mut pending = vec![(root, at)];
        while let Some((id, at)) = pending.pop() {
            let b = &tree[id];
            if id != root {
                if b.float.is_some() {
                    out.floats.push((id, at));
                    continue;
                }
                if b.inline_level && !b.is_fragmented() {
                    // Es una letra más de su línea.
                    continue;
                }
            }
            // Los elementos de flex y de rejilla se pintan enteros, como las cajas de una línea.
            if !matches!(b.kind, BoxKind::Flex | BoxKind::Grid) {
                let from = pending.len();
                let asks = broods.asks;
                let brood = broods.known.entry(id).or_insert_with(|| Brood::new(self, tree, id, asks));
                for c in brood.within(span(id, &at)) {
                    pending.extend(child(id, &at, c).into_iter().map(|at| (c, at)));
                }
                pending[from..].reverse();
            }
            if !b.is_fragmented() {
                out.blocks.push((id, at));
            }
        }
        out
    }
}

/// Entre qué alturas de una caja, en sus coordenadas, se puede ver algo de lo que contiene.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Span {
    /// La primera.
    pub top: Lu,
    /// La última.
    pub bottom: Lu,
    /// Hay que pasar también por las hijas que no se ven pero piden algo.
    pub asks: bool,
}

/// Las hijas de las cajas por las que ya ha pasado [`StackingTree::phases`].
#[derive(Debug, Default)]
pub struct Broods<'a> {
    known: HashMap<BoxId, Brood>,
    asks: &'a [bool],
}

impl<'a> Broods<'a> {
    /// `asks` dice, de cada caja del árbol, si hay que pasar por ella aunque no se vea.
    pub fn new(asks: &'a [bool]) -> Broods<'a> {
        Broods { known: HashMap::default(), asks }
    }
}

/// Las hijas de una caja que van en su misma capa, menos los textos y los `<br>`, que no dan nada.
#[derive(Debug)]
struct Brood {
    children: Vec<BoxId>,
    /// De cada una, hasta dónde llega la que más de las que hay hasta ella, y desde dónde la que antes empieza de las que hay desde ella.
    reach: Vec<(Lu, Lu)>,
    /// Las que piden algo aunque no se vean: su puesto entre las demás.
    asking: Vec<usize>,
}

impl Brood {
    fn new(stacking: &StackingTree, tree: &LayoutTree, id: BoxId, asks: &[bool]) -> Brood {
        let is_letters = |c: &BoxId| tree[*c].is_fragmented() && tree[*c].children().is_empty();
        let all = tree[id].children().iter().copied();
        let children: Vec<BoxId> = all.filter(|c| stacking.layer_at(*c).is_none() && !is_letters(c)).collect();
        let mut end = Lu::MIN;
        let mut reach: Vec<(Lu, Lu)> = Vec::with_capacity(children.len());
        for c in &children {
            let b = &tree[*c];
            let area = b.extent.union(&b.border_box()).translate(b.rect.origin());
            let (top, bottom) = if b.is_fragmented() { (Lu::MIN, Lu::MAX) } else { (area.y, area.bottom()) };
            end = end.max(bottom);
            reach.push((end, top));
        }
        let mut start = Lu::MAX;
        for (_, top) in reach.iter_mut().rev() {
            start = start.min(*top);
            *top = start;
        }
        let is_asking = |i: &usize| asks.get(children[*i].index()).is_some_and(|asks| *asks);
        let asking = (0..children.len()).filter(is_asking).collect();
        Brood { children, reach, asking }
    }

    /// Las que pueden tener algo en esa parte, y alguna más.
    fn within(&self, span: Option<Span>) -> impl Iterator<Item = BoxId> {
        let (mut from, mut to, mut asking) = (0, self.children.len(), &[][..]);
        if let Some(span) = span {
            from = self.reach.partition_point(|(end, _)| *end < span.top);
            to = self.reach.partition_point(|(_, start)| *start <= span.bottom).max(from);
            asking = if span.asks { &self.asking } else { &[] };
        }
        let before = &asking[..asking.partition_point(|i| *i < from)];
        let after = &asking[asking.partition_point(|i| *i < to)..];
        before.iter().copied().chain(from..to).chain(after.iter().copied()).map(|i| self.children[i])
    }
}

/// Lo que se pinta de una caja entera, por pasos. Ver [`StackingTree::phases`].
#[derive(Clone, Debug)]
pub struct Phases<T> {
    /// Los bloques en flujo, en el orden del árbol: primero se pintan los fondos de todos y después las líneas de todos. La primera es la propia
    /// caja, salvo que sea en línea. Los contenedores flex y las rejillas llevan en el segundo paso a sus hijas, cada una entera y en el orden de
    /// [`paint_order_children`].
    pub blocks: Vec<(BoxId, T)>,
    /// Los flotantes, que van entre los fondos y las líneas.
    pub floats: Vec<(BoxId, T)>,
}

/// Los hijos de una caja en el orden en que se pintan: el del documento, salvo que `order` diga otra cosa en flex y rejilla.
pub fn paint_order_children(tree: &LayoutTree, id: BoxId) -> Vec<BoxId> {
    let mut children = tree[id].children().to_vec();
    if matches!(tree[id].kind, BoxKind::Flex | BoxKind::Grid) {
        // Los que están fuera del flujo no participan en `order`: cuentan como cero.
        children.sort_by_key(|c| if tree[*c].is_out_of_flow() { 0 } else { *tree[*c].style.order() });
    }
    children
}

/// Es un elemento de un contenedor flexible o de una rejilla: su `z-index` vale aunque no esté posicionado.
fn is_flex_or_grid_item(tree: &LayoutTree, id: BoxId) -> bool {
    tree[id].parent().is_some_and(|p| matches!(tree[p].kind, BoxKind::Flex | BoxKind::Grid))
}

/// Lo que decide si una caja es una capa y cuál va encima. Mientras no cambie en ninguna, el orden de la página es el mismo.
pub(crate) fn rank(tree: &LayoutTree, id: BoxId) -> (Option<i32>, bool) {
    (stack_level(tree, id), creates_stacking_context(tree, id))
}

/// Altura a la que compite una caja, o `None` si no es una capa.
fn stack_level(tree: &LayoutTree, id: BoxId) -> Option<i32> {
    let b = &tree[id];
    let can_have_z = b.is_positioned() || is_flex_or_grid_item(tree, id);
    match b.style.z_index() {
        AutoOr::Value(z) if can_have_z => Some(*z),
        _ => (b.is_positioned() || creates_stacking_context(tree, id)).then_some(0),
    }
}

/// Verdadero si una caja crea un contexto de apilamiento.
pub fn creates_stacking_context(tree: &LayoutTree, id: BoxId) -> bool {
    let b = &tree[id];
    if b.is_topmost() {
        // La raíz del documento y lo que está en la capa superior (diálogos modales, `popover`), que cuelga directamente de la ventana.
        return true;
    }
    let s = &*b.style;
    let positioned = match b.position() {
        PositionScheme::Fixed | PositionScheme::Sticky => true,
        PositionScheme::Static => is_flex_or_grid_item(tree, id) && !s.z_index().is_keyword(),
        _ => !s.z_index().is_keyword(),
    };
    positioned || has_group_effect(b) || has_plane_effect(b)
}

/// Efectos que se aplican al resultado de pintar toda la rama, o que se están animando. Valen también para las cajas en línea.
fn has_group_effect(b: &LayoutBox) -> bool {
    !matches!(b.kind, BoxKind::Text(_) | BoxKind::LineBreak | BoxKind::WordBreak)
        && (b.style.makes_group() || b.style.stirring().has(Stirring::CONTEXT))
}

/// Transformaciones y contención, que solo afectan a las cajas con rectángulo propio.
fn has_plane_effect(b: &LayoutBox) -> bool {
    let s = &*b.style;
    b.is_transformable()
        && (b.is_transformed()
            || !s.perspective().is_keyword()
            || *s.transform_style() == TransformStyle::Preserve3d
            || s.contain().contains(Contain::LAYOUT)
            || s.contain().contains(Contain::PAINT)
            || ["transform", "translate", "rotate", "scale", "perspective"].iter().any(|p| s.will_change().contains(p)))
}
