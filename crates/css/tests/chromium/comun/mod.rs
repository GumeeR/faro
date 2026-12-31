//! Lo que comparten las pruebas contra datos de referencia.

pub mod arbol;
pub mod pagina;

use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::Path;

/// Lee un archivo de `tests/datos`.
pub fn read(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/datos").join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// Una fila separada por tabuladores, con los escapes deshechos.
pub fn fields(line: &str) -> Vec<String> {
    line.split('\t').map(unescape).collect()
}

fn unescape(field: &str) -> String {
    let mut out = String::with_capacity(field.len());
    let mut chars = field.chars();
    while let Some(c) = chars.next() {
        out.push(match c {
            '\\' => match chars.next() {
                Some('t') => '\t',
                Some('n') => '\n',
                other => other.unwrap_or('\\'),
            },
            c => c,
        });
    }
    out
}

/// Diferencias aceptadas de un banco de casos: una por línea, `clave<TAB>motivo`. `#` empieza un comentario, y un `*` en el
/// valor (`propiedad<TAB>*`) o en la propiedad (`*<TAB>valor`) vale por todos.
pub struct Known {
    file: String,
    entries: BTreeMap<String, bool>,
}

impl Known {
    /// Ninguna.
    pub fn none() -> Known {
        Known { file: String::new(), entries: BTreeMap::new() }
    }

    pub fn load(file: &str) -> Known {
        let text = read(file);
        let keys = text.lines().filter(|l| !l.is_empty() && !l.starts_with('#')).map(|line| {
            let (key, reason) = line.rsplit_once('\t').unwrap_or_else(|| panic!("{file}: falta el motivo: {line}"));
            assert!(!reason.trim().is_empty(), "{file}: falta el motivo: {line}");
            (key.to_owned(), false)
        });
        Known { file: file.to_owned(), entries: keys.collect() }
    }

    /// Verdadero si esa diferencia está apuntada.
    fn contains(&mut self, key: &str) -> bool {
        let (property, value) = key.split_once('\t').unwrap_or((key, ""));
        [key.to_owned(), format!("{property}\t*"), format!("*\t{value}")]
            .iter()
            .any(|key| self.entries.get_mut(key).map(|used| *used = true).is_some())
    }
}

/// Las palabras y los números de un texto, por separado. De `10px` salen un 10 y un `px`.
fn split(text: &str) -> (Vec<&str>, Vec<f64>) {
    let (mut words, mut numbers) = (Vec::new(), Vec::new());
    for word in text.split([' ', ',', '(', ')']) {
        let starts_number = word.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '.' | '-' | '+'));
        let prefix =
            |end: &usize| word.get(..*end).and_then(|digits| digits.parse::<f64>().ok()).map(|number| (number, *end));
        let (number, end) = (1..=word.len()).rev().filter(|_| starts_number).find_map(|end| prefix(&end)).unzip();
        numbers.extend(number);
        words.push(&word[end.unwrap_or(0)..]);
    }
    (words, numbers)
}

/// Verdadero si los dos textos solo se distinguen en números, y según `close` son el mismo.
pub fn differs_only_in(own: &str, expected: &str, close: impl Fn(f64, f64) -> bool) -> bool {
    let ((own_words, own_numbers), (words, numbers)) = (split(own), split(expected));
    own_words == words
        && own_numbers.len() == numbers.len()
        && own_numbers.iter().zip(&numbers).all(|(a, b)| close(*a, *b))
}

/// Verdadero si los dos textos son iguales, sin contar que en los colores modernos la última cifra depende de la precisión con la que se
/// convierte entre espacios.
pub fn is_close(own: &str, expected: &str) -> bool {
    let is_color = expected.contains("color(") || expected.contains("lab(") || expected.contains("lch(");
    own == expected || is_color && differs_only_in(own, expected, |a, b| (a - b).abs() <= 3e-4_f64.max(b.abs() * 4e-4))
}

/// Resultado de comparar muchos casos.
pub struct Report {
    known: Known,
    total: usize,
    accepted: usize,
    failures: Vec<(String, String)>,
}

impl Report {
    pub fn new(known: Known) -> Report {
        Report { known, total: 0, accepted: 0, failures: Vec::new() }
    }

    /// Apunta un caso: `difference` es `None` si coincide y, si no, qué se esperaba y qué ha salido.
    pub fn case(&mut self, key: &str, difference: Option<String>) {
        self.total += 1;
        if let Some(difference) = difference {
            if self.known.contains(key) {
                self.accepted += 1;
            } else {
                self.failures.push((key.to_owned(), difference));
            }
        }
    }

    /// Falla si hay diferencias que no estaban apuntadas, o apuntadas que ya no lo son.
    pub fn finish(self, name: &str) {
        let matching = self.total - self.accepted - self.failures.len();
        let percentage = 100.0 * matching as f64 / self.total.max(1) as f64;
        println!(
            "{name}: {matching} de {} coinciden ({percentage:.2} %), {} diferencias aceptadas",
            self.total, self.accepted
        );
        let stale: Vec<&String> = self.known.entries.iter().filter(|(_, used)| !**used).map(|(key, _)| key).collect();
        let mut message = String::new();
        let limit = std::env::var("LIMITE").ok().and_then(|v| v.parse().ok()).unwrap_or(40);
        for (key, difference) in self.failures.iter().take(limit) {
            let _ = writeln!(message, "{}\n{difference}", key.replace('\t', ": "));
        }
        if !self.failures.is_empty() {
            let _ = writeln!(message, "{} diferencias sin apuntar", self.failures.len());
        }
        if !stale.is_empty() {
            let _ = writeln!(message, "ya coinciden y sobran en {}: {stale:#?}", self.known.file);
        }
        assert!(message.is_empty(), "{message}");
    }
}
