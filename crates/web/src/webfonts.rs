//! Las fuentes de la página: las de `@font-face`, que se piden solo si las usa algún texto, y las que crea un guion con `FontFace`.

use faro_base::hash::{HashMap, HashSet};
use std::sync::Arc;

use faro_css::values::{Content, ContentItem};
use faro_css::{ComputedStyle, FontFace, FontFaceStyle, FontSource, PseudoElement};
use faro_dom::{Document, names};
use faro_font::{
    FaceId, FaceRule, FaceSlope, Family, Feature, FontContext, FontRequest, MetricsOverride, OpenFont, Slope, Tag,
    best_rules,
};
use faro_layout::font_request;
use faro_style::StyleTree;
use faro_url::Url;

use crate::fields::Fields;
use crate::network::{Answer, Purpose};

/// Cuántas fuentes puede crear una página desde un guion, y cuánto pueden ocupar entre todas.
const MAX_CREATED: usize = 4000;
const MAX_CREATED_BYTES: usize = 256 << 20;

/// Cómo va una fuente.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FaceState {
    Unloaded,
    Loading,
    Loaded,
    Failed,
}

/// Una fuente que ofrece la página.
struct Known {
    /// El número con el que la nombran los guiones.
    key: u32,
    face: FontFace,
    rule: FaceRule,
    /// Viene de una hoja de estilos.
    is_css: bool,
    /// Está en `document.fonts`, así que se puede usar.
    is_offered: bool,
    state: FaceState,
    font: Option<OpenFont>,
    /// Lo que se ha añadido al contexto.
    id: Option<FaceId>,
}

impl Known {
    /// La pone en el contexto, o la quita, según lo que toque ahora.
    fn place(&mut self, fonts: &FontContext) {
        if let Some(id) = self.id.take() {
            fonts.remove(id);
        }
        if let Some(font) = self.font.as_ref().filter(|_| self.is_offered) {
            self.id = Some(fonts.add_open(self.rule.clone(), font));
        }
    }

    fn covers(&self, letters: &[char]) -> bool {
        let ranges = &self.face.unicode_range;
        ranges.is_empty()
            || letters.iter().any(|c| ranges.iter().any(|(from, to)| (*from..=*to).contains(&u32::from(*c))))
    }
}

/// Las fuentes que ofrece una página.
#[derive(Default)]
pub(crate) struct WebFonts {
    known: Vec<Known>,
    next_key: u32,
    /// Lo que ocupan las que han traído los guiones.
    created_bytes: usize,
    /// Qué fuente espera cada petición, y por cuál de sus sitios va.
    requests: HashMap<u64, (u32, usize)>,
    /// Las que han empezado a llegar o han terminado y no se ha dicho todavía.
    news: Vec<(u32, FaceState)>,
}

type Start<'a> = &'a mut dyn FnMut(Url, Purpose) -> u64;

impl WebFonts {
    /// Falta alguna que ya se ha pedido.
    pub fn is_loading(&self) -> bool {
        !self.requests.is_empty()
    }

    /// Alguna ha cambiado de estado y no se ha dicho todavía.
    pub fn has_news(&self) -> bool {
        !self.news.is_empty()
    }

    /// Las que han cambiado de estado desde la última vez.
    pub fn take_news(&mut self) -> Vec<(u32, FaceState)> {
        std::mem::take(&mut self.news)
    }

    /// Las de las hojas de estilos, en orden.
    pub fn of_sheets(&self) -> impl Iterator<Item = (u32, &FontFace, FaceState)> {
        self.known.iter().filter(|k| k.is_css).map(|k| (k.key, &k.face, k.state))
    }

    fn get(&mut self, key: u32) -> Option<&mut Known> {
        self.known.iter_mut().find(|k| k.key == key)
    }

    fn push(&mut self, face: FontFace, is_css: bool) -> &mut Known {
        self.next_key += 1;
        let rule = rule_of(&face);
        let state = FaceState::Unloaded;
        let known = Known { key: self.next_key, face, rule, is_css, is_offered: is_css, state, font: None, id: None };
        self.known.push(known);
        self.known.last_mut().expect("se acaba de añadir")
    }

    /// Mira qué reglas hay ahora: quita del contexto las que ya no están.
    pub fn sync(&mut self, styles: &StyleTree, fonts: &FontContext) {
        let current: Vec<&FontFace> = styles.all_rules().flat_map(|rules| rules.font_faces()).collect();
        self.known.retain(|known| {
            let stays = !known.is_css || current.contains(&&known.face);
            if let Some(id) = known.id.filter(|_| !stays) {
                fonts.remove(id);
            }
            stays
        });
        for face in current {
            if face.family.is_some() && !self.known.iter().any(|k| k.is_css && k.face == *face) {
                self.push(face.clone(), true);
            }
        }
    }

    /// Una fuente que crea un guion: de un archivo que ya tiene, o de los sitios que diga `face`. `None` si ya hay demasiadas.
    pub fn create(&mut self, face: FontFace, data: Option<Vec<u8>>) -> Option<(u32, FaceState)> {
        let size = data.as_ref().map_or(0, Vec::len);
        if self.known.len() >= MAX_CREATED || self.created_bytes + size > MAX_CREATED_BYTES {
            return None;
        }
        self.created_bytes += size;
        let known = self.push(face, false);
        if let Some(data) = data {
            known.font = OpenFont::new(data).ok();
            known.state = if known.font.is_some() { FaceState::Loaded } else { FaceState::Failed };
        }
        Some((known.key, known.state))
    }

    /// Cambia lo que dice una fuente. Devuelve si eso puede cambiar alguna letra.
    pub fn describe(&mut self, key: u32, face: FontFace, fonts: &FontContext) -> bool {
        let Some(known) = self.get(key) else { return false };
        known.rule = rule_of(&face);
        known.face = face;
        known.place(fonts);
        known.id.is_some()
    }

    /// Pone una fuente en `document.fonts`, o la quita. Devuelve si eso puede cambiar alguna letra.
    pub fn offer(&mut self, key: u32, is_offered: bool, fonts: &FontContext) -> bool {
        let Some(known) = self.get(key).filter(|k| !k.is_css && k.is_offered != is_offered) else { return false };
        known.is_offered = is_offered;
        known.place(fonts);
        true
    }

    /// Las que se usarían para escribir unas letras con unas características.
    pub fn matching(&self, request: &FontRequest, letters: &[char]) -> Vec<u32> {
        let offered: Vec<&Known> = self.known.iter().filter(|k| k.is_offered).collect();
        let rules: Vec<&FaceRule> = offered.iter().map(|k| &k.rule).collect();
        let mut out = Vec::new();
        for family in &*request.families {
            let Family::Named(name) = family else { continue };
            for i in best_rules(&rules, name, request) {
                if offered[i].covers(letters) && !out.contains(&offered[i].key) {
                    out.push(offered[i].key);
                }
            }
        }
        out
    }

    /// Pide las que hacen falta y no se han pedido. Devuelve si alguna estaba instalada y ya se puede usar.
    pub fn request(
        &mut self,
        document: &Document,
        fields: &Fields,
        styles: &StyleTree,
        fonts: &FontContext,
        start: Start<'_>,
    ) -> bool {
        if !self.known.iter().any(|k| k.is_offered && k.state == FaceState::Unloaded) {
            return false;
        }
        let families = self.known.iter().filter(|k| k.is_offered).map(|k| k.rule.family.to_lowercase()).collect();
        let mut has_new = false;
        for (request, letters) in used(document, fields, styles, &families) {
            for key in self.matching(&request, &letters.list()) {
                has_new |= self.load(key, fonts, start);
            }
        }
        has_new
    }

    /// Empieza a traer una fuente, si no se ha hecho ya. Devuelve si estaba instalada y ya se puede usar.
    pub fn load(&mut self, key: u32, fonts: &FontContext, start: Start<'_>) -> bool {
        let Some(known) = self.get(key).filter(|k| k.state == FaceState::Unloaded) else { return false };
        known.state = FaceState::Loading;
        self.news.push((key, FaceState::Loading));
        self.try_source(key, 0, fonts, start)
    }

    /// Prueba los sitios de una fuente desde uno en adelante. Devuelve si ha encontrado una instalada.
    fn try_source(&mut self, key: u32, from: usize, fonts: &FontContext, start: Start<'_>) -> bool {
        let sources = self.get(key).map(|k| k.face.sources.clone()).unwrap_or_default();
        for (i, source) in sources.iter().enumerate().skip(from) {
            match source {
                FontSource::Local(name) => {
                    if let Some(font) = fonts.installed(name) {
                        return self.settle(key, Some(font), fonts);
                    }
                }
                FontSource::Url { url, format } => {
                    let is_supported = format.as_deref().is_none_or(is_supported_format);
                    let Some(url) = Url::parse(url.as_str()).ok().filter(|_| is_supported) else { continue };
                    self.requests.insert(start(url, Purpose::Font), (key, i));
                    return false;
                }
            }
        }
        self.settle(key, None, fonts)
    }

    /// Apunta cómo ha acabado una fuente. Devuelve si hay letras nuevas.
    fn settle(&mut self, key: u32, font: Option<OpenFont>, fonts: &FontContext) -> bool {
        let Some(known) = self.get(key) else { return false };
        known.state = if font.is_some() { FaceState::Loaded } else { FaceState::Failed };
        known.font = font;
        known.place(fonts);
        let (state, is_new) = (known.state, known.id.is_some());
        self.news.push((key, state));
        is_new
    }

    /// Entrega una fuente que ha llegado, o `None` si no ha podido ser. Devuelve si el número era de una de estas, y si hay letras nuevas.
    pub fn receive(&mut self, id: u64, answer: Option<&Answer>, fonts: &FontContext, start: Start<'_>) -> Option<bool> {
        let (key, at) = self.requests.remove(&id)?;
        let data = answer.filter(|a| a.is_ok()).map(|a| a.body.clone());
        match data.and_then(|data| OpenFont::new(data).ok()) {
            Some(font) => Some(self.settle(key, Some(font), fonts)),
            None => Some(self.try_source(key, at + 1, fonts, start)),
        }
    }
}

/// Unas letras sin repetir. Hay que mirar las de toda la página, y casi todas son ASCII: para esas basta con un sitio por letra.
struct Letters {
    ascii: [bool; 128],
    others: HashSet<char>,
}

impl Letters {
    fn add(&mut self, text: &str) {
        if text.is_ascii() {
            text.bytes().for_each(|byte| self.ascii[usize::from(byte & 127)] = true);
            return;
        }
        for c in text.chars() {
            match self.ascii.get_mut(c as usize) {
                Some(place) => *place = true,
                None => _ = self.others.insert(c),
            }
        }
    }

    fn list(&self) -> Vec<char> {
        let ascii = (0..128u8).filter(|byte| self.ascii[usize::from(*byte)]).map(char::from);
        ascii.chain(self.others.iter().copied()).collect()
    }
}

/// Lo que distingue a una fuente de otra de la misma familia: las familias, el peso, la anchura y la inclinación.
type Look = (Arc<[Family]>, u32, u32, (u8, u32));

/// Las letras que se escriben con cada fuente.
struct Used<'a> {
    /// Las familias que interesan, en minúsculas.
    families: &'a HashSet<String>,
    groups: Vec<(FontRequest, Letters)>,
    places: HashMap<Look, usize>,
    /// El grupo de cada estilo, si alguno de los suyos interesa.
    styles: HashMap<*const ComputedStyle, Option<usize>>,
}

impl Used<'_> {
    fn group(&mut self, style: &ComputedStyle) -> Option<usize> {
        let request = font_request(style);
        let is_wanted = |f: &Family| matches!(f, Family::Named(name) if self.families.contains(&name.to_lowercase()));
        if !request.families.iter().any(is_wanted) {
            return None;
        }
        let slope = match request.slope {
            Slope::Normal => (0, 0),
            Slope::Italic => (1, 0),
            Slope::Oblique(angle) => (2, angle.to_bits()),
        };
        let look = (request.families.clone(), request.weight.to_bits(), request.stretch.to_bits(), slope);
        let next = self.groups.len();
        let place = *self.places.entry(look).or_insert(next);
        if place == next {
            self.groups.push((request, Letters { ascii: [false; 128], others: HashSet::default() }));
        }
        Some(place)
    }

    fn add(&mut self, style: &Arc<ComputedStyle>, text: &str) {
        if text.is_empty() || style.display().is_none() {
            return;
        }
        let group = match self.styles.get(&Arc::as_ptr(style)) {
            Some(group) => *group,
            None => {
                let group = self.group(style);
                self.styles.insert(Arc::as_ptr(style), group);
                group
            }
        };
        if let Some(group) = group {
            self.groups[group].1.add(text);
        }
    }

    /// Lo que se escribe desde CSS. Los iconos de muchas webs son letras de una fuente propia puestas así.
    fn add_generated(&mut self, style: &Arc<ComputedStyle>) {
        let Content::Items { items, .. } = style.content() else { return };
        for item in items {
            match item {
                ContentItem::Text(text) => self.add(style, text),
                ContentItem::Counter(..) | ContentItem::Counters(..) => self.add(style, "0123456789."),
                ContentItem::Quote(_) => self.add(style, "\"'«»“”‘’"),
                ContentItem::Image(_) => {}
            }
        }
    }
}

/// Lo que pide algún estilo a unas familias, y las letras que se escriben con ello.
fn used(
    document: &Document,
    fields: &Fields,
    styles: &StyleTree,
    families: &HashSet<String>,
) -> Vec<(FontRequest, Letters)> {
    let mut used = Used { families, groups: Vec::new(), places: HashMap::default(), styles: HashMap::default() };
    for node in document.descendants(document.root()) {
        if let Some(text) = document.text(node) {
            if let Some(style) = document.flat_parent(node).and_then(|parent| styles.style(parent)) {
                used.add(style, text);
            }
            continue;
        }
        let Some(style) = styles.style(node) else { continue };
        for which in [PseudoElement::Before, PseudoElement::After, PseudoElement::Marker] {
            if let Some(style) = styles.pseudo(node, &which) {
                used.add_generated(style);
            }
        }
        if document.is_html(node, &names::INPUT) {
            used.add(style, document.attr(node, &names::VALUE).unwrap_or_default());
            used.add(style, &fields.shown_text(document, node).unwrap_or_default());
        }
        if let Some(hint) = document.attr(node, &names::PLACEHOLDER) {
            used.add(styles.pseudo(node, &PseudoElement::Placeholder).unwrap_or(style), hint);
        }
    }
    used.groups
}

fn is_supported_format(format: &str) -> bool {
    let format = format.to_ascii_lowercase();
    matches!(
        format.as_str(),
        "woff2"
            | "woff"
            | "truetype"
            | "opentype"
            | "collection"
            | "woff2-variations"
            | "woff-variations"
            | "truetype-variations"
            | "opentype-variations"
    )
}

fn rule_of(face: &FontFace) -> FaceRule {
    let tag = |t: &faro_css::values::OpenTypeTag| Tag::new(&t.0);
    let features = face.feature_settings.0.iter();
    FaceRule {
        weight: face.weight,
        stretch: face.stretch,
        slope: match face.style {
            FontFaceStyle::Normal => FaceSlope::Normal,
            FontFaceStyle::Italic => FaceSlope::Italic,
            FontFaceStyle::Oblique(from, to) => FaceSlope::Oblique(from, to),
        },
        unicode_range: face.unicode_range.iter().map(|(from, to)| *from..=*to).collect(),
        metrics: MetricsOverride {
            ascent: face.ascent_override,
            descent: face.descent_override,
            line_gap: face.line_gap_override,
        },
        size_adjust: face.size_adjust,
        features: features.map(|(t, value)| Feature { tag: tag(t), value: (*value).max(0) as u32 }).collect(),
        variations: face.variation_settings.0.iter().map(|(t, value)| (tag(t), *value)).collect(),
        ..FaceRule::new(face.family.clone().unwrap_or_default())
    }
}
