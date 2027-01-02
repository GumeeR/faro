//! El texto de un programa, y cómo se dice un punto de él.

use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;

use faro_js_syntax::ast::Span;

use crate::JsString;
use crate::memory::{Reservation, TreeReservation};

/// Texto de un programa.
pub(crate) struct Source {
    /// Nombre para las trazas: una ruta o una URL.
    pub(crate) name: Rc<str>,
    pub(crate) text: String,
    /// Línea de `name` en la que empieza el texto, si es solo un trozo de un documento.
    first_line: u32,
    /// Dónde está el `eval` o el `new Function` que lo ha creado.
    origin: Option<Origin>,
    /// Cuántos `eval` hay unos dentro de otros. Cero si no viene de ninguno.
    depth: u32,
    /// Dónde empieza cada línea, en bytes. Se calcula si alguien pide una posición.
    lines: OnceCell<Vec<u32>>,
    /// Cuántas unidades UTF-16 hay antes de cada bloque del texto.
    marks: OnceCell<Vec<u32>>,
    /// Es un módulo, que tiene sus propias reglas al analizarlo.
    pub(crate) is_module: Cell<bool>,
    /// Lo ejecutan varios mundos, y cada clase suya es la misma en todos: sus nombres privados valen para los objetos de cualquiera.
    pub(crate) is_shared: Cell<bool>,
    _memory: Reservation,
    /// Lo que ocupa su árbol mientras se compila.
    tree: RefCell<Option<TreeReservation>>,
}

/// Lo que ocupa el árbol de un programa, por cada byte de su texto. En código de verdad está entre 20 y 40; en el peor de los casos, que es
/// una fila de puntos y coma, en 100.
pub(crate) const TREE_BYTES: usize = 48;

/// Programas creados unos dentro de otros que se recuerdan. Uno que se vuelva a evaluar a sí mismo sin parar no puede retener
/// todos los anteriores.
const MAX_ORIGINS: u32 = 8;

/// Punto del programa que ha creado otro programa.
pub(crate) struct Origin {
    pub(crate) source: Rc<Source>,
    pub(crate) at: u32,
    pub(crate) function: JsString,
}

impl Source {
    pub(crate) fn at_line(name: &str, text: String, first_line: u32) -> Rc<Source> {
        Source::new(name.into(), text, first_line, None, 0)
    }

    fn new(name: Rc<str>, text: String, first_line: u32, origin: Option<Origin>, depth: u32) -> Rc<Source> {
        let _memory = Reservation::new(text.len());
        let tree = RefCell::new(Some(TreeReservation::new(text.len() * TREE_BYTES)));
        let (lines, marks, is_module) = (OnceCell::new(), OnceCell::new(), Cell::new(false));
        let is_shared = Cell::new(false);
        Rc::new(Source { name, text, first_line, origin, depth, lines, marks, is_module, is_shared, _memory, tree })
    }

    /// Texto que se ejecuta con `eval`. Conserva el nombre del programa que lo contiene, porque un `import()` dentro de él
    /// parte de la misma dirección.
    pub(crate) fn dynamic(text: String, name: Rc<str>, origin: Option<Origin>) -> Rc<Source> {
        let depth = origin.as_ref().map_or(0, |origin| origin.source.depth);
        let (origin, depth) = if depth < MAX_ORIGINS { (origin, depth + 1) } else { (None, 1) };
        Source::new(name, text, 1, origin, depth)
    }

    /// Ya está compilado: de su árbol solo queda lo que guarde cada función que no se ha llamado.
    pub(crate) fn forget_tree(&self) {
        self.tree.take();
    }

    /// Verdadero si se ha creado con `eval` o con `new Function`.
    pub(crate) fn is_eval(&self) -> bool {
        self.depth > 0
    }

    /// Un punto del texto, como sale en una traza.
    pub(crate) fn describe(&self, offset: u32) -> String {
        let (line, column) = self.locate(offset);
        match &self.origin {
            None if self.is_eval() => format!("<anonymous>:{line}:{column}"),
            None => format!("{}:{line}:{column}", self.name),
            Some(origin) => {
                let name = origin.function.to_std_string();
                let name = if name.is_empty() { "<anonymous>" } else { &name };
                format!("eval at {name} ({}), <anonymous>:{line}:{column}", origin.source.describe(origin.at))
            }
        }
    }

    /// Línea y columna, desde 1 y en unidades UTF-16.
    pub(crate) fn locate(&self, offset: u32) -> (usize, usize) {
        let lines = self.lines.get_or_init(|| line_starts(&self.text));
        let line = lines.partition_point(|&start| start <= offset);
        let (start, offset) = (lines[line - 1] as usize, offset as usize);
        let is_inside = self.text.is_char_boundary(offset);
        let before = if is_inside { self.units_before(offset) - self.units_before(start) } else { 0 };
        (line + self.first_line as usize - 1, before + 1)
    }

    /// Unidades UTF-16 que hay antes de un octeto. Un programa comprimido puede tener un mega en una línea, y cada error que crea pregunta por varios
    /// sitios: se cuenta una vez por bloques, y luego solo lo que falta.
    fn units_before(&self, at: usize) -> usize {
        const BLOCK: usize = 4096;
        // Cada letra es una unidad, y las que ocupan cuatro octetos, dos.
        let unit = |octet: &u8| usize::from(*octet as i8 >= -64) + usize::from(*octet >= 0xF0);
        let count = |block: &[u8]| block.iter().map(unit).sum::<usize>();
        let bytes = self.text.as_bytes();
        let marks = self.marks.get_or_init(|| {
            let mut marks = vec![0];
            for block in bytes.chunks(BLOCK) {
                marks.push(marks[marks.len() - 1] + count(block) as u32);
            }
            marks
        });
        let block = at / BLOCK;
        marks[block] as usize + count(&bytes[block * BLOCK..at])
    }

    pub(crate) fn slice(&self, span: Span) -> &str {
        self.text.get(span.start as usize..span.end as usize).unwrap_or("")
    }
}

/// Dónde empieza cada línea.
fn line_starts(text: &str) -> Vec<u32> {
    /// De una vez se mira si en este trozo puede acabar alguna línea; casi nunca.
    const CHUNK: usize = 64;
    let bytes = text.as_bytes();
    let mut starts = vec![0];
    for (n, chunk) in bytes.chunks(CHUNK).enumerate() {
        // `\u{2028}` y `\u{2029}` empiezan por este último.
        if !chunk.iter().fold(false, |found, c| found | (*c == b'\n') | (*c == b'\r') | (*c == 0xE2)) {
            continue;
        }
        for (i, c) in chunk.iter().enumerate() {
            let at = n * CHUNK + i;
            let length = match c {
                b'\n' => 1,
                b'\r' if bytes.get(at + 1) != Some(&b'\n') => 1,
                0xE2 if matches!(bytes.get(at + 1..at + 3), Some([0x80, 0xA8 | 0xA9])) => 3,
                _ => continue,
            };
            starts.push((at + length) as u32);
        }
    }
    starts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn posiciones_en_el_texto() {
        let source = Source::at_line("x", "a\r\nñb\u{2028}😀c".to_owned(), 1);
        assert_eq!(source.locate(0), (1, 1));
        assert_eq!(source.locate(3), (2, 1));
        assert_eq!(source.locate(5), (2, 2));
        assert_eq!(source.locate(13), (3, 3));
    }

    #[test]
    fn en_una_linea_muy_larga_la_columna_es_la_misma() {
        let pieces = ["a", "ñ", "—", "😀", "bc"];
        let text: String = (0..9000).map(|i| pieces[(i * i + i / 7) % pieces.len()]).collect();
        let source = Source::at_line("x", text.clone(), 1);
        let mut column = 1;
        for (at, c) in text.char_indices() {
            assert_eq!(source.locate(at as u32), (1, column), "en {at}");
            column += c.len_utf16();
        }
        assert_eq!(source.locate(text.len() as u32), (1, column));
    }

    #[test]
    fn las_lineas_son_las_mismas_que_mirando_letra_a_letra() {
        let pieces =
            ["a", "\r", "\n", "\r\n", "\u{2028}", "\u{2029}", "—", "ñ", "😀", "una frase algo más larga que las demás"];
        let mut state = 7_u32;
        for _ in 0..200 {
            let mut text = String::new();
            for _ in 0..60 {
                state = state.wrapping_mul(1_103_515_245).wrapping_add(12345);
                text.push_str(pieces[(state >> 16) as usize % pieces.len()]);
            }
            let source = Source::at_line("x", text.clone(), 1);
            let (mut line, mut column) = (1, 1);
            let mut letters = text.char_indices().peekable();
            while let Some((at, c)) = letters.next() {
                assert_eq!(source.locate(at as u32), (line, column), "{text:?} en {at}");
                column += c.len_utf16();
                let is_pair = c == '\r' && letters.peek().is_some_and(|(_, next)| *next == '\n');
                if matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}') && !is_pair {
                    (line, column) = (line + 1, 1);
                }
            }
        }
    }
}
