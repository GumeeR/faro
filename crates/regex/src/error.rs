//! Los errores: de sintaxis, al compilar, y de recursos, al buscar.

use std::fmt;

use crate::Flags;

/// Lo que puede estar mal en un patrón, con el texto que usa V8.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Problem {
    TooLarge,
    UnterminatedGroup,
    UnmatchedParen,
    EscapeAtEnd,
    InvalidPropertyName,
    InvalidClassPropertyName,
    InvalidEscape,
    InvalidDecimalEscape,
    InvalidUnicodeEscape,
    NothingToRepeat,
    LoneQuantifierBrackets,
    QuantifierOutOfOrder,
    IncompleteQuantifier,
    InvalidQuantifier,
    InvalidGroup,
    MultipleFlagDashes,
    RepeatedFlag,
    InvalidFlagGroup,
    TooManyCaptures,
    InvalidGroupName,
    DuplicateGroupName,
    InvalidNamedReference,
    UnknownNamedReference,
    InvalidClass,
    UnterminatedClass,
    ClassRangeOutOfOrder,
    InvalidSetOperation,
    InvalidCharacterInClass,
    NegatedStrings,
}

impl Problem {
    fn text(self) -> &'static str {
        match self {
            Problem::TooLarge => "Regular expression too large",
            Problem::UnterminatedGroup => "Unterminated group",
            Problem::UnmatchedParen => "Unmatched ')'",
            Problem::EscapeAtEnd => "\\ at end of pattern",
            Problem::InvalidPropertyName => "Invalid property name",
            Problem::InvalidClassPropertyName => "Invalid property name in character class",
            Problem::InvalidEscape => "Invalid escape",
            Problem::InvalidDecimalEscape => "Invalid decimal escape",
            Problem::InvalidUnicodeEscape => "Invalid Unicode escape",
            Problem::NothingToRepeat => "Nothing to repeat",
            Problem::LoneQuantifierBrackets => "Lone quantifier brackets",
            Problem::QuantifierOutOfOrder => "numbers out of order in {} quantifier",
            Problem::IncompleteQuantifier => "Incomplete quantifier",
            Problem::InvalidQuantifier => "Invalid quantifier",
            Problem::InvalidGroup => "Invalid group",
            Problem::MultipleFlagDashes => "Multiple dashes in flag group",
            Problem::RepeatedFlag => "Repeated flag in flag group",
            Problem::InvalidFlagGroup => "Invalid flag group",
            Problem::TooManyCaptures => "Too many captures",
            Problem::InvalidGroupName => "Invalid capture group name",
            Problem::DuplicateGroupName => "Duplicate capture group name",
            Problem::InvalidNamedReference => "Invalid named reference",
            Problem::UnknownNamedReference => "Invalid named capture referenced",
            Problem::InvalidClass => "Invalid character class",
            Problem::UnterminatedClass => "Unterminated character class",
            Problem::ClassRangeOutOfOrder => "Range out of order in character class",
            Problem::InvalidSetOperation => "Invalid set operation in character class",
            Problem::InvalidCharacterInClass => "Invalid character in character class",
            Problem::NegatedStrings => "Negated character class may contain strings",
        }
    }
}

/// El patrón no es una expresión regular.
///
/// ```
/// use faro_regex::{Flags, Regex};
///
/// let error = Regex::from_str("(a", Flags::default()).unwrap_err();
/// assert_eq!(error.to_string(), "Invalid regular expression: /(a/: Unterminated group");
/// ```
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SyntaxError {
    pattern: String,
    flags: Flags,
    problem: Problem,
}

impl SyntaxError {
    pub(crate) fn new(pattern: &[u16], flags: Flags, problem: Problem) -> SyntaxError {
        SyntaxError { pattern: String::from_utf16_lossy(pattern), flags, problem }
    }

    /// Solo el motivo, sin el patrón: `Unterminated group`.
    pub fn reason(&self) -> &'static str {
        self.problem.text()
    }
}

impl fmt::Display for SyntaxError {
    /// El mensaje entero, tal como lo da V8.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Invalid regular expression: /{}/{}: {}", self.pattern, self.flags, self.problem.text())
    }
}

impl std::error::Error for SyntaxError {}

/// La búsqueda se ha abandonado sin saber si hay coincidencia.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MatchError {
    /// Se ha llegado al máximo de pasos.
    StepLimit,
    /// Quedan demasiadas alternativas por probar para recordarlas todas.
    TooManyAlternatives,
    /// El texto no cabe en 32 bits.
    TextTooLong,
}

impl fmt::Display for MatchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            MatchError::StepLimit => "la expresión regular ha superado el máximo de pasos",
            MatchError::TooManyAlternatives => {
                "la expresión regular ha agotado la memoria para alternativas pendientes"
            }
            MatchError::TextTooLong => "el texto es demasiado largo para una expresión regular",
        })
    }
}

impl std::error::Error for MatchError {}
