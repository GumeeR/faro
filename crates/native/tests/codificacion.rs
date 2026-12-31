//! Cada instrucción, comparada con lo que da el ensamblador de Apple.
//!
//! Para volver a sacar los números: `FARO_TEXTO=1 cargo test -p faro-native --test codificacion -- --nocapture` escribe el texto que hay que ensamblar.

use faro_native::{Assembler, Cond, D, SP, Space, X, XZR};

/// El texto de cada instrucción, lo que da el ensamblador y cómo se escribe aquí.
macro_rules! cases {
    ($($text:literal $want:literal $name:ident($($arg:expr),*);)+) => {
        &[$(($text, $want, |asm: &mut Assembler| asm.$name($($arg),*))),+]
    };
}

type Case = (&'static str, u32, fn(&mut Assembler));

const CASES: &[Case] = cases! {
    "add x3, x17, x28" 0x8B1C_0223 add_x(X(3), X(17), X(28));
    "add w3, w17, w28" 0x0B1C_0223 add_w(X(3), X(17), X(28));
    "adds w3, w17, w28" 0x2B1C_0223 adds_w(X(3), X(17), X(28));
    "sub x3, x17, x28" 0xCB1C_0223 sub_x(X(3), X(17), X(28));
    "sub w3, w17, w28" 0x4B1C_0223 sub_w(X(3), X(17), X(28));
    "subs w3, w17, w28" 0x6B1C_0223 subs_w(X(3), X(17), X(28));
    "mul w3, w17, w28" 0x1B1C_7E23 mul_w(X(3), X(17), X(28));
    "smull x3, w17, w28" 0x9B3C_7E23 smull(X(3), X(17), X(28));
    "udiv w3, w17, w28" 0x1ADC_0A23 udiv_w(X(3), X(17), X(28));
    "sdiv w3, w17, w28" 0x1ADC_0E23 sdiv_w(X(3), X(17), X(28));
    "and w3, w17, w28" 0x0A1C_0223 and_w(X(3), X(17), X(28));
    "and x3, x17, x28" 0x8A1C_0223 and_x(X(3), X(17), X(28));
    "orr w3, w17, w28" 0x2A1C_0223 orr_w(X(3), X(17), X(28));
    "orr x3, x17, x28" 0xAA1C_0223 orr_x(X(3), X(17), X(28));
    "eor w3, w17, w28" 0x4A1C_0223 eor_w(X(3), X(17), X(28));
    "lsl w3, w17, w28" 0x1ADC_2223 lsl_w(X(3), X(17), X(28));
    "lsr w3, w17, w28" 0x1ADC_2623 lsr_w(X(3), X(17), X(28));
    "asr w3, w17, w28" 0x1ADC_2A23 asr_w(X(3), X(17), X(28));
    "msub w1, w2, w3, w4" 0x1B03_9041 msub_w(X(1), X(2), X(3), X(4));
    "umaddl x1, w2, w3, x4" 0x9BA3_1041 umaddl(X(1), X(2), X(3), X(4));
    "add x1, x2, x3, lsl #4" 0x8B03_1041 add_lsl_x(X(1), X(2), X(3), 4);
    "add x1, x2, w3, uxtw #4" 0x8B23_5041 add_uxtw(X(1), X(2), X(3), 4);
    "mov x9, x20" 0xAA14_03E9 mov_x(X(9), X(20));
    "mov w9, w20" 0x2A14_03E9 mov_w(X(9), X(20));
    "mvn w9, w20" 0x2A34_03E9 mvn_w(X(9), X(20));
    "negs w9, w20" 0x6B14_03E9 negs_w(X(9), X(20));
    "add sp, sp, #160" 0x9102_83FF add_imm_x(SP, SP, 160);
    "sub sp, sp, #4095" 0xD13F_FFFF sub_imm_x(SP, SP, 4095);
    "adds w1, w2, #7" 0x3100_1C41 adds_imm_w(X(1), X(2), 7);
    "subs w1, w2, #7" 0x7100_1C41 subs_imm_w(X(1), X(2), 7);
    "cmp w5, #10" 0x7100_28BF cmp_imm_w(X(5), 10);
    "cmn w5, #10" 0x3100_28BF cmn_imm_w(X(5), 10);
    "cmp w5, w6" 0x6B06_00BF cmp_w(X(5), X(6));
    "cmp x5, x6" 0xEB06_00BF cmp_x(X(5), X(6));
    "cmp x5, w6, sxtw" 0xEB26_C0BF cmp_sxtw(X(5), X(6));
    "lsl w5, w6, #0" 0x5300_7CC5 lsl_imm_w(X(5), X(6), 0);
    "lsr w5, w6, #0" 0x5300_7CC5 lsr_imm_w(X(5), X(6), 0);
    "asr w5, w6, #0" 0x1300_7CC5 asr_imm_w(X(5), X(6), 0);
    "lsl w5, w6, #1" 0x531F_78C5 lsl_imm_w(X(5), X(6), 1);
    "lsr w5, w6, #1" 0x5301_7CC5 lsr_imm_w(X(5), X(6), 1);
    "asr w5, w6, #1" 0x1301_7CC5 asr_imm_w(X(5), X(6), 1);
    "lsl w5, w6, #31" 0x5301_00C5 lsl_imm_w(X(5), X(6), 31);
    "lsr w5, w6, #31" 0x531F_7CC5 lsr_imm_w(X(5), X(6), 31);
    "asr w5, w6, #31" 0x131F_7CC5 asr_imm_w(X(5), X(6), 31);
    "cset w7, lt" 0x1A9F_A7E7 cset(X(7), Cond::Lt);
    "cset w7, eq" 0x1A9F_17E7 cset(X(7), Cond::Eq);
    "csel x7, x8, x9, vs" 0x9A89_6107 csel_x(X(7), X(8), X(9), Cond::Vs);
    "csel x7, xzr, x9, hi" 0x9A89_83E7 csel_x(X(7), XZR, X(9), Cond::Hi);
    "ldr x4, [x19, #32760]" 0xF97F_FE64 ldr_x(X(4), X(19), 32760);
    "str x4, [x19, #8]" 0xF900_0664 str_x(X(4), X(19), 8);
    "ldr w4, [x19, #16380]" 0xB97F_FE64 ldr_w(X(4), X(19), 16380);
    "str w4, [x19, #4]" 0xB900_0664 str_w(X(4), X(19), 4);
    "ldrh w4, [x19, #8190]" 0x797F_FE64 ldr_h(X(4), X(19), 8190);
    "ldrb w4, [x19, #4095]" 0x397F_FE64 ldr_b(X(4), X(19), 4095);
    "strb w4, [x19, #1]" 0x3900_0664 str_b(X(4), X(19), 1);
    "ldr d4, [x19, #64]" 0xFD40_2264 ldr_d(D(4), X(19), 64);
    "str d4, [x19, #72]" 0xFD00_2664 str_d(D(4), X(19), 72);
    "ldrb w4, [x5, w6, uxtw]" 0x3866_48A4 ldr_b_at(X(4), X(5), X(6));
    "ldrsb w4, [x5, w6, uxtw]" 0x38E6_48A4 ldrs_b_at(X(4), X(5), X(6));
    "ldrh w4, [x5, w6, uxtw #1]" 0x7866_58A4 ldr_h_at(X(4), X(5), X(6));
    "ldrsh w4, [x5, w6, uxtw #1]" 0x78E6_58A4 ldrs_h_at(X(4), X(5), X(6));
    "ldr w4, [x5, w6, uxtw #2]" 0xB866_58A4 ldr_w_at(X(4), X(5), X(6));
    "ldr s4, [x5, w6, uxtw #2]" 0xBC66_58A4 ldr_s_at(D(4), X(5), X(6));
    "ldr d4, [x5, w6, uxtw #3]" 0xFC66_58A4 ldr_d_at(D(4), X(5), X(6));
    "strb w4, [x5, w6, uxtw]" 0x3826_48A4 str_b_at(X(4), X(5), X(6));
    "strh w4, [x5, w6, uxtw #1]" 0x7826_58A4 str_h_at(X(4), X(5), X(6));
    "str w4, [x5, w6, uxtw #2]" 0xB826_58A4 str_w_at(X(4), X(5), X(6));
    "str s4, [x5, w6, uxtw #2]" 0xBC26_58A4 str_s_at(D(4), X(5), X(6));
    "str d4, [x5, w6, uxtw #3]" 0xFC26_58A4 str_d_at(D(4), X(5), X(6));
    "stp x19, x20, [sp, #16]" 0xA901_53F3 stp_x(X(19), X(20), SP, 16);
    "ldp x29, x30, [sp, #-512]" 0xA960_7BFD ldp_x(X(29), X(30), SP, -512);
    "stp d8, d9, [sp, #504]" 0x6D1F_A7E8 stp_d(D(8), D(9), SP, 504);
    "ldp d8, d9, [sp]" 0x6D40_27E8 ldp_d(D(8), D(9), SP, 0);
    "fadd d1, d20, d31" 0x1E7F_2A81 fadd(D(1), D(20), D(31));
    "fsub d1, d20, d31" 0x1E7F_3A81 fsub(D(1), D(20), D(31));
    "fmul d1, d20, d31" 0x1E7F_0A81 fmul(D(1), D(20), D(31));
    "fdiv d1, d20, d31" 0x1E7F_1A81 fdiv(D(1), D(20), D(31));
    "fmov d1, d20" 0x1E60_4281 fmov_d(D(1), D(20));
    "fneg d1, d20" 0x1E61_4281 fneg(D(1), D(20));
    "fabs d1, d20" 0x1E60_C281 fabs(D(1), D(20));
    "fsqrt d1, d20" 0x1E61_C281 fsqrt(D(1), D(20));
    "frintm d1, d20" 0x1E65_4281 frintm(D(1), D(20));
    "frintp d1, d20" 0x1E64_C281 frintp(D(1), D(20));
    "frintz d1, d20" 0x1E65_C281 frintz(D(1), D(20));
    "fmov d1, x20" 0x9E67_0281 fmov_dx(D(1), X(20));
    "fmov x1, d20" 0x9E66_0281 fmov_xd(X(1), D(20));
    "scvtf d1, w20" 0x1E62_0281 scvtf_w(D(1), X(20));
    "ucvtf d1, w20" 0x1E63_0281 ucvtf_w(D(1), X(20));
    "fcvtzs w1, d20" 0x1E78_0281 fcvtzs_w(X(1), D(20));
    "fjcvtzs w1, d20" 0x1E7E_0281 fjcvtzs(X(1), D(20));
    "fcvt d1, s20" 0x1E22_C281 fcvt_d_s(D(1), D(20));
    "fcvt s1, d20" 0x1E62_4281 fcvt_s_d(D(1), D(20));
    "fcmp d1, d20" 0x1E74_2020 fcmp(D(1), D(20));
    "fcmp d20, #0.0" 0x1E60_2288 fcmp_zero(D(20));
    "br x9" 0xD61F_0120 br(X(9));
    "blr x9" 0xD63F_0120 blr(X(9));
    "ret" 0xD65F_03C0 ret();
    "brk #7" 0xD420_00E0 brk(7);
    "mov w3, #-2" 0x1280_0023 mov_imm_w(X(3), -2);
    "mov w3, #65535" 0x529F_FFE3 mov_imm_w(X(3), 65535);
    "mov w3, #131072" 0x52A0_0043 mov_imm_w(X(3), 131_072);
    "mov x3, #0" 0xD280_0003 mov_imm(X(3), 0);
    "mov x3, #-1" 0x9280_0003 mov_imm(X(3), u64::MAX);
    "mov x3, #-65537" 0x92A0_0023 mov_imm(X(3), !65536);
    "mov x3, #0x7ff8000000000000" 0xD2EF_FF03 mov_imm(X(3), 0x7FF8_0000_0000_0000);
};

#[test]
fn cada_instruccion_es_la_que_dice_apple() {
    let shows = std::env::var_os("FARO_TEXTO").is_some();
    for (text, want, write) in CASES {
        let mut asm = Assembler::new();
        write(&mut asm);
        let got = asm.finish(0);
        if shows {
            println!("TEXTO {text}");
            continue;
        }
        assert_eq!(got.len(), 1, "{text}");
        assert_eq!(got[0], *want, "{text}: {:08x} en vez de {want:08x}", got[0]);
    }
}

#[test]
fn los_saltos_llegan_a_su_sitio() {
    let mut asm = Assembler::new();
    let (ahead, behind) = (asm.label(), asm.label());
    asm.bind(behind);
    asm.b(ahead);
    asm.b_if(Cond::Lt, behind);
    asm.cbnz_w(X(3), ahead);
    asm.tbz(X(4), 5, behind);
    asm.bind(ahead);
    asm.ret();
    // `b +16`, `b.lt -4`, `cbnz w3, +8`, `tbz w4, #5, -12`
    assert_eq!(asm.finish(0), [0x1400_0004, 0x54FF_FFEB, 0x3500_0043, 0x362F_FFA4, 0xD65F_03C0]);
}

#[test]
#[should_panic(expected = "distancia")]
fn una_distancia_que_no_cabe_no_se_convierte_en_otra() {
    Assembler::new().ldr_x(X(0), X(1), 32768);
}

/// Ejecuta un programa que recibe un número y devuelve otro.
fn run(write: impl Fn(&mut Assembler), a: usize) -> Option<u64> {
    let mut asm = Assembler::new();
    write(&mut asm);
    asm.ret();
    let at = Space::new()?.add(&asm.finish(0))?;
    // SAFETY: solo toca registros que puede usar cualquier función. El sitio ya está libre, pero nadie ha escrito otra cosa en él.
    Some(unsafe { Space::enter(at, a, 0) })
}

#[test]
fn los_numeros_llegan_enteros() {
    let mut all =
        vec![0, 1, 0xFFFF, 0x10000, u64::MAX, u64::MAX - 1, 0x7FF8 << 48, 0xFFFF_0000_FFFF_1234, 0x1234_FFFF_FFFF_FFFF];
    all.extend((0..64).flat_map(|bit| [1_u64 << bit, !(1_u64 << bit), (1_u64 << bit).wrapping_mul(0x9E37_79B9)]));
    for value in all {
        let got = run(|asm| asm.mov_imm(X(0), value), 0);
        assert!(got.is_none_or(|got| got == value), "{value:x} se convierte en {got:x?}");
        let got = run(|asm| asm.mov_imm_w(X(0), value as i32), 0);
        assert!(got.is_none_or(|got| got == u64::from(value as u32)), "{:x} se convierte en {got:x?}", value as i32);
    }
}

#[test]
fn la_conversion_de_javascript_da_la_vuelta() {
    for (number, want) in [(4294967296.0 + 5.0, 5), (-1.9, -1), (f64::NAN, 0), (2147483648.0, i32::MIN), (1e300, 0)] {
        let convert = |asm: &mut Assembler| {
            asm.fmov_dx(D(0), X(0));
            asm.fjcvtzs(X(0), D(0));
        };
        let got = run(convert, f64::to_bits(number) as usize);
        assert!(got.is_none_or(|got| got as i32 == want), "{number}: {got:?}");
    }
}

#[test]
fn muchos_programas_caben_y_se_devuelven() {
    let make = |n: usize| {
        let mut space = Space::new()?;
        let mut starts = Vec::new();
        for part in 0..n % 5 + 1 {
            let mut asm = Assembler::new();
            asm.mov_imm(X(0), (n * 10 + part) as u64);
            (0..n % 700).for_each(|_| asm.add_imm_x(X(0), X(0), 1));
            asm.ret();
            starts.push(space.add(&asm.finish(0))?);
        }
        Some((n, space, starts))
    };
    let mut kept = Vec::new();
    // Todos a la vez no cabrían: los que se sueltan tienen que dejar su sitio a los demás.
    for n in 0..6000 {
        let Some(program) = make(n) else {
            assert!(Space::new().is_none(), "se ha acabado el sitio");
            return;
        };
        if n % 3 == 0 {
            kept.push(program);
        }
        if kept.len() > 100 {
            kept.remove(n % 100);
        }
    }
    for (n, _space, starts) in &kept {
        for (part, at) in starts.iter().enumerate() {
            // SAFETY: solo toca `x0`, y su sitio sigue siendo suyo.
            assert_eq!(unsafe { Space::enter(*at, 0, 0) }, (n * 10 + part + n % 700) as u64);
        }
    }
}

#[test]
fn se_salta_de_una_parte_a_otra_y_se_cambia_el_destino() {
    let Some(mut space) = Space::new() else { return };
    let answer = |space: &mut Space, n: i32| {
        let mut asm = Assembler::new();
        asm.mov_imm_w(X(0), n);
        asm.ret();
        space.add(&asm.finish(0)).unwrap()
    };
    let (one, two) = (answer(&mut space, 1), answer(&mut space, 2));
    let mut asm = Assembler::new();
    asm.b_to(one);
    let base = space.reserve(4).unwrap();
    let start = space.add(&asm.finish(base)).unwrap();
    assert_eq!(start, base);
    // SAFETY: solo tocan `x0`.
    assert_eq!(unsafe { Space::enter(start, 0, 0) }, 1);
    space.redirect(start, two);
    // SAFETY: igual.
    assert_eq!(unsafe { Space::enter(start, 0, 0) }, 2);
}

#[test]
fn se_sabe_donde_esta_una_etiqueta() {
    let Some(mut space) = Space::new() else { return };
    let mut asm = Assembler::new();
    let (there, back) = (asm.label(), asm.label());
    asm.b(there);
    asm.bind(back);
    asm.mov_imm_w(X(0), 7);
    asm.ret();
    asm.bind(there);
    asm.adr(X(9), back);
    asm.br(X(9));
    let at = space.add(&asm.finish(0)).unwrap();
    // SAFETY: solo toca `x0` y `x9`.
    assert_eq!(unsafe { Space::enter(at, 0, 0) }, 7);
}
