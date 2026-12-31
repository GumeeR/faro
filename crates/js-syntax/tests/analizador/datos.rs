//! Lectura de los archivos de `tests/datos`.

use faro_js_syntax::ast::Program;
use faro_js_syntax::{ScriptOptions, SyntaxError, parse_module, parse_script};

/// Con qué objetivo se analiza un programa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Goal {
    Script,
    /// Como el código de un `eval` directo que se llama desde código estricto.
    StrictScript,
    Module,
}

impl Goal {
    /// Los objetivos se escriben con una letra: `s`, `e` y `m`.
    pub fn from_letter(letter: char) -> Goal {
        match letter {
            's' => Goal::Script,
            'e' => Goal::StrictScript,
            'm' => Goal::Module,
            other => panic!("objetivo desconocido: {other}"),
        }
    }

    pub fn parse(self, source: &str) -> Result<Program, SyntaxError> {
        match self {
            Goal::Module => parse_module(source),
            _ => parse_script(source, &ScriptOptions { strict: self == Goal::StrictScript, ..Default::default() }),
        }
    }
}

/// Deshace la notación de los datos: `⏎` es un salto de línea y `⟦X⟧` el carácter de código X en hexadecimal.
pub fn decode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(['⏎', '⟦']) {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        if let Some(after) = rest.strip_prefix('⏎') {
            out.push('\n');
            rest = after;
        } else {
            let (code, after) = rest['⟦'.len_utf8()..].split_once('⟧').expect("falta ⟧");
            let code = u32::from_str_radix(code, 16).expect("código en hexadecimal");
            out.push(char::from_u32(code).expect("carácter válido"));
            rest = after;
        }
    }
    out + rest
}

/// Líneas de un archivo de datos, sin las vacías ni las que empiezan por `#` seguido de un espacio o de otro `#`.
pub fn lines(file: &str) -> impl Iterator<Item = &str> {
    file.lines().filter(|line| !line.is_empty() && !line.starts_with("# ") && !line.starts_with("##"))
}
