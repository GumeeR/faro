//! El resultado de dar formato: o un texto, o el mismo texto partido en trozos con nombre (`formatToParts`).
//!
//! Los que dan formato escriben en un [`Sink`] y no saben cuál de las dos cosas se ha pedido. Así, el texto —lo que más se usa—
//! no paga por los trozos.

use crate::text_enum::text_enum;

text_enum! {
    /// Qué es un trozo de texto: el campo `type` de `formatToParts`.
    pub enum PartKind {
        /// Texto fijo.
        Literal = "literal",
        /// Cifras enteras.
        Integer = "integer",
        /// Separador de millares.
        Group = "group",
        /// Coma o punto decimal.
        Decimal = "decimal",
        /// Cifras decimales.
        Fraction = "fraction",
        /// Signo menos.
        MinusSign = "minusSign",
        /// Signo más.
        PlusSign = "plusSign",
        /// Signo de porcentaje.
        PercentSign = "percentSign",
        /// Símbolo, código o nombre de una moneda.
        Currency = "currency",
        /// Unidad de medida.
        Unit = "unit",
        /// «mil», «M»: la potencia de diez de la notación compacta.
        Compact = "compact",
        /// La `E` de la notación científica.
        ExponentSeparator = "exponentSeparator",
        /// El signo del exponente.
        ExponentMinusSign = "exponentMinusSign",
        /// Las cifras del exponente.
        ExponentInteger = "exponentInteger",
        /// Lo que no es un número.
        Nan = "nan",
        /// Infinito.
        Infinity = "infinity",
        /// «~», en un intervalo cuyos extremos se escriben igual.
        ApproximatelySign = "approximatelySign",
        /// Era.
        Era = "era",
        /// Año.
        Year = "year",
        /// Mes, en cifras o letras.
        Month = "month",
        /// Día de la semana.
        Weekday = "weekday",
        /// Día del mes.
        Day = "day",
        /// «a. m.», «de la tarde».
        DayPeriod = "dayPeriod",
        /// Hora.
        Hour = "hour",
        /// Minuto.
        Minute = "minute",
        /// Segundo.
        Second = "second",
        /// Décimas, centésimas o milésimas de segundo.
        FractionalSecond = "fractionalSecond",
        /// Zona horaria.
        TimeZoneName = "timeZoneName",
        /// Un elemento de una lista.
        Element = "element",
    }
}

text_enum! {
    /// De qué extremo de un intervalo es un trozo: el campo `source` de `formatRangeToParts`.
    pub enum PartSource {
        /// Del principio.
        Start = "startRange",
        /// Del final.
        End = "endRange",
        /// De los dos.
        Shared = "shared",
    }
}

/// Un trozo de un texto con formato.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    /// Qué es.
    pub kind: PartKind,
    /// El texto.
    pub value: String,
    /// En un intervalo, de qué extremo. Fuera de ellos, siempre [`PartSource::Shared`].
    pub source: PartSource,
}

/// Donde se escribe.
pub(crate) trait Sink {
    fn push(&mut self, kind: PartKind, text: &str);

    /// Lo que se escriba desde ahora es de este extremo del intervalo.
    fn set_source(&mut self, source: PartSource);

    fn push_char(&mut self, kind: PartKind, c: char) {
        self.push(kind, c.encode_utf8(&mut [0; 4]));
    }
}

impl Sink for String {
    fn push(&mut self, _: PartKind, text: &str) {
        self.push_str(text);
    }

    fn set_source(&mut self, _: PartSource) {}
}

/// Recoge los trozos.
#[derive(Debug)]
pub(crate) struct Parts {
    parts: Vec<Part>,
    source: PartSource,
}

impl Parts {
    pub fn new() -> Parts {
        Parts { parts: Vec::new(), source: PartSource::Shared }
    }

    /// Los trozos tal como se han escrito.
    pub fn into_raw(self) -> Vec<Part> {
        self.parts
    }

    /// Los trozos de un número. ICU no cuenta los espacios de los bordes de una unidad («·km») como parte de ella.
    pub fn finish(self) -> Vec<Part> {
        let mut out = Parts::new();
        for part in self.parts {
            out.source = part.source;
            if matches!(part.kind, PartKind::Literal | PartKind::Group) {
                out.push(part.kind, &part.value);
                continue;
            }
            let start = part.value.len() - part.value.trim_start_matches(is_ignorable).len();
            let end = start + part.value[start..].trim_end_matches(is_ignorable).len();
            out.push(PartKind::Literal, &part.value[..start]);
            out.push(part.kind, &part.value[start..end]);
            out.push(PartKind::Literal, &part.value[end..]);
        }
        out.parts
    }
}

/// Espacios y controles de dirección.
fn is_ignorable(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{202f}' | '\u{205f}' | '\u{3000}')
        || matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

impl Sink for Parts {
    fn push(&mut self, kind: PartKind, text: &str) {
        if text.is_empty() {
            return;
        }
        match self.parts.last_mut() {
            Some(last) if last.kind == kind && last.source == self.source => last.value.push_str(text),
            // Lo que no tiene nombre es un solo trozo aunque pase de un extremo del intervalo a otro, y entonces es de los dos.
            Some(last) if last.kind == PartKind::Literal && kind == PartKind::Literal => {
                last.value.push_str(text);
                last.source = PartSource::Shared;
            }
            _ => self.parts.push(Part { kind, value: text.to_string(), source: self.source }),
        }
    }

    fn set_source(&mut self, source: PartSource) {
        self.source = source;
    }
}
