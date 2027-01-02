//! El estado de una página: el documento, y lo que se deduce de él hasta llegar a los píxeles.

mod anchor;
mod contents;
mod drawings;
pub(crate) mod excerpt;
mod freed;
mod hollows;
mod inline;
mod line;
mod lists;
mod look;
mod media;
mod moored;
mod motion;
mod pictures;
pub(crate) mod reveal;
mod roll;
mod shared;
pub mod sight;
mod slope;
mod sprites;

use faro_base::hash::{HashMap, HashSet};
use std::cell::{OnceCell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use faro_base::{Lu, Point, Rect, Size};
use faro_css::properties::Change;
use faro_css::values::{AutoOr, ContainerType, Display, Image as CssImage, LengthOrPercentage, Url as CssUrl};
use faro_css::{
    ComputedStyle, DeclarationBlock, Device, ElementState, Finder, FontMetrics, Matcher, ParseContext, PseudoElement,
    RuleId, SelectorList, UsedValues,
};
use faro_dom::{Document, Mutation, NodeId, QuirksMode, Recording, names};
use faro_font::FontContext;
use faro_http::Canceller;
use faro_layout::{
    BoxId, BoxKind, Changes, ContentSource, LayoutBox, LayoutTree, NaturalSize, ReplacedKind, Restyled, ScrollOffsets,
    StackingTree, TextMemory, layout_again, layout_anchored, layout_changes, on_pixel, unit_metrics,
};
use faro_paint::{Control, DisplayList, Overview, PaintSource, Picture, Scene, paint};
use faro_style::{ElementRef, Host, StyleTree, document_state};
use faro_url::Url;

use crate::animation::Animations;
use crate::canvas::{Canvases, Probe, Sheet};
use crate::fields::Fields;
use crate::images::Images;
use crate::input::Selected;
use crate::js::Media;
use crate::network::{Arrival, Network, Order, Purpose, Reply};
use crate::sheets::{Sheets, media_of, resolver};
use crate::srcset::{self, Choice};
use crate::vector::Vector;
use crate::webfonts::{FaceState, WebFonts};
use anchor::Anchors;
use contents::*;
use hollows::Hollows;
use inline::Inlines;
pub(crate) use line::Blob;
pub(crate) use line::Line;
use look::Look;
use moored::Moorings;
use motion::{Glide, Ride};
pub(crate) use roll::{Asked, Reach};
use roll::{Rolled, is_illustrated};
use shared::Shared;
pub(crate) use slope::{Push, Stop};
use sprites::Sprites;

/// Cuántas veces se vuelve a maquetar porque un contenedor de consultas ha cambiado de tamaño.
const MAX_CONTAINER_PASSES: usize = 4;

/// Lo que ha resultado de la última maquetación.
pub(crate) struct View {
    pub tree: LayoutTree,
    /// Qué va encima de qué. Solo hace falta para dibujar y para saber qué hay en un punto.
    stacking: OnceCell<StackingTree>,
    /// Lo que hace falta para no mirar lo que no se ve.
    overview: OnceCell<Overview>,
    /// Las cajas de los `<svg>`.
    vectors: OnceCell<Vec<BoxId>>,
    /// Las que usan algún filtro, recorte o máscara de un `<svg>`.
    borrowers: OnceCell<Vec<BoxId>>,
    /// Las que llevan alguna imagen por sus estilos.
    illustrated: OnceCell<Vec<BoxId>>,
    /// Dentro de la página hay alguna caja con barra de las que nota la rueda.
    has_stops: OnceCell<bool>,
}

impl View {
    fn new(tree: LayoutTree) -> View {
        let (stacking, overview) = (OnceCell::new(), OnceCell::new());
        let (vectors, borrowers, illustrated) = (OnceCell::new(), OnceCell::new(), OnceCell::new());
        View { tree, stacking, overview, vectors, borrowers, illustrated, has_stops: OnceCell::new() }
    }

    /// Cambia los estilos de algunos elementos, que no recolocan nada, y olvida solo lo que dependía de ellos.
    fn restyle(&mut self, document: &Document, styles: &StyleTree, changed: &[NodeId]) -> Restyled {
        let restyled = self.tree.refresh_styles(document, styles, changed);
        self.has_stops.take();
        // Que se vea una caja anclada puede depender de que se vea su ancla.
        if restyled.is_reordered || !self.tree.anchored().is_empty() {
            self.stacking.take();
        }
        if let Some(overview) = self.overview.get_mut() {
            overview.note(&self.tree, &restyled);
        }
        for (known, is_wanted) in
            [(&mut self.borrowers, is_borrower as fn(&LayoutBox) -> bool), (&mut self.illustrated, is_illustrated)]
        {
            let is_one = |id: &BoxId| {
                let was = known.get().is_some_and(|known| known.binary_search(id).is_ok());
                was || is_wanted(&self.tree[*id])
            };
            if restyled.boxes.iter().any(is_one) {
                known.take();
            }
        }
        restyled
    }

    /// En las pruebas, lo que se recuerda tiene que ser lo mismo que saldría ahora.
    #[cfg(debug_assertions)]
    fn check(&self) {
        let tree = &self.tree;
        assert!(*self.stacking() == StackingTree::new(tree), "el orden de las capas es de antes");
        assert!(self.overview().is_careful_as(&Overview::new(tree)), "se saltaría algo que se ve");
        assert_eq!(self.vectors(), find_boxes(tree, is_vector), "los dibujos son de antes");
        assert_eq!(self.borrowers(), find_boxes(tree, is_borrower), "los que usan filtros son de antes");
        assert_eq!(self.illustrated(), find_boxes(tree, is_illustrated), "los que llevan imágenes son de antes");
    }

    fn overview(&self) -> &Overview {
        self.overview.get_or_init(|| Overview::new(&self.tree))
    }

    fn vectors(&self) -> &[BoxId] {
        self.vectors.get_or_init(|| find_boxes(&self.tree, is_vector))
    }

    fn borrowers(&self) -> &[BoxId] {
        self.borrowers.get_or_init(|| find_boxes(&self.tree, is_borrower))
    }

    fn illustrated(&self) -> &[BoxId] {
        self.illustrated.get_or_init(|| find_boxes(&self.tree, is_illustrated))
    }

    pub fn stacking(&self) -> &StackingTree {
        self.stacking.get_or_init(|| StackingTree::new(&self.tree))
    }
}

fn find_boxes(tree: &LayoutTree, is_wanted: fn(&LayoutBox) -> bool) -> Vec<BoxId> {
    tree.ids().filter(|id| is_wanted(&tree[*id])).collect()
}

fn is_vector(b: &LayoutBox) -> bool {
    matches!(&b.kind, BoxKind::Replaced(replaced) if replaced.kind == ReplacedKind::Svg)
}

fn is_borrower(b: &LayoutBox) -> bool {
    faro_svg::Effects::are_needed(&b.style)
}

pub(crate) struct Core {
    pub url: Url,
    /// La del documento que creó este, si la suya no sirve para completar otras: `about:blank`, `srcdoc`.
    pub fallback_base: Option<Url>,
    pub document: Document,
    pub styles: StyleTree,
    pub fonts: Rc<FontContext>,
    pub images: Images,
    pub scroll: ScrollOffsets,
    pub view: Option<View>,
    pub scale: f32,
    /// Lo que falta por rehacer desde la última vez que se dibujó.
    pub stale: Change,
    /// Desde entonces se ha desplazado algo, o ha cambiado lo que se ve dentro de un lienzo o de un vídeo. Todo lo demás sigue igual.
    is_shifted: bool,
    /// Lo que se escribió la última vez para que la ventana lo desplace.
    rolled: Option<Rolled>,
    /// Dónde ha cambiado algo que mueve las cajas, desde la última vez que se colocaron.
    changes: Changes,
    /// Lo que hay en los campos de los formularios.
    pub fields: Fields,
    /// Opciones ya elegidas que acaban de llegar, con su lista, a la espera de tener cajas.
    unrevealed: Vec<(NodeId, NodeId)>,
    /// Los estados que no se deducen del documento: el foco, el ratón, lo que ha registrado la página…
    states: HashMap<NodeId, ElementState>,
    /// Lo que está por encima de todo lo demás: diálogos y avisos.
    pub top_layer: Vec<NodeId>,
    /// Hay rangos o recorridos vivos: se les cuenta cada cambio del árbol.
    pub is_followed: bool,
    pub sheets: Sheets,
    web_fonts: WebFonts,
    /// El texto compuesto la última vez que se maquetó.
    text_memory: TextMemory,
    /// Hay letras o estilos nuevos: puede que haga falta otra fuente.
    is_font_due: bool,
    /// El `href` del primer `<base>`, si ya se ha buscado.
    base_href: RefCell<Option<Option<String>>>,
    /// La imagen elegida para cada `<img>`, mientras nada cambie.
    choices: RefCell<HashMap<NodeId, Option<Choice>>>,
    /// Los últimos atributos `style` que ha leído o escrito un guion.
    inlines: RefCell<Inlines>,
    /// Lo que medía por dentro cada contenedor de consultas en la última maquetación.
    containers: HashMap<NodeId, Size>,
    /// Los `<svg>` de la página ya resueltos, con el tamaño para el que se hicieron.
    vectors: HashMap<NodeId, (Size, Vector)>,
    /// Los archivos de los que copian.
    sprites: Sprites,
    /// Los recortes, máscaras y filtros que cada elemento toma de un SVG del documento. `None` si hay que volver a mirarlos.
    effects: Option<HashMap<NodeId, Arc<faro_svg::Effects>>>,
    line: Line,
    /// Los huecos de los anuncios que no han salido, desde que falta alguno.
    hollows: Option<Hollows>,
    canvases: Canvases,
    /// Lo que se ve en cada `<iframe>`.
    pub embeds: HashMap<NodeId, Picture>,
    /// Los vídeos y los sonidos que tienen de dónde salir.
    pub players: HashMap<NodeId, Media>,
    /// Los controles que hay que enseñar: parado, sin sonido y volumen.
    media_bars: HashMap<NodeId, faro_paint::MediaBar>,
    /// Los subtítulos que se leen ahora.
    captions: HashMap<NodeId, String>,
    /// Lo que se mueve.
    pub animations: Animations,
    /// Lo que de eso mueve otro.
    pub shared: Shared,
    /// Lo que no se tiene que mover cuando cambia de alto lo que tiene por encima.
    anchors: Anchors,
    /// Lo que va con otra caja esté donde esté.
    moorings: Moorings,
    glides: Vec<Glide>,
    rides: Vec<Ride>,
    /// Elementos cuyas cajas tienen estilos de antes del último cambio, que no mueve nada pero puede cambiar qué va encima de qué.
    repaint: Vec<NodeId>,
    /// Lo que había en el último punto por el que se preguntó, mientras valga.
    look: Option<Look>,
    moves: u64,
    /// Lo mismo, sin contar lo que se desplaza.
    stirs: u64,
    /// Y cuántas se ha recolocado algo, que es lo único que cambia lo que miden las cajas.
    layouts: u64,
    /// Los elementos en los que se ha escrito alguna vez `onwheel`.
    wheel_attributes: HashSet<NodeId>,
    /// Lo seleccionado en el documento, y dónde está el cursor si no hay nada, en bytes de un nodo de texto.
    pub selected: Selected,
    pub caret_at: Option<(NodeId, u32)>,
    /// Lo que se está componiendo con el teclado, en bytes de un campo o de un nodo de texto.
    pub composing: Option<(NodeId, std::ops::Range<u32>)>,
    /// No se pinta el blanco que hay detrás de la página.
    pub is_transparent: bool,
    /// El elemento que tiene el foco.
    pub focused: Option<NodeId>,
    /// Se crea la primera vez que un lienzo tiene que entender un color o una fuente.
    probe: Option<Probe>,
    /// Se ha desplazado algo desde el último dibujo.
    is_passing: bool,
}

/// Lo que la hoja de estilos pregunta a la página.
pub(crate) struct StyleHost<'a> {
    fonts: &'a FontContext,
    containers: Option<&'a HashMap<NodeId, Size>>,
    fields: Option<&'a Fields>,
    states: Option<&'a HashMap<NodeId, ElementState>>,
}

impl<'a> StyleHost<'a> {
    /// Un documento sin contenedores de consultas.
    pub fn new(fonts: &'a FontContext) -> StyleHost<'a> {
        StyleHost { fonts, containers: None, fields: None, states: None }
    }
}

impl Host for StyleHost<'_> {
    fn state(&self, document: &Document, node: NodeId) -> ElementState {
        let mut state = document_state(document, node);
        if let Some(fields) = self.fields {
            fields.adjust_state(document, node, &mut state);
        }
        self.states.and_then(|s| s.get(&node)).map_or(state, |own| state | *own)
    }

    fn font_metrics(&self, style: &ComputedStyle) -> FontMetrics {
        unit_metrics(self.fonts, style)
    }

    fn container_size(&self, node: NodeId) -> Option<Size> {
        self.containers?.get(&node).copied()
    }
}

pub(crate) fn is_supported_image(mime: &str) -> bool {
    let mime = mime.trim().to_ascii_lowercase();
    matches!(
        mime.as_str(),
        "image/png"
            | "image/apng"
            | "image/jpeg"
            | "image/jpg"
            | "image/gif"
            | "image/webp"
            | "image/bmp"
            | "image/x-icon"
            | "image/vnd.microsoft.icon"
            | "image/svg+xml"
    )
}

/// Si un cambio puede notarse en algún `<svg>` por algo que no sea el estilo, que se mira aparte.
fn touches_drawings(document: &Document, mutation: &Mutation) -> bool {
    let is_svg = |n: NodeId| document.element(n).is_some_and(|e| *e.namespace() == faro_dom::Namespace::Svg);
    match mutation {
        Mutation::Attribute { element, .. } => is_svg(*element),
        Mutation::Text { node, .. } => document.parent(*node).is_some_and(is_svg),
        Mutation::Children { parent, added, removed, .. } => {
            is_svg(*parent) || added.iter().chain(removed).any(|n| document.inclusive_descendants(*n).any(is_svg))
        }
        Mutation::Shadow { .. } => false,
    }
}

impl Core {
    pub fn new(url: Url, document: Document, device: Device, fonts: Rc<FontContext>, line: Line) -> Core {
        let quirks = document.quirks() == QuirksMode::Quirks;
        let styles = StyleTree::new(device.clone(), quirks, Some(resolver(&url)));
        let mut core = Core {
            url,
            fallback_base: None,
            document,
            styles,
            fonts,
            images: Images::default(),
            scroll: ScrollOffsets::default(),
            view: None,
            scale: device.device_pixel_ratio,
            stale: Change::Rebuild,
            is_shifted: false,
            rolled: None,
            changes: Changes::everything(),
            fields: Fields::default(),
            states: HashMap::default(),
            top_layer: Vec::new(),
            sheets: Sheets::default(),
            web_fonts: WebFonts::default(),
            text_memory: TextMemory::new(),
            unrevealed: Vec::new(),
            is_font_due: true,
            base_href: RefCell::default(),
            choices: RefCell::default(),
            inlines: RefCell::default(),
            containers: HashMap::default(),
            vectors: HashMap::default(),
            sprites: Sprites::default(),
            effects: None,
            line,
            canvases: Canvases::default(),
            players: HashMap::default(),
            media_bars: HashMap::default(),
            captions: HashMap::default(),
            embeds: HashMap::default(),
            hollows: None,
            animations: Animations::default(),
            shared: Shared::default(),
            anchors: Anchors::default(),
            moorings: Moorings::default(),
            glides: Vec::new(),
            rides: Vec::new(),
            repaint: Vec::new(),
            look: None,
            moves: 0,
            stirs: 0,
            layouts: 0,
            wheel_attributes: HashSet::default(),
            selected: Selected::default(),
            caret_at: None,
            composing: None,
            is_transparent: false,
            focused: None,
            probe: None,
            is_followed: false,
            is_passing: false,
        };
        core.document.set_recording(Recording::Changes);
        core.sheets.invalidate();
        core.find_wheel_attributes(&[core.document.root()]);
        core
    }

    /// La dirección con la que se completan las demás: la de la página, o la que diga el primer `<base href>`.
    pub fn base(&self) -> Url {
        if !self.document.may_have_base() {
            return self.fallback_base.as_ref().unwrap_or(&self.url).clone();
        }
        let find = || {
            let href = |n| self.document.attr(n, &names::HREF).filter(|_| self.document.is_html(n, &names::BASE));
            self.document.descendants(self.document.root()).find_map(href).map(|href| href.trim().to_owned())
        };
        // Con cambios sin atender no se sabe si lo de antes vale.
        let is_settled = self.document.mutations().is_empty();
        let href = if is_settled { self.base_href.borrow_mut().get_or_insert_with(find).clone() } else { find() };
        let own = self.fallback_base.as_ref().unwrap_or(&self.url);
        href.and_then(|href| own.join(&href).ok()).unwrap_or_else(|| own.clone())
    }

    /// La dirección con la que se presenta: la suya o, si no dice nada, la de quien lo creó.
    pub fn address(&self) -> &Url {
        self.line.page_of(&self.url)
    }

    /// Con qué nombre se presenta Faro en esta pestaña.
    pub fn user_agent(&self) -> &'static str {
        faro_http::user_agent(self.line.top.as_ref().unwrap_or_else(|| self.address()))
    }

    fn is_quirky(&self) -> bool {
        self.document.quirks() == QuirksMode::Quirks
    }

    /// Falta algo por llegar.
    pub fn is_loading(&self) -> bool {
        self.line.waiting > 0
    }

    /// Falta una hoja de estilos o una fuente sin la que no conviene enseñar la página.
    pub fn is_unready(&self) -> bool {
        self.sheets.is_blocking() || self.web_fonts.is_loading()
    }

    /// Algo ha cambiado o se ha movido desde la última vez que se dibujó.
    pub fn needs_update(&self) -> bool {
        self.is_shifted || self.has_changed()
    }

    /// Lo mismo, sin contar lo que solo se ha desplazado ni lo que ha cambiado dentro de un lienzo o de un vídeo.
    fn has_changed(&self) -> bool {
        self.stale > Change::None
            || self.awaits_styles()
            || self.animations.has_touched()
            || !self.document.mutations().is_empty()
    }

    /// Reparte lo que haya llegado. Devuelve lo que no era para ninguna de las partes de aquí.
    pub fn receive(&mut self) -> Vec<(u64, Arrival)> {
        self.take_pixels();
        let quirks = self.is_quirky();
        let mut unclaimed: Vec<(u64, Arrival)> = Vec::new();
        while let Some((id, arrival)) = self.line.receive() {
            let Arrival::Whole(outcome) = arrival else {
                // Lo que pide un guion llega a trozos. Si se han juntado varios, se le dan de una vez.
                let rest = match unclaimed.last_mut() {
                    Some((last, before)) if *last == id => before.join(arrival),
                    _ => Some(arrival),
                };
                unclaimed.extend(rest.map(|rest| (id, rest)));
                continue;
            };
            let answer = outcome.as_ref().ok();
            let line = &mut self.line;
            let mut start = |url, purpose| line.start(url, purpose);
            if self.sheets.receive(id, answer, quirks, &mut start) {
                continue;
            }
            if let Some(has_new) = self.web_fonts.receive(id, answer, &self.fonts, &mut start) {
                if has_new {
                    self.letters_changed();
                }
                continue;
            }
            if self.images.expects(id) {
                if let Some(url) = self.images.receive(id, outcome, &self.fonts) {
                    self.image_arrived(&url);
                    self.forget_drawings();
                }
                continue;
            }
            if self.sprites.expects(id) {
                self.sprite_arrived(id, outcome);
                continue;
            }
            unclaimed.push((id, Arrival::Whole(outcome)));
        }
        unclaimed
    }

    /// Ha llegado una imagen, o no ha podido ser. Solo pueden medir otra cosa los elementos que la enseñan: las de fondo no ocupan sitio.
    fn image_arrived(&mut self, url: &str) {
        self.recheck_hollows(false);
        self.stale = self.stale.max(Change::Paint);
        if self.images.is_in_styles(url) {
            return self.relayout_everything();
        }
        let Some(view) = &self.view else { return };
        let contents = self.contents();
        let is_shown = |node: &NodeId| contents.choice(*node).is_some_and(|choice| choice.url == url);
        let shown: Vec<NodeId> = view.tree.replaced_elements().filter(is_shown).collect();
        for node in shown {
            self.relayout_element(node);
        }
    }

    /// Hay fuentes nuevas o que ya no están: cambian las medidas de las letras, y con ellas las unidades como `ex`.
    fn letters_changed(&mut self) {
        self.styles.invalidate();
        self.relayout_everything();
        self.is_font_due = true;
    }

    /// Hay fuentes de las que avisar.
    pub fn has_font_news(&self) -> bool {
        self.web_fonts.has_news()
    }

    /// Las que han empezado a llegar o han terminado.
    pub fn take_font_news(&mut self) -> Vec<(u32, FaceState)> {
        self.web_fonts.take_news()
    }

    /// Las fuentes de la página, al día con sus hojas de estilos.
    pub fn web_fonts(&mut self) -> &mut WebFonts {
        self.note_changes();
        &mut self.web_fonts
    }

    /// Cambia algo de las fuentes de la página. `change` devuelve si eso puede cambiar alguna letra.
    pub fn change_fonts(&mut self, change: impl FnOnce(&mut WebFonts, &FontContext) -> bool) {
        if change(&mut self.web_fonts, &self.fonts) {
            self.letters_changed();
        }
    }

    /// Empieza a traer una fuente, si no se ha hecho ya.
    pub fn load_font(&mut self, key: u32) {
        let line = &mut self.line;
        if self.web_fonts.load(key, &self.fonts, &mut |url, purpose| line.start(url, purpose)) {
            self.letters_changed();
        }
    }

    /// Cambia la ventana.
    pub fn set_device(&mut self, device: Device) {
        self.scale = device.device_pixel_ratio;
        self.choices.get_mut().clear();
        if self.styles.set_device(device) {
            self.sheets.reapply();
        }
        self.relayout_everything();
    }

    /// Hay que volver a colocar la página, y no se sabe qué parte.
    pub fn relayout_everything(&mut self) {
        self.stale = Change::Rebuild;
        self.changes.note_everything();
    }

    /// Lo mismo cuando lo único que ha cambiado es lo que se ve dentro de un elemento.
    pub fn relayout_contents(&mut self, node: NodeId) {
        self.stale = Change::Rebuild;
        self.changes.note_contents(node);
    }

    /// Lo mismo cuando un elemento puede medir otra cosa.
    pub fn relayout_element(&mut self, node: NodeId) {
        self.stale = Change::Rebuild;
        self.changes.note_element(node);
    }

    /// Pone al día los estilos y la posición de todo.
    pub fn update_layout(&mut self) {
        self.settle_layout();
        if !self.unrevealed.is_empty() {
            self.reveal_new_options();
        }
    }

    fn settle_layout(&mut self) {
        self.note_changes();
        let mut holds = None;
        for _ in 0..MAX_CONTAINER_PASSES {
            self.update_styles();
            let is_placed = self.view.is_some() && self.stale <= Change::Paint;
            self.hold_anchors(&mut holds, is_placed);
            if is_placed {
                self.refresh_stacking();
                self.apply_placements();
                break;
            }
            self.run_layout();
            if !self.note_containers() {
                break;
            }
        }
        self.adjust_to_anchors(holds);
    }

    /// Lleva los cambios del documento a quien depende de ellos.
    fn note_changes(&mut self) {
        self.look_for_sheets();
        self.give_sheets();
    }

    /// Lo justo para saber qué hojas hay. Las reglas no se preparan hasta que alguien pide un estilo: hay guiones que meten cientos de `<style>` y miran
    /// cada uno nada más ponerlo.
    fn look_for_sheets(&mut self) {
        self.absorb();
        self.sync_sheets();
    }

    /// Da las reglas que hayan cambiado a quien calcula los estilos.
    fn give_sheets(&mut self) {
        if self.sheets.apply(&self.document, &mut self.styles) {
            self.web_fonts.sync(&self.styles, &self.fonts);
            self.is_font_due = true;
            self.moorings.note_rules();
            self.recheck_hollows(true);
        }
    }

    /// Apunta los cambios del documento y los devuelve, por si alguien más los necesita.
    pub fn absorb(&mut self) -> Vec<Mutation> {
        let mutations = self.document.take_mutations();
        if !mutations.is_empty() {
            self.sheets.note(&self.document, &mutations);
            self.styles.note(&self.document, &mutations);
            self.changes.note(&self.document, &mutations);
            self.note_new_options(&mutations);
            self.note_fresh(&mutations);
            self.choices.get_mut().clear();
            self.note_hollows(&mutations);
            self.note_wheel_attributes(&mutations);
            if mutations.iter().any(|m| touches_drawings(&self.document, m)) {
                self.forget_drawings();
            }
            let has_new_content = |m: &Mutation| !matches!(m, Mutation::Attribute { .. });
            let is_base = |m: &Mutation| matches!(m, Mutation::Attribute { element, .. } if self.document.is_html(*element, &names::BASE));
            self.is_font_due |= mutations.iter().any(has_new_content);
            if mutations.iter().any(|m| has_new_content(m) || is_base(m)) {
                self.base_href.take();
            }
            if mutations.iter().any(|m| matches!(m, Mutation::Children { removed, .. } if !removed.is_empty())) {
                self.fields.forget(&self.document);
            }
            for mutation in &mutations {
                if let Mutation::Attribute { element, name, .. } = mutation {
                    let change = self.fields.touched(&self.document, *element, name);
                    self.stale = self.stale.max(change);
                }
                if let Mutation::Attribute { element, name, .. } = mutation
                    && matches!(name.as_str(), "width" | "height")
                    && self.document.is_html(*element, &names::CANVAS)
                {
                    self.canvases.reset(&self.document, *element);
                }
            }
        }
        mutations
    }

    /// Lee las hojas de estilos nuevas y pide las que falten.
    pub fn sync_sheets(&mut self) {
        let (base, quirks) = (self.base(), self.is_quirky());
        let line = &mut self.line;
        self.sheets.sync(&self.document, &base, quirks, &mut |url, purpose| line.start(url, purpose));
    }

    pub fn has_blocking_sheets(&self) -> bool {
        self.sheets.is_blocking()
    }

    /// `document.cookie`
    pub fn cookies(&self) -> String {
        self.line.network.frame_cookies(self.address(), self.line.top.as_ref())
    }

    /// Escribe en `document.cookie`.
    pub fn set_cookie(&self, text: &str) {
        self.line.network.set_frame_cookie(self.address(), self.line.top.as_ref(), text);
    }

    /// Dice en nombre de quién se pide todo, cuando no basta con la dirección del documento.
    pub fn speak_for(&mut self, page: Url, top: Url, is_opaque: bool) {
        (self.line.page, self.line.top, self.line.is_opaque) = (page, Some(top), is_opaque);
    }

    /// Una petición en nombre de la página.
    pub fn order(&self, url: Url, purpose: Purpose) -> Order {
        self.line.order(url, purpose)
    }

    /// Pide algo por encargo de un guion. Devuelve el número con el que llegará la respuesta.
    pub fn request(&mut self, order: Order, is_background: bool) -> u64 {
        self.line.send(order, is_background)
    }

    /// Deja a medias una petición de un guion.
    pub fn abort(&self, id: u64) {
        self.line.abort(id);
    }

    /// El documento se va: deja a medias lo que estuviera llegando para sus guiones.
    pub fn hang_up(&mut self) {
        self.line.hang_up();
    }

    // ------------------------------------------------------------------ preguntas de los guiones

    /// Pone al día la posición de todo y hace una pregunta sobre ella.
    pub fn with_view<T>(&mut self, ask: impl FnOnce(&Core, &View) -> T) -> Option<T> {
        self.update_layout();
        let core = &*self;
        core.view.as_ref().map(|view| ask(core, view))
    }

    // ------------------------------------------------------------------ lienzos

    /// Los píxeles de un `<canvas>`.
    pub fn canvas(&mut self, node: NodeId) -> Rc<RefCell<Sheet>> {
        self.canvases.open(&self.document, node)
    }

    /// Un `<canvas>` que viene de otro documento trae lo que tiene dibujado.
    pub fn take_canvas(&mut self, from: &Core, before: NodeId, after: NodeId) {
        if let Some(sheet) = from.canvases.get(before) {
            self.canvases.keep(after, &sheet);
        }
    }

    /// Han dibujado en él.
    pub fn canvas_changed(&mut self, node: NodeId) {
        if self.document.is_connected(node) {
            self.note_inside(node);
        }
    }

    /// Para entender los valores de CSS que se le ponen a un lienzo.
    pub fn probe(&mut self) -> &mut Probe {
        self.probe.get_or_insert_with(|| Probe::new(self.styles.device().clone()))
    }

    /// El estilo de un elemento, si está en el documento.
    pub fn style_of(&mut self, node: NodeId) -> Option<Arc<ComputedStyle>> {
        self.document.is_connected(node).then(|| self.update_styles());
        self.styles.style(node).cloned()
    }

    /// Si el texto de un elemento va de derecha a izquierda.
    pub fn is_rtl(&mut self, node: NodeId) -> bool {
        self.style_of(node).is_some_and(|s| *s.direction() == faro_css::values::Direction::Rtl)
    }

    /// Lo que se ve en un `<img>`, lo que mide y si no se ha podido cargar.
    pub fn element_picture(&mut self, node: NodeId) -> (Option<Picture>, NaturalSize, bool) {
        let (url, natural, _, is_broken) = self.image_info(node);
        // Que la lea un guion no la pone a la vista.
        let picture = url.and_then(|url| self.images.picture_now(&url));
        self.request_images(true);
        (picture, natural, is_broken)
    }

    /// Cuánto se ha movido lo de dentro de un nodo.
    pub fn scroll_offset(&mut self, node: NodeId) -> Point {
        self.with_view(|core, view| {
            let is_root = node == core.document.root();
            let id = if is_root { Some(view.tree.root()) } else { view.tree.scroll_box(&core.document, node) };
            match id {
                Some(id) if id == view.tree.root() => core.scroll_position(),
                Some(id) => view.tree.scroll_offset(id, &core.scroll).to_f32(),
                None => Point::default(),
            }
        })
        .unwrap_or_default()
    }

    /// Hace una hoja que no está en el documento, o cambia todo lo que dice.
    pub fn construct_sheet(&mut self, owner: NodeId, css: &str) {
        let (base, quirks) = (self.base(), self.is_quirky());
        let media = media_of(&self.document, owner);
        self.sheets.construct(owner, css, media, &base, quirks);
    }

    /// El número de la hoja que da un elemento, o 0 si no da ninguna.
    pub fn sheet_serial(&mut self, owner: NodeId) -> u32 {
        self.look_for_sheets();
        if self.document.is_in_page(owner) || !self.document.is_connected(owner) {
            return self.sheets.serial(owner);
        }
        let (base, quirks) = (self.base(), self.is_quirky());
        self.sheets.serial_aside(&self.document, owner, &base, quirks)
    }

    /// Los elementos que dan hojas a un documento o a una raíz de sombra, por orden.
    pub fn sheet_owners(&mut self, root: NodeId) -> Vec<NodeId> {
        self.look_for_sheets();
        if self.document.is_in_page(root) || !self.document.is_connected(root) {
            return self.sheets.owners(root).collect();
        }
        let all: Vec<NodeId> = self.document.descendants(root).collect();
        all.into_iter().filter(|node| self.sheet_serial(*node) != 0).collect()
    }

    pub fn set_top_layer(&mut self, nodes: Vec<NodeId>) {
        self.top_layer = nodes;
        self.relayout_everything();
    }

    /// Como [`image_info`](Self::image_info), y si nadie la había pedido, la pide.
    pub fn image_state(&mut self, node: NodeId) -> (Option<String>, NaturalSize, bool, bool) {
        self.absorb();
        let info = self.image_info(node);
        self.request_images(true);
        self.note_stopped_image(node);
        info
    }

    /// Una imagen que no se ha dejado pedir no ocupa sitio. Si luego enseña otra, sí.
    pub fn note_stopped_image(&mut self, node: NodeId) {
        if self.images.has_stopped() {
            let choice = self.contents().choice(node);
            let is_stopped = choice.is_some_and(|choice| self.images.is_stopped(&choice.url));
            self.set_state(node, ElementState::COLLAPSED, is_stopped);
        }
    }

    /// A los de esta pestaña hay que decirles que la persona no quiere que se vendan sus datos.
    pub fn wants_privacy(&self) -> bool {
        self.line.network.wants_privacy(self.line.top.as_ref().unwrap_or(&self.line.page))
    }

    fn style_host(&self) -> StyleHost<'_> {
        StyleHost {
            fonts: &self.fonts,
            containers: Some(&self.containers),
            fields: Some(&self.fields),
            states: Some(&self.states),
        }
    }

    /// Los elementos de dentro de un nodo que cumplen un selector, o solo el primero.
    pub fn select(&self, top: NodeId, list: &SelectorList, only_first: bool) -> Vec<NodeId> {
        let host = self.style_host();
        let element = |node| ElementRef::new(&self.document, &host, node);
        let around = self.host_around(top, list).and_then(element);
        let finder = Finder::new(list, self.is_quirky(), element(top).as_ref(), around.as_ref());
        let mut out = Vec::new();
        for node in self.document.descendants(top) {
            if element(node).is_some_and(|element| finder.finds(&element)) {
                out.push(node);
                if only_first {
                    break;
                }
            }
        }
        out
    }

    /// Si un elemento cumple un selector.
    pub fn matches(&self, node: NodeId, list: &SelectorList) -> bool {
        let host = self.style_host();
        let around = self.host_around(node, list).and_then(|node| ElementRef::new(&self.document, &host, node));
        let matcher = Matcher::new(self.is_quirky());
        ElementRef::new(&self.document, &host, node)
            .is_some_and(|element| matcher.matches_from(list, &element, Some(&element), around.as_ref()))
    }

    /// A quién señala `:host` en lo que se pregunta desde un nodo: al anfitrión de la sombra en la que está, o de la que es la raíz.
    fn host_around(&self, node: NodeId, list: &SelectorList) -> Option<NodeId> {
        if !list.has_host() {
            return None;
        }
        self.document.host(node).or_else(|| self.document.host(self.document.containing_shadow_root(node)?))
    }

    /// El más cercano de los que contienen a un elemento, contándolo a él, que cumple un selector.
    pub fn closest(&self, node: NodeId, list: &SelectorList) -> Option<NodeId> {
        let host = self.style_host();
        let element = |node| ElementRef::new(&self.document, &host, node);
        let around = self.host_around(node, list).and_then(element);
        let finder = Finder::new(list, self.is_quirky(), element(node).as_ref(), around.as_ref());
        let fits = |node| element(node).is_some_and(|element| finder.finds(&element));
        self.document.inclusive_ancestors(node).find(|node| fits(*node))
    }

    /// Lo que dice `getComputedStyle` de una propiedad.
    pub fn resolved(&mut self, node: NodeId, pseudo: Option<&PseudoElement>, name: &str) -> String {
        if !self.document.is_connected(node) {
            return String::new();
        }
        let needs_layout =
            ["width", "height", "margin", "padding", "inset", "transform", "perspective", "grid-template"]
                .iter()
                .any(|start| name.starts_with(start))
                || matches!(name, "top" | "left" | "right" | "bottom" | "block-size" | "inline-size");
        if needs_layout {
            self.update_layout();
        } else {
            self.note_changes();
            self.update_styles();
        }
        let is_worn = needs_layout || self.may_be_worn(node, pseudo, name);
        if is_worn && !needs_layout {
            self.update_layout();
        }
        if is_worn && let Some((tree, own)) = self.anchored(node, pseudo) {
            return tree[own.id()].style.resolved_value(name, self.used_by(own.id(), node).as_ref());
        }
        let used = match pseudo {
            None if needs_layout => self.used_values(node),
            // `min-width: auto` significa algo en una caja flexible y en una rejilla. Para saber si está en una no hacen falta medidas.
            None if name.starts_with("min-") => {
                Some(UsedValues { is_item: self.is_item(node), ..UsedValues::default() })
            }
            _ => None,
        };
        let host = StyleHost {
            fonts: &self.fonts,
            containers: Some(&self.containers),
            fields: Some(&self.fields),
            states: Some(&self.states),
        };
        // Lo que un componente no enseña en ningún hueco no cuelga de nadie, y no tiene estilo.
        let mut line = std::iter::successors(Some(node), |node| self.document.flat_parent(*node));
        if self.styles.style(node).is_none() && line.all(|node| node != self.document.root()) {
            return String::new();
        }
        let style = self.styles.compute_for(&self.document, &host, node, pseudo);
        let value = style.map_or(String::new(), |style| style.resolved_value(name, used.as_ref()));
        let is_generated = matches!(pseudo, Some(PseudoElement::Before | PseudoElement::After));
        if is_generated && name == "content" && value == "normal" { "none".to_owned() } else { value }
    }

    /// Las medidas de la caja de un elemento, si tiene.
    fn used_values(&self, node: NodeId) -> Option<UsedValues> {
        self.used_by(self.view.as_ref()?.tree.box_of(node)?, node)
    }

    /// Las de una de sus cajas, o de la de uno de sus pseudoelementos.
    fn used_by(&self, id: BoxId, node: NodeId) -> Option<UsedValues> {
        let view = self.view.as_ref()?;
        let b = &view.tree[id];
        let sides = |s: faro_base::Sides<Lu>| s.map(Lu::to_f32);
        let border_box = b.border_box().size().to_f32();
        let is_inline = matches!(b.kind, BoxKind::Inline);
        let is_border = b.style.box_sizing() == &faro_css::values::BoxSizing::BorderBox;
        let size = if is_border { border_box } else { b.content_box().size().to_f32() };
        let far = || {
            let block = view.tree.containing_block(id)?;
            let own = Point::new(b.border_box().x, b.border_box().y);
            let outer = &view.tree[block];
            let at = view.tree.position_in(id, block);
            let area = outer.padding_box();
            let (left, top) = ((at.x + own.x - area.x).to_f32(), (at.y + own.y - area.y).to_f32());
            let margin = sides(b.margin);
            let mut inset = faro_base::Sides {
                top: top - margin.top,
                left: left - margin.left,
                right: area.width.to_f32() - left - border_box.width - margin.right,
                bottom: area.height.to_f32() - top - border_box.height - margin.bottom,
            };
            let [across, down] = view.tree.anchored_box(id).map_or([None; 2], |own| own.insets());
            // Lo que se da vale lo suyo, aunque con todo lo demás no quepa.
            let own = |side: &AutoOr<LengthOrPercentage>, base: Lu| Some(side.value()?.resolve(base.to_f32()));
            inset.top = own(b.style.top(), area.height).unwrap_or(inset.top);
            inset.right = own(b.style.right(), area.width).unwrap_or(inset.right);
            inset.bottom = own(b.style.bottom(), area.height).unwrap_or(inset.bottom);
            inset.left = own(b.style.left(), area.width).unwrap_or(inset.left);
            let px = |(a, b): (Lu, Lu)| (a.to_f32(), b.to_f32());
            (inset.left, inset.right) = across.map_or((inset.left, inset.right), px);
            (inset.top, inset.bottom) = down.map_or((inset.top, inset.bottom), px);
            Some(inset.map(Some))
        };
        let near = || Some(view.tree.insets_in_flow(id)?.map(|side| side.map(Lu::to_f32)));
        Some(UsedValues {
            size: (!is_inline).then_some(size),
            border_box,
            margin: sides(b.margin),
            padding: sides(b.padding),
            inset: if b.is_out_of_flow() { far() } else { near() },
            tracks: b.grid_tracks.as_ref().map(|lists| (lists.0.to_css(), lists.1.to_css())),
            is_item: self.is_item(node),
        })
    }

    /// Lo coloca una caja flexible o una rejilla. No hacen falta más que los estilos.
    fn is_item(&self, node: NodeId) -> bool {
        let is_placed = |own: &ComputedStyle| !own.display().is_none() && !own.position().is_out_of_flow();
        if !self.styles.style(node).is_some_and(|own| is_placed(own)) {
            return false;
        }
        let mut parents = std::iter::successors(self.document.flat_parent(node), |n| self.document.flat_parent(*n));
        let displays = |n: NodeId| self.styles.style(n).map(|style| *style.display());
        let display = parents.find_map(|n| displays(n).filter(|d| *d != Display::Contents));
        display.is_some_and(Display::is_flex_or_grid)
    }

    /// Las declaraciones de una regla. El camino acaba en ella y empieza por los `@import` que llevan hasta su hoja.
    pub fn rule_declarations(&self, owner: NodeId, path: &[RuleId]) -> Option<&DeclarationBlock> {
        let (rule, sheet) = path.split_last()?;
        self.sheets.sheet(owner, sheet)?.declarations(*rule)
    }

    /// Cambia las declaraciones de una regla.
    pub fn change_rule(
        &mut self,
        owner: NodeId,
        path: &[RuleId],
        change: impl FnOnce(&mut DeclarationBlock, &ParseContext) -> bool,
    ) {
        let Some((rule, sheet)) = path.split_last() else { return };
        let Some(sheet) = self.sheets.sheet_mut(owner, sheet) else { return };
        let cx = sheet.context().clone();
        if let Some(block) = sheet.declarations_mut(*rule) {
            change(block, &cx);
        }
    }

    /// Pone o quita un estado que no sale del documento.
    pub fn set_state(&mut self, node: NodeId, state: ElementState, on: bool) {
        let known = self.states.get(&node).copied().unwrap_or(ElementState::NONE);
        let new = if on { known | state } else { known.without(state) };
        if new == known {
            return;
        }
        if new == ElementState::NONE {
            self.states.remove(&node);
        } else {
            self.states.insert(node, new);
        }
        self.styles.note_state(&self.document, node, state);
        if state.intersects(ElementState::COLLAPSED) {
            // No lo nombra ninguna regla.
            self.styles.invalidate_node(&self.document, node);
        }
        self.stale = self.stale.max(Change::Paint);
    }

    /// Ha cambiado lo que hay en un campo.
    pub fn note_field(&mut self, node: NodeId) {
        use ElementState as S;
        let all = S::CHECKED | S::INDETERMINATE | S::PLACEHOLDER_SHOWN | S::VALID | S::INVALID;
        let all = all | S::IN_RANGE | S::OUT_OF_RANGE;
        self.styles.note_state(&self.document, node, all);
        self.relayout_contents(node);
    }

    /// Lo que mide por dentro la imagen de un elemento, su dirección y si ya se sabe cómo ha acabado.
    pub fn image_info(&self, node: NodeId) -> (Option<String>, NaturalSize, bool, bool) {
        let contents = self.contents();
        let Some(choice) = contents.choice(node) else { return (None, NaturalSize::default(), true, false) };
        let natural = self.images.natural(&choice.url, choice.density);
        let is_broken = self.images.is_broken(&choice.url);
        let is_done = is_broken || self.images.is_loaded(&choice.url);
        (Some(choice.url), natural, is_done, is_broken)
    }

    /// Mueve lo que lleva dentro una caja con desplazamiento. Devuelve si se ha movido.
    pub fn scroll_node(&mut self, node: NodeId, to: Point) -> bool {
        self.update_layout();
        let Some(view) = &self.view else { return false };
        let is_root = node == self.document.root();
        let id = if is_root { Some(view.tree.root()) } else { view.tree.scroll_box(&self.document, node) };
        let Some(id) = id else { return false };
        if id == view.tree.root() {
            return self.scroll_to(to);
        }
        let (min, max) = view.tree.scroll_range(id);
        let clamp = |v: f32, min: Lu, max: Lu| Lu::from_f32(v).max(min).min(max);
        let to = Point::new(clamp(to.x, min.x, max.x), clamp(to.y, min.y, max.y));
        self.put(node, on_pixel(to, self.scale))
    }

    /// Hay estilos sin poner al día, o reglas que aún no se han dado.
    fn awaits_styles(&self) -> bool {
        self.styles.is_dirty() || self.sheets.is_due()
    }

    fn update_styles(&mut self) {
        self.give_sheets();
        self.pass_on_motion();
        if !self.styles.is_dirty() {
            return;
        }
        let zooms = self.scrolled_zooms();
        self.restyle_all();
        self.keep_scrolls(zooms);
    }

    /// Lo que está desplazado y cuánto lo agranda `zoom`.
    fn scrolled_zooms(&self) -> Vec<(NodeId, f32)> {
        if self.scroll.is_empty() {
            return Vec::new();
        }
        let zoom = |node| self.styles.style(node).map_or(1.0, |style| style.effective_zoom());
        self.scroll.nodes().map(|node| (node, zoom(node))).collect()
    }

    /// Lo desplazado sigue en el mismo sitio de lo suyo aunque cambie `zoom`.
    fn keep_scrolls(&mut self, zooms: Vec<(NodeId, f32)>) {
        for (node, before) in zooms {
            let now = self.styles.style(node).map_or(before, |style| style.effective_zoom());
            if now != before {
                let at = self.scroll.get(node).to_f32();
                let grown = |side: f32| Lu::from_f32(side * now / before);
                self.scroll.set(node, on_pixel(Point::new(grown(at.x), grown(at.y)), self.scale));
            }
        }
    }

    fn restyle_all(&mut self) {
        loop {
            let damage = self.restyle();
            self.stale = self.stale.max(self.weigh(&damage));
            self.changes.note_styles(&damage);
            // Un color no pide letras; `font-family` recoloca.
            self.is_font_due |= damage.level > Change::Paint;
            if !std::mem::take(&mut self.is_font_due) {
                return;
            }
            let line = &mut self.line;
            let mut start = |url, purpose| line.start(url, purpose);
            if !self.web_fonts.request(&self.document, &self.fields, &self.styles, &self.fonts, &mut start) {
                return;
            }
            // Había una fuente instalada que no se estaba usando.
            self.styles.invalidate();
        }
    }

    fn run_layout(&mut self) {
        (self.stirs, self.layouts) = (self.stirs + 1, self.layouts + 1);
        self.forget_look();
        self.moorings.note_placed();
        let changes = std::mem::take(&mut self.changes);
        if self.run_partial_layout(&changes) {
            self.effects = None;
            self.stale = Change::Paint;
            self.request_images(false);
            return;
        }
        let size = self.styles.device().viewport;
        let viewport = Size::new(Lu::from_f32(size.width), Lu::from_f32(size.height));
        let mut memory = std::mem::take(&mut self.text_memory);
        let contents = self.contents();
        let mut tree = layout_again(&self.document, &self.styles, &contents, &self.fonts, viewport, &mut memory);
        tree.set_scale(self.scale);
        self.text_memory = memory;
        self.view = Some(View::new(tree));
        self.repaint.clear();
        self.effects = None;
        self.stale = Change::Paint;
        self.request_images(false);
    }

    /// Recoloca solo lo que ha cambiado. `false` si hay que hacerlo todo.
    fn run_partial_layout(&mut self, changes: &Changes) -> bool {
        let Some(mut view) = self.view.take() else { return false };
        let (mut memory, repaint) = (std::mem::take(&mut self.text_memory), std::mem::take(&mut self.repaint));
        let contents = self.contents();
        let (document, styles, fonts) = (&self.document, &self.styles, &self.fonts);
        let is_enough = layout_changes(&mut view.tree, changes, document, styles, &contents, fonts, &mut memory);
        if is_enough {
            // En el resto de la página solo puede haber cambiado algún color, o cómo se transforma algo. Lo que esté anclado a eso va detrás.
            let restyled = view.tree.refresh_styles(document, styles, &repaint);
            if restyled.is_turned && !view.tree.anchored().is_empty() {
                layout_anchored(&mut view.tree, document, styles, &contents, fonts, &mut memory);
            }
        }
        self.text_memory = memory;
        if !is_enough {
            return false;
        }
        #[cfg(debug_assertions)]
        self.check_layout(&view.tree);
        self.view = Some(View::new(view.tree));
        true
    }

    /// En las pruebas, recolocar una parte tiene que dar lo mismo que hacerlo todo.
    #[cfg(debug_assertions)]
    fn check_layout(&self, tree: &LayoutTree) {
        let size = self.styles.device().viewport;
        let viewport = Size::new(Lu::from_f32(size.width), Lu::from_f32(size.height));
        let memory = &mut TextMemory::new();
        let whole = layout_again(&self.document, &self.styles, &self.contents(), &self.fonts, viewport, memory);
        let differences = tree.differences(&whole);
        assert!(differences.is_empty(), "{}", differences[..differences.len().min(5)].join("\n"));
    }

    /// Lo que va encima de qué depende de propiedades que no mueven nada, como `z-index`: las cajas valen, pero con el estilo nuevo.
    fn refresh_stacking(&mut self) {
        let Some(view) = &mut self.view else { return };
        if !self.repaint.is_empty() {
            let restyled = view.restyle(&self.document, &self.styles, &std::mem::take(&mut self.repaint));
            self.stirs += u64::from(restyled.is_moved);
            if restyled.is_turned {
                self.moorings.note_turned();
            }
            self.forget_look();
        }
    }

    /// Mira si algún contenedor de consultas mide otra cosa. Si es así hay que repetir los estilos de lo que lleva dentro.
    fn note_containers(&mut self) -> bool {
        let Some(view) = &self.view else { return false };
        if !view.tree.has_query_boxes() && self.containers.is_empty() {
            return false;
        }
        let mut sizes = HashMap::default();
        for id in view.tree.ids() {
            let b = &view.tree[id];
            if *b.style.container_type() != ContainerType::default()
                && let faro_layout::Source::Element(node) = b.source
            {
                let content = b.content_box().to_f32();
                sizes.insert(node, Size::new(content.width, content.height));
            }
        }
        if sizes == self.containers {
            return false;
        }
        let before = std::mem::replace(&mut self.containers, sizes);
        for (node, size) in &self.containers {
            if before.get(node) != Some(size) {
                self.styles.invalidate_container(&self.document, *node);
            }
        }
        self.styles.is_dirty()
    }

    /// Los SVG y lo que se toma de ellos pueden haber cambiado.
    fn forget_drawings(&mut self) {
        self.vectors.clear();
        self.effects = None;
        self.stirs += 1;
        self.forget_look();
    }

    fn contents(&self) -> Contents<'_> {
        Contents {
            document: &self.document,
            device: self.styles.device(),
            images: &self.images,
            vectors: &self.vectors,
            effects: self.effects.as_ref(),
            choices: &self.choices,
            base: self.base(),
            fields: &self.fields,
            top_layer: &self.top_layer,
            states: &self.states,
            canvases: &self.canvases,
            core: self,
        }
    }

    /// Escribe lo que hay que dibujar, poniendo al día lo que haga falta.
    pub fn paint(&mut self) -> DisplayList {
        self.catch_up_to_paint();
        // Lo que se apunte ahora de las imágenes que se mueven es solo de las que se ven.
        let is_missing_something = self.has_changed() || self.images.is_moving();
        let list = self.write(paint).unwrap_or_else(DisplayList::empty);
        if let Some(rolled) = &mut self.rolled {
            rolled.note_paint(is_missing_something);
        }
        self.images.trim();
        list
    }

    /// Lo pone todo al día y se lo da a quien escribe. `None` si no hay nada que dibujar.
    fn write<T>(&mut self, write: impl FnOnce(&Scene<'_>) -> T) -> Option<T> {
        self.update_layout();
        self.follow_anchors();
        self.compile_vectors();
        self.images.begin_frame(std::mem::take(&mut self.is_passing));
        let contents = self.contents();
        let view = self.view.as_ref()?;
        #[cfg(debug_assertions)]
        view.check();
        let viewport = self.styles.device().viewport;
        let scroll = self.scroll.on_pixels(self.scale);
        let written = write(&Scene {
            document: &self.document,
            tree: &view.tree,
            stacking: view.stacking(),
            scroll: &scroll,
            source: &contents,
            fonts: &self.fonts,
            scale: self.scale,
            is_transparent: self.is_transparent,
            visible: Some(Rect::new(0.0, 0.0, viewport.width, viewport.height)),
            overview: Some(view.overview()),
        });
        self.request_images(false);
        let has_more = self.images.end_frame();
        (self.stale, self.is_shifted) = (if has_more { Change::Paint } else { Change::None }, false);
        self.settle_shifts();
        Some(written)
    }

    /// Mueve la ventana hasta una posición, sin salirse de la página. Devuelve si se ha movido.
    pub fn scroll_to(&mut self, to: Point) -> bool {
        self.update_layout();
        let Some(view) = &self.view else { return false };
        let (min, max) = view.tree.scroll_range(view.tree.root());
        let clamp = |v: f32, min: Lu, max: Lu| Lu::from_f32(v).max(min).min(max);
        let to = Point::new(clamp(to.x, min.x, max.x), clamp(to.y, min.y, max.y));
        self.put(self.document.root(), on_pixel(to, self.scale))
    }

    /// Dónde está la ventana dentro de la página.
    pub fn scroll_position(&self) -> Point {
        self.scroll.get(self.document.root()).to_f32()
    }

    /// Lo que mide la página entera.
    pub fn page_size(&mut self) -> Size {
        self.update_layout();
        self.view.as_ref().map_or(Size::default(), |view| view.tree[view.tree.root()].scrollable.size().to_f32())
    }
}
