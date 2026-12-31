//! Las reglas de corte de línea de Unicode (UAX 14 §6), en una pasada y con lo justo de memoria.

use crate::tables::{Line, QuoteSide, Segment};

/// Un carácter con la clase que le toca, que puede no ser la suya.
#[derive(Clone, Copy)]
pub(super) struct Unit {
    pub c: char,
    pub line: Line,
    pub segment: &'static Segment,
    /// Con `line-break: loose`…
    pub is_loose: bool,
    /// … y en chino, japonés o coreano.
    pub is_loose_cjk: bool,
}

impl Unit {
    fn is(&self, lines: &[Line]) -> bool {
        lines.contains(&self.line)
    }

    fn is_letter(&self) -> bool {
        // Sin diccionario, las letras tailandesas y similares son como las demás (LB1).
        matches!(self.line, Line::Al | Line::Hl | Line::Sa)
    }

    fn is_latin1(&self) -> bool {
        self.c < '\u{100}'
    }

    fn is_mark(&self) -> bool {
        matches!(self.line, Line::Cm | Line::Zwj)
    }

    fn is_east_asian(&self) -> bool {
        self.segment.is_east_asian
    }

    /// Comilla que abre, o que cierra, con seguridad.
    fn is_quote(&self, side: QuoteSide) -> bool {
        self.line == Line::Qu && self.segment.quote == side
    }

    /// Consonante o similar de las escrituras de Asia meridional que se cortan por sílabas (LB28a).
    fn is_syllable(&self) -> bool {
        matches!(self.line, Line::Ak | Line::As) || self.c == '◌'
    }

    fn is_hard_break(&self) -> bool {
        matches!(self.line, Line::Bk | Line::Cr | Line::Lf | Line::Nl)
    }

    /// Si acepta marcas detrás (LB9).
    fn takes_marks(&self) -> bool {
        !self.is_hard_break() && !matches!(self.line, Line::Sp | Line::Zw)
    }
}

/// En qué parte de un número se está (LB25).
#[derive(Clone, Copy, PartialEq, Default)]
enum Number {
    #[default]
    Outside,
    /// Cifras, con puntos, comas o barras intercalados.
    Digits,
    /// Y además un paréntesis que cierra.
    Closed,
}

/// Lo que se recuerda de lo ya visto.
#[derive(Default)]
pub(super) struct Machine {
    /// El último carácter con sus marcas, contando los espacios.
    last: Option<Unit>,
    /// El que va delante de `last`.
    before_last: Option<Unit>,
    /// El último que no es un espacio, y el que lo precede.
    solid: Option<Unit>,
    before_solid: Option<Unit>,
    /// Si delante de `last` se puede cortar.
    last_starts: bool,
    /// El último carácter ha sido una unión (LB8a).
    after_joiner: bool,
    /// Un número impar de letras de bandera.
    half_flag: bool,
    number: Number,
}

impl Machine {
    /// Añade un carácter y dice si se puede cortar delante. `rest` da los que lo siguen.
    pub(super) fn step<I: Iterator<Item = Unit>>(&mut self, mut unit: Unit, rest: impl Fn() -> I) -> bool {
        let after_joiner = std::mem::replace(&mut self.after_joiner, unit.line == Line::Zwj);
        if unit.is_mark() {
            // LB9: se queda con la letra a la que acompaña.
            if self.last.is_some_and(|last| last.takes_marks()) {
                return false;
            }
            // LB10: sin letra, es una letra.
            unit.line = Line::Al;
        }
        // Lo que viene detrás, sin contar marcas.
        let ahead = |n: usize| {
            let mut found = rest().skip_while(Unit::is_mark);
            let mut unit = found.next();
            for _ in 0..n {
                unit = found.by_ref().find(|u| !u.is_mark());
            }
            unit
        };
        let allowed = self.last.is_some_and(|last| !after_joiner && self.allows(&last, &unit, ahead));
        self.push(unit);
        allowed
    }

    /// Dice si al final se corta delante del último carácter, que no siempre es lo que ha contestado [`Machine::step`].
    pub(super) fn set_boundary(&mut self, is_boundary: bool) {
        self.last_starts = is_boundary;
    }

    fn push(&mut self, unit: Unit) {
        self.number = match (self.number, unit.line) {
            (_, Line::Nu) => Number::Digits,
            (Number::Digits, Line::Sy | Line::Is) => Number::Digits,
            (Number::Digits, Line::Cl | Line::Cp) => Number::Closed,
            _ => Number::Outside,
        };
        self.half_flag = unit.line == Line::Ri && !self.half_flag;
        self.before_last = self.last;
        self.last = Some(unit);
        if unit.line != Line::Sp {
            self.before_solid = self.before_last;
            self.solid = Some(unit);
        }
    }

    /// Las reglas, en su orden: la primera que se aplica decide.
    fn allows(&self, last: &Unit, next: &Unit, ahead: impl Fn(usize) -> Option<Unit>) -> bool {
        use Line::{
            Ak, Ap, B2, Ba, Bb, Cb, Cl, Cp, Cr, Eb, Em, Ex, Gl, H2, H3, Hh, Hl, Hy, Id, In, Is, Jl, Jt, Jv, Lf, Ns, Nu,
            Op, Po, Pr, Qu, Ri, Sp, Sy, Vf, Vi, Wj, Zw,
        };
        let before = self.before_last;
        // LB4 a LB6
        if last.line == Cr && next.line == Lf {
            return false;
        }
        if last.is_hard_break() {
            return true;
        }
        if next.is_hard_break() || next.is(&[Sp, Zw]) {
            return false; // LB6 y LB7
        }
        let solid = self.solid.unwrap_or(*last);
        if solid.line == Zw {
            return true; // LB8
        }
        if last.line == Wj || next.line == Wj || last.line == Gl {
            return false; // LB11 y LB12
        }
        if next.line == Gl && !last.is(&[Sp, Ba, Hy, Hh]) {
            return false; // LB12a
        }
        if next.is(&[Cl, Cp, Ex, Sy]) || solid.line == Op {
            return false; // LB13 y LB14
        }
        let opens = |u: &Unit| u.is_hard_break() || u.is(&[Op, Qu, Gl, Sp, Zw]);
        if solid.is_quote(QuoteSide::Opening) && self.before_solid.as_ref().is_none_or(opens) {
            return false; // LB15a
        }
        if next.is_quote(QuoteSide::Closing) {
            let ends = |u: Unit| u.is_hard_break() || u.is(&[Sp, Gl, Wj, Cl, Qu, Cp, Ex, Is, Sy, Zw]);
            if ahead(0).is_none_or(ends) {
                return false; // LB15b
            }
        }
        if last.line == Sp && next.line == Is && ahead(0).is_some_and(|u| u.line == Nu) {
            return true; // LB15c
        }
        if next.line == Is || solid.is(&[Cl, Cp]) && next.line == Ns || solid.line == B2 && next.line == B2 {
            return false; // LB15d, LB16 y LB17
        }
        if last.line == Sp {
            return true; // LB18
        }
        // LB19 y LB19a: las comillas se pegan a lo que tienen al lado, salvo entre texto asiático.
        if next.line == Qu && (!next.is_quote(QuoteSide::Opening) || !last.is_east_asian()) {
            return false;
        }
        if next.line == Qu && ahead(0).is_none_or(|u| !u.is_east_asian()) {
            return false;
        }
        if last.line == Qu
            && (!last.is_quote(QuoteSide::Closing)
                || !next.is_east_asian()
                || before.is_none_or(|b| !b.is_east_asian()))
        {
            return false;
        }
        if last.line == Cb || next.line == Cb {
            return true; // LB20
        }
        if last.is(&[Hy, Hh]) && next.is_letter() && (self.last_starts || before.is_none_or(|b| b.line == Gl)) {
            return false; // LB20a: un guion que empieza palabra es parte de ella.
        }
        if next.is_loose_cjk && next.line == Hh && last.line == Id {
            return true;
        }
        if next.is(&[Ba, Hh, Hy, Ns]) || last.line == Bb {
            return false; // LB21
        }
        if last.is(&[Hy, Hh]) && before.is_some_and(|b| b.line == Hl) && next.line != Hl {
            return false; // LB21a
        }
        if last.line == Sy && next.line == Hl {
            return false; // LB21b
        }
        if next.line == In {
            return last.line == In && next.is_loose; // LB22
        }
        if next.is_loose_cjk && self.is_loosened(last, next) {
            return true;
        }
        if last.is_letter() && next.line == Nu || last.line == Nu && next.is_letter() {
            return false; // LB23
        }
        if last.line == Pr && next.is(&[Id, Eb, Em]) || last.is(&[Id, Eb, Em]) && next.line == Po {
            return false; // LB23a
        }
        if last.is(&[Pr, Po]) && next.is_letter() || last.is_letter() && next.is(&[Pr, Po]) {
            return false; // LB24
        }
        if self.is_inside_number(last, next, &ahead) {
            return false; // LB25
        }
        // LB26 y LB27: sílabas coreanas.
        match (last.line, next.line) {
            (Jl, Jl | Jv | H2 | H3) | (Jv | H2, Jv | Jt) | (Jt | H3, Jt) => return false,
            (Jl | Jv | Jt | H2 | H3, Po) | (Pr, Jl | Jv | Jt | H2 | H3) => return false,
            _ => {}
        }
        if last.is_letter() && next.is_letter() {
            return false; // LB28
        }
        // LB28a: sílabas de Asia meridional.
        if last.line == Ap && next.is_syllable()
            || last.is_syllable() && next.is(&[Vf, Vi])
            || last.line == Vi && before.is_some_and(|b| b.is_syllable()) && (next.line == Ak || next.c == '◌')
            || last.is_syllable() && next.is_syllable() && ahead(0).is_some_and(|u| u.line == Vf)
        {
            return false;
        }
        if last.line == Is && next.is_letter() {
            return false; // LB29
        }
        let is_word = |u: &Unit| u.is_letter() || u.line == Nu;
        if is_word(last) && next.line == Op && !next.is_east_asian()
            || last.line == Cp && !last.is_east_asian() && is_word(next)
        {
            return false; // LB30
        }
        if last.line == Ri && next.line == Ri {
            return !self.half_flag; // LB30a
        }
        // LB30b y LB31
        next.line != Em || !(last.line == Eb || last.segment.is_future_emoji)
    }

    /// Los cortes que `line-break: loose` permite en chino, japonés o coreano junto a los signos que se escriben al lado de una cifra.
    fn is_loosened(&self, last: &Unit, next: &Unit) -> bool {
        use Line::{Eb, Em, H2, H3, Id, Jl, Jt, Jv, Nu};
        let is_prefix = |c| matches!(c, '¤' | '±' | '€' | '№' | '﹩' | '＄' | '￡' | '￥' | '￦');
        if last.is_latin1() && next.is_latin1() {
            return false;
        }
        match next.c {
            '°' | '‰' | '′' | '″' | '‵' | '℃' | '℉' | '﹪' | '％' | '￠' => {
                last.is(&[Id, Eb, Em, H2, H3, Jl, Jv, Jt, Nu])
            }
            c if is_prefix(c) => self.number == Number::Outside,
            _ => is_prefix(last.c),
        }
    }

    /// LB25: no se separa un número de sus signos.
    ///
    /// Blink decide entre dos caracteres por debajo de U+0100 sin mirar los demás, así que ahí solo vale lo que se sabe por ellos dos.
    fn is_inside_number(&self, last: &Unit, next: &Unit, ahead: impl Fn(usize) -> Option<Unit>) -> bool {
        use Line::{Hy, Is, Nu, Op, Po, Pr};
        if last.is_latin1() && next.is_latin1() && matches!(next.line, Po | Pr | Op) {
            return last.line == Nu;
        }
        match next.line {
            Po | Pr => self.number != Number::Outside,
            Nu => last.is(&[Po, Pr, Hy, Is]) || self.number == Number::Digits,
            Op if last.is(&[Po, Pr]) => match ahead(0) {
                Some(u) if u.line == Nu => true,
                Some(u) if u.line == Is => ahead(1).is_some_and(|u| u.line == Nu),
                _ => false,
            },
            _ => false,
        }
    }
}
