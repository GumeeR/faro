//! Las reglas de un árbol, preparadas para encontrar deprisa las que pueden tocarle a un elemento.
//!
//! Comparar cada elemento con cada regla sería lo más lento de cargar una página. Casi todos los selectores piden a su sujeto un id, una
//! clase o una etiqueta, así que las reglas se reparten en cajones con ese nombre y a un elemento solo se le enseñan los suyos.

use faro_base::hash::HashMap;
use std::borrow::Cow;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock};

use super::layers::{LayerId, Layers};
use super::sharing::is_plain;
use crate::conditions::{Device, MediaList};
use crate::declarations::{DeclarationBlock, Declared};
use crate::properties::LonghandId;
use crate::selectors::{
    AncestorHashes, Change, Compound, Effect, Element, Names, Place as Side, PseudoClass, PseudoElement,
    PseudoElementSelector, Selector, SelectorList, Simple, Triggers,
};
use crate::stylesheet::{ContainerRule, CounterStyleRule, FontFace, Rule, RuleId, ScopeRule, Stylesheet};
use crate::variables::RegisteredProperty;

/// Una hoja y las circunstancias en las que se aplica.
#[derive(Clone, Copy)]
pub struct SheetSource<'a> {
    /// La hoja.
    pub sheet: &'a Stylesheet,
    /// Atributo `media` del `<style>` o del `<link>`.
    pub media: Option<&'a MediaList>,
    /// Elemento que contiene al `<style>`: el ámbito de los `@scope` que no dicen cuál es el suyo. Si no se da, la raíz.
    pub owner: Option<usize>,
}

/// Qué hay en un bloque, para no recorrer los que no tienen lo que se busca.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct Contents(u8);

impl Contents {
    pub const NORMAL: Contents = Contents(1);
    pub const IMPORTANT: Contents = Contents(2);
    /// Declara alguna variable.
    pub const VARIABLES: Contents = Contents(4);
    /// Declara algo de lo que dependen los ejes.
    pub const AXES: Contents = Contents(8);

    pub fn of(block: &DeclarationBlock) -> Contents {
        let mut out = Contents::default();
        for declaration in block.declarations() {
            out.0 |= if declaration.important { Contents::IMPORTANT.0 } else { Contents::NORMAL.0 };
            out.0 |= match declaration.property {
                Declared::Custom(..) => Contents::VARIABLES.0,
                Declared::All(_)
                | Declared::Longhand(
                    LonghandId::WritingMode | LonghandId::Direction | LonghandId::TextOrientation,
                    _,
                ) => Contents::AXES.0,
                Declared::Longhand(..) => 0,
            };
        }
        out
    }

    pub fn has(self, other: Contents) -> bool {
        self.0 & other.0 != 0
    }
}

/// Los `@container` en los que está una regla, de dentro afuera.
#[derive(Debug)]
pub(super) struct ContainerChain {
    pub rule: ContainerRule,
    pub outer: Option<Arc<ContainerChain>>,
}

/// Los `@scope` en los que está una regla, de dentro afuera.
#[derive(Debug)]
pub(super) struct ScopeChain {
    pub rule: ScopeRule,
    /// Elemento que contiene a la hoja.
    pub owner: Option<usize>,
    pub outer: Option<Arc<ScopeChain>>,
}

/// Lo que se aplica cuando casa alguno de los selectores de una regla.
#[derive(Debug)]
pub(super) struct RuleData {
    pub declarations: Arc<DeclarationBlock>,
    pub contents: Contents,
    /// Fuerza de su capa.
    pub layer: u32,
    pub containers: Option<Arc<ContainerChain>>,
    pub scope: Option<Arc<ScopeChain>>,
    /// Está en un `@starting-style`: solo vale para el estilo del que parte un elemento que acaba de aparecer.
    pub starting: bool,
}

/// Un selector y la regla a la que lleva.
#[derive(Debug)]
pub(super) struct Entry {
    list: SelectorList,
    index: u32,
    pub ancestors: AncestorHashes,
    pub rule: u32,
}

impl Entry {
    pub fn selector(&self) -> &Selector {
        &self.list.selectors()[self.index as usize]
    }
}

/// En qué mitad de los cajones está un selector.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Drawer {
    /// Lo que contesta depende solo de la [huella](super::sharing) del elemento.
    Plain,
    Special,
}

impl Drawer {
    pub const ALL: [Drawer; 2] = [Drawer::Plain, Drawer::Special];
}

/// Los dos grupos de cajones.
#[derive(Debug, Default)]
pub(super) struct Buckets([Keyed; 2]);

/// Cajones por lo que pide el selector a su sujeto.
#[derive(Debug, Default)]
struct Keyed {
    ids: HashMap<Box<str>, Vec<Arc<Entry>>>,
    classes: HashMap<Box<str>, Vec<Arc<Entry>>>,
    types: HashMap<Box<str>, Vec<Arc<Entry>>>,
    rest: Vec<Arc<Entry>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Key<'a> {
    Id(&'a str),
    Class(&'a str),
    Type(&'a str),
    Rest,
}

/// En cuántos cajones se apunta un selector. Cada regla dentro de otra con diez mil selectores iría a diez mil cajones, y con unos
/// cientos de reglas así se acabaría la memoria: pasado este número, va al de los que se miran siempre.
const MAX_KEYS: usize = 64;

/// Las claves de los cajones en los que hay que buscar un selector. Son varias cuando el sujeto es una lista, como en las reglas
/// anidadas de `.a, .b { &:hover {} }`, y ninguna si no puede casar con nada.
fn keys<'a>(compound: &'a Compound, out: &mut Vec<Key<'a>>) {
    // En `.a::slotted(.b)` y `.a::part(b)`, `.a` es el hueco o el anfitrión y no el sujeto.
    for simple in &compound.simples {
        if let Simple::PseudoElement(pseudo) = simple {
            match &**pseudo {
                PseudoElementSelector::Slotted(list) => {
                    return out.extend(keys_of_list(list).unwrap_or_else(|| vec![Key::Rest]));
                }
                PseudoElementSelector::Part(_) => return out.push(Key::Rest),
                PseudoElementSelector::Named(..) => {}
            }
        }
    }
    let find = |f: fn(&Simple) -> Option<Key<'_>>| compound.simples.iter().find_map(f);
    let best = find(|s| if let Simple::Id(id) = s { Some(Key::Id(id)) } else { None })
        .or_else(|| find(|s| if let Simple::Class(class) = s { Some(Key::Class(class)) } else { None }));
    if let Some(key) = best {
        return out.push(key);
    }
    let lists = compound.simples.iter().filter_map(|simple| match simple {
        Simple::Nesting(Some(list)) | Simple::Is(_, list) | Simple::Where(list) => Some(list),
        _ => None,
    });
    for list in lists {
        if let Some(inside) = keys_of_list(list) {
            return out.extend(inside);
        }
    }
    let name = find(|s| if let Simple::Type(selector) = s { selector.name.as_deref().map(Key::Type) } else { None });
    out.push(name.unwrap_or(Key::Rest));
}

/// Las de todos los selectores de una lista, sin repetir. `None` si alguno puede casar con cualquiera o si son demasiadas.
fn keys_of_list(list: &SelectorList) -> Option<Vec<Key<'_>>> {
    let mut out = Vec::new();
    let mut inside = Vec::new();
    for selector in list.selectors() {
        keys(selector.subject(), &mut inside);
        for key in inside.drain(..) {
            if key == Key::Rest || out.len() == MAX_KEYS {
                return None;
            }
            if !out.contains(&key) {
                out.push(key);
            }
        }
    }
    Some(out)
}

/// Los cajones no distinguen mayúsculas. En una página antigua tampoco lo hacen las clases ni los `id`, y en las demás solo sobra algún
/// candidato que luego no casa: así las reglas sirven igual si la página resulta ser antigua después de haberlas preparado.
fn folded(name: &str) -> Cow<'_, str> {
    if name.bytes().any(|b| b.is_ascii_uppercase()) { name.to_ascii_lowercase().into() } else { name.into() }
}

impl Buckets {
    fn insert(&mut self, entry: &Arc<Entry>, drawer: Drawer) {
        self.0[drawer as usize].insert(entry);
    }

    /// Llama a `f` con los selectores de esas mitades que pueden casar con el elemento.
    pub fn each<'a, E: Element>(&'a self, element: &E, drawers: &[Drawer], mut f: impl FnMut(&'a Entry)) {
        for drawer in drawers {
            self.0[*drawer as usize].each(element, &mut f);
        }
    }
}

impl Keyed {
    fn insert(&mut self, entry: &Arc<Entry>) {
        let mut found = Vec::new();
        keys(entry.selector().subject(), &mut found);
        for key in found {
            let (map, name) = match key {
                Key::Id(id) => (&mut self.ids, folded(id)),
                Key::Class(class) => (&mut self.classes, folded(class)),
                Key::Type(name) => (&mut self.types, folded(name)),
                Key::Rest => {
                    self.rest.push(entry.clone());
                    continue;
                }
            };
            map.entry(name.into()).or_default().push(entry.clone());
        }
    }

    fn each<'a, E: Element>(&'a self, element: &E, mut f: impl FnMut(&'a Entry)) {
        let mut all = |entries: Option<&'a Vec<Arc<Entry>>>| entries.into_iter().flatten().for_each(|entry| f(entry));
        if !self.ids.is_empty()
            && let Some(id) = element.id()
        {
            all(self.ids.get(&*folded(id)));
        }
        if !self.classes.is_empty() {
            element.each_class(&mut |class| all(self.classes.get(&*folded(class))));
        }
        if !self.types.is_empty() {
            all(self.types.get(&*folded(element.local_name())));
        }
        all(Some(&self.rest));
    }
}

/// Desde dónde alcanza un selector a su sujeto, que casi siempre está en el mismo árbol.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Reach {
    Inside,
    /// `:host`, el anfitrión del árbol.
    Host,
    /// `::slotted()`, un hijo del anfitrión.
    Slotted,
    /// `::part()`, una pieza del árbol de sombra de alguien de este.
    Part,
}

/// Un fotograma de una animación.
#[derive(Debug, Clone)]
pub struct Keyframe {
    /// Momento, de 0 a 1.
    pub offset: f32,
    /// Lo que vale en él.
    pub declarations: Arc<DeclarationBlock>,
}

/// Una animación de `@keyframes`: sus fotogramas por orden, y los que coinciden, por orden de aparición.
#[derive(Debug, Clone, Default)]
pub struct Keyframes(pub Vec<Keyframe>);

impl Keyframes {
    /// Verdadero si son los mismos fotogramas, sin mirar por dentro si dicen lo mismo.
    pub fn is_same(&self, other: &Keyframes) -> bool {
        let same = |a: &Keyframe, b: &Keyframe| a.offset == b.offset && Arc::ptr_eq(&a.declarations, &b.declarations);
        self.0.len() == other.0.len() && self.0.iter().zip(&other.0).all(|(a, b)| same(a, b))
    }
}

/// Las reglas de un árbol, el documento o uno de sombra, listas para usarse.
///
/// Se hace de una vez a partir de las hojas. Cuando cambia una hoja, o cuando el dispositivo hace que cambie la respuesta de alguna
/// consulta de medios ([`RuleSet::is_current`]), se hace otro.
#[derive(Debug)]
pub struct RuleSet {
    pub(super) rules: Vec<RuleData>,
    pub(super) buckets: HashMap<(Reach, Option<PseudoElement>), Buckets>,
    keyframes: HashMap<Arc<str>, Keyframes>,
    font_faces: Vec<FontFace>,
    properties: Vec<RegisteredProperty>,
    counter_styles: HashMap<Arc<str>, CounterStyleRule>,
    media: Vec<(MediaList, bool)>,
    triggers: Triggers,
    /// Distinto en cada conjunto que se hace.
    pub(super) id: u64,
    /// De qué pseudoelementos habla alguna.
    pseudos: Vec<PseudoElement>,
    /// Los selectores que van en [`Drawer::Plain`].
    plain: Vec<Arc<Entry>>,
}

impl RuleSet {
    /// Prepara las reglas de unas hojas, en el orden en el que aparecen en el árbol.
    pub fn new(sheets: &[SheetSource<'_>], device: &Device) -> RuleSet {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let mut builder = Builder {
            out: RuleSet {
                rules: Vec::new(),
                buckets: HashMap::default(),
                keyframes: HashMap::default(),
                font_faces: Vec::new(),
                properties: Vec::new(),
                counter_styles: HashMap::default(),
                media: Vec::new(),
                triggers: Triggers::default(),
                id: NEXT.fetch_add(1, Ordering::Relaxed),
                pseudos: Vec::new(),
                plain: Vec::new(),
            },
            device,
            layers: Layers::new(),
            keyframes: Vec::new(),
            properties: Vec::new(),
            counter_styles: Vec::new(),
        };
        for source in sheets {
            if source.media.is_none_or(|media| builder.media(media)) {
                let place = Place {
                    selectors: None,
                    layer: Layers::NONE,
                    containers: None,
                    scope: None,
                    starting: false,
                    owner: source.owner,
                };
                builder.sheet(source.sheet, &place);
            }
        }
        builder.finish()
    }

    /// Verdadero si las consultas de medios de sus hojas siguen dando lo mismo con este dispositivo.
    pub fn is_current(&self, device: &Device) -> bool {
        self.media.iter().all(|(media, result)| media.matches(device) == *result)
    }

    /// La animación con ese nombre.
    pub fn keyframes(&self, name: &str) -> Option<&Keyframes> {
        self.keyframes.get(name)
    }

    /// Verdadero si alguna regla está en un `@starting-style`.
    pub fn has_starting_styles(&self) -> bool {
        self.rules.iter().any(|rule| rule.starting)
    }

    /// Las fuentes que ofrece, en orden. Entre dos que sirvan para lo mismo gana la última.
    pub fn font_faces(&self) -> &[FontFace] {
        &self.font_faces
    }

    /// Las variables que registra, una por nombre.
    pub fn registered_properties(&self) -> &[RegisteredProperty] {
        &self.properties
    }

    /// El estilo de contador con ese nombre.
    pub fn counter_style(&self, name: &str) -> Option<&CounterStyleRule> {
        self.counter_styles.get(name)
    }

    /// A quién puede cambiar de estilo un cambio en un elemento.
    pub fn effect_of(&self, change: Change<'_>) -> Effect {
        self.triggers.effect(change)
    }

    /// A quién afecta que cambien los hermanos de un elemento, o sus hijos. Nada si ninguna regla lo mira.
    pub fn effect_on(&self, place: Side, seen: &Names<'_>) -> Effect {
        self.triggers.effect_on(place, seen)
    }

    /// Alguna regla mira eso.
    pub fn looks_at(&self, place: Side) -> bool {
        self.triggers.looks_at(place)
    }

    /// A quién puede cambiar de estilo que un elemento empiece a cumplir un `:has()`, o deje de hacerlo.
    pub fn effect_of_answer(&self, list: &SelectorList) -> Effect {
        self.triggers.answer(list)
    }

    pub(super) fn plain_selectors(&self) -> impl Iterator<Item = &Selector> {
        self.plain.iter().map(|entry| entry.selector())
    }

    /// Verdadero si hay alguna regla para ese pseudoelemento.
    pub fn styles_pseudo(&self, pseudo: &PseudoElement) -> bool {
        self.pseudos.contains(pseudo)
    }
}

/// Dónde está la regla que se lee.
#[derive(Clone)]
struct Place {
    /// Los de la regla de estilo que la contiene.
    selectors: Option<SelectorList>,
    layer: LayerId,
    containers: Option<Arc<ContainerChain>>,
    scope: Option<Arc<ScopeChain>>,
    starting: bool,
    owner: Option<usize>,
}

struct Builder<'a> {
    out: RuleSet,
    device: &'a Device,
    layers: Layers,
    keyframes: Vec<(LayerId, Arc<str>, Keyframes)>,
    properties: Vec<(LayerId, RegisteredProperty)>,
    counter_styles: Vec<(LayerId, CounterStyleRule)>,
}

impl Builder<'_> {
    fn sheet(&mut self, sheet: &Stylesheet, place: &Place) {
        self.rules(sheet, sheet.rules(), place);
    }

    fn rules(&mut self, sheet: &Stylesheet, ids: &[RuleId], place: &Place) {
        for id in ids {
            self.rule(sheet, *id, place);
        }
    }

    fn media(&mut self, media: &MediaList) -> bool {
        let result = media.matches(self.device);
        // Las que no preguntan nada no pueden cambiar.
        if !media.is_empty() {
            self.out.media.push((media.clone(), result));
        }
        result
    }

    fn rule(&mut self, sheet: &Stylesheet, id: RuleId, place: &Place) {
        let children = sheet.children(id);
        match sheet.rule(id) {
            Rule::Style(rule) => {
                self.style(&rule.selectors, &rule.declarations, place);
                if !children.is_empty() {
                    let place = Place { selectors: Some(rule.selectors.clone()), ..place.clone() };
                    self.rules(sheet, children, &place);
                }
            }
            Rule::NestedDeclarations(declarations) => {
                // Sueltas en un `@scope`, son para la raíz del ámbito, y no pesan nada.
                static SCOPE: LazyLock<SelectorList> =
                    LazyLock::new(|| SelectorList::parse(":where(:scope)").expect("es un selector correcto"));
                let selectors = place.selectors.clone().unwrap_or_else(|| SCOPE.clone());
                self.style(&selectors, declarations, place);
            }
            Rule::Media(media) => {
                if self.media(media) {
                    self.rules(sheet, children, place);
                }
            }
            Rule::Supports(rule) => {
                if rule.holds {
                    self.rules(sheet, children, place);
                }
            }
            Rule::Container(rule) => {
                let chain = ContainerChain { rule: rule.clone(), outer: place.containers.clone() };
                self.rules(sheet, children, &Place { containers: Some(Arc::new(chain)), ..place.clone() });
            }
            Rule::Layer(name) => {
                let layer = match name {
                    Some(name) => self.layers.named(place.layer, name),
                    None => self.layers.anonymous(place.layer),
                };
                self.rules(sheet, children, &Place { layer, ..place.clone() });
            }
            Rule::LayerStatement(names) => names.iter().for_each(|name| {
                self.layers.named(place.layer, name);
            }),
            Rule::Scope(rule) => {
                for list in rule.start.iter().chain(&rule.end) {
                    list.selectors().iter().for_each(|selector| self.out.triggers.add_remote(selector));
                }
                let chain = ScopeChain { rule: rule.clone(), owner: place.owner, outer: place.scope.clone() };
                self.rules(sheet, children, &Place { selectors: None, scope: Some(Arc::new(chain)), ..place.clone() });
            }
            Rule::StartingStyle => self.rules(sheet, children, &Place { starting: true, ..place.clone() }),
            Rule::Import(rule) => {
                if !self.media(&rule.media) || rule.supports.as_ref().is_some_and(|rule| !rule.holds) {
                    return;
                }
                // La capa existe desde que se nombra, aunque la hoja no haya llegado.
                let layer = match &rule.layer {
                    Some(Some(name)) => self.layers.named(place.layer, name),
                    Some(None) => self.layers.anonymous(place.layer),
                    None => place.layer,
                };
                if let Some(imported) = &rule.sheet {
                    self.sheet(imported, &Place { layer, ..place.clone() });
                }
            }
            Rule::FontFace(rule) => self.out.font_faces.push(rule.face().clone()),
            Rule::Keyframes(rule) => {
                let mut frames = Vec::new();
                for child in children {
                    if let Rule::Keyframe(frame) = sheet.rule(*child) {
                        let with =
                            |offset: &f32| Keyframe { offset: *offset, declarations: frame.declarations.clone() };
                        frames.extend(frame.offsets.iter().map(with));
                    }
                }
                frames.sort_by(|a, b| a.offset.total_cmp(&b.offset));
                self.keyframes.push((place.layer, rule.name.clone(), Keyframes(frames)));
            }
            Rule::Property(rule) => self.properties.push((place.layer, rule.property.clone())),
            Rule::CounterStyle(rule) => self.counter_styles.push((place.layer, rule.clone())),
            Rule::Namespace(_) | Rule::Keyframe(_) | Rule::Page(_) => {}
        }
    }

    fn style(&mut self, selectors: &SelectorList, declarations: &Arc<DeclarationBlock>, place: &Place) {
        // Los selectores cuentan aunque la regla no diga nada: quizá luego se le añada algo, pero eso obliga a rehacer el conjunto.
        if declarations.is_empty() {
            return;
        }
        let rule = u32::try_from(self.out.rules.len()).expect("no caben cuatro mil millones de reglas en memoria");
        self.out.rules.push(RuleData {
            declarations: declarations.clone(),
            contents: Contents::of(declarations),
            layer: u32::try_from(place.layer).unwrap_or(u32::MAX),
            containers: place.containers.clone(),
            scope: place.scope.clone(),
            starting: place.starting,
        });
        for (index, selector) in (0..).zip(selectors.selectors()) {
            self.out.triggers.add(selector);
            let entry =
                Arc::new(Entry { list: selectors.clone(), index, ancestors: AncestorHashes::of(selector), rule });
            let (reaches, pseudo) = destination(selector);
            let is_free = place.containers.is_none() && place.scope.is_none() && !place.starting;
            let drawer = if is_free && *reaches == [Reach::Inside] && is_plain(selector) {
                self.out.plain.push(entry.clone());
                Drawer::Plain
            } else {
                Drawer::Special
            };
            if let Some(pseudo) = pseudo.as_ref().filter(|pseudo| !self.out.pseudos.contains(pseudo)) {
                self.out.pseudos.push(pseudo.clone());
            }
            for reach in reaches {
                self.out.buckets.entry((*reach, pseudo.clone())).or_default().insert(&entry, drawer);
            }
        }
    }

    fn finish(mut self) -> RuleSet {
        let ranks = self.layers.ranks();
        let mut out = self.out;
        out.triggers.finish();
        for rule in &mut out.rules {
            rule.layer = ranks[rule.layer as usize];
        }
        // De lo que se define varias veces con el mismo nombre vale lo de la capa más fuerte y, en la misma, lo último.
        self.keyframes.sort_by_key(|(layer, ..)| ranks[*layer]);
        self.properties.sort_by_key(|(layer, _)| ranks[*layer]);
        self.counter_styles.sort_by_key(|(layer, _)| ranks[*layer]);
        out.keyframes = self.keyframes.into_iter().map(|(_, name, frames)| (name, frames)).collect();
        out.counter_styles = self.counter_styles.into_iter().map(|(_, rule)| (rule.name.clone(), rule)).collect();
        let properties: HashMap<Arc<str>, RegisteredProperty> =
            self.properties.into_iter().map(|(_, property)| (property.name.clone(), property)).collect();
        out.properties = properties.into_values().collect();
        out
    }
}

/// Los grupos de cajones a los que va un selector.
fn destination(selector: &Selector) -> (&'static [Reach], Option<PseudoElement>) {
    let mut reaches = reaches_of(selector.subject());
    let mut pseudo = None;
    for simple in &selector.subject().simples {
        if let Simple::PseudoElement(part) = simple {
            match &**part {
                PseudoElementSelector::Slotted(_) => reaches = &[Reach::Slotted],
                PseudoElementSelector::Part(_) => reaches = &[Reach::Part],
                PseudoElementSelector::Named(named, _) => pseudo = Some(named.clone()),
            }
        }
    }
    (reaches, pseudo)
}

/// Si puede describir al anfitrión, a los que están dentro o, como `:is(:host, p)`, a uno y a otros.
fn reaches_of(compound: &Compound) -> &'static [Reach] {
    let mut out: &[Reach] = &[Reach::Inside];
    for simple in &compound.simples {
        match simple {
            Simple::PseudoClass(_, PseudoClass::Host) | Simple::HostMatching { .. } => return &[Reach::Host],
            // La raíz de un `@scope` puede ser cualquiera.
            Simple::PseudoClass(_, PseudoClass::Scope) | Simple::Nesting(None) | Simple::ImplicitScope => {
                out = &[Reach::Inside, Reach::Host];
            }
            Simple::Is(_, list) | Simple::Where(list) | Simple::Nesting(Some(list)) => {
                let mut inside = list.selectors().iter().map(|selector| reaches_of(selector.subject()));
                if inside.any(|reaches| reaches.contains(&Reach::Host)) {
                    out = &[Reach::Inside, Reach::Host];
                }
            }
            _ => {}
        }
    }
    out
}
