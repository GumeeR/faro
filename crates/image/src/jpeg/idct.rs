//! La transformada inversa del coseno, con enteros. Es la «lenta y precisa» de libjpeg, bit a bit: la que usan los navegadores.

/// Ocho valores que se calculan a la vez: el compilador los lleva a registros vectoriales.
type Lanes = [i32; 8];

const CONST_BITS: u32 = 13;
/// Bits de precisión de más que conserva la primera pasada.
const PASS1_BITS: u32 = 2;

#[inline(always)]
fn zip(a: Lanes, b: Lanes, f: impl Fn(i32, i32) -> i32) -> Lanes {
    std::array::from_fn(|i| f(a[i], b[i]))
}

#[inline(always)]
fn add(a: Lanes, b: Lanes) -> Lanes {
    zip(a, b, i32::wrapping_add)
}

#[inline(always)]
fn sub(a: Lanes, b: Lanes) -> Lanes {
    zip(a, b, i32::wrapping_sub)
}

#[inline(always)]
fn mul(a: Lanes, k: i32) -> Lanes {
    a.map(|x| x.wrapping_mul(k))
}

/// Una pasada sobre las ocho columnas. Las constantes son senos y cosenos multiplicados por 2^13 (Loeffler, Ligtenberg y Moschytz).
#[inline(always)]
fn pass(v: [Lanes; 8], shift: u32) -> [Lanes; 8] {
    // Mitad par.
    let z1 = mul(add(v[2], v[6]), 4433);
    let t2 = add(z1, mul(v[6], -15137));
    let t3 = add(z1, mul(v[2], 6270));
    let t0 = add(v[0], v[4]).map(|x| x << CONST_BITS);
    let t1 = sub(v[0], v[4]).map(|x| x << CONST_BITS);
    let (e0, e3, e1, e2) = (add(t0, t3), sub(t0, t3), add(t1, t2), sub(t1, t2));

    // Mitad impar.
    let z5 = mul(add(add(v[7], v[3]), add(v[5], v[1])), 9633);
    let z1 = mul(add(v[7], v[1]), -7373);
    let z2 = mul(add(v[5], v[3]), -20995);
    let z3 = add(mul(add(v[7], v[3]), -16069), z5);
    let z4 = add(mul(add(v[5], v[1]), -3196), z5);
    let o0 = add(mul(v[7], 2446), add(z1, z3));
    let o1 = add(mul(v[5], 16819), add(z2, z4));
    let o2 = add(mul(v[3], 25172), add(z2, z3));
    let o3 = add(mul(v[1], 12299), add(z1, z4));

    let half = 1 << (shift - 1);
    let up = |a, b| zip(a, b, |a, b| a.wrapping_add(b).wrapping_add(half) >> shift);
    let down = |a, b| zip(a, b, |a, b| a.wrapping_sub(b).wrapping_add(half) >> shift);
    [up(e0, o3), up(e1, o2), up(e2, o1), up(e3, o0), down(e3, o0), down(e2, o1), down(e1, o2), down(e0, o3)]
}

#[inline(always)]
fn transpose(v: [Lanes; 8]) -> [Lanes; 8] {
    std::array::from_fn(|i| std::array::from_fn(|j| v[j][i]))
}

/// Convierte un bloque de coeficientes en 8×8 muestras, que escribe en `out` con `stride` bytes por fila.
pub(super) fn block(coefficients: &[i16; 64], quantization: &[u16; 64], out: &mut [u8], stride: usize) {
    let (coefficients, quantization) = (coefficients.as_chunks::<8>().0, quantization.as_chunks::<8>().0);
    let input: [Lanes; 8] =
        std::array::from_fn(|y| std::array::from_fn(|x| i32::from(coefficients[y][x]) * i32::from(quantization[y][x])));
    let columns = pass(input, CONST_BITS - PASS1_BITS);
    let rows = transpose(pass(transpose(columns), CONST_BITS + PASS1_BITS + 3));
    for (line, values) in out.chunks_mut(stride).zip(rows) {
        line[..8].copy_from_slice(&values.map(|v| (v + 128).clamp(0, 255) as u8));
    }
}

/// Lo mismo cuando solo hay coeficiente continuo: el bloque es de un color liso.
pub(super) fn flat_block(dc: i16, quantization: u16, out: &mut [u8], stride: usize) {
    let value = ((i32::from(dc) * i32::from(quantization)).saturating_add(4) >> 3) + 128;
    for line in out.chunks_mut(stride).take(8) {
        line[..8].fill(value.clamp(0, 255) as u8);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use faro_base::rng::check;

    /// La definición, con coma flotante.
    fn reference(coefficients: &[i16; 64]) -> [f64; 64] {
        let basis = |x: usize, u: usize| {
            let scale = if u == 0 { (1.0f64 / 8.0).sqrt() } else { 0.5 };
            scale * ((2 * x + 1) as f64 * u as f64 * std::f64::consts::PI / 16.0).cos()
        };
        std::array::from_fn(|i| {
            let (y, x) = (i / 8, i % 8);
            let sum: f64 = (0..64).map(|k| f64::from(coefficients[k]) * basis(y, k / 8) * basis(x, k % 8)).sum();
            sum + 128.0
        })
    }

    #[test]
    fn se_parece_a_la_transformada_exacta() {
        check("idct", 200, |rng| {
            let mut coefficients = [0i16; 64];
            for _ in 0..1 + rng.below(20) {
                coefficients[rng.below(64)] = rng.between(-300, 300) as i16;
            }
            let mut out = [0u8; 64];
            block(&coefficients, &[1; 64], &mut out, 8);
            for (got, exact) in out.iter().zip(reference(&coefficients)) {
                assert!((f64::from(*got) - exact.clamp(0.0, 255.0)).abs() < 1.01, "{got} {exact}");
            }
        });
    }

    #[test]
    fn un_bloque_liso_es_igual_por_los_dos_caminos() {
        for dc in (-4096..4096).step_by(7) {
            let mut coefficients = [0; 64];
            coefficients[0] = dc;
            let (mut a, mut b) = ([0; 64], [0; 64]);
            block(&coefficients, &[3; 64], &mut a, 8);
            flat_block(dc, 3, &mut b, 8);
            assert_eq!(a, b, "{dc}");
        }
    }

    #[test]
    fn los_valores_disparatados_no_desbordan() {
        block(&[i16::MIN; 64], &[u16::MAX; 64], &mut [0; 64], 8);
        flat_block(i16::MIN, u16::MAX, &mut [0; 64], 8);
    }
}
