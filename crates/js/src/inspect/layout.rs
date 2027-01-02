//! Cómo se reparten las entradas de un objeto en líneas y columnas.

use super::{BREAK_LENGTH, COMPACT, Inspector, MAX_ITEMS, length};
use crate::Value;

/// Qué clase de cosas se reparten.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    /// Propiedades con nombre.
    Fields,
    /// Elementos, que se pueden poner en columnas.
    List,
}

/// Apertura y cierre.
pub(super) type Braces = (String, &'static str);

/// Columnas que ocupa un texto en una terminal.
pub(crate) fn width(text: &str) -> usize {
    if text.is_ascii() {
        return text.len();
    }
    text.chars()
        .map(|c| match u32::from(c) {
            0..=0x1f
            | 0x7f..=0x9f
            | 0x300..=0x36f
            | 0x200b..=0x200f
            | 0x20d0..=0x20ff
            | 0xfe00..=0xfe0f
            | 0xfe20..=0xfe2f
            | 0xe0100..=0xe01ef => 0,
            0x1100..=0x115f
            | 0x2329
            | 0x232a
            | 0x2e80..=0x3247
            | 0x3250..=0x4dbf
            | 0x4e00..=0xa4c6
            | 0xa960..=0xa97c
            | 0xac00..=0xd7a3
            | 0xf900..=0xfaff
            | 0xfe10..=0xfe19
            | 0xfe30..=0xfe6b
            | 0xff01..=0xff60
            | 0xffe0..=0xffe6
            | 0x1b000..=0x1b001
            | 0x1f200..=0x1f251
            | 0x1f300..=0x1f5fd
            | 0x1f600..=0x1f64f
            | 0x1f680..=0x1f6ff
            | 0x1f900..=0x1f9ff
            | 0x20000..=0x3fffd => 2,
            _ => 1,
        })
        .sum()
}

impl Inspector<'_> {
    /// Junta las entradas: en una línea si caben, en columnas si son elementos cortos o una por línea. `items` son los
    /// valores de los elementos, si se conocen: los números se alinean por la derecha.
    pub(super) fn lay_out(
        &self,
        mut output: Vec<String>,
        base: String,
        braces: &Braces,
        kind: Kind,
        depth: i32,
        items: Option<&[Value]>,
    ) -> String {
        let entries = output.len();
        if kind == Kind::List && entries > 6 {
            output = self.in_columns(output, items);
        }
        let head = if base.is_empty() { String::new() } else { format!("{base} ") };
        if self.current_depth - depth < COMPACT && entries == output.len() {
            let start = output.len() + self.indentation + length(&braces.0) + length(&base) + 10;
            if fits(&output, start, &base) {
                let joined = output.join(", ");
                if !joined.contains('\n') {
                    return format!("{head}{} {joined} {}", braces.0, braces.1);
                }
            }
        }
        let indentation = format!("\n{}", " ".repeat(self.indentation));
        let body = output.join(&format!(",{indentation}  "));
        format!("{head}{}{indentation}  {body}{indentation}{}", braces.0, braces.1)
    }

    /// Pone los elementos en columnas de modo que el conjunto quede más o menos cuadrado.
    fn in_columns(&self, output: Vec<String>, items: Option<&[Value]>) -> Vec<String> {
        // El aviso de que hay más no es un elemento.
        let count = if output.len() > MAX_ITEMS { output.len() - 1 } else { output.len() };
        let widths: Vec<usize> = output[..count].iter().map(|text| width(text)).collect();
        let separator = 2;
        let total: usize = widths.iter().map(|width| width + separator).sum();
        let longest = widths.iter().copied().max().unwrap_or(0);
        let cell = longest + separator;
        // Si unos son mucho más largos que otros, quedarían huecos enormes.
        if cell * 3 + self.indentation >= BREAK_LENGTH || (total as f64 / cell as f64 <= 5.0 && longest > 6) {
            return output;
        }
        // Un carácter es unas dos veces y media más alto que ancho.
        let bias = (cell as f64 - total as f64 / output.len() as f64).sqrt();
        let biased = (cell as f64 - 3.0 - bias).max(1.0);
        let square = ((2.5 * biased * count as f64).sqrt() / biased + 0.5).floor() as usize;
        let columns = square.min((BREAK_LENGTH - self.indentation) / cell).min(COMPACT as usize * 4).min(15);
        if columns <= 1 {
            return output;
        }
        let column_widths: Vec<usize> = (0..columns)
            .map(|column| widths.iter().skip(column).step_by(columns).copied().max().unwrap_or(0) + separator)
            .collect();
        let is_numeric = |value: &Value| matches!(value, Value::Int(_) | Value::Number(_) | Value::BigInt(_));
        let align_right =
            items.is_none_or(|items| items.len() >= output.len() && items[..output.len()].iter().all(is_numeric));
        let mut rows = Vec::new();
        for start in (0..count).step_by(columns) {
            let end = (start + columns).min(count);
            let mut row = String::new();
            for at in start..end {
                let is_last = at == end - 1;
                let text = if is_last { output[at].clone() } else { format!("{}, ", output[at]) };
                let used = widths[at] + if is_last { 0 } else { separator };
                let wanted = column_widths[at - start] - if is_last { separator } else { 0 };
                let padding = " ".repeat(wanted.saturating_sub(used));
                match (align_right, is_last) {
                    (true, _) => row.extend([padding, text]),
                    (false, false) => row.extend([text, padding]),
                    (false, true) => row.push_str(&text),
                }
            }
            rows.push(row);
        }
        if output.len() > MAX_ITEMS {
            rows.extend(output.last().cloned());
        }
        rows
    }
}

/// Verdadero si las entradas caben en una línea.
fn fits(output: &[String], start: usize, base: &str) -> bool {
    let mut total = output.len() + start;
    if total + output.len() > BREAK_LENGTH {
        return false;
    }
    for text in output {
        total += length(text);
        if total > BREAK_LENGTH {
            return false;
        }
    }
    !base.contains('\n')
}
