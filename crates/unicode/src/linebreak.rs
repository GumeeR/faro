//! Dónde se puede cortar una línea (UAX 14 y CSS Text 3 §5).
//!
//! Tres capas, de abajo arriba:
//!
//! 1. Las reglas de Unicode, en [`rules`], que miran la clase de cada carácter y sus vecinos.
//! 2. Los cambios que piden `word-break` y `line-break`.
//! 3. Lo que hacen todos los navegadores por su cuenta desde los años noventa: entre dos caracteres ASCII no valen las reglas de Unicode
//!    sino una tabla más prudente, para que `y/o`, `a|b` o `50%.` no se partan ([`ascii`]).

mod ascii;
mod rules;

use std::ops::Range;

use crate::grapheme::next_grapheme;
use crate::properties::general_category;
use crate::tables::{Line, Segment};
use rules::Machine;

/// Sitio por el que se puede cortar.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LineBreak {
    /// Byte en el que empezaría la línea siguiente.
    pub at: usize,
    /// Si el corte es obligado.
    pub mandatory: bool,
}

/// Las variantes de CSS que afectan a los cortes.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct LineBreakOptions {
    /// `word-break`
    pub word_break: WordBreak,
    /// `line-break`
    pub strictness: Strictness,
}

/// Valores de `word-break`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum WordBreak {
    /// Lo habitual.
    #[default]
    Normal,
    /// Las letras y los números se separan como si fueran ideogramas.
    BreakAll,
    /// Los ideogramas no se separan entre sí.
    KeepAll,
}

/// Valores de `line-break`: cuánto se respetan las reglas tipográficas del chino y el japonés.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Strictness {
    /// Las mínimas, para columnas estrechas como las de un periódico.
    Loose,
    /// Lo habitual: también lo que significa `auto`.
    #[default]
    Normal,
    /// Las más estrictas: una línea no empieza por `ぁ` ni por `ー`.
    Strict,
    /// Entre dos grafemas cualesquiera.
    Anywhere,
}

/// Dónde se puede cortar la línea, en orden. `options` dice qué variantes de CSS valen en cada tramo, sin solaparse y en orden; fuera de
/// ellos, las normales. Entre dos caracteres de tramos distintos manda el primero.
///
/// Los espacios se quedan al final de la línea: se corta detrás del último. Solo `\n` obliga a cortar, que es lo que hacen los
/// navegadores.
///
/// ```
/// use faro_unicode::line_breaks;
///
/// let text = "¿Vienes? Sí, a las 7:30.";
/// let words: Vec<_> = line_breaks(text, &[]).iter().map(|b| &text[b.at..]).collect();
/// assert_eq!(words, ["Sí, a las 7:30.", "a las 7:30.", "las 7:30.", "7:30."]);
/// ```
pub fn line_breaks(text: &str, options: &[(Range<usize>, LineBreakOptions)]) -> Vec<LineBreak> {
    line_breaks_in_language(text, options, |_| false)
}

/// Como [`line_breaks`], pero sabiendo qué está en chino, japonés o coreano: `is_cjk` recibe la posición de un carácter.
///
/// En esos idiomas `line-break: normal` permite además cortar antes de `〜`, y `loose`, antes de `！` o `％`, que en un texto en otro idioma
/// quedarían mal. Chromium distingue aquí `auto` de `normal`: en japonés, y solo en japonés, `auto` no lo permite. Quien quiera imitarlo
/// tiene que contestar que no en ese caso.
pub fn line_breaks_in_language(
    text: &str,
    options: &[(Range<usize>, LineBreakOptions)],
    is_cjk: impl Fn(usize) -> bool,
) -> Vec<LineBreak> {
    let mut out = Vec::new();
    let mut spans = options.iter().peekable();
    let mut machine = Machine::default();
    let mut chars = text.char_indices();
    let mut previous: Option<Previous> = None;
    let mut grapheme_end = 0;
    let mut deferred = false;
    while let Some((at, c)) = chars.next() {
        while spans.next_if(|(range, _)| range.end <= at).is_some() {}
        let options = spans.peek().filter(|(range, _)| range.contains(&at)).map(|(_, o)| *o).unwrap_or_default();
        let tailoring = Tailoring {
            strictness: options.strictness,
            is_cjk: options.strictness != Strictness::Strict && is_cjk(at),
        };
        let segment = Segment::of(c);
        let unicode_allows = machine.step(tailoring.unit(c), || chars.clone().map(|(_, c)| tailoring.unit(c)));
        if options.strictness == Strictness::Anywhere && at >= grapheme_end {
            grapheme_end = next_grapheme(text, at);
        }
        if let Some(before) = &previous {
            let mandatory = before.c == '\n';
            let allowed = match (before.c, c) {
                _ if mandatory => true,
                (_, c) if is_space(c) => false,
                (c, _) if is_space(c) => true,
                _ if before.options.strictness == Strictness::Anywhere => at >= before.grapheme_end,
                (a, b) => match before.options.word_break {
                    WordBreak::KeepAll if before.is_word && is_word(c, segment) => false,
                    word_break if a.is_ascii() && b.is_ascii() => {
                        let (a, b) = (a as u8, b as u8);
                        let breaks_all = word_break == WordBreak::BreakAll && ascii::breaks_all(a, b);
                        breaks_all || ascii::breaks(before.before, a, b)
                    }
                    WordBreak::BreakAll => unicode_allows || breaks_all(before.line, class(c, segment), c),
                    _ => unicode_allows,
                },
            };
            // El espacio ideográfico también se queda al final de la línea: el corte que habría delante pasa detrás.
            let allowed = allowed || deferred && !is_space(c);
            deferred = allowed && !mandatory && c == '\u{3000}';
            let allowed = allowed && !deferred;
            if allowed {
                out.push(LineBreak { at, mandatory });
            }
            machine.set_boundary(allowed);
        }
        // Una marca no cambia la letra a la que acompaña.
        let (line, was_word) = match &previous {
            Some(before) if segment.line == Line::Cm => (before.line, before.is_word),
            _ => (class(c, segment), is_word(c, segment)),
        };
        let before = previous.map(|p| p.c);
        previous = Some(Previous { before, c, line, is_word: was_word, options, grapheme_end });
    }
    out
}

/// Los espacios que se quedan al final de la línea.
fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n')
}

/// El carácter anterior y lo que hay que saber de él.
struct Previous {
    /// El que lo precede.
    before: Option<char>,
    c: char,
    line: Line,
    is_word: bool,
    options: LineBreakOptions,
    /// Dónde acaba su grafema. Solo se calcula donde se puede cortar en cualquier parte.
    grapheme_end: usize,
}

/// Lo que `line-break` y el idioma cambian en las clases.
///
/// Los signos que se dejan separar pasan a ser `Cj`, que para las [`rules`] es una clase sin ninguna regla: por ella se corta siempre que
/// no se opongan los vecinos.
#[derive(Clone, Copy)]
struct Tailoring {
    strictness: Strictness,
    /// En chino, japonés o coreano, y sin `line-break: strict`, que en todos los idiomas es igual.
    is_cjk: bool,
}

impl Tailoring {
    fn unit(self, c: char) -> rules::Unit {
        let segment = Segment::of(c);
        let is_loose = self.strictness == Strictness::Loose;
        let line = match segment.line {
            // Para los navegadores un tabulador es un espacio más.
            _ if c == '\t' => Line::Sp,
            Line::Cj if self.strictness == Strictness::Strict => Line::Ns,
            Line::Cj => Line::Id,
            Line::Ns if is_loose && matches!(c, '々' | '〻' | 'ゝ' | 'ゞ' | 'ヽ' | 'ヾ') => Line::Cj,
            Line::Ns if self.is_cjk && matches!(c, '〜' | '゠') => Line::Cj,
            // En estos idiomas las comillas son como los paréntesis, porque suelen ser las del propio idioma.
            Line::Qu if self.is_cjk && c == '“' => Line::Op,
            Line::Qu if self.is_cjk && c == '”' => Line::Cl,
            _ if is_loose && self.is_cjk && is_centered(c) => Line::Cj,
            line => line,
        };
        rules::Unit { c, line, segment, is_loose, is_loose_cjk: is_loose && self.is_cjk }
    }
}

/// Los puntos centrados, por los que se corta sin más con `line-break: loose` en chino y japonés (CSS Text 3 §5.3).
fn is_centered(c: char) -> bool {
    matches!(c, '・' | '：' | '；' | '･' | '‼' | '⁇' | '⁈' | '⁉' | '！' | '？')
}

/// La clase de un carácter para [`breaks_all`]. A Blink el signo más le parece una letra.
fn class(c: char, segment: &Segment) -> Line {
    if c == '+' { Line::Al } else { segment.line }
}

/// Lo que añade `word-break: break-all` a las reglas de Unicode: letras y números se separan entre sí, y con ellos algunos signos. La norma
/// deja estos a cada cual; aquí se hace lo que Blink.
fn breaks_all(before: Line, after: Line, c: char) -> bool {
    use Line::{Al, Ba, Cl, Cp, Ex, Hl, Hy, Is, Nu, Op, Po, Pr, Sa, Sy};
    let is_word = matches!(after, Al | Hl | Nu | Sa) || matches!(c, '-' | '|');
    match before {
        Al | Hl | Nu | Sa => is_word || matches!(after, Op | Pr),
        Cp => is_word || after == Pr,
        Is | Po | Sy => is_word,
        Cl => matches!(c, '-' | '|') || after == Pr,
        Ba | Ex => matches!(c, '-' | '|'),
        Hy => after == Nu,
        _ => false,
    }
}

/// Las letras y los números que `word-break: keep-all` no separa. Del tailandés y similares se encarga siempre el diccionario.
fn is_word(c: char, segment: &Segment) -> bool {
    segment.line != Line::Sa && {
        let category = general_category(c);
        category.is_letter() || category.is_number()
    }
}
