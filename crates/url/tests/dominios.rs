//! Nombres de servidor en todas las escrituras contra Chromium (`herramientas/unicode_dominios.mjs` genera los datos).

use faro_base::Json;
use faro_url::Url;

#[test]
fn nombres_internacionales() {
    let cases = Json::parse(include_str!("datos/dominios.json")).unwrap();
    let cases = cases.as_array().unwrap();
    let mut wrong = Vec::new();
    for case in cases {
        let case = case.as_array().unwrap();
        let (host, want) = (case[0].as_str().unwrap(), case[1].as_str().map(str::to_owned));
        let got = Url::parse(&format!("http://{host}/")).ok().map(|url| url.host_str());
        if got.as_deref() != want.as_deref() {
            wrong.push(format!("{host:?} {}\n  esperado {want:?}\n  obtenido {got:?}", host.escape_unicode()));
        }
    }
    let shown = wrong.iter().take(25).cloned().collect::<Vec<_>>().join("\n");
    assert!(wrong.is_empty(), "fallan {} de {}\n{shown}", wrong.len(), cases.len());
}

/// Pasar a Punycode cuesta el cuadrado de la longitud: una dirección de un megabyte colgaría la página. Los topes son los de Node.
#[test]
fn nombres_interminables() {
    let is_valid = |host: String| Url::parse(&format!("http://{host}/")).is_ok();
    for (piece, end, longest) in [("ñ", ".es", 8190), ("漢", ".es", 5460), ("ñ.", "es", 5460), ("a", "ñ.es", 16379)]
    {
        assert!(is_valid(piece.repeat(longest) + end), "{piece}");
        assert!(!is_valid(piece.repeat(longest + 1) + end), "{piece}");
    }
    let start = std::time::Instant::now();
    assert!(!is_valid((0x4e00..0x9f00).cycle().take(500_000).filter_map(char::from_u32).collect()));
    assert!(is_valid("a".repeat(1_000_000)), "lo que ya es ASCII no hay que traducirlo");
    assert!(start.elapsed() < std::time::Duration::from_secs(2), "{:?}", start.elapsed());
}

/// Letras sueltas en las que Faro iba a un servidor distinto del de los demás navegadores, o a uno que ellos no admiten. Salieron de comparar
/// con Node todos los caracteres de Unicode, uno a uno, y ciento veinte mil etiquetas al azar.
#[test]
fn letras_que_llevaban_a_otro_sitio() {
    let host = |text: &str| Url::parse(&format!("http://a{text}b.es/")).ok().map(|url| url.host_str());
    // No se ven: rellenos del coreano y vocales mudas del jemer.
    for hidden in ["\u{115f}", "\u{1160}", "\u{3164}", "\u{ffa0}", "\u{17b4}", "\u{17b5}"] {
        assert_eq!(host(hidden).as_deref(), Some("ab.es"), "{}", hidden.escape_unicode());
    }
    // Se igualan a otra letra: iota suscrita, sigma lunar, cirílico antiguo y cheroqui.
    for (written, same) in
        [("\u{345}", "ι"), ("ᾳ", "αι"), ("ᾼ", "αι"), ("ϲ", "σ"), ("ᲀ", "в"), ("ꭰ", "Ꭰ"), ("\u{345}\u{329}", "ι\u{329}")]
    {
        assert_eq!(host(written), host(same), "{written}");
        assert!(host(same).is_some());
    }
    assert_eq!(host("Ꭰ").as_deref(), Some("xn--ab-y8l.es"));
    assert_ne!(host("ς"), host("σ"));
    // Un punto que no separa, y lo que sale de unos bytes que no son UTF-8.
    for wrong in ["︒", "\u{fffd}", "%80", "\u{fffc}", "⿰"] {
        assert_eq!(host(wrong), None, "{wrong}");
    }
    for dot in ["。", "．", "｡"] {
        assert_eq!(host(dot).as_deref(), Some("a.b.es"), "{dot}");
    }
}
