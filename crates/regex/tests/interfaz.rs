//! Lo que ve quien usa la crate, fuera de los resultados que ya se comparan con Node.

use faro_regex::{Flags, Regex, Searcher};

fn compile(pattern: &str, flags: &str) -> Regex {
    Regex::from_str(pattern, Flags::parse(flags).unwrap()).unwrap()
}

#[test]
fn grupos_por_nombre() {
    let date = compile(r"(?<y>\d{4})-(?<m>\d\d)|(?<m>\d\d)\/(?<y>\d{4})(?<z>!)?", "");
    assert_eq!(date.group_names().collect::<Vec<_>>(), ["y", "m", "z"], "en el orden en que se abren");
    assert_eq!(date.group_count(), 5);
    let found = date.find(b"el 03/2025".as_slice(), 0).unwrap().unwrap();
    assert_eq!((found.named("m"), found.named("y")), (Some(3..5), Some(6..10)));
    assert_eq!((found.named("z"), found.named("otro"), found.group(9)), (None, None, None));
    assert_eq!(found.groups().len(), 6);
    let nested = compile("(?<b>(?<a>x))", "");
    assert_eq!(nested.group_names().collect::<Vec<_>>(), ["b", "a"]);
}

#[test]
fn desde_una_posicion() {
    let text = "a😀b".encode_utf16().collect::<Vec<_>>();
    let mut searcher = Searcher::default();
    let mut find = |pattern, flags, from| {
        searcher.find(&compile(pattern, flags), text.as_slice(), from).unwrap().map(|found| found.range())
    };
    assert_eq!(find("b", "y", 0), None);
    assert_eq!(find("b", "y", 3), Some(3..4));
    assert_eq!(find(".", "u", 2), Some(1..3), "en medio de una pareja se empieza por ella");
    assert_eq!(find(".", "", 2), Some(2..3));
    assert_eq!(find("", "", 4), Some(4..4));
    assert_eq!(find("", "", 5), None);
    assert_eq!(find("^a", "", 1), None);
}

#[test]
fn errores_y_marcas() {
    let error = Regex::from_str("[b-a]", Flags::parse("iu").unwrap()).unwrap_err();
    assert_eq!(error.reason(), "Range out of order in character class");
    assert_eq!(error.to_string(), "Invalid regular expression: /[b-a]/iu: Range out of order in character class");
    assert_eq!(Flags::parse("yvsmigd").unwrap().to_string(), "dgimsvy");
    for wrong in ["a", "ii", "uv", "G", " "] {
        assert_eq!(Flags::parse(wrong), None, "{wrong}");
    }
    assert!(compile("a", "gy").flags().sticky);
}
