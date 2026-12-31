//! Símbolos del léxico y la tabla de palabras clave.

use crate::ast::Span;
use crate::names::NameId;

/// Clase de símbolo.
///
/// El orden importa: las palabras van primero y agrupadas según cuándo pueden ser un identificador, de modo que cada
/// pregunta del analizador es una comparación.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub(crate) enum Tok {
    // Siempre pueden ser un identificador (`eval` y `arguments`, con restricciones en modo estricto).
    Ident,
    Eval,
    Arguments,
    Async,
    Get,
    Set,
    Of,
    // Depende de la función en que estén.
    Await,
    Yield,
    // Solo en modo no estricto.
    Let,
    Static,
    /// `implements`, `interface`, `package`, `private`, `protected` y `public`.
    StrictReserved,
    /// `l\u0065t` y las demás de este grupo, escritas con escapes: valen como nombre, pero no como palabra clave.
    EscapedStrictReserved,
    // Nunca pueden ser un identificador.
    /// Cualquier palabra reservada escrita con escapes, como `v\u0061r`. Solo vale como nombre de propiedad.
    EscapedKeyword,
    Enum,
    Break,
    Case,
    Catch,
    Class,
    Const,
    Continue,
    Debugger,
    Default,
    Do,
    Else,
    Export,
    Extends,
    False,
    Finally,
    For,
    Function,
    If,
    Import,
    New,
    Null,
    Return,
    Super,
    Switch,
    This,
    Throw,
    True,
    Try,
    Var,
    While,
    With,
    // Palabras que además son operadores.
    Delete,
    Typeof,
    Void,
    In,
    InstanceOf,
    // Literales.
    Number,
    BigInt,
    String,
    /// Trozo de plantilla: desde `` ` `` o `}` hasta `` ` `` o `${`.
    Template,
    /// `#nombre`
    PrivateName,
    // Puntuación.
    LeftBrace,
    RightBrace,
    LeftParen,
    RightParen,
    LeftBracket,
    RightBracket,
    Semicolon,
    Comma,
    Colon,
    Dot,
    Ellipsis,
    Question,
    /// `?.`
    QuestionDot,
    Arrow,
    Not,
    BitNot,
    Increment,
    Decrement,
    // Operadores de dos operandos.
    Or,
    And,
    Nullish,
    BitOr,
    BitXor,
    BitAnd,
    Eq,
    Ne,
    StrictEq,
    StrictNe,
    Lt,
    Gt,
    Le,
    Ge,
    Shl,
    Shr,
    UShr,
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Exp,
    // Asignaciones.
    Assign,
    OrAssign,
    AndAssign,
    NullishAssign,
    BitOrAssign,
    BitXorAssign,
    BitAndAssign,
    ShlAssign,
    ShrAssign,
    UShrAssign,
    AddAssign,
    SubAssign,
    MulAssign,
    DivAssign,
    RemAssign,
    ExpAssign,
    /// Fin del texto.
    Eof,
    /// Algo que no es ningún símbolo. El motivo está en `Lexer::error`.
    Illegal,
}

impl Tok {
    /// Puede ser un identificador en algún contexto: una variable, una etiqueta, un parámetro.
    pub(crate) fn is_identifier(self) -> bool {
        self <= Tok::EscapedStrictReserved
    }

    /// Es una palabra: sirve de nombre de propiedad detrás de un punto.
    pub(crate) fn is_word(self) -> bool {
        self <= Tok::InstanceOf
    }

    /// Es `=`, `+=`, `??=`…
    pub(crate) fn is_assignment(self) -> bool {
        self >= Tok::Assign && self <= Tok::ExpAssign
    }

    /// Continúa una expresión que ya es un operando: acceso, llamada o plantilla etiquetada.
    pub(crate) fn continues_member(self) -> bool {
        matches!(self, Tok::Dot | Tok::LeftParen | Tok::LeftBracket | Tok::QuestionDot | Tok::Template)
    }

    /// Prioridad como operador de dos operandos; 0 si no lo es. `||`, `&&` y `??` no se cuentan aquí entre los
    /// aritméticos: van por debajo de 6.
    pub(crate) fn precedence(self) -> u8 {
        match self {
            Tok::Nullish => 3,
            Tok::Or => 4,
            Tok::And => 5,
            Tok::BitOr => 6,
            Tok::BitXor => 7,
            Tok::BitAnd => 8,
            Tok::Eq | Tok::Ne | Tok::StrictEq | Tok::StrictNe => 9,
            Tok::Lt | Tok::Gt | Tok::Le | Tok::Ge | Tok::In | Tok::InstanceOf => 10,
            Tok::Shl | Tok::Shr | Tok::UShr => 11,
            Tok::Add | Tok::Sub => 12,
            Tok::Mul | Tok::Div | Tok::Rem => 13,
            Tok::Exp => 14,
            _ => 0,
        }
    }
}

/// Un símbolo y dónde está. Se copia: no guarda textos, sino dónde encontrarlos.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Token {
    pub(crate) kind: Tok,
    /// Hay un final de línea entre el símbolo anterior y este.
    pub(crate) newline_before: bool,
    /// Lleva escapes (`\u0061`, `"\n"`): su valor no es el texto tal cual.
    pub(crate) has_escape: bool,
    pub(crate) start: u32,
    pub(crate) end: u32,
    pub(crate) value: Value,
}

/// Lo que el léxico ya ha averiguado de un símbolo.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Value {
    None,
    /// De `Ident` y `PrivateName` (sin la almohadilla).
    Name(NameId),
    /// De `Number`.
    Number(f64),
    /// De una cadena que el modo estricto prohíbe: por qué, y en qué byte.
    Legacy(Legacy, u32),
    /// De un número que el modo estricto prohíbe: por qué, y cuánto vale.
    LegacyNumber(Legacy, f64),
    /// De `Template`: qué hay al final del trozo.
    Template(TemplateEnd),
}

/// Cómo acaba un trozo de plantilla.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TemplateEnd {
    /// Con `` ` ``: es el último.
    Closed,
    /// Con `${`: sigue una expresión.
    Hole,
    /// No acaba: se ha terminado el texto.
    Missing,
}

/// Formas de escribir números y cadenas que solo valen en modo no estricto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Legacy {
    /// `017`
    OctalNumber,
    /// `08`
    LeadingZero,
    /// `"\17"`
    OctalEscape,
    /// `"\8"`
    EightOrNine,
}

impl Legacy {
    /// Mensaje en modo estricto.
    pub(crate) fn message(self) -> &'static str {
        match self {
            Legacy::OctalNumber => "Octal literals are not allowed in strict mode.",
            Legacy::LeadingZero => "Decimals with leading zeros are not allowed in strict mode.",
            Legacy::OctalEscape => "Octal escape sequences are not allowed in strict mode.",
            Legacy::EightOrNine => "\\8 and \\9 are not allowed in strict mode.",
        }
    }
}

impl Token {
    pub(crate) fn span(&self) -> Span {
        Span { start: self.start, end: self.end }
    }

    /// Es un trozo de plantilla que cierra la plantilla.
    pub(crate) fn ends_template(&self) -> bool {
        matches!(self.value, Value::Template(TemplateEnd::Closed))
    }
}

/// Texto de una palabra clave o de un signo, tal como lo enseñan los mensajes de error.
pub(crate) fn text_of(kind: Tok) -> &'static str {
    if let Some(&(word, _)) = WORDS.iter().find(|&&(_, k)| k == kind) {
        return word;
    }
    match kind {
        Tok::LeftBrace => "{",
        Tok::RightBrace => "}",
        Tok::LeftParen => "(",
        Tok::RightParen => ")",
        Tok::LeftBracket => "[",
        Tok::RightBracket => "]",
        Tok::Semicolon => ";",
        Tok::Comma => ",",
        Tok::Colon => ":",
        Tok::Dot => ".",
        Tok::Ellipsis => "...",
        Tok::Question => "?",
        Tok::QuestionDot => "?.",
        Tok::Arrow => "=>",
        Tok::Not => "!",
        Tok::BitNot => "~",
        Tok::Increment => "++",
        Tok::Decrement => "--",
        Tok::Or => "||",
        Tok::And => "&&",
        Tok::Nullish => "??",
        Tok::BitOr => "|",
        Tok::BitXor => "^",
        Tok::BitAnd => "&",
        Tok::Eq => "==",
        Tok::Ne => "!=",
        Tok::StrictEq => "===",
        Tok::StrictNe => "!==",
        Tok::Lt => "<",
        Tok::Gt => ">",
        Tok::Le => "<=",
        Tok::Ge => ">=",
        Tok::Shl => "<<",
        Tok::Shr => ">>",
        Tok::UShr => ">>>",
        Tok::Add => "+",
        Tok::Sub => "-",
        Tok::Mul => "*",
        Tok::Div => "/",
        Tok::Rem => "%",
        Tok::Exp => "**",
        Tok::Assign => "=",
        Tok::OrAssign => "||=",
        Tok::AndAssign => "&&=",
        Tok::NullishAssign => "??=",
        Tok::BitOrAssign => "|=",
        Tok::BitXorAssign => "^=",
        Tok::BitAndAssign => "&=",
        Tok::ShlAssign => "<<=",
        Tok::ShrAssign => ">>=",
        Tok::UShrAssign => ">>>=",
        Tok::AddAssign => "+=",
        Tok::SubAssign => "-=",
        Tok::MulAssign => "*=",
        Tok::DivAssign => "/=",
        Tok::RemAssign => "%=",
        Tok::ExpAssign => "**=",
        _ => "",
    }
}

/// Palabras que el léxico distingue de un identificador cualquiera.
const WORDS: [(&str, Tok); 52] = [
    ("arguments", Tok::Arguments),
    ("async", Tok::Async),
    ("await", Tok::Await),
    ("break", Tok::Break),
    ("case", Tok::Case),
    ("catch", Tok::Catch),
    ("class", Tok::Class),
    ("const", Tok::Const),
    ("continue", Tok::Continue),
    ("debugger", Tok::Debugger),
    ("default", Tok::Default),
    ("delete", Tok::Delete),
    ("do", Tok::Do),
    ("else", Tok::Else),
    ("enum", Tok::Enum),
    ("eval", Tok::Eval),
    ("export", Tok::Export),
    ("extends", Tok::Extends),
    ("false", Tok::False),
    ("finally", Tok::Finally),
    ("for", Tok::For),
    ("function", Tok::Function),
    ("get", Tok::Get),
    ("if", Tok::If),
    ("implements", Tok::StrictReserved),
    ("import", Tok::Import),
    ("in", Tok::In),
    ("instanceof", Tok::InstanceOf),
    ("interface", Tok::StrictReserved),
    ("let", Tok::Let),
    ("new", Tok::New),
    ("null", Tok::Null),
    ("of", Tok::Of),
    ("package", Tok::StrictReserved),
    ("private", Tok::StrictReserved),
    ("protected", Tok::StrictReserved),
    ("public", Tok::StrictReserved),
    ("return", Tok::Return),
    ("set", Tok::Set),
    ("static", Tok::Static),
    ("super", Tok::Super),
    ("switch", Tok::Switch),
    ("this", Tok::This),
    ("throw", Tok::Throw),
    ("true", Tok::True),
    ("try", Tok::Try),
    ("typeof", Tok::Typeof),
    ("var", Tok::Var),
    ("void", Tok::Void),
    ("while", Tok::While),
    ("with", Tok::With),
    ("yield", Tok::Yield),
];

const SLOT_BITS: u32 = 7;

/// Las palabras de `WORDS`, cada una en su `slot`.
static SLOTS: [(&str, Tok); 1 << SLOT_BITS] = {
    let mut slots = [("", Tok::Ident); 1 << SLOT_BITS];
    let mut i = 0;
    while i < WORDS.len() {
        let at = slot(WORDS[i].0.as_bytes());
        assert!(slots[at].0.is_empty(), "dos palabras clave comparten sitio: hay que buscar otro multiplicador");
        slots[at] = WORDS[i];
        i += 1;
    }
    slots
};

/// Función de dispersión perfecta: las dos primeras letras, la última y la longitud bastan para que cada palabra clave
/// tenga un sitio distinto. El multiplicador se encontró probando al azar.
const fn slot(word: &[u8]) -> usize {
    let n = word.len();
    let key = word[0] as u32 | (word[1] as u32) << 8 | (word[n - 1] as u32) << 16 | (n as u32) << 24;
    (key.wrapping_mul(0x8ccd_1967) >> (32 - SLOT_BITS)) as usize
}

/// Clase de una palabra escrita sin escapes. Se compara con una sola candidata.
#[inline]
pub(crate) fn classify_word(word: &str) -> Tok {
    if !(2..=10).contains(&word.len()) {
        return Tok::Ident;
    }
    let (candidate, kind) = SLOTS[slot(word.as_bytes())];
    if candidate == word { kind } else { Tok::Ident }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconoce_las_palabras_clave_y_nada_mas() {
        for (word, kind) in WORDS {
            assert_eq!(classify_word(word), kind, "{word}");
            assert_eq!(classify_word(&word.to_uppercase()), Tok::Ident);
            assert_eq!(classify_word(&format!("{word}s")), Tok::Ident);
        }
        for word in ["a", "ab", "constructor", "accessor", "using", "ñandú", "yields"] {
            assert_eq!(classify_word(word), Tok::Ident, "{word}");
        }
    }
}
