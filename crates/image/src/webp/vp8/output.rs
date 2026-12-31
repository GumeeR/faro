//! De los planos de brillo y color a RGBA, con las mismas cuentas que libwebp.

use faro_base::Image;

/// Una imagen con los planos de color a la mitad de tamaño.
#[derive(Default)]
pub(super) struct Planes {
    pub y: Vec<u8>,
    pub u: Vec<u8>,
    pub v: Vec<u8>,
    /// Muestras de brillo por fila; las de color son la mitad.
    pub stride: usize,
}

/// Convierte las primeras `rows` filas.
pub(super) fn to_rgba(planes: &Planes, image: &mut Image, rows: usize) {
    let (width, height) = (image.width() as usize, image.height() as usize);
    let (columns, last_row) = (width.div_ceil(2), height.div_ceil(2) - 1);
    let mut colors = vec![[0i32; 2]; width];
    let chroma_stride = planes.stride / 2;
    let chroma = |row: usize| {
        let at = row.min(last_row) * chroma_stride;
        (&planes.u[at..at + columns], &planes.v[at..at + columns])
    };
    for (y, out) in image.data_mut().chunks_exact_mut(width * 4).enumerate().take(rows) {
        let near = y / 2;
        let far = if y % 2 == 0 { near.saturating_sub(1) } else { near + 1 };
        upsample(chroma(near), chroma(far), &mut colors);
        let luma = &planes.y[y * planes.stride..][..width];
        for ((out, &luma), &[u, v]) in out.as_chunks_mut::<4>().0.iter_mut().zip(luma).zip(&colors) {
            *out = to_rgb(luma.into(), u, v);
        }
    }
}

/// Amplía el color a lo ancho y a lo alto a la vez: cada píxel mezcla las cuatro muestras que lo rodean con pesos 9, 3, 3 y 1.
fn upsample(near: (&[u8], &[u8]), far: (&[u8], &[u8]), out: &mut [[i32; 2]]) {
    let load = |(u, v): (&[u8], &[u8]), i: usize| [i32::from(u[i]), i32::from(v[i])];
    let edge = |n: [i32; 2], f: [i32; 2]| [0, 1].map(|c| (3 * n[c] + f[c] + 2) >> 2);
    let (mut near_left, mut far_left) = (load(near, 0), load(far, 0));
    let last = out.len() - 1;
    out[0] = edge(near_left, far_left);
    for (i, pair) in out[1..].chunks_mut(2).enumerate() {
        let [left, right] = pair else { break };
        let (n, f) = (load(near, i + 1), load(far, i + 1));
        let mix = |c: usize| {
            // En dos pasos y con estos redondeos, porque así lo hace libwebp.
            let sum = near_left[c] + n[c] + far_left[c] + f[c] + 8;
            let toward_left = (sum + 2 * (n[c] + far_left[c])) >> 3;
            let toward_right = (sum + 2 * (near_left[c] + f[c])) >> 3;
            ((toward_left + near_left[c]) >> 1, (toward_right + n[c]) >> 1)
        };
        let (u, v) = (mix(0), mix(1));
        (*left, *right) = ([u.0, v.0], [u.1, v.1]);
        (near_left, far_left) = (n, f);
    }
    if last % 2 == 1 {
        out[last] = edge(near_left, far_left);
    }
}

#[inline(always)]
fn to_rgb(y: i32, u: i32, v: i32) -> [u8; 4] {
    let high = |v: i32, k: i32| (v * k) >> 8;
    let clip = |v: i32| (v >> 6).clamp(0, 255) as u8;
    let y = high(y, 19077);
    [
        clip(y + high(v, 26149) - 14234),
        clip(y - high(u, 6419) - high(v, 13320) + 8708),
        clip(y + high(u, 33050) - 17685),
        255,
    ]
}
