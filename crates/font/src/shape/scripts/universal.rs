//! El compositor universal: casi cien escrituras de Asia, África y la antigüedad con una sola norma.
//!
//! Es de Microsoft y nació para no tener que escribir un compositor cada vez que Unicode añade una escritura. A cada
//! carácter le da una clase según dos propiedades de Unicode, qué papel tiene en la sílaba y en qué lado se dibuja, y
//! con esas clases una única [gramática](DEFINITIONS) describe las sílabas de todas. De aquí salen el tibetano, el
//! cingalés, el javanés, el balinés, el mongol y hasta los jeroglíficos egipcios.
//!
//! Reordenar es más sencillo que en las [escrituras índicas](super::indic): la `r` inicial va detrás de la letra y las
//! vocales izquierdas delante. Todo lo demás lo hace la fuente.

use std::sync::OnceLock;

use super::arabic::{self, ArabicPlan};
use super::grammar::Grammar;
use super::syllables::{Place, classes, insert_circles, kind, mark_syllables, syllables};
use super::tables;
use crate::Script;
use crate::shape::ShapeFont;
use crate::shape::buffer::{Buffer, GlyphInfo};
use crate::shape::plan::{Builder, Plan, usage};
use crate::shape::props::glyph;

classes! {
    /// Clases de letra. Las que acaban en `Abv`, `Blw`, `Pst` y `Pre` se dibujan encima, debajo, detrás y delante.
    Class {
        /// Lo que no es de ninguna otra clase.
        O,
        /// Letra que puede llevar signos.
        B,
        /// Cifra que se une a otras, en brahmi.
        N,
        /// Raya, espacio o círculo de puntos que hace de letra.
        GB,
        /// Lo que se salta al buscar las sílabas: U+034F y los selectores de variante.
        CGJ,
        /// Consonante que va debajo de otra.
        SUB,
        /// Signo que une dos consonantes.
        H,
        /// El que une dos cifras.
        HN,
        ZWNJ,
        /// Invisible que separa.
        WJ,
        /// Una `r` inicial con forma de signo.
        R,
        /// Consonante que lleva otra encima.
        CS,
        /// Como `H`, pero nunca se ve.
        IS,
        /// El sakot del tai tham.
        Sk,
        /// Jeroglífico, y los signos que los colocan: unión, principio y final de tramo, giro y añadidos.
        G,
        J,
        SB,
        SE,
        HR,
        HM,
        /// Signo que une consonantes o modifica la vocal, en cingalés.
        HVM,
        /// Signo batak que se cambia de sitio.
        RK,
        /// Consonantes finales.
        FAbv,
        FBlw,
        FPst,
        /// Consonantes intermedias.
        MAbv,
        MBlw,
        MPst,
        MPre,
        /// Signos que modifican la consonante.
        CMAbv,
        CMBlw,
        /// Vocales.
        VAbv,
        VBlw,
        VPst,
        VPre,
        /// Signos que modifican la vocal: tonos, nasalización y acentos.
        VMAbv,
        VMBlw,
        VMPst,
        VMPre,
        /// Signos musicales balineses.
        SMAbv,
        /// Signos que modifican la sílaba entera.
        FMAbv,
        FMBlw,
        FMPst,
    }
}

/// Tipos de sílaba. Su número es el lugar que ocupan aquí.
const KINDS: &[&str] = &[
    "virama_terminated",
    "sakot_terminated",
    "standard",
    "number_joiner_terminated",
    "numeral",
    "symbol",
    "hieroglyphs",
    "lone_sign",
    "broken",
    "any",
];
const HIEROGLYPHS: u8 = 6;
const LONE_SIGN: u8 = 7;
const BROKEN: u8 = 8;
const ANY: u8 = 9;
/// Las que se reordenan.
const REORDERED: [u8; 5] = [0, 1, 2, 5, BROKEN];

const DEFINITIONS: &[(&str, &str)] = &[
    ("h", "H | HVM | IS | Sk"),
    ("consonant_modifiers", "CMAbv* CMBlw* ((h B | SUB) CMAbv* CMBlw*)*"),
    ("medials", "MPre? MAbv? MBlw? MPst?"),
    ("vowels", "VPre* VAbv* VBlw* VPst* | H"),
    ("vowel_modifiers", "HVM? VMPre* VMAbv* VMBlw* VMPst*"),
    ("finals", "FAbv* FBlw* FPst*"),
    ("final_modifiers", "FMAbv* FMBlw* | FMPst?"),
    ("start", "(R | CS)? (B | GB)"),
    ("middle", "consonant_modifiers medials vowels vowel_modifiers (Sk B)*"),
    ("standard_tail", "middle finals final_modifiers"),
    ("sakot_tail", "middle Sk"),
    ("virama_tail", "consonant_modifiers (IS | RK)"),
    ("symbol_tail", "SMAbv+"),
    ("number_joiner_tail", "(HN N)* HN"),
    ("numeral_tail", "(HN N)+"),
    ("tail", "standard_tail | sakot_tail | symbol_tail | virama_tail"),
    ("quadrat", "SB* G HR? HM? SE*"),
    ("virama_terminated", "start virama_tail ZWNJ?"),
    ("sakot_terminated", "start sakot_tail ZWNJ?"),
    ("standard", "start standard_tail ZWNJ?"),
    ("number_joiner_terminated", "N number_joiner_tail ZWNJ?"),
    ("numeral", "N numeral_tail? ZWNJ?"),
    ("symbol", "(O | GB | SB) tail? ZWNJ?"),
    ("hieroglyphs", "quadrat (J SB* (G HR? HM? SE*)?)* ZWNJ?"),
    ("lone_sign", "FMPst"),
    ("broken", "R? (tail | number_joiner_tail | numeral_tail) ZWNJ?"),
];

/// Lo que va detrás de la letra: ahí se detiene la `r` inicial.
const AFTER_BASE: u64 = {
    use Class::{
        FAbv, FBlw, FMAbv, FMBlw, FMPst, FPst, MAbv, MBlw, MPre, MPst, VAbv, VBlw, VMAbv, VMBlw, VMPre, VMPst, VPre,
        VPst,
    };
    Class::set(&[
        FAbv, FBlw, FPst, FMAbv, FMBlw, FMPst, MAbv, MBlw, MPst, MPre, VAbv, VBlw, VPst, VPre, VMAbv, VMBlw, VMPst,
        VMPre,
    ])
};
const LEFT: u64 = Class::set(&[Class::VPre, Class::VMPre]);
const HALANTS: u64 = Class::set(&[Class::H, Class::HVM, Class::IS]);

/// Las escrituras que se componen aquí, por orden alfabético de código.
#[rustfmt::skip]
const SCRIPTS: [&[u8; 4]; 88] = [
    b"Adlm", b"Ahom", b"Bali", b"Batk", b"Berf", b"Bhks", b"Brah", b"Bugi", b"Buhd", b"Cakm", b"Cham", b"Chrs", b"Cpmn", b"Diak", b"Dogr",
    b"Dupl", b"Egyp", b"Elym", b"Gara", b"Gong", b"Gonm", b"Gran", b"Gukh", b"Hano", b"Hmng", b"Hmnp", b"Java", b"Kali", b"Kawi", b"Khar",
    b"Khoj", b"Kits", b"Krai", b"Kthi", b"Lana", b"Lepc", b"Limb", b"Mahj", b"Maka", b"Mand", b"Mani", b"Marc", b"Medf", b"Modi", b"Mong",
    b"Mtei", b"Mult", b"Nagm", b"Nand", b"Newa", b"Nkoo", b"Onao", b"Ougr", b"Phag", b"Phlp", b"Plrd", b"Rjng", b"Rohg", b"Saur", b"Shrd",
    b"Sidd", b"Sidt", b"Sind", b"Sinh", b"Sogd", b"Sogo", b"Soyo", b"Sund", b"Sunu", b"Sylo", b"Tagb", b"Takr", b"Tale", b"Tavt", b"Tayo",
    b"Tfng", b"Tglg", b"Tibt", b"Tirh", b"Tnsa", b"Todr", b"Tols", b"Toto", b"Tutg", b"Vith", b"Wcho", b"Yezi", b"Zanb",
];

/// Verdadero si la escritura se compone aquí.
pub(super) fn covers(script: Script) -> bool {
    SCRIPTS.binary_search(&&script.code()).is_ok()
}

/// Formas que toma una sílaba según las que tenga al lado.
const FORMS: [&[u8; 4]; 4] = [b"isol", b"init", b"medi", b"fina"];
const ISOLATED: usize = 0;
const INITIAL: usize = 1;
const MEDIAL: usize = 2;
const FINAL: usize = 3;

pub(super) fn collect_features(b: &mut Builder) {
    const SYLLABLE: u8 = usage::PER_SYLLABLE | usage::MANUAL_ZWJ;
    b.pause(Some(find_syllables));
    b.enable(b"locl", usage::PER_SYLLABLE);
    b.enable(b"ccmp", usage::PER_SYLLABLE);
    b.enable(b"nukt", usage::PER_SYLLABLE);
    b.enable(b"akhn", SYLLABLE);
    // Qué letras se reordenan depende de cuáles cambien aquí.
    b.pause(Some(forget_substitutions));
    b.reserve(b"rphf", SYLLABLE);
    b.pause(Some(record_reph));
    b.enable(b"pref", SYLLABLE);
    b.pause(Some(record_left_form));
    for tag in [b"rkrf", b"abvf", b"blwf", b"half", b"pstf", b"vatu", b"cjct"] {
        b.enable(tag, SYLLABLE);
    }
    b.pause(Some(reorder));
    for tag in FORMS {
        b.reserve(tag, 0);
    }
    b.pause(None);
    for tag in [b"abvs", b"blws", b"haln", b"pres", b"psts"] {
        b.enable(tag, usage::MANUAL_ZWJ);
    }
}

pub(crate) struct UniversalPlan {
    rphf: u32,
    /// Bits de cada una de las [`FORMS`].
    forms: [u32; 4],
    /// En las escrituras cuyas letras se unen, la forma depende de la letra y no de la sílaba.
    arabic: Option<ArabicPlan>,
}

impl UniversalPlan {
    pub fn new(plan: &Plan) -> UniversalPlan {
        // Si la página ha pedido una de las formas, vale para todo el texto y no hay nada que decidir.
        let own_mask = |tag| Some(plan.one_mask(tag)).filter(|mask| mask & plan.global_mask == 0).unwrap_or(0);
        let arabic = arabic::joins(plan.script).then(|| ArabicPlan::new(plan));
        UniversalPlan { rphf: plan.one_mask(b"rphf"), forms: FORMS.map(own_mask), arabic }
    }

    /// Apunta la clase de cada carácter, antes de que pasen a ser glifos.
    pub fn setup_masks(&self, plan: &Plan, buffer: &mut Buffer, before: &str, after: &str) {
        if let Some(arabic) = &self.arabic {
            arabic.setup_masks(plan.script, buffer, before, after);
        }
        buffer.info.iter_mut().for_each(|info| info.category = class(info.code) as u8);
    }
}

fn class(c: u32) -> Class {
    let after = tables::UNIVERSAL.partition_point(|(first, ..)| *first <= c);
    let found = after.checked_sub(1).map(|i| tables::UNIVERSAL[i]).filter(|(_, last, _)| c <= *last);
    found.map_or(Class::O, |(.., class)| class)
}

fn is(info: &GlyphInfo, classes: u64) -> bool {
    classes >> info.category & 1 != 0
}

/// Verdadero si es un signo que une consonantes y la fuente no lo ha ligado ya con nada.
fn is_halant(info: &GlyphInfo) -> bool {
    is(info, HALANTS) && info.glyph_props & glyph::LIGATED == 0
}

fn find_syllables(plan: &Plan, _: &ShapeFont, buffer: &mut Buffer) {
    let super::Data::Universal(data) = &plan.script_data else { return };
    static GRAMMAR: OnceLock<Grammar> = OnceLock::new();
    let grammar = GRAMMAR.get_or_init(|| Grammar::new(Class::NAMES, DEFINITIONS, KINDS));

    let mut items: Vec<(usize, u8)> = Vec::with_capacity(buffer.len());
    // Lo siguiente que no se salta es una marca. Se recorre al revés para saberlo sin volver a mirar.
    let mut mark_follows = false;
    for (i, info) in buffer.info.iter().enumerate().rev() {
        if info.category == Class::CGJ as u8 {
            continue;
        }
        // U+200C separa letras, pero entre una letra y su marca no significa nada.
        if info.category != Class::ZWNJ as u8 || !mark_follows {
            items.push((i, info.category));
        }
        mark_follows = info.unicode.is_mark();
    }
    items.reverse();
    mark_syllables(buffer, grammar, &items);

    for syllable in syllables(buffer) {
        let count = if is(&buffer.info[syllable.start], Class::set(&[Class::R])) { 1 } else { syllable.len().min(3) };
        buffer.info[syllable.start..syllable.start + count].iter_mut().for_each(|info| info.mask |= data.rphf);
    }
    if data.arabic.is_none() {
        choose_forms(data, buffer);
    }
}

/// Activa en cada sílaba la forma que le toca: aislada si no tiene ninguna al lado, y si las tiene inicial, media o
/// final.
fn choose_forms(data: &UniversalPlan, buffer: &mut Buffer) {
    let all = data.forms.iter().fold(0, |all, mask| all | mask);
    if all == 0 {
        return;
    }
    let mut last: Option<(std::ops::Range<usize>, usize)> = None;
    for syllable in syllables(buffer) {
        if matches!(kind(&buffer.info[syllable.start]), HIEROGLYPHS | LONE_SIGN | ANY) {
            last = None;
            continue;
        }
        let mut set = |syllable: std::ops::Range<usize>, form: usize| {
            buffer.info[syllable].iter_mut().for_each(|info| info.mask = info.mask & !all | data.forms[form]);
        };
        let form = if last.is_some() { FINAL } else { ISOLATED };
        if let Some((previous, previous_form)) = last {
            set(previous, if previous_form == FINAL { MEDIAL } else { INITIAL });
        }
        set(syllable.clone(), form);
        last = Some((syllable, form));
    }
}

/// Olvida qué glifos se han cambiado, para poder saber cuáles cambia la característica siguiente.
fn forget_substitutions(_: &Plan, _: &ShapeFont, buffer: &mut Buffer) {
    buffer.info.iter_mut().for_each(|info| info.glyph_props &= !glyph::SUBSTITUTED);
}

fn was_substituted(info: &GlyphInfo) -> bool {
    info.glyph_props & glyph::SUBSTITUTED != 0
}

/// Lo que haya cambiado `rphf` es una `r` inicial.
fn record_reph(plan: &Plan, font: &ShapeFont, buffer: &mut Buffer) {
    let super::Data::Universal(data) = &plan.script_data else { return };
    if data.rphf != 0 {
        for syllable in syllables(buffer) {
            let mut candidates = buffer.info[syllable].iter_mut().take_while(|info| info.mask & data.rphf != 0);
            if let Some(info) = candidates.find(|info| was_substituted(info)) {
                info.category = Class::R as u8;
            }
        }
    }
    forget_substitutions(plan, font, buffer);
}

/// Lo que haya cambiado `pref` se coloca como una vocal izquierda.
fn record_left_form(_: &Plan, _: &ShapeFont, buffer: &mut Buffer) {
    for syllable in syllables(buffer) {
        if let Some(info) = buffer.info[syllable].iter_mut().find(|info| was_substituted(info)) {
            info.category = Class::VPre as u8;
        }
    }
}

fn reorder(_: &Plan, font: &ShapeFont, buffer: &mut Buffer) {
    insert_circles(font, buffer, BROKEN, (Class::B as u8, Place::End), Some(Class::R as u8));
    for syllable in syllables(buffer) {
        if REORDERED.contains(&kind(&buffer.info[syllable.start])) {
            reorder_syllable(buffer, syllable.start, syllable.end);
        }
    }
}

fn reorder_syllable(buffer: &mut Buffer, start: usize, end: usize) {
    // La `r` inicial, hacia delante: hasta el primer signo de detrás de la letra, o hasta el final.
    if is(&buffer.info[start], Class::set(&[Class::R])) && end - start > 1 {
        let stops = |i: &usize| is(&buffer.info[*i], AFTER_BASE) || is_halant(&buffer.info[*i]);
        let target = (start + 1..end).find(stops).unwrap_or(end) - 1;
        buffer.merge_clusters(start, target + 1);
        buffer.info[start..=target].rotate_left(1);
    }
    // Las vocales izquierdas, hacia atrás: hasta el último signo que une consonantes, o hasta el principio.
    let mut target = start;
    for i in start..end {
        let info = &buffer.info[i];
        if is_halant(info) {
            target = i + 1;
        } else if is(info, LEFT) && info.ligature.component() == 0 && target < i {
            if !buffer.spend(i - target) {
                break;
            }
            buffer.merge_clusters(target, i + 1);
            buffer.info[target..=i].rotate_right(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn split(text: &str) -> Vec<(&'static str, usize)> {
        let grammar = Grammar::new(Class::NAMES, DEFINITIONS, KINDS);
        // Sin los que `find_syllables` se salta.
        let classes = text.chars().map(|c| class(c.into()) as u8).filter(|c| *c != Class::CGJ as u8);
        let classes: Vec<u8> = classes.collect();
        let mut from = 0;
        let mut out = Vec::new();
        while from < classes.len() {
            let (kind, count) = grammar.longest(classes[from..].iter().copied()).unwrap();
            out.push((KINDS[usize::from(kind)], count));
            from += count;
        }
        out
    }

    #[test]
    fn escrituras_ordenadas() {
        assert!(SCRIPTS.is_sorted());
        assert!(covers(Script::new(b"Java")) && !covers(Script::new(b"Deva")));
    }

    #[test]
    fn silabas() {
        assert_eq!(split("བོད"), [("standard", 2), ("standard", 1)], "tibetano: bo-d");
        let sinhala = "\u{dc1}\u{dca}\u{200d}\u{dbb}\u{dd3}";
        assert_eq!(split(sinhala), [("standard", 4)], "cingalés: el ZWJ no separa la r de la primera consonante");
        assert_eq!(split("\u{a9ba}"), [("broken", 1)], "una vocal suelta");
        assert_eq!(split("\u{13000}\u{13430}\u{13000}"), [("hieroglyphs", 3)]);
        assert_eq!(split("a "), [("symbol", 1), ("symbol", 1)]);
    }
}
