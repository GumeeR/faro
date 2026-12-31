//! Las nueve escrituras de la India que Unicode codificó primero: devanagari, bengalí, gurmukhi, gujarati, oriya,
//! tamil, telugu, canarés y malayalam.
//!
//! Una sílaba es un grupo de consonantes sin vocal entre medias, unidas con un signo que en hindi se llama *halant* o
//! *virama*, y la vocal del final. Una de ellas, la *base*, conserva su forma; las demás se dibujan a medias, debajo o
//! detrás. La norma es la de Microsoft, y de lo que no dice o dice mal se hace lo que hace HarfBuzz, que es lo que
//! esperan las fuentes:
//!
//! 1. [`find_syllables`]: se buscan las sílabas.
//! 2. [`reorder_first`]: se elige la base y cada signo se lleva a su sitio, cerca de la consonante a la que afecta.
//! 3. La fuente cambia las consonantes por sus formas (`rphf`, `half`, `blwf`…).
//! 4. [`reorder_last`]: visto lo que ha conseguido la fuente, la vocal izquierda y la `r` inicial se colocan en su sitio
//!    definitivo.
//! 5. La fuente da los últimos retoques.

use std::sync::OnceLock;

use super::grammar::Grammar;
use super::syllables::{self, Class, Place, class_and_place, insert_circles, kind, mark_all_syllables, syllables};
use crate::shape::ShapeFont;
use crate::shape::buffer::{Buffer, GlyphInfo};
use crate::shape::plan::{Builder, GSUB, Plan, usage};
use crate::shape::props::glyph;
use crate::shape::would::would_substitute;
use crate::{Script, ucd};

/// Tipos de sílaba. Su número es el lugar que ocupan aquí.
const KINDS: &[&str] =
    &["consonant_syllable", "vowel_syllable", "standalone", "symbol_syllable", "lone_sign", "broken", "any"];
const LAST_REORDERED: u8 = 2;
const BROKEN: u8 = 5;

const DEFINITIONS: &[(&str, &str)] = &[
    ("c", "C | Ra"),
    ("n", "(ZWNJ? RS)? (N N?)?"),
    ("z", "ZWJ | ZWNJ"),
    ("reph", "Ra H | Repha"),
    ("sm", "SM | SMPst"),
    ("cn", "c ZWJ? n?"),
    ("matra", "z* (M | sm? MPst) N? H?"),
    ("tail", "(z? sm sm? ZWNJ?)? A*"),
    ("halant", "z? H (ZWJ N?)?"),
    ("rest", "(halant cn)* CM? (halant | H ZWNJ | matra*) tail"),
    ("consonant_syllable", "(Repha | CS)? cn rest"),
    ("vowel_syllable", "reph? V n? (ZWJ | rest)"),
    ("standalone", "((Repha | CS)? Placeholder | reph? Circle) n? rest"),
    ("symbol_syllable", "Symbol N? tail"),
    ("lone_sign", "SMPst"),
    ("broken", "reph? n? rest"),
];

/// Las letras que pueden ser la base.
const CONSONANTS: u64 =
    Class::set(&[Class::C, Class::CS, Class::Ra, Class::CM, Class::V, Class::Placeholder, Class::Circle]);
const JOINERS: u64 = Class::set(&[Class::ZWJ, Class::ZWNJ]);
const VOWEL_SIGNS: u64 = Class::set(&[Class::M, Class::MPst]);
const HALANT: u64 = Class::set(&[Class::H]);

/// Cómo se forma la `r` que abre la sílaba.
#[derive(Clone, Copy, PartialEq, Eq)]
enum RephMode {
    /// Con `r` y virama.
    Implicit,
    /// Con `r`, virama y U+200D.
    Explicit,
    /// Tiene su propio carácter.
    Encoded,
}

/// En qué se diferencia cada escritura.
#[derive(Clone, Copy)]
struct Config {
    script: &'static [u8; 4],
    virama: u32,
    /// Detrás de qué va la `r` inicial.
    reph_place: Place,
    reph_mode: RephMode,
    /// Si también las consonantes de delante de la base tienen forma de debajo.
    below_before_base: bool,
}

#[rustfmt::skip]
const CONFIGS: [Config; 9] = {
    use RephMode::{Encoded, Explicit, Implicit};
    const fn config(
        script: &'static [u8; 4],
        virama: u32,
        reph_place: Place,
        reph_mode: RephMode,
        below_before_base: bool,
    ) -> Config {
        Config { script, virama, reph_place, reph_mode, below_before_base }
    }
    [
        config(b"Deva", 0x94d, Place::BeforePost, Implicit, true),
        config(b"Beng", 0x9cd, Place::AfterBelow, Implicit, true),
        config(b"Guru", 0xa4d, Place::BeforeBelow, Implicit, true),
        config(b"Gujr", 0xacd, Place::BeforePost, Implicit, true),
        config(b"Orya", 0xb4d, Place::AfterMain, Implicit, true),
        config(b"Taml", 0xbcd, Place::AfterPost, Implicit, true),
        config(b"Telu", 0xc4d, Place::AfterPost, Explicit, false),
        config(b"Knda", 0xccd, Place::AfterPost, Implicit, false),
        config(b"Mlym", 0xd4d, Place::AfterMain, Encoded, true),
    ]
};

const MALAYALAM: Script = Script::new(b"Mlym");
const TAMIL: Script = Script::new(b"Taml");
const KANNADA: Script = Script::new(b"Knda");

/// Verdadero si la escritura se compone aquí.
pub(super) fn covers(script: Script) -> bool {
    CONFIGS.iter().any(|config| *config.script == script.code())
}

pub(super) fn collect_features(b: &mut Builder) {
    const SYLLABLE: u8 = usage::PER_SYLLABLE | usage::MANUAL_JOINERS;
    b.pause(Some(find_syllables));
    b.enable(b"locl", usage::PER_SYLLABLE);
    b.enable(b"ccmp", usage::PER_SYLLABLE);
    b.pause(Some(reorder_first));
    // Una detrás de otra: cada una trabaja sobre lo que ha dejado la anterior. Las que solo se reservan son para los
    // glifos que se marcan al reordenar.
    b.enable(b"nukt", SYLLABLE);
    b.pause(None);
    b.enable(b"akhn", SYLLABLE);
    b.pause(None);
    b.reserve(b"rphf", SYLLABLE);
    b.pause(None);
    b.enable(b"rkrf", SYLLABLE);
    for tag in [b"pref", b"blwf", b"abvf", b"half", b"pstf"] {
        b.pause(None);
        b.reserve(tag, SYLLABLE);
    }
    for tag in [b"vatu", b"cjct"] {
        b.pause(None);
        b.enable(tag, SYLLABLE);
    }
    b.pause(Some(reorder_last));
    b.reserve(b"init", SYLLABLE);
    for tag in [b"pres", b"abvs", b"blws", b"psts", b"haln"] {
        b.enable(tag, SYLLABLE);
    }
}

pub(super) fn override_features(b: &mut Builder) {
    b.disable(b"liga");
    b.pause(Some(syllables::clear_syllables));
}

/// Lo que hay que saber de la fuente.
pub(crate) struct IndicPlan {
    config: Config,
    /// Las fuentes de antes de 2005, que siguen una norma anterior: en ella la virama va detrás de la consonante a la
    /// que da forma.
    is_old: bool,
    /// Si al preguntar por una forma no cuentan las reglas con contexto.
    alone: bool,
    reph: Vec<u16>,
    before_base: Vec<u16>,
    below: Vec<u16>,
    after_base: Vec<u16>,
    vattu: Vec<u16>,
    masks: Masks,
}

/// Bits de las características que se activan letra a letra.
struct Masks {
    rphf: u32,
    pref: u32,
    blwf: u32,
    abvf: u32,
    half: u32,
    pstf: u32,
    init: u32,
}

impl IndicPlan {
    pub fn new(plan: &Plan) -> Option<IndicPlan> {
        let config = *CONFIGS.iter().find(|config| *config.script == plan.script.code())?;
        // El nombre moderno de cada escritura acaba en 2: `dev2`.
        let is_old = plan.chosen[GSUB].script.last_letter() != b'2';
        Some(IndicPlan {
            config,
            is_old,
            alone: !is_old && plan.script != MALAYALAM,
            reph: plan.stage_lookups(b"rphf"),
            before_base: plan.stage_lookups(b"pref"),
            below: plan.stage_lookups(b"blwf"),
            after_base: plan.stage_lookups(b"pstf"),
            vattu: plan.stage_lookups(b"vatu"),
            masks: Masks {
                rphf: plan.one_mask(b"rphf"),
                pref: plan.one_mask(b"pref"),
                blwf: plan.one_mask(b"blwf"),
                abvf: plan.one_mask(b"abvf"),
                half: plan.one_mask(b"half"),
                pstf: plan.one_mask(b"pstf"),
                init: plan.one_mask(b"init"),
            },
        })
    }

    /// Dónde va una consonante según las formas que tenga en la fuente.
    fn consonant_place(&self, font: &ShapeFont, consonant: u16, virama: u16) -> Place {
        // En la norma vieja la virama va detrás y en la nueva delante, pero hay fuentes que mezclan las dos: se prueban
        // ambas.
        let has = |lookups: &[u16]| {
            [[virama, consonant], [consonant, virama]].iter().any(|glyphs| self.would(font, lookups, glyphs))
        };
        if has(&self.below) || has(&self.vattu) {
            Place::Below
        } else if has(&self.after_base) || has(&self.before_base) {
            Place::Post
        } else {
            Place::Base
        }
    }

    fn would(&self, font: &ShapeFont, lookups: &[u16], glyphs: &[u16]) -> bool {
        font.face.gsub().is_some_and(|gsub| would_substitute(gsub, lookups, glyphs, self.alone))
    }
}

/// Verdadero si el elemento es de una de esas clases. Una ligadura ya no es de ninguna.
fn is(info: &GlyphInfo, classes: u64) -> bool {
    info.glyph_props & glyph::LIGATED == 0 && classes >> info.category & 1 != 0
}

/// Lo mismo, contando también las ligaduras.
fn was(info: &GlyphInfo, classes: u64) -> bool {
    classes >> info.category & 1 != 0
}

fn is_a(info: &GlyphInfo, class: Class) -> bool {
    info.category == class as u8
}

/// Verdadero si se ha ligado con otros y sigue siendo uno solo.
fn is_whole_ligature(info: &GlyphInfo) -> bool {
    info.glyph_props & (glyph::LIGATED | glyph::MULTIPLIED) == glyph::LIGATED
}

/// Apunta la clase de cada carácter, antes de que pasen a ser glifos.
pub(super) fn classify(buffer: &mut Buffer) {
    for info in &mut buffer.info {
        let (class, place) = class_and_place(info.code);
        (info.category, info.position) = (class as u8, place as u8);
        // Hace falta para saber si una sílaba empieza palabra, y entonces ya no quedarán caracteres.
        let is_letter = char::from_u32(info.code).is_some_and(|c| c.is_alphabetic() && !c.is_numeric());
        info.unicode.set_in_word(is_letter || info.unicode.is_mark() || ucd::is_default_ignorable(info.code));
    }
}

fn find_syllables(_: &Plan, _: &ShapeFont, buffer: &mut Buffer) {
    static GRAMMAR: OnceLock<Grammar> = OnceLock::new();
    mark_all_syllables(buffer, GRAMMAR.get_or_init(|| Grammar::new(Class::NAMES, DEFINITIONS, KINDS)));
}

/// Primera reordenación, antes de que la fuente cambie las consonantes.
fn reorder_first(plan: &Plan, font: &ShapeFont, buffer: &mut Buffer) {
    let super::Data::Indic(data) = &plan.script_data else { return };
    if let Some(virama) = font.glyph(data.config.virama) {
        for info in buffer.info.iter_mut().filter(|info| info.position == Place::Base as u8) {
            info.position = data.consonant_place(font, info.code as u16, virama) as u8;
        }
    }
    insert_circles(font, buffer, BROKEN, (Class::Circle as u8, Place::End), Some(Class::Repha as u8));
    for syllable in syllables(buffer) {
        if kind(&buffer.info[syllable.start]) <= LAST_REORDERED || kind(&buffer.info[syllable.start]) == BROKEN {
            First { data, font, buffer, script: plan.script, start: syllable.start, end: syllable.end }.reorder();
        }
    }
}

/// La primera reordenación de una sílaba.
struct First<'a> {
    data: &'a IndicPlan,
    font: &'a ShapeFont<'a>,
    buffer: &'a mut Buffer,
    script: Script,
    start: usize,
    end: usize,
}

impl First<'_> {
    fn reorder(&mut self) {
        let (start, end) = (self.start, self.end);
        // En canarés, por costumbre, `r` + virama + U+200D vale lo mismo que `r` + U+200D + virama.
        if self.script == KANNADA
            && end - start >= 3
            && is(&self.buffer.info[start], Class::set(&[Class::Ra]))
            && is(&self.buffer.info[start + 1], HALANT)
            && is(&self.buffer.info[start + 2], Class::set(&[Class::ZWJ]))
        {
            self.buffer.merge_clusters(start + 1, start + 3);
            self.buffer.info.swap(start + 1, start + 2);
        }
        let (base, has_reph) = self.find_base();
        self.assign_places(base, has_reph);
        let base = self.sort();
        self.activate(base);
    }

    /// Busca la consonante principal: la última que no tenga forma de debajo ni de detrás. Devuelve también si la
    /// sílaba empieza por una `r` que será un signo.
    fn find_base(&self) -> (usize, bool) {
        let (data, info) = (self.data, &self.buffer.info);
        let (start, end) = (self.start, self.end);
        let skip_joiners = |from: usize| from + info[from..end].iter().take_while(|info| is(info, JOINERS)).count();
        let mode = data.config.reph_mode;
        let can_be_reph = data.masks.rphf != 0
            && end - start >= 3
            && match mode {
                RephMode::Implicit => !is(&info[start + 2], JOINERS),
                RephMode::Explicit => is_a(&info[start + 2], Class::ZWJ),
                RephMode::Encoded => false,
            };
        let (mut base, mut limit, mut has_reph) = (end, start, false);
        if can_be_reph {
            let glyphs = [0, 1, 2].map(|i| info[start + i].code as u16);
            let forms = |count: usize| data.would(self.font, &data.reph, &glyphs[..count]);
            if forms(2) || mode == RephMode::Explicit && forms(3) {
                (base, limit, has_reph) = (start, skip_joiners(start + 2), true);
            }
        } else if mode == RephMode::Encoded && is_a(&info[start], Class::Repha) {
            (base, limit, has_reph) = (start, skip_joiners(start + 1), true);
        }

        let mut seen_below = false;
        for i in (limit..end).rev() {
            if is(&info[i], CONSONANTS) {
                base = i;
                let is_below = info[i].position == Place::Below as u8;
                // Las de detrás tienen que ir después de las de debajo: si no, no cuentan como tales.
                if !is_below && (info[i].position != Place::Post as u8 || seen_below) {
                    break;
                }
                seen_below |= is_below;
            } else if start < i && is_a(&info[i], Class::ZWJ) && is_a(&info[i - 1], Class::H) {
                // U+200D detrás de una virama pide la forma media, y lo que va delante no puede ser la base.
                break;
            }
        }
        // Sin otra consonante, la `r` es una letra corriente.
        if has_reph && base == start && limit - base <= 2 {
            has_reph = false;
        }
        (base, has_reph)
    }

    /// Decide el sitio de cada elemento.
    fn assign_places(&mut self, base: usize, has_reph: bool) {
        let (start, end) = (self.start, self.end);
        let info = &mut self.buffer.info;
        for info in &mut info[start..base] {
            info.position = info.position.min(Place::BeforeBase as u8);
        }
        if base < end {
            info[base].position = Place::Base as u8;
        }
        if has_reph {
            info[start].position = Place::Reph as u8;
        }

        // En la norma vieja la primera virama de detrás de la base se lleva al final, detrás de la última consonante.
        // En canarés, no si ya hay otra.
        if self.data.is_old
            && let Some(halant) = (base + 1..end).find(|i| is_a(&info[*i], Class::H))
        {
            let stops = |i: &usize| is(&info[*i], CONSONANTS) || self.script == KANNADA && is_a(&info[*i], Class::H);
            if let Some(last) = (halant + 1..end).rev().find(stops).filter(|i| !is_a(&info[*i], Class::H)) {
                info[halant..=last].rotate_left(1);
            }
        }

        // Los signos que acompañan a otro se mueven con él.
        let mut last = Place::Start as u8;
        const ATTACHED: u64 = Class::set(&[Class::ZWJ, Class::ZWNJ, Class::N, Class::RS, Class::CM, Class::H]);
        for i in start..end {
            if was(&info[i], ATTACHED) {
                info[i].position = last;
                // Salvo la virama de una vocal izquierda, que se queda donde estaba.
                if is_a(&info[i], Class::H) && last == Place::LeftVowel as u8 {
                    let stays = info[start..i].iter().rfind(|info| info.position != Place::LeftVowel as u8);
                    info[i].position = stays.map_or(last, |info| info.position);
                }
            } else if info[i].position != Place::Modifier as u8 {
                if is_a(&info[i], Class::MPst) && i > start && is_a(&info[i - 1], Class::SM) {
                    info[i - 1].position = info[i].position;
                }
                last = info[i].position;
            }
        }

        // Y cada consonante de detrás de la base se queda con lo que haya entre ella y la anterior.
        let mut last = base;
        for i in base + 1..end {
            if is(&info[i], CONSONANTS) {
                let position = info[i].position;
                for info in info[last + 1..i].iter_mut().filter(|info| info.position < Place::Modifier as u8) {
                    info.position = position;
                }
                last = i;
            } else if was(&info[i], VOWEL_SIGNS) {
                last = i;
            }
        }
    }

    /// Ordena la sílaba por el sitio de cada elemento y une los grupos de los que se cruzan. Devuelve dónde ha quedado
    /// la base.
    fn sort(&mut self) -> usize {
        let (start, end) = (self.start, self.end);
        let mut order: Vec<usize> = (start..end).collect();
        order.sort_by_key(|i| self.buffer.info[*i].position);
        let sorted: Vec<GlyphInfo> = order.iter().map(|i| self.buffer.info[*i]).collect();
        self.buffer.info[start..end].copy_from_slice(&sorted);

        let info = &self.buffer.info;
        let base = (start..end).find(|i| info[*i].position == Place::Base as u8).unwrap_or(end);
        // Varias vocales izquierdas seguidas se dibujan al revés de como se escriben, cada una con sus signos detrás.
        let mut left = (start..base).filter(|i| info[*i].position == Place::LeftVowel as u8);
        if let Some(first) = left.next()
            && let Some(last) = left.next_back()
        {
            self.buffer.info[first..=last].reverse();
            order[first - start..=last - start].reverse();
            let mut from = first;
            for i in first..=last {
                if was(&self.buffer.info[i], VOWEL_SIGNS) {
                    self.buffer.info[from..=i].reverse();
                    order[from - start..=i - start].reverse();
                    from = i + 1;
                }
            }
        }

        if base < end && (self.data.is_old || end - start > 127) {
            self.buffer.merge_clusters(base, end);
            return base;
        }
        // Un signo suelto detrás de un círculo puede quedarse con el sitio de la base. Entonces HarfBuzz no une nada, y
        // los grupos dejan de ir en orden, que es algo con lo que cuenta quien coloca el cursor.
        let first = if base < end { base } else { start };
        // Un elemento que ahora está en `i` venía de `order[i]`. Siguiendo la cadena sale cada grupo de los que han
        // cambiado de sitio entre sí.
        let mut seen = vec![false; end - start];
        for i in first..end {
            if seen[i - start] {
                continue;
            }
            let (mut low, mut high, mut j) = (i, i, order[i - start]);
            while j != i {
                (low, high) = (low.min(j), high.max(j));
                seen[j - start] = true;
                j = order[j - start];
            }
            self.buffer.merge_clusters(low.max(first), high + 1);
        }
        base
    }

    /// Activa en cada elemento las características que le tocan por su sitio.
    fn activate(&mut self, base: usize) {
        let (data, masks) = (self.data, &self.data.masks);
        let (start, end) = (self.start, self.end);
        let info = &mut self.buffer.info;
        for info in info[start..end].iter_mut().take_while(|info| info.position == Place::Reph as u8) {
            info.mask |= masks.rphf;
        }
        let before = masks.half | if !data.is_old && data.config.below_before_base { masks.blwf } else { 0 };
        info[start..base].iter_mut().for_each(|info| info.mask |= before);
        let after = masks.blwf | masks.abvf | masks.pstf;
        info[(base + 1).min(end)..end].iter_mut().for_each(|info| info.mask |= after);

        if data.is_old && self.script == Script::new(b"Deva") {
            // En la norma vieja, la `r` también toma su forma de debajo delante de la base, si no la sigue U+200D.
            for i in start..base.saturating_sub(1) {
                let is_eyelash = i + 2 != base && is_a(&info[i + 2], Class::ZWJ);
                if is_a(&info[i], Class::Ra) && is_a(&info[i + 1], Class::H) && !is_eyelash {
                    info[i].mask |= masks.blwf;
                    info[i + 1].mask |= masks.blwf;
                }
            }
        }

        // La primera pareja que la fuente sepa llevar delante de la base.
        if masks.pref != 0 {
            for i in base + 1..end.saturating_sub(1) {
                if data.would(self.font, &data.before_base, &[info[i].code as u16, info[i + 1].code as u16]) {
                    info[i..i + 2].iter_mut().for_each(|info| info.mask |= masks.pref);
                    break;
                }
            }
        }

        // U+200C impide la forma media de lo que tiene delante.
        for i in start + 1..end {
            if is(&info[i], Class::set(&[Class::ZWNJ])) {
                for j in (start..i).rev() {
                    info[j].mask &= !masks.half;
                    // Lo que hay delante de otro U+200C ya está hecho.
                    if is(&info[j], CONSONANTS | Class::set(&[Class::ZWNJ])) {
                        break;
                    }
                }
            }
        }
    }
}

/// Segunda reordenación, con las consonantes ya cambiadas.
fn reorder_last(plan: &Plan, font: &ShapeFont, buffer: &mut Buffer) {
    let super::Data::Indic(data) = &plan.script_data else { return };
    let virama = font.glyph(data.config.virama).map(u32::from);
    for syllable in syllables(buffer) {
        // Una virama que se ha ligado y vuelto a separar sigue siendo una virama.
        const REMADE: u16 = glyph::LIGATED | glyph::MULTIPLIED;
        for info in &mut buffer.info[syllable.clone()] {
            if Some(info.code) == virama && info.glyph_props & REMADE == REMADE {
                info.category = Class::H as u8;
                info.glyph_props &= !REMADE;
            }
        }
        Last { data, buffer, script: plan.script, start: syllable.start, end: syllable.end }.reorder();
    }
}

/// La segunda reordenación de una sílaba.
struct Last<'a> {
    data: &'a IndicPlan,
    buffer: &'a mut Buffer,
    script: Script,
    start: usize,
    end: usize,
}

impl Last<'_> {
    fn reorder(&mut self) {
        let (base, may_move_ra) = self.find_base();
        let base = self.move_left_vowels(base);
        let base = self.move_reph(base);
        if may_move_ra {
            self.move_before_base(base);
        }
        self.mark_initial();
    }

    fn info(&self) -> &[GlyphInfo] {
        &self.buffer.info
    }

    fn is_halant(&self, i: usize) -> bool {
        is(&self.buffer.info[i], HALANT)
    }

    /// Vuelve a buscar la base, que puede haberse ligado. Devuelve también si aún puede haber una consonante que llevar
    /// delante de ella.
    fn find_base(&mut self) -> (usize, bool) {
        let (start, end) = (self.start, self.end);
        let pref = self.data.masks.pref;
        let mut may_move_ra = pref != 0;
        let place = |info: &GlyphInfo| info.position;
        let mut base = (start..end).find(|i| place(&self.buffer.info[*i]) >= Place::Base as u8).unwrap_or(end);
        if base < end {
            if may_move_ra
                && let Some(i) = (base + 1..end).find(|i| self.buffer.info[*i].mask & pref != 0)
                && !(self.buffer.info[i].glyph_props & glyph::SUBSTITUTED != 0
                    && is_whole_ligature(&self.buffer.info[i]))
            {
                // La fuente no ha hecho nada con la candidata: es ella la base.
                base = (i..end).find(|i| !self.is_halant(*i)).unwrap_or(end);
                if base < end {
                    self.buffer.info[base].position = Place::Base as u8;
                }
                may_move_ra = false;
            }
            if base < end && self.script == MALAYALAM {
                base = self.skip_unformed(base);
            }
            if start < base && base < end && place(&self.buffer.info[base]) > Place::Base as u8 {
                base -= 1;
            }
        }
        if base == end && start < base && is(&self.info()[base - 1], Class::set(&[Class::ZWJ])) {
            base -= 1;
        }
        if base < end {
            while start < base && is(&self.info()[base], Class::set(&[Class::N, Class::H])) {
                base -= 1;
            }
        }
        (base, may_move_ra)
    }

    /// En malayalam, si la fuente no tiene la forma de debajo de una consonante, la base pasa a ser esa.
    fn skip_unformed(&mut self, mut base: usize) -> usize {
        let skip_joiners = |buffer: &Buffer, from: usize| {
            from + buffer.info[from..self.end].iter().take_while(|info| is(info, JOINERS)).count()
        };
        let mut i = base + 1;
        while i < self.end {
            i = skip_joiners(self.buffer, i);
            if i == self.end || !self.is_halant(i) {
                break;
            }
            i = skip_joiners(self.buffer, i + 1);
            if i < self.end && is(&self.info()[i], CONSONANTS) && self.info()[i].position == Place::Below as u8 {
                base = i;
                self.buffer.info[base].position = Place::Base as u8;
            }
            i += 1;
        }
        base
    }

    /// Acerca las vocales izquierdas a la base: van detrás de la última consonante que no se haya ligado. Devuelve la
    /// base.
    fn move_left_vowels(&mut self, mut base: usize) -> usize {
        let (start, end) = (self.start, self.end);
        const LEFT: u8 = Place::LeftVowel as u8;
        if start + 1 >= end || start >= base {
            return base;
        }
        let mut target = if base == end { base.saturating_sub(2).max(start) } else { base - 1 };
        // El malayalam y el tamil no tienen formas medias: ahí la vocal va pegada a la base.
        if self.script != MALAYALAM && self.script != TAMIL {
            const STOPS: u64 = Class::set(&[Class::M, Class::MPst, Class::H]);
            loop {
                while target > start && !is(&self.info()[target], STOPS) {
                    target -= 1;
                }
                if !self.is_halant(target) || self.info()[target].position == LEFT {
                    target = start;
                    break;
                }
                // Con U+200D detrás, esa virama no cuenta y se sigue buscando.
                let is_joined = target + 1 < end && is_a(&self.info()[target + 1], Class::ZWJ);
                if !is_joined || target == start {
                    break;
                }
                target -= 1;
            }
        }
        if start < target && self.info()[target].position != LEFT {
            for i in (start + 1..=target).rev() {
                if self.info()[i - 1].position != LEFT {
                    continue;
                }
                let from = i - 1;
                if from < base && base <= target {
                    base -= 1;
                }
                if !self.buffer.spend(target - from) {
                    break;
                }
                self.buffer.info[from..=target].rotate_left(1);
                // Lo que ha saltado sigue siendo un grupo aparte: son medias letras, que en el texto también van
                // delante. Sin base no se sabe.
                self.buffer.merge_clusters(if base < end { target } else { from }, end.min(base + 1));
                target = target.saturating_sub(1);
            }
        } else if let Some(i) = (start..base).find(|i| self.info()[*i].position == LEFT) {
            self.buffer.merge_clusters(i, end.min(base + 1));
        }
        base
    }

    /// Lleva la `r` inicial a su sitio, si la fuente la ha convertido en un signo. Devuelve la base.
    fn move_reph(&mut self, base: usize) -> usize {
        let start = self.start;
        let first = &self.info()[start];
        if start + 1 >= self.end
            || first.position != Place::Reph as u8
            // La que ya venía como signo se mueve solo si la fuente no la ha ligado: si lo ha hecho es que no contaba
            // con que se moviera.
            || is_a(first, Class::Repha) == is_whole_ligature(first)
        {
            return base;
        }
        let target = self.reph_target(base);
        self.buffer.merge_clusters(start, target + 1);
        self.buffer.info[start..=target].rotate_left(1);
        if start < base && base <= target { base - 1 } else { base }
    }

    fn reph_target(&self, base: usize) -> usize {
        let (info, start, end) = (self.info(), self.start, self.end);
        let place = self.data.config.reph_place;
        // Detrás de la primera virama que haya quedado a la vista, y del U+200C o U+200D que la siga.
        if let Some(halant) = (start + 1..base).find(|i| self.is_halant(*i)) {
            return if halant + 1 < base && is(&info[halant + 1], JOINERS) { halant + 1 } else { halant };
        }
        // Detrás de la base y de todo lo que no deba quedar a su derecha.
        let after = |stops: &dyn Fn(u8) -> bool| {
            base + info[(base + 1).min(end)..end].iter().take_while(|info| !stops(info.position)).count()
        };
        if place == Place::AfterMain && base < end {
            return after(&|position| position > Place::AfterMain as u8);
        }
        if place == Place::AfterBelow && base < end {
            return after(&|position| {
                [Place::Post, Place::AfterPost, Place::Modifier].iter().any(|place| *place as u8 == position)
            });
        }
        // Al final de la sílaba, delante de los signos de nasalización.
        let is_modifier = |info: &&GlyphInfo| info.position == Place::Modifier as u8;
        let mut target = end - 1 - info[start + 1..end].iter().rev().take_while(is_modifier).count();
        if self.is_halant(target) {
            // Y delante de la virama de una vocal, para que pueda juntarse con ella.
            let mut i = base + 1;
            while i < target {
                target -= usize::from(was(&info[i], VOWEL_SIGNS));
                i += 1;
            }
        }
        target
    }

    /// Lleva delante de la base la consonante que la fuente ha convertido en una forma para ese sitio.
    fn move_before_base(&mut self, base: usize) {
        let (start, end) = (self.start, self.end);
        let pref = self.data.masks.pref;
        let Some(from) = (base + 1..end).find(|i| self.info()[*i].mask & pref != 0) else { return };
        if !is_whole_ligature(&self.info()[from]) {
            return;
        }
        let mut target = base;
        if self.script != MALAYALAM && self.script != TAMIL {
            const STOPS: u64 = Class::set(&[Class::M, Class::MPst, Class::H]);
            while target > start && !is(&self.info()[target - 1], STOPS) {
                target -= 1;
            }
        }
        if target > start && self.is_halant(target - 1) && target < end && is(&self.info()[target], JOINERS) {
            target += 1;
        }
        self.buffer.merge_clusters(target, from + 1);
        self.buffer.info[target..=from].rotate_right(1);
    }

    /// La vocal izquierda que abre una palabra tiene en bengalí una forma propia.
    fn mark_initial(&mut self) {
        let start = self.start;
        if self.info()[start].position != Place::LeftVowel as u8 {
            return;
        }
        if start == 0 || !self.info()[start - 1].unicode.is_in_word() {
            self.buffer.info[start].mask |= self.data.masks.init;
        } else {
            self.buffer.unsafe_to_break(start - 1, start + 1);
        }
    }
}

/// Letras que no se descomponen aunque Unicode diga cómo: las fuentes las tienen enteras y las partes no significan lo
/// mismo.
pub(super) fn keeps_whole(c: u32) -> bool {
    matches!(c, 0x931 | 0x9dc | 0x9dd | 0xb94)
}

/// Lo que juntan todas estas escrituras, y una pareja que Unicode no junta: la `য়` bengalí.
pub(super) fn compose(a: u32, b: u32) -> Option<u32> {
    if (a, b) == (0x9af, 0x9bc) { Some(0x9df) } else { syllables::compose(a, b) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silabas() {
        let grammar = Grammar::new(Class::NAMES, DEFINITIONS, KINDS);
        let first = |text: &str| {
            let (kind, count) = grammar.longest(text.chars().map(|c| class_and_place(c.into()).0 as u8)).unwrap();
            (KINDS[usize::from(kind)], count)
        };
        assert_eq!(first("क्षत्रिय"), ("consonant_syllable", 3), "la ksha es una sola sílaba");
        assert_eq!(first("त्रिय"), ("consonant_syllable", 4));
        assert_eq!(first("र्की"), ("consonant_syllable", 4));
        assert_eq!(first("आंख"), ("vowel_syllable", 2));
        assert_eq!(first("िक"), ("broken", 1));
        assert_eq!(first("abc"), ("any", 1));
        assert_eq!(first("\u{25cc}ा"), ("standalone", 2));
    }
}
