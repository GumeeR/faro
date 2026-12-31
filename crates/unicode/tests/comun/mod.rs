//! Leer los datos de referencia y contar los fallos.
#![allow(dead_code)]

use faro_base::Json;

/// Las filas de un archivo de datos.
pub fn rows(text: &str) -> Vec<Vec<Json>> {
    let json = Json::parse(text).unwrap();
    json.as_array().unwrap().iter().map(|row| row.as_array().unwrap().to_vec()).collect()
}

pub fn text(json: &Json) -> &str {
    json.as_str().unwrap()
}

pub fn number(json: &Json) -> u32 {
    json.as_f64().unwrap() as u32
}

/// Posiciones en unidades UTF-16, que es como las da JavaScript.
pub fn positions(json: &Json) -> Vec<usize> {
    json.as_array().unwrap().iter().map(|n| n.as_f64().unwrap() as usize).collect()
}

/// Pasa posiciones en bytes a posiciones en UTF-16.
pub fn to_utf16(text: &str, at: impl IntoIterator<Item = usize>) -> Vec<usize> {
    at.into_iter().map(|at| text[..at].encode_utf16().count()).collect()
}

/// Falla si hay casos distintos, y enseña los primeros.
#[derive(Default)]
pub struct Tally {
    total: usize,
    wrong: Vec<String>,
}

impl Tally {
    pub fn check<T: PartialEq + std::fmt::Debug>(&mut self, input: impl FnOnce() -> String, got: T, want: T) {
        self.total += 1;
        if got != want {
            self.wrong.push(format!("{}\n  esperado {want:?}\n  obtenido {got:?}", input()));
        }
    }

    #[track_caller]
    pub fn finish(self, what: &str) {
        let shown = self.wrong.iter().take(25).cloned().collect::<Vec<_>>().join("\n");
        assert!(self.wrong.is_empty(), "{what}: fallan {} de {}\n{shown}", self.wrong.len(), self.total);
        println!("{what}: {} casos", self.total);
    }
}
