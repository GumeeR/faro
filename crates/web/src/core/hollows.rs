//! Los huecos que dejan los anuncios que no salen: reconocerlos y quitarlos de la vista.
//!
//! El hueco lo reserva cada página con sus propios nombres, así que no hay lista que valga: se reconoce porque algo en él habla de anuncios y porque no
//! enseña nada. Solo se buscan en un documento al que no se le ha dejado pedir algo; los demás no pagan nada.

use std::time::Duration;

use faro_base::Rect;
use faro_base::hash::HashSet;
use faro_css::values::{Content, ContentItem, Image as CssImage, NoneOr, Visibility};
use faro_css::{ComputedStyle, ElementState, PseudoElement};
use faro_dom::{Document, Mutation, NodeId, NodeKind, names};
use faro_layout::ContentSource;

use super::Core;
use super::contents::Contents;

/// Cada cuánto se vuelve a mirar, como mucho.
const EVERY: Duration = Duration::from_millis(500);
/// Lo más largo que puede ser el rótulo de un anuncio: «Publicidad», «Advertisement: scroll to continue»…
const MAX_LABEL: usize = 60;
/// Lo más largo que puede ser un atributo que sirva de pista: los hay que llevan dentro media página.
const MAX_HINT: usize = 40;
/// Por debajo de esto, en píxeles, una imagen o un marco no está para verse.
const SPECK: f32 = 2.0;
/// Lo que tiene que medir un hueco para que moleste. Los más pequeños suelen estar puestos para saber si hay un bloqueador.
const MIN_HEIGHT: f32 = 40.0;
/// Lo que tiene que sobrar alrededor de un rótulo para que sea el de un anuncio que falta. En una tira de 90 sobra eso; en una fila o una pestaña, menos.
const MIN_ROOM: f32 = 60.0;
/// Lo menos que mide de ancho el sitio de un anuncio. Algo más estrecho es un adorno del propio rótulo.
const MIN_WIDTH: f32 = 80.0;

/// Lo que se sabe de los huecos de un documento.
#[derive(Default)]
pub(crate) struct Hollows {
    /// Los elementos que hablan de anuncios, en el orden en que se han encontrado.
    hinted: Vec<NodeId>,
    known: HashSet<NodeId>,
    /// Los que están quitados de la vista.
    closed: HashSet<NodeId>,
    /// Lo que falta por mirar, y si también hay que mirar lo que lleva dentro.
    fresh: Vec<(NodeId, bool)>,
    /// Dónde ha cambiado algo: si es dentro de un hueco, puede que ya no lo sea.
    touched: HashSet<NodeId>,
    is_due: bool,
    last: Option<Duration>,
}

impl Hollows {
    fn note(&mut self, document: &Document, mutations: &[Mutation]) {
        self.is_due |= !mutations.is_empty();
        for mutation in mutations {
            let place = match mutation {
                Mutation::Children { parent, added, .. } => {
                    self.fresh.extend(added.iter().map(|node| (*node, true)));
                    *parent
                }
                Mutation::Attribute { element, name, .. } => {
                    if is_telling(name.as_str()) {
                        self.fresh.push((*element, false));
                    }
                    *element
                }
                Mutation::Text { node, .. } => document.parent(*node).unwrap_or(*node),
                Mutation::Shadow { host } => *host,
            };
            if !self.closed.is_empty() {
                self.touched.insert(place);
            }
        }
    }

    /// Mira si hablan de anuncios los que han llegado desde la última vez.
    fn look_at_fresh(&mut self, document: &Document, is_stopped: impl Fn(NodeId) -> bool) {
        for (top, is_deep) in std::mem::take(&mut self.fresh) {
            let mut pending = vec![top];
            while let Some(top) = pending.pop() {
                for node in document.inclusive_descendants(top).take(if is_deep { usize::MAX } else { 1 }) {
                    if (is_hinted(document, node) || is_stopped(node)) && self.known.insert(node) {
                        self.hinted.push(node);
                    }
                    pending.extend(document.shadow_root(node).filter(|_| is_deep));
                }
            }
        }
    }

    /// Los que están quitados y han cambiado por dentro.
    fn take_touched(&mut self, document: &Document) -> Vec<NodeId> {
        let touched = std::mem::take(&mut self.touched);
        let up = |node: NodeId| std::iter::successors(Some(node), |n| outer(document, *n));
        let found: HashSet<NodeId> =
            touched.into_iter().flat_map(up).filter(|node| self.closed.contains(node)).collect();
        self.closed.retain(|node| !found.contains(node));
        found.into_iter().collect()
    }
}

impl Core {
    /// A un marco de este documento, o a algo de dentro de él, no se le ha dejado salir.
    pub fn note_stopped_frame(&mut self, owner: NodeId) {
        self.line.has_stopped = true;
        if let Some(hollows) = &mut self.hollows {
            hollows.fresh.push((owner, false));
            hollows.touched.insert(owner);
            hollows.is_due = true;
        }
    }

    /// Algo de lo que ha pedido este documento no ha salido.
    pub fn has_stopped(&self) -> bool {
        self.line.has_stopped
    }

    pub(super) fn note_hollows(&mut self, mutations: &[Mutation]) {
        if let Some(hollows) = &mut self.hollows {
            hollows.note(&self.document, mutations);
        }
    }

    /// Ha llegado una hoja de estilos o una imagen, y ya no se ve lo mismo. Una hoja puede hacer que se vea algo también en los que están quitados.
    pub(super) fn recheck_hollows(&mut self, with_closed: bool) {
        if let Some(hollows) = &mut self.hollows {
            hollows.touched.extend(hollows.closed.iter().filter(|_| with_closed));
            hollows.is_due = true;
        }
    }

    /// Cuándo hay que volver a buscar huecos.
    pub fn next_hollows(&self) -> Option<Duration> {
        // Sin las hojas de estilos no se sabe qué se ve.
        if !self.line.has_stopped || self.is_unready() {
            return None;
        }
        let Some(hollows) = &self.hollows else { return Some(Duration::ZERO) };
        hollows.is_due.then(|| hollows.last.map_or(Duration::ZERO, |last| last + EVERY))
    }

    /// Quita de la vista los huecos y devuelve los que ya no lo son. Con las cajas en su sitio, y las deja en el suyo. `blank` son los marcos que no
    /// enseñan nada.
    pub fn close_hollows(&mut self, now: Duration, blank: &HashSet<NodeId>) {
        let root = self.document.root();
        let hollows = self.hollows.get_or_insert_with(|| Hollows { fresh: vec![(root, true)], ..Hollows::default() });
        let reopened = hollows.take_touched(&self.document);
        for node in &reopened {
            self.set_state(*node, ElementState::COLLAPSED, false);
        }
        if !reopened.is_empty() {
            self.update_layout();
        }
        let mut hollows = self.hollows.take().unwrap_or_default();
        (hollows.is_due, hollows.last) = (false, Some(now));
        let (document, states) = (&self.document, &self.states);
        hollows.hinted.retain(|node| document.is_alive(*node));
        hollows.known.retain(|node| document.is_alive(*node));
        hollows.closed.retain(|node| document.is_alive(*node));
        let is_collapsed = |node| states.get(&node).is_some_and(|s| s.intersects(ElementState::COLLAPSED));
        hollows.look_at_fresh(document, |node| document.is_html(node, &names::IFRAME) && is_collapsed(node));
        let judge = Judge { contents: self.contents(), blank, known: &hollows.known };
        let found = judge.hollows(&hollows.hinted, hollows.closed.len());
        let is_closing = found.is_some();
        let changed = found.unwrap_or_else(|| hollows.closed.drain().collect());
        hollows.closed.extend(changed.iter().filter(|_| is_closing));
        self.hollows = Some(hollows);
        for node in &changed {
            self.set_state(*node, ElementState::COLLAPSED, is_closing);
        }
        if !changed.is_empty() {
            self.update_layout();
        }
    }

    /// Ya está colocado y no enseña nada.
    pub fn is_blank(&self) -> bool {
        let Some(body) = self.document.body(self.document.root()).filter(|_| self.view.is_some()) else { return false };
        let nothing = HashSet::default();
        !self.is_unready() && Judge { contents: self.contents(), blank: &nothing, known: &nothing }.is_hollow(body)
    }
}

/// Quien decide qué es un hueco. Los estilos y las cajas tienen que estar al día.
struct Judge<'a> {
    contents: Contents<'a>,
    blank: &'a HashSet<NodeId>,
    known: &'a HashSet<NodeId>,
}

impl Judge<'_> {
    fn document(&self) -> &Document {
        self.contents.document
    }

    fn style(&self, node: NodeId) -> Option<&ComputedStyle> {
        self.contents.core.styles.style(node).map(|style| &**style).filter(|style| !style.display().is_none())
    }

    /// Los huecos nuevos que hay, cada uno entero: el elemento más alto que no enseña nada. `closed` es cuántos están ya quitados.
    ///
    /// `None` si en esta página hablar de anuncios no dice nada. En una de segunda mano son lo que se viene a ver, y lo que está vacío es que aún no ha
    /// llegado. Se sabe porque hay más con algo que enseñar que huecos.
    fn hollows(&self, hinted: &[NodeId], closed: usize) -> Option<Vec<NodeId>> {
        let document = self.document();
        // Una página en blanco no tiene huecos: es que no ha llegado nada.
        if document.body(document.root()).is_none_or(|body| self.is_hollow(body)) {
            return Some(Vec::new());
        }
        let (mut found, mut full): (Vec<NodeId>, usize) = (Vec::new(), 0);
        for node in hinted {
            // Lo que no tiene estilo está suelto, o dentro de algo que no se ve.
            let is_shown = self.contents.core.styles.style(*node).is_some();
            if !is_shown || self.is_page(*node) {
                continue;
            }
            if !self.is_hollow(*node) {
                let holds_others = document.descendants(*node).any(|inner| self.known.contains(&inner));
                full += usize::from(!holds_others);
                continue;
            }
            let top = self.whole(*node);
            if self.style(top).is_some() && self.is_bothering(top) && !found.contains(&top) {
                found.push(top);
            }
        }
        // Si uno está dentro de otro, sobra.
        let is_inside = |node: &NodeId| {
            let mut up = std::iter::successors(outer(self.document(), *node), |n| outer(self.document(), *n));
            up.any(|n| found.contains(&n))
        };
        let found: Vec<NodeId> = found.iter().filter(|node| !is_inside(node)).copied().collect();
        (full <= closed + found.len()).then_some(found)
    }

    /// La página, o lo principal de ella, que puede estar vacío solo porque aún no ha llegado.
    fn is_page(&self, node: NodeId) -> bool {
        self.document().html_name(node).is_none_or(|name| matches!(name.as_str(), "html" | "body" | "main"))
    }

    /// Sube desde un hueco hasta donde siga siendo lo mismo.
    fn whole(&self, node: NodeId) -> NodeId {
        let mut top = node;
        while let Some(up) = outer(self.document(), top) {
            let is_part = self.is_hollow(up) && (self.known.contains(&up) || self.holds_only_ads(up, top));
            if self.is_page(up) || !is_part {
                break;
            }
            top = up;
        }
        top
    }

    /// Todo lo que hay en él, además de `known`, es de anuncios o es su rótulo. Un elemento vacío sin nada que lo diga puede ser el sitio de algo que llega
    /// cuando se ve: si se esconde, no llegaría nunca.
    fn holds_only_ads(&self, node: NodeId, known: NodeId) -> bool {
        let document = self.document();
        document.element_children(node).filter(|child| *child != known && self.style(*child).is_some()).all(|child| {
            let mut text = String::new();
            let is_label = !self.shows(child, &mut text) && text.chars().any(char::is_alphanumeric);
            is_label
                || document.is_html(child, &names::BR)
                || document.inclusive_descendants(child).any(|inner| self.known.contains(&inner))
        })
    }

    /// Ocupa a la vista un sitio que no es de nadie.
    fn is_bothering(&self, node: NodeId) -> bool {
        let Some(place) = self.place(node) else { return false };
        let top = place.y + self.contents.core.scroll_position().y;
        if place.width <= SPECK || place.x + place.width <= 0.0 || top + place.height <= 0.0 {
            return false;
        }
        let mut text = String::new();
        self.shows(node, &mut text);
        if has_words(&text) { self.has_room(node, place.height) } else { place.height >= MIN_HEIGHT }
    }

    /// Un rótulo solo no es un hueco. Puede ser el que dice que lo de al lado es de pago, y ese tiene que verse siempre, o un enlace del pie. Hace falta el
    /// sitio del anuncio: uno con su pista y vacío del todo o, si el rótulo es un texto corriente, que sobre a su alrededor.
    fn has_room(&self, node: NodeId, height: f32) -> bool {
        let (mut is_plain, mut line) = (true, 0.0f32);
        let (mut has_slot, mut has_flat_slot) = (false, false);
        for inner in self.document().inclusive_descendants(node) {
            let Some(style) = self.style(inner) else { continue };
            let mut text = String::new();
            self.shows(inner, &mut text);
            if has_words(&text) {
                is_plain &= !leads_somewhere(self.document(), inner);
                line = line.max(style.font_size().px * 1.5);
            } else if let Some(place) = self.place(inner).filter(|place| place.width >= MIN_WIDTH) {
                let is_known = self.known.contains(&inner);
                has_slot |= is_known && place.height >= MIN_HEIGHT;
                has_flat_slot |= is_known && place.height <= SPECK;
            }
        }
        has_slot || is_plain && (has_flat_slot || height - line >= MIN_ROOM)
    }

    fn place(&self, node: NodeId) -> Option<Rect> {
        let core = self.contents.core;
        core.view.as_ref().map(|view| view.tree.bounding_rect(node, &core.scroll))
    }

    /// No enseña nada, salvo quizá un rótulo que dice que es un anuncio.
    fn is_hollow(&self, node: NodeId) -> bool {
        let mut text = String::new();
        !self.shows(node, &mut text) && is_label(&text)
    }

    /// Enseña algo que no es un texto corto. Lo que diga se va juntando en `text`.
    fn shows(&self, node: NodeId, text: &mut String) -> bool {
        let Some(style) = self.style(node) else { return false };
        if self.paints(node, style, text) {
            return true;
        }
        let document = self.document();
        let is_visible = *style.visibility() == Visibility::Visible;
        let shadow = document.shadow_root(node);
        let inside = shadow.into_iter().flat_map(|root| document.children(root)).chain(document.children(node));
        for child in inside {
            let is_something = match document.kind(child) {
                Some(NodeKind::Text(words)) => is_visible && add(text, words),
                Some(NodeKind::Element(_)) => self.shows(child, text),
                _ => false,
            };
            if is_something {
                return true;
            }
        }
        false
    }

    /// Él mismo, sin contar lo que lleva dentro, es algo que se ve.
    fn paints(&self, node: NodeId, style: &ComputedStyle, text: &mut String) -> bool {
        if self.has_backdrop(style) {
            return true;
        }
        for which in [PseudoElement::Before, PseudoElement::After] {
            let Some(style) = self.contents.core.styles.pseudo(node, &which) else { continue };
            let Content::Items { items, .. } = style.content() else { continue };
            let is_something = |item: &ContentItem| match item {
                ContentItem::Text(words) => add(text, words),
                ContentItem::Image(_) => true,
                _ => false,
            };
            if self.has_backdrop(style) || items.iter().any(is_something) {
                return true;
            }
        }
        let document = self.document();
        let Some(name) = document.html_name(node) else {
            // Lo que no es de HTML es un dibujo.
            return self.is_big(node);
        };
        match *name {
            names::IMG => self.has_picture(node),
            names::IFRAME => !self.blank.contains(&node) && self.is_big(node),
            names::VIDEO | names::AUDIO | names::CANVAS | names::OBJECT | names::EMBED => self.is_big(node),
            names::INPUT | names::SELECT | names::TEXTAREA | names::BUTTON => self.is_big(node),
            _ => false,
        }
    }

    /// Lleva de fondo una imagen. Un color o un degradado no cuentan: muchos huecos son un cuadro gris.
    fn has_backdrop(&self, style: &ComputedStyle) -> bool {
        let layers = style.background_image().iter();
        layers.filter_map(|layer| if let NoneOr::Value(image) = layer { Some(image) } else { None }).any(|image| {
            let mut has_picture = false;
            CssImage::each_url(image, &mut |url| has_picture |= !self.contents.images.is_broken(url.as_str()));
            has_picture
        })
    }

    /// Una imagen que se ve, o que puede que se vea: las hay que esperan para pedirse a estar cerca.
    fn has_picture(&self, node: NodeId) -> bool {
        if self.contents.is_broken(node) && self.contents.choice(node).is_some() {
            return false;
        }
        let natural = self.contents.natural_size(node);
        // Un punto transparente está para contar quién pasa.
        !matches!((natural.width, natural.height), (Some(width), Some(height)) if width <= SPECK && height <= SPECK)
    }

    fn is_big(&self, node: NodeId) -> bool {
        self.place(node).is_none_or(|place| place.width > SPECK && place.height > SPECK)
    }
}

/// El elemento que contiene a otro, o el anfitrión de su árbol de sombra.
fn outer(document: &Document, node: NodeId) -> Option<NodeId> {
    let parent = document.parent(node)?;
    match document.kind(parent) {
        Some(NodeKind::ShadowRoot(shadow)) => Some(shadow.host),
        Some(NodeKind::Element(_)) => Some(parent),
        _ => None,
    }
}

/// Junta un texto con lo que ya había, sin los espacios de más. Devuelve si ya es demasiado para un rótulo.
fn add(text: &mut String, more: &str) -> bool {
    for word in more.split_whitespace() {
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(word);
        if text.len() > MAX_LABEL {
            return true;
        }
    }
    false
}

fn has_words(text: &str) -> bool {
    text.chars().any(char::is_alphanumeric)
}

/// Un texto corto que solo dice que ahí va un anuncio. Los signos sueltos, como la cruz de cerrar, no dicen nada.
fn is_label(text: &str) -> bool {
    let text = text.to_lowercase();
    let words = text.split(|c: char| !c.is_alphabetic()).filter(|word| !word.is_empty());
    let (mut says_ad, mut is_only_that) = (false, text.len() <= MAX_LABEL);
    for word in words {
        let is_ad = is_in(&WORDS, word) || is_in(&SPONSORS, word);
        says_ad |= is_ad;
        is_only_that &= is_ad || is_in(&COMPANIONS, word);
    }
    !has_words(&text) || says_ad && is_only_that
}

/// Un título, o algo que se pulsa: lo que dice no es un aviso, es lo que hay.
fn leads_somewhere(document: &Document, node: NodeId) -> bool {
    let is_such =
        |name: &str| matches!(name, "a" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "label" | "summary" | "th");
    document.html_name(node).is_some_and(|name| is_such(name.as_str()))
        || document.element(node).is_some_and(|element| {
            element.attrs().iter().any(|attr| matches!(attr.local_name().as_str(), "role" | "tabindex" | "onclick"))
        })
}

/// Un atributo en el que puede haber una pista.
fn is_telling(name: &str) -> bool {
    matches!(name, "id" | "class" | "aria-label") || name.starts_with("data-")
}

/// Algo en el nombre de un elemento, en sus clases o en sus atributos dice que es para un anuncio.
fn is_hinted(document: &Document, node: NodeId) -> bool {
    let Some(element) = document.element(node) else { return false };
    let mut hints = Hints::default();
    let name = element.local_name().as_str();
    if name.contains('-') {
        hints.read(name);
    }
    for attribute in element.attrs() {
        let (name, value) = (attribute.local_name().as_str(), attribute.value());
        if let Some(name) = name.strip_prefix("data-") {
            hints.read(name);
        }
        if matches!(name, "id" | "class") || (is_telling(name) && value.len() <= MAX_HINT) {
            hints.read(value);
        }
    }
    hints.are_enough()
}

/// Las pistas que va dando un elemento.
#[derive(Default)]
struct Hints {
    has_word: bool,
    has_place: bool,
    has_size: bool,
}

/// Palabras que solo se usan para los anuncios, por orden.
const WORDS: [&str; 55] = [
    "ad",
    "adbox",
    "adcontainer",
    "adholder",
    "adplaceholder",
    "ads",
    "adsbygoogle",
    "adsense",
    "adslot",
    "adslots",
    "adspace",
    "adspot",
    "adunit",
    "adunits",
    "advert",
    "advertisement",
    "advertisements",
    "advertising",
    "advertisment",
    "adverts",
    "adwrap",
    "adwrapper",
    "adzone",
    "annons",
    "annonse",
    "anuncio",
    "anuncios",
    "anzeige",
    "anzeigen",
    "bannerad",
    "bannerads",
    "dfp",
    "doubleclick",
    "mgid",
    "mpu",
    "nativead",
    "nativeads",
    "outbrain",
    "pauta",
    "prebid",
    "pubblicita",
    "pubblicità",
    "publicidad",
    "publicidade",
    "publicitat",
    "publicite",
    "publicité",
    "reclame",
    "reklam",
    "reklama",
    "robapagina",
    "robapaginas",
    "taboola",
    "teads",
    "werbung",
];

/// Las que también se usan para otras cosas: con una medida de anuncio al lado ya no hay duda.
const PLACES: [&str; 13] = [
    "add",
    "banner",
    "banners",
    "billboard",
    "interstitial",
    "leaderboard",
    "megabanner",
    "pub",
    "publi",
    "skyscraper",
    "slot",
    "slots",
    "sponsor",
];

/// Delante de una de ellas dicen que el anuncio es otro: `with-ad` lo lleva lo que tiene uno al lado, y `no-ads`, lo que no tiene ninguno.
const BESIDE: [&str; 7] = ["con", "has", "no", "non", "sin", "with", "without"];

/// Lo que dice el rótulo de un anuncio y no es ninguna de las otras.
const SPONSORS: [&str; 7] =
    ["gesponsert", "patrocinado", "patrocinados", "publicitaire", "publicitario", "sponsored", "sponsorisé"];

/// Lo que puede acompañar a esas palabras en un rótulo: «La noticia continúa después de la publicidad». Con cualquier otra ya dice algo más, como «Crear
/// anuncio» o «Acerca de nuestros anuncios».
const COMPANIONS: [&str; 47] = [
    "a",
    "after",
    "an",
    "après",
    "após",
    "article",
    "artículo",
    "below",
    "cerrar",
    "cette",
    "close",
    "contenido",
    "content",
    "continua",
    "continue",
    "continues",
    "continúa",
    "de",
    "del",
    "der",
    "después",
    "dopo",
    "el",
    "espacio",
    "feedback",
    "is",
    "la",
    "leer",
    "lettura",
    "leyendo",
    "nach",
    "nota",
    "noticia",
    "of",
    "para",
    "reading",
    "scroll",
    "seguir",
    "sigue",
    "skip",
    "story",
    "suite",
    "the",
    "this",
    "to",
    "tras",
    "with",
];

/// Las medidas de los anuncios (las que publica la IAB y las que más se usan además de esas), por orden.
const SIZES: [(u16, u16); 20] = [
    (120, 600),
    (160, 600),
    (180, 150),
    (250, 250),
    (300, 50),
    (300, 100),
    (300, 250),
    (300, 600),
    (300, 1050),
    (320, 50),
    (320, 100),
    (320, 480),
    (336, 280),
    (468, 60),
    (728, 90),
    (970, 66),
    (970, 90),
    (970, 250),
    (980, 250),
    (1200, 250),
];

fn is_in(list: &[&str], word: &str) -> bool {
    list.binary_search(&word).is_ok()
}

impl Hints {
    fn are_enough(&self) -> bool {
        self.has_word || self.has_place && self.has_size
    }

    /// Mira las palabras de un nombre, enteras: `header`, `loading` y `shadow` llevan «ad» dentro y no dicen nada.
    fn read(&mut self, text: &str) {
        for name in text.split_whitespace() {
            let chunks: Vec<&str> = name.split(|c: char| !c.is_alphanumeric()).filter(|c| !c.is_empty()).collect();
            self.has_size |= chunks.iter().any(|chunk| is_size(chunk));
            let words = chunks.iter().map(|chunk| chunk.trim_end_matches(|c: char| c.is_ascii_digit()));
            self.note_row(words.clone());
            // `topAdSlot`. Si algún trozo es muy corto, no son palabras: es uno de esos nombres al azar que ponen algunas herramientas.
            for word in words {
                let is_mixed = word.chars().skip(1).any(char::is_uppercase) && word.chars().any(char::is_lowercase);
                let is_short = |part: &&str| part.len() < 3 && !part.eq_ignore_ascii_case("ad");
                let parts = if is_mixed { humps(word) } else { Vec::new() };
                if !parts.iter().any(is_short) {
                    self.note_row(parts);
                }
            }
        }
    }

    /// Unas palabras seguidas de un mismo nombre.
    fn note_row<'w>(&mut self, words: impl IntoIterator<Item = &'w str>) {
        let mut is_beside = false;
        for word in words {
            if !is_beside {
                self.note(word);
            }
            is_beside = BESIDE.iter().any(|beside| word.eq_ignore_ascii_case(beside));
        }
    }

    fn note(&mut self, word: &str) {
        if word.len() < 2 || word.len() > 16 {
            return;
        }
        let word = word.to_lowercase();
        self.has_word |= is_in(&WORDS, &word);
        self.has_place |= is_in(&PLACES, &word);
    }
}

/// Parte una palabra por sus mayúsculas: `topAdSlot` en `top`, `Ad` y `Slot`, y `ADSlot` en `AD` y `Slot`.
fn humps(word: &str) -> Vec<&str> {
    let letters: Vec<(usize, char)> = word.char_indices().collect();
    let mut cuts = vec![0];
    for (i, (at, letter)) in letters.iter().enumerate().skip(1) {
        let after_small = !letters[i - 1].1.is_uppercase();
        let before_small = letters.get(i + 1).is_some_and(|(_, next)| next.is_lowercase());
        if letter.is_uppercase() && (after_small || before_small) {
            cuts.push(*at);
        }
    }
    cuts.push(word.len());
    cuts.windows(2).map(|pair| &word[pair[0]..pair[1]]).collect()
}

/// Lleva una medida de anuncio, como `300x250` o `mega970x250`.
fn is_size(chunk: &str) -> bool {
    let chunk = chunk.trim_start_matches(|c: char| !c.is_ascii_digit());
    let Some((width, height)) = chunk.split_once(['x', 'X']) else { return false };
    let size = width.parse().ok().zip(height.parse().ok());
    size.is_some_and(|size| SIZES.binary_search(&size).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_ad(names: &[&str]) -> bool {
        let mut hints = Hints::default();
        names.iter().for_each(|name| hints.read(name));
        hints.are_enough()
    }

    #[test]
    fn las_listas_van_por_orden() {
        assert!(WORDS.is_sorted() && PLACES.is_sorted() && SPONSORS.is_sorted() && COMPANIONS.is_sorted());
        assert!(SIZES.is_sorted());
    }

    #[test]
    fn nombres_de_anuncios() {
        for name in [
            "empty-ad",
            "dotcom-ad",
            "c-pauta",
            "ad-slot",
            "ad_300",
            "AD",
            "ads2",
            "topAdSlot",
            "ADSlot",
            "AdContainer",
            "div-gpt-ad-1234-0",
            "google_ads_iframe_1",
            "taboola-below",
            "OUTBRAIN",
            "card publicidad",
            "banner-300x250",
            "c-add c-add-1200x250-desktop",
            "mega970X250 slot",
            "DE-ROBAPAGINA_1",
            "with ad-slot",
            "with-ad ad",
        ] {
            assert!(is_ad(&[name]), "{name}");
        }
        assert!(is_ad(&["slot", "300x600"]));
    }

    #[test]
    fn nombres_que_no_lo_son() {
        for name in [
            "header",
            "loading",
            "shadow-box",
            "download",
            "add-to-cart",
            "btnAdd",
            "gradient",
            "badge",
            "hero-banner",
            "slot",
            "card-300x250",
            "banner-301x250",
            "adobe",
            "admin",
            "address",
            "roadmap",
            "fxAdKq",
            "sc-ad4f2",
            "gpt-list",
            "wrapper__link with-ad",
            "has-ads",
            "hasAds",
            "no-ads",
            "without_ads",
            "x",
            "",
        ] {
            assert!(!is_ad(&[name]), "{name}");
        }
    }

    #[test]
    fn rotulos() {
        for text in [
            "",
            "×",
            "_ _",
            "Publicidad",
            "ADVERTISEMENT",
            "- Advertisement -",
            "Ad 1 of 3",
            "Ad Feedback",
            "Patrocinado",
            "Espacio publicitario",
            "La noticia continúa después de la publicidad",
            "Advertisement: scroll to continue",
            "La suite après cette publicité",
        ] {
            assert!(is_label(text), "{text}");
        }
        for text in [
            "Cargando",
            "Añadir",
            "Crear anuncio",
            "Google Ads",
            "El anuncio del Gobierno",
            "Acerca de nuestros anuncios",
            "La publicidad de la publicidad de la publicidad de la publicidad",
        ] {
            assert!(!is_label(text), "{text}");
        }
    }
}
