//! Motor común de `GSUB` y `GPOS`: recorrer el texto saltándose lo que cada regla ignora y casar secuencias de glifos.

use super::buffer::{Buffer, GlyphInfo};
use super::plan::PlannedLookup;
use super::props::{Ligature, glyph};
use crate::tables::otl::{Gdef, LayoutTable, Lookup, flag};

/// Longitud máxima de una secuencia. Ninguna fuente se acerca, y así las posiciones caben en la pila.
pub(crate) const MAX_CONTEXT: usize = 64;
/// Reglas que se llaman unas a otras.
const MAX_NESTING: u32 = 64;
/// Tipo de regla de `GSUB` que recorre el texto del final al principio.
const REVERSE_SUBSTITUTION: u16 = 8;

/// De qué tabla son las reglas que se están aplicando.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stage {
    Substitution,
    Positioning,
}

/// Todo lo que hace falta para aplicar una regla en una posición del texto.
pub(crate) struct Apply<'a> {
    pub table: &'a LayoutTable,
    pub gdef: Option<&'a Gdef>,
    /// Influencia de cada región del almacén de variaciones de `GDEF`; vacío si la fuente está en su diseño por
    /// defecto.
    pub scalars: &'a [f32],
    pub buffer: &'a mut Buffer,
    pub stage: Stage,
    /// Bits de las características que activan la regla.
    pub mask: u32,
    /// Banderas de la regla en curso.
    pub props: u32,
    /// Verdadero si U+200C y U+200D no estorban al casar contextos.
    pub auto_zwnj: bool,
    pub auto_zwj: bool,
    /// Verdadero si la regla no puede salirse de una sílaba.
    pub per_syllable: bool,
    pub random: bool,
    pub nesting: u32,
    /// Última base encontrada para enganchar marcas, y hasta dónde se había buscado. Sin esto, una letra con mil marcas
    /// costaría un millón de pasos.
    pub last_base: Option<usize>,
    pub last_base_until: usize,
}

/// Si un glifo se pasa por alto.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Skip {
    Yes,
    /// Solo si no encaja con lo que se busca: los caracteres invisibles.
    Maybe,
    No,
}

/// Las condiciones con las que se busca el siguiente glifo.
#[derive(Clone, Copy)]
pub(crate) struct Scan {
    props: u32,
    mask: u32,
    ignore_zwnj: bool,
    ignore_zwj: bool,
    ignore_hidden: bool,
    /// Sílaba de la que no hay que salirse, o cero.
    syllable: u8,
}

/// Una secuencia casada.
pub(crate) struct Match {
    /// Posición de cada glifo.
    pub positions: [usize; MAX_CONTEXT],
    pub count: usize,
    /// Detrás del último.
    pub end: usize,
    /// Letras que suman todos sus glifos, contando las de las ligaduras.
    pub components: usize,
}

impl<'a> Apply<'a> {
    pub fn new(
        table: &'a LayoutTable,
        gdef: Option<&'a Gdef>,
        scalars: &'a [f32],
        buffer: &'a mut Buffer,
        stage: Stage,
    ) -> Apply<'a> {
        Apply {
            table,
            gdef,
            scalars,
            buffer,
            stage,
            mask: u32::MAX,
            props: 0,
            auto_zwnj: true,
            auto_zwj: true,
            per_syllable: false,
            random: false,
            nesting: 0,
            last_base: None,
            last_base_until: 0,
        }
    }

    /// Se prepara para aplicar una regla con las condiciones del plan.
    pub fn configure(&mut self, planned: &PlannedLookup, lookup: &Lookup) {
        (self.mask, self.props) = (planned.mask, lookup.props);
        (self.auto_zwnj, self.auto_zwj) = (planned.auto_zwnj, planned.auto_zwj);
        (self.per_syllable, self.random) = (planned.per_syllable, planned.random);
    }

    /// Aplica una regla a todo el texto.
    pub fn run(&mut self, lookup: &'a Lookup) {
        let is_substitution = self.stage == Stage::Substitution;
        if is_substitution && lookup.kind == REVERSE_SUBSTITUTION {
            for i in (0..self.buffer.len()).rev() {
                self.buffer.idx = i;
                if self.concerns(lookup) {
                    self.apply_here(lookup);
                }
            }
            return;
        }
        if is_substitution {
            self.buffer.begin_output();
        } else {
            self.buffer.idx = 0;
        }
        while self.buffer.idx < self.buffer.len() {
            if self.concerns(lookup) && self.buffer.spend(1) && self.apply_here(lookup) {
                continue;
            }
            if is_substitution {
                self.buffer.next_glyph();
            } else {
                self.buffer.idx += 1;
            }
        }
        if is_substitution {
            self.buffer.end_output();
        }
    }

    /// Verdadero si la regla puede empezar en el glifo actual.
    fn concerns(&self, lookup: &Lookup) -> bool {
        let info = self.buffer.cur();
        lookup.digest.may_contain(info.code) && info.mask & self.mask != 0 && self.accepts(info, self.props)
    }

    /// Condiciones para la secuencia que la regla transforma.
    pub fn input_scan(&self) -> Scan {
        let positioning = self.stage == Stage::Positioning;
        Scan {
            props: self.props,
            mask: self.mask,
            ignore_zwnj: positioning,
            ignore_zwj: self.auto_zwj,
            ignore_hidden: positioning,
            syllable: if self.per_syllable && !positioning { self.buffer.cur().syllable } else { 0 },
        }
    }

    /// Las mismas con las banderas de otra regla.
    pub fn scan_with(&self, props: u32) -> Scan {
        Scan { props, ..self.input_scan() }
    }

    /// Condiciones para lo que la rodea.
    fn context_scan(&self) -> Scan {
        Scan {
            mask: u32::MAX,
            ignore_zwnj: self.stage == Stage::Positioning || self.auto_zwnj,
            ignore_zwj: true,
            ..self.input_scan()
        }
    }

    /// Falso si las banderas de una regla dicen que este glifo no existe para ella.
    pub fn accepts(&self, info: &GlyphInfo, props: u32) -> bool {
        const IGNORE: u16 = flag::IGNORE_BASES | flag::IGNORE_LIGATURES | flag::IGNORE_MARKS;
        let flags = props as u16;
        if info.glyph_props & flags & IGNORE != 0 {
            return false;
        }
        if info.glyph_props & glyph::MARK == 0 {
            return true;
        }
        if flags & flag::USE_MARK_SET != 0 {
            return self.gdef.is_some_and(|g| g.mark_set_contains((props >> 16) as u16, info.code as u16));
        }
        flags & flag::MARK_CLASS == 0 || flags & flag::MARK_CLASS == info.glyph_props & flag::MARK_CLASS
    }

    pub fn skip(&self, scan: &Scan, info: &GlyphInfo) -> Skip {
        if !self.accepts(info, scan.props) {
            return Skip::Yes;
        }
        let unicode = info.unicode;
        let invisible = unicode.is_ignorable()
            && info.glyph_props & glyph::SUBSTITUTED == 0
            && (scan.ignore_zwnj || !unicode.is_zwnj())
            && (scan.ignore_zwj || !unicode.is_zwj())
            && (scan.ignore_hidden || !unicode.is_hidden());
        if invisible { Skip::Maybe } else { Skip::No }
    }

    /// Verdadero si el glifo está al alcance de la regla: tiene la característica y es de la misma sílaba.
    fn in_reach(scan: &Scan, info: &GlyphInfo) -> bool {
        info.mask & scan.mask != 0 && (scan.syllable == 0 || scan.syllable == info.syllable)
    }

    /// El primer glifo de una lista que no se pasa por alto, si `matches` lo acepta. Devuelve cuántos ha dejado atrás.
    fn find<'b>(
        &self,
        scan: &Scan,
        items: impl Iterator<Item = &'b GlyphInfo>,
        matches: impl Fn(u16) -> bool,
    ) -> Option<usize> {
        for (steps, info) in items.enumerate() {
            let skip = self.skip(scan, info);
            if skip == Skip::Yes {
                continue;
            }
            if Self::in_reach(scan, info) && matches(info.code as u16) {
                return Some(steps);
            }
            if skip == Skip::No {
                return None;
            }
        }
        None
    }

    /// Posición del siguiente glifo visible para la regla.
    pub fn next(&self, scan: &Scan, from: usize) -> Option<usize> {
        self.next_visible(scan, self.buffer.info[from + 1..].iter()).map(|steps| from + 1 + steps)
    }

    /// Posición del anterior.
    pub fn previous(&self, scan: &Scan, from: usize) -> Option<usize> {
        self.next_visible(scan, self.buffer.info[..from].iter().rev()).map(|steps| from - 1 - steps)
    }

    /// Como [`find`](Self::find) cuando vale cualquier glifo: los invisibles no cuentan.
    fn next_visible<'b>(&self, scan: &Scan, items: impl Iterator<Item = &'b GlyphInfo>) -> Option<usize> {
        for (steps, info) in items.enumerate() {
            if self.skip(scan, info) == Skip::No {
                return Self::in_reach(scan, info).then_some(steps);
            }
        }
        None
    }

    /// Si un glifo cuenta como base al buscar hacia atrás dónde enganchar una marca.
    pub fn is_visible(&self, scan: &Scan, info: &GlyphInfo) -> bool {
        self.skip(scan, info) == Skip::No && Self::in_reach(scan, info)
    }

    /// Casa `count` glifos a partir del actual. El primero ya está comprobado; `matches(i, glifo)` comprueba los demás.
    pub fn match_input(&self, count: usize, matches: impl Fn(usize, u16) -> bool) -> Option<Match> {
        if count > MAX_CONTEXT {
            return None;
        }
        let first = *self.buffer.cur();
        let scan = self.input_scan();
        let mut found = Match {
            positions: [self.buffer.idx; MAX_CONTEXT],
            count,
            end: self.buffer.idx + 1,
            components: usize::from(first.ligature.component_count(first.glyph_props)),
        };
        // Solo se mira una vez si la ligadura a la que pertenece el primero es invisible para esta regla.
        let mut base_is_skipped = None;
        for i in 1..count {
            let steps = self.find(&scan, self.buffer.info[found.end..].iter(), |g| matches(i, g))?;
            let position = found.end + steps;
            let info = &self.buffer.info[position];
            if !self.same_component(&scan, first.ligature, info.ligature, &mut base_is_skipped) {
                return None;
            }
            found.positions[i] = position;
            found.end = position + 1;
            found.components += usize::from(info.ligature.component_count(info.glyph_props));
        }
        Some(found)
    }

    /// Dos marcas que van sobre letras distintas de una ligadura no pueden ligarse entre sí, por muy seguidas que hayan
    /// quedado, salvo que la ligadura sea invisible para la regla.
    fn same_component(&self, scan: &Scan, first: Ligature, this: Ligature, base_is_skipped: &mut Option<bool>) -> bool {
        if first.id() == 0 || first.component() == 0 {
            // El primero no va sobre ninguna letra: los demás tampoco, o van sobre él mismo.
            return this.id() == 0 || this.component() == 0 || this.id() == first.id();
        }
        if (first.id(), first.component()) == (this.id(), this.component()) {
            return true;
        }
        *base_is_skipped.get_or_insert_with(|| {
            let same = self.buffer.before().iter().rev().take_while(|i| i.ligature.id() == first.id());
            same.into_iter().find(|i| i.ligature.component() == 0).is_some_and(|b| self.skip(scan, b) == Skip::Yes)
        })
    }

    /// Casa lo que hay delante del glifo actual, del más cercano al más lejano. Devuelve la posición del último.
    pub fn match_backtrack(&self, count: usize, matches: impl Fn(usize, u16) -> bool) -> Option<usize> {
        let scan = self.context_scan();
        let before = self.buffer.before();
        let mut at = before.len();
        for i in 0..count {
            at -= 1 + self.find(&scan, before[..at].iter().rev(), |g| matches(i, g))?;
        }
        Some(at)
    }

    /// Casa lo que hay a partir de `from`. Devuelve la posición siguiente a la del último.
    pub fn match_lookahead(&self, from: usize, count: usize, matches: impl Fn(usize, u16) -> bool) -> Option<usize> {
        let scan = self.context_scan();
        let mut at = from;
        for i in 0..count {
            at += 1 + self.find(&scan, self.buffer.info.get(at..)?.iter(), |g| matches(i, g))?;
        }
        Some(at)
    }

    /// Aplica en la posición actual otra regla, llamada desde un contexto.
    fn recurse(&mut self, index: u16) -> bool {
        if self.nesting >= MAX_NESTING || !self.buffer.spend(1) {
            return false;
        }
        let Some(lookup) = self.lookup(index) else { return false };
        let saved = self.props;
        self.props = lookup.props;
        self.nesting += 1;
        let applied = self.apply_here(lookup);
        self.nesting -= 1;
        self.props = saved;
        applied
    }

    pub fn lookup(&self, index: u16) -> Option<&'a Lookup> {
        let extension = match self.stage {
            Stage::Substitution => crate::tables::otl::GSUB_EXTENSION,
            Stage::Positioning => crate::tables::otl::GPOS_EXTENSION,
        };
        self.table.lookup(index, extension)
    }

    /// Prueba las subtablas de una regla en la posición actual.
    pub fn apply_here(&mut self, lookup: &'a Lookup) -> bool {
        let code = self.buffer.cur().code;
        for subtable in &lookup.subtables {
            if !subtable.digest.may_contain(code) {
                continue;
            }
            let applied = match self.stage {
                Stage::Substitution => self.substitute(lookup.kind, subtable.offset),
                Stage::Positioning => self.position(lookup.kind, subtable.offset),
            };
            if applied.is_some() {
                return true;
            }
        }
        false
    }

    /// Aplica las reglas que un contexto asocia a los glifos casados. `records` da pares (número de glifo, regla).
    pub fn apply_nested(&mut self, mut found: Match, records: impl Iterator<Item = (usize, u16)>) {
        // Las reglas llamadas pueden cambiar el número de glifos, así que todo se cuenta desde el principio del
        // resultado.
        let (written, idx) = (self.buffer.before_len(), self.buffer.idx);
        let mut end = written + found.end - idx;
        let mut count = found.count;
        let positions = &mut found.positions;
        positions[..count].iter_mut().for_each(|p| *p = *p - idx + written);

        for (which, lookup) in records {
            let length = self.buffer.total_len();
            if which >= count || positions[which] >= length {
                continue;
            }
            self.buffer.move_to(positions[which]);
            if !self.recurse(lookup) {
                continue;
            }
            let mut delta = self.buffer.total_len() as isize - length as isize;
            if delta == 0 {
                continue;
            }
            // Si han desaparecido glifos, el final no puede quedar antes de la posición en que se aplicó la regla.
            let new_end = end as isize + delta;
            if new_end < positions[which] as isize {
                delta += positions[which] as isize - new_end;
                end = positions[which];
            } else {
                end = new_end as usize;
            }
            // Los glifos nuevos se dan por puestos justo detrás de ese, y los que faltan, por quitados de ahí.
            let next = which + 1;
            if delta > 0 {
                let added = delta as usize;
                if added + count > MAX_CONTEXT {
                    break;
                }
                positions.copy_within(next..count, next + added);
                for i in next..next + added {
                    positions[i] = positions[i - 1] + 1;
                }
                count += added;
                positions[next + added..count].iter_mut().for_each(|p| *p += added);
            } else {
                let removed = ((-delta) as usize).min(count - next);
                positions.copy_within(next + removed..count, next);
                count -= removed;
                positions[next..count].iter_mut().for_each(|p| *p = p.saturating_sub(removed));
            }
        }
        self.buffer.move_to(end);
    }
}
