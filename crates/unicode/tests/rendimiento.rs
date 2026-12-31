//! Cuánto cuesta cada cosa.
//!
//!     cargo test --release -p faro-unicode --test rendimiento -- --ignored --nocapture

use std::hint::black_box;
use std::time::Instant;

use faro_unicode::*;

#[test]
#[ignore = "mide tiempos"]
fn tiempos() {
    let latin = "El veloz murciélago hindú comía feliz cardillo y kiwi (2024). ".repeat(2000);
    let mixed = "Hola мир 漢字かな العربية ١٢٣ 👨‍👩‍👧 e\u{301} — «fin». ".repeat(2000);
    for (name, text) in [("latino", &latin), ("mezclado", &mixed)] {
        let count = text.chars().count();
        let show = |what: &str, run: &dyn Fn()| {
            run();
            let start = Instant::now();
            run();
            println!("{:>7.2} ns por carácter  {what} ({name})", start.elapsed().as_secs_f64() * 1e9 / count as f64);
        };
        show("general_category", &|| text.chars().for_each(|c| _ = black_box(general_category(c))));
        show("script", &|| text.chars().for_each(|c| _ = black_box(script(c))));
        show("bidi_class", &|| text.chars().for_each(|c| _ = black_box(bidi_class(c))));
        show("is_id_continue", &|| text.chars().for_each(|c| _ = black_box(is_id_continue(c))));
        show("graphemes", &|| _ = black_box(graphemes(text).count()));
        show("words", &|| _ = black_box(words(text).count()));
        show("line_breaks", &|| _ = black_box(line_breaks(text, &[])));
        show("bidi_levels", &|| _ = black_box(bidi_levels(text, BaseDirection::Auto)));
        show("nfc", &|| _ = black_box(nfc(text)));
        show("nfkd", &|| _ = black_box(nfkd(text)));
        show("uppercase", &|| _ = black_box(uppercase(text, CaseLanguage::Other)));
    }
}
