//! Las pasadas de un JPEG. En una imagen secuencial cada componente se lee entero en una; en una progresiva, primero llegan los coeficientes
//! más suaves con poca precisión y las pasadas siguientes añaden detalle y bits.

use super::huffman::{Bits, Table};
use super::{Component, Frame, ZIGZAG, idct};
use crate::reader::Reader;
use crate::{Error, Result};

type Tables = [Option<Box<Table>>; 4];
/// La de los continuos y la de los alternos.
type Pair<'a> = (Option<&'a Table>, Option<&'a Table>);

/// Qué ha salido de una pasada.
pub(super) struct Scanned {
    /// Filas de unidades que se pueden enseñar.
    pub rows: usize,
    /// El archivo se acaba aquí.
    pub cut: bool,
}

/// La cabecera de una pasada.
pub(super) struct Scan {
    /// Número de componente, tabla de los continuos y tabla de los alternos.
    pub components: Vec<(usize, usize, usize)>,
    /// Primer y último coeficiente de la banda.
    first: usize,
    last: usize,
    /// Bit que se había leído ya y bit hasta el que llega esta pasada.
    high: u32,
    low: u32,
}

impl Scan {
    pub fn parse(data: &[u8], frame: &Frame) -> Result<Scan> {
        const BAD: Error = Error::Invalid("cabecera de una pasada de JPEG");
        let mut r = Reader::new(data);
        let count = r.u8()?;
        if !(1..=4).contains(&count) {
            return Err(BAD);
        }
        let mut components: Vec<(usize, usize, usize)> = Vec::new();
        for _ in 0..count {
            let [id, tables] = r.array()?;
            let index = frame.components.iter().position(|c| c.id == id).ok_or(BAD)?;
            let (dc, ac) = (usize::from(tables >> 4), usize::from(tables & 15));
            if components.iter().any(|c| c.0 == index) || dc > 3 || ac > 3 {
                return Err(BAD);
            }
            components.push((index, dc, ac));
        }
        let [first, last, bits] = r.array()?;
        let mut scan = Scan {
            components,
            first: first.into(),
            last: last.into(),
            high: u32::from(bits >> 4),
            low: u32::from(bits & 15),
        };
        if frame.progressive {
            let dc = scan.first == 0;
            // Los alternos van siempre de un componente en uno, y no se mezclan con los continuos.
            let bad_band = if dc { scan.last != 0 } else { scan.last < scan.first || scan.components.len() > 1 };
            if bad_band || scan.last > 63 || scan.low > 13 || (scan.high != 0 && scan.high != scan.low + 1) {
                return Err(BAD);
            }
        } else {
            // En una secuencial solo hay una banda posible, y muchos archivos escriben cualquier cosa aquí.
            (scan.first, scan.last, scan.high, scan.low) = (0, 63, 0, 0);
        }
        Ok(scan)
    }

    /// Las tablas de cada componente. Falla si falta alguna de las que va a usar.
    pub fn tables<'a>(&self, dc_tables: &'a Tables, ac_tables: &'a Tables) -> Result<Vec<Pair<'a>>> {
        const MISSING: Error = Error::Invalid("falta una tabla de Huffman de JPEG");
        let needs_dc = self.first == 0 && self.high == 0;
        let needs_ac = self.last > 0;
        let mut tables = Vec::new();
        for &(_, dc, ac) in &self.components {
            let dc = dc_tables[dc].as_deref();
            let ac = ac_tables[ac].as_deref();
            if (needs_dc && dc.is_none()) || (needs_ac && ac.is_none()) {
                return Err(MISSING);
            }
            tables.push((dc, ac));
        }
        Ok(tables)
    }

    /// Decodifica los datos que empiezan en `pos` y devuelve también dónde acaban.
    pub fn run(
        &self,
        frame: &mut Frame,
        tables: &[Pair<'_>],
        restart_interval: usize,
        data: &[u8],
        pos: usize,
    ) -> Result<(Scanned, usize)> {
        // Un componente solo se lee por bloques, sin relleno; varios, por unidades con todos sus bloques.
        let single = self.components.len() == 1;
        let (wide, high) = match self.components[..] {
            [(index, ..)] => (frame.components[index].blocks_wide, frame.components[index].blocks_high),
            _ => (frame.units_wide, frame.units_high),
        };
        let mut bits = Bits::new(data, pos);
        let mut state = State { predictions: [0; 4], zero_run: 0 };
        let (mut left, mut restarts, mut lost) = (restart_interval, 0u8, false);
        let mut finished = high;
        'rows: for y in 0..high {
            for x in 0..wide {
                if restart_interval > 0 && left == 0 {
                    bits.restart(restarts);
                    restarts = (restarts + 1) & 7;
                    (left, lost) = (restart_interval, false);
                    state = State { predictions: [0; 4], zero_run: 0 };
                }
                left = left.wrapping_sub(1);
                // Sin datos, lo que queda hasta el próximo reinicio es gris liso.
                if lost {
                    if bits.is_cut() {
                        finished = y;
                        break 'rows;
                    }
                    if !frame.progressive {
                        self.fill_gray(frame, single, x, y);
                    }
                    continue;
                }
                for (slot, &(index, ..)) in self.components.iter().enumerate() {
                    let c = &mut frame.components[index];
                    let (h, v) = if single { (1, 1) } else { (c.h, c.v) };
                    for by in 0..v {
                        for bx in 0..h {
                            let at = (y * v + by) * c.padded_wide + x * h + bx;
                            if frame.progressive {
                                let block = &mut c.coefficients[at];
                                self.progressive_block(&mut bits, tables[slot], &mut state, slot, block);
                            } else if let (Some(dc), Some(ac)) = tables[slot] {
                                sequential_block(&mut bits, dc, ac, &mut state.predictions[slot], c, at);
                            }
                        }
                    }
                }
                lost = bits.is_starved();
            }
        }
        let cut = lost && bits.is_cut();
        // Las filas de un componente suelto se cuentan en bloques; las de la imagen, en unidades.
        let mut rows = if single { finished / frame.components[self.components[0].0].v } else { finished };
        if frame.progressive || finished == high {
            rows = frame.units_high;
        }
        Ok((Scanned { rows, cut }, bits.end()))
    }

    fn fill_gray(&self, frame: &mut Frame, single: bool, x: usize, y: usize) {
        for &(index, ..) in &self.components {
            let c = &mut frame.components[index];
            let (h, v) = if single { (1, 1) } else { (c.h, c.v) };
            for i in 0..h * v {
                let at = (y * v + i / h) * c.padded_wide + x * h + i % h;
                let (start, stride) = sample_position(c, at);
                idct::flat_block(0, 1, &mut c.plane.samples[start..], stride);
            }
        }
    }

    fn progressive_block(
        &self,
        bits: &mut Bits,
        (dc, ac): Pair<'_>,
        state: &mut State,
        slot: usize,
        block: &mut [i16; 64],
    ) {
        match (self.first, self.high) {
            (0, 0) => {
                let Some(dc) = dc else { return };
                let value = &mut state.predictions[slot];
                *value = value.wrapping_add(bits.dc_difference(dc));
                block[0] = (*value << self.low) as i16;
            }
            (0, _) => block[0] |= (bits.take(1) << self.low) as i16,
            (_, 0) => {
                if let Some(ac) = ac {
                    self.first_ac(bits, ac, &mut state.zero_run, block);
                }
            }
            _ => {
                if let Some(ac) = ac {
                    self.refine_ac(bits, ac, &mut state.zero_run, block);
                }
            }
        }
    }

    /// Los primeros bits de una banda de alternos.
    fn first_ac(&self, bits: &mut Bits, table: &Table, zero_run: &mut u32, block: &mut [i16; 64]) {
        if *zero_run > 0 {
            *zero_run -= 1;
            return;
        }
        let mut k = self.first;
        while k <= self.last {
            let (zeros, size, value) = bits.ac(table);
            if size == 0 {
                if zeros < 15 {
                    // Este bloque y varios de los siguientes no tienen nada más.
                    *zero_run = (1 << zeros) - 1 + bits.take(zeros as u32);
                    return;
                }
                k += 16;
                continue;
            }
            k += zeros;
            if k > 63 {
                return;
            }
            block[usize::from(ZIGZAG[k])] = (value << self.low) as i16;
            k += 1;
        }
    }

    /// Un bit más para los alternos que ya se conocen, y los que aparecen ahora por primera vez.
    fn refine_ac(&self, bits: &mut Bits, table: &Table, zero_run: &mut u32, block: &mut [i16; 64]) {
        let bit = 1i16 << self.low;
        let mut k = self.first;
        let refine = |bits: &mut Bits, slot: &mut i16| {
            if bits.take(1) == 1 && *slot & bit == 0 {
                *slot = slot.wrapping_add(if *slot >= 0 { bit } else { -bit });
            }
        };
        if *zero_run == 0 {
            while k <= self.last {
                let symbol = bits.symbol(table);
                let (mut zeros, size) = (u32::from(symbol >> 4), symbol & 15);
                let mut fresh = 0;
                if size == 0 {
                    if zeros < 15 {
                        *zero_run = (1 << zeros) + bits.take(zeros);
                        break;
                    }
                } else {
                    // Los nuevos solo pueden valer uno, con su signo.
                    fresh = if bits.take(1) == 1 { bit } else { -bit };
                }
                // Los ceros que se saltan son los que lo siguen siendo; a los demás les toca su bit de precisión.
                while k <= self.last {
                    let slot = &mut block[usize::from(ZIGZAG[k])];
                    if *slot != 0 {
                        refine(bits, slot);
                    } else if zeros == 0 {
                        *slot = fresh;
                        k += 1;
                        break;
                    } else {
                        zeros -= 1;
                    }
                    k += 1;
                }
            }
        }
        if *zero_run > 0 {
            for k in k..=self.last {
                let slot = &mut block[usize::from(ZIGZAG[k])];
                if *slot != 0 {
                    refine(bits, slot);
                }
            }
            *zero_run -= 1;
        }
    }
}

/// Lo que un bloque hereda de los anteriores. Se borra en cada reinicio.
struct State {
    /// El último coeficiente continuo de cada componente.
    predictions: [i32; 4],
    /// Bloques seguidos que ya se sabe que no tienen nada en esta banda.
    zero_run: u32,
}

/// Dónde empiezan las muestras de un bloque, y la distancia entre sus filas.
fn sample_position(c: &Component, block: usize) -> (usize, usize) {
    let stride = c.plane.stride;
    (block / c.padded_wide * 8 * stride + block % c.padded_wide * 8, stride)
}

/// Lee un bloque completo y lo deja ya convertido en muestras.
#[inline(always)]
fn sequential_block(bits: &mut Bits, dc: &Table, ac: &Table, prediction: &mut i32, c: &mut Component, at: usize) {
    let mut block = [0i16; 64];
    *prediction = prediction.wrapping_add(bits.dc_difference(dc));
    block[0] = *prediction as i16;
    let mut k = 1;
    let mut flat = true;
    while k < 64 {
        let (zeros, size, value) = bits.ac(ac);
        if size == 0 {
            if zeros < 15 {
                break;
            }
            k += 16;
            continue;
        }
        k += zeros;
        if k > 63 {
            break;
        }
        block[usize::from(ZIGZAG[k])] = value as i16;
        flat = false;
        k += 1;
    }
    write_block(c, at, &block, flat);
}

fn write_block(c: &mut Component, at: usize, block: &[i16; 64], flat: bool) {
    let (start, stride) = sample_position(c, at);
    let Some(quantization) = &c.quantization else { return };
    let out = &mut c.plane.samples[start..];
    if flat {
        idct::flat_block(block[0], quantization[0], out, stride);
    } else {
        idct::block(block, quantization, out, stride);
    }
}

/// Convierte en muestras todos los coeficientes de un componente progresivo.
pub(super) fn reconstruct(c: &mut Component) {
    let coefficients = std::mem::take(&mut c.coefficients);
    for (at, block) in coefficients.iter().enumerate() {
        let flat = block[1..].iter().all(|&v| v == 0);
        write_block(c, at, block, flat);
    }
}
