//! Aritmética de naturales de cualquier tamaño: cifras de 64 bits, la menos significativa primero y sin ceros a la
//! izquierda. El cero es la lista vacía.

use std::cmp::Ordering;

use super::transform;

/// Lista de cifras.
pub(crate) type Mag = Vec<u64>;

/// A partir de aquí compensa Karatsuba.
const KARATSUBA: usize = 32;
/// A partir de aquí compensa la transformada de Fourier.
const TRANSFORM: usize = 900;
/// A partir de aquí compensa dividir por mitades (Burnikel y Ziegler).
const RECURSIVE_DIVISION: usize = 64;

pub(crate) fn trim(mut a: Mag) -> Mag {
    while a.last() == Some(&0) {
        a.pop();
    }
    a
}

fn trimmed(a: &[u64]) -> &[u64] {
    &a[..a.iter().rposition(|&d| d != 0).map_or(0, |i| i + 1)]
}

pub(crate) fn cmp(a: &[u64], b: &[u64]) -> Ordering {
    a.len().cmp(&b.len()).then_with(|| a.iter().rev().cmp(b.iter().rev()))
}

/// Número de bits hasta el más alto que vale uno.
pub(crate) fn bit_len(a: &[u64]) -> usize {
    a.last().map_or(0, |top| a.len() * 64 - top.leading_zeros() as usize)
}

/// Suma `b` a `a` desplazado `shift` cifras. `a` tiene que tener sitio para el acarreo.
fn add_into(a: &mut [u64], b: &[u64], shift: usize) {
    let mut carry = false;
    for (x, y) in a[shift..].iter_mut().zip(b.iter().copied().chain(std::iter::repeat(0))).take(b.len()) {
        (*x, carry) = carrying_add(*x, y, carry);
    }
    for x in &mut a[shift + b.len()..] {
        if !carry {
            return;
        }
        (*x, carry) = x.overflowing_add(1);
    }
    debug_assert!(!carry, "la suma no cabe");
}

/// Resta `b` de `a`, que tiene que ser mayor o igual.
fn sub_into(a: &mut [u64], b: &[u64]) {
    let mut borrow = false;
    let (low, high) = a.split_at_mut(b.len());
    for (x, &y) in low.iter_mut().zip(b) {
        let (d, b1) = x.overflowing_sub(y);
        let (d, b2) = d.overflowing_sub(u64::from(borrow));
        *x = d;
        borrow = b1 | b2;
    }
    for x in high {
        if !borrow {
            return;
        }
        (*x, borrow) = x.overflowing_sub(1);
    }
    debug_assert!(!borrow, "la resta sale negativa");
}

fn carrying_add(a: u64, b: u64, carry: bool) -> (u64, bool) {
    let (s, c1) = a.overflowing_add(b);
    let (s, c2) = s.overflowing_add(u64::from(carry));
    (s, c1 | c2)
}

pub(crate) fn add(a: &[u64], b: &[u64]) -> Mag {
    let (long, short) = if a.len() >= b.len() { (a, b) } else { (b, a) };
    let mut out = Vec::with_capacity(long.len() + 1);
    out.extend_from_slice(long);
    out.push(0);
    add_into(&mut out, short, 0);
    trim(out)
}

/// `a - b`, con `a >= b`.
pub(crate) fn sub(a: &[u64], b: &[u64]) -> Mag {
    let mut out = a.to_vec();
    sub_into(&mut out, b);
    trim(out)
}

/// `a * m + extra`
pub(crate) fn mul_small(a: &mut Mag, m: u64, extra: u64) {
    let mut carry = u128::from(extra);
    for d in a.iter_mut() {
        let t = u128::from(*d) * u128::from(m) + carry;
        *d = t as u64;
        carry = t >> 64;
    }
    if carry != 0 {
        a.push(carry as u64);
    }
}

/// Divide en el sitio y devuelve el resto.
pub(crate) fn div_small(a: &mut Mag, d: u64) -> u64 {
    let mut rem = 0;
    for x in a.iter_mut().rev() {
        let t = u128::from(rem) << 64 | u128::from(*x);
        *x = (t / u128::from(d)) as u64;
        rem = (t % u128::from(d)) as u64;
    }
    while a.last() == Some(&0) {
        a.pop();
    }
    rem
}

/// `out += a * b`. `out` tiene sitio de sobra.
fn mul_schoolbook(out: &mut [u64], a: &[u64], b: &[u64]) {
    for (i, &x) in a.iter().enumerate() {
        if x == 0 {
            continue;
        }
        let mut carry = 0_u128;
        let row = &mut out[i..];
        for (o, &y) in row.iter_mut().zip(b) {
            let t = u128::from(x) * u128::from(y) + u128::from(*o) + carry;
            *o = t as u64;
            carry = t >> 64;
        }
        let mut carry = carry as u64;
        for o in &mut row[b.len()..] {
            if carry == 0 {
                break;
            }
            let (s, c) = o.overflowing_add(carry);
            *o = s;
            carry = u64::from(c);
        }
    }
}

pub(crate) fn mul(a: &[u64], b: &[u64]) -> Mag {
    let (long, short) = if a.len() >= b.len() { (a, b) } else { (b, a) };
    let mut out = vec![0; a.len() + b.len()];
    if short.len() < KARATSUBA {
        mul_schoolbook(&mut out, long, short);
        return trim(out);
    }
    // Se trocea el largo en piezas del tamaño del corto, para que Karatsuba parta siempre números parecidos.
    for (i, piece) in long.chunks(short.len()).enumerate() {
        let product = match piece.len() == short.len() {
            true if short.len() >= TRANSFORM => transform::mul(piece, short),
            true => karatsuba(piece, short),
            false => mul(piece, short),
        };
        add_into(&mut out, trimmed(&product), i * short.len());
    }
    trim(out)
}

/// `(x1·B + x0)(y1·B + y0)` con tres productos en vez de cuatro.
fn karatsuba(a: &[u64], b: &[u64]) -> Mag {
    let half = a.len() / 2;
    let (a0, a1) = (trimmed(&a[..half]), &a[half..]);
    let (b0, b1) = (trimmed(&b[..half]), &b[half..]);
    let (low, high) = (mul(a0, b0), mul(trimmed(a1), trimmed(b1)));
    let mut middle = mul(&add(a0, trimmed(a1)), &add(b0, trimmed(b1)));
    sub_into(&mut middle, &low);
    sub_into(&mut middle, &high);
    let mut out = vec![0; a.len() + b.len()];
    add_into(&mut out, &low, 0);
    add_into(&mut out, trimmed(&middle), half);
    add_into(&mut out, &high, 2 * half);
    out
}

pub(crate) fn shl(a: &[u64], bits: usize) -> Mag {
    if a.is_empty() {
        return Vec::new();
    }
    let (words, bits) = (bits / 64, bits % 64);
    let mut out = Vec::with_capacity(a.len() + words + 1);
    out.resize(words, 0);
    if bits == 0 {
        out.extend_from_slice(a);
        return out;
    }
    let mut carry = 0;
    for &d in a {
        out.push(d << bits | carry);
        carry = d >> (64 - bits);
    }
    out.push(carry);
    trim(out)
}

pub(crate) fn shr(a: &[u64], bits: usize) -> Mag {
    let (words, bits) = (bits / 64, bits % 64);
    let Some(a) = a.get(words..) else { return Vec::new() };
    if bits == 0 {
        return a.to_vec();
    }
    let next = a.iter().skip(1).copied().chain(std::iter::once(0));
    trim(a.iter().zip(next).map(|(&d, n)| d >> bits | n << (64 - bits)).collect())
}

/// Cociente y resto. `b` no es cero.
pub(crate) fn div_rem(a: &[u64], b: &[u64]) -> (Mag, Mag) {
    if cmp(a, b) == Ordering::Less {
        return (Vec::new(), a.to_vec());
    }
    if let &[d] = b {
        let mut quotient = a.to_vec();
        let rem = div_small(&mut quotient, d);
        return (quotient, trim(vec![rem]));
    }
    // Con el bit más alto del divisor a uno, cada cifra estimada del cociente falla por dos como mucho.
    let shift = b[b.len() - 1].leading_zeros() as usize;
    let (a, b) = (shl(a, shift), shl(b, shift));
    let (quotient, rem) = if b.len() < RECURSIVE_DIVISION || a.len() - b.len() < RECURSIVE_DIVISION {
        div_knuth(a, &b)
    } else {
        div_by_blocks(&a, &b)
    };
    (quotient, shr(&rem, shift))
}

/// Algoritmo D de Knuth. El bit más alto de `b` vale uno y `b` tiene al menos dos cifras.
fn div_knuth(mut a: Mag, b: &[u64]) -> (Mag, Mag) {
    let n = b.len();
    if a.len() < n {
        return (Vec::new(), a);
    }
    let (top, second) = (u128::from(b[n - 1]), u128::from(b[n - 2]));
    a.push(0);
    let mut quotient = vec![0; a.len() - n];
    for j in (0..quotient.len()).rev() {
        let head = u128::from(a[j + n]) << 64 | u128::from(a[j + n - 1]);
        let (mut q, mut r) = (head / top, head % top);
        while q >> 64 != 0 || q * second > (r << 64 | u128::from(a[j + n - 2])) {
            q -= 1;
            r += top;
            if r >> 64 != 0 {
                break;
            }
        }
        // a[j..=j+n] -= q * b
        let (mut carry, mut borrow) = (0_u128, false);
        for (x, y) in a[j..=j + n].iter_mut().zip(b.iter().copied().chain(std::iter::once(0))) {
            let t = q * u128::from(y) + carry;
            carry = t >> 64;
            let (d, b1) = x.overflowing_sub(t as u64);
            let (d, b2) = d.overflowing_sub(u64::from(borrow));
            *x = d;
            borrow = b1 | b2;
        }
        if borrow {
            q -= 1;
            let mut carry = false;
            for (x, y) in a[j..=j + n].iter_mut().zip(b.iter().copied().chain(std::iter::once(0))) {
                (*x, carry) = carrying_add(*x, y, carry);
            }
        }
        quotient[j] = q as u64;
    }
    a.truncate(n);
    (trim(quotient), trim(a))
}

/// División larga en base `2^(64·n)`, donde `n` son las cifras de `b`.
fn div_by_blocks(a: &[u64], b: &[u64]) -> (Mag, Mag) {
    let n = b.len();
    let mut quotient = vec![0; a.len()];
    let mut rem = Vec::new();
    for (i, block) in a.chunks(n).enumerate().rev() {
        let (q, r) = div_2n_1n(&join(&rem, block, n), b);
        quotient[i * n..i * n + q.len()].copy_from_slice(&q);
        rem = r;
    }
    (trim(quotient), rem)
}

/// `high · 2^(64·n) + low`
fn join(high: &[u64], low: &[u64], n: usize) -> Mag {
    let mut out = low.to_vec();
    if !high.is_empty() {
        out.resize(n, 0);
        out.extend_from_slice(high);
    }
    trim(out)
}

/// Divide un número de `2n` cifras entre uno de `n`, con `a < b · 2^(64·n)`: dos pasos de tres mitades entre dos.
fn div_2n_1n(a: &[u64], b: &[u64]) -> (Mag, Mag) {
    let n = b.len();
    if n < RECURSIVE_DIVISION || a.len() < n + RECURSIVE_DIVISION {
        return div_knuth(a.to_vec(), b);
    }
    if n % 2 == 1 {
        let (q, r) = div_2n_1n(&join(a, &[], 1), &join(b, &[], 1));
        return (q, r.get(1..).unwrap_or_default().to_vec());
    }
    let half = n / 2;
    let part = |from: usize, to: usize| trimmed(&a[from.min(a.len())..to.min(a.len())]);
    let (q1, r) = div_3n_2n(part(n, 2 * n), part(half, n), b, half);
    let (q0, r) = div_3n_2n(&r, part(0, half), b, half);
    (join(&q1, &q0, half), r)
}

fn div_3n_2n(a12: &[u64], a3: &[u64], b: &[u64], n: usize) -> (Mag, Mag) {
    let (b2, b1) = (trimmed(&b[..n]), &b[n..]);
    let high = a12.get(n..).unwrap_or_default();
    let (mut q, r) = if cmp(high, b1) == Ordering::Less {
        div_2n_1n(a12, b1)
    } else {
        // El cociente no cabría en `n` cifras: el mayor que cabe es una cota superior.
        (vec![u64::MAX; n], add(&sub(a12, &join(b1, &[], n)), b1))
    };
    let mut r = join(&r, a3, n);
    let product = mul(&q, b2);
    while cmp(&r, &product) == Ordering::Less {
        r = add(&r, b);
        q = sub(&q, &[1]);
    }
    (q, sub(&r, &product))
}

/// `base^exponent`
pub(crate) fn pow(base: &[u64], mut exponent: u64) -> Mag {
    let mut square = base.to_vec();
    let mut out = vec![1];
    while exponent > 0 {
        if exponent & 1 == 1 {
            out = mul(&out, &square);
        }
        exponent >>= 1;
        if exponent > 0 {
            square = mul(&square, &square);
        }
    }
    out
}

/// Al real más cercano, con los empates hacia el par.
pub(crate) fn to_f64(a: &[u64]) -> f64 {
    let bits = bit_len(a);
    if bits <= 64 {
        return a.first().copied().unwrap_or(0) as f64;
    }
    if bits > 1024 {
        return f64::INFINITY;
    }
    // 64 bits de cabeza, y en el último queda anotado si se ha perdido algo: basta para redondear bien.
    let shift = bits - 64;
    let head = shr(a, shift)[0];
    let lost = a[..shift / 64].iter().any(|&d| d != 0) || a[shift / 64] << (63 - shift % 64) << 1 != 0;
    (head | u64::from(lost)) as f64 * 2_f64.powi(shift as i32)
}

/// La mayor potencia de `radix` que cabe en 64 bits, y su exponente.
pub(super) fn chunk(radix: u32) -> (u64, usize) {
    let (mut power, mut digits) = (u64::from(radix), 1);
    while let Some(next) = power.checked_mul(u64::from(radix)) {
        power = next;
        digits += 1;
    }
    (power, digits)
}

/// Lee cifras ya comprobadas.
pub(crate) fn parse(digits: &[u8], radix: u32) -> Mag {
    let value = |d: u8| u64::from(char::from(d).to_digit(radix).unwrap_or(0));
    if radix.is_power_of_two() {
        // Cada cifra pone sus bits en su sitio, que puede estar entre dos palabras.
        let width = radix.trailing_zeros() as usize;
        let mut out = vec![0; digits.len() * width / 64 + 2];
        for (at, &d) in (0..).step_by(width).zip(digits.iter().rev()) {
            let bits = u128::from(value(d)) << (at % 64);
            out[at / 64] |= bits as u64;
            out[at / 64 + 1] |= (bits >> 64) as u64;
        }
        return trim(out);
    }
    let (power, size) = chunk(radix);
    if digits.len() <= 64 * size {
        let mut out = Vec::new();
        let head = digits.len() % size;
        for piece in std::iter::once(&digits[..head]).chain(digits[head..].chunks(size)) {
            let scale = if piece.len() == size { power } else { u64::from(radix).pow(piece.len() as u32) };
            mul_small(&mut out, scale, piece.iter().fold(0, |n, &d| n * u64::from(radix) + value(d)));
        }
        return trim(out);
    }
    let low = digits.len() / 2;
    let (high_part, low_part) = digits.split_at(digits.len() - low);
    let scale = pow(&[u64::from(radix)], low as u64);
    add(&mul(&parse(high_part, radix), &scale), &parse(low_part, radix))
}

/// Cifras en la base pedida, sin ceros a la izquierda. El cero da la cadena vacía.
pub(crate) fn to_digits(a: &[u64], radix: u32) -> String {
    if radix.is_power_of_two() {
        let width = radix.trailing_zeros() as usize;
        let word = |i: usize| u128::from(a.get(i).copied().unwrap_or(0));
        let digit = |at: usize| (word(at / 64) | word(at / 64 + 1) << 64) >> (at % 64) & u128::from(radix - 1);
        let digits = (0..bit_len(a).div_ceil(width)).rev().map(|i| digit(i * width) as u32);
        return digits.map(|digit| char::from_digit(digit, radix).unwrap_or('0')).collect();
    }
    let (power, size) = chunk(radix);
    // Potencias `power^(2^i)`, hasta pasar de la raíz cuadrada de `a`.
    let mut powers: Vec<Mag> = vec![vec![power]];
    while powers[powers.len() - 1].len() * 2 <= a.len() && a.len() > 16 {
        let last = &powers[powers.len() - 1];
        powers.push(mul(last, last));
    }
    let mut out = String::new();
    write_digits(&mut out, a, radix, size, &powers, 0);
    out
}

/// Escribe `a` con ceros a la izquierda hasta ocupar `width` cifras.
fn write_digits(out: &mut String, a: &[u64], radix: u32, size: usize, powers: &[Mag], width: usize) {
    if a.len() > 16
        && let Some(i) = powers.iter().rposition(|p| cmp(p, a) == Ordering::Less)
        && powers[i].len() * 4 > a.len()
    {
        let (high, low) = div_rem(a, &powers[i]);
        let low_width = size << i;
        write_digits(out, &high, radix, size, powers, width.saturating_sub(low_width));
        write_digits(out, &low, radix, size, &powers[..i], low_width);
        return;
    }
    let mut rest = a.to_vec();
    let mut reversed = Vec::new();
    while !rest.is_empty() {
        let mut piece = div_small(&mut rest, powers[0][0]);
        for _ in 0..size {
            if rest.is_empty() && piece == 0 {
                break;
            }
            reversed.push(char::from_digit((piece % u64::from(radix)) as u32, radix).unwrap_or('0'));
            piece /= u64::from(radix);
        }
    }
    out.extend(std::iter::repeat_n('0', width.saturating_sub(reversed.len())));
    out.extend(reversed.iter().rev());
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Random(u64);

    impl Random {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            self.0 ^ self.0 >> 29
        }

        /// Con cifras extremas de vez en cuando, que son las que hacen fallar los acarreos y las estimaciones.
        fn mag(&mut self, max: u64) -> Mag {
            let len = self.next() % max;
            trim(
                (0..len)
                    .map(|_| match self.next() % 5 {
                        0 => 0,
                        1 => u64::MAX,
                        2 => 1 << 63,
                        _ => self.next(),
                    })
                    .collect(),
            )
        }
    }

    #[test]
    fn la_division_deshace_el_producto() {
        let mut random = Random(1);
        for size in [3, 8, 80, 300] {
            for _ in 0..(6000 / size) {
                let (a, b) = (random.mag(size * 2), random.mag(size));
                if b.is_empty() {
                    continue;
                }
                let (q, r) = div_rem(&a, &b);
                assert_eq!(cmp(&r, &b), Ordering::Less, "resto demasiado grande");
                assert_eq!(add(&mul(&q, &b), &r), a);
            }
        }
    }

    #[test]
    fn karatsuba_coincide_con_el_producto_escolar() {
        let mut random = Random(2);
        for _ in 0..200 {
            let (a, b) = (random.mag(200), random.mag(120));
            let mut plain = vec![0; a.len() + b.len()];
            mul_schoolbook(&mut plain, &a, &b);
            assert_eq!(mul(&a, &b), trim(plain));
        }
    }

    #[test]
    fn la_transformada_coincide_con_karatsuba() {
        let mut random = Random(4);
        for size in [1, 40, 200, 900] {
            let (a, b) = (random.mag(size), random.mag(size * 2));
            assert_eq!(transform::mul(&a, &b), mul(&a, &b), "{size}");
            assert_eq!(transform::mul(&b, &b), mul(&b, &b), "{size}");
        }
    }

    #[test]
    fn texto_ida_y_vuelta_en_todas_las_bases() {
        let mut random = Random(3);
        for i in 0..400 {
            let a = random.mag(if i % 40 == 0 { 600 } else { 40 });
            let radix = 2 + (i % 35);
            let text = to_digits(&a, radix);
            assert!(!text.starts_with('0'));
            assert_eq!(parse(text.as_bytes(), radix), a, "base {radix}");
        }
        assert_eq!(to_digits(&pow(&[10], 40), 10), format!("1{}", "0".repeat(40)));
        assert_eq!(to_digits(&pow(&[10], 5000), 10), format!("1{}", "0".repeat(5000)));
    }

    #[test]
    fn a_real_redondea_al_par() {
        for (text, expected) in [
            ("9007199254740993", 9_007_199_254_740_992.0),
            ("9007199254740995", 9_007_199_254_740_996.0),
            ("36893488147419107329", 36_893_488_147_419_107_329.0),
            ("340282366920938463463374607431768211455", 340_282_366_920_938_463_463_374_607_431_768_211_455.0),
        ] {
            assert_eq!(to_f64(&parse(text.as_bytes(), 10)), expected, "{text}");
        }
        // Justo por encima de la mitad, y la diferencia está en el último bit.
        let half = add(&shl(&[(1 << 53) + 1], 200), &[1]);
        assert_eq!(to_f64(&half), ((1_u64 << 53) + 2) as f64 * 2_f64.powi(200));
        assert_eq!(to_f64(&shl(&[1], 1024)), f64::INFINITY);
        // `2^1024 - 2^970` ya redondea a infinito; una unidad menos, no.
        let edge = shl(&[(1 << 54) - 1], 970);
        assert_eq!(to_f64(&edge), f64::INFINITY);
        assert_eq!(to_f64(&sub(&edge, &[1])), f64::MAX);
    }

    #[test]
    fn desplazamientos() {
        let mut random = Random(4);
        for _ in 0..500 {
            let a = random.mag(10);
            let n = (random.next() % 300) as usize;
            assert_eq!(shr(&shl(&a, n), n), a);
            assert_eq!(shl(&a, n), mul(&a, &pow(&[2], n as u64)));
        }
    }
}
