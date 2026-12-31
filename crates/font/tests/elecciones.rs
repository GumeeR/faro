//! Qué fuente elige cada petición, frente a la que elige Chromium con las mismas fuentes instaladas.
//!
//! Los datos los genera `herramientas/fuentes_elecciones.mjs`.

mod comun;

use std::collections::BTreeSet;

use comun::{data, families, font_name, system_fonts};
use faro_base::Json;
use faro_font::{Direction, FontRequest, Slope};

/// Casos que no dan lo mismo y por qué. Cada uno es un trozo de su descripción y otro que va detrás.
const KNOWN: &[(&str, &str, &str)] = &[
    (
        "'Sukhumvit Set' [] 100 ",
        "",
        "CoreText no trata su letra Thin como más fina que la Light, y en la fuente no hay nada que lo diga",
    ),
    ("'Sukhumvit Set' [] 200 ", "", "lo mismo"),
    ("'苹方-简'", "", "PingFang no está en la carpeta de fuentes corrientes y macOS no atiende a su nombre chino"),
    (
        "'Apple SD 산돌고딕 Neo'",
        "",
        "Chromium reconoce el nombre coreano pero luego no encuentra la fuente y pone Times New Roman",
    ),
    ("'Skia' ", " 50% ", "sus ejes no van en tanto por ciento, y Chromium elige una variante con otro peso"),
    ("'Skia' ", " 62.5% ", "lo mismo"),
    ("'Skia' ", " 75% ", "lo mismo"),
    ("'Skia' ", " 87.5% ", "lo mismo"),
    (
        "'Apple Chancery' ",
        "क",
        "para sustituir a una fuente caligráfica, CoreText desempata de otra manera entre las que valen",
    ),
    ("'Apple Chancery' ", "漢", "lo mismo, y con los pesos más negros"),
    ("'Apple Chancery' ", "ᠠ", "lo mismo"),
    ("'Apple Chancery' ", "ꀀ", "lo mismo"),
    ("'Apple Chancery' ", "Italic 100% \"ა", "Helvetica fina y cursiva: CoreText se queda con la recta y la inclina"),
    ("'Hiragino Mincho ProN' ", "Italic 100% \"ა", "lo mismo"),
];

fn is_case(line: &str, (start, rest, _): &(&str, &str, &str)) -> bool {
    line.strip_prefix(start).is_some_and(|line| line.contains(rest))
}

#[test]
fn elecciones() {
    let Some(fonts) = system_fonts() else { return };
    let json = data("chromium-elecciones.json");
    let names: Vec<BTreeSet<String>> = json
        .get("fuentes")
        .and_then(Json::as_array)
        .expect("lista de fuentes")
        .iter()
        .map(|name| name.as_str().expect("nombre").split(',').map(font_name).collect())
        .collect();
    let (mut total, mut failures) = (0, Vec::new());
    for row in json.get("casos").and_then(Json::as_array).expect("lista de casos") {
        let row = row.as_array().expect("fila");
        let [list, language, text] = [0, 1, 3].map(|i| row[i].as_str().expect("texto"));
        let answers = row[4].as_array().expect("respuestas");
        for (i, answer) in answers.iter().enumerate() {
            let (weight, slope) = if answers.len() == 1 {
                (400.0, Slope::Normal)
            } else {
                ((i % 9 + 1) as f32 * 100.0, if i < 9 { Slope::Normal } else { Slope::Italic })
            };
            let request = FontRequest {
                families: families(list).into(),
                size: 16.0,
                weight,
                slope,
                stretch: row[2].as_f64().expect("anchura") as f32,
                language: Some(language).filter(|language| !language.is_empty()).map(Into::into),
                ..FontRequest::default()
            };
            let runs = fonts.shape(&request, text, 0..text.len(), Direction::LeftToRight);
            let used: BTreeSet<String> = runs.iter().map(|run| font_name(run.font.name())).collect();
            let expected = &names[answer.as_f64().expect("número") as usize];
            total += 1;
            if used != *expected {
                failures.push(format!(
                    "{list} [{language}] {weight} {slope:?} {}% {text:?}: {used:?}, Chromium {expected:?}",
                    request.stretch
                ));
            }
        }
    }
    let is_known = |line: &&String| KNOWN.iter().any(|known| is_case(line, known));
    let unexpected: Vec<&String> = failures.iter().filter(|line| !is_known(line)).collect();
    for known in KNOWN {
        assert!(
            failures.iter().any(|line| is_case(line, known)),
            "ya sale bien, hay que quitarlo de la lista: {known:?}"
        );
    }
    println!("{total} casos, {} distintos y ya conocidos", failures.len() - unexpected.len());
    assert!(unexpected.is_empty(), "{} de {total} mal:\n{unexpected:#?}", unexpected.len());
}
