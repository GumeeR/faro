//! Pasar de un dibujo al siguiente moviendo lo que ya está hecho.
//!
//! Al desplazar una página, al llegar un mensaje a un chat o al abrirse un apartado, casi todo sigue igual, unos píxeles más arriba o más abajo. Volver a
//! rellenarlo es lo que más cuesta de un fotograma, y el resultado ya está en el lienzo: basta con copiarlo a su sitio nuevo y dibujar lo que asoma y lo
//! que no se ha movido con lo demás, como una cabecera fija.
//!
//! Para eso se emparejan los elementos de las dos listas. Un píxel movido vale si todo lo que lo tapa ahora estaba en la otra lista, en el mismo orden y
//! movido lo mismo, y si tampoco le falta nada de lo que lo tapaba. Lo demás se vuelve a dibujar: puede sobrar, pero no faltar.

use std::hash::{BuildHasher, Hash, Hasher};
use std::sync::Arc;

use faro_base::hash::{FastState, HashMap};
use faro_base::{Affine, Path, PathCmd, Point, Rect, Sides, Size};
use faro_gfx::{Filter, Projection};

use crate::changes::{same_drawing, same_inside, same_paint, same_picture};
use crate::glyphs::place;
use crate::list::{ClipId, DisplayList, Draw, Film, Group, Item, Paint, Shape, Text, reach};
use crate::raster::{BAND, shape_bounds};

/// Cómo poner al día un lienzo que tiene otro dibujo.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Update {
    /// Lo que solo se ha movido: la zona en la que queda, en píxeles, y cuántas filas ha bajado.
    pub moved: Option<(Rect<i32>, i32)>,
    /// Lo que hay que dibujar después, en píxeles. No se solapan.
    pub dirty: Vec<Rect<i32>>,
}

/// Lo que tienen que abultar entre todos los elementos que se mueven igual para que compense buscarles pareja, en partes de la ventana.
const ENOUGH: f32 = 0.05;

/// Con más cristales que estos no se prueba: cuáles se desenfocan depende de todos los que se ven.
const MAX_GLASSES: usize = 16;

/// Lo que se puede equivocar una posición, en píxeles, sin que se note.
const EPSILON: f32 = 1.0 / 256.0;

const NONE: usize = usize::MAX;

/// Lo que se ve por una lente no se mira suelto: lo que ocupa está en las coordenadas de su otro lado.
const BEHIND: usize = NONE - 1;

impl DisplayList {
    /// Lo que hay que hacer para que un lienzo de `size` píxeles que tiene dibujada la lista `old` a esa escala tenga esta. `None` si sale más a cuenta
    /// dibujarla entera.
    pub fn update_since(&self, old: &DisplayList, scale: f32, size: Size<i32>) -> Option<Update> {
        let window = Rect::new(0, 0, size.width, size.height);
        let (before, after) = (Side::new(old), Side::new(self));
        let glasses = |side: &Side<'_>| (0..side.list.items.len()).filter(|index| side.glass(*index).is_some()).count();
        if glasses(&before).max(glasses(&after)) > MAX_GLASSES {
            return None;
        }
        let mut motion =
            Motion { old: &before, new: &after, scale, window, by: 0.0, rows: 0, clips: HashMap::default() };
        if let Some((by, rows)) = motion.find() {
            (motion.by, motion.rows) = (by, rows);
        }
        motion.update()
    }
}

/// Una lista con lo que hace falta para buscar en ella.
struct Side<'a> {
    list: &'a DisplayList,
    /// Por cada elemento, el grupo en el que está, o [`BEHIND`].
    parents: Vec<usize>,
    /// Los que se emparejan por sí mismos, por orden: todos menos los grupos que tienen algo dentro. Lo que va inclinado cuenta como uno solo.
    leaves: Vec<Leaf>,
}

/// Uno de los que se emparejan.
struct Leaf {
    index: usize,
    /// Lo que se puede saber de cómo es sin contar a qué altura está.
    look: u64,
    /// A qué altura está, en la página.
    y: f32,
}

impl<'a> Side<'a> {
    fn new(list: &'a DisplayList) -> Side<'a> {
        let (mut parents, mut leaves) = (Vec::with_capacity(list.items.len()), Vec::with_capacity(list.items.len()));
        let mut open: Vec<usize> = Vec::new();
        let mut behind = 0;
        for (index, item) in list.items.iter().enumerate() {
            if index < behind {
                parents.push(BEHIND);
                continue;
            }
            if let Some((_, group, _)) = list.lens(index) {
                parents.push(open.last().copied().unwrap_or(NONE));
                let (look, y) = look(list, item);
                leaves.push(Leaf { index, look, y });
                behind = group.end + 1;
                continue;
            }
            if let Draw::End = item.draw {
                open.pop();
            }
            parents.push(open.last().copied().unwrap_or(NONE));
            let is_leaf = match &item.draw {
                Draw::Begin(group) => {
                    open.push(index);
                    group.end == index + 1
                }
                Draw::End => false,
                _ => true,
            };
            if is_leaf {
                let (look, y) = look(list, item);
                leaves.push(Leaf { index, look, y });
            }
        }
        Side { list, parents, leaves }
    }

    fn item(&self, index: usize) -> &'a Item {
        &self.list.items[index]
    }

    fn group(&self, index: usize) -> Option<&'a Group> {
        if let Draw::Begin(group) = &self.item(index).draw { Some(group) } else { None }
    }

    /// Hasta dónde se nota un cristal esmerilado, en la página, y sus filtros. Solo depende de lo que tiene justo debajo, y no se sale de su figura si
    /// no lo desenfoca un grupo en el que está.
    fn glass(&self, index: usize) -> Option<(Rect, &'a [Filter])> {
        let (filters, shape) = self.group(index)?.backdrop.as_ref()?;
        if self.parents[index] == BEHIND {
            // No ve nada de lo de fuera: es parte de lo que se inclina.
            return None;
        }
        let around = self.groups(index).filter_map(|group| {
            let layer = &self.group(group)?.layer;
            Some(reach(&layer.filters, &self.list.space(self.item(group).space)))
        });
        let own = self.list.space(self.item(index).space).apply_rect(&shape_bounds(shape)?);
        Some((own.outset(Sides::all(around.sum())), filters))
    }

    /// Los grupos en los que está un elemento, de dentro afuera.
    fn groups(&self, index: usize) -> impl Iterator<Item = usize> {
        std::iter::successors(Some(self.parents[index]), |group| (*group != NONE).then(|| self.parents[*group]))
            .take_while(|group| *group != NONE)
    }
}

/// Un punto que se mueve con lo que se dibuja, en sus coordenadas.
fn anchor(draw: &Draw) -> Point {
    let start = |path: &Path| match path.cmds().first() {
        Some(PathCmd::MoveTo(p)) => *p,
        _ => Point::default(),
    };
    match draw {
        Draw::Fill(Shape::Rect(r) | Shape::Rounded(r, _), _) => r.origin(),
        Draw::Fill(Shape::Path(path, _), _) | Draw::Stroke(path, ..) => start(path),
        Draw::Image { target, .. } | Draw::Drawing(_, target) | Draw::Film { target, .. } => target.origin(),
        Draw::Shadow(rect, ..) => rect.origin(),
        Draw::Text(text) => text.glyphs.first().map_or(Point::default(), |(_, at)| *at),
        Draw::Begin(_) | Draw::End => Point::default(),
    }
}

/// Resume un elemento sin contar a qué altura está, y dice a cuál.
fn look(list: &DisplayList, item: &Item) -> (u64, f32) {
    let mut hasher = FastState::default().build_hasher();
    std::mem::discriminant(&item.draw).hash(&mut hasher);
    let space = list.space(item.space);
    let size = match &item.draw {
        Draw::Fill(Shape::Rect(r) | Shape::Rounded(r, _), _) | Draw::Shadow(r, ..) | Draw::Drawing(_, r) => r.size(),
        Draw::Image { target, .. } | Draw::Film { target, .. } => target.size(),
        // Los que no tienen nada dentro borran lo que ocupan.
        Draw::Begin(_) => item.bounds.size(),
        _ => Size::default(),
    };
    [space.a, space.b, space.c, space.d, size.width, size.height].map(f32::to_bits).hash(&mut hasher);
    match &item.draw {
        Draw::Fill(_, Paint::Color(color)) => color.to_rgba8().hash(&mut hasher),
        Draw::Text(text) => {
            (text.glyphs.len(), text.color.to_rgba8()).hash(&mut hasher);
            text.glyphs.iter().take(12).for_each(|(glyph, _)| glyph.hash(&mut hasher));
        }
        Draw::Image { image, .. } => Arc::as_ptr(image).hash(&mut hasher),
        _ => {}
    }
    let at = if let Draw::Begin(_) = item.draw { item.bounds.origin() } else { space.apply(anchor(&item.draw)) };
    at.x.to_bits().hash(&mut hasher);
    (hasher.finish(), at.y)
}

/// Una altura con la precisión de la maquetación, para buscar por ella.
fn step(y: f32) -> i64 {
    (y * 64.0).round() as i64
}

/// Dos elementos que son el mismo.
#[derive(Clone, Copy)]
struct Match {
    old: usize,
    new: usize,
    /// Se ha movido. Si no, está donde estaba.
    is_moved: bool,
    /// Dónde lo dejan ver igual sus recortes, si no se han movido con él.
    limits: Rect<i32>,
}

struct Motion<'a> {
    old: &'a Side<'a>,
    new: &'a Side<'a>,
    scale: f32,
    window: Rect<i32>,
    /// Cuánto baja lo que se mueve, en la página.
    by: f32,
    /// Y en píxeles.
    rows: i32,
    /// Los recortes ya comparados, y si se cuenta con que se hayan movido.
    clips: HashMap<(ClipId, ClipId, bool), Option<Rect<i32>>>,
}

impl Motion<'_> {
    /// Un rectángulo de la página en píxeles, con lo que asoma del borde al suavizarlo.
    fn pixels(&self, r: &Rect) -> Rect<i32> {
        let r = Rect::new(r.x * self.scale, r.y * self.scale, r.width * self.scale, r.height * self.scale);
        if r.is_empty() { Rect::default() } else { r.outset(Sides::all(1.0)).round_out() }
    }

    /// Los píxeles enteros que hay dentro de un rectángulo de la página.
    fn inside(&self, r: &Rect) -> Rect<i32> {
        let (left, top) = ((r.x * self.scale).ceil(), (r.y * self.scale).ceil());
        let (right, bottom) = ((r.right() * self.scale).floor(), (r.bottom() * self.scale).floor());
        Rect::from_edges(left as i32, top as i32, right.max(left) as i32, bottom.max(top) as i32)
    }

    fn shifted(&self, r: &Rect<i32>) -> Rect<i32> {
        r.translate(Point::new(0, self.rows))
    }

    /// Cuánto se ha movido lo que más abulta, en la página y en píxeles. `None` si nada, o si no son píxeles enteros.
    fn find(&self) -> Option<(f32, i32)> {
        /// Cuántas alturas se guardan de los que son iguales: con miles de filas repetidas, cualquiera sirve de poco.
        const FEW: usize = 4;
        let mut known: HashMap<u64, Vec<f32>> = HashMap::default();
        for leaf in &self.old.leaves {
            let places = known.entry(leaf.look).or_default();
            if places.len() < FEW {
                places.push(leaf.y);
            }
        }
        let screen = self.window.to_f32();
        let mut votes: HashMap<i64, (f32, f32)> = HashMap::default();
        for leaf in &self.new.leaves {
            let Some(places) = known.get(&leaf.look).filter(|places| !places.contains(&leaf.y)) else { continue };
            let Some(seen) = self.pixels(&self.new.item(leaf.index).bounds).to_f32().intersect(&screen) else {
                continue;
            };
            for y in places {
                votes.entry(step(leaf.y - y)).or_insert((0.0, leaf.y - y)).0 += seen.width * seen.height;
            }
        }
        let (area, by) = votes.into_values().max_by(|a, b| a.0.total_cmp(&b.0))?;
        let pixels = by * self.scale;
        let rows = pixels.round();
        let is_whole = (pixels - rows).abs() < EPSILON && rows != 0.0 && rows.abs() < screen.height;
        (is_whole && area > ENOUGH * screen.width * screen.height).then_some((by, rows as i32))
    }

    fn update(&mut self) -> Option<Update> {
        let mut pairs = self.pairs();
        keep_in_order(&mut pairs);
        let groups = self.pair_groups(&mut pairs);
        // Lo que no tiene pareja en una lista y en la otra.
        let (mut gone, mut fresh) = (vec![true; self.old.list.items.len()], vec![true; self.new.list.items.len()]);
        for (old, new) in pairs.iter().chain(&groups).map(|pair| (pair.old, pair.new)) {
            (gone[old], fresh[new]) = (false, false);
        }
        let places = |side: &Side<'_>, is_alone: &[bool]| -> Vec<Rect<i32>> {
            let all = side.list.items.iter().zip(is_alone).zip(&side.parents);
            let alone = all.filter(|((item, is_alone), parent)| {
                **is_alone && **parent != BEHIND && !matches!(item.draw, Draw::End)
            });
            alone.map(|((item, _), _)| self.pixels(&item.bounds)).collect()
        };
        let (gone, fresh) = (places(self.old, &gone), places(self.new, &fresh));
        // Un grupo no hace nada por sí mismo donde no hay nada suyo, salvo si es un cristal.
        pairs.extend(groups.into_iter().filter(|pair| self.new.glass(pair.new).is_some()));
        let count =
            |parts: &Vec<Rect<i32>>| parts.iter().map(|r| i64::from(r.width) * i64::from(r.height)).sum::<i64>();
        let ways = self.areas(&pairs).into_iter().map(|area| (area, self.dirty(&pairs, &gone, &fresh, &area)));
        let (area, dirty) = ways.min_by_key(|(_, dirty)| count(dirty))?;
        // Si es casi todo, sale más a cuenta de una vez.
        let is_worth_it = count(&dirty) * 4 < i64::from(self.window.width) * i64::from(self.window.height) * 3;
        is_worth_it.then(|| Update { moved: (!area.is_empty()).then_some((area, self.rows)), dirty })
    }

    /// Lo que hay que volver a dibujar si se mueve lo que acaba en `area`: dentro queda lo que había `rows` filas antes, y fuera lo que había.
    fn dirty(&self, pairs: &[Match], gone: &[Rect<i32>], fresh: &[Rect<i32>], area: &Rect<i32>) -> Vec<Rect<i32>> {
        let mut dirty = Dirty::new(self.window);
        fresh.iter().for_each(|place| {
            dirty.add(*place);
        });
        for place in gone {
            dirty.add_outside(*place, area);
            dirty.add_inside(self.shifted(place), area);
        }
        pairs.iter().for_each(|pair| self.leave(pair, area, &mut dirty));
        self.check_glasses(area, &mut dirty);
        dirty.into_parts()
    }

    /// Empareja cada elemento con uno igual de la otra lista, movido o en el mismo sitio.
    fn pairs(&mut self) -> Vec<Match> {
        let mut known: HashMap<(u64, i64), Vec<usize>> = HashMap::default();
        for leaf in self.old.leaves.iter().rev() {
            known.entry((leaf.look, step(leaf.y))).or_default().push(leaf.index);
        }
        let mut out = Vec::with_capacity(self.new.leaves.len());
        for leaf in &self.new.leaves {
            let ways: &[bool] = if self.rows == 0 { &[false] } else { &[true, false] };
            for is_moved in ways.iter().copied() {
                let y = if is_moved { leaf.y - self.by } else { leaf.y };
                let Some(places) = known.get_mut(&(leaf.look, step(y))) else { continue };
                let Some(old) = places.last().copied() else { continue };
                if let Some(limits) = self.compare(old, leaf.index, is_moved) {
                    places.pop();
                    out.push(Match { old, new: leaf.index, is_moved, limits });
                    break;
                }
            }
        }
        out
    }

    /// Dónde se ve igual un elemento que otro de la lista de antes. `None` si no son el mismo.
    fn compare(&mut self, old: usize, new: usize, is_moved: bool) -> Option<Rect<i32>> {
        let (a, b) = (self.old.item(old), self.new.item(new));
        let is_same = match (&a.draw, &b.draw) {
            (Draw::Begin(one), Draw::Begin(other)) if one.lens.is_some() || other.lens.is_some() => {
                self.is_same_lens((old, a, one), (new, b, other), is_moved)
            }
            // Un grupo sin nada dentro: importa lo que ocupa.
            (Draw::Begin(one), Draw::Begin(other)) => {
                self.is_same_group(one, other, a, b, is_moved)
                    && near(b.bounds.y - a.bounds.y, if is_moved { self.by } else { 0.0 }, self.scale)
            }
            _ => self.is_same_draw(a, b, is_moved),
        };
        if is_same { self.limits(a.clip, b.clip, is_moved) } else { None }
    }

    /// Verdadero si lo que en una lista está en unas coordenadas está en la otra donde toca. `own` es lo que baja en las suyas.
    fn is_same_place(&self, a: &Item, b: &Item, own: f32, is_moved: bool) -> bool {
        let (from, to) = (self.old.list.space(a.space), self.new.list.space(b.space));
        let is_same_kind = [from.a, from.b, from.c, from.d, from.e] == [to.a, to.b, to.c, to.d, to.e];
        let by = if is_moved { self.by } else { 0.0 };
        is_same_kind && (own == 0.0 || to.c == 0.0) && near(to.d * own + (to.f - from.f), by, self.scale)
    }

    fn is_same_draw(&self, a: &Item, b: &Item, is_moved: bool) -> bool {
        let own = anchor(&b.draw).y - anchor(&a.draw).y;
        self.is_same_place(a, b, own, is_moved)
            && same_draw(&a.draw, &b.draw, own)
            && self.is_same_baseline(a, b, is_moved)
    }

    /// Las letras se apoyan en un píxel entero: tienen que haber caído en el que toca.
    fn is_same_baseline(&self, a: &Item, b: &Item, is_moved: bool) -> bool {
        let pixel = |list: &DisplayList, item: &Item| {
            let Draw::Text(Text { glyphs, .. }) = &item.draw else { return None };
            let matrix = Affine::scale(self.scale, self.scale).then_inner(&list.space(item.space));
            glyphs.first().map(|(_, at)| place(matrix.apply(*at), &matrix))
        };
        let rows = if is_moved { self.rows } else { 0 };
        match (pixel(self.old.list, a), pixel(self.new.list, b)) {
            (Some((from, part)), Some((to, other))) => part == other && from.x == to.x && from.y + rows == to.y,
            _ => true,
        }
    }

    /// Se ve lo mismo por dos lentes, desde el mismo sitio y puesto donde toca.
    fn is_same_lens(
        &self,
        (old, a, one): (usize, &Item, &Group),
        (new, b, other): (usize, &Item, &Group),
        is_moved: bool,
    ) -> bool {
        let (Some(from), Some(to)) = (&one.lens, &other.lens) else { return false };
        let Some(own) = lowered(&from.projection, &to.projection) else { return false };
        let filters = |group: &Group| group.backdrop.as_ref().map(|(filters, _)| filters.clone());
        let shapes = |group: &Group| [group.clip.clone(), group.backdrop.as_ref().map(|(_, shape)| shape.clone())];
        let is_same_shape = shapes(one).iter().zip(&shapes(other)).all(|(a, b)| match (a, b) {
            (Some(a), Some(b)) => same_shape(a, b, own),
            (None, None) => true,
            _ => false,
        });
        is_same_shape
            && from.size == to.size
            && same_cuts(one, other, own)
            && one.layer == other.layer
            && filters(one) == filters(other)
            && self.is_same_place(a, b, own, is_moved)
            && same_inside((self.old.list, old), (self.new.list, new))
    }

    /// Lo que cambia un grupo no depende de dónde está, salvo que lleve una figura.
    fn is_same_group(&self, one: &Group, other: &Group, a: &Item, b: &Item, is_moved: bool) -> bool {
        let shapes = |group: &Group| -> [Option<Shape>; 2] {
            [group.clip.clone(), group.backdrop.as_ref().map(|(_, shape)| shape.clone())]
        };
        let filters = |group: &Group| group.backdrop.as_ref().map(|(filters, _)| filters.clone());
        let has_graph = |group: &Group| group.layer.filters.iter().any(|filter| matches!(filter, Filter::Graph(_)));
        if one.is_mask != other.is_mask || one.layer != other.layer || filters(one) != filters(other) {
            return false;
        }
        let (before, after) = (shapes(one), shapes(other));
        let own = before.iter().zip(&after).find_map(|(a, b)| match (a, b) {
            (Some(a), Some(b)) => Some(shape_anchor(b).y - shape_anchor(a).y),
            _ => None,
        });
        let own = own.or_else(|| one.cuts.as_ref()?.first()?.lowered(other.cuts.as_ref()?.first()?));
        let is_same_shape = before.iter().zip(&after).all(|(a, b)| match (a, b) {
            (Some(a), Some(b)) => same_shape(a, b, own.unwrap_or(0.0)),
            (None, None) => true,
            _ => false,
        });
        let has_place = own.is_some() || one.cuts.is_some() || has_graph(one);
        let is_far = has_graph(one) && own.is_some_and(|own| own != 0.0);
        is_same_shape
            && !is_far
            && same_cuts(one, other, own.unwrap_or(0.0))
            && (!has_place || self.is_same_place(a, b, own.unwrap_or(0.0), is_moved))
    }

    /// Dónde deja ver lo mismo un recorte que otro, con todos los de fuera, en píxeles. `None` si no son el mismo.
    fn limits(&mut self, old: ClipId, new: ClipId, is_moved: bool) -> Option<Rect<i32>> {
        // De dentro afuera, hasta llegar a dos que ya se conozcan o al que no recorta nada.
        let (mut inner, mut outer) = ((old, new), Vec::new());
        let mut found = loop {
            if let Some(known) = self.clips.get(&(inner.0, inner.1, is_moved)) {
                break *known;
            }
            let (a, b) = (self.old.list.clip(inner.0), self.new.list.clip(inner.1));
            if a.depth != b.depth {
                break None;
            }
            if a.depth == 0 {
                break Some(EVERYWHERE);
            }
            outer.push(inner);
            inner = (a.parent, b.parent);
        };
        while let Some(pair) = outer.pop() {
            found = found.and_then(|limits| limits.intersect(&self.own_limits(pair, is_moved)?));
            self.clips.insert((pair.0, pair.1, is_moved), found);
        }
        found
    }

    /// Verdadero si los recortes que hay entre los de un elemento y los de un grupo en el que está no se han quedado atrás.
    fn is_carried(&self, (mut old, mut new): (ClipId, ClipId), outer: (ClipId, ClipId), is_moved: bool) -> bool {
        while (old, new) != outer {
            let (a, b) = (self.old.list.clip(old), self.new.list.clip(new));
            if a.depth == 0 || b.depth == 0 || self.own_limits((old, new), is_moved) != Some(EVERYWHERE) {
                return false;
            }
            (old, new) = (a.parent, b.parent);
        }
        true
    }

    /// Lo mismo, solo de dos recortes.
    fn own_limits(&self, (old, new): (ClipId, ClipId), is_moved: bool) -> Option<Rect<i32>> {
        let (a, b) = (self.old.list.clip(old), self.new.list.clip(new));
        let (from, to) = (self.old.list.space(a.space), self.new.list.space(b.space));
        let own = shape_anchor(&b.shape).y - shape_anchor(&a.shape).y;
        let is_same_kind = [from.a, from.b, from.c, from.d, from.e] == [to.a, to.b, to.c, to.d, to.e];
        if !is_same_kind || (own != 0.0 && to.c != 0.0) || !same_shape(&a.shape, &b.shape, own) {
            return None;
        }
        let by = to.d * own + (to.f - from.f);
        let (with, without, rows) = if is_moved { (self.by, 0.0, self.rows) } else { (0.0, self.by, -self.rows) };
        if near(by, with, self.scale) {
            return Some(EVERYWHERE);
        }
        if !near(by, without, self.scale) {
            return None;
        }
        // Lo de dentro se ha movido y él no, o al revés: vale donde dejaba ver antes y deja ver ahora.
        let rect = self.straight(&b.shape, &to)?;
        rect.intersect(&rect.translate(Point::new(0, rows)))
    }

    /// Empareja los grupos según lo que llevan dentro. Los que no coinciden dejan sin pareja a lo que llevan.
    fn pair_groups(&mut self, pairs: &mut Vec<Match>) -> Vec<Match> {
        let mut partners: HashMap<usize, Match> = HashMap::default();
        let mut taken: HashMap<usize, usize> = HashMap::default();
        pairs.retain(|pair| {
            let clips = (self.old.item(pair.old).clip, self.new.item(pair.new).clip);
            // Un degradado redondea distinto según dónde esté. No se nota, si no hay un filtro que lo aumente.
            if pair.is_moved && !is_flat(&self.new.item(pair.new).draw) {
                let magnifies = |group: usize| self.new.group(group).is_some_and(|group| magnify(&group.layer.filters));
                if self.new.groups(pair.new).any(magnifies) {
                    return false;
                }
            }
            let (mut before, mut after) = (self.old.groups(pair.old), self.new.groups(pair.new));
            loop {
                match (before.next(), after.next()) {
                    (None, None) => return true,
                    (Some(old), Some(new)) => {
                        let is_known = partners.get(&new).is_some_and(|partner| partner.old == old);
                        let is_free = !partners.contains_key(&new) && !taken.contains_key(&old);
                        let (Some(one), Some(other)) = (self.old.group(old), self.new.group(new)) else { return false };
                        let (from, to) = (self.old.item(old), self.new.item(new));
                        if !(is_known || is_free) || !self.is_same_group(one, other, from, to, pair.is_moved) {
                            return false;
                        }
                        // A un grupo lo recorta lo que tienen en común sus elementos: con otros dentro, puede ser otra cosa.
                        if self.limits(from.clip, to.clip, pair.is_moved).is_none() {
                            return false;
                        }
                        // Un filtro enseña más allá de un recorte de dentro: tiene que haberse movido con lo demás.
                        let around = (self.old.list.around(from.clip, one), self.new.list.around(to.clip, other));
                        if !other.layer.filters.is_empty() && !self.is_carried(clips, around, pair.is_moved) {
                            return false;
                        }
                        // Si lleva una figura, todo lo que hay en él se mueve con ella. Si no, da igual.
                        partners.entry(new).or_insert(Match { old, new, is_moved: pair.is_moved, limits: EVERYWHERE });
                        taken.insert(old, new);
                    }
                    _ => return false,
                }
            }
        });
        partners.into_values().collect()
    }

    /// Las zonas que puede compensar mover: todo lo que se puede, y lo mismo sin lo que hay a los lados que no se mueve.
    fn areas(&self, pairs: &[Match]) -> Vec<Rect<i32>> {
        let whole = self.area(pairs);
        let (mut left, mut right, middle) = (whole.x, whole.right(), whole.x + whole.width / 2);
        for pair in pairs.iter().filter(|pair| !pair.is_moved) {
            let seen = self.pixels(&self.new.item(pair.new).bounds).intersect(&whole);
            let Some(seen) = seen.filter(|_| self.even_rows(self.new, pair.new).is_none()) else { continue };
            if seen.right() <= middle {
                left = left.max(seen.right());
            } else if seen.x >= middle {
                right = right.min(seen.x);
            }
        }
        let inner = Rect::from_edges(left, whole.y, right, whole.bottom());
        if inner == whole || inner.is_empty() { vec![whole] } else { vec![whole, inner] }
    }

    /// La zona que se puede mover: la que llena lo que más abulta de lo que se mueve.
    fn area(&self, pairs: &[Match]) -> Rect<i32> {
        if self.rows == 0 {
            return Rect::default();
        }
        let mut votes: HashMap<[i32; 4], i64> = HashMap::default();
        for pair in pairs.iter().filter(|pair| pair.is_moved) {
            let r = &pair.limits;
            let seen = self.pixels(&self.new.item(pair.new).bounds).intersect(&self.window).unwrap_or_default();
            *votes.entry([r.x, r.y, r.width, r.height]).or_default() += i64::from(seen.width) * i64::from(seen.height);
        }
        let best = votes.into_iter().max_by_key(|(_, area)| *area);
        let Some(([x, y, width, height], _)) = best else { return Rect::default() };
        let area = Rect::new(x, y, width, height).intersect(&self.window);
        area.and_then(|area| area.intersect(&self.shifted(&self.window))).unwrap_or_default()
    }

    /// Lo que estropea uno que tiene pareja: fuera de la zona los que se mueven, y dentro los que no.
    fn leave(&self, pair: &Match, area: &Rect<i32>, dirty: &mut Dirty) {
        let (from, to) = (self.pixels(&self.old.item(pair.old).bounds), self.pixels(&self.new.item(pair.new).bounds));
        let copied = self.shifted(&from);
        let inside = [to, copied].into_iter().filter_map(|place| place.intersect(area));
        // Lo que un recorte esconde a los lados lo escondía también antes.
        let limits = Rect { x: EVERYWHERE.x, width: EVERYWHERE.width, ..pair.limits };
        // De un fondo liso, todas las filas que no tocan una esquina son la misma: da igual cuál haya quedado.
        let even = |by: i32| {
            let before = self.even_rows(self.old, pair.old)?.translate(Point::new(0, by));
            before.intersect(&self.even_rows(self.new, pair.new)?)
        };
        if pair.is_moved {
            // Dentro ha ido con lo demás, salvo donde lo tapaba un recorte que no se mueve.
            inside.for_each(|place| dirty.add_outside(place, &limits));
            let mut known = None;
            for place in [from, to].iter().flat_map(|place| outside(place, area)).filter(|place| !place.is_empty()) {
                dirty.add_outside(place, known.get_or_insert_with(|| even(0).unwrap_or_default()));
            }
        } else {
            for place in [from, to].iter().flat_map(|place| outside(place, area)) {
                dirty.add_outside(place, &limits);
            }
            let mut known = None;
            for place in inside {
                dirty.add_outside(place, known.get_or_insert_with(|| even(self.rows).unwrap_or_default()));
            }
        }
    }

    /// Las filas de la ventana en las que un elemento de una lista se ve igual que en las demás. `None` si no se sabe.
    fn even_rows(&self, side: &Side<'_>, index: usize) -> Option<Rect<i32>> {
        let (list, item) = (side.list, side.item(index));
        let Draw::Fill(shape, Paint::Color(_)) = &item.draw else { return None };
        let is_plain = |group: usize| {
            side.group(group).is_some_and(|group| {
                group.layer.filters.is_empty() && group.clip.is_none() && group.backdrop.is_none() && !group.is_mask
            })
        };
        if !side.groups(index).all(is_plain) {
            return None;
        }
        let mut rows = self.straight(shape, &list.space(item.space))?;
        let mut clip = list.clip(item.clip);
        while clip.depth > 0 {
            rows = rows.intersect(&self.straight(&clip.shape, &list.space(clip.space))?)?;
            clip = list.clip(clip.parent);
        }
        Some(Rect::new(EVERYWHERE.x, rows.y, EVERYWHERE.width, rows.height))
    }

    /// La parte de una figura que tiene los lados rectos, en píxeles enteros: sin las filas que tocan las esquinas.
    fn straight(&self, shape: &Shape, to_page: &Affine) -> Option<Rect<i32>> {
        if to_page.b != 0.0 || to_page.c != 0.0 {
            return None;
        }
        let rect = match shape {
            Shape::Rect(r) => *r,
            Shape::Rounded(r, [(_, a), (_, b), (_, c), (_, d)]) => {
                Rect::from_edges(r.x, r.y + a.max(*b), r.right(), (r.bottom() - c.max(*d)).max(r.y + a.max(*b)))
            }
            Shape::Path(..) => return None,
        };
        Some(self.inside(&to_page.apply_rect(&rect)))
    }

    /// Un cristal esmerilado enseña, revuelto, todo lo que tiene debajo: si cambia una parte cambia entero. Y puede haber otro encima.
    fn check_glasses(&self, area: &Rect<i32>, dirty: &mut Dirty) {
        let list = self.new.list;
        let mut glasses = Vec::new();
        for (bounds, filters) in (0..list.items.len()).filter_map(|index| self.new.glass(index)) {
            let glass = self.pixels(&bounds);
            glasses.push(glass);
            // Lo que se sale de la ventana no se tiene en cuenta al desenfocar: al moverse cambia.
            if glass.intersect(area).is_some() && (!area.contains_rect(&glass) || magnify(filters)) {
                dirty.add(glass);
            }
        }
        // Un vídeo que flota puede cambiar de imagen sin que cambie la página, salvo lo que haya encima que deje ver a través.
        let is_known = |film: &Arc<dyn Film>| self.old.list.floating().any(|(other, _)| Arc::ptr_eq(film, other));
        for (_, rect) in list.floating().filter(|(film, _)| !is_known(film)) {
            let rect = self.pixels(&rect);
            glasses.iter().filter(|glass| glass.intersect(&rect).is_some()).for_each(|glass| {
                dirty.add(*glass);
            });
        }
        while glasses.iter().any(|glass| dirty.touches(glass) && dirty.add(*glass)) {}
    }
}

/// Dos grupos se cortan igual, el segundo `by` más abajo.
fn same_cuts(one: &Group, other: &Group, by: f32) -> bool {
    let [a, b] = [one, other].map(|group| group.cuts.as_deref().unwrap_or_default());
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.is_lowered(b, by))
}

/// Verdadero si algo se rellena de un color liso, que es el mismo en cualquier sitio.
fn is_flat(draw: &Draw) -> bool {
    match draw {
        Draw::Fill(_, Paint::Color(_)) | Draw::Stroke(_, _, Paint::Color(_)) | Draw::Text(_) => true,
        Draw::Begin(group) => group.lens.is_none(),
        _ => false,
    }
}

/// Cuánto más abajo se ve lo mismo con una proyección que con otra. `None` si no se ve igual.
fn lowered(from: &Projection, to: &Projection) -> Option<f32> {
    let (a, b) = (from.values(), to.values());
    let by = (b[5] - a[5]) / a[8];
    let is_same = |i: usize| {
        let moved = if (3..6).contains(&i) { a[i] + by * a[i + 3] } else { a[i] };
        // Lo que se separan a mil píxeles no se nota.
        (b[i] - moved).abs() <= if i % 3 == 2 { 1e-4 } else { 1e-7 }
    };
    ((0..9).all(is_same)).then_some(by as f32)
}

/// Verdadero si unos filtros pueden hacer mayor una diferencia pequeña entre dos colores.
fn magnify(filters: &[Filter]) -> bool {
    filters.iter().any(|filter| !matches!(filter, Filter::Blur { .. } | Filter::Shadow(_) | Filter::Spread { .. }))
}

/// Más que cualquier ventana.
const EVERYWHERE: Rect<i32> = Rect::new(-(1 << 24), -(1 << 24), 1 << 25, 1 << 25);

/// Verdadero si dos distancias de la página son la misma en píxeles.
fn near(a: f32, b: f32, scale: f32) -> bool {
    ((a - b) * scale).abs() < EPSILON
}

/// Deja solo los que están en el mismo orden en las dos listas, y de esos los más posibles. Vienen en el orden de la nueva.
fn keep_in_order(pairs: &mut Vec<Match>) {
    // El final más bajo que puede tener una fila ordenada de cada longitud, y de dónde viene cada uno.
    let mut ends: Vec<usize> = Vec::new();
    let mut before = vec![NONE; pairs.len()];
    for i in 0..pairs.len() {
        let at = ends.partition_point(|end| pairs[*end].old < pairs[i].old);
        before[i] = if at > 0 { ends[at - 1] } else { NONE };
        if at == ends.len() { ends.push(i) } else { ends[at] = i }
    }
    let mut is_kept = vec![false; pairs.len()];
    let mut at = ends.last().copied().unwrap_or(NONE);
    while at != NONE {
        is_kept[at] = true;
        at = before[at];
    }
    let mut kept = is_kept.into_iter();
    pairs.retain(|_| kept.next().unwrap_or(false));
}

/// Lo que hay que volver a dibujar: de cada franja de la ventana, unos pocos trozos que no comparten columnas.
struct Dirty {
    window: Rect<i32>,
    bands: Vec<Vec<Rect<i32>>>,
}

/// Cuántos trozos se llevan por franja. Lo normal es que haya algo fijo a un lado, o a los dos.
const MAX_PARTS: usize = 4;

impl Dirty {
    fn new(window: Rect<i32>) -> Dirty {
        Dirty { window, bands: vec![Vec::new(); (window.height.max(0) as u32).div_ceil(BAND) as usize] }
    }

    /// Añade una zona. Verdadero si no estaba ya entera.
    fn add(&mut self, area: Rect<i32>) -> bool {
        let Some(area) = area.intersect(&self.window) else { return false };
        let (rows, mut is_new) = (BAND as i32, false);
        for band in area.y / rows..=(area.bottom() - 1) / rows {
            let own = Rect::new(0, band * rows, self.window.width, rows).intersect(&area);
            let (Some(mut own), Some(parts)) = (own, self.bands.get_mut(band as usize)) else { continue };
            if parts.iter().any(|part| part.contains_rect(&own)) {
                continue;
            }
            is_new = true;
            // Al juntarse con uno puede llegar a otro.
            while let Some(at) = parts.iter().position(|part| part.x <= own.right() && own.x <= part.right()) {
                own = own.union(&parts.swap_remove(at));
            }
            parts.push(own);
            if parts.len() > MAX_PARTS {
                join_nearest(parts);
            }
        }
        is_new
    }

    fn add_inside(&mut self, area: Rect<i32>, limits: &Rect<i32>) {
        if let Some(area) = area.intersect(limits) {
            self.add(area);
        }
    }

    fn add_outside(&mut self, area: Rect<i32>, hole: &Rect<i32>) {
        outside(&area, hole).into_iter().for_each(|part| {
            self.add(part);
        });
    }

    fn touches(&self, area: &Rect<i32>) -> bool {
        self.bands.iter().flatten().any(|part| part.intersect(area).is_some())
    }

    fn into_parts(self) -> Vec<Rect<i32>> {
        self.bands.into_iter().flatten().collect()
    }
}

/// Un rectángulo sin lo que tiene en común con otro. Los trozos que sobran están vacíos.
fn outside(area: &Rect<i32>, hole: &Rect<i32>) -> [Rect<i32>; 4] {
    let Some(common) = area.intersect(hole) else { return [*area, Rect::default(), Rect::default(), Rect::default()] };
    let (top, bottom) = (common.y, common.bottom());
    [
        Rect::from_edges(area.x, area.y, area.right(), top),
        Rect::from_edges(area.x, bottom, area.right(), area.bottom()),
        Rect::from_edges(area.x, top, common.x, bottom),
        Rect::from_edges(common.right(), top, area.right(), bottom),
    ]
}

/// Junta los dos trozos de una franja que tienen menos sitio entre ellos.
fn join_nearest(parts: &mut Vec<Rect<i32>>) {
    parts.sort_unstable_by_key(|part| part.x);
    let gap = |i: &usize| parts[i + 1].x - parts[*i].right();
    if let Some(at) = (0..parts.len() - 1).min_by_key(gap) {
        parts[at] = parts[at].union(&parts[at + 1]);
        parts.remove(at + 1);
    }
}

fn shape_anchor(shape: &Shape) -> Point {
    match shape {
        Shape::Rect(r) | Shape::Rounded(r, _) => r.origin(),
        Shape::Path(path, _) => match path.cmds().first() {
            Some(PathCmd::MoveTo(p)) => *p,
            _ => Point::default(),
        },
    }
}

/// Verdadero si un punto es otro bajado `by`.
fn same_point(a: Point, b: Point, by: f32) -> bool {
    a.x == b.x && (b.y - a.y - by).abs() < EPSILON
}

fn same_rect(a: &Rect, b: &Rect, by: f32) -> bool {
    same_point(a.origin(), b.origin(), by) && a.size() == b.size()
}

fn same_path(a: &Arc<Path>, b: &Arc<Path>, by: f32) -> bool {
    if by == 0.0 && Arc::ptr_eq(a, b) {
        return true;
    }
    let same = |a: &Point, b: &Point| same_point(*a, *b, by);
    let is_same_step = |(a, b): (&PathCmd, &PathCmd)| match (a, b) {
        (PathCmd::MoveTo(a), PathCmd::MoveTo(b)) | (PathCmd::LineTo(a), PathCmd::LineTo(b)) => same(a, b),
        (PathCmd::QuadTo(a, c), PathCmd::QuadTo(b, d)) => same(a, b) && same(c, d),
        (PathCmd::CubicTo(a, c, e), PathCmd::CubicTo(b, d, f)) => same(a, b) && same(c, d) && same(e, f),
        (PathCmd::Close, PathCmd::Close) => true,
        _ => false,
    };
    a.cmds().len() == b.cmds().len() && a.cmds().iter().zip(b.cmds()).all(is_same_step)
}

/// Verdadero si una figura es otra bajada `by`.
fn same_shape(a: &Shape, b: &Shape, by: f32) -> bool {
    match (a, b) {
        (Shape::Rect(a), Shape::Rect(b)) => same_rect(a, b, by),
        (Shape::Rounded(a, radii), Shape::Rounded(b, other)) => radii == other && same_rect(a, b, by),
        (Shape::Path(a, rule), Shape::Path(b, other)) => rule == other && same_path(a, b, by),
        _ => false,
    }
}

/// Verdadero si se rellena igual una figura que otra bajada `by`.
fn same_ink(a: &Paint, b: &Paint, by: f32) -> bool {
    match (a, b) {
        (Paint::Tiles(a), Paint::Tiles(b)) if by != 0.0 => {
            a.size == b.size
                && a.step == b.step
                && a.sampling == b.sampling
                && same_point(a.origin, b.origin, by)
                && same_picture(&a.picture, &b.picture)
        }
        // Un degradado está en las coordenadas de la figura.
        (Paint::Gradient(_), Paint::Gradient(_)) => by == 0.0 && same_paint(a, b),
        _ => same_paint(a, b),
    }
}

/// Verdadero si una orden dibuja lo mismo que otra, bajado `by` en sus coordenadas.
fn same_draw(a: &Draw, b: &Draw, by: f32) -> bool {
    match (a, b) {
        (Draw::Fill(a, with), Draw::Fill(b, other)) => same_shape(a, b, by) && same_ink(with, other, by),
        (Draw::Stroke(a, line, with), Draw::Stroke(b, other_line, other)) => {
            line == other_line && same_path(a, b, by) && same_ink(with, other, by)
        }
        (
            Draw::Image { image, source, target, sampling },
            Draw::Image { image: other, source: from, target: to, sampling: way },
        ) => Arc::ptr_eq(image, other) && source == from && same_rect(target, to, by) && sampling == way,
        (Draw::Drawing(a, at), Draw::Drawing(b, to)) => same_rect(at, to, by) && same_drawing(a, b),
        (
            Draw::Film { film, target, sampling, is_floating },
            Draw::Film { film: other, target: to, sampling: way, is_floating: floats },
        ) => {
            // Un hueco es igual a otro, sea lo que sea lo que se vea por él.
            same_rect(target, to, by)
                && is_floating == floats
                && (*is_floating || (Arc::ptr_eq(film, other) && sampling == way))
        }
        (Draw::Shadow(a, radii, shadow), Draw::Shadow(b, other_radii, other)) => {
            same_rect(a, b, by) && radii == other_radii && shadow == other
        }
        (Draw::Text(a), Draw::Text(b)) => {
            let is_same =
                |((glyph, at), (other, to)): (&(_, Point), &(_, Point))| glyph == other && same_point(*at, *to, by);
            Arc::ptr_eq(&a.font, &b.font)
                && a.color == b.color
                && a.is_smooth == b.is_smooth
                && a.glyphs.len() == b.glyphs.len()
                && a.glyphs.iter().zip(b.glyphs.iter()).all(is_same)
        }
        _ => false,
    }
}
