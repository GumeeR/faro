//! Imágenes como pintura: motivos que se repiten e imágenes sueltas, con cualquier transformación.
//!
//! La posición de cada píxel en la imagen se lleva en coma fija de 32.32. Sumar enteros no acumula error, así que una fila
//! vale lo mismo empiece donde empiece y no hay costuras entre baldosas.

use faro_base::{Affine, Rect};

use crate::pixel::{CLEAR, Pixel, div255, mul255};
use crate::surface::Surface;
use crate::vector::{Matrix, Vec2};

/// Qué hay más allá del borde de una imagen, en cada eje.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Extend {
    /// La imagen otra vez.
    #[default]
    Repeat,
    /// Nada: transparente.
    None,
    /// El color del borde.
    Pad,
}

/// Cómo se calcula un color entre los píxeles de una imagen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Sampling {
    /// El del píxel más próximo: `image-rendering: pixelated` e `imageSmoothingEnabled = false`.
    Nearest,
    /// La media ponderada de los cuatro vecinos. Rápido, pero al reducir a menos de la mitad se salta píxeles y salen
    /// dientes. Es el suavizado inicial de canvas (`imageSmoothingQuality = "low"`).
    Bilinear,
    /// Como `Bilinear` al ampliar. Al reducir, parte de copias de la imagen ya promediadas a la mitad, a la cuarta parte…
    /// que se calculan la primera vez que hacen falta y se guardan con la [`Surface`].
    #[default]
    Smooth,
}

/// Una imagen como pintura.
///
/// ```
/// use faro_base::{Affine, Color, Rect};
/// use faro_gfx::{Canvas, Pattern, Surface};
/// let mut tile = Surface::new(2, 2);
/// Canvas::new(&mut tile).fill_rect(Rect::new(0.0, 0.0, 1.0, 1.0), Color::BLACK);
/// let mut surface = Surface::new(6, 6);
/// let pattern = Pattern { transform: Affine::translate(1.0, 0.0), ..Pattern::new(&tile) };
/// Canvas::new(&mut surface).fill_rect(Rect::new(0.0, 0.0, 6.0, 6.0), pattern);
/// assert_eq!(surface.pixel(3, 4), Some([0, 0, 0, 255]));
/// assert_eq!(surface.pixel(4, 4), Some([0, 0, 0, 0]));
/// ```
#[derive(Debug, Clone, Copy)]
pub struct Pattern<'a> {
    /// La imagen.
    pub image: &'a Surface,
    /// La parte de la imagen que se usa, en sus píxeles; lo demás, como si no existiera. En los ejes que se repiten se
    /// redondea a píxeles enteros.
    pub source: Rect,
    /// Lleva las coordenadas de la imagen al espacio del usuario.
    pub transform: Affine,
    /// Más allá del borde, en horizontal.
    pub extend_x: Extend,
    /// Más allá del borde, en vertical.
    pub extend_y: Extend,
    /// Entre píxel y píxel.
    pub sampling: Sampling,
}

impl<'a> Pattern<'a> {
    /// La imagen entera, repetida en los dos ejes y sin transformar.
    pub fn new(image: &'a Surface) -> Pattern<'a> {
        Pattern {
            image,
            source: image.rect().to_f32(),
            transform: Affine::IDENTITY,
            extend_x: Extend::Repeat,
            extend_y: Extend::Repeat,
            sampling: Sampling::default(),
        }
    }
}

/// Uno, en coma fija.
const ONE: i64 = 1 << 32;

fn to_fixed(v: f64) -> i64 {
    (v * ONE as f64) as i64
}

/// Índice de los píxeles que caen fuera de la imagen.
const OUTSIDE: u32 = u32::MAX;

/// Uno de los ejes de una imagen. Las posiciones se cuentan desde `first`.
#[derive(Debug, Clone, Copy)]
struct Axis {
    extend: Extend,
    /// Primer píxel que se puede leer y cuántos hay.
    first: i64,
    count: i64,
    /// Posiciones entre las que se mueve el muestreo cuando se prolonga el borde.
    low: i64,
    high: i64,
}

/// Una posición a lo largo de un eje, que avanza lo mismo con cada píxel de la superficie.
#[derive(Debug, Clone, Copy)]
struct Cursor {
    at: i64,
    /// Si la imagen se repite, el avance más corto, hacia un lado o hacia el otro, que lleva al mismo sitio.
    step: i64,
    /// Lo que mide la imagen que se repite, o cero si no se repite.
    period: i64,
}

impl Cursor {
    #[inline(always)]
    fn advance(&mut self) {
        self.at = self.at.wrapping_add(self.step);
        if self.period > 0 {
            if self.at >= self.period {
                self.at -= self.period;
            } else if self.at < 0 {
                self.at += self.period;
            }
        }
    }
}

/// Los dos píxeles entre los que cae una posición y el peso del segundo, en 256 partes.
#[derive(Debug, Clone, Copy)]
struct Neighbors {
    near: u32,
    far: u32,
    weight: u8,
}

/// Lo que hay del borde de un píxel a su centro, que es donde está su color, menos lo que redondea el peso a 8 bits.
const CENTER: i64 = ONE / 2 - ONE / 512;

impl Axis {
    fn new(extend: Extend, start: f64, length: f64, side: u32) -> Axis {
        let side = f64::from(side);
        let (mut start, mut end) = (start.clamp(0.0, side), (start + length).clamp(0.0, side));
        if extend == Extend::Repeat {
            (start, end) = (start.round(), end.round());
        }
        let first = start.floor();
        // A medio píxel del borde, el vecino de fuera pesa cero.
        let middle = (start + end) / 2.0;
        let (low, high) = ((start + 0.5).min(middle), (end - 0.5).max(middle));
        Axis {
            extend,
            first: first as i64,
            count: (end.ceil() - first).max(0.0) as i64,
            low: to_fixed(low - first) - CENTER,
            high: to_fixed(high - first) - CENTER,
        }
    }

    /// Cursor en la columna `x`, si en la cero la coordenada es `origin` y cada una añade `step`. La cuenta en coma
    /// flotante es la de la columna cero, la misma en todas las baldosas; hasta `x` se llega con enteros.
    fn cursor(&self, origin: f64, step: f64, x: i32, center: i64) -> Cursor {
        let step = to_fixed(step);
        let at = to_fixed(origin).wrapping_add(step.wrapping_mul(i64::from(x)));
        let at = at.wrapping_sub(self.first * ONE).wrapping_sub(center);
        match self.extend {
            Extend::Repeat => {
                let period = self.count * ONE;
                let step = step.rem_euclid(period);
                let step = if step > period / 2 { step - period } else { step };
                Cursor { at: at.rem_euclid(period), step, period }
            }
            Extend::None | Extend::Pad => Cursor { at, step, period: 0 },
        }
    }

    /// Número en la imagen del píxel `i`, que en una imagen repetida se sale como mucho en uno.
    #[inline(always)]
    fn index(&self, i: i64) -> u32 {
        let i = match self.extend {
            Extend::Repeat if i == self.count => 0,
            Extend::Repeat => i,
            Extend::Pad => i.clamp(0, self.count - 1),
            Extend::None if i < 0 || i >= self.count => return OUTSIDE,
            Extend::None => i,
        };
        (self.first + i) as u32
    }

    /// Verdadero si desde un cursor hasta `n` píxeles después los dos vecinos están siempre en la imagen, sin bordes ni
    /// vueltas por medio.
    fn contains(&self, cursor: &Cursor, n: usize) -> bool {
        let last = cursor.step.checked_mul(n as i64 - 1).and_then(|way| cursor.at.checked_add(way));
        let (low, high) = if self.extend == Extend::Pad { (self.low.max(0), self.high) } else { (0, i64::MAX) };
        let inside = |at: i64| at >= low && at <= high && at < (self.count - 1) * ONE;
        inside(cursor.at) && last.is_some_and(inside)
    }

    #[inline(always)]
    fn neighbors(&self, at: i64) -> Neighbors {
        let at = if self.extend == Extend::Pad { at.clamp(self.low, self.high) } else { at };
        let i = at >> 32;
        Neighbors { near: self.index(i), far: self.index(i + 1), weight: weight(at) }
    }
}

/// Los ocho primeros bits de la parte fraccionaria.
#[inline(always)]
fn weight(at: i64) -> u8 {
    (at >> 24) as u8
}

/// Una imagen (o una de sus reducciones) lista para leerla desde un lienzo.
#[derive(Debug)]
struct Layer<'a> {
    image: &'a Surface,
    /// De la superficie a la imagen.
    inverse: Matrix,
    x: Axis,
    y: Axis,
}

/// Un motivo preparado para una transformación.
#[derive(Debug)]
pub(crate) struct ImageShader<'a> {
    base: Layer<'a>,
    /// La reducción siguiente y su peso, cuando se mezclan dos.
    coarser: Option<(Layer<'a>, u8)>,
    nearest: bool,
    opacity: u8,
}

/// Píxeles que se calculan de una vez.
pub(crate) const BLOCK: usize = 64;

impl<'a> ImageShader<'a> {
    /// `None` si no hay nada que pintar.
    pub fn new(pattern: &Pattern<'a>, m: &Matrix, opacity: f32) -> Option<ImageShader<'a>> {
        let Pattern { image, source, .. } = *pattern;
        let inverse = m.then_inner(&Matrix::from(&pattern.transform)).invert()?;
        let [left, top, width, height] = [source.x, source.y, source.width, source.height].map(f64::from);
        let layer = |level: &'a Surface| {
            let kx = f64::from(level.width()) / f64::from(image.width());
            let ky = f64::from(level.height()) / f64::from(image.height());
            let resize = Matrix { a: kx, b: 0.0, c: 0.0, d: ky, e: 0.0, f: 0.0 };
            Layer {
                image: level,
                inverse: resize.then_inner(&inverse),
                x: Axis::new(pattern.extend_x, left * kx, width * kx, level.width()),
                y: Axis::new(pattern.extend_y, top * ky, height * ky, level.height()),
            }
        };
        let mut shader = ImageShader {
            base: layer(image),
            coarser: None,
            nearest: pattern.sampling == Sampling::Nearest,
            opacity: (opacity.clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
        };
        if shader.base.x.count < 1 || shader.base.y.count < 1 {
            return None;
        }
        // Un trozo que se repite deja de medir un número entero de píxeles al reducirlo, y las copias no casarían.
        let part = source != image.rect().to_f32();
        let repeats = pattern.extend_x == Extend::Repeat || pattern.extend_y == Extend::Repeat;
        if pattern.sampling == Sampling::Smooth && !(part && repeats) {
            // Cuántos píxeles de la imagen caen en uno de la superficie, de media entre los dos ejes. Medio nivel menos de
            // lo que tocaría deja la imagen más nítida a cambio de un asomo de dientes; es el ajuste de Skia.
            let shrink = (inverse.a * inverse.d - inverse.b * inverse.c).abs().sqrt();
            let level = shrink.log2() - 0.5;
            if level > 0.0 {
                let reduced = image.mipmaps();
                let at = |i: usize| if i == 0 { image } else { &reduced[i - 1] };
                let fine = (level as usize).min(reduced.len());
                shader.base = layer(at(fine));
                if fine < reduced.len() {
                    shader.coarser = Some((layer(at(fine + 1)), (level.fract() * 255.0) as u8));
                }
            }
        }
        Some(shader)
    }

    /// Calcula los píxeles de la fila `y` a partir de la columna `x`.
    pub fn shade(&self, x: i32, y: i32, out: &mut [Pixel]) {
        let mut quads = Quads::new();
        for (n, out) in out.chunks_mut(BLOCK).enumerate() {
            let x = x.wrapping_add((n * BLOCK) as i32);
            if self.nearest {
                self.base.nearest(x, y, out);
            } else {
                self.base.bilinear(x, y, &mut quads, out);
            }
            if let Some((coarser, weight)) = &self.coarser {
                let mut other = [CLEAR; BLOCK];
                coarser.bilinear(x, y, &mut quads, &mut other[..out.len()]);
                let weight = u16::from(*weight);
                for (a, b) in out.as_flattened_mut().iter_mut().zip(other.as_flattened()) {
                    *a = div255(u16::from(*a) * (255 - weight) + u16::from(*b) * weight);
                }
            }
            if self.opacity < 255 {
                out.as_flattened_mut().iter_mut().for_each(|v| *v = mul255(*v, self.opacity));
            }
        }
    }
}

impl Layer<'_> {
    /// Cursores en el centro de un píxel de la superficie.
    fn cursors(&self, x: i32, y: i32, center: i64) -> (Cursor, Cursor) {
        let m = &self.inverse;
        let origin = m.apply(Vec2::new(0.5, f64::from(y) + 0.5));
        (self.x.cursor(origin.x, m.a, x, center), self.y.cursor(origin.y, m.b, x, center))
    }

    fn nearest(&self, x: i32, y: i32, out: &mut [Pixel]) {
        let (mut u, mut v) = self.cursors(x, y, 0);
        for o in out {
            *o = self.texel(self.x.index(u.at >> 32), self.y.index(v.at >> 32));
            u.advance();
            v.advance();
        }
    }

    /// Un bloque como mucho. `quads` es memoria de trabajo.
    fn bilinear(&self, x: i32, y: i32, quads: &mut Quads, out: &mut [Pixel]) {
        let (mut u, mut v) = self.cursors(x, y, CENTER);
        if v.step == 0 && self.inverse.a == 1.0 {
            // Se mira el peso de la posición tal cual: el de `neighbors` es cero en todo el borde que se prolonga.
            let row = self.y.neighbors(v.at);
            if row.weight == 0 && weight(u.at) == 0 {
                return self.copy(u.at >> 32, row.near, out);
            }
        }
        if self.x.contains(&u, out.len()) && self.y.contains(&v, out.len()) {
            let first = self.y.first as usize * self.image.width() as usize + self.x.first as usize;
            quads.gather(&self.image.pixels()[first..], self.image.width() as usize, u, v, out.len());
        } else {
            for i in 0..out.len() {
                let (x, y) = (self.x.neighbors(u.at), self.y.neighbors(v.at));
                let corners = [(x.near, y.near), (x.far, y.near), (x.near, y.far), (x.far, y.far)];
                quads.set(i, corners.map(|(x, y)| self.texel(x, y)), x.weight, y.weight);
                u.advance();
                v.advance();
            }
        }
        out.copy_from_slice(&quads.mix()[..out.len()]);
    }

    /// Píxeles seguidos de una fila, cuando la imagen se dibuja a su tamaño y encajada en los píxeles.
    fn copy(&self, from: i64, y: u32, out: &mut [Pixel]) {
        if y == OUTSIDE {
            return out.fill(CLEAR);
        }
        let row = &self.image.row(y)[self.x.first as usize..][..self.x.count as usize];
        let (mut i, mut done) = (from, 0);
        while done < out.len() {
            let left = out.len() - done;
            // Lo que falta para el siguiente cambio: el principio de la imagen, su final o el infinito.
            let run = match i {
                i if i < 0 => left.min(i.unsigned_abs() as usize),
                i if i < self.x.count => left.min((self.x.count - i) as usize),
                _ if self.x.extend == Extend::Repeat => {
                    i = 0;
                    continue;
                }
                _ => left,
            };
            let out = &mut out[done..done + run];
            if (0..self.x.count).contains(&i) {
                out.copy_from_slice(&row[i as usize..i as usize + run]);
            } else if self.x.extend == Extend::Pad {
                out.fill(if i < 0 { row[0] } else { row[row.len() - 1] });
            } else {
                out.fill(CLEAR);
            }
            done += run;
            i += run as i64;
        }
    }

    #[inline(always)]
    fn texel(&self, x: u32, y: u32) -> Pixel {
        if x == OUTSIDE || y == OUTSIDE {
            return CLEAR;
        }
        self.image.pixels()[y as usize * self.image.width() as usize + x as usize]
    }
}

/// Los cuatro vecinos de cada píxel de un bloque, con sus pesos.
///
/// Se reúnen todos antes de promediarlos porque leer de sitios salteados no se puede vectorizar y promediar sí: separarlo
/// va cuatro veces más rápido.
pub(crate) struct Quads {
    /// Los dos de la primera fila y los dos de la segunda.
    corners: [[Pixel; BLOCK]; 4],
    /// Los pesos de la segunda columna y de la segunda fila, en 256 partes y repetidos en cada canal.
    x: [[u8; 4]; BLOCK],
    y: [[u8; 4]; BLOCK],
}

impl Quads {
    pub fn new() -> Quads {
        Quads { corners: [[CLEAR; BLOCK]; 4], x: [[0; 4]; BLOCK], y: [[0; 4]; BLOCK] }
    }

    #[inline(always)]
    pub fn set(&mut self, i: usize, corners: [Pixel; 4], x: u8, y: u8) {
        self.place(i, corners);
        self.weigh(i, x.into(), y.into());
    }

    /// Solo los vecinos.
    #[inline(always)]
    pub fn place(&mut self, i: usize, corners: [Pixel; 4]) {
        for (list, corner) in self.corners.iter_mut().zip(corners) {
            list[i] = corner;
        }
    }

    /// Solo los pesos, de 0 a 255.
    #[inline(always)]
    pub fn weigh(&mut self, i: usize, x: u32, y: u32) {
        // Repetir un byte con un producto es una sola cuenta.
        self.x[i] = (x * 0x0101_0101).to_ne_bytes();
        self.y[i] = (y * 0x0101_0101).to_ne_bytes();
    }

    /// Reúne `n` píxeles cuyos vecinos están todos en la imagen. Es lo normal, lejos de los bordes, y así no hay que
    /// preguntar en cada uno dónde está cada vecino.
    #[inline(never)]
    fn gather(&mut self, pixels: &[Pixel], width: usize, mut u: Cursor, mut v: Cursor, n: usize) {
        for i in 0..n.min(BLOCK) {
            let top = (v.at >> 32) as usize * width + (u.at >> 32) as usize;
            let bottom = top + width;
            let corners = [pixels[top], pixels[top + 1], pixels[bottom], pixels[bottom + 1]];
            self.set(i, corners, weight(u.at), weight(v.at));
            u.at += u.step;
            v.at += v.step;
        }
    }

    /// Las medias de todo el bloque. Con un número fijo de vueltas, el compilador no deja ninguna sin vectorizar.
    pub fn mix(&self) -> [Pixel; BLOCK] {
        let [a, b, c, d] = self.corners.each_ref().map(|list| list.as_flattened());
        let (x, y) = (self.x.as_flattened(), self.y.as_flattened());
        let mut out = [CLEAR; BLOCK];
        for (i, o) in out.as_flattened_mut().iter_mut().enumerate() {
            let (x, y) = (u16::from(x[i]), u32::from(y[i]));
            let across = |near: u8, far: u8| u32::from(u16::from(near) * (256 - x) + u16::from(far) * x);
            *o = ((across(a[i], b[i]) * (256 - y) + across(c[i], d[i]) * y + (1 << 15)) >> 16) as u8;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use faro_base::Rng;

    fn noise(rng: &mut Rng, width: u32, height: u32) -> Surface {
        let mut image = Surface::new(width, height);
        image.pixels_mut().fill_with(|| [0, 1, 2, 3].map(|_| rng.below(256) as u8));
        image
    }

    /// El color de una posición de la imagen según la definición, sin atajos y en coma flotante.
    fn sample(pattern: &Pattern<'_>, x: f64, y: f64) -> [f64; 4] {
        let texel = |x: f64, y: f64| {
            let r = pattern.source;
            let index = |i: f64, extend: Extend, start: f32, side: f32| {
                let (start, side) = (f64::from(start), f64::from(side));
                match extend {
                    Extend::Repeat => Some(start + (i - start).rem_euclid(side)),
                    Extend::Pad => Some(i.clamp(start, start + side - 1.0)),
                    Extend::None => (i >= start && i < start + side).then_some(i),
                }
            };
            let (x, y) = (index(x, pattern.extend_x, r.x, r.width), index(y, pattern.extend_y, r.y, r.height));
            let pixel = x.zip(y).and_then(|(x, y)| pattern.image.pixel(x as u32, y as u32));
            pixel.unwrap_or(CLEAR).map(f64::from)
        };
        if pattern.sampling == Sampling::Nearest {
            return texel(x.floor(), y.floor());
        }
        let (left, top) = ((x - 0.5).floor(), (y - 0.5).floor());
        let (wx, wy) = (x - 0.5 - left, y - 0.5 - top);
        let corners = [
            (left, top, (1.0 - wx) * (1.0 - wy)),
            (left + 1.0, top, wx * (1.0 - wy)),
            (left, top + 1.0, (1.0 - wx) * wy),
            (left + 1.0, top + 1.0, wx * wy),
        ];
        let mut sum = [0.0; 4];
        for (x, y, weight) in corners {
            let p = texel(x, y);
            (0..4).for_each(|c| sum[c] += p[c] * weight);
        }
        sum
    }

    #[test]
    fn cada_pixel_es_la_media_de_sus_vecinos() {
        let extends = [Extend::Repeat, Extend::None, Extend::Pad];
        faro_base::rng::check("muestreo", 400, |rng| {
            let (width, height) = (1 + rng.below(90) as u32, 1 + rng.below(40) as u32);
            let image = noise(rng, width, height);
            let mut v = |low: f32, high: f32| low + rng.f32() * (high - low);
            let shrink = v(0.3, 3.0);
            let turn = if v(0.0, 1.0) < 0.5 { 0.0 } else { v(-3.0, 3.0) };
            let place = Affine::translate(v(-40.0, 40.0), v(-40.0, 40.0));
            let pattern = Pattern {
                transform: place.then_inner(&Affine::rotate(turn)).then_inner(&Affine::scale(shrink, v(-2.0, 2.0))),
                extend_x: extends[rng.below(3)],
                extend_y: extends[rng.below(3)],
                sampling: if rng.chance(0.3) { Sampling::Nearest } else { Sampling::Bilinear },
                ..Pattern::new(&image)
            };
            let flat = Matrix::from(&Affine::IDENTITY);
            let Some(shader) = ImageShader::new(&pattern, &flat, 1.0) else { return };
            let (x0, y) = (rng.below(200) as i32 - 100, rng.below(200) as i32 - 100);
            let mut got = [CLEAR; 150];
            shader.shade(x0, y, &mut got);
            let inverse = Matrix::from(&pattern.transform).invert().expect("se puede deshacer");
            for (x, got) in (x0..).zip(got) {
                let at = inverse.apply(Vec2::new(f64::from(x) + 0.5, f64::from(y) + 0.5));
                // El más próximo cambia de golpe: en la misma junta puede ser uno u otro.
                let edge = [at.x, at.y].iter().any(|v| (v - v.round()).abs() < 1e-6);
                if pattern.sampling == Sampling::Nearest && edge {
                    continue;
                }
                let exact = sample(&pattern, at.x, at.y);
                // Los pesos tienen 8 bits: cada uno se equivoca en 1/512 como mucho.
                let off = got.iter().zip(exact).map(|(g, e)| (f64::from(*g) - e).abs()).fold(0.0, f64::max);
                assert!(off <= 1.6, "en {x},{y} da {got:?} y no {exact:?}, con {pattern:?}");
            }
        });
    }

    #[test]
    fn a_su_tamano_y_encajada_se_copia() {
        let image = noise(&mut Rng::new(4), 7, 3);
        let source = Rect::new(1.0, 0.0, 5.0, 3.0);
        let row = |extend: Extend| {
            let transform = Affine::translate(3.0, 0.0);
            let pattern = Pattern { source, transform, extend_x: extend, extend_y: extend, ..Pattern::new(&image) };
            let mut out = [CLEAR; 12];
            let shader = ImageShader::new(&pattern, &Matrix::from(&Affine::IDENTITY), 1.0).expect("se ve");
            shader.shade(0, 1, &mut out);
            out
        };
        let part = &image.row(1)[1..6];
        assert_eq!(&row(Extend::None)[4..9], part);
        assert_eq!((row(Extend::None)[3], row(Extend::None)[9]), (CLEAR, CLEAR));
        assert_eq!((row(Extend::Pad)[0], row(Extend::Pad)[11]), (part[0], part[4]));
        assert_eq!((row(Extend::Repeat)[3], row(Extend::Repeat)[9]), (part[4], part[0]));
    }

    #[test]
    fn el_vecino_de_fuera_del_trozo_no_se_cuela() {
        // Una hoja de imágenes: a la izquierda roja, a la derecha azul. Ampliar la primera no puede dejar un borde morado.
        let mut sheet = Surface::new(8, 4);
        let half = |x: u32| if x < 4 { [255, 0, 0, 255] } else { [0, 0, 255, 255] };
        sheet.pixels_mut().iter_mut().enumerate().for_each(|(i, p)| *p = half(i as u32 % 8));
        let pattern = Pattern {
            source: Rect::new(0.0, 0.0, 4.0, 4.0),
            transform: Affine::scale(5.3, 5.3),
            extend_x: Extend::Pad,
            extend_y: Extend::Pad,
            sampling: Sampling::Bilinear,
            image: &sheet,
        };
        let mut out = [CLEAR; 22];
        let shader = ImageShader::new(&pattern, &Matrix::from(&Affine::IDENTITY), 1.0).expect("se ve");
        shader.shade(0, 9, &mut out);
        assert_eq!(out, [[255, 0, 0, 255]; 22]);
    }

    #[test]
    fn al_reducir_se_promedia_en_vez_de_saltar() {
        // Rayas de un píxel: reducidas a la octava parte han de ser grises.
        let mut stripes = Surface::new(64, 64);
        let paint = |(i, p): (usize, &mut Pixel)| *p = if i % 2 == 0 { [0, 0, 0, 255] } else { [255; 4] };
        stripes.pixels_mut().iter_mut().enumerate().for_each(paint);
        let spread = |sampling: Sampling| {
            let pattern = Pattern { transform: Affine::scale(0.13, 0.13), sampling, ..Pattern::new(&stripes) };
            let mut out = [CLEAR; 40];
            let shader = ImageShader::new(&pattern, &Matrix::from(&Affine::IDENTITY), 1.0).expect("se ve");
            shader.shade(0, 2, &mut out);
            let reds = out.map(|p| p[0]);
            reds.iter().max().unwrap() - reds.iter().min().unwrap()
        };
        assert!(spread(Sampling::Smooth) <= 2, "{}", spread(Sampling::Smooth));
        assert!(spread(Sampling::Bilinear) > 100, "sin reducciones se saltan rayas");
    }

    #[test]
    fn numeros_que_se_salen_de_la_coma_fija_no_desbordan() {
        let image = noise(&mut Rng::new(9), 5, 5);
        let mut out = [CLEAR; 80];
        for scale in [1e-30, 1e-9, 1e9, 1e30] {
            for extend in [Extend::Repeat, Extend::None, Extend::Pad] {
                for sampling in [Sampling::Nearest, Sampling::Bilinear, Sampling::Smooth] {
                    let transform = Affine::translate(1e30, -1e30).then_inner(&Affine::scale(scale, scale));
                    let pattern =
                        Pattern { transform, extend_x: extend, extend_y: extend, sampling, ..Pattern::new(&image) };
                    let shader = ImageShader::new(&pattern, &Matrix::from(&Affine::IDENTITY), 1.0);
                    shader.iter().for_each(|s| s.shade(i32::MAX - 100, i32::MIN, &mut out));
                }
            }
        }
    }
}
