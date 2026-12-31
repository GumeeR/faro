//! Intérprete de los programas que dibujan los glifos PostScript (*Type 2 charstrings*).
//!
//! Es una máquina de pila: los números se apilan y los operadores los consumen todos de una vez, desde el fondo. La
//! mayoría dibuja; los de trazo (*hints*) solo se cuentan, porque hay que saber cuántos bytes ocupa cada máscara.

use faro_base::{Path, Point};

use super::cff::{Cff, FontDict, Index};
use crate::bytes::Read;

/// Tamaño de la pila en CFF2. En la versión 1 son 48, pero nadie se queja si se pasan.
const STACK: usize = 513;
const MAX_DEPTH: u32 = 10;
/// Operadores y números por glifo. Diez niveles de subrutinas que se llaman unas a otras podrían tardar años en acabar.
const MAX_STEPS: u32 = 200_000;

pub(crate) struct Machine<'a> {
    cff: &'a Cff,
    font: &'a FontDict,
    /// Influencia de cada región de variación.
    scalars: &'a [f32],
    variation_index: u16,
    stack: Vec<f32>,
    path: Path,
    at: Point,
    /// Trazos declarados: cada máscara tiene un bit por cada uno.
    hints: usize,
    /// Verdadero hasta el primer operador que vacía la pila, el único que puede llevar delante el ancho.
    expects_width: bool,
    storage: [f32; 32],
    steps: u32,
}

/// Cómo acaba una subrutina.
#[derive(PartialEq, Eq)]
enum Flow {
    Return,
    /// El glifo está terminado, estemos en el nivel que estemos.
    End,
}

impl<'a> Machine<'a> {
    pub fn new(cff: &'a Cff, font: &'a FontDict, scalars: &'a [f32]) -> Machine<'a> {
        Machine {
            cff,
            font,
            scalars,
            variation_index: font.variation_index,
            stack: Vec::with_capacity(48),
            path: Path::new(),
            at: Point::default(),
            hints: 0,
            expects_width: !cff.version2,
            storage: [0.0; 32],
            steps: 0,
        }
    }

    /// Dibuja un glifo. `None` si su programa es incorrecto.
    pub fn draw(mut self, glyph: u16) -> Option<Path> {
        self.run(self.cff.char_string(glyph)?, 0)?;
        self.path.close();
        Some(self.path)
    }

    fn run(&mut self, code: &[u8], depth: u32) -> Option<Flow> {
        if depth > MAX_DEPTH {
            return None;
        }
        let mut at = 0;
        while let Some(&byte) = code.get(at) {
            at += 1;
            match byte {
                28 => {
                    self.push(code.i16_at(at)?.into())?;
                    at += 2;
                }
                32..=246 => self.push(f32::from(byte) - 139.0)?,
                247..=250 => {
                    self.push((f32::from(byte) - 247.0) * 256.0 + f32::from(code.u8_at(at)?) + 108.0)?;
                    at += 1;
                }
                251..=254 => {
                    self.push(-(f32::from(byte) - 251.0) * 256.0 - f32::from(code.u8_at(at)?) - 108.0)?;
                    at += 1;
                }
                255 => {
                    self.push(code.fixed_at(at)?)?;
                    at += 4;
                }
                10 | 29 => {
                    let subrs = if byte == 10 { self.font.subrs } else { self.cff.global_subrs };
                    let subr = self.subroutine(subrs)?;
                    if self.run(subr, depth + 1)? == Flow::End {
                        return Some(Flow::End);
                    }
                }
                11 => return Some(Flow::Return),
                14 => {
                    self.end_char(depth)?;
                    return Some(Flow::End);
                }
                19 | 20 => {
                    self.count_hints();
                    at += self.hints.div_ceil(8);
                }
                12 => {
                    let second = code.u8_at(at)?;
                    at += 1;
                    self.escape(second)?;
                }
                _ => self.operator(byte)?,
            }
            self.steps += 1;
            if self.steps > MAX_STEPS {
                return None;
            }
        }
        Some(Flow::Return)
    }

    fn push(&mut self, value: f32) -> Option<()> {
        (self.stack.len() < STACK).then(|| self.stack.push(value))
    }

    fn pop(&mut self) -> Option<f32> {
        self.stack.pop()
    }

    fn subroutine(&mut self, subrs: Index) -> Option<&'a [u8]> {
        // Los números bajos ocupan un byte solo cerca del cero: el desplazamiento centra ahí los más usados.
        let bias = match subrs.count {
            0..1240 => 107,
            1240..33900 => 1131,
            _ => 32768,
        };
        // La aritmética puede dar números enormes, que al convertirlos se quedan en el mayor entero.
        let index = u32::try_from((self.pop()? as i32).saturating_add(bias)).ok()?;
        subrs.get(&self.cff.data, index)
    }

    /// Quita el ancho del fondo de la pila si hay un valor más de los `expected`. El avance de verdad está en `hmtx`.
    fn drop_width(&mut self, has_width: bool) {
        if self.expects_width && has_width && !self.stack.is_empty() {
            self.stack.remove(0);
        }
        self.expects_width = false;
    }

    fn count_hints(&mut self) {
        self.drop_width(self.stack.len() % 2 == 1);
        self.hints += self.stack.len() / 2;
        self.stack.clear();
    }

    fn move_by(&mut self, dx: f32, dy: f32) {
        self.path.close();
        self.at = self.at + Point::new(dx, dy);
        self.path.move_to(self.at);
        self.stack.clear();
    }

    fn line_by(&mut self, dx: f32, dy: f32) {
        self.at = self.at + Point::new(dx, dy);
        self.path.line_to(self.at);
    }

    /// Curva por diferencias: cada punto, respecto al anterior.
    fn curve_by(&mut self, d: [f32; 6]) {
        let a = self.at + Point::new(d[0], d[1]);
        let b = a + Point::new(d[2], d[3]);
        self.at = b + Point::new(d[4], d[5]);
        self.path.cubic_to(a, b, self.at);
    }

    fn operator(&mut self, op: u8) -> Option<()> {
        match op {
            1 | 3 | 18 | 23 => self.count_hints(),
            21 => {
                self.drop_width(self.stack.len() > 2);
                let [dx, dy] = *self.stack.first_chunk()?;
                self.move_by(dx, dy);
            }
            22 => {
                self.drop_width(self.stack.len() > 1);
                self.move_by(*self.stack.first()?, 0.0);
            }
            4 => {
                self.drop_width(self.stack.len() > 1);
                self.move_by(0.0, *self.stack.first()?);
            }
            // Operadores de CFF2: elegir subtabla de variaciones y mezclar.
            15 => self.variation_index = self.pop()? as u16,
            16 => return self.blend(),
            _ => {
                let args = std::mem::take(&mut self.stack);
                self.draw_operator(op, &args)?;
                // La memoria de la pila se aprovecha para el operador siguiente.
                self.stack = args;
                self.stack.clear();
            }
        }
        if op != 15 {
            self.stack.clear();
        }
        Some(())
    }

    fn draw_operator(&mut self, op: u8, args: &[f32]) -> Option<()> {
        match op {
            5 => self.lines(args),
            6 | 7 => {
                for (i, d) in args.iter().enumerate() {
                    if (i % 2 == 0) == (op == 6) { self.line_by(*d, 0.0) } else { self.line_by(0.0, *d) }
                }
            }
            8 => self.curves(args),
            24 => {
                let (curves, line) = args.split_at_checked(args.len().checked_sub(2)?)?;
                self.curves(curves);
                self.lines(line);
            }
            25 => {
                let (lines, curve) = args.split_at_checked(args.len().checked_sub(6)?)?;
                self.lines(lines);
                self.curves(curve);
            }
            26 | 27 => {
                // Curvas que entran y salen en la misma dirección. Si sobra un valor, desvía la primera.
                let (extra, rest) = args.split_at(args.len() % 4 % 2);
                let mut side = extra.first().copied().unwrap_or(0.0);
                for &[a, b, c, d] in rest.as_chunks::<4>().0 {
                    self.curve_by(if op == 26 { [side, a, b, c, 0.0, d] } else { [a, side, b, c, d, 0.0] });
                    side = 0.0;
                }
            }
            30 | 31 => {
                // Curvas que alternan entrar en horizontal y salir en vertical con lo contrario.
                let mut horizontal = op == 31;
                let (chunks, rest) = args.as_chunks::<4>();
                for (i, &[a, b, c, d]) in chunks.iter().enumerate() {
                    let last = if i + 1 == chunks.len() { rest.first().copied().unwrap_or(0.0) } else { 0.0 };
                    self.curve_by(if horizontal { [a, 0.0, b, c, last, d] } else { [0.0, a, b, c, d, last] });
                    horizontal = !horizontal;
                }
            }
            _ => return None,
        }
        Some(())
    }

    fn lines(&mut self, args: &[f32]) {
        args.as_chunks::<2>().0.iter().for_each(|[dx, dy]| self.line_by(*dx, *dy));
    }

    fn curves(&mut self, args: &[f32]) {
        args.as_chunks::<6>().0.iter().for_each(|d| self.curve_by(*d));
    }

    /// Operadores de dos bytes: los cuatro *flex* y la aritmética.
    fn escape(&mut self, op: u8) -> Option<()> {
        match op {
            34..=37 => {
                let args = std::mem::take(&mut self.stack);
                self.flex(op, &args)
            }
            _ => self.arithmetic(op),
        }
    }

    /// Dos curvas casi rectas que, a tamaños pequeños, una impresora aplanaría. Aquí siempre se dibujan.
    fn flex(&mut self, op: u8, d: &[f32]) -> Option<()> {
        match op {
            34 => {
                let d: &[f32; 7] = d.first_chunk()?;
                self.curve_by([d[0], 0.0, d[1], d[2], d[3], 0.0]);
                self.curve_by([d[4], 0.0, d[5], -d[2], d[6], 0.0]);
            }
            35 => {
                let d: &[f32; 12] = d.first_chunk()?;
                self.curves(d);
            }
            36 => {
                let d: &[f32; 9] = d.first_chunk()?;
                self.curve_by([d[0], d[1], d[2], d[3], d[4], 0.0]);
                self.curve_by([d[5], 0.0, d[6], d[7], d[8], -(d[1] + d[3] + d[7])]);
            }
            _ => {
                let d: &[f32; 11] = d.first_chunk()?;
                // El último valor es de la dirección dominante; en la otra se vuelve al punto de partida.
                let dx = d[0] + d[2] + d[4] + d[6] + d[8];
                let dy = d[1] + d[3] + d[5] + d[7] + d[9];
                let end = if dx.abs() > dy.abs() { [d[10], -dy] } else { [-dx, d[10]] };
                self.curve_by([d[0], d[1], d[2], d[3], d[4], d[5]]);
                self.curve_by([d[6], d[7], d[8], d[9], end[0], end[1]]);
            }
        }
        Some(())
    }

    fn arithmetic(&mut self, op: u8) -> Option<()> {
        let truth = |v: bool| if v { 1.0 } else { 0.0 };
        let result = match op {
            3 | 4 | 10 | 11 | 12 | 15 | 24 => {
                let (b, a) = (self.pop()?, self.pop()?);
                match op {
                    3 => truth(a != 0.0 && b != 0.0),
                    4 => truth(a != 0.0 || b != 0.0),
                    10 => a + b,
                    11 => a - b,
                    12 => a / b,
                    15 => truth(a == b),
                    _ => a * b,
                }
            }
            5 => truth(self.pop()? == 0.0),
            9 => self.pop()?.abs(),
            14 => -self.pop()?,
            // «Un número entre 0 y 1»: con uno fijo, el mismo glifo sale siempre igual.
            23 => 0.5,
            26 => self.pop()?.sqrt(),
            18 => return self.pop().map(drop),
            20 => {
                let (index, value) = (self.pop()?, self.pop()?);
                *self.storage.get_mut(usize::try_from(index as i32).ok()?)? = value;
                return Some(());
            }
            21 => {
                let index = self.pop()?;
                *self.storage.get(usize::try_from(index as i32).ok()?)?
            }
            22 => {
                let (v2, v1, s2, s1) = (self.pop()?, self.pop()?, self.pop()?, self.pop()?);
                if v1 <= v2 { s1 } else { s2 }
            }
            27 => *self.stack.last()?,
            28 => {
                let last = self.stack.len().checked_sub(2)?;
                self.stack.swap(last, last + 1);
                return Some(());
            }
            29 => {
                // Con índice negativo se copia el de arriba.
                let index = self.pop()?.max(0.0) as usize;
                *self.stack.get(self.stack.len().checked_sub(index.checked_add(1)?)?)?
            }
            30 => {
                let (shift, count) = (self.pop()? as i32, self.pop()? as i32);
                let start = self.stack.len().checked_sub(usize::try_from(count).ok()?)?;
                if count > 0 {
                    self.stack[start..].rotate_right(shift.rem_euclid(count) as usize);
                }
                return Some(());
            }
            _ => return None,
        };
        // Dividir entre cero o la raíz de un negativo darían coordenadas que ningún dibujo puede usar.
        self.push(if result.is_finite() { result } else { 0.0 })
    }

    /// Suma a cada valor por defecto sus diferencias, pesadas por lo cerca que está cada región.
    fn blend(&mut self) -> Option<()> {
        let count = usize::try_from(self.pop()? as i32).ok()?;
        let regions = self.cff.store.as_ref()?.region_indices(self.variation_index)?;
        self.steps = self.steps.saturating_add(regions.len() as u32);
        let start = self.stack.len().checked_sub(count.checked_mul(regions.len() + 1)?)?;
        for i in 0..count {
            let deltas = &self.stack[start + count + i * regions.len()..][..regions.len()];
            let sum: f32 =
                deltas.iter().zip(&regions).map(|(d, r)| d * self.scalars.get(*r).copied().unwrap_or(0.0)).sum();
            self.stack[start + i] += sum;
        }
        self.stack.truncate(start + count);
        Some(())
    }

    /// Fin del glifo. Con cuatro valores, es una letra acentuada de las de antes: base y acento por su código estándar.
    fn end_char(&mut self, depth: u32) -> Option<()> {
        self.drop_width(matches!(self.stack.len(), 1 | 5));
        self.path.close();
        let Some(&[dx, dy, base, accent]) = self.stack.first_chunk() else { return Some(()) };
        self.stack.clear();
        for (code, origin) in [(base, Point::default()), (accent, Point::new(dx, dy))] {
            let glyph = self.cff.standard_glyph(code as u8)?;
            self.at = origin;
            self.hints = 0;
            self.expects_width = true;
            self.run(self.cff.char_string(glyph)?, depth + 1)?;
            self.path.close();
            self.stack.clear();
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use faro_base::PathCmd;

    use super::super::cff::tests::font;
    use super::*;

    fn n(v: i16) -> Vec<u8> {
        [&[28][..], &v.to_be_bytes()].concat()
    }

    /// Un programa a partir de números y operadores: los operadores van como `(op,)`.
    fn program(parts: &[Result<i16, &[u8]>]) -> Vec<u8> {
        parts.iter().flat_map(|p| p.map_or_else(<[u8]>::to_vec, n)).collect()
    }

    fn points(code: &[u8]) -> Option<Vec<(f32, f32)>> {
        let cff =
            Cff::parse(font(&[code], &[&[&n(10)[..], &[22, 11]].concat()], &[&[11], &[&n(5)[..], &[6, 14]].concat()]))?;
        let dict = FontDict::default();
        let path = Machine::new(&cff, &dict, &[]).draw(0)?;
        Some(
            path.cmds()
                .iter()
                .filter_map(|c| match *c {
                    PathCmd::MoveTo(p) | PathCmd::LineTo(p) | PathCmd::CubicTo(_, _, p) => Some((p.x, p.y)),
                    _ => None,
                })
                .collect(),
        )
    }

    #[test]
    fn el_ancho_se_descarta_una_sola_vez() {
        let code = program(&[Ok(500), Ok(1), Ok(2), Err(&[21]), Ok(3), Ok(4), Err(&[21]), Err(&[14])]);
        assert_eq!(points(&code), Some(vec![(1.0, 2.0), (4.0, 6.0)]));
    }

    #[test]
    fn las_mascaras_cuentan_los_trazos() {
        // Dos trazos horizontales, tres verticales implícitos en la máscara (cinco bits: un byte) y un movimiento.
        let code = program(&[
            Ok(9),
            Ok(1),
            Ok(2),
            Ok(3),
            Ok(4),
            Err(&[18]),
            Ok(1),
            Ok(2),
            Ok(3),
            Ok(4),
            Ok(5),
            Ok(6),
            Err(&[19, 0xff]),
            Ok(7),
            Err(&[22]),
            Err(&[14]),
        ]);
        assert_eq!(points(&code), Some(vec![(7.0, 0.0)]));
    }

    #[test]
    fn lineas_y_curvas_alternas() {
        let code = program(&[Ok(0), Err(&[22]), Ok(1), Ok(2), Ok(3), Err(&[6]), Ok(1), Ok(2), Err(&[7]), Err(&[14])]);
        assert_eq!(points(&code), Some(vec![(0.0, 0.0), (1.0, 0.0), (1.0, 2.0), (4.0, 2.0), (4.0, 3.0), (6.0, 3.0)]));
        // `hvcurveto` con dos curvas y el quinto valor de la última.
        let nine = [1, 2, 3, 4, 5, 6, 7, 8, 9].map(Ok);
        let code = program(&[&[Ok(0), Err(&[22][..])][..], &nine, &[Err(&[31]), Err(&[14])]].concat());
        assert_eq!(points(&code), Some(vec![(0.0, 0.0), (3.0, 7.0), (3.0 + 6.0 + 8.0, 7.0 + 5.0 + 7.0 + 9.0)]));
    }

    #[test]
    fn flex1_vuelve_en_la_direccion_menor() {
        let args = [10, 1, 10, 2, 10, 3, 10, -1, 10, -2, 10].map(Ok);
        let code = program(&[&[Ok(0), Err(&[22][..])][..], &args, &[Err(&[12, 37]), Err(&[14])]].concat());
        assert_eq!(points(&code).unwrap().last(), Some(&(60.0, 0.0)));
    }

    #[test]
    fn subrutinas_y_final_dentro_de_una() {
        // La global 0 mueve y vuelve; la local 1 dibuja y termina el glifo: lo que sigue no se ejecuta.
        let code = program(&[Ok(-107), Err(&[29]), Ok(-106), Err(&[10]), Ok(99), Err(&[6])]);
        let cff =
            Cff::parse(font(&[&code], &[&[&n(10)[..], &[22, 11]].concat()], &[&[11], &[&n(5)[..], &[6, 14]].concat()]));
        assert_eq!(cff.unwrap().outline(0, &[], 1000).cmds().len(), 3);
    }

    #[test]
    fn aritmetica() {
        let result = |parts: &[Result<i16, &'static [u8]>]| {
            points(&program(&[parts, &[Err(&[22][..]), Err(&[14])]].concat())).map(|p| p[0].0)
        };
        assert_eq!(result(&[Ok(7), Ok(2), Err(&[12, 12])]), Some(3.5));
        assert_eq!(result(&[Ok(7), Ok(0), Err(&[12, 12])]), Some(0.0), "dividir entre cero");
        assert_eq!(result(&[Ok(-9), Err(&[12, 9]), Err(&[12, 26])]), Some(3.0));
        assert_eq!(result(&[Ok(1), Ok(2), Ok(3), Ok(4), Err(&[12, 22])]), Some(1.0), "ifelse");
        assert_eq!(result(&[Ok(42), Ok(5), Err(&[12, 20]), Ok(5), Err(&[12, 21])]), Some(42.0), "put y get");
        // Rotar tres valores y quedarse con dos.
        let roll =
            program(&[Ok(1), Ok(2), Ok(3), Ok(3), Ok(1), Err(&[12, 30]), Err(&[12, 18]), Err(&[21]), Err(&[14])]);
        assert_eq!(points(&roll), Some(vec![(3.0, 1.0)]));
    }

    #[test]
    fn numeros_enormes_donde_va_un_indice() {
        // 32767 multiplicado por sí mismo hasta pasar de 2⁶⁴, el mayor índice posible.
        let huge = [&[Ok(32767); 6][..], &[Err(&[12, 24][..]); 5]].concat();
        for op in [&[10][..], &[29], &[12, 29], &[12, 20], &[12, 21], &[16]] {
            assert_eq!(points(&program(&[&huge[..], &[Err(op), Err(&[14])]].concat())), None, "{op:?}");
        }
    }

    #[test]
    fn programas_que_no_acaban() {
        // Cada nivel llama muchas veces al siguiente: sin tope, 60^10 pasos.
        let body: Vec<u8> = (0..60).flat_map(|_| [&n(-107)[..], &[29]].concat()).collect();
        let cff = Cff::parse(font(&[&body], &[&body], &[])).unwrap();
        assert!(cff.outline(0, &[], 1000).is_empty());
        assert_eq!(points(&[12, 28, 14]), None, "pila vacía");
        assert_eq!(points(&[2]), None, "operador desconocido");
    }
}
