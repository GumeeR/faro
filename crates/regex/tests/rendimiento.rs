//! Cuánto cuestan las búsquedas corrientes, y que las que deben ser rápidas o caber en memoria lo sean.
//!
//!     cargo test --release -p faro-regex --test rendimiento -- --ignored --nocapture

use std::time::Instant;

use faro_regex::{Flags, MatchError, Regex, Searcher};

fn compile(pattern: &str, flags: &str) -> Regex {
    Regex::from_str(pattern, Flags::parse(flags).unwrap()).unwrap()
}

/// Todas las coincidencias, avanzando como `matchAll`.
fn count(regex: &Regex, text: &[u8]) -> usize {
    let mut searcher = Searcher::default();
    let (mut from, mut found) = (0, 0);
    while let Some(m) = searcher.find(regex, text, from).unwrap() {
        found += 1;
        from = m.range().end + usize::from(m.range().is_empty());
    }
    found
}

#[test]
#[ignore = "mide tiempos"]
fn tiempos() {
    let line = r#"<li class="item active" data-id="4821"><a href="https://ejemplo.com/ruta/2024-05-17?x=1&y=2">El veloz zorro</a>  foo@bar.com</li>"#;
    let text = (line.to_owned() + "\n").repeat(8000);
    println!("texto: {} KB", text.len() / 1000);
    for (pattern, flags) in [
        ("zzz", ""),
        ("href", ""),
        ("[a-z]+", ""),
        (r"\w+", ""),
        (r"\s+", ""),
        ("<[^>]+>", ""),
        (r#"([\w-]+)="([^"]*)""#, ""),
        (r"(\d{4})-(\d\d)-(\d\d)", ""),
        (r"[\w.]+@[\w.]+\.\w+", ""),
        ("foo|bar|zorro", ""),
        ("ZORRO", "i"),
        (r"<(\w+)[^>]*>(.*?)</\1>", ""),
        ("^.*$", "m"),
        ("(?:[a-z]|[0-9])+x", ""),
        (r"\p{L}+", "u"),
        (r"(?<=id=.)\d+", ""),
    ] {
        let regex = compile(pattern, flags);
        let start = Instant::now();
        let found = count(&regex, text.as_bytes());
        let time = start.elapsed();
        println!("{:>8.2} ms {:>7} /{pattern}/{flags}", time.as_secs_f64() * 1e3, found);
    }
    let trim = compile(r"^\s+|\s+$", "g");
    let start = Instant::now();
    let found: usize = (0..100_000).map(|_| count(&trim, b"  hola mundo  ")).sum();
    println!("{:>8.2} ns por recorte ({found})", start.elapsed().as_secs_f64() * 1e9 / 1e5);
    let start = Instant::now();
    (0..10_000).for_each(|_| _ = compile(r"^(?:([a-z]+):)?//([^/?#]*)([^?#]*)(\?[^#]*)?(#.*)?$", "i"));
    println!("{:>8.2} us por compilación", start.elapsed().as_secs_f64() * 1e6 / 1e4);
}

/// Con textos de varios megas, ni se agota la pila ni la memoria, y si no cabe lo dice.
#[test]
fn textos_enormes() {
    let text = vec![b'a'; 4_000_000];
    for (pattern, end) in
        [("a*", 4_000_000), ("(?:a|b)*", 4_000_000), (".*?$", 4_000_000), ("[^]*a", 4_000_000), ("(?:aa)*", 4_000_000)]
    {
        let mut searcher = Searcher::default();
        match searcher.find(&compile(pattern, ""), text.as_slice(), 0) {
            Ok(found) => assert_eq!(found.unwrap().range(), 0..end, "{pattern}"),
            Err(error) => assert_eq!(error, MatchError::TooManyAlternatives, "{pattern}"),
        }
    }
    let too_many = compile("(?:(a)|b(c))*", "").find(text.as_slice(), 0);
    assert_eq!(too_many, Err(MatchError::TooManyAlternatives));
}

/// Con un máximo de pasos se sale enseguida de los patrones que no acabarían nunca.
#[test]
fn patrones_catastroficos() {
    let text = "a".repeat(60) + "!";
    for pattern in [
        "(a+)+$",
        "(a|aa)+$",
        "(a*)*b",
        "(?:a?){60}a{60}b",
        "(.*)(.*)(.*)(.*)(.*)(.*)(.*)(.*)(.*)x",
        "(?=(a+)+$)",
        "(a+)+\\1b",
        "(?:){4000000000}a$",
    ] {
        let result = Searcher::with_step_limit(1_000_000).find(&compile(pattern, ""), text.as_bytes(), 0);
        assert!(matches!(result, Err(MatchError::StepLimit) | Ok(None)), "{pattern}: {result:?}");
    }
}

/// Patrones retorcidos: tienen que compilar o dar un error, sin colgarse ni agotar la pila.
#[test]
fn patrones_enormes() {
    let nested = |depth: usize, open: &str, close: &str| open.repeat(depth) + "a" + &close.repeat(depth);
    for (pattern, flags) in [
        (nested(900, "(", ")"), ""),
        (nested(900, "(?:", ")*"), ""),
        (nested(900, "(?=", ")"), ""),
        (nested(900, "(?:a|", ")+"), ""),
        (nested(200, "[", "]"), "v"),
        ("a|".repeat(20_000), ""),
        ("(a)".repeat(20_000), ""),
        ("[a-zé]".repeat(20_000), "i"),
        ("a{1000}".repeat(1000), ""),
        ("(?:".to_owned() + &"(?:a{99}){99}".repeat(500) + "){99}", ""),
    ] {
        let regex = compile(&pattern, flags);
        let result = Searcher::with_step_limit(1_000_000).find(&regex, "aaaa".as_bytes(), 0);
        assert!(matches!(result, Ok(_) | Err(MatchError::StepLimit)), "{} {result:?}", &pattern[..20]);
    }
    for (pattern, flags) in
        [(nested(100_000, "(", ")"), ""), (nested(100_000, "[", "]"), "v"), ("(a)".repeat(40_000), "")]
    {
        assert!(Regex::from_str(&pattern, Flags::parse(flags).unwrap()).is_err());
    }
}
