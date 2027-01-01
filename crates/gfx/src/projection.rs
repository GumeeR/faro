//! Imágenes en perspectiva: lo que se ve de un plano que se aleja.
//!
//! Lo que se gira en tres dimensiones se dibuja primero de frente, en una [`Surface`], y después se pone aquí deformado. En cada píxel se
//! averigua de qué sitio de la imagen viene, y donde la imagen encoge se promedia lo que cae en él: si no, las letras y las rayas que se alejan
//! bailarían al moverse.

use faro_base::{Affine, Path, Point, Rect};

use crate::pattern::{BLOCK, Quads};
use crate::pixel::{Pixel, mul255};
use crate::surface::Surface;
use crate::vector::{Matrix, Vec2};

/// Una transformación del plano que puede llevar perspectiva: las rectas siguen siendo rectas, pero las paralelas pueden converger.
///
/// ```
/// use faro_base::Point;
/// use faro_gfx::Projection;
/// // Más pequeño cuanto más a la derecha.
/// let tilted = Projection::new([1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.01, 0.0, 1.0]);
/// assert_eq!(tilted.apply(Point::new(100.0, 40.0)), Some(Point::new(50.0, 20.0)));
/// assert_eq!(tilted.apply(Point::new(-200.0, 40.0)), None, "detrás de quien mira");
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Projection([f64; 9]);

/// Lo más cerca que puede estar algo de quien mira, en partes de la distancia a la que se ve a su tamaño. Lo que se acerca más se corta: al llegar a
/// cero no tiene fin.
const NEAREST: f64 = 1.0 / 4096.0;

/// Un punto antes de dividir por lo lejos que está.
type Far = [f64; 3];

impl From<&Affine> for Projection {
    fn from(m: &Affine) -> Projection {
        let Matrix { a, b, c, d, e, f } = Matrix::from(m);
        Projection([a, c, e, b, d, f, 0.0, 0.0, 1.0])
    }
}

impl Projection {
    /// La que lleva `(x, y)` a `(x', y')`, con `m` por filas: `x' = (m₀x + m₁y + m₂) / w`, `y' = (m₃x + m₄y + m₅) / w` y `w = m₆x + m₇y + m₈`.
    pub const fn new(m: [f64; 9]) -> Projection {
        Projection(m)
    }

    /// Los nueve números, como en [`new`](Self::new).
    pub const fn values(&self) -> &[f64; 9] {
        &self.0
    }

    /// Aplica primero `inner` y después `self`.
    #[must_use]
    pub fn then_inner(&self, inner: &Projection) -> Projection {
        Projection(std::array::from_fn(|i| (0..3).map(|k| self.0[i / 3 * 3 + k] * inner.0[k * 3 + i % 3]).sum()))
    }

    /// La que la deshace, o `None` si aplasta el plano: si se ve de canto.
    pub fn invert(&self) -> Option<Projection> {
        let [a, b, c, d, e, f, g, h, i] = self.0;
        let cofactors = [
            e * i - f * h,
            c * h - b * i,
            b * f - c * e,
            f * g - d * i,
            a * i - c * g,
            c * d - a * f,
            d * h - e * g,
            b * g - a * h,
            a * e - b * d,
        ];
        let det = a * cofactors[0] + b * cofactors[3] + c * cofactors[6];
        let out = Projection(cofactors.map(|v| v / det));
        (det != 0.0 && out.0.iter().all(|v| v.is_finite())).then_some(out)
    }

    /// Dónde cae un punto. `None` si queda detrás de quien mira, o demasiado cerca.
    pub fn apply(&self, p: Point) -> Option<Point> {
        let [x, y, w] = self.far(Vec2::from(p));
        (w >= NEAREST).then(|| Vec2::new(x / w, y / w).to_point())
    }

    fn far(&self, p: Vec2) -> Far {
        let m = &self.0;
        [m[0] * p.x + m[1] * p.y + m[2], m[3] * p.x + m[4] * p.y + m[5], m[6] * p.x + m[7] * p.y + m[8]]
    }

    /// Cuánto crece cerca de un punto lo que va hacia la derecha y lo que va hacia abajo. `None` si queda detrás de quien mira.
    pub fn scale_at(&self, p: Point) -> Option<[f64; 2]> {
        let [x, y, w] = self.far(Vec2::from(p));
        let m = &self.0;
        let along = |i: usize| Vec2::new(m[i] - x / w * m[6 + i], m[3 + i] - y / w * m[6 + i]).length() / w;
        (w >= NEAREST).then(|| [along(0), along(1)])
    }

    /// Lo que se ve de un rectángulo por una ventana: qué parte de él, y la figura que forma ya en su sitio, que solo se aparta de la suya fuera de la
    /// ventana. `None` si nada.
    pub fn look(&self, area: &Rect, window: &Rect) -> Option<(Rect, Path)> {
        let [l, t, w, h] = [area.x, area.y, area.width, area.height].map(f64::from);
        let mut outline: Vec<Vec2> =
            [(l, t), (l + w, t), (l + w, t + h), (l, t + h)].map(|(x, y)| Vec2::new(x, y)).to_vec();
        let [left, top, right, bottom] = [window.x, window.y, window.right(), window.bottom()].map(f64::from);
        // Cada lado de la ventana es una recta también en el rectángulo. Primero se quita lo de detrás: allí las cuentas salen del revés.
        let sides: [&dyn Fn(Far) -> f64; 5] = [
            &|[_, _, w]| w - NEAREST,
            &|[x, _, w]| x - left * w,
            &|[x, _, w]| right * w - x,
            &|[_, y, w]| y - top * w,
            &|[_, y, w]| bottom * w - y,
        ];
        for side in sides {
            outline = cut(&outline, |p| side(self.far(p)));
        }
        let first = *outline.first()?;
        let (mut low, mut high, mut path) = (first, first, Path::new());
        for (i, p) in outline.iter().enumerate() {
            (low.x, low.y, high.x, high.y) = (low.x.min(p.x), low.y.min(p.y), high.x.max(p.x), high.y.max(p.y));
            let [x, y, w] = self.far(*p);
            let at = Vec2::new(x / w, y / w).to_point();
            if i == 0 { path.move_to(at) } else { path.line_to(at) }
        }
        path.close();
        let local = Rect::from_edges(low.x as f32, low.y as f32, high.x as f32, high.y as f32);
        (local.width > 0.0 && local.height > 0.0).then_some((local, path))
    }

    /// Un trazado ya en su sitio. `None` si algo de él queda detrás de quien mira.
    pub fn apply_path(&self, path: &Path) -> Option<Path> {
        // Una curva en perspectiva ya no es de las que hay: se hace con rectas, más de las que hacen falta al verla de frente.
        const TOLERANCE: f32 = 0.05;
        let (mut out, mut last, mut is_whole) = (Path::new(), None, true);
        path.flatten(TOLERANCE, |a, b| {
            let (Some(from), Some(to)) = (self.apply(a), self.apply(b)) else {
                is_whole = false;
                return;
            };
            if last != Some(a) {
                out.move_to(from);
            }
            out.line_to(to);
            last = Some(b);
        });
        is_whole.then_some(out)
    }
}

/// La parte de una figura convexa en la que una cuenta, que ha de crecer de forma regular, no sale negativa.
fn cut(outline: &[Vec2], side: impl Fn(Vec2) -> f64) -> Vec<Vec2> {
    let mut out = Vec::with_capacity(outline.len() + 1);
    let Some(mut last) = outline.last().map(|p| (*p, side(*p))) else { return out };
    for p in outline {
        let now = (*p, side(*p));
        if (last.1 >= 0.0) != (now.1 >= 0.0) {
            out.push(last.0.lerp(now.0, last.1 / (last.1 - now.1)));
        }
        if now.1 >= 0.0 {
            out.push(*p);
        }
        last = now;
    }
    out
}

/// Una imagen en perspectiva, como pintura. Más allá de sus bordes sigue el color que tienen: la forma la da la figura que se rellene.
///
/// ```
/// use faro_base::{Color, FillRule, Rect};
/// use faro_gfx::{Canvas, Projected, Projection, Surface};
/// let mut card = Surface::new(100, 100);
/// card.fill(Color::BLACK);
/// let transform = Projection::new([1.0, 0.0, 10.0, 0.0, 1.0, 10.0, 0.005, 0.0, 1.0]);
/// let mut surface = Surface::new(120, 120);
/// let (_, outline) = transform.look(&card.rect().to_f32(), &surface.rect().to_f32()).expect("se ve");
/// Canvas::new(&mut surface).fill_path(&outline, FillRule::NonZero, Projected { image: &card, transform });
/// assert_eq!(surface.pixel(12, 100).unwrap()[3], 255, "el lado de cerca");
/// assert_eq!(surface.pixel(70, 100).unwrap()[3], 0, "el de lejos es más corto");
/// ```
#[derive(Debug, Clone, Copy)]
pub struct Projected<'a> {
    /// La imagen. Los colores entre píxeles son la media de los que tienen alrededor.
    pub image: &'a Surface,
    /// Lleva las coordenadas de la imagen, en sus píxeles, al espacio del usuario.
    pub transform: Projection,
}

/// Una imagen en perspectiva preparada para una transformación.
#[derive(Debug)]
pub(crate) struct ProjectedShader<'a> {
    image: &'a Surface,
    /// De la superficie a la imagen, contando los píxeles desde `origin`.
    inverse: [f64; 9],
    /// Un píxel cerca del que se ve la imagen: con números pequeños basta la precisión de un `f32`.
    origin: [i32; 2],
    opacity: u8,
}

/// Cuántas veces se mira la imagen en cada píxel, como mucho, en cada dirección. Entre todas las de una fila se miran, más o menos, los píxeles de la
/// imagen que caen en ella, así que lo que se aleja no cuesta más que lo de cerca. Con más, la suma de todas no cabría en 16 bits.
const MAX_LOOKS: f64 = 16.0;

/// Píxeles de la imagen que pueden caer en uno de la superficie sin que haga falta mirar más de una vez.
const SHARP: f64 = 1.5;

impl<'a> ProjectedShader<'a> {
    /// `None` si no hay nada que pintar.
    pub fn new(paint: &Projected<'a>, m: &Matrix, opacity: f32) -> Option<ProjectedShader<'a>> {
        let Projected { image, transform } = *paint;
        // Hacen falta dos píxeles en cada dirección para hacer la media.
        if image.width() < 2 || image.height() < 2 {
            return None;
        }
        let to_device = Projection([m.a, m.c, m.e, m.b, m.d, m.f, 0.0, 0.0, 1.0]).then_inner(&transform);
        let middle = Point::new(image.width() as f32 / 2.0, image.height() as f32 / 2.0);
        let middle = to_device.apply(middle).unwrap_or_default();
        let origin = [middle.x, middle.y].map(|v| v.clamp(-1e6, 1e6) as i32);
        let shift = Projection([1.0, 0.0, origin[0].into(), 0.0, 1.0, origin[1].into(), 0.0, 0.0, 1.0]);
        let inverse = to_device.invert()?.then_inner(&shift).0;
        Some(ProjectedShader { image, inverse, origin, opacity: (opacity.clamp(0.0, 1.0) * 255.0 + 0.5) as u8 })
    }

    /// Calcula los píxeles de la fila `y` a partir de la columna `x`.
    pub fn shade(&self, x: i32, y: i32, out: &mut [Pixel]) {
        let mut quads = Quads::new();
        let mut done = 0;
        while done < out.len() {
            // Cuántas veces se mira se decide por trozos que empiezan siempre en los mismos sitios: así da igual por dónde se corte la fila.
            let at = x.wrapping_add(done as i32);
            let skipped = at.rem_euclid(BLOCK as i32) as usize;
            let count = (BLOCK - skipped).min(out.len() - done);
            self.block(at, at.wrapping_sub(skipped as i32), y, &mut quads, &mut out[done..done + count]);
            done += count;
        }
        if self.opacity < 255 {
            out.as_flattened_mut().iter_mut().for_each(|v| *v = mul255(*v, self.opacity));
        }
    }

    /// Lo que avanza la imagen de un píxel al siguiente, hacia la derecha y hacia abajo, en mitad de un trozo.
    fn steps(&self, start: i32, y: i32) -> [Vec2; 2] {
        let m = &self.inverse;
        let x = f64::from(start.wrapping_sub(self.origin[0])) + BLOCK as f64 / 2.0;
        let y = f64::from(y.wrapping_sub(self.origin[1])) + 0.5;
        let [u, v, w] = [0, 3, 6].map(|i| m[i] * x + m[i + 1] * y + m[i + 2]);
        // Pasado el horizonte no hay imagen. El trozo puede tocarlo aunque los píxeles que se pintan no.
        if w <= 0.0 {
            return [Vec2::default(); 2];
        }
        [0, 1].map(|i| Vec2::new(m[i] - u / w * m[6 + i], m[3 + i] - v / w * m[6 + i]) * (1.0 / w))
    }

    fn block(&self, x: i32, start: i32, y: i32, quads: &mut Quads, out: &mut [Pixel]) {
        let steps = self.steps(start, y);
        // Las miradas se reparten por lo que ocupa el píxel en la imagen, menos lo que ya promedia cada una.
        let looks = steps.map(|step| {
            let length = step.length();
            if length <= SHARP {
                (1, Vec2::default())
            } else {
                (length.min(MAX_LOOKS).ceil() as u32, step * (1.0 - 1.0 / length))
            }
        });
        let [(across, right), (down, below)] = looks;
        let count = across * down;
        if count == 1 {
            self.look(x, y, Vec2::default(), quads, out.len());
            return out.copy_from_slice(&quads.mix()[..out.len()]);
        }
        let mut sums = [[0u16; 4]; BLOCK];
        let part = |i: u32, of: u32| if of > 1 { f64::from(i) / f64::from(of - 1) - 0.5 } else { 0.0 };
        for i in 0..count {
            let by = right * part(i % across, across) + below * part(i / across, down);
            self.look(x, y, by, quads, out.len());
            for (sum, v) in sums.as_flattened_mut().iter_mut().zip(quads.mix().as_flattened()) {
                *sum += u16::from(*v);
            }
        }
        for (o, sum) in out.as_flattened_mut().iter_mut().zip(sums.as_flattened()) {
            *o = ((u32::from(*sum) + count / 2) / count) as u8;
        }
    }

    /// Reúne los vecinos de `n` píxeles seguidos, mirando a `by` píxeles de la imagen de donde cae cada uno.
    #[inline(never)]
    fn look(&self, x: i32, y: i32, by: Vec2, quads: &mut Quads, n: usize) {
        let m = &self.inverse;
        let (x, y) = (x.wrapping_sub(self.origin[0]), f64::from(y.wrapping_sub(self.origin[1])) + 0.5);
        let row = |i: usize| (m[i] as f32, (m[i + 1] * y + m[i + 2]) as f32);
        let ((ux, u0), (vx, v0), (wx, w0)) = (row(0), row(3), row(6));
        let (width, height) = (self.image.width() as usize, self.image.height() as usize);
        // El color de un píxel está en su centro.
        let (du, dv) = ((by.x - 0.5) as f32, (by.y - 0.5) as f32);
        let (last_u, last_v) = ((width - 1) as f32, (height - 1) as f32);
        // Primero las cuentas, que así se hacen de varias en varias, y después las lecturas, que van salteadas.
        let (mut lefts, mut tops) = ([0u32; BLOCK], [0u32; BLOCK]);
        let (across, down) = ((width - 2) as u32, (height - 2) as u32);
        for i in 0..BLOCK {
            let x = x.wrapping_add(i as i32) as f32 + 0.5;
            let near = 1.0 / (wx * x + w0);
            let u = ((ux * x + u0) * near + du).max(0.0).min(last_u);
            let v = ((vx * x + v0) * near + dv).max(0.0).min(last_v);
            (lefts[i], tops[i]) = ((u as u32).min(across), (v as u32).min(down));
            let weight = |at: f32, from: u32| ((at - from as f32) * 256.0).min(255.0) as u32;
            quads.weigh(i, weight(u, lefts[i]), weight(v, tops[i]));
        }
        let pixels = self.image.pixels();
        for i in 0..n.min(BLOCK) {
            let near = tops[i] as usize * width + lefts[i] as usize;
            let (Some([a, b]), Some([c, d])) = (pixels[near..].first_chunk(), pixels[near + width..].first_chunk())
            else {
                continue;
            };
            quads.place(i, [*a, *b, *c, *d]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pixel::CLEAR;
    use faro_base::Rng;

    fn noise(rng: &mut Rng, width: u32, height: u32) -> Surface {
        let mut image = Surface::new(width, height);
        image.pixels_mut().fill_with(|| [0, 1, 2, 3].map(|_| rng.below(256) as u8));
        image
    }

    fn shader<'a>(image: &'a Surface, transform: Projection) -> ProjectedShader<'a> {
        let flat = Matrix::from(&Affine::IDENTITY);
        ProjectedShader::new(&Projected { image, transform }, &flat, 1.0).expect("se ve")
    }

    #[test]
    fn invertir_deshace() {
        faro_base::rng::check("proyecciones", 200, |rng| {
            let mut v = |most: f32| f64::from((rng.f32() - 0.5) * most);
            let m = Projection([1.0 + v(1.0), v(1.0), v(90.0), v(1.0), 1.0 + v(1.0), v(90.0), v(0.01), v(0.01), 1.0]);
            let p = Point::new(v(60.0) as f32, v(60.0) as f32);
            let Some(there) = m.apply(p) else { return };
            // Casi de canto no queda precisión para volver.
            let Some(back) = m.invert().filter(|_| m.scale_at(p).is_some_and(|s| s[0].min(s[1]) > 0.2)) else { return };
            let far = m.then_inner(&Projection([1.0, 0.0, 5.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]));
            assert_eq!(far.apply(Point::new(p.x - 5.0, p.y)).map(|q| (q - there).length() < 0.01), Some(true));
            if m.0[0] * m.0[4] - m.0[1] * m.0[3] > 0.2 {
                assert!((back.apply(there).expect("está delante") - p).length() < 0.05, "{m:?} en {p:?}");
            }
        });
    }

    #[test]
    fn a_su_tamano_se_copia() {
        let image = noise(&mut Rng::new(4), 90, 7);
        let mut out = [CLEAR; 90];
        shader(&image, Projection::from(&Affine::translate(13.0, -2.0))).shade(13, 1, &mut out);
        assert_eq!(out, *image.row(3));
    }

    #[test]
    fn empezar_en_otro_sitio_no_cambia_nada() {
        let image = noise(&mut Rng::new(7), 200, 150);
        for tilt in [0.0005, 0.004, 0.03] {
            let shader = shader(&image, Projection([1.0, 0.1, -20.0, 0.0, 1.0, 3.0, tilt, tilt / 3.0, 1.0]));
            let mut whole = [CLEAR; 300];
            shader.shade(-30, 40, &mut whole);
            for from in [1, 17, 63, 64, 65, 200] {
                let mut part = vec![CLEAR; 300 - from];
                shader.shade(-30 + from as i32, 40, &mut part);
                assert!(part == whole[from..], "desde {from} con {tilt}");
            }
        }
    }

    #[test]
    fn lo_que_se_aleja_se_promedia() {
        // Rayas de un píxel: a lo lejos tienen que ser grises, no unas sí y otras no.
        let mut stripes = Surface::new(64, 2048);
        stripes
            .pixels_mut()
            .iter_mut()
            .enumerate()
            .for_each(|(i, p)| *p = if i / 64 % 2 == 0 { [0, 0, 0, 255] } else { [255; 4] });
        let shader = shader(&stripes, Projection([1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.004, 1.0]));
        let reds: Vec<u8> = (130..185)
            .map(|y| {
                let mut out = [CLEAR; 1];
                shader.shade(5, y, &mut out);
                out[0][0]
            })
            .collect();
        assert!(reds.iter().all(|v| (90..=165).contains(v)), "{reds:?}");
    }

    #[test]
    fn un_color_liso_no_cambia_al_promediarlo() {
        for value in [0, 1, 127, 254, 255] {
            let mut image = Surface::new(300, 300);
            image.pixels_mut().fill([value; 4]);
            // Encoge de una a muchas veces en cada dirección.
            for (x, y) in [(1.0, 2.0), (3.0, 1.0), (2.5, 5.0), (7.0, 7.0), (15.0, 13.0), (40.0, 16.0)] {
                let shader = shader(&image, Projection([1.0 / x, 0.0, 0.0, 0.0, 1.0 / y, 0.0, 1e-5, 0.0, 1.0]));
                let mut out = [CLEAR; 7];
                shader.shade(0, 3, &mut out);
                assert_eq!(out, [[value; 4]; 7], "{x} por {y}");
            }
        }
    }

    #[test]
    fn solo_se_ve_lo_que_esta_delante_y_en_la_ventana() {
        let (area, window) = (Rect::new(0.0, 0.0, 100.0, 100.0), Rect::new(0.0, 0.0, 500.0, 500.0));
        // Por la izquierda está detrás de quien mira.
        let near = Projection([1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.02, 0.0, -0.5]);
        let (local, path) = near.look(&area, &window).expect("asoma");
        assert!(local.x > 25.0 && local.right() == 100.0, "{local:?}");
        let bounds = path.bounds().expect("hay figura");
        assert!(bounds.x >= 0.0 && bounds.right() <= 500.01 && bounds.bottom() <= 500.01, "{bounds:?}");
        let behind = Projection([1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.001, -0.5]);
        assert!(behind.look(&area, &window).is_none());
        assert!(near.look(&area, &Rect::new(-500.0, 0.0, 400.0, 400.0)).is_none(), "fuera de la ventana");
        assert!(near.apply_path(&Path::rect(area)).is_none());
    }

    #[test]
    fn numeros_imposibles_no_desbordan() {
        let image = noise(&mut Rng::new(9), 5, 5);
        let mut out = [CLEAR; 80];
        for v in [1e-30, 1e-9, 1e9, 1e30, f64::NAN, f64::INFINITY] {
            for m in [[v, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0], [1.0, 0.0, v, 0.0, 1.0, 0.0, v, v, 1.0]] {
                let paint = Projected { image: &image, transform: Projection(m) };
                let shader = ProjectedShader::new(&paint, &Matrix::from(&Affine::IDENTITY), 1.0);
                shader.iter().for_each(|s| s.shade(i32::MAX - 100, i32::MIN, &mut out));
                let _ = Projection(m).look(&Rect::new(0.0, 0.0, 9.0, 9.0), &Rect::new(-1e30, 0.0, 1e31, 9.0));
            }
        }
    }
}
