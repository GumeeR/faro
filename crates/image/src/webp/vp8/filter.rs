//! El filtro que disimula las costuras entre bloques (RFC 6386, sección 15).

/// Con qué fuerza se filtra un macrobloque.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Strength {
    /// Diferencia máxima entre los dos lados para considerarla una costura y no un borde del dibujo. Cero: no se filtra.
    pub limit: i32,
    /// Diferencia máxima entre muestras seguidas de un mismo lado.
    pub interior: i32,
    /// A partir de aquí hay mucho detalle y se toca lo mínimo.
    pub detail: i32,
    /// También las costuras de dentro del macrobloque.
    pub inner: bool,
}

/// Un plano de la imagen.
pub(super) struct Plane<'a> {
    pub samples: &'a mut [u8],
    pub stride: usize,
}

fn clamp_signed(v: i32) -> i32 {
    v.clamp(-128, 127)
}

/// Las ocho muestras que cruzan una costura: cuatro a cada lado.
struct Across<'a> {
    samples: &'a mut [u8],
    at: usize,
    step: usize,
}

impl Across<'_> {
    /// Muestra a `i` pasos de la costura; las negativas son del primer lado.
    #[inline(always)]
    fn get(&self, i: isize) -> i32 {
        self.samples[self.at.wrapping_add_signed(i * self.step as isize)].into()
    }

    #[inline(always)]
    fn add(&mut self, i: isize, delta: i32) {
        let slot = &mut self.samples[self.at.wrapping_add_signed(i * self.step as isize)];
        *slot = (i32::from(*slot) + delta).clamp(0, 255) as u8;
    }

    #[inline(always)]
    fn difference(&self, i: isize, j: isize) -> i32 {
        (self.get(i) - self.get(j)).abs()
    }

    #[inline(always)]
    fn is_seam(&self, limit: i32) -> bool {
        4 * self.difference(-1, 0) + self.difference(-2, 1) <= 2 * limit + 1
    }

    #[inline(always)]
    fn is_smooth(&self, interior: i32) -> bool {
        [(-4, -3), (-3, -2), (-2, -1), (3, 2), (2, 1), (1, 0)].iter().all(|&(i, j)| self.difference(i, j) <= interior)
    }

    #[inline(always)]
    fn has_detail(&self, threshold: i32) -> bool {
        self.difference(-2, -1) > threshold || self.difference(1, 0) > threshold
    }

    /// Reparte entre las dos muestras que se tocan la diferencia `a`, y devuelve lo que ha restado a la segunda.
    #[inline(always)]
    fn close(&mut self, a: i32) -> i32 {
        let (first, second) = (((a + 3) >> 3).clamp(-16, 15), ((a + 4) >> 3).clamp(-16, 15));
        self.add(-1, first);
        self.add(0, -second);
        second
    }

    /// Toca solo las dos muestras de la costura.
    #[inline(always)]
    fn adjust_two(&mut self) {
        let a = 3 * (self.get(0) - self.get(-1)) + clamp_signed(self.get(-2) - self.get(1));
        self.close(a);
    }

    /// Dos a cada lado: para las costuras interiores.
    #[inline(always)]
    fn adjust_four(&mut self) {
        let second = self.close(3 * (self.get(0) - self.get(-1)));
        let half = (second + 1) >> 1;
        self.add(-2, half);
        self.add(1, -half);
    }

    /// Tres a cada lado: para las costuras entre macrobloques, que son las que más se notan.
    #[inline(always)]
    fn adjust_six(&mut self) {
        let a = clamp_signed(3 * (self.get(0) - self.get(-1)) + clamp_signed(self.get(-2) - self.get(1)));
        for (i, weight) in [(0, 27), (1, 18), (2, 9)] {
            let delta = (weight * a + 63) >> 7;
            self.add(-1 - i, delta);
            self.add(i, -delta);
        }
    }
}

/// Una costura: dónde empieza, cuántas muestras tiene de largo y cómo se avanza a lo largo y a través de ella.
#[derive(Clone, Copy)]
struct Seam {
    at: usize,
    len: usize,
    along: usize,
    step: usize,
}

fn filter_seam(samples: &mut [u8], seam: Seam, simple: bool, inner: bool, limit: i32, s: Strength) {
    for i in 0..seam.len {
        let mut across = Across { samples, at: seam.at + i * seam.along, step: seam.step };
        if !across.is_seam(limit) {
            continue;
        }
        if simple {
            across.adjust_two();
        } else if across.is_smooth(s.interior) {
            if across.has_detail(s.detail) {
                across.adjust_two();
            } else if inner {
                across.adjust_four();
            } else {
                across.adjust_six();
            }
        }
    }
}

/// Filtra las costuras de un cuadro de `size` muestras de lado, que es la parte de un macrobloque en un plano. Primero las verticales.
pub(super) fn filter_block(plane: &mut Plane, column: usize, row: usize, size: usize, simple: bool, s: Strength) {
    if s.limit == 0 {
        return;
    }
    let (stride, start) = (plane.stride, row * size * plane.stride + column * size);
    let vertical = |offset: usize| Seam { at: start + offset, len: size, along: stride, step: 1 };
    let horizontal = |offset: usize| Seam { at: start + offset * stride, len: size, along: 1, step: stride };
    // Las de fuera se filtran con algo más de tolerancia.
    if column > 0 {
        filter_seam(plane.samples, vertical(0), simple, false, s.limit + 4, s);
    }
    if s.inner {
        (4..size).step_by(4).for_each(|i| filter_seam(plane.samples, vertical(i), simple, true, s.limit, s));
    }
    if row > 0 {
        filter_seam(plane.samples, horizontal(0), simple, false, s.limit + 4, s);
    }
    if s.inner {
        (4..size).step_by(4).for_each(|i| filter_seam(plane.samples, horizontal(i), simple, true, s.limit, s));
    }
}
