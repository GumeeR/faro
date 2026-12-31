//! Cobertura exacta de un trazado ya reducido a rectas, fila a fila.
//!
//! La cobertura de un píxel es el área que ocupa la figura dentro de él, no la fracción de unas cuantas muestras. Una recta
//! que cruza una fila deja a su derecha un trapecio en cada píxel que toca; se apunta en una tabla de diferencias y, al
//! sumarla de izquierda a derecha, sale el área de todos.
//!
//! Eso basta mientras la figura no se solape consigo misma. Si lo hace, sumar áreas no es unirlas: dos mitades de píxel
//! pueden ser la misma mitad. Por eso, dentro de una fila, las rectas que comparten píxeles forman un **grupo**, y el
//! grupo se corta en bandas horizontales donde nada empieza, acaba ni se cruza. En una banda las rectas tienen un orden, se
//! puede contar las vueltas al pasar por cada una y solo suman las que separan dentro de fuera.
//!
//! Todo lo que decide el valor de un píxel sale de las coordenadas globales y se acumula en enteros. Por eso da igual en
//! cuántas baldosas se parta la superficie: cada píxel vale lo mismo, bit a bit.
//!
//! Las rectas se guardan hasta un millón. Un trazado con más está **abarrotado**: sus áreas se suman directamente en una
//! tabla con una casilla por píxel, y la memoria no depende ya de lo complicado que sea.

use std::ops::Range;

use faro_base::{FillRule, Rect};

use super::View;
use crate::coverage::{Row, Shape};
use crate::rect::enclosing;
use crate::scratch::{make_room, recycle};
use crate::vector::{Vec2, ceil_i32, floor_i32};

/// Altura de una fila de píxeles, y también cobertura total. Con 14 bits, el redondeo de un borde es la sexagésima parte
/// de un nivel de 255.
const ONE: i32 = 1 << 14;

/// Trozos que puede tener un grupo para resolverlo con exactitud, que cuesta su cuadrado. Los que pasan de aquí, como el
/// revés de una curva cerrada muy gruesa, se cortan en lonchas iguales aunque dentro de alguna haya cruces.
const MAX_EXACT: usize = 40;

/// Lonchas en las que se corta como mucho una fila.
const MAX_SLICES: usize = 64;

/// Trozos por lonchas que se miran en una fila, para que una madeja de miles de rectas no eternice el dibujo.
const MAX_WORK: usize = 1 << 14;

/// Cortes por cruces que se hacen, como mucho, en un grupo de una fila.
const MAX_CROSSINGS: u32 = 40;

/// Lo que puede ocupar un trazado.
#[derive(Debug, Clone, Copy)]
pub(super) struct Limits {
    /// Rectas que se guardan.
    pub edges: usize,
    /// Casillas de la tabla de un trazado abarrotado. Si la superficie tiene más, se rellena por franjas.
    pub cells: usize,
}

impl Default for Limits {
    /// Unos 50 MB de rectas y 64 MB de casillas, que son los píxeles de una pantalla de 3840×2160.
    fn default() -> Limits {
        Limits { edges: 1 << 20, cells: 1 << 23 }
    }
}

/// Recta de un contorno, de arriba abajo.
#[derive(Debug, Clone, Copy)]
struct Edge {
    top: Vec2,
    bottom: Vec2,
    /// Lo que avanza en x por cada unidad de y.
    slope: f64,
    /// +1 si el contorno bajaba, −1 si subía.
    dir: i32,
}

impl Edge {
    fn x_at(&self, y: f64) -> f64 {
        let x = self.top.x + (y - self.top.y) * self.slope;
        // El redondeo no puede sacar el punto de la recta: rompería el orden con las vecinas.
        x.clamp(self.top.x.min(self.bottom.x), self.top.x.max(self.bottom.x))
    }

    /// Lo que cae en la fila `y`, que ha de tocar: las abscisas de los extremos y sus alturas, de 0 a [`ONE`].
    fn within(&self, y: i32) -> ([f64; 2], [i32; 2]) {
        let (top, bottom) = (f64::from(y), f64::from(y) + 1.0);
        let height = |v: f64| ((v - top) * f64::from(ONE) + 0.5) as i32;
        let (x0, t0) = if self.top.y >= top { (self.top.x, height(self.top.y)) } else { (self.x_at(top), 0) };
        let (x1, t1) =
            if self.bottom.y <= bottom { (self.bottom.x, height(self.bottom.y)) } else { (self.x_at(bottom), ONE) };
        ([x0, x1], [t0, t1])
    }
}

/// La parte de una recta que cae en una fila.
#[derive(Debug, Clone, Copy)]
struct Piece {
    /// Abscisas de sus extremos superior e inferior.
    x: [f64; 2],
    /// Alturas de esos extremos dentro de la fila, de 0 a [`ONE`]. Si coinciden, la recta es horizontal y solo sirve para
    /// que el grupo llegue de un lado a otro.
    t: [i32; 2],
    /// Primera y última columna que toca.
    lo: i32,
    hi: i32,
    dir: i32,
    edge: u32,
}

impl Piece {
    fn height(&self) -> i32 {
        self.t[1] - self.t[0]
    }

    fn x_at(&self, t: i32) -> f64 {
        if t == self.t[0] {
            self.x[0]
        } else if t == self.t[1] {
            self.x[1]
        } else {
            self.x[0] + (self.x[1] - self.x[0]) * f64::from(t - self.t[0]) / f64::from(self.height())
        }
    }
}

/// Un trozo mientras cruza una banda.
#[derive(Debug, Clone, Copy)]
struct Crossing {
    /// Abscisas al entrar en la banda, donde se mira el orden y al salir.
    x: [f64; 3],
    piece: u32,
    dir: i32,
}

/// Convierte un trazado en filas de cobertura. Se reutiliza de un dibujo a otro para no pedir memoria.
#[derive(Debug, Default)]
pub(crate) struct Scanner {
    pub(super) limits: Limits,
    /// La zona cuya cobertura se va a pedir.
    area: Rect<i32>,
    top: i32,
    bottom: i32,
    rule: FillRule,
    /// Bordes superior, derecho e inferior de lo que se ve en la superficie entera.
    view: [f64; 3],
    /// Bordes izquierdo, superior, derecho e inferior de todo lo que se ha añadido, aunque no se guarde.
    extent: [f64; 4],
    /// Rectas añadidas que se ven en alguna baldosa, aunque no sea en esta.
    count: usize,
    edges: Vec<Edge>,
    /// Índices de `edges` por la fila en que empiezan: los de la fila `i` son `order[starts[i]..starts[i + 1]]`.
    order: Vec<u32>,
    starts: Vec<u32>,
    /// Primera fila cuyas rectas no están aún en `active`.
    pending: i32,
    active: Vec<u32>,
    pieces: Vec<Piece>,
    cells: Vec<i64>,
    cuts: Vec<i32>,
    crossings: Vec<Crossing>,
    /// La tabla de un trazado abarrotado: una fila de casillas (y una de sobra) por cada fila de la zona.
    crowd: Vec<i64>,
}

impl Scanner {
    /// Empieza otro trazado del que solo interesa la zona `area`, dentro de lo que se ve de la superficie entera.
    pub fn begin(&mut self, area: Rect<i32>, view: &View, rule: FillRule) {
        let [_, top, right, bottom] = view.edges();
        (self.area, self.rule, self.view) = (area, rule, [top, right, bottom]);
        (self.top, self.bottom) = (area.y, area.bottom());
        self.extent = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
        self.count = 0;
        self.edges.clear();
        self.active.clear();
        self.crowd.clear();
        self.pending = self.top;
    }

    /// Vacía el escáner y conserva la memoria que no sea demasiada.
    pub fn recycle(&mut self) {
        recycle(&mut self.edges);
        recycle(&mut self.pieces);
        recycle(&mut self.crossings);
        [&mut self.order, &mut self.starts, &mut self.active].into_iter().for_each(recycle);
        [&mut self.cells, &mut self.crowd].into_iter().for_each(recycle);
        recycle(&mut self.cuts);
    }

    /// Rectángulo que contiene la figura entera, el mismo sean cuales sean las filas que se hayan pedido.
    pub fn extent(&self) -> Rect<i32> {
        if self.extent[0] <= self.extent[2] { enclosing(self.extent) } else { Rect::default() }
    }

    /// Añade una recta del contorno.
    pub fn add(&mut self, a: Vec2, b: Vec2) {
        let (top, bottom, dir) = if a.y <= b.y { (a, b, 1) } else { (b, a, -1) };
        let [left, highest, right, lowest] = self.extent;
        self.extent = [left.min(a.x).min(b.x), highest.min(top.y), right.max(a.x).max(b.x), lowest.max(bottom.y)];
        // Una horizontal no tapa nada y en una junta de filas tampoco une nada.
        let idle = top.y == bottom.y && (top.x == bottom.x || top.y.fract() == 0.0);
        let [first, last, end] = self.view;
        if idle || bottom.y <= first || top.y >= end || top.x.min(bottom.x) >= last {
            return;
        }
        // Que esté abarrotado o no ha de decidirse igual en todas las baldosas.
        self.count += 1;
        if self.count == self.limits.edges + 1 {
            self.crowd_together();
        }
        if self.area.is_empty() || bottom.y <= f64::from(self.top) || top.y >= f64::from(self.bottom) {
            return;
        }
        let height = bottom.y - top.y;
        let slope = if height > 0.0 { (bottom.x - top.x) / height } else { 0.0 };
        // Con una altura ínfima el cociente se desborda; la recta es horizontal a todos los efectos.
        let slope = if slope.is_finite() { slope } else { 0.0 };
        let edge = Edge { top, bottom, slope, dir };
        if !self.is_crowded() {
            make_room(&mut self.edges, 1);
            self.edges.push(edge);
        } else if self.fits() {
            self.pile_up(&edge);
        }
    }

    /// Verdadero si hay tantas rectas que solo se guarda la suma de sus áreas.
    fn is_crowded(&self) -> bool {
        self.count > self.limits.edges
    }

    /// Falso si está abarrotado y la zona pedida es demasiado grande para su tabla: hay que volver a empezar con menos
    /// filas, que han de ser [`most_rows`](Self::most_rows) como mucho.
    pub fn fits(&self) -> bool {
        !self.is_crowded() || self.area.height <= self.most_rows()
    }

    /// Filas de la zona pedida que caben a la vez aunque el trazado esté abarrotado.
    pub fn most_rows(&self) -> i32 {
        (self.limits.cells as i32 / (self.area.width + 1)).max(1)
    }

    /// Pasa a la tabla las rectas que se habían guardado.
    fn crowd_together(&mut self) {
        if self.fits() {
            let cells = (self.area.width as usize + 1) * self.area.height as usize;
            make_room(&mut self.crowd, cells);
            self.crowd.resize(cells, 0);
            let edges = std::mem::take(&mut self.edges);
            edges.iter().for_each(|edge| self.pile_up(edge));
        }
        self.edges.clear();
    }

    /// Suma a la tabla el área de una recta en todas las filas que toca.
    fn pile_up(&mut self, edge: &Edge) {
        let stride = self.area.width as usize + 1;
        for y in floor_i32(edge.top.y).max(self.top)..ceil_i32(edge.bottom.y).min(self.bottom) {
            let sums = &mut self.crowd[(y - self.top) as usize * stride..][..stride];
            let ([x0, x1], [t0, t1]) = edge.within(y);
            Cells { left: self.area.x, sums }.add(x0, x1, t1 - t0, edge.dir);
        }
    }

    /// Ordena las rectas por la fila en que empiezan. Hay que llamarla después de añadirlas y antes de pedir filas.
    pub fn finish(&mut self) {
        if self.is_crowded() {
            return;
        }
        let first_row = |e: &Edge| (floor_i32(e.top.y).max(self.top) - self.top) as usize;
        let last = self.edges.iter().map(|e| ceil_i32(e.bottom.y)).max().unwrap_or(self.top);
        self.bottom = self.bottom.min(last.max(self.top));
        let rows = (self.bottom - self.top) as usize;
        // Ordenación por cuentas: primero cuántas empiezan en cada fila y luego dónde va cada una.
        self.starts.clear();
        self.starts.resize(rows + 2, 0);
        for e in &self.edges {
            self.starts[first_row(e) + 2] += 1;
        }
        for i in 2..self.starts.len() {
            self.starts[i] += self.starts[i - 1];
        }
        self.order.clear();
        make_room(&mut self.order, self.edges.len());
        self.order.resize(self.edges.len(), 0);
        for (i, e) in self.edges.iter().enumerate() {
            let slot = &mut self.starts[first_row(e) + 1];
            self.order[*slot as usize] = i as u32;
            *slot += 1;
        }
    }

    /// Reúne en `pieces` lo que cada recta activa hace en la fila `y`, ordenado por la columna en que empieza. Si son más de
    /// [`MAX_WORK`] van sin ordenar: es lo que más tardaría, y no se van a resolver por grupos.
    fn collect(&mut self, y: i32) {
        while self.pending <= y {
            let row = (self.pending - self.top) as usize;
            let starting = &self.order[self.starts[row] as usize..self.starts[row + 1] as usize];
            make_room(&mut self.active, starting.len());
            self.active.extend_from_slice(starting);
            self.pending += 1;
        }
        let (top, bottom) = (f64::from(y), f64::from(y) + 1.0);
        self.pieces.clear();
        make_room(&mut self.pieces, self.active.len());
        for &index in &self.active {
            let e = &self.edges[index as usize];
            // Las que acabaron en una fila que se ha saltado.
            if e.bottom.y <= top {
                continue;
            }
            let (x, t) = e.within(y);
            let (lo, hi) = (floor_i32(x[0].min(x[1])), floor_i32(x[0].max(x[1])));
            self.pieces.push(Piece { x, t, lo, hi, dir: e.dir, edge: index });
        }
        if self.pieces.len() <= MAX_WORK {
            self.pieces.sort_unstable_by_key(|p| p.lo);
        }
        // Las que siguen vivas se guardan en este orden: en la fila siguiente estarán casi ordenadas.
        self.active.clear();
        let edges = &self.edges;
        self.active.extend(self.pieces.iter().map(|p| p.edge).filter(|&i| edges[i as usize].bottom.y > bottom));
    }

    fn crowded_row(&self, y: i32, left: i32, right: i32, out: &mut Row) {
        let stride = self.area.width as usize + 1;
        let cells = &self.crowd[(y - self.top) as usize * stride..][..stride];
        let (before, rest) = cells.split_at((left - self.area.x) as usize);
        add_up(rest, before.iter().sum(), self.rule, out.push_bytes(left, (right - left) as usize));
    }

    /// Escribe la cobertura de los píxeles que toca un grupo, a partir de la columna `left`. `winding` son las vueltas que
    /// hay justo a su izquierda.
    fn resolve(&mut self, group: Range<usize>, winding: i64, left: i32, out: &mut [u8]) {
        let pieces = &self.pieces[group];
        let rule = self.rule;
        self.cells.clear();
        self.cells.resize(out.len() + 1, 0);
        let mut cells = Cells { left, sums: &mut self.cells };
        let before = inside(winding, rule);
        let slices = (MAX_WORK / pieces.len()).min(MAX_SLICES);
        if let Some(dir) = chain(pieces) {
            if before != inside(winding + i64::from(dir), rule) {
                let sign = if before { -1 } else { 1 };
                pieces.iter().for_each(|p| cells.add(p.x[0], p.x[1], p.height(), sign));
            }
        } else if pieces.len() <= MAX_EXACT {
            self.cuts.clear();
            self.cuts.extend(pieces.iter().filter(|p| p.height() > 0).flat_map(|p| p.t));
            self.cuts.sort_unstable();
            self.cuts.dedup();
            let mut budget = MAX_CROSSINGS;
            for band in self.cuts.windows(2) {
                sweep_band(pieces, [band[0], band[1]], winding, rule, &mut budget, &mut self.crossings, &mut cells);
            }
        } else if slices > 0 {
            let cut = |i: usize| (i * ONE as usize / slices) as i32;
            for i in 0..slices {
                sweep_slice(pieces, [cut(i), cut(i + 1)], winding, rule, &mut self.crossings, &mut cells);
            }
        } else {
            pieces.iter().for_each(|p| cells.add(p.x[0], p.x[1], p.height(), p.dir));
            return add_up(cells.sums, winding * i64::from(ONE), rule, out);
        }
        let mut sum = if before { i64::from(ONE) } else { 0 };
        for (o, c) in out.iter_mut().zip(cells.sums) {
            sum += *c;
            *o = to_byte(sum);
        }
    }
}

impl Shape for Scanner {
    fn rows(&self) -> Range<i32> {
        if self.is_crowded() {
            return self.top..self.bottom;
        }
        let first = self.starts.iter().position(|&end| end > 0).map_or(0, |i| i as i32 - 1);
        if self.edges.is_empty() { self.top..self.top } else { self.top + first.max(0)..self.bottom }
    }

    fn row(&mut self, y: i32, left: i32, right: i32, out: &mut Row) {
        if self.is_crowded() {
            return self.crowded_row(y, left, right, out);
        }
        self.collect(y);
        if self.pieces.len() > MAX_WORK {
            self.cells.clear();
            self.cells.resize((right - left) as usize + 1, 0);
            let mut cells = Cells { left, sums: &mut self.cells };
            self.pieces.iter().for_each(|p| cells.add(p.x[0], p.x[1], p.height(), p.dir));
            return add_up(cells.sums, 0, self.rule, out.push_bytes(left, (right - left) as usize));
        }
        let (mut i, mut x, mut winding) = (0, left, 0i64);
        while i < self.pieces.len() {
            let (start, lo, mut hi) = (i, self.pieces[i].lo, i32::MIN);
            let mut turns = 0i64;
            while let Some(p) = self.pieces.get(i).filter(|p| i == start || p.lo <= hi) {
                hi = hi.max(p.hi);
                turns += i64::from(p.dir * p.height());
                i += 1;
            }
            if lo >= right {
                break;
            }
            if hi >= left {
                if inside(winding, self.rule) {
                    out.push_solid(x, lo, 255);
                }
                let (from, to) = (lo.max(left), hi.saturating_add(1).min(right));
                self.resolve(start..i, winding, from, out.push_bytes(from, (to - from) as usize));
                x = to;
            }
            // Entre dos grupos no pasa ningún contorno, así que las vueltas son las mismas en toda la altura de la fila.
            winding += turns / i64::from(ONE);
        }
        if inside(winding, self.rule) {
            out.push_solid(x, right, 255);
        }
    }
}

fn inside(winding: i64, rule: FillRule) -> bool {
    match rule {
        FillRule::NonZero => winding != 0,
        FillRule::EvenOdd => winding & 1 != 0,
    }
}

/// Cobertura a partir de las áreas con signo de todas las rectas, como hacen FreeType o AGG. Cuesta lo mismo por muchas
/// que haya, y solo se equivoca en los píxeles de borde en los que la figura se solapa consigo misma.
fn add_up(cells: &[i64], mut sum: i64, rule: FillRule, out: &mut [u8]) {
    for (o, c) in out.iter_mut().zip(cells) {
        sum += c;
        *o = to_byte(average(sum, rule));
    }
}

/// Cobertura a partir de la media de las vueltas en el píxel.
fn average(sum: i64, rule: FillRule) -> i64 {
    let one = i64::from(ONE);
    match rule {
        FillRule::NonZero => sum.abs(),
        FillRule::EvenOdd => one - ((sum.abs() % (2 * one)) - one).abs(),
    }
}

fn to_byte(coverage: i64) -> u8 {
    ((coverage.clamp(0, i64::from(ONE)) * 255 + i64::from(ONE / 2)) >> ONE.trailing_zeros()) as u8
}

/// Si los trozos van uno detrás de otro de arriba abajo, sin solaparse en altura, da su sentido. Es lo normal: el borde de
/// una figura que no se toca con ningún otro.
fn chain(pieces: &[Piece]) -> Option<i32> {
    let dir = pieces.iter().find(|p| p.height() > 0)?.dir;
    let same = pieces.iter().all(|p| p.dir == dir || p.height() == 0);
    (same && pieces.iter().map(Piece::height).sum::<i32>() == ONE).then_some(dir)
}

/// Suma los bordes de una banda en la que ningún trozo empieza ni acaba.
fn sweep_band(
    pieces: &[Piece],
    [mut from, end]: [i32; 2],
    winding: i64,
    rule: FillRule,
    budget: &mut u32,
    crossings: &mut Vec<Crossing>,
    cells: &mut Cells<'_>,
) {
    crossings.clear();
    let spans_band = |p: &Piece| p.t[0] <= from && p.t[1] >= end;
    crossings.extend(pieces.iter().enumerate().filter(|(_, p)| spans_band(p)).map(|(i, p)| Crossing {
        x: [0.0; 3],
        piece: i as u32,
        dir: p.dir,
    }));
    while from < end {
        for c in crossings.iter_mut() {
            let p = &pieces[c.piece as usize];
            c.x = [p.x_at(from), p.x_at(from + 1), p.x_at(end)];
        }
        // Se ordenan por dónde están un instante después de empezar: dos rectas que salen del mismo punto ya se han
        // separado, y un cruce que redondea a `from` ya ha ocurrido.
        crossings.sort_unstable_by(|a, b| a.x[1].total_cmp(&b.x[1]).then(a.x[2].total_cmp(&b.x[2])));
        let mut to = end;
        if *budget > 0 {
            for pair in crossings.windows(2) {
                let (before, after) = (pair[1].x[1] - pair[0].x[1], pair[0].x[2] - pair[1].x[2]);
                if after > 0.0 {
                    let t = from + 1 + (f64::from(end - from - 1) * (before / (before + after))) as i32;
                    to = to.min(t);
                }
            }
        }
        if to < end {
            *budget -= 1;
            crossings.iter_mut().for_each(|c| c.x[2] = pieces[c.piece as usize].x_at(to));
        }
        add_borders(crossings, winding, rule, to - from, cells);
        from = to;
    }
}

/// Suma los bordes de una loncha según el orden que llevan a media altura, sin mirar si dentro de ella se cruzan.
fn sweep_slice(
    pieces: &[Piece],
    [from, to]: [i32; 2],
    winding: i64,
    rule: FillRule,
    crossings: &mut Vec<Crossing>,
    cells: &mut Cells<'_>,
) {
    let mid = (from + to) / 2;
    crossings.clear();
    crossings.extend(pieces.iter().enumerate().filter(|(_, p)| p.t[0] <= mid && mid < p.t[1]).map(|(i, p)| Crossing {
        x: [p.x_at(from.max(p.t[0])), p.x_at(mid), p.x_at(to.min(p.t[1]))],
        piece: i as u32,
        dir: p.dir,
    }));
    crossings.sort_unstable_by(|a, b| a.x[1].total_cmp(&b.x[1]).then(a.x[2].total_cmp(&b.x[2])));
    add_borders(crossings, winding, rule, to - from, cells);
}

/// Recorre de izquierda a derecha las rectas que cruzan una banda y suma las que separan dentro de fuera.
fn add_borders(crossings: &[Crossing], winding: i64, rule: FillRule, height: i32, cells: &mut Cells<'_>) {
    let mut turns = winding;
    for c in crossings {
        let (was, is) = (inside(turns, rule), inside(turns + i64::from(c.dir), rule));
        if was != is {
            cells.add(c.x[0], c.x[2], height, if is { 1 } else { -1 });
        }
        turns += i64::from(c.dir);
    }
}

/// Tabla de diferencias de una fila: la cobertura de una columna es la suma de todas las casillas hasta ella.
struct Cells<'a> {
    left: i32,
    sums: &'a mut [i64],
}

impl Cells<'_> {
    /// Suma (o resta, con `sign` −1) el área que queda a la derecha de una recta que baja `height` mientras va de `x0` a
    /// `x1`.
    fn add(&mut self, x0: f64, x1: f64, height: i32, sign: i32) {
        let (lo, hi) = (x0.min(x1), x0.max(x1));
        let (first, last) = (floor_i32(lo), floor_i32(hi));
        let right = self.left + self.sums.len() as i32 - 1;
        if first >= right {
            return;
        }
        if first == last {
            if first < self.left {
                self.sums[0] += i64::from(height * sign);
            } else {
                self.put(first, height, (lo + hi) / 2.0 - f64::from(first), sign);
            }
            return;
        }
        // Altura recorrida al llegar a cada junta de columnas. Se calcula desde el extremo y no de una junta a la
        // siguiente, para que valga lo mismo en cualquier baldosa.
        let rate = f64::from(height) / (hi - lo);
        let reach = |column: i32| match column {
            c if c <= first => 0,
            c if c > last => height,
            c => (((f64::from(c) - lo) * rate + 0.5) as i32).min(height),
        };
        let from = first.max(self.left);
        let mut done = reach(from);
        // Lo que sube o baja a la izquierda de la zona pedida la tapa entera.
        self.sums[0] += i64::from(done * sign);
        for column in from..=last.min(right - 1) {
            let next = reach(column + 1);
            let enter = if column == first { lo - f64::from(first) } else { 0.0 };
            let leave = if column == last { hi - f64::from(last) } else { 1.0 };
            self.put(column, next - done, (enter + leave) / 2.0, sign);
            done = next;
        }
    }

    /// Reparte `height` entre una columna y las siguientes según la distancia media `at` de la recta a su lado izquierdo.
    fn put(&mut self, column: i32, height: i32, at: f64, sign: i32) {
        let i = (column - self.left) as usize;
        let uncovered = (f64::from(height) * at + 0.5) as i32;
        self.sums[i] += i64::from((height - uncovered) * sign);
        self.sums[i + 1] += i64::from(uncovered * sign);
    }
}
