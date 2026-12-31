//! Plan de composición: qué reglas de la fuente se aplican, en qué orden y a qué glifos.
//!
//! Depende de la fuente, la escritura, el idioma, la dirección y las características pedidas, pero no del texto, así
//! que se calcula una vez y se guarda. Cada característica que no vale para todo el texto tiene unos bits en la máscara
//! de los glifos; las que sí, comparten uno.

use std::sync::OnceLock;

use super::buffer::{Buffer, glyph_flag};
use super::gsub::RANDOM;
use super::language::{language_tags, script_tags};
use super::punctuation::Signs;
use super::scripts::{Shaper, ZeroMarks};
use super::{Direction, Feature, ShapeFont};
use crate::instance::PlanKey;
use crate::tables::otl::{LangSys, LayoutTable};
use crate::{Face, Script, Tag};

/// `GSUB` y `GPOS`, que es como se indexan todas las parejas de este módulo.
pub(crate) const GSUB: usize = 0;
pub(crate) const GPOS: usize = 1;

/// Cómo se usa una característica.
pub(crate) mod usage {
    /// Se activará glifo a glifo.
    pub const NONE: u8 = 0;
    /// Vale para todo el texto.
    pub const GLOBAL: u8 = 1;
    /// Si la fuente no la tiene, se hace algo equivalente.
    pub const HAS_FALLBACK: u8 = 1 << 1;
    /// U+200C interrumpe sus secuencias.
    pub const MANUAL_ZWNJ: u8 = 1 << 2;
    /// U+200D también.
    pub const MANUAL_ZWJ: u8 = 1 << 3;
    pub const MANUAL_JOINERS: u8 = MANUAL_ZWNJ | MANUAL_ZWJ;
    /// Elige una variante al azar.
    pub const RANDOM: u8 = 1 << 5;
    /// No sale de la sílaba.
    pub const PER_SYLLABLE: u8 = 1 << 6;
}

/// Bit de las características globales.
const GLOBAL_BIT: u32 = 31;

/// Paso que se intercala entre reglas, como reordenar una sílaba.
pub(crate) type Pause = fn(&Plan, &ShapeFont, &mut Buffer);

struct Request {
    tag: Tag,
    max: u32,
    default: u32,
    usage: u8,
    stage: [usize; 2],
}

/// Una característica que la fuente tiene y el plan usa.
struct Active {
    tag: Tag,
    index: [Option<u16>; 2],
    stage: [usize; 2],
    shift: u32,
    mask: u32,
    usage: u8,
}

/// Una regla con las condiciones en que se aplica.
#[derive(Clone, Copy)]
pub(crate) struct PlannedLookup {
    pub index: u16,
    pub mask: u32,
    pub auto_zwnj: bool,
    pub auto_zwj: bool,
    pub random: bool,
    pub per_syllable: bool,
}

/// Un grupo de reglas que se aplican por orden de número, y lo que se hace después.
pub(crate) struct StagePlan {
    /// Cuántas reglas hay hasta el final del grupo.
    pub end: usize,
    pub pause: Option<Pause>,
}

pub(crate) struct Plan {
    pub direction: Direction,
    pub script: Script,
    pub shaper: Shaper,
    /// Escritura que se ha encontrado en cada tabla.
    pub chosen: [LangSys; 2],
    /// La fuente no tiene reglas árabes y se usan las de sus formas de presentación.
    borrows_forms: bool,
    active: Vec<Active>,
    pub lookups: [Vec<PlannedLookup>; 2],
    pub stages: [Vec<StagePlan>; 2],
    pub global_mask: u32,
    pub rtlm_mask: u32,
    pub frac_mask: u32,
    pub numr_mask: u32,
    pub dnom_mask: u32,
    pub kern_mask: u32,
    /// Lo que deja un signo chino en la mitad.
    pub halt_mask: u32,
    /// Cómo son esos signos en la fuente. Se averigua la primera vez que hay alguno.
    pub signs: OnceLock<Signs>,
    /// Cómo se coloca y se sustituye, según lo que traiga la fuente.
    pub apply_gpos: bool,
    pub apply_kern: bool,
    pub apply_kerx: bool,
    pub apply_morx: bool,
    /// La fuente no dice qué glifos son marcas: se deduce de los caracteres.
    pub guess_glyph_classes: bool,
    pub zero_marks: bool,
    /// Al quitar el ancho a una marca se desplaza para que quede sobre la letra anterior.
    pub shift_zeroed_marks: bool,
    pub fallback_marks: bool,
    pub aat: super::aat::Selection,
    pub script_data: super::scripts::Data,
}

/// Reúne las características antes de buscar las reglas en la fuente.
pub(crate) struct Builder {
    requests: Vec<Request>,
    stage: [usize; 2],
    pauses: Vec<(usize, Option<Pause>)>,
    /// Si hay que juntar los signos chinos seguidos cuando la fuente no lo hace sola.
    trims_signs: bool,
}

impl Builder {
    fn new() -> Builder {
        Builder { requests: Vec::new(), stage: [0, 0], pauses: Vec::new(), trims_signs: false }
    }

    pub fn add(&mut self, tag: Tag, usage: u8, value: u32) {
        let default = if usage & usage::GLOBAL != 0 { value } else { 0 };
        self.requests.push(Request { tag, max: value, default, usage, stage: self.stage });
    }

    /// Activa una característica para todo el texto.
    pub fn enable(&mut self, tag: &[u8; 4], usage: u8) {
        self.add(Tag::new(tag), usage::GLOBAL | usage, 1);
    }

    /// Desactiva una característica aunque la pida la página.
    pub fn disable(&mut self, tag: &[u8; 4]) {
        self.add(Tag::new(tag), usage::GLOBAL, 0);
    }

    /// Reserva una característica que se activará glifo a glifo.
    pub fn reserve(&mut self, tag: &[u8; 4], usage: u8) {
        self.add(Tag::new(tag), usage, 1);
    }

    /// Cierra el grupo de reglas de `GSUB` en curso. Las que se añadan después se aplican después.
    pub fn pause(&mut self, action: Option<Pause>) {
        self.pauses.push((self.stage[GSUB], action));
        self.stage[GSUB] += 1;
    }
}

impl Plan {
    pub fn new(face: &Face, coords: &[f32], key: &PlanKey) -> Plan {
        let (script, direction, features) = (key.script, key.direction, &key.features);
        let language = key.language.as_deref();
        let mut tables = [face.gsub(), face.gpos()];
        let scripts = script_tags(script);
        let languages = language.map(language_tags).unwrap_or_default();
        let has_forms = |gsub: &LayoutTable| {
            let system = gsub.select(&scripts, &languages);
            [b"isol", b"fina", b"init", b"medi"].iter().any(|tag| gsub.find_feature(system, Tag::new(tag)).is_some())
        };
        let borrows_forms = script == Script::ARABIC
            && face.morx().is_none()
            && !tables[GSUB].is_some_and(has_forms)
            && face.arabic_forms().is_some();
        if borrows_forms {
            tables[GSUB] = face.arabic_forms();
        }
        let none = LangSys::missing();
        let chosen = tables.map(|t| t.map_or(none, |t| t.select(&scripts, &languages)));

        // HarfBuzz y CoreText prefieren las tablas de Apple si la fuente las trae: son las que su diseñador ha probado.
        let apply_morx = face.morx().is_some();
        let natural = Shaper::choose(script, chosen[GSUB].script);
        let shaper = if apply_morx && natural != Shaper::Default { Shaper::Plain } else { natural };

        let mut builder = Builder::new();
        collect_features(&mut builder, shaper, script, direction, features);
        let mut plan = Plan {
            direction,
            script,
            shaper,
            chosen,
            borrows_forms,
            active: Vec::new(),
            lookups: [Vec::new(), Vec::new()],
            stages: [Vec::new(), Vec::new()],
            global_mask: 1 << GLOBAL_BIT,
            rtlm_mask: 0,
            frac_mask: 0,
            numr_mask: 0,
            dnom_mask: 0,
            kern_mask: 0,
            halt_mask: 0,
            signs: OnceLock::new(),
            apply_gpos: false,
            apply_kern: false,
            apply_kerx: false,
            apply_morx,
            guess_glyph_classes: !face.gdef().is_some_and(|g| g.has_classes()),
            zero_marks: false,
            shift_zeroed_marks: false,
            fallback_marks: false,
            aat: super::aat::Selection::default(),
            script_data: super::scripts::Data::None,
        };
        plan.compile(builder, tables, coords);
        plan.decide_positioning(face, natural);
        if apply_morx {
            plan.aat = super::aat::Selection::new(face, features, language);
        }
        plan.script_data = shaper.prepare(&plan);
        plan
    }

    /// Bits de una característica con valor uno, o cero si la fuente no la tiene.
    pub fn one_mask(&self, tag: &[u8; 4]) -> u32 {
        self.find(tag).map_or(0, |f| 1 << f.shift & f.mask)
    }

    /// Las sustituciones que se aplican.
    pub fn gsub<'a>(&self, face: &'a Face) -> Option<&'a LayoutTable> {
        if self.borrows_forms { face.arabic_forms() } else { face.gsub() }
    }

    /// Las reglas de sustitución que se aplican a la vez que una característica.
    pub fn stage_lookups(&self, tag: &[u8; 4]) -> Vec<u16> {
        let Some(stage) = self.find(tag).map(|f| f.stage[GSUB]) else { return Vec::new() };
        let stages = &self.stages[GSUB];
        let start = stage.checked_sub(1).map_or(0, |before| stages[before].end);
        self.lookups[GSUB][start..stages[stage].end].iter().map(|lookup| lookup.index).collect()
    }

    fn find(&self, tag: &[u8; 4]) -> Option<&Active> {
        let tag = Tag::new(tag);
        self.active.binary_search_by_key(&tag, |f| f.tag).ok().map(|i| &self.active[i])
    }

    /// Reparte los bits de la máscara y busca las reglas de cada característica.
    fn compile(&mut self, builder: Builder, tables: [Option<&LayoutTable>; 2], coords: &[f32]) {
        let trims_signs = builder.trims_signs;
        let find = |table: usize, tag| tables[table].and_then(|t| t.find_feature(self.chosen[table], tag));
        let required: [_; 2] =
            std::array::from_fn(|t| tables[t].and_then(|table| table.required_feature(self.chosen[t])));
        let mut required_stage = [0, 0];
        let mut next_bit = glyph_flag::BITS;
        for request in merge(builder.requests) {
            for (stage, found) in
                required_stage.iter_mut().zip(&required).zip(request.stage).map(|((s, r), n)| ((s, n), r))
            {
                if found.is_some_and(|(_, tag)| tag == request.tag) {
                    *stage.0 = stage.1;
                }
            }
            let is_global = request.usage & usage::GLOBAL != 0 && request.max == 1;
            let bits = if is_global { 0 } else { (32 - request.max.leading_zeros()).min(8) };
            if request.max == 0 || next_bit + bits >= GLOBAL_BIT {
                continue;
            }
            let index = [GSUB, GPOS].map(|t| find(t, request.tag));
            if index == [None, None] && request.usage & usage::HAS_FALLBACK == 0 {
                continue;
            }
            let (shift, mask) = if is_global {
                (GLOBAL_BIT, 1 << GLOBAL_BIT)
            } else {
                let mask = ((1 << bits) - 1) << next_bit;
                self.global_mask |= request.default << next_bit & mask;
                (next_bit, mask)
            };
            next_bit += bits;
            self.active.push(Active {
                tag: request.tag,
                index,
                stage: request.stage,
                shift,
                mask,
                usage: request.usage,
            });
        }

        for table in [GSUB, GPOS] {
            let last_stage = if table == GSUB { builder.stage[GSUB] } else { 0 };
            for stage in 0..=last_stage {
                let start = self.lookups[table].len();
                if let Some(layout) = tables[table] {
                    let variation = layout.feature_variation(coords);
                    let lookups = &mut self.lookups[table];
                    let mut add = |index: u16, mask: u32, flags: u8| {
                        lookups.extend(layout.feature_lookups(index, variation).into_iter().map(|index| {
                            PlannedLookup {
                                index,
                                mask,
                                auto_zwnj: flags & usage::MANUAL_ZWNJ == 0,
                                auto_zwj: flags & usage::MANUAL_ZWJ == 0,
                                random: flags & usage::RANDOM != 0,
                                per_syllable: flags & usage::PER_SYLLABLE != 0,
                            }
                        }));
                    };
                    if let Some((index, _)) = required[table].filter(|_| required_stage[table] == stage) {
                        add(index, 1 << GLOBAL_BIT, 0);
                    }
                    for feature in self.active.iter().filter(|f| f.stage[table] == stage) {
                        if let Some(index) = feature.index[table] {
                            add(index, feature.mask, feature.usage);
                        }
                    }
                }
                merge_lookups(&mut self.lookups[table], start);
                let pause = builder.pauses.iter().find(|(s, _)| table == GSUB && *s == stage).and_then(|(_, p)| *p);
                self.stages[table].push(StagePlan { end: self.lookups[table].len(), pause });
            }
            self.lookups[table].shrink_to_fit();
        }

        self.rtlm_mask = self.one_mask(b"rtlm");
        self.frac_mask = self.one_mask(b"frac");
        self.numr_mask = self.one_mask(b"numr");
        self.dnom_mask = self.one_mask(b"dnom");
        self.kern_mask = self.find(b"kern").map_or(0, |f| f.mask);
        // Una fuente con `chws` junta los signos ella sola, y si la página se lo ha quitado es que no los quiere
        // juntos.
        self.halt_mask = if trims_signs && self.find(b"chws").is_none() { self.one_mask(b"halt") } else { 0 };
    }

    /// Elige entre `GPOS`, `kerx` y `kern`, y qué se hace con las marcas si no hay nada mejor. `natural` es el
    /// compositor de la escritura aunque la fuente traiga tablas de Apple.
    fn decide_positioning(&mut self, face: &Face, natural: Shaper) {
        let has_kerx = face.kerx().is_some();
        // Una fuente hebrea con reglas de colocación para otra escritura coloca mal los puntos: mejor deducirlos.
        let has_gpos = face.gpos().is_some()
            && self.shaper.required_gpos_script().is_none_or(|tag| tag == self.chosen[GPOS].script);
        let has_gsub = !self.apply_morx && face.gsub().is_some();
        self.apply_kerx = has_kerx && !(has_gsub && has_gpos);
        self.apply_gpos = !self.apply_kerx && has_gpos;
        let has_gpos_kern = self.find(b"kern").is_some_and(|f| f.index[GPOS].is_some());
        if !self.apply_kerx && !(has_gpos_kern && self.apply_gpos) {
            if has_kerx {
                self.apply_kerx = true;
            } else if natural.uses_kern_table() && face.kern().is_some() {
                self.apply_kern = true;
            }
        }
        let kern = face.kern().filter(|_| self.apply_kern);
        self.zero_marks = self.shaper.zero_marks() != ZeroMarks::Never
            && !self.apply_kerx
            && !kern.is_some_and(|k| k.has_state_machine());
        let can_shift = !self.apply_gpos && !self.apply_kerx && !kern.is_some_and(|k| k.has_cross_stream());
        self.fallback_marks = can_shift && natural.places_marks();
        // Los emoji de Apple cuentan con que no se muevan.
        self.shift_zeroed_marks = can_shift && !self.apply_morx;
    }
}

/// Las características que se aplican siempre, las de la escritura y las que pide quien llama, por ese orden.
fn collect_features(b: &mut Builder, shaper: Shaper, script: Script, direction: Direction, features: &[Feature]) {
    b.enable(b"rvrn", 0);
    b.pause(None);
    match direction {
        Direction::LeftToRight => {
            b.enable(b"ltra", 0);
            b.enable(b"ltrm", 0);
        }
        Direction::RightToLeft => {
            b.enable(b"rtla", 0);
            // Solo para los signos que no se han podido reflejar cambiando de carácter.
            b.reserve(b"rtlm", 0);
        }
    }
    // Fracciones automáticas alrededor de U+2044.
    b.reserve(b"frac", 0);
    b.reserve(b"numr", 0);
    b.reserve(b"dnom", 0);
    b.add(Tag::new(b"rand"), usage::GLOBAL | usage::RANDOM, RANDOM);

    shaper.collect_features(b, script);

    for tag in [b"abvm", b"blwm", b"ccmp", b"locl"] {
        b.enable(tag, 0);
    }
    b.enable(b"mark", usage::MANUAL_JOINERS);
    b.enable(b"mkmk", usage::MANUAL_JOINERS);
    b.enable(b"rlig", 0);
    for tag in [b"calt", b"clig", b"curs", b"dist"] {
        b.enable(tag, 0);
    }
    b.enable(b"kern", usage::HAS_FALLBACK);
    b.enable(b"liga", 0);
    b.enable(b"rclt", 0);

    let is_on = |tag: &[u8; 4]| features.iter().rfind(|f| f.tag == Tag::new(tag)).is_some_and(|f| f.value != 0);
    if !is_on(b"halt") && !is_on(b"palt") {
        b.enable(b"chws", 0);
    }
    for feature in features {
        b.add(feature.tag, usage::GLOBAL, feature.value);
    }
    // Van detrás de las que pide la página para que apagarlas no las quite del todo: `halt` hace falta aunque se
    // apague, y si la fuente tiene `chws` hay que saberlo.
    b.reserve(b"halt", 0);
    b.reserve(b"chws", 0);
    b.trims_signs = ![b"halt", b"palt", b"vhal", b"vpal", b"pwid", b"hwid", b"qwid", b"twid"].into_iter().any(is_on);
    shaper.override_features(b);
}

/// Ordena por etiqueta y junta las repetidas. Las globales mandan sobre las anteriores: así se desactiva `liga`.
fn merge(mut requests: Vec<Request>) -> Vec<Request> {
    requests.sort_by_key(|r| r.tag);
    requests.dedup_by(|new, old| {
        if new.tag != old.tag {
            return false;
        }
        if new.usage & usage::GLOBAL != 0 {
            old.usage |= usage::GLOBAL;
            old.max = new.max;
            old.default = new.default;
        } else {
            old.usage &= !usage::GLOBAL;
            old.max = old.max.max(new.max);
        }
        old.usage |= new.usage & usage::HAS_FALLBACK;
        old.stage = [old.stage[0].min(new.stage[0]), old.stage[1].min(new.stage[1])];
        true
    });
    requests
}

/// Dentro de un grupo, las reglas van por orden de número y cada una se aplica una sola vez.
fn merge_lookups(lookups: &mut Vec<PlannedLookup>, start: usize) {
    let mut group = lookups.split_off(start);
    group.sort_by_key(|l| l.index);
    group.dedup_by(|new, old| {
        if new.index != old.index {
            return false;
        }
        old.mask |= new.mask;
        old.auto_zwnj &= new.auto_zwnj;
        old.auto_zwj &= new.auto_zwj;
        true
    });
    lookups.append(&mut group);
}
