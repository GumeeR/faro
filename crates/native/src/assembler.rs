//! El ensamblador: cada método añade una instrucción.
//!
//! Los nombres son los de ARM. Detrás va `_x` si trabaja con los 64 bits del registro y `_w` si solo con los 32 bajos. Las distancias y los números tienen
//! que caber en la instrucción; que quepan se comprueba siempre, porque un bit de más la convertiría en otra.

/// Registro de enteros. El 31 es [`XZR`] o [`SP`], según la instrucción.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct X(pub u8);
/// El registro que siempre vale cero.
pub const XZR: X = X(31);
/// La pila.
pub const SP: X = X(31);

/// Registro de decimales, de 64 bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct D(pub u8);

/// Un sitio del programa al que se puede saltar, aunque aún no se haya llegado a él.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Label(u32);

/// Cuándo se salta, según la última comparación.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
#[allow(missing_docs)]
pub enum Cond {
    /// Iguales.
    Eq = 0,
    /// Distintos, o alguno es `NaN`.
    Ne = 1,
    /// Mayor o igual, sin signo.
    Hs = 2,
    /// Menor, sin signo. Con decimales, menor.
    Lo = 3,
    /// Negativo. Con decimales, menor.
    Mi = 4,
    Pl = 5,
    /// Se ha desbordado. Con decimales, alguno es `NaN`.
    Vs = 6,
    Vc = 7,
    /// Mayor, sin signo.
    Hi = 8,
    /// Menor o igual, sin signo. Con decimales, menor o igual.
    Ls = 9,
    /// Mayor o igual. Con `NaN`, no.
    Ge = 10,
    /// Menor. Con `NaN`, sí.
    Lt = 11,
    /// Mayor. Con `NaN`, no.
    Gt = 12,
    /// Menor o igual. Con `NaN`, sí.
    Le = 13,
}

impl Cond {
    /// La contraria.
    pub fn opposite(self) -> Cond {
        use Cond::*;
        const ALL: [Cond; 14] = [Eq, Ne, Hs, Lo, Mi, Pl, Vs, Vc, Hi, Ls, Ge, Lt, Gt, Le];
        ALL[self as usize ^ 1]
    }
}

/// Dónde va la distancia de un salto dentro de la instrucción.
#[derive(Debug, Clone, Copy)]
enum Fix {
    /// 26 bits: `b`.
    Far,
    /// 19 bits desde el 5: `b.cond`, `cbz`.
    Near,
    /// 14 bits desde el 5: `tbz`.
    Bit,
    /// La dirección de la etiqueta, en octetos: `adr`.
    Address,
}

const UNBOUND: u32 = u32::MAX;

/// Escribe un programa.
#[derive(Debug, Default)]
pub struct Assembler {
    code: Vec<u32>,
    /// En qué instrucción está cada etiqueta.
    labels: Vec<u32>,
    fixes: Vec<(u32, Label, Fix)>,
    /// Saltos a direcciones que están fuera.
    outside: Vec<(u32, usize)>,
}

/// Instrucciones de tres registros, con lo que tienen de fijo.
macro_rules! three {
    ($($(#[$doc:meta])* $name:ident $reg:ident $base:literal;)+) => {
        $($(#[$doc])* pub fn $name(&mut self, d: $reg, n: $reg, m: $reg) {
            self.push($base | r(m.0) << 16 | r(n.0) << 5 | r(d.0));
        })+
    };
}

/// Instrucciones de dos registros.
macro_rules! two {
    ($($(#[$doc:meta])* $name:ident $to:ident $from:ident $base:literal;)+) => {
        $($(#[$doc])* pub fn $name(&mut self, d: $to, n: $from) {
            self.push($base | r(n.0) << 5 | r(d.0));
        })+
    };
}

/// Leer y escribir memoria, a una distancia fija que tiene que ser múltiplo de lo que se lee.
macro_rules! memory {
    ($($(#[$doc:meta])* $name:ident $reg:ident $base:literal $size:literal;)+) => {
        $($(#[$doc])* pub fn $name(&mut self, t: $reg, base: X, offset: u32) {
            assert!(offset.is_multiple_of($size) && offset / $size < 4096, "distancia {offset}");
            self.push($base | (offset / $size) << 10 | r(base.0) << 5 | r(t.0));
        })+
    };
}

/// Leer y escribir memoria en `base + índice·tamaño`, con un índice de 32 bits sin signo.
macro_rules! indexed {
    ($($(#[$doc:meta])* $name:ident $reg:ident $base:literal;)+) => {
        $($(#[$doc])* pub fn $name(&mut self, t: $reg, base: X, index: X) {
            self.push($base | r(index.0) << 16 | r(base.0) << 5 | r(t.0));
        })+
    };
}

#[inline]
fn r(n: u8) -> u32 {
    debug_assert!(n < 32);
    u32::from(n)
}

impl Assembler {
    /// Un programa vacío.
    pub fn new() -> Assembler {
        Assembler::default()
    }

    fn push(&mut self, instruction: u32) {
        self.code.push(instruction);
    }

    /// Octetos escritos hasta ahora.
    pub fn offset(&self) -> u32 {
        self.code.len() as u32 * 4
    }

    /// Una etiqueta que aún no está en ningún sitio.
    pub fn label(&mut self) -> Label {
        self.labels.push(UNBOUND);
        Label(self.labels.len() as u32 - 1)
    }

    /// La pone aquí.
    pub fn bind(&mut self, label: Label) {
        let place = &mut self.labels[label.0 as usize];
        assert_eq!(*place, UNBOUND, "ya estaba puesta");
        *place = self.code.len() as u32;
    }

    /// Verdadero si ya está puesta.
    pub fn is_bound(&self, label: Label) -> bool {
        self.labels[label.0 as usize] != UNBOUND
    }

    /// A cuántos octetos del principio está.
    pub fn offset_of(&self, label: Label) -> Option<u32> {
        Some(self.labels[label.0 as usize]).filter(|at| *at != UNBOUND).map(|at| at * 4)
    }

    /// Resuelve los saltos y devuelve las instrucciones, que tienen que copiarse en `base`. Si no hay ninguno hacia fuera, vale cualquier sitio.
    pub fn finish(mut self, base: usize) -> Vec<u32> {
        for (at, to) in self.outside {
            let distance = (to as i64 - (base as i64 + i64::from(at) * 4)) / 4;
            assert!((-(1 << 25)..1 << 25).contains(&distance), "salto demasiado largo");
            self.code[at as usize] |= distance as u32 & 0x03FF_FFFF;
        }
        for (at, label, fix) in self.fixes {
            let to = self.labels[label.0 as usize];
            assert_ne!(to, UNBOUND, "se salta a una etiqueta que no está puesta");
            let distance = to as i32 - at as i32;
            let (bits, shift) = match fix {
                Fix::Address => {
                    let bytes = distance * 4;
                    assert!((-(1 << 20)..1 << 20).contains(&bytes), "etiqueta demasiado lejos");
                    self.code[at as usize] |= (bytes as u32 >> 2 & 0x7_FFFF) << 5;
                    continue;
                }
                Fix::Far => (26, 0),
                Fix::Near => (19, 5),
                Fix::Bit => (14, 5),
            };
            let limit = 1 << (bits - 1);
            assert!((-limit..limit).contains(&distance), "salto demasiado largo");
            self.code[at as usize] |= (distance as u32 & ((1 << bits) - 1)) << shift;
        }
        self.code
    }

    fn jump(&mut self, instruction: u32, to: Label, fix: Fix) {
        self.fixes.push((self.code.len() as u32, to, fix));
        self.push(instruction);
    }

    // ------------------------------------------------------------------ saltos

    /// Salta.
    pub fn b(&mut self, to: Label) {
        self.jump(0x1400_0000, to, Fix::Far);
    }

    /// Salta a una dirección de fuera.
    pub fn b_to(&mut self, address: usize) {
        self.outside.push((self.code.len() as u32, address));
        self.push(0x1400_0000);
    }

    /// Pone la dirección de una etiqueta.
    pub fn adr(&mut self, d: X, label: Label) {
        self.jump(0x1000_0000 | r(d.0), label, Fix::Address);
    }

    /// Salta si se cumple.
    pub fn b_if(&mut self, cond: Cond, to: Label) {
        self.jump(0x5400_0000 | cond as u32, to, Fix::Near);
    }

    /// Salta si es cero.
    pub fn cbz_x(&mut self, t: X, to: Label) {
        self.jump(0xB400_0000 | r(t.0), to, Fix::Near);
    }

    /// Salta si no es cero.
    pub fn cbnz_x(&mut self, t: X, to: Label) {
        self.jump(0xB500_0000 | r(t.0), to, Fix::Near);
    }

    /// Salta si es cero.
    pub fn cbz_w(&mut self, t: X, to: Label) {
        self.jump(0x3400_0000 | r(t.0), to, Fix::Near);
    }

    /// Salta si no es cero.
    pub fn cbnz_w(&mut self, t: X, to: Label) {
        self.jump(0x3500_0000 | r(t.0), to, Fix::Near);
    }

    /// Salta si ese bit, de los 32 bajos, es cero.
    pub fn tbz(&mut self, t: X, bit: u8, to: Label) {
        assert!(bit < 32);
        self.jump(0x3600_0000 | r(bit) << 19 | r(t.0), to, Fix::Bit);
    }

    /// Salta si ese bit, de los 32 bajos, es uno.
    pub fn tbnz(&mut self, t: X, bit: u8, to: Label) {
        assert!(bit < 32);
        self.jump(0x3700_0000 | r(bit) << 19 | r(t.0), to, Fix::Bit);
    }

    /// Salta a la dirección que hay en un registro.
    pub fn br(&mut self, n: X) {
        self.push(0xD61F_0000 | r(n.0) << 5);
    }

    /// Llama a la dirección que hay en un registro.
    pub fn blr(&mut self, n: X) {
        self.push(0xD63F_0000 | r(n.0) << 5);
    }

    /// Vuelve.
    pub fn ret(&mut self) {
        self.push(0xD65F_03C0);
    }

    /// Se para con un error: para lo que no puede pasar.
    pub fn brk(&mut self, code: u16) {
        self.push(0xD420_0000 | u32::from(code) << 5);
    }

    // ------------------------------------------------------------------ enteros

    /// Pone un número de 64 bits, con las instrucciones que hagan falta.
    pub fn mov_imm(&mut self, d: X, value: u64) {
        let parts = [value as u16, (value >> 16) as u16, (value >> 32) as u16, (value >> 48) as u16];
        let ones = parts.iter().filter(|part| **part == u16::MAX).count();
        let zeros = parts.iter().filter(|part| **part == 0).count();
        // Con más unos que ceros sale más corto empezar por todo unos.
        let (rest, first) = if ones > zeros { (u16::MAX, 0x9280_0000) } else { (0, 0xD280_0000) };
        let mut is_first = true;
        for (i, part) in parts.into_iter().enumerate() {
            if part == rest && (i > 0 || parts != [rest; 4]) {
                continue;
            }
            let shown = if is_first && rest != 0 { !part } else { part };
            let base = if is_first { first } else { 0xF280_0000 };
            self.push(base | (i as u32) << 21 | u32::from(shown) << 5 | r(d.0));
            is_first = false;
        }
    }

    /// Pone un número de 32 bits. Los 32 altos quedan a cero.
    pub fn mov_imm_w(&mut self, d: X, value: i32) {
        let value = value as u32;
        let (low, high) = (value & 0xFFFF, value >> 16);
        if high == 0xFFFF {
            self.push(0x1280_0000 | (!low & 0xFFFF) << 5 | r(d.0));
        } else if low == 0 && high != 0 {
            self.push(0x52A0_0000 | high << 5 | r(d.0));
        } else {
            self.push(0x5280_0000 | low << 5 | r(d.0));
            if high != 0 {
                self.push(0x72A0_0000 | high << 5 | r(d.0));
            }
        }
    }

    three! {
        /// `d = n + m`
        add_x X 0x8B00_0000;
        /// `d = n + m`
        add_w X 0x0B00_0000;
        /// `d = n + m`, y compara el resultado con cero.
        adds_w X 0x2B00_0000;
        /// `d = n - m`
        sub_x X 0xCB00_0000;
        /// `d = n - m`
        sub_w X 0x4B00_0000;
        /// `d = n - m`, y los compara.
        subs_w X 0x6B00_0000;
        /// `d = n * m`
        mul_w X 0x1B00_7C00;
        /// `d = n * m`, con el resultado entero en 64 bits.
        smull X 0x9B20_7C00;
        /// `d = n / m`, sin signo.
        udiv_w X 0x1AC0_0800;
        /// `d = n / m`, hacia cero.
        sdiv_w X 0x1AC0_0C00;
        /// `d = n & m`
        and_w X 0x0A00_0000;
        /// `d = n & m`
        and_x X 0x8A00_0000;
        /// `d = n | m`
        orr_w X 0x2A00_0000;
        /// `d = n | m`
        orr_x X 0xAA00_0000;
        /// `d = n ^ m`
        eor_w X 0x4A00_0000;
        /// `d = n << m`; solo cuentan los 5 bits bajos de `m`.
        lsl_w X 0x1AC0_2000;
        /// `d = n >> m`, sin signo.
        lsr_w X 0x1AC0_2400;
        /// `d = n >> m`, con signo.
        asr_w X 0x1AC0_2800;
    }

    /// `d = a - n * m`
    pub fn msub_w(&mut self, d: X, n: X, m: X, a: X) {
        self.push(0x1B00_8000 | r(m.0) << 16 | r(a.0) << 10 | r(n.0) << 5 | r(d.0));
    }

    /// `d = a + n * m`, sin signo y con los operandos de 32 bits.
    pub fn umaddl(&mut self, d: X, n: X, m: X, a: X) {
        self.push(0x9BA0_0000 | r(m.0) << 16 | r(a.0) << 10 | r(n.0) << 5 | r(d.0));
    }

    /// `d = n + (m << shift)`, con `m` de 32 bits sin signo.
    pub fn add_uxtw(&mut self, d: X, n: X, m: X, shift: u8) {
        assert!(shift <= 4);
        self.push(0x8B20_4000 | r(m.0) << 16 | r(shift) << 10 | r(n.0) << 5 | r(d.0));
    }

    /// `d = n + (m << shift)`
    pub fn add_lsl_x(&mut self, d: X, n: X, m: X, shift: u8) {
        assert!(shift < 64);
        self.push(0x8B00_0000 | r(m.0) << 16 | u32::from(shift) << 10 | r(n.0) << 5 | r(d.0));
    }

    /// Copia los 64 bits.
    pub fn mov_x(&mut self, d: X, n: X) {
        self.orr_x(d, XZR, n);
    }

    /// Copia los 32 bits bajos. Los altos quedan a cero.
    pub fn mov_w(&mut self, d: X, n: X) {
        self.orr_w(d, XZR, n);
    }

    /// `d = !n`
    pub fn mvn_w(&mut self, d: X, n: X) {
        self.push(0x2A20_0000 | r(n.0) << 16 | 31 << 5 | r(d.0));
    }

    /// `d = -n`, y lo compara con cero.
    pub fn negs_w(&mut self, d: X, n: X) {
        self.subs_w(d, XZR, n);
    }

    fn immediate(&mut self, base: u32, d: X, n: X, value: u32) {
        assert!(value < 4096, "número {value}");
        self.push(base | value << 10 | r(n.0) << 5 | r(d.0));
    }

    /// `d = n + value`. Aquí el 31 es [`SP`].
    pub fn add_imm_x(&mut self, d: X, n: X, value: u32) {
        self.immediate(0x9100_0000, d, n, value);
    }

    /// `d = n - value`. Aquí el 31 es [`SP`].
    pub fn sub_imm_x(&mut self, d: X, n: X, value: u32) {
        self.immediate(0xD100_0000, d, n, value);
    }

    /// `d = n + value`, y compara con cero.
    pub fn adds_imm_w(&mut self, d: X, n: X, value: u32) {
        self.immediate(0x3100_0000, d, n, value);
    }

    /// `d = n - value`, y los compara.
    pub fn subs_imm_w(&mut self, d: X, n: X, value: u32) {
        self.immediate(0x7100_0000, d, n, value);
    }

    /// Compara con un número.
    pub fn cmp_imm_w(&mut self, n: X, value: u32) {
        self.subs_imm_w(XZR, n, value);
    }

    /// Compara con `-value`.
    pub fn cmn_imm_w(&mut self, n: X, value: u32) {
        self.adds_imm_w(XZR, n, value);
    }

    /// Compara dos números de 32 bits.
    pub fn cmp_w(&mut self, n: X, m: X) {
        self.subs_w(XZR, n, m);
    }

    /// Compara dos números de 64 bits.
    pub fn cmp_x(&mut self, n: X, m: X) {
        self.push(0xEB00_001F | r(m.0) << 16 | r(n.0) << 5);
    }

    /// Compara un número de 64 bits con los 32 bajos de otro, con signo.
    pub fn cmp_sxtw(&mut self, n: X, m: X) {
        self.push(0xEB20_C01F | r(m.0) << 16 | r(n.0) << 5);
    }

    /// `d = n << shift`
    pub fn lsl_imm_w(&mut self, d: X, n: X, shift: u8) {
        assert!(shift < 32);
        self.push(0x5300_0000 | ((32 - r(shift)) % 32) << 16 | (31 - r(shift)) << 10 | r(n.0) << 5 | r(d.0));
    }

    /// `d = n >> shift`, sin signo.
    pub fn lsr_imm_w(&mut self, d: X, n: X, shift: u8) {
        assert!(shift < 32);
        self.push(0x5300_7C00 | r(shift) << 16 | r(n.0) << 5 | r(d.0));
    }

    /// `d = n >> shift`, con signo.
    pub fn asr_imm_w(&mut self, d: X, n: X, shift: u8) {
        assert!(shift < 32);
        self.push(0x1300_7C00 | r(shift) << 16 | r(n.0) << 5 | r(d.0));
    }

    /// `d = 1` si se cumple; si no, cero.
    pub fn cset(&mut self, d: X, cond: Cond) {
        self.push(0x1A9F_07E0 | (cond.opposite() as u32) << 12 | r(d.0));
    }

    /// `d = n` si se cumple; si no, `m`.
    pub fn csel_x(&mut self, d: X, n: X, m: X, cond: Cond) {
        self.push(0x9A80_0000 | r(m.0) << 16 | (cond as u32) << 12 | r(n.0) << 5 | r(d.0));
    }

    // ------------------------------------------------------------------ memoria

    memory! {
        /// Lee 64 bits.
        ldr_x X 0xF940_0000 8;
        /// Escribe 64 bits.
        str_x X 0xF900_0000 8;
        /// Lee 32 bits.
        ldr_w X 0xB940_0000 4;
        /// Escribe 32 bits.
        str_w X 0xB900_0000 4;
        /// Lee 16 bits.
        ldr_h X 0x7940_0000 2;
        /// Lee un octeto.
        ldr_b X 0x3940_0000 1;
        /// Escribe un octeto.
        str_b X 0x3900_0000 1;
        /// Lee un decimal.
        ldr_d D 0xFD40_0000 8;
        /// Escribe un decimal.
        str_d D 0xFD00_0000 8;
    }

    indexed! {
        /// Lee un octeto sin signo.
        ldr_b_at X 0x3860_4800;
        /// Lee un octeto con signo.
        ldrs_b_at X 0x38E0_4800;
        /// Lee 16 bits sin signo.
        ldr_h_at X 0x7860_5800;
        /// Lee 16 bits con signo.
        ldrs_h_at X 0x78E0_5800;
        /// Lee 32 bits.
        ldr_w_at X 0xB860_5800;
        /// Lee un decimal de 32 bits en un registro que luego hay que [ensanchar](Self::fcvt_d_s).
        ldr_s_at D 0xBC60_5800;
        /// Lee un decimal.
        ldr_d_at D 0xFC60_5800;
        /// Escribe un octeto.
        str_b_at X 0x3820_4800;
        /// Escribe 16 bits.
        str_h_at X 0x7820_5800;
        /// Escribe 32 bits.
        str_w_at X 0xB820_5800;
        /// Escribe un decimal de 32 bits.
        str_s_at D 0xBC20_5800;
        /// Escribe un decimal.
        str_d_at D 0xFC20_5800;
    }

    fn pair(&mut self, base: u32, a: u8, b: u8, at: X, offset: i32) {
        assert!(offset % 8 == 0 && (-512..512).contains(&offset), "distancia {offset}");
        self.push(base | ((offset / 8) as u32 & 0x7F) << 15 | r(b) << 10 | r(at.0) << 5 | r(a));
    }

    /// Escribe dos registros seguidos.
    pub fn stp_x(&mut self, a: X, b: X, at: X, offset: i32) {
        self.pair(0xA900_0000, a.0, b.0, at, offset);
    }

    /// Lee dos registros seguidos.
    pub fn ldp_x(&mut self, a: X, b: X, at: X, offset: i32) {
        self.pair(0xA940_0000, a.0, b.0, at, offset);
    }

    /// Escribe dos decimales seguidos.
    pub fn stp_d(&mut self, a: D, b: D, at: X, offset: i32) {
        self.pair(0x6D00_0000, a.0, b.0, at, offset);
    }

    /// Lee dos decimales seguidos.
    pub fn ldp_d(&mut self, a: D, b: D, at: X, offset: i32) {
        self.pair(0x6D40_0000, a.0, b.0, at, offset);
    }

    // ------------------------------------------------------------------ decimales

    three! {
        /// `d = n + m`
        fadd D 0x1E60_2800;
        /// `d = n - m`
        fsub D 0x1E60_3800;
        /// `d = n * m`
        fmul D 0x1E60_0800;
        /// `d = n / m`
        fdiv D 0x1E60_1800;
    }

    two! {
        /// Copia.
        fmov_d D D 0x1E60_4000;
        /// `d = -n`
        fneg D D 0x1E61_4000;
        /// `d = |n|`
        fabs D D 0x1E60_C000;
        /// `d = √n`
        fsqrt D D 0x1E61_C000;
        /// Redondea hacia abajo.
        frintm D D 0x1E65_4000;
        /// Redondea hacia arriba.
        frintp D D 0x1E64_C000;
        /// Quita los decimales.
        frintz D D 0x1E65_C000;
        /// Copia los bits de un entero a un decimal.
        fmov_dx D X 0x9E67_0000;
        /// Copia los bits de un decimal a un entero.
        fmov_xd X D 0x9E66_0000;
        /// Convierte un entero de 32 bits con signo.
        scvtf_w D X 0x1E62_0000;
        /// Convierte un entero de 32 bits sin signo.
        ucvtf_w D X 0x1E63_0000;
        /// Convierte en entero de 32 bits con signo, hacia cero. Lo que no cabe se queda en el límite.
        fcvtzs_w X D 0x1E78_0000;
        /// Convierte en entero de 32 bits como JavaScript (`ToInt32`): lo que no cabe da la vuelta.
        fjcvtzs X D 0x1E7E_0000;
        /// De 32 bits a 64.
        fcvt_d_s D D 0x1E22_C000;
        /// De 64 bits a 32.
        fcvt_s_d D D 0x1E62_4000;
    }

    /// Compara dos decimales.
    pub fn fcmp(&mut self, n: D, m: D) {
        self.push(0x1E60_2000 | r(m.0) << 16 | r(n.0) << 5);
    }

    /// Compara un decimal con cero.
    pub fn fcmp_zero(&mut self, n: D) {
        self.push(0x1E60_2008 | r(n.0) << 5);
    }
}
