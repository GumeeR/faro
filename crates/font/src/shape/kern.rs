//! Kerning con las tablas `kern` y `kerx`: acercar o separar parejas de letras.
//!
//! `kern` tiene dos cabeceras, la de Microsoft y la de Apple, y `kerx` es la versión de 32 bits de esta última. Las
//! tres guardan subtablas con los mismos formatos: lista de parejas, máquina de estados, tabla por clases y, en `kerx`,
//! enganche de marcas por puntos de la tabla `ankr`.

use std::sync::OnceLock;

use super::aat::{Transition, drive};
use super::buffer::{Attachment, Buffer, GlyphInfo};
use super::is_invisible;
use super::props::glyph;
use crate::bytes::{Bytes, Read, binary_search};
use crate::tables::aat::{Ankr, DELETED, Entry, GlyphSet, MAX_SUBTABLES, Machine, Wakers, lookup};
use crate::tables::otl::Interest;

/// `kern` o `kerx`.
pub(crate) struct Kerning {
    subtables: Vec<Subtable>,
}

struct Subtable {
    /// Mueve los glifos en vertical en vez de acercarlos.
    cross_stream: bool,
    backwards: bool,
    kind: Kind,
    /// Glifos que le interesan.
    glyphs: OnceLock<Glyphs>,
}

/// Con qué glifos hace algo una subtabla.
enum Glyphs {
    /// Los que sacan de su reposo a la máquina.
    Wakers(Wakers),
    /// Los que son los primeros de alguna pareja y los que son los segundos.
    Pairs(GlyphSet, GlyphSet),
    /// No se sabe: hay que mirar la tabla.
    Any,
}

enum Kind {
    /// Lista ordenada de `count` parejas.
    Pairs { list: Bytes, count: usize },
    /// Máquina que apunta glifos en una pila y luego los mueve.
    Machine { machine: Machine, values: usize, extended: bool },
    /// Tabla con una fila por clase del primero y una columna por clase del segundo. Los desplazamientos se cuentan
    /// desde el principio de la subtabla, así que se guarda entera y cuánto ocupa su cabecera.
    Classes { data: Bytes, header: usize, extended: bool },
    /// Lo mismo con las clases y los valores en bytes.
    Bytes(Bytes),
    /// Máquina que engancha marcas a puntos de `ankr`.
    Anchors { machine: Machine, actions: usize },
    /// Tabla por clases con índices y valores de 32 bits.
    Long(Bytes),
}

impl Kerning {
    pub fn parse_kern(data: &Bytes) -> Option<Kerning> {
        let is_apple = data.u16_at(0)? == 1;
        let (mut at, count) = if is_apple { (8, data.offset32_at(4)?) } else { (4, data.offset16_at(2)?) };
        let mut subtables = Vec::new();
        for i in 0..count.min(MAX_SUBTABLES) {
            let (len, flags, header) = if is_apple {
                (data.offset32_at(at)?, data.u16_at(at + 4)?, 8)
            } else {
                (data.offset16_at(at + 2)?, data.u16_at(at + 4)?, 6)
            };
            // En las fuentes con más parejas de las que caben en 16 bits la longitud está cortada: la última llega al
            // final.
            let end = if i + 1 == count { data.len() } else { at.saturating_add(len).min(data.len()) };
            let body = data.slice(at + header..end)?;
            let (is_horizontal, cross_stream, is_variation, format) = if is_apple {
                (flags & 0x8000 == 0, flags & 0x4000 != 0, flags & 0x2000 != 0, flags & 0xff)
            } else {
                // El bit 1 marca las que dan mínimos en vez de ajustes; nadie las usa y Chromium tampoco las distingue.
                (flags & 1 != 0, flags & 4 != 0, false, flags >> 8)
            };
            let kind = match format {
                0 => Some(Kind::Pairs { count: body.offset16_at(0)?, list: body.slice(8..body.len())? }),
                1 if is_apple => machine(&body, false),
                2 => Some(Kind::Classes { data: data.slice(at..end)?, header, extended: false }),
                3 if is_apple => Some(Kind::Bytes(body)),
                _ => None,
            };
            if let Some(kind) = kind.filter(|_| is_horizontal && !is_variation) {
                subtables.push(Subtable { cross_stream, backwards: false, kind, glyphs: OnceLock::new() });
            }
            if len == 0 {
                break;
            }
            at += len;
        }
        Some(Kerning { subtables })
    }

    pub fn parse_kerx(data: &Bytes) -> Option<Kerning> {
        const HEADER: usize = 12;
        let mut subtables = Vec::new();
        let mut at = 8;
        for _ in 0..data.offset32_at(4)?.min(MAX_SUBTABLES) {
            let Some((len, flags)) = data.offset32_at(at).zip(data.u32_at(at + 4)) else { break };
            let end = at.saturating_add(len).min(data.len());
            let Some(whole) = data.slice(at..end).filter(|d| d.len() >= HEADER) else { break };
            let body = whole.slice(HEADER..whole.len())?;
            // Las variaciones por ejes de estas subtablas nunca han llegado a definirse.
            let (is_vertical, is_variation) =
                (flags & 0x8000_0000 != 0, flags & 0x2000_0000 != 0 || data.u32_at(at + 8)? > 0);
            let kind = match flags & 0xff {
                0 => Some(Kind::Pairs { count: body.offset32_at(0)?, list: body.slice(16..body.len())? }),
                1 => machine(&body, true),
                2 => Some(Kind::Classes { data: whole, header: HEADER, extended: true }),
                4 => Machine::parse(body, true, 1).and_then(|m| {
                    // Los dos bits altos dicen de dónde salen los puntos: solo se usan los de `ankr`.
                    let action = m.data.u32_at(m.header_len())?;
                    (action >> 30 == 1).then_some(Kind::Anchors { machine: m, actions: (action & 0xff_ffff) as usize })
                }),
                6 => Some(Kind::Long(whole)),
                _ => None,
            };
            if let Some(kind) = kind.filter(|_| !is_vertical && !is_variation) {
                let (cross_stream, backwards) = (flags & 0x4000_0000 != 0, flags & 0x1000_0000 != 0);
                subtables.push(Subtable { cross_stream, backwards, kind, glyphs: OnceLock::new() });
            }
            at = end;
        }
        Some(Kerning { subtables })
    }

    /// Verdadero si alguna subtabla es una máquina: en ese caso también coloca las marcas.
    pub fn has_state_machine(&self) -> bool {
        self.subtables.iter().any(|s| matches!(s.kind, Kind::Machine { .. }))
    }

    pub fn has_cross_stream(&self) -> bool {
        self.subtables.iter().any(|s| s.cross_stream)
    }

    /// Ajusta las posiciones. `mask` son los bits de la característica `kern`; cero si está desactivada.
    pub fn apply(&self, buffer: &mut Buffer, ankr: Option<&Ankr>, mask: u32) {
        let mut is_reversed = false;
        let mut seen_cross_stream = false;
        for subtable in &self.subtables {
            let glyphs = subtable.glyphs.get_or_init(|| subtable.find_glyphs());
            if let Glyphs::Wakers(Wakers { glyphs: set, .. }) | Glyphs::Pairs(set, _) = glyphs
                && !buffer.info.iter().any(|i| set.contains(i.code))
            {
                continue;
            }
            if subtable.cross_stream && !seen_cross_stream {
                // Un desplazamiento vertical arrastra a los glifos que siguen: todos se encadenan con el anterior.
                seen_cross_stream = true;
                let link = if buffer.right_to_left { 1 } else { -1 };
                for pos in &mut buffer.pos {
                    (pos.attachment, pos.attached_to) = (Attachment::Cursive, link);
                }
            }
            let reverse = subtable.backwards != buffer.right_to_left;
            if reverse != is_reversed {
                buffer.reverse();
                is_reversed = reverse;
            }
            subtable.apply(glyphs, buffer, ankr, mask);
        }
        if is_reversed {
            buffer.reverse();
        }
    }
}

impl Kerning {
    /// Qué tiene que ver un glifo con lo que le sigue.
    pub fn interest(&self, glyph: u16, right_to_left: bool) -> Interest {
        let interest =
            |subtable: &Subtable| match (&subtable.kind, subtable.glyphs.get_or_init(|| subtable.find_glyphs())) {
                // Todos los glifos se encadenan unos con otros.
                _ if subtable.cross_stream => Interest::Context,
                (Kind::Machine { machine, .. } | Kind::Anchors { machine, .. }, _) => {
                    let reverse = subtable.backwards != right_to_left;
                    let rests = machine.rests_after(glyph.into(), reverse, |entry| subtable.kind.acts(entry));
                    if rests { Interest::None } else { Interest::Context }
                }
                (_, Glyphs::Pairs(left, right)) if !left.contains(glyph.into()) && !right.contains(glyph.into()) => {
                    Interest::None
                }
                _ => Interest::Pair,
            };
        self.subtables.iter().map(interest).max().unwrap_or(Interest::None)
    }
}

impl Kind {
    /// Verdadero si una transición de una máquina mueve algún glifo.
    fn acts(&self, entry: &Entry) -> bool {
        match self {
            Kind::Machine { extended: false, .. } => entry.flags & MachineKerner::OFFSET != 0,
            _ => entry.data[0] != NO_ACTION,
        }
    }
}

/// Índice de una transición de `kerx` que no hace nada.
const NO_ACTION: u16 = 0xffff;

/// El comienzo del formato 1: una máquina y, detrás, dónde están los valores.
fn machine(body: &Bytes, extended: bool) -> Option<Kind> {
    let machine = Machine::parse(body.clone(), extended, usize::from(extended))?;
    let at = machine.header_len();
    let values = if extended { body.offset32_at(at)? } else { body.offset16_at(at)? };
    Some(Kind::Machine { machine, values, extended })
}

impl Subtable {
    fn apply(&self, glyphs: &Glyphs, buffer: &mut Buffer, ankr: Option<&Ankr>, mask: u32) {
        match (&self.kind, glyphs) {
            (Kind::Machine { machine, values, extended }, Glyphs::Wakers(wakers)) => {
                if mask != 0 || self.cross_stream {
                    let (extended, cross_stream) = (*extended, self.cross_stream);
                    let mut kerner = MachineKerner {
                        data: &machine.data,
                        values: *values,
                        extended,
                        cross_stream,
                        mask,
                        stack: Vec::new(),
                    };
                    drive(machine, wakers, buffer, &mut kerner);
                }
            }
            (Kind::Anchors { machine, actions }, Glyphs::Wakers(wakers)) => {
                if let Some(ankr) = ankr {
                    let mut anchorer = Anchorer { data: &machine.data, actions: *actions, ankr, mark: None };
                    drive(machine, wakers, buffer, &mut anchorer);
                }
            }
            // Las tablas por parejas solo saben ir de izquierda a derecha.
            _ if mask != 0 && !self.backwards => self.kern_pairs(glyphs, buffer, mask),
            _ => {}
        }
    }

    fn find_glyphs(&self) -> Glyphs {
        match &self.kind {
            Kind::Machine { machine, .. } => {
                Glyphs::Wakers(machine.wakers(|e| self.kind.acts(e) || e.flags & MachineKerner::PUSH != 0))
            }
            Kind::Anchors { machine, .. } => {
                Glyphs::Wakers(machine.wakers(|e| self.kind.acts(e) || e.flags & Anchorer::MARK != 0))
            }
            Kind::Pairs { list, count } => {
                let (mut left, mut right) = (GlyphSet::default(), GlyphSet::default());
                for pair in list.as_chunks::<6>().0.iter().take(*count) {
                    left.insert(u16::from_be_bytes([pair[0], pair[1]]));
                    right.insert(u16::from_be_bytes([pair[2], pair[3]]));
                }
                Glyphs::Pairs(left, right)
            }
            _ => Glyphs::Any,
        }
    }

    /// Ajuste entre dos glifos seguidos.
    fn pair(&self, left: u16, right: u16) -> Option<f32> {
        let value = match &self.kind {
            Kind::Pairs { list, count } => {
                let pair = u32::from(left) << 16 | u32::from(right);
                binary_search(list, *count, 6, |p| Some(pair.cmp(&p.u32_at(0)?)))?.1.i16_at(4)?.into()
            }
            Kind::Classes { data, header, extended: true } => {
                let field = |i: usize| data.offset32_at(header + i * 4);
                let class = |table: usize, g| lookup(data.tail(table)?, g, 2)?.offset16_at(0);
                // Las clases ya vienen multiplicadas: su suma es el desplazamiento del valor en bytes, aunque HarfBuzz
                // la haya tomado mucho tiempo por un índice.
                let (row, column) = (class(field(1)?, left).unwrap_or(0), class(field(2)?, right).unwrap_or(0));
                data.i16_at(field(3)? + row + column)?.into()
            }
            Kind::Classes { data, header, extended: false } => {
                let field = |i: usize| data.offset16_at(header + i * 2);
                let class = |table: usize, g: u16| {
                    let i = usize::from(g).checked_sub(data.offset16_at(table)?)?;
                    (i < data.offset16_at(table + 2)?).then(|| data.offset16_at(table + 4 + i * 2)).flatten()
                };
                // Las clases ya vienen multiplicadas: su suma es el desplazamiento del valor.
                let at = class(field(1)?, left).unwrap_or(0) + class(field(2)?, right).unwrap_or(0);
                (at >= field(3)?).then(|| data.i16_at(at)).flatten()?.into()
            }
            Kind::Bytes(data) => {
                let (glyphs, values) = (data.offset16_at(0)?, usize::from(data.u8_at(2)?));
                let (rows, columns) = (usize::from(data.u8_at(3)?), usize::from(data.u8_at(4)?));
                let (l, r) = (usize::from(left), usize::from(right));
                if l >= glyphs || r >= glyphs {
                    return None;
                }
                let classes = 6 + values * 2;
                let (row, column) = (data.u8_at(classes + l)?, data.u8_at(classes + glyphs + r)?);
                let (row, column) = (usize::from(row), usize::from(column));
                if row >= rows || column >= columns {
                    return None;
                }
                let index = usize::from(data.u8_at(classes + glyphs * 2 + row * columns + column)?);
                (index < values).then(|| data.i16_at(6 + index * 2)).flatten()?.into()
            }
            Kind::Long(data) => {
                let is_long = data.u32_at(12)? & 1 != 0;
                let size = if is_long { 4 } else { 2 };
                let index = |at: usize, g| -> Option<usize> {
                    let value = lookup(data.tail(data.offset32_at(at)?)?, g, size)?;
                    if is_long { value.offset32_at(0) } else { value.offset16_at(0) }
                };
                let cell =
                    index(20, left).unwrap_or(0).checked_add(index(24, right).unwrap_or(0))?.checked_mul(size)?;
                let at = data.offset32_at(28)?.checked_add(cell)?;
                if is_long { data.i32_at(at)? as f32 } else { data.i16_at(at)?.into() }
            }
            Kind::Machine { .. } | Kind::Anchors { .. } => return None,
        };
        (value != 0.0).then_some(value)
    }

    /// Recorre las parejas de letras saltándose las marcas y los caracteres invisibles. Lo que absorbe una ligadura de
    /// `morx` no se salta: tras una ligadura no hay ajuste, y las fuentes cuentan con ello.
    fn kern_pairs(&self, glyphs: &Glyphs, buffer: &mut Buffer, mask: u32) {
        // Descartar una pareja mirando dos conjuntos cuesta mucho menos que no encontrarla en una lista de miles.
        let may_kern = |left: &GlyphInfo, right: &GlyphInfo| match glyphs {
            Glyphs::Pairs(first, second) => first.contains(left.code) && second.contains(right.code),
            _ => true,
        };
        let is_visible = |i: &GlyphInfo| i.glyph_props & glyph::MARK == 0 && (!is_invisible(i) || i.code == DELETED);
        let mut i = 0;
        while i < buffer.len() {
            let next = buffer.info[i + 1..].iter().position(is_visible).map(|steps| i + 1 + steps);
            let Some(j) = next.filter(|j| buffer.info[i].mask & buffer.info[*j].mask & mask != 0) else {
                i += 1;
                continue;
            };
            if may_kern(&buffer.info[i], &buffer.info[j])
                && let Some(value) = self.pair(buffer.info[i].code as u16, buffer.info[j].code as u16)
            {
                if self.cross_stream {
                    buffer.pos[j].y = value;
                } else {
                    // Medio ajuste a cada lado de la unión.
                    buffer.pos[i].advance += value / 2.0;
                    buffer.pos[j].advance += value / 2.0;
                    buffer.pos[j].x += value / 2.0;
                }
                buffer.unsafe_to_break(i, j + 1);
            }
            i = j;
        }
    }
}

/// Transiciones del formato 1.
struct MachineKerner<'a> {
    data: &'a [u8],
    values: usize,
    extended: bool,
    cross_stream: bool,
    mask: u32,
    stack: Vec<usize>,
}

impl MachineKerner<'_> {
    const PUSH: u16 = 0x8000;
    const RESET: u16 = 0x2000;
    /// En el formato antiguo, los bits que quedan son dónde están los valores.
    const OFFSET: u16 = 0x3fff;
    const MAX_DEPTH: usize = 8;

    /// Dónde empieza la lista de valores de una transición, si tiene.
    fn action(&self, entry: &Entry) -> Option<usize> {
        if self.extended {
            (entry.data[0] != NO_ACTION).then(|| self.values + usize::from(entry.data[0]) * 2)
        } else {
            Some(usize::from(entry.flags & MachineKerner::OFFSET)).filter(|offset| *offset != 0)
        }
    }
}

impl Transition for MachineKerner<'_> {
    const IN_PLACE: bool = true;

    fn acts(&self, _: &Buffer, entry: &Entry) -> bool {
        self.action(entry).is_some()
    }

    fn apply(&mut self, buffer: &mut Buffer, entry: &Entry) {
        if self.extended && entry.flags & MachineKerner::RESET != 0 {
            self.stack.clear();
        }
        if entry.flags & MachineKerner::PUSH != 0 {
            if self.stack.len() < MachineKerner::MAX_DEPTH {
                self.stack.push(buffer.idx);
            } else {
                self.stack.clear();
            }
        }
        let Some(mut at) = self.action(entry) else { return };
        // La lista de valores tiene que dar para toda la pila, aunque acabe antes. Es lo que exige HarfBuzz, y se nota:
        // en Waseem hay una lista de un solo valor al final de la tabla.
        if self.data.part(at, self.stack.len() * 2).is_none() {
            self.stack.clear();
        }
        while let Some(i) = self.stack.pop() {
            let value = self.data.i16_at(at).unwrap_or(1);
            at += 2;
            if let Some(info) = buffer.info.get(i) {
                let pos = &mut buffer.pos[i];
                // El bit más bajo no es parte del valor: dice que la lista acaba aquí.
                let amount = value & !1;
                if self.cross_stream {
                    if amount == i16::MIN {
                        // Vuelve a la línea base.
                        (pos.attachment, pos.attached_to, pos.y) = (Attachment::None, 0, 0.0);
                    } else if pos.attachment != Attachment::None {
                        pos.y += f32::from(amount);
                    }
                } else if info.mask & self.mask != 0 {
                    pos.advance += f32::from(amount);
                    pos.x += f32::from(amount);
                }
            }
            if value & 1 != 0 {
                break;
            }
        }
    }
}

/// Transiciones del formato 4: enganchar el glifo actual a uno marcado antes.
struct Anchorer<'a> {
    data: &'a [u8],
    actions: usize,
    ankr: &'a Ankr,
    mark: Option<usize>,
}

impl Anchorer<'_> {
    const MARK: u16 = 0x8000;

    fn attach(&self, buffer: &mut Buffer, action: u16) -> Option<()> {
        let (mark, idx) = (self.mark?, buffer.idx);
        let at = self.actions + usize::from(action) * 4;
        let (there, here) = (self.data.u16_at(at)?, self.data.u16_at(at + 2)?);
        let (x0, y0) = self.ankr.anchor(buffer.info.get(mark)?.code, there).unwrap_or_default();
        let (x1, y1) = self.ankr.anchor(buffer.info.get(idx)?.code, here).unwrap_or_default();
        let pos = &mut buffer.pos[idx];
        (pos.x, pos.y, pos.attachment) = (x0 - x1, y0 - y1, Attachment::Mark);
        pos.attached_to = i16::try_from(mark as isize - idx as isize).unwrap_or(0);
        Some(())
    }
}

impl Transition for Anchorer<'_> {
    const IN_PLACE: bool = true;

    fn acts(&self, _: &Buffer, entry: &Entry) -> bool {
        entry.data[0] != NO_ACTION
    }

    fn apply(&mut self, buffer: &mut Buffer, entry: &Entry) {
        if self.acts(buffer, entry) {
            self.attach(buffer, entry.data[0]);
        }
        if entry.flags & Anchorer::MARK != 0 {
            self.mark = Some(buffer.idx);
        }
    }
}
