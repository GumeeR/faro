//! De lo que pide CSS a las fuentes con las que se cumple.
//!
//! Aquí se juntan las del equipo ([`Catalog`]), las de la página ([`WebFace`]) y las reglas de Chromium para elegir
//! entre ellas. Todo lo que se averigua se guarda: una página pide las mismas pocas fuentes miles de veces.

use faro_base::hash::HashMap;
use std::sync::Arc;

use crate::catalog::scan::Style;
use crate::catalog::{Catalog, Entry, EntryId};
use crate::families::{self, Locale};
use crate::file::FontFile;
use crate::font::Synthetic;
use crate::instance::Instance;
use crate::matching::{BOLD, Coverage, ITALIC_DEGREES, best};
use crate::web::{self, FaceId, FaceRule, WebFace};
use crate::words::Words;
use crate::{Error, Face, Family, Font, FontRequest, GenericFamily, Slope, Tag};

/// Cuántas entradas se guardan de cada cosa antes de vaciarla y volver a empezar. Las animaciones que cambian de tamaño
/// crean una fuente por fotograma.
const MAX_CACHED: usize = 2000;

/// La que se usa si no hay ninguna otra.
const LAST_RESORT: &[u8] = include_bytes!("last-resort.ttf");

pub(crate) struct Library {
    catalog: Option<&'static Catalog>,
    web: Vec<WebFace>,
    next_face: u32,
    next_list: u32,
    instances: HashMap<InstanceKey, Arc<Instance>>,
    fonts: HashMap<FontKey, Arc<Font>>,
    lists: HashMap<FontRequest, Arc<FontList>>,
    substitutes: HashMap<(char, Style, u32, bool), Option<EntryId>>,
    pub words: Words,
}

/// Una fuente abierta, por su dirección, y los bits de sus coordenadas. La dirección no se repite mientras la entrada
/// siga aquí, porque la fuente sigue viva.
type InstanceKey = (usize, Vec<u32>);

/// La instancia y la regla `@font-face`, por sus direcciones, el tamaño y lo que se finge.
type FontKey = (usize, usize, u32, Synthetic);

/// Las fuentes de una petición, por orden de preferencia. Nunca está vacía.
pub(crate) struct FontList {
    /// Un número distinto para cada lista.
    pub id: u32,
    pub request: FontRequest,
    pub fonts: Vec<Arc<Font>>,
    /// Cuál da las medidas de la línea.
    primary: usize,
}

impl FontList {
    pub fn primary(&self) -> &Arc<Font> {
        &self.fonts[self.primary]
    }
}

impl Library {
    pub fn new(catalog: Option<&'static Catalog>) -> Library {
        Library {
            catalog,
            web: Vec::new(),
            next_face: 0,
            next_list: 0,
            instances: HashMap::default(),
            fonts: HashMap::default(),
            lists: HashMap::default(),
            substitutes: HashMap::default(),
            words: Words::default(),
        }
    }

    /// Añade una fuente de `@font-face`.
    pub fn add(&mut self, rule: FaceRule, face: Arc<Face>, axes: Vec<(Tag, f32)>) -> FaceId {
        let id = FaceId(self.next_face);
        self.next_face += 1;
        self.web.push(WebFace { id, rule: Arc::new(rule), face, axes });
        self.forget();
        id
    }

    /// Quita una fuente de `@font-face`. Devuelve si estaba.
    pub fn remove(&mut self, id: FaceId) -> bool {
        let before = self.web.len();
        self.web.retain(|face| face.id != id);
        self.forget();
        self.web.len() < before
    }

    /// La fuente del equipo que tiene ese nombre completo o PostScript, y los ejes con los que se obtiene. Es lo que
    /// busca `local()`.
    pub fn installed(&self, name: &str) -> Option<(Arc<Face>, Vec<(Tag, f32)>)> {
        let catalog = self.catalog?;
        let entry = catalog.entry(catalog.by_name(name)?);
        Some((entry.face()?, entry.axes().to_vec()))
    }

    /// Olvida lo que dependa de qué fuentes hay.
    fn forget(&mut self) {
        self.lists.clear();
        self.words.clear();
        self.fonts.clear();
        self.instances.clear();
    }

    /// Las fuentes con las que se cumple una petición.
    pub fn list(&mut self, request: &FontRequest) -> Arc<FontList> {
        if let Some(list) = self.lists.get(request) {
            return list.clone();
        }
        let mut fonts = Vec::new();
        for family in &*request.families {
            self.push_family(family, request, &mut fonts);
        }
        let standard = families::standard(Locale::new(request.language.as_deref()));
        fonts.extend(self.first_installed(standard, request));
        if fonts.is_empty() {
            fonts.push(self.last_resort(request));
        }
        // Una fuente que solo vale para algunos caracteres no puede dar la altura de la línea si entre ellos no está el
        // espacio.
        let primary = fonts.iter().position(|font| font.is_for(' ')).unwrap_or(0);
        let list = Arc::new(FontList { id: self.next_list, request: request.clone(), fonts, primary });
        self.next_list += 1;
        if self.lists.len() >= MAX_CACHED {
            self.lists.clear();
            self.words.clear();
        }
        self.lists.insert(request.clone(), list.clone());
        list
    }

    fn push_family(&mut self, family: &Family, request: &FontRequest, fonts: &mut Vec<Arc<Font>>) {
        match family {
            Family::Generic(GenericFamily::SystemUi) => fonts.extend(self.system_ui(request)),
            Family::Generic(generic) => {
                let names = families::generic(*generic, Locale::new(request.language.as_deref()));
                fonts.extend(self.first_installed(names, request));
            }
            Family::Named(name) => {
                let before = fonts.len();
                for i in web::select(&self.web, name, request) {
                    fonts.push(self.web_font(i, request));
                }
                if fonts.len() > before {
                } else if &**name == "BlinkMacSystemFont" || name.eq_ignore_ascii_case("system-ui") {
                    fonts.extend(self.system_ui(request));
                } else {
                    let font = self.named(name, request);
                    fonts.extend(font.or_else(|| self.first_installed(families::alike(name), request)));
                }
            }
        }
    }

    fn first_installed(&mut self, names: &[&str], request: &FontRequest) -> Option<Arc<Font>> {
        names.iter().find_map(|name| self.named(name, request))
    }

    /// Una fuente del equipo por el nombre de su familia o, si no hay ninguna que se llame así, por el suyo propio.
    fn named(&mut self, name: &str, request: &FontRequest) -> Option<Arc<Font>> {
        let catalog = self.catalog.filter(|_| !name.starts_with('.'))?;
        let id = match catalog.family(name) {
            [] => {
                let id = catalog.by_postscript_name(name)?;
                let entry = catalog.entry(id);
                // macOS no enseña estas dos familias, y sus fuentes no responden por separado.
                if matches!(entry.family(), "Times" | "Courier") {
                    return None;
                }
                // Pedir «HelveticaNeue-Light» en negrita da la negrita de su familia.
                let is_enough =
                    (entry.is_bold() || request.weight < BOLD) && (entry.traits().is_slanted || !is_slanted(request));
                if is_enough { id } else { best_entry(catalog, catalog.family(entry.family()), request).unwrap_or(id) }
            }
            members => best_entry(catalog, members, request)?,
        };
        self.entry_font(catalog.entry(id), &[], request)
    }

    /// La fuente de los menús del sistema.
    fn system_ui(&mut self, request: &FontRequest) -> Option<Arc<Font>> {
        let catalog = self.catalog?;
        match best_entry(catalog, catalog.family(".SF NS"), request) {
            // Se ajusta a lo pedido con sus ejes, sin conformarse con las variantes que tienen nombre.
            Some(id) => self.entry_font(
                catalog.entry(id),
                &[(Tag::new(b"wght"), request.weight), (Tag::new(b"wdth"), request.stretch)],
                request,
            ),
            None => self.first_installed(families::generic(GenericFamily::SystemUi, Locale::Other), request),
        }
    }

    /// Una fuente del equipo para un carácter que no tiene ninguna de la lista.
    pub fn substitute(&mut self, c: char, list: &FontList) -> Option<Arc<Font>> {
        let catalog = self.catalog?;
        let request = &list.request;
        let style = Style::of(list.primary().face());
        let key = (c, style, request.weight.to_bits(), is_slanted(request));
        if self.substitutes.len() >= MAX_CACHED {
            self.substitutes.clear();
        }
        let find = || catalog.substitute(c, style, request.weight, is_slanted(request));
        let id = *self.substitutes.entry(key).or_insert_with(find);
        self.entry_font(catalog.entry(id?), &[], request)
    }

    /// La fuente de los emoji en color.
    pub fn emoji(&mut self, request: &FontRequest) -> Option<Arc<Font>> {
        self.first_installed(&["Apple Color Emoji", "Noto Color Emoji", "Twemoji Mozilla"], request)
    }

    /// Una fuente del equipo, con el tamaño y los ejes que se piden.
    fn entry_font(&mut self, entry: &Entry, axes: &[(Tag, f32)], request: &FontRequest) -> Option<Arc<Font>> {
        let face = entry.face()?;
        let mut axes = [entry.axes(), axes].concat();
        if entry.style() == Style::System {
            axes.extend(optical_size(request, request.effective_size()));
        }
        axes.extend(fixed_axes(request));
        let varies_weight = entry.style() == Style::System && axes.iter().any(|(tag, _)| *tag == Tag::new(b"wght"));
        let style = Synthetic {
            is_bold: request.synthesis.weight && request.weight >= BOLD && !entry.is_bold() && !varies_weight,
            is_oblique: request.synthesis.style && is_slanted(request) && !entry.traits().is_slanted,
        };
        Some(self.font(face, entry.postscript_name(), &axes, request.effective_size(), style, None))
    }

    fn web_font(&mut self, index: usize, request: &FontRequest) -> Arc<Font> {
        let WebFace { rule, face, axes, .. } = &self.web[index];
        let (rule, face) = (rule.clone(), face.clone());
        let coverage = rule.coverage();
        let within = |value: f32, (low, high): (f32, f32)| value.max(low).min(high);
        let size = request.effective_size() * rule.size_adjust.max(0.0);
        // Primero lo que sale de las propiedades corrientes, luego lo que fija la regla y al final lo que fija el
        // texto.
        let mut axes = axes.clone();
        axes.extend([
            (Tag::new(b"wght"), within(request.weight, coverage.weight)),
            (Tag::new(b"wdth"), within(request.stretch, coverage.stretch)),
            // Este eje cuenta los grados en contra de las agujas del reloj.
            (Tag::new(b"slnt"), -within(request.slope.degrees(), coverage.slope)),
        ]);
        axes.extend(optical_size(request, size));
        axes.extend(rule.variations.iter().copied().chain(fixed_axes(request)));
        let style = Synthetic {
            is_bold: request.synthesis.weight && request.weight >= BOLD && coverage.weight.1 < BOLD,
            is_oblique: request.synthesis.style
                && request.slope.degrees() >= ITALIC_DEGREES
                && coverage.slope.1 < ITALIC_DEGREES,
        };
        let name = face.postscript_name();
        self.font(face, &name, &axes, size, style, Some(rule))
    }

    fn last_resort(&mut self, request: &FontRequest) -> Arc<Font> {
        let file = FontFile::from_bytes(LAST_RESORT.to_vec()).map(Arc::new);
        let face = file.and_then(|file| Face::new(&file, 0)).expect("la fuente que va dentro del programa está bien");
        let name = face.postscript_name();
        self.font(Arc::new(face), &name, &[], request.effective_size(), Synthetic::default(), None)
    }

    /// La misma fuente a otro tamaño.
    pub fn resized(&mut self, font: &Font, size: f32) -> Arc<Font> {
        self.cached_font(font.instance().clone(), size, font.style(), font.rule().cloned())
    }

    fn font(
        &mut self,
        face: Arc<Face>,
        name: &str,
        axes: &[(Tag, f32)],
        size: f32,
        style: Synthetic,
        rule: Option<Arc<FaceRule>>,
    ) -> Arc<Font> {
        let coords = face.normalize(axes);
        let key = (Arc::as_ptr(&face) as usize, coords.iter().map(|c| c.to_bits()).collect());
        if self.instances.len() >= MAX_CACHED {
            self.instances.clear();
            // Las fuentes se buscan por la dirección de su instancia, que ahora podría repetirse.
            self.fonts.clear();
        }
        let instance = self.instances.entry(key).or_insert_with(|| Arc::new(Instance::new(face, name, coords))).clone();
        self.cached_font(instance, size, style, rule)
    }

    fn cached_font(
        &mut self,
        instance: Arc<Instance>,
        size: f32,
        style: Synthetic,
        rule: Option<Arc<FaceRule>>,
    ) -> Arc<Font> {
        let rule_address = rule.as_ref().map_or(0, |rule| Arc::as_ptr(rule) as usize);
        let key = (Arc::as_ptr(&instance) as usize, rule_address, size.to_bits(), style);
        if self.fonts.len() >= MAX_CACHED {
            self.fonts.clear();
        }
        self.fonts.entry(key).or_insert_with(|| Arc::new(Font::build(instance, size, style, rule))).clone()
    }
}

const OPTICAL_SIZE: Tag = Tag::new(b"opsz");

/// El tamaño óptico que le toca a un texto de ese tamaño, salvo que pida que no se ajuste: lo hace con un NaN.
fn optical_size(request: &FontRequest, size: f32) -> Option<(Tag, f32)> {
    let is_off = request.variations.iter().any(|(tag, value)| *tag == OPTICAL_SIZE && value.is_nan());
    (!is_off).then_some((OPTICAL_SIZE, size))
}

/// Los ejes que fija el propio texto. El NaN del tamaño óptico solo quita el ajuste automático: lo que diga `@font-face` sigue valiendo.
fn fixed_axes(request: &FontRequest) -> impl Iterator<Item = (Tag, f32)> + '_ {
    request.variations.iter().copied().filter(|(tag, value)| *tag != OPTICAL_SIZE || !value.is_nan())
}

/// Las fuentes del equipo solo distinguen entre recta e inclinada.
fn is_slanted(request: &FontRequest) -> bool {
    request.slope.degrees() != 0.0
}

/// De unas fuentes del equipo, la que mejor cumple lo pedido.
fn best_entry(catalog: &Catalog, members: &[EntryId], request: &FontRequest) -> Option<EntryId> {
    let slope = if is_slanted(request) { Slope::Italic } else { Slope::Normal };
    let request = FontRequest { slope, ..request.clone() };
    let coverage = |id: &EntryId| {
        let traits = catalog.entry(*id).traits();
        let degrees = if traits.is_slanted { ITALIC_DEGREES } else { 0.0 };
        let exactly = |value| (value, value);
        let coverage =
            Coverage { weight: exactly(traits.weight), stretch: exactly(traits.stretch), slope: exactly(degrees) };
        (*id, coverage)
    };
    best(&request, members.iter().map(coverage))
}

/// Abre una fuente que ya está en memoria.
pub(crate) fn open(data: Vec<u8>) -> Result<Arc<Face>, Error> {
    Ok(Arc::new(Face::new(&Arc::new(FontFile::from_bytes(data)?), 0)?))
}
