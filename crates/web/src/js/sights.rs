//! Lo que mira cada `IntersectionObserver`, y de qué hay que avisarle.
//!
//! Una página puede mirar cientos de cosas a la vez para saber cuáles han entrado en pantalla, y hay que repasarlas en cada fotograma. Al desplazar no se ha
//! recolocado nada: basta con saber cuánto se ha movido la caja con barra que las lleva ([`Track`]). Solo se mide de verdad lo que ha cruzado algún borde.

use std::cell::RefCell;
use std::rc::Rc;

use faro_base::Rect;
use faro_js::{Args, Context, JsResult, NativeData, NativeFn, Object, Trace, Tracer, Value, WeakObject};
use faro_layout::Sight;

use super::world::{World, world};
use super::{as_node, items};
use crate::core::sight::{Glimpse, Stand, Track, area, share};
use faro_dom::NodeId;

/// Lo que mira un observador. No sujeta nada: eso lo decide quien lo crea.
struct Sights {
    /// Lo que se agranda la raíz por arriba, por la derecha, por abajo y por la izquierda: cuánto, y si es en tantos por ciento.
    margin: [(f64, bool); 4],
    /// De menor a mayor.
    thresholds: Vec<f64>,
    list: RefCell<List>,
}

#[derive(Default)]
struct List {
    /// En el orden en el que se pidieron, que es el de sus números.
    all: Vec<Watched>,
    last: u32,
    /// Los que se han dejado de mirar y siguen en la lista.
    gone: usize,
    /// Por dónde iba el documento al medirlo todo.
    stirs: u64,
}

struct Watched {
    number: u32,
    /// Ninguno si ya no se mira.
    target: Option<WeakObject>,
    /// Cuántos umbrales pasaba, más uno; cero si no se veía. Ninguno si aún no se ha contado.
    level: Option<usize>,
    track: Option<Track>,
}

impl Trace for Sights {
    fn trace(&self, _: &mut Tracer<'_>) {}
}

impl NativeData for Sights {
    fn class_name(&self) -> &'static str {
        "Object"
    }
}

impl Sights {
    fn level(&self, ratio: f64) -> usize {
        1 + self.thresholds.partition_point(|threshold| *threshold <= ratio)
    }

    /// Lo mismo, si con ese error no puede ser otra cosa.
    fn sure_level(&self, (ratio, error): (f64, f64)) -> Option<usize> {
        let level = self.level(ratio - error);
        // Lo que se ve, aunque sea un borde, ya es algo.
        let level = if ratio < error { self.level(0.0) } else { level };
        (self.level(ratio + error) == level).then_some(level)
    }
}

impl List {
    fn add(&mut self, target: &Object) -> u32 {
        self.last += 1;
        self.all.push(Watched { number: self.last, target: Some(target.downgrade()), level: None, track: None });
        self.last
    }

    fn remove(&mut self, number: u32) {
        let Ok(at) = self.all.binary_search_by_key(&number, |watched| watched.number) else { return };
        if self.all[at].target.take().is_some() {
            self.gone += 1;
        }
        // Dejar de mirar mil cosas de una en una no es mover la lista mil veces.
        if self.gone * 2 > self.all.len() {
            self.all.retain(|watched| watched.target.is_some());
            self.gone = 0;
        }
    }
}

/// Desde dónde se mira.
pub(super) enum Root {
    /// Lo que se ve de la pestaña, estén donde estén el observador y lo que mira.
    Tab,
    /// La ventana de su documento.
    Window,
    Element(NodeId),
}

impl Root {
    /// La que se le haya dicho. `None` si es de otro documento, y entonces no contiene nada de este.
    fn of(ctx: &Context, world: &World, value: &Value) -> Option<Root> {
        if value.is_nullish() {
            return Some(Root::Tab);
        }
        let node = as_node(ctx, value)?;
        Some(if node == world.root() { Root::Window } else { Root::Element(node) })
    }

    fn element(&self) -> Option<NodeId> {
        if let Root::Element(node) = self { Some(*node) } else { None }
    }
}

/// El hueco de la raíz, en la ventana de su documento, y si se puede contar cuál es. Sin raíz es la ventana de la pestaña, que solo conocen los de su mismo
/// origen.
fn port_of(ctx: &mut Context, root: &Value) -> (Rect, Option<f64>) {
    let find = |ctx: &mut Context| {
        let world = world(ctx);
        let tree = world.place.tree.clone();
        tree.fit(&world.place.frame);
        match Root::of(ctx, &world, root) {
            Some(Root::Element(root)) => {
                let mut core = world.core.borrow_mut();
                (core.sight_port(root), Some(core.css_zoom(root).into()))
            }
            Some(Root::Window) | None => (world.core.borrow().window(), Some(1.0)),
            Some(Root::Tab) => {
                let top = tree.top().living.borrow().clone();
                let known = |top: Rc<crate::frames::Living>| {
                    (top.world.core.borrow().window(), (top.world.place.origin == world.place.origin).then_some(1.0))
                };
                top.map_or((Rect::default(), None), known)
            }
        }
    };
    match root {
        Value::Object(object) => ctx.at_home(object, find),
        _ => find(ctx),
    }
}

/// Lo que se ve de algo que dejan ver las cajas de su documento, desde la raíz y a través de su hueco.
fn from_root(world: &World, root: &Root, sight: Sight, port: &Rect) -> Sight {
    match root {
        Root::Tab => world.place.tree.sight(&world.place.frame, sight, port),
        _ => sight.through(port),
    }
}

/// Lo mismo, de cualquier cosa de este documento de una vez.
fn whole_port(world: &World, root: &Root, port: &Rect) -> Sight {
    let is_top = Rc::ptr_eq(&world.place.frame, &world.place.tree.top());
    if matches!(root, Root::Tab) && !is_top {
        let window = world.core.borrow().window();
        return from_root(world, root, Sight::Seen(window), port);
    }
    Sight::Seen(*port)
}

/// Algo de lo que hay que avisar.
struct News {
    target: Object,
    own: Rect,
    sight: Sight,
    ratio: f64,
    level: usize,
}

/// Mide algo de verdad. Lo de otro documento del mismo origen lo mide el suyo, y no se puede seguir desde este.
fn measure(ctx: &mut Context, sights: &Sights, target: Object, root: &Value, port: &Rect) -> (News, Option<Track>) {
    let here = ctx.realm().id();
    let (glimpse, sight) = ctx.at_home(&target, |ctx| {
        let world = world(ctx);
        let found = as_node(ctx, &target.clone().into()).zip(Root::of(ctx, &world, root));
        let nowhere = Glimpse { own: Rect::default(), sight: Sight::Outside, track: None };
        let Some((node, root)) = found else { return (nowhere, Sight::Outside) };
        let mut glimpse = world.core.borrow_mut().glimpse(node, root.element());
        glimpse.track = glimpse.track.filter(|_| ctx.realm().id() == here);
        let sight = from_root(&world, &root, glimpse.sight, port);
        (glimpse, sight)
    });
    let (own, track) = (glimpse.own, glimpse.track);
    let (ratio, level) = match &sight {
        Sight::Seen(part) => {
            let ratio = share(area(part), area(&own));
            (ratio, sights.level(ratio))
        }
        _ => (0.0, 0),
    };
    (News { target, own, sight, ratio, level }, track)
}

/// Repasa lo que mira un observador y devuelve lo que ha cambiado.
fn look(ctx: &mut Context, sights: &Sights, root: &Value, port: &Rect) -> Vec<News> {
    let world = world(ctx);
    let own_root = Root::of(ctx, &world, root);
    let view = own_root.as_ref().map(|root| whole_port(&world, root, port));
    let element = own_root.as_ref().and_then(Root::element);
    let stirs = world.core.borrow().stirs();
    let mut list = sights.list.borrow_mut();
    let is_settled = std::mem::replace(&mut list.stirs, stirs) == stirs;
    let (mut stands, mut news): (Vec<Stand>, _) = (Vec::new(), Vec::new());
    let mut lost = false;
    for watched in &mut list.all {
        if let (true, Some(level), Some(track), Some(view)) = (is_settled, watched.level, &watched.track, view) {
            let at = stands.iter().position(|stand| stand.base == track.base).unwrap_or_else(|| {
                stands.push(world.core.borrow_mut().stand(track.base, element, view));
                stands.len() - 1
            });
            let now = track.share(&stands[at]).map(|share| share.map_or(Some(0), |share| sights.sure_level(share)));
            if now.is_ok_and(|now| now == Some(level)) {
                #[cfg(debug_assertions)]
                check(ctx, sights, watched, root, port);
                continue;
            }
        }
        let Some(target) = watched.target.as_ref().and_then(WeakObject::upgrade) else {
            lost = true;
            continue;
        };
        let (found, track) = measure(ctx, sights, target, root, port);
        watched.track = track;
        if watched.level.replace(found.level) != Some(found.level) {
            news.push(found);
        }
    }
    if lost {
        list.all.retain(|watched| watched.target.as_ref().is_some_and(|target| target.upgrade().is_some()));
        list.gone = 0;
    }
    news
}

/// En las pruebas, lo que no se mide tiene que ser lo que saldría al medirlo.
#[cfg(debug_assertions)]
fn check(ctx: &mut Context, sights: &Sights, watched: &Watched, root: &Value, port: &Rect) {
    let Some(target) = watched.target.as_ref().and_then(WeakObject::upgrade) else { return };
    let (found, _) = measure(ctx, sights, target, root, port);
    assert_eq!(Some(found.level), watched.level, "al desplazar ha cambiado lo que se ve de {:?}", found.own);
}

fn sights_arg(args: &[Value]) -> Option<Rc<Sights>> {
    args.arg(0).as_object()?.data::<Sights>()
}

fn numbers(ctx: &mut Context, rect: [f64; 4]) -> Value {
    ctx.new_array(rect.map(Value::from).to_vec()).into()
}

pub(super) const SIGHTS: &[(&str, NativeFn)] = &[
    ("newSights", |ctx, _, args| {
        // (null, los cuatro lados del margen, cada uno con cuánto y si es en tantos por ciento, umbrales)
        let mut margin = [(0.0, false); 4];
        for (side, given) in margin.iter_mut().zip(items(ctx, args.arg(1))?) {
            let given = items(ctx, &given)?;
            *side = (given.arg(0).to_number(ctx)?, given.arg(1).to_boolean());
        }
        let thresholds = items(ctx, args.arg(2))?;
        let thresholds = thresholds.iter().map(|n| n.to_number(ctx)).collect::<JsResult<Vec<f64>>>()?;
        let object = ctx.new_object();
        object.set_data(Sights { margin, thresholds, list: RefCell::default() });
        Ok(object.into())
    }),
    ("addSight", |_, _, args| {
        // (lo que mira, elemento): su número
        let (Some(sights), Some(target)) = (sights_arg(args), args.arg(1).as_object()) else {
            return Ok(Value::Undefined);
        };
        let number = sights.list.borrow_mut().add(target);
        Ok(number.into())
    }),
    ("removeSight", |ctx, _, args| {
        let number = args.arg(1).to_uint32(ctx)?;
        if let Some(sights) = sights_arg(args) {
            sights.list.borrow_mut().remove(number);
        }
        Ok(Value::Undefined)
    }),
    ("clearSights", |_, _, args| {
        if let Some(sights) = sights_arg(args) {
            let mut list = sights.list.borrow_mut();
            (list.all, list.gone) = (Vec::new(), 0);
        }
        Ok(Value::Undefined)
    }),
    ("crossed", |ctx, _, args| {
        // (lo que mira, raíz): `null` si no ha cambiado nada. Si no, el hueco de la raíz, o `null` si no se puede saber, y por cada cosa que ha cambiado: el
        // elemento, dónde está o `null` si no está en la raíz, lo que se ve o `null`, qué parte es, y cuántos umbrales pasa, más uno.
        let (Some(sights), root) = (sights_arg(args), args.arg(1)) else { return Ok(Value::Null) };
        let (port, zoom) = port_of(ctx, root);
        let [x, y, width, height] = [port.x, port.y, port.width, port.height].map(f64::from);
        let side = |i: usize| match (zoom, sights.margin[i]) {
            // De una ventana de otro origen no se cuenta nada, ni cuánto se ha agrandado.
            (None, _) => 0.0,
            (_, (share, true)) => share / 100.0 * if i % 2 == 1 { width } else { height },
            (Some(zoom), (length, false)) => length * zoom,
        };
        let [top, right, bottom, left] = [0, 1, 2, 3].map(side);
        let edge = [x - left, y - top, width + left + right, height + top + bottom];
        let [x, y, width, height] = edge.map(|n| n as f32);
        let news = look(ctx, &sights, root, &Rect::new(x, y, width, height));
        if news.is_empty() {
            return Ok(Value::Null);
        }
        let mut out = Vec::with_capacity(1 + news.len() * 5);
        out.push(if zoom.is_some() { numbers(ctx, edge) } else { Value::Null });
        for News { target, own, sight, ratio, level } in news {
            let sides = |r: &Rect| [r.x, r.y, r.width, r.height].map(f64::from);
            let place = if sight == Sight::Outside { Value::Null } else { numbers(ctx, sides(&own)) };
            let part = if let Sight::Seen(part) = &sight { numbers(ctx, sides(part)) } else { Value::Null };
            out.extend([target.into(), place, part, ratio.into(), (level as f64).into()]);
        }
        Ok(ctx.new_array(out).into())
    }),
];
