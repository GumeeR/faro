//! `morx`: sustituir glifos con las máquinas de estados de Apple.
//!
//! La tabla es una lista de cadenas y cada cadena, una lista de subtablas de cinco tipos: reordenar, cambiar según el
//! contexto, ligar, cambiar sin más e insertar.

use std::sync::OnceLock;

use super::{Transition, drive};
use crate::bytes::{Bytes, Read, u16s};
use crate::shape::buffer::{Buffer, GlyphInfo};
use crate::shape::gsub::glyph_props;
use crate::shape::props::glyph;
use crate::tables::aat::{DELETED, Entry, MAX_SUBTABLES, Machine, Wakers, for_each, lookup_u16};
use crate::tables::otl::Gdef;

pub(crate) struct Morx {
    pub chains: Vec<Chain>,
    /// `ltag`: los idiomas a los que se refieren las características por idioma.
    languages: Vec<String>,
}

pub(crate) struct Chain {
    pub default_flags: u32,
    pub features: Vec<ChainFeature>,
    subtables: Vec<Subtable>,
}

/// Qué bits cambia una pareja de tipo y opción.
pub(crate) struct ChainFeature {
    pub kind: u16,
    pub setting: u16,
    pub enable: u32,
    pub disable: u32,
}

struct Subtable {
    coverage: u32,
    /// Bits de la cadena que la activan.
    flags: u32,
    kind: Kind,
    /// Glifos que le interesan, para no recorrer el texto en vano.
    wakers: OnceLock<Wakers>,
}

enum Kind {
    Rearrangement(Machine),
    Contextual(Machine),
    Ligature(Machine),
    Simple(Bytes),
    Insertion(Machine),
}

/// Bits altos de `coverage`.
mod coverage {
    pub const VERTICAL: u32 = 0x8000_0000;
    pub const BACKWARDS: u32 = 0x4000_0000;
    pub const ALL_DIRECTIONS: u32 = 0x2000_0000;
    pub const LOGICAL: u32 = 0x1000_0000;
}

/// Índice que significa «nada».
const NONE: u16 = 0xffff;

impl Morx {
    pub fn parse(data: &Bytes, ltag: Option<&[u8]>) -> Option<Morx> {
        let mut chains: Vec<Chain> = Vec::new();
        let mut room = MAX_SUBTABLES;
        let mut at = 8;
        for _ in 0..data.u32_at(4)? {
            let len = data.offset32_at(at + 4)?;
            let Some(chain) = data.slice(at..at.checked_add(len)?).and_then(|d| Chain::parse(&d, room)) else { break };
            room -= chain.subtables.len();
            chains.push(chain);
            at += len;
        }
        let languages = ltag.map(read_languages).unwrap_or_default();
        (!chains.is_empty()).then_some(Morx { chains, languages })
    }

    /// Verdadero si la opción `setting` de la característica «idioma» es la de este idioma.
    pub fn language_matches(&self, setting: u16, language: Option<&str>) -> bool {
        let wanted = setting.checked_sub(1).and_then(|i| self.languages.get(usize::from(i)));
        let (Some(wanted), Some(language)) = (wanted, language) else { return false };
        // Vale el idioma entero o su principio: `es` para `es-ES`.
        let is_prefix = language.get(..wanted.len()).is_some_and(|l| l.eq_ignore_ascii_case(wanted));
        is_prefix && matches!(language.as_bytes().get(wanted.len()), None | Some(b'-'))
    }

    /// Aplica las subtablas activas. `flags` son los bits encendidos de cada cadena.
    pub fn apply(&self, flags: &[u32], gdef: Option<&Gdef>, buffer: &mut Buffer) {
        // Las clases de `GDEF` se mantienen al día porque después puede venir `GPOS`.
        let gdef = gdef.filter(|g| g.has_classes());
        let mut is_reversed = false;
        for (chain, flags) in self.chains.iter().zip(flags) {
            for subtable in chain.subtables.iter().filter(|s| s.flags & flags != 0 && s.is_horizontal()) {
                let wakers = subtable.wakers.get_or_init(|| subtable.kind.wakers());
                if !buffer.info.iter().any(|i| wakers.glyphs.contains(i.code)) {
                    continue;
                }
                let reverse = subtable.is_reversed(buffer.right_to_left);
                if reverse != is_reversed {
                    buffer.info.reverse();
                    is_reversed = reverse;
                }
                subtable.kind.apply(wakers, gdef, buffer);
            }
        }
        if is_reversed {
            buffer.info.reverse();
        }
    }

    /// Verdadero si lo que hay después de un glifo se sustituye igual sea lo que sea lo de antes.
    pub fn is_boundary(&self, flags: &[u32], glyph: u16, right_to_left: bool) -> bool {
        let active = |(chain, flags): (&'_ Chain, &u32)| {
            chain.subtables.iter().filter(|s| s.flags & flags != 0 && s.is_horizontal()).all(|subtable| {
                let reverse = subtable.is_reversed(right_to_left);
                match &subtable.kind {
                    Kind::Simple(table) => lookup_u16(table, glyph).is_none(),
                    Kind::Rearrangement(m) | Kind::Contextual(m) | Kind::Ligature(m) | Kind::Insertion(m) => {
                        m.rests_after(glyph.into(), reverse, |entry| subtable.kind.acts(entry))
                    }
                }
            })
        };
        self.chains.iter().zip(flags).all(active)
    }
}

impl Chain {
    /// Lee una cadena, con `room` subtablas como mucho.
    fn parse(data: &Bytes, room: usize) -> Option<Chain> {
        let (feature_count, subtable_count) = (data.offset32_at(8)?, data.offset32_at(12)?);
        let records = data.part(16, feature_count.checked_mul(12)?)?;
        let features = records
            .as_chunks::<12>()
            .0
            .iter()
            .filter_map(|r| {
                let (kind, setting) = (r.u16_at(0)?, r.u16_at(2)?);
                Some(ChainFeature { kind, setting, enable: r.u32_at(4)?, disable: r.u32_at(8)? })
            })
            .collect();
        let mut subtables = Vec::new();
        let mut at = 16 + records.len();
        for _ in 0..subtable_count.min(room) {
            let Some(len) = data.offset32_at(at).filter(|len| *len >= 12) else { break };
            // La longitud de la última puede estar mal y no importa: se lee hasta donde haya.
            let end = at.saturating_add(len).min(data.len());
            if let Some(subtable) = data.slice(at..end).and_then(|d| Subtable::parse(&d)) {
                subtables.push(subtable);
            }
            at = end;
        }
        Some(Chain { default_flags: data.u32_at(0)?, features, subtables })
    }
}

impl Subtable {
    fn parse(data: &Bytes) -> Option<Subtable> {
        let coverage = data.u32_at(4)?;
        let body = data.slice(12..data.len())?;
        let machine = |extra| Machine::parse(body.clone(), true, extra);
        let kind = match coverage & 0xff {
            0 => Kind::Rearrangement(machine(0)?),
            1 => Kind::Contextual(machine(2)?),
            2 => Kind::Ligature(machine(1)?),
            4 => Kind::Simple(body),
            5 => Kind::Insertion(machine(2)?),
            _ => return None,
        };
        Some(Subtable { coverage, flags: data.u32_at(8)?, kind, wakers: OnceLock::new() })
    }

    fn is_horizontal(&self) -> bool {
        self.coverage & (coverage::ALL_DIRECTIONS | coverage::VERTICAL) != coverage::VERTICAL
    }

    /// Verdadero si recorre el texto del final al principio.
    fn is_reversed(&self, right_to_left: bool) -> bool {
        let backwards = self.coverage & coverage::BACKWARDS != 0;
        let is_logical = self.coverage & coverage::LOGICAL != 0;
        if is_logical { backwards } else { backwards != right_to_left }
    }
}

impl Kind {
    /// Verdadero si una transición cambia algún glifo.
    fn acts(&self, entry: &Entry) -> bool {
        match self {
            Kind::Rearrangement(_) => entry.flags & Rearrangement::VERB != 0,
            Kind::Contextual(_) => entry.data != [NONE; 2],
            Kind::Ligature(_) => entry.flags & Ligature::PERFORM_ACTION != 0,
            Kind::Insertion(_) => {
                entry.flags & (Insertion::CURRENT_COUNT | Insertion::MARKED_COUNT) != 0 && entry.data != [NONE; 2]
            }
            Kind::Simple(_) => false,
        }
    }

    fn wakers(&self) -> Wakers {
        // Aquí cuenta también guardar una posición: es el primer paso de cualquier cambio.
        match self {
            Kind::Rearrangement(m) => {
                m.wakers(|e| self.acts(e) || e.flags & (Rearrangement::MARK_FIRST | Rearrangement::MARK_LAST) != 0)
            }
            Kind::Contextual(m) => m.wakers(|e| self.acts(e) || e.flags & Contextual::SET_MARK != 0),
            Kind::Ligature(m) => m.wakers(|e| self.acts(e) || e.flags & Ligature::SET_COMPONENT != 0),
            Kind::Insertion(m) => {
                m.wakers(|e| e.flags & (Insertion::SET_MARK | Insertion::CURRENT_COUNT | Insertion::MARKED_COUNT) != 0)
            }
            Kind::Simple(table) => {
                let mut wakers = Wakers::default();
                for_each(table, |glyph, _| wakers.glyphs.insert(glyph));
                wakers
            }
        }
    }

    fn apply(&self, wakers: &Wakers, gdef: Option<&Gdef>, buffer: &mut Buffer) {
        match self {
            Kind::Rearrangement(m) => drive(m, wakers, buffer, &mut Rearrangement { start: 0, end: 0 }),
            Kind::Contextual(m) => {
                let substitutions = m.data.offset32_at(m.header_len()).and_then(|o| m.data.tail(o)).unwrap_or_default();
                drive(m, wakers, buffer, &mut Contextual { substitutions, gdef, mark: None });
            }
            Kind::Ligature(m) => {
                let list = |i: usize| m.data.offset32_at(m.header_len() + i * 4).and_then(|o| m.data.tail(o));
                if let (Some(actions), Some(components), Some(ligatures)) = (list(0), list(1), list(2)) {
                    drive(m, wakers, buffer, &mut Ligature { actions, components, ligatures, gdef, stack: Vec::new() });
                }
            }
            Kind::Simple(table) => {
                for info in &mut buffer.info {
                    if let Some(new) = u16::try_from(info.code).ok().and_then(|code| lookup_u16(table, code)) {
                        set_glyph(info, new, gdef);
                    }
                }
            }
            Kind::Insertion(m) => {
                let glyphs = m.data.offset32_at(m.header_len()).and_then(|o| m.data.tail(o)).unwrap_or_default();
                drive(m, wakers, buffer, &mut Insertion { glyphs, gdef, mark: 0 });
            }
        }
    }
}

fn set_glyph(info: &mut GlyphInfo, new: u16, gdef: Option<&Gdef>) {
    info.code = new.into();
    if let Some(gdef) = gdef {
        info.glyph_props = glyph_props(gdef, new);
    }
}

/// Mueve hasta dos glifos de cada extremo de un tramo al otro: así pasa delante la vocal que se escribe detrás.
struct Rearrangement {
    start: usize,
    end: usize,
}

impl Rearrangement {
    const MARK_FIRST: u16 = 0x8000;
    const MARK_LAST: u16 = 0x2000;
    const VERB: u16 = 0x000f;
    /// Para cada orden, cuántos glifos pasan del principio al final y del final al principio. Tres significa dos, y
    /// además cambian entre sí.
    const MOVES: [(u8, u8); 16] = [
        (0, 0),
        (1, 0),
        (0, 1),
        (1, 1),
        (2, 0),
        (3, 0),
        (0, 2),
        (0, 3),
        (1, 2),
        (1, 3),
        (2, 1),
        (3, 1),
        (2, 2),
        (3, 2),
        (2, 3),
        (3, 3),
    ];
}

impl Transition for Rearrangement {
    const IN_PLACE: bool = true;

    fn acts(&self, _: &Buffer, entry: &Entry) -> bool {
        entry.flags & Rearrangement::VERB != 0 && self.start < self.end
    }

    fn apply(&mut self, buffer: &mut Buffer, entry: &Entry) {
        let next = (buffer.idx + 1).min(buffer.len());
        if entry.flags & Rearrangement::MARK_FIRST != 0 {
            self.start = buffer.idx;
        }
        if entry.flags & Rearrangement::MARK_LAST != 0 {
            self.end = next;
        }
        if !self.acts(buffer, entry) {
            return;
        }
        let (start, end) = (self.start, self.end);
        let (left, right) = Rearrangement::MOVES[usize::from(entry.flags & Rearrangement::VERB)];
        let (l, r) = (usize::from(left.min(2)), usize::from(right.min(2)));
        if end - start < l + r || end - start > crate::shape::apply::MAX_CONTEXT {
            return;
        }
        buffer.merge_clusters(start, next);
        buffer.merge_clusters(start, end);
        let items = &mut buffer.info[start..end];
        let len = items.len();
        // Al girar todo a la izquierda `l` puestos los del principio quedan al final, y los de en medio, en su orden.
        items[..len - r].rotate_left(l);
        items.rotate_right(r);
        if left == 3 {
            items.swap(len - 1, len - 2);
        }
        if right == 3 {
            items.swap(0, 1);
        }
    }
}

/// Cambia el glifo actual y otro marcado antes según lo que se haya visto.
struct Contextual<'a> {
    substitutions: &'a [u8],
    gdef: Option<&'a Gdef>,
    mark: Option<usize>,
}

impl Contextual<'_> {
    const SET_MARK: u16 = 0x8000;

    fn substitute(&self, buffer: &mut Buffer, at: usize, table: u16) -> bool {
        let find = || {
            let table = self.substitutions.tail(self.substitutions.offset32_at(usize::from(table) * 4)?)?;
            lookup_u16(table, u16::try_from(buffer.info[at].code).ok()?)
        };
        let Some(new) = (table != NONE).then(find).flatten() else { return false };
        set_glyph(&mut buffer.info[at], new, self.gdef);
        true
    }
}

impl Transition for Contextual<'_> {
    const IN_PLACE: bool = true;

    fn acts(&self, buffer: &Buffer, entry: &Entry) -> bool {
        (buffer.idx < buffer.len() || self.mark.is_some()) && entry.data != [NONE; 2]
    }

    fn apply(&mut self, buffer: &mut Buffer, entry: &Entry) {
        // Al acabar el texto, CoreText no hace nada si no se había marcado ningún glifo.
        if buffer.idx >= buffer.len() && self.mark.is_none() {
            return;
        }
        let mark = self.mark.unwrap_or(0);
        if self.substitute(buffer, mark, entry.data[0]) {
            buffer.unsafe_to_break(mark, buffer.idx + 1);
        }
        self.substitute(buffer, buffer.idx.min(buffer.len() - 1), entry.data[1]);
        if entry.flags & Contextual::SET_MARK != 0 {
            self.mark = Some(buffer.idx);
        }
    }
}

/// Junta varios glifos en uno. Cada uno aporta un número y la suma dice qué ligadura es.
struct Ligature<'a> {
    actions: &'a [u8],
    components: &'a [u8],
    ligatures: &'a [u8],
    gdef: Option<&'a Gdef>,
    /// Posiciones de las partes en el resultado.
    stack: Vec<usize>,
}

impl Ligature<'_> {
    const SET_COMPONENT: u16 = 0x8000;
    const PERFORM_ACTION: u16 = 0x2000;
    /// Cuántas partes se recuerdan; las más antiguas se olvidan.
    const MAX_COMPONENTS: usize = 64;
    const ACTION_LAST: u32 = 0x8000_0000;
    const ACTION_STORE: u32 = 0x4000_0000;

    fn ligate(&mut self, buffer: &mut Buffer, first_action: usize) -> Option<()> {
        // `cursor` recorre las partes de la última a la primera sin sacarlas todavía de la pila.
        let mut cursor = self.stack.len();
        let mut sum = 0;
        for step in 0.. {
            let Some(next) = cursor.checked_sub(1) else {
                self.stack.clear();
                return None;
            };
            cursor = next;
            buffer.move_to(self.stack[cursor]);
            let action = self.actions.u32_at((first_action + step) * 4)?;
            // Desplazamiento de 30 bits con signo que, sumado al glifo, da el lugar de su número.
            let offset = (action << 2) as i32 >> 2;
            let component = i64::from(buffer.cur().code) + i64::from(offset);
            sum += self.components.offset16_at(usize::try_from(component).ok()? * 2)?;
            if action & (Ligature::ACTION_LAST | Ligature::ACTION_STORE) != 0 {
                let new = self.ligatures.u16_at(sum * 2)?;
                let end = self.stack[self.stack.len() - 1] + 1;
                self.replace(buffer, new);
                // Las demás partes se marcan como borradas; hasta el final las siguen viendo las otras subtablas.
                while self.stack.len() > cursor + 1 {
                    let part = self.stack.pop()?;
                    buffer.move_to(part);
                    let info = &mut buffer.info[buffer.idx];
                    info.unicode.set_ignorable();
                    info.glyph_props = 0;
                    buffer.replace_glyph(DELETED);
                }
                buffer.move_to(end);
                buffer.merge_out_clusters(self.stack[cursor], end);
            }
            if action & Ligature::ACTION_LAST != 0 || !buffer.spend(1) {
                break;
            }
        }
        Some(())
    }

    fn replace(&self, buffer: &mut Buffer, new: u16) {
        let at = buffer.idx;
        set_glyph(&mut buffer.info[at], new, self.gdef);
        buffer.next_glyph();
    }
}

impl Transition for Ligature<'_> {
    const IN_PLACE: bool = false;

    fn acts(&self, _: &Buffer, entry: &Entry) -> bool {
        entry.flags & Ligature::PERFORM_ACTION != 0
    }

    fn apply(&mut self, buffer: &mut Buffer, entry: &Entry) {
        let here = buffer.before_len();
        if entry.flags & Ligature::SET_COMPONENT != 0 {
            // Si no se ha avanzado, el mismo glifo no cuenta dos veces.
            self.stack.pop_if(|last| *last == here);
            if self.stack.len() == Ligature::MAX_COMPONENTS {
                self.stack.remove(0);
            }
            self.stack.push(here);
        }
        if self.acts(buffer, entry) && !self.stack.is_empty() && buffer.idx < buffer.len() {
            self.ligate(buffer, entry.data[0].into());
            buffer.move_to(here);
        }
    }
}

/// Añade glifos delante o detrás del actual o de otro marcado antes.
struct Insertion<'a> {
    glyphs: &'a [u8],
    gdef: Option<&'a Gdef>,
    mark: usize,
}

impl Insertion<'_> {
    const SET_MARK: u16 = 0x8000;
    const CURRENT_BEFORE: u16 = 0x0800;
    const MARKED_BEFORE: u16 = 0x0400;
    const CURRENT_COUNT: u16 = 0x03e0;
    const MARKED_COUNT: u16 = 0x001f;

    /// Inserta en la posición actual y devuelve cuántos glifos.
    fn insert(&self, buffer: &mut Buffer, first: u16, count: u16, before: bool) -> usize {
        let list = self.glyphs.part(usize::from(first) * 2, usize::from(count) * 2).unwrap_or_default();
        if !buffer.grow(list.len()) {
            return 0;
        }
        let is_after = !before && buffer.idx < buffer.len();
        if is_after {
            // Primero el propio glifo y después los nuevos, que heredan sus datos.
            buffer.output_glyph(buffer.cur().code);
        }
        for code in u16s(list) {
            buffer.output_glyph(code.into());
            if let (Some(gdef), Some(info)) = (self.gdef, buffer.last_written()) {
                info.glyph_props = glyph_props(gdef, code) | info.glyph_props & glyph::PRESERVE;
            }
        }
        if is_after {
            buffer.skip_glyph();
        }
        list.len() / 2
    }
}

impl Transition for Insertion<'_> {
    const IN_PLACE: bool = false;

    fn acts(&self, _: &Buffer, entry: &Entry) -> bool {
        entry.flags & (Insertion::CURRENT_COUNT | Insertion::MARKED_COUNT) != 0 && entry.data != [NONE; 2]
    }

    fn apply(&mut self, buffer: &mut Buffer, entry: &Entry) {
        let here = buffer.before_len();
        if entry.data[1] != NONE {
            buffer.move_to(self.mark);
            let count = entry.flags & Insertion::MARKED_COUNT;
            let inserted = self.insert(buffer, entry.data[1], count, entry.flags & Insertion::MARKED_BEFORE != 0);
            buffer.move_to(here + inserted);
            buffer.unsafe_to_break_around(self.mark, buffer.idx + 1);
        }
        if entry.flags & Insertion::SET_MARK != 0 {
            self.mark = here;
        }
        if entry.data[0] != NONE {
            let here = buffer.before_len();
            let count = (entry.flags & Insertion::CURRENT_COUNT) >> 5;
            let inserted = self.insert(buffer, entry.data[0], count, entry.flags & Insertion::CURRENT_BEFORE != 0);
            // Si la máquina no avanza, lo siguiente que ve es lo que acaba de insertar.
            let stays = entry.flags & crate::tables::aat::DONT_ADVANCE != 0;
            buffer.move_to(if stays { here } else { here + inserted });
        }
    }
}

/// Las etiquetas de idioma de la tabla `ltag`.
fn read_languages(ltag: &[u8]) -> Vec<String> {
    let count = ltag.offset32_at(8).unwrap_or(0);
    (0..count)
        .map_while(|i| {
            let (offset, len) = (ltag.offset16_at(12 + i * 4)?, ltag.offset16_at(14 + i * 4)?);
            Some(String::from_utf8_lossy(ltag.part(offset, len)?).into_owned())
        })
        .collect()
}
