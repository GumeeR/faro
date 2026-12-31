//! Las tablas de las codificaciones asiáticas.
//!
//! Son archivos de texto con una línea por fila y los caracteres en su sitio; en los huecos hay un U+FFFD. Los escribe
//! `herramientas/html_codificaciones.mjs`.

use std::sync::OnceLock;

pub(super) use super::single_byte::GB18030_RANGES;

/// Tabla que se lee la primera vez que hace falta.
pub(super) struct Table {
    source: &'static str,
    chars: OnceLock<Vec<char>>,
}

impl Table {
    const fn new(source: &'static str) -> Table {
        Table { source, chars: OnceLock::new() }
    }

    /// El carácter que hay en una posición, contando desde el principio de la primera fila.
    pub fn get(&self, pointer: usize) -> Option<char> {
        let chars = self.chars.get_or_init(|| self.source.chars().filter(|&c| c != '\n').collect());
        chars.get(pointer).copied().filter(|&c| c != '\u{fffd}')
    }
}

/// JIS X 0208 con las extensiones de NEC e IBM: 94 caracteres por fila.
pub(super) static JIS0208: Table = Table::new(include_str!("tables/jis0208.txt"));
/// JIS X 0212, los kanji suplementarios: 94 por fila.
pub(super) static JIS0212: Table = Table::new(include_str!("tables/jis0212.txt"));
/// KS X 1001 ampliado a todas las sílabas coreanas: 190 por fila.
pub(super) static EUC_KR: Table = Table::new(include_str!("tables/euc_kr.txt"));
/// Big5 con el suplemento de Hong Kong: 157 por fila.
pub(super) static BIG5: Table = Table::new(include_str!("tables/big5.txt"));
/// La parte de dos bytes de gb18030: 190 por fila.
pub(super) static GB18030: Table = Table::new(include_str!("tables/gb18030.txt"));
