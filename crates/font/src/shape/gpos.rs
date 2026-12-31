//! `GPOS`: ajustar dónde va cada glifo. Kerning, marcas sobre sus bases y letras cursivas que se enlazan a distinta
//! altura.

use super::apply::Apply;
use super::buffer::{Attachment, Buffer, GlyphPosition};
use super::props::glyph;
use crate::bytes::Read;
use crate::tables::otl::{class, coverage, flag};

/// Punto de enganche de un glifo.
#[derive(Clone, Copy)]
struct Anchor {
    x: f32,
    y: f32,
}

impl<'a> Apply<'a> {
    /// Aplica una subtabla de colocación al glifo actual. `None` si no le afecta.
    pub fn position(&mut self, kind: u16, at: usize) -> Option<()> {
        match kind {
            1 => self.single_adjustment(at),
            2 => self.pair_adjustment(at),
            3 => self.cursive_attachment(at),
            4 => self.mark_to_base(at),
            5 => self.mark_to_ligature(at),
            6 => self.mark_to_mark(at),
            7 => self.sequence_context(at),
            8 => self.chained_context(at),
            _ => None,
        }
    }

    fn single_adjustment(&mut self, at: usize) -> Option<()> {
        let table: &'a [u8] = self.table.data.tail(at)?;
        let index = coverage(table.tail(table.offset16_at(2)?)?, self.buffer.cur().code as u16)?;
        let format = table.u16_at(4)?;
        let value = match table.u16_at(0)? {
            1 => table.tail(6)?,
            2 if index < table.u16_at(6)? => table.tail(8 + usize::from(index) * value_size(format))?,
            _ => return None,
        };
        self.adjust(self.buffer.idx, format, value, table);
        self.buffer.idx += 1;
        Some(())
    }

    fn pair_adjustment(&mut self, at: usize) -> Option<()> {
        let table: &'a [u8] = self.table.data.tail(at)?;
        let idx = self.buffer.idx;
        let first = self.buffer.info[idx].code as u16;
        let index = coverage(table.tail(table.offset16_at(2)?)?, first)?;
        let next = self.next(&self.input_scan(), idx)?;
        let second = self.buffer.info[next].code as u16;
        let formats = [table.u16_at(4)?, table.u16_at(6)?];
        let (first_size, size) = (value_size(formats[0]), value_size(formats[0]) + value_size(formats[1]));
        let (values, base) = match table.u16_at(0)? {
            1 => {
                let set = table.tail(table.offset16_at(10 + usize::from(index) * 2).filter(|o| *o != 0)?)?;
                let find = |r: &[u8]| Some(second.cmp(&r.u16_at(0)?));
                let (_, record) = crate::bytes::binary_search(set.tail(2)?, set.offset16_at(0)?, 2 + size, find)?;
                (&record[2..], set)
            }
            2 => {
                let first = class(table.tail(table.offset16_at(8)?)?, first);
                let second = class(table.tail(table.offset16_at(10)?)?, second);
                let (rows, columns) = (table.u16_at(12)?, table.u16_at(14)?);
                if first >= rows || second >= columns {
                    return None;
                }
                let cell = usize::from(first) * usize::from(columns) + usize::from(second);
                (table.part(16 + cell * size, size)?, table)
            }
            _ => return None,
        };
        let moved =
            self.adjust(idx, formats[0], values, base) | self.adjust(next, formats[1], &values[first_size..], base);
        // Si el segundo también lleva ajuste, no puede ser el primero de otra pareja.
        let has_second = formats[1] != 0;
        if moved || has_second {
            self.buffer.unsafe_to_break(idx, next + if has_second { 2 } else { 1 });
        }
        self.buffer.idx = next + usize::from(has_second);
        Some(())
    }

    /// Suma un ajuste a la posición de un glifo. Verdadero si ha cambiado algo.
    fn adjust(&mut self, i: usize, format: u16, value: &[u8], base: &[u8]) -> bool {
        // Desplazamiento en x e y y avance en x e y; después, en el mismo orden, sus variaciones.
        let mut deltas = [0.0; 4];
        let mut at = 0;
        for bit in 0..8 {
            if format & 1 << bit == 0 {
                continue;
            }
            deltas[bit % 4] += if bit < 4 {
                f32::from(value.i16_at(at).unwrap_or(0))
            } else {
                self.variation(base, value.offset16_at(at).unwrap_or(0))
            };
            at += 2;
        }
        let [x, y, advance, _] = deltas;
        let position = &mut self.buffer.pos[i];
        position.x += x;
        position.y += y;
        position.advance += advance;
        x != 0.0 || y != 0.0 || advance != 0.0
    }

    /// Lo que varía un valor según una tabla Device, contada desde `base`.
    fn variation(&self, base: &[u8], offset: usize) -> f32 {
        const VARIATION_INDEX: u16 = 0x8000;
        if offset == 0 || self.scalars.is_empty() {
            return 0.0;
        }
        // Los otros formatos corrigen el redondeo a tamaños concretos en pantallas sin suavizado: aquí no se redondea.
        let find = || {
            let device = base.tail(offset).filter(|d| d.u16_at(4) == Some(VARIATION_INDEX))?;
            Some(self.gdef?.store.as_ref()?.delta(device.u16_at(0)?, device.u16_at(2)?, self.scalars))
        };
        find().unwrap_or(0.0)
    }

    fn anchor(&self, table: &[u8]) -> Option<Anchor> {
        let mut anchor = Anchor { x: table.i16_at(2)?.into(), y: table.i16_at(4)?.into() };
        if table.u16_at(0)? == 3 {
            anchor.x += self.variation(table, table.offset16_at(6)?);
            anchor.y += self.variation(table, table.offset16_at(8)?);
        }
        Some(anchor)
    }

    /// Enlaza la salida de una letra con la entrada de la siguiente.
    fn cursive_attachment(&mut self, at: usize) -> Option<()> {
        let table: &'a [u8] = self.table.data.tail(at)?;
        let covered = table.tail(table.offset16_at(2)?)?;
        // Dos anclas por glifo: por dónde se entra y por dónde se sale.
        let find = |code: u32, field: usize| {
            let index = coverage(covered, code as u16)?;
            let offset = table.offset16_at(6 + usize::from(index) * 4 + field).filter(|o| *o != 0)?;
            (index < table.u16_at(4)?).then(|| table.tail(offset)).flatten()
        };
        let j = self.buffer.idx;
        let entry = find(self.buffer.info[j].code, 0)?;
        let i = self.previous(&self.input_scan(), j)?;
        let exit = find(self.buffer.info[i].code, 2)?;
        let (entry, exit) = (self.anchor(entry)?, self.anchor(exit)?);
        self.buffer.unsafe_to_break(i, j + 1);

        // En horizontal, una letra acaba justo donde empieza la otra.
        let pos = &mut self.buffer.pos;
        if self.buffer.right_to_left {
            let d = exit.x + pos[i].x;
            pos[i].advance -= d;
            pos[i].x -= d;
            pos[j].advance = entry.x + pos[j].x;
        } else {
            pos[i].advance = exit.x + pos[i].x;
            let d = entry.x + pos[j].x;
            pos[j].advance -= d;
            pos[j].x -= d;
        }
        // En vertical, una de las dos manda y la otra la sigue. Con esta bandera, la última de la cadena está en su
        // sitio y las demás suben o bajan.
        let last_is_fixed = self.props as u16 & flag::RIGHT_TO_LEFT != 0;
        let (child, parent, y) = if last_is_fixed { (i, j, entry.y - exit.y) } else { (j, i, exit.y - entry.y) };
        reverse_chain(pos, child, parent);
        pos[child].attachment = Attachment::Cursive;
        pos[child].attached_to = (parent as isize - child as isize) as i16;
        pos[child].y = y;
        if pos[parent].attached_to == -pos[child].attached_to {
            // Dos letras no pueden seguirse la una a la otra.
            pos[parent].attached_to = 0;
            pos[parent].y = 0.0;
        }
        self.buffer.idx += 1;
        Some(())
    }

    fn mark_to_base(&mut self, at: usize) -> Option<()> {
        let table: &'a [u8] = self.table.data.tail(at)?;
        let mark = coverage(table.tail(table.offset16_at(2)?)?, self.buffer.cur().code as u16)?;
        let bases = table.tail(table.offset16_at(4)?)?;
        let is_base = |b: &Buffer, i: usize| starts_sequence(b, i) || coverage(bases, b.info[i].code as u16).is_some();
        let base = self.find_base(is_base)?;
        let index = coverage(bases, self.buffer.info[base].code as u16)?;
        let columns = table.offset16_at(6)?;
        let rows = table.tail(table.offset16_at(10)?)?;
        self.attach(table.tail(table.offset16_at(8)?)?, mark, rows, index.into(), columns, base)
    }

    fn mark_to_ligature(&mut self, at: usize) -> Option<()> {
        let table: &'a [u8] = self.table.data.tail(at)?;
        let mark = coverage(table.tail(table.offset16_at(2)?)?, self.buffer.cur().code as u16)?;
        let base = self.find_base(|_, _| true)?;
        let index = coverage(table.tail(table.offset16_at(4)?)?, self.buffer.info[base].code as u16)?;
        let columns = table.offset16_at(6)?;
        let ligatures = table.tail(table.offset16_at(10)?)?;
        let rows = ligatures.tail(ligatures.offset16_at(2 + usize::from(index) * 2)?)?;
        let count = rows.offset16_at(0)?;
        // La marca recuerda sobre qué letra iba. Si no es de esta ligadura, va sobre la última.
        let (this, ligature) = (self.buffer.cur().ligature, self.buffer.info[base].ligature);
        let is_own = ligature.id() != 0 && ligature.id() == this.id() && this.component() > 0;
        let row = if is_own { count.min(this.component().into()) } else { count }.checked_sub(1)?;
        self.attach(table.tail(table.offset16_at(8)?)?, mark, rows, row, columns, base)
    }

    fn mark_to_mark(&mut self, at: usize) -> Option<()> {
        let table: &'a [u8] = self.table.data.tail(at)?;
        let mark = coverage(table.tail(table.offset16_at(2)?)?, self.buffer.cur().code as u16)?;
        const IGNORE: u32 = (flag::IGNORE_BASES | flag::IGNORE_LIGATURES | flag::IGNORE_MARKS) as u32;
        let scan = self.scan_with(self.props & !IGNORE);
        let other = self.previous(&scan, self.buffer.idx)?;
        let info = &self.buffer.info[other];
        if info.glyph_props & glyph::MARK == 0 {
            return None;
        }
        let (a, b) = (self.buffer.cur().ligature, info.ligature);
        let same_letter = if a.id() == b.id() {
            a.id() == 0 || a.component() == b.component()
        } else {
            // Una de las dos marcas puede ser ella misma una ligadura de marcas.
            (a.id() > 0 && a.component() == 0) || (b.id() > 0 && b.component() == 0)
        };
        if !same_letter {
            return None;
        }
        let index = coverage(table.tail(table.offset16_at(4)?)?, info.code as u16)?;
        let columns = table.offset16_at(6)?;
        let rows = table.tail(table.offset16_at(10)?)?;
        self.attach(table.tail(table.offset16_at(8)?)?, mark, rows, index.into(), columns, other)
    }

    /// La base a la que se engancha el glifo actual. Recuerda hasta dónde ha buscado para no repetirlo con cada marca.
    fn find_base(&mut self, is_base: impl Fn(&Buffer, usize) -> bool) -> Option<usize> {
        let idx = self.buffer.idx;
        if self.last_base_until > idx {
            (self.last_base_until, self.last_base) = (0, None);
        }
        // La base es cualquier glifo que no sea otra marca.
        let scan = self.scan_with(flag::IGNORE_MARKS.into());
        let found = (self.last_base_until..idx)
            .rev()
            .find(|i| self.is_visible(&scan, &self.buffer.info[*i]) && is_base(self.buffer, *i));
        self.last_base = found.or(self.last_base);
        self.last_base_until = idx;
        self.last_base
    }

    /// Hace coincidir el ancla de la marca actual con la de `base` para la clase de esa marca.
    fn attach(
        &mut self,
        marks: &'a [u8],
        mark: u16,
        rows: &'a [u8],
        row: usize,
        columns: usize,
        base: usize,
    ) -> Option<()> {
        let record = marks.part(2 + usize::from(mark) * 4, 4)?;
        let column = record.offset16_at(0)?;
        if mark >= marks.u16_at(0)? || column >= columns || row >= rows.offset16_at(0)? {
            return None;
        }
        let mark_anchor = self.anchor(marks.tail(record.offset16_at(2)?)?)?;
        let offset = rows.offset16_at(2 + (row * columns + column) * 2).filter(|o| *o != 0)?;
        let base_anchor = self.anchor(rows.tail(offset)?)?;
        let idx = self.buffer.idx;
        self.buffer.unsafe_to_break(base, idx + 1);
        // La altura queda fijada: si otra regla sube o baja después la letra, la marca no la sigue. De lado sí, y por
        // eso se calcula al final, en `resolve_attachments`.
        let height = self.height(base);
        let position = &mut self.buffer.pos[idx];
        position.x = base_anchor.x - mark_anchor.x;
        position.y = base_anchor.y - mark_anchor.y + height;
        position.attachment = Attachment::Mark;
        position.attached_to = i16::try_from(base as isize - idx as isize).unwrap_or(0);
        self.buffer.idx += 1;
        Some(())
    }

    /// Lo que está subido un glifo ahora mismo: lo suyo y lo de las letras de las que cuelga.
    fn height(&mut self, glyph: usize) -> f32 {
        let (mut i, mut height) = (glyph, self.buffer.pos[glyph].y);
        while self.buffer.pos[i].attachment == Attachment::Cursive
            && self.buffer.pos[i].attached_to != 0
            && self.buffer.spend(1)
        {
            i = (i as isize + isize::from(self.buffer.pos[i].attached_to)) as usize;
            height += self.buffer.pos[i].y;
        }
        height
    }
}

fn value_size(format: u16) -> usize {
    (format & 0xff).count_ones() as usize * 2
}

/// Falso si el glifo es la segunda o siguiente parte de otro que se partió: las marcas van sobre la primera.
fn starts_sequence(buffer: &Buffer, i: usize) -> bool {
    let info = &buffer.info[i];
    if info.glyph_props & glyph::MULTIPLIED == 0 || info.ligature.component() == 0 || i == 0 {
        return true;
    }
    let previous = &buffer.info[i - 1];
    previous.glyph_props & glyph::MARK != 0
        || previous.glyph_props & glyph::MULTIPLIED == 0
        || previous.ligature.id() != info.ligature.id()
        || previous.ligature.component() + 1 != info.ligature.component()
}

/// Invierte una cadena de letras enlazadas para que cuelgue de `parent`. Si `parent` está en la cadena, se corta ahí.
fn reverse_chain(pos: &mut [GlyphPosition], start: usize, parent: usize) {
    let mut links = Vec::new();
    let mut i = start;
    while pos[i].attached_to != 0 && pos[i].attachment == Attachment::Cursive {
        let link = pos[i].attached_to;
        pos[i].attached_to = 0;
        let j = (i as isize + isize::from(link)) as usize;
        if j == parent {
            break;
        }
        links.push((i, j, link, pos[i].y));
        i = j;
    }
    for (_, j, link, y) in links {
        pos[j].y = -y;
        pos[j].attached_to = -link;
        pos[j].attachment = Attachment::Cursive;
    }
}

/// Suma a cada glifo enganchado la posición de aquel al que va enganchado: a las letras enlazadas, la altura; a las
/// marcas, que la tienen desde que se engancharon, lo de lado.
pub(crate) fn resolve_attachments(buffer: &mut Buffer) {
    let right_to_left = buffer.right_to_left;
    let pos = &mut buffer.pos;
    if pos.iter().all(|p| p.attached_to == 0) {
        return;
    }
    // Lo que ha avanzado el lápiz antes de cada glifo.
    let mut pen = Vec::with_capacity(pos.len() + 1);
    pen.push(0.0);
    for p in pos.iter() {
        pen.push(pen[pen.len() - 1] + f64::from(p.advance));
    }
    let count = pos.len();
    let mut path = Vec::new();
    for step in 0..count {
        // Se sube por la cadena hasta uno que no cuelgue de nadie y se resuelve desde ahí hacia abajo.
        let mut i = if right_to_left { count - 1 - step } else { step };
        while pos[i].attached_to != 0 {
            let j = i as isize + isize::from(pos[i].attached_to);
            pos[i].attached_to = 0;
            let Some(j) = usize::try_from(j).ok().filter(|j| *j < count) else { break };
            path.push((i, j));
            i = j;
        }
        while let Some((i, j)) = path.pop() {
            if pos[i].attachment == Attachment::Cursive {
                pos[i].y += pos[j].y;
            } else {
                // El ancla se cuenta desde el origen de la base, pero el lápiz ya está en el de la marca.
                let distance = if right_to_left { pen[i + 1] - pen[j + 1] } else { pen[j] - pen[i] };
                pos[i].x += pos[j].x + distance as f32;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chain(links: &[(i16, f32)]) -> Vec<GlyphPosition> {
        links
            .iter()
            .map(|(attached_to, y)| GlyphPosition {
                attached_to: *attached_to,
                y: *y,
                attachment: if *attached_to == 0 { Attachment::None } else { Attachment::Cursive },
                ..Default::default()
            })
            .collect()
    }

    #[test]
    fn una_cadena_se_da_la_vuelta() {
        // 0 cuelga de 1 y 1 de 2. Al colgar 0 de otro sitio, 2 pasa a colgar de 1 y 1 de 0.
        let mut pos = chain(&[(1, 10.0), (1, 5.0), (0, 0.0), (0, 0.0)]);
        reverse_chain(&mut pos, 0, 3);
        assert_eq!(
            pos.iter().map(|p| (p.attached_to, p.y)).collect::<Vec<_>>(),
            [(0, 10.0), (-1, -10.0), (-1, -5.0), (0, 0.0)]
        );
    }

    #[test]
    fn las_marcas_siguen_a_su_base() {
        let mut buffer = Buffer::default();
        buffer.pos = chain(&[(0, 0.0); 3]);
        for (p, advance) in buffer.pos.iter_mut().zip([500.0, 0.0, 0.0]) {
            p.advance = advance;
        }
        // La primera marca va sobre la letra y la segunda sobre la primera. La altura ya la tienen.
        for (p, x) in buffer.pos[1..].iter_mut().zip([250.0, 0.0]) {
            (p.attached_to, p.attachment) = (-1, Attachment::Mark);
            (p.x, p.y) = (x, 100.0);
        }
        resolve_attachments(&mut buffer);
        assert_eq!((buffer.pos[1].x, buffer.pos[1].y), (-250.0, 100.0));
        assert_eq!((buffer.pos[2].x, buffer.pos[2].y), (-250.0, 100.0));
    }
}
