//! Punycode (RFC 3492): cómo viajan `ñ` o `中` en un nombre de dominio, que solo admite ASCII.
//!
//! Las letras ASCII van delante y, tras un guion, una lista de «sáltate tantos huecos e inserta el siguiente carácter»,
//! escrita con cifras de longitud variable cuyos umbrales se van adaptando a lo que ya ha salido.

const BASE: u32 = 36;
const T_MIN: u32 = 1;
const T_MAX: u32 = 26;

fn adapt(delta: u32, points: u32, first: bool) -> u32 {
    let mut delta = if first { delta / 700 } else { delta / 2 };
    delta += delta / points;
    let mut k = 0;
    while delta > (BASE - T_MIN) * T_MAX / 2 {
        delta /= BASE - T_MIN;
        k += BASE;
    }
    k + (BASE - T_MIN + 1) * delta / (delta + 38)
}

fn threshold(k: u32, bias: u32) -> u32 {
    (k.saturating_sub(bias)).clamp(T_MIN, T_MAX)
}

/// Codifica una etiqueta, sin el prefijo `xn--`. `None` si es demasiado larga.
pub(crate) fn encode(label: &str) -> Option<String> {
    let mut out: String = label.chars().filter(char::is_ascii).collect();
    let basic = out.len() as u32;
    let total = label.chars().count() as u32;
    if basic > 0 {
        out.push('-');
    }
    let (mut n, mut delta, mut bias, mut handled) = (128u32, 0u32, 72u32, basic);
    while handled < total {
        let next = label.chars().map(u32::from).filter(|&c| c >= n).min()?;
        delta = delta.checked_add((next - n).checked_mul(handled + 1)?)?;
        n = next;
        for c in label.chars().map(u32::from) {
            if c < n {
                delta = delta.checked_add(1)?;
            }
            if c == n {
                let (mut q, mut k) = (delta, BASE);
                loop {
                    let t = threshold(k, bias);
                    if q < t {
                        break;
                    }
                    out.push(char::from_digit(t + (q - t) % (BASE - t), BASE).map(shift)?);
                    q = (q - t) / (BASE - t);
                    k += BASE;
                }
                out.push(char::from_digit(q, BASE).map(shift)?);
                bias = adapt(delta, handled + 1, handled == basic);
                delta = 0;
                handled += 1;
            }
        }
        delta += 1;
        n += 1;
    }
    Some(out)
}

/// `from_digit` cuenta 0-9a-z y Punycode a-z0-9.
fn shift(c: char) -> char {
    match c {
        '0'..='9' => (b'a' + (c as u8 - b'0')) as char,
        'a'..='p' => (c as u8 + 10) as char,
        _ => (b'0' + (c as u8 - b'q')) as char,
    }
}

/// Decodifica una etiqueta sin el prefijo `xn--`.
pub(crate) fn decode(label: &str) -> Option<String> {
    let (basic, rest) = label.rsplit_once('-').unwrap_or(("", label));
    let mut out: Vec<char> = basic.chars().collect();
    let (mut n, mut i, mut bias) = (128u32, 0u32, 72u32);
    let mut digits = rest.bytes().peekable();
    while digits.peek().is_some() {
        let (start, mut weight, mut k) = (i, 1u32, BASE);
        loop {
            let digit = match digits.next()? {
                b @ b'a'..=b'z' => u32::from(b - b'a'),
                b @ b'A'..=b'Z' => u32::from(b - b'A'),
                b @ b'0'..=b'9' => u32::from(b - b'0') + 26,
                _ => return None,
            };
            i = i.checked_add(digit.checked_mul(weight)?)?;
            let t = threshold(k, bias);
            if digit < t {
                break;
            }
            weight = weight.checked_mul(BASE - t)?;
            k += BASE;
        }
        let len = out.len() as u32 + 1;
        bias = adapt(i - start, len, start == 0);
        n = n.checked_add(i / len)?;
        i %= len;
        out.insert(i as usize, char::from_u32(n)?);
        i += 1;
    }
    Some(out.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ejemplos_conocidos() {
        for (text, code) in [
            ("ñandú", "and-6ma2c"),
            ("münchen", "mnchen-3ya"),
            ("bücher", "bcher-kva"),
            ("中国", "fiqs8s"),
            ("他们为什么不说中文", "ihqwcrb4cv8a8dqg056pqjye"),
            ("почемужеонинеговорятпорусски", "b1abfaaepdrnnbgefbadotcwatmq2g4l"),
            ("☃", "n3h"),
        ] {
            assert_eq!(encode(text).as_deref(), Some(code), "{text}");
            assert_eq!(decode(code).as_deref(), Some(text), "{code}");
        }
    }

    #[test]
    fn ida_y_vuelta_y_basura() {
        faro_base::rng::check("punycode", 2000, |rng| {
            let n = rng.below(12);
            let pool = ['a', 'z', '0', '9', '-', 'ñ', 'é', '中', '😀', 'я', '\u{10ffff}'];
            let text: String = (0..n).map(|_| *rng.pick(&pool)).collect();
            let code = encode(&text).unwrap();
            assert!(code.is_ascii());
            if !text.is_ascii() {
                assert_eq!(decode(&code).unwrap(), text);
            }
            let junk: String = (0..n).map(|_| rng.below(128) as u8 as char).collect();
            let _ = decode(&junk);
        });
    }
}
