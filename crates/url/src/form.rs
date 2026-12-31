//! `application/x-www-form-urlencoded`: formularios y `URLSearchParams`.

use crate::percent;

/// Separa `a=1&b=2` en pares, con los escapes deshechos.
pub fn parse(input: &str) -> Vec<(String, String)> {
    let decode = |s: &str| percent::decode_lossy(&s.replace('+', " "));
    let pairs = input.split('&').filter(|pair| !pair.is_empty());
    pairs.map(|pair| pair.split_once('=').unwrap_or((pair, ""))).map(|(k, v)| (decode(k), decode(v))).collect()
}

/// Escapa un nombre o un valor.
pub fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c == ' ' { out.push('+') } else { percent::push(&mut out, c, percent::is_form) }
    }
    out
}

/// Une pares en `a=1&b=2`.
pub fn serialize<K: AsRef<str>, V: AsRef<str>>(pairs: impl IntoIterator<Item = (K, V)>) -> String {
    let pairs = pairs.into_iter().map(|(k, v)| format!("{}={}", encode(k.as_ref()), encode(v.as_ref())));
    pairs.collect::<Vec<_>>().join("&")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ida_y_vuelta() {
        let pairs = [("a b", "ñ&="), ("", "x"), ("c", ""), ("*-._~", "'()!")];
        let text = serialize(pairs);
        assert_eq!(text, "a+b=%C3%B1%26%3D&=x&c=&*-._%7E=%27%28%29%21");
        assert_eq!(parse(&text), pairs.map(|(k, v)| (k.to_owned(), v.to_owned())));
        assert_eq!(
            parse("&&a&=b&c=d=e&%zz=%41"),
            [("a", ""), ("", "b"), ("c", "d=e"), ("%zz", "A")].map(|(k, v)| (k.into(), v.into()))
        );
    }
}
