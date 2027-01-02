//! Quien reúne todo lo que hace falta para dar estilo a un elemento.

use faro_base::hash::HashMap;
use std::cell::Cell;
use std::sync::{Arc, LazyLock};

use faro_base::Size;

use super::adjust::{Wearer, adjust};
use super::apply::{Registry, Surroundings, compute, compute_block};
use super::collect::{Matched, Origin, Search, Source};
use super::highlight::Highlight;
use super::pseudo::accepted;
use super::rules::{Contents, Drawer, Keyframe, Reach, RuleData, RuleSet, SheetSource};
use super::sharing::{Hit, Lineage, Sharing, StyleKey};
use super::zoom::{is_figure, outer_zoom};
use crate::animate::AnimatedValues;
use crate::conditions::{Container, Device, StyleFeature};
use crate::context::{ComputeContext, Dependencies, FontBasis, FontMetrics, ParseContext};
use crate::declarations::DeclarationBlock;
use crate::properties::{ComputedStyle, LonghandSet};
use crate::selectors::{AncestorFilter, Change, Effect, Element, Matcher, Names, Place, PseudoElement, SelectorList};
use crate::stylesheet::Stylesheet;
use crate::values::Content;
use crate::variables::{Environment, RegisteredProperty, hypothetical_value};

/// La relación de un elemento con un árbol de reglas, que decide cuáles de ellas le pueden tocar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Relation {
    /// El elemento está en ese árbol.
    Contains,
    /// Es el árbol de sombra del elemento: le tocan las reglas de `:host`.
    Hosted,
    /// El elemento se enseña en un hueco de ese árbol: `::slotted()`.
    Slots,
    /// Es el árbol en el que está el anfitrión del árbol del elemento: `::part()`. También el del anfitrión de ese, y así hasta el
    /// documento, porque un componente puede ofrecer las piezas de otro que lleva dentro (`exportparts`).
    Encloses,
}

/// Un árbol cuyas reglas pueden tocarle a un elemento.
#[derive(Debug, Clone, Copy)]
pub struct Tree<'a> {
    /// Sus reglas.
    pub rules: &'a RuleSet,
    /// Qué tiene que ver con el elemento.
    pub relation: Relation,
    /// Anfitrión del árbol, si es de sombra, por su [`Element::key`].
    pub host: Option<usize>,
}

/// Los estilos de los que sale otro. Son los mismos que van en la [petición](StyleRequest), con su cuenta de dueños.
#[derive(Debug, Clone, Copy)]
pub struct Kin<'a> {
    /// Del que se hereda. En un pseudoelemento, el del elemento.
    pub parent: &'a Arc<ComputedStyle>,
    /// El del antepasado más cercano que genera una caja.
    pub container_box: &'a Arc<ComputedStyle>,
    /// El de la raíz.
    pub root: Option<&'a Arc<ComputedStyle>>,
    /// El de `<body>`.
    pub body: Option<&'a Arc<ComputedStyle>>,
}

/// Todo lo que rodea al elemento cuyo estilo se pide.
///
/// ```
/// use faro_css::{AncestorFilter, Device, FontMetrics, Matcher, Relation, RuleSet, StyleRequest, Stylist, Tree};
/// # use faro_base::Size;
/// # fn pide<E: faro_css::Element>(element: &E, rules: &RuleSet, stylist: &Stylist, matcher: &Matcher) {
/// let trees = [Tree { rules, relation: Relation::Contains, host: None }];
/// let metrics = |style: &faro_css::ComputedStyle| FontMetrics::fallback(style.font_size().px);
/// let request = StyleRequest::new(element, &trees, matcher, &metrics);
/// let style = stylist.style(&request);
/// # }
/// ```
pub struct StyleRequest<'a, E> {
    /// El elemento.
    pub element: &'a E,
    /// Árboles con reglas que le puedan tocar, de fuera adentro. Sin sombras, solo el documento.
    pub trees: &'a [Tree<'a>],
    /// Compara selectores. Conviene usar el mismo para todo el documento, porque recuerda.
    pub matcher: &'a Matcher,
    /// Medidas de la fuente que le corresponde a un estilo. Solo se piden si alguna unidad las necesita.
    pub metrics: &'a dyn Fn(&ComputedStyle) -> FontMetrics,
    /// Estilo del padre del que se hereda; `None` si no lo tiene. Cuenta el padre que se ve: lo que se enseña en un hueco de un componente
    /// hereda de ese hueco, y lo que hay detrás del `<summary>` de un `<details>`, de su `::details-content`, que es la caja que lo esconde.
    pub parent: Option<&'a ComputedStyle>,
    /// Estilo del antepasado más cercano que genera una caja: se salta los `display: contents`. Si no se da, el del padre.
    pub container_box: Option<&'a ComputedStyle>,
    /// Estilo del elemento raíz; `None` si es este.
    pub root: Option<&'a ComputedStyle>,
    /// Estilo de `<body>`, del que toman el color las tablas en modo de compatibilidad.
    pub body: Option<&'a ComputedStyle>,
    /// Resumen de los antepasados del elemento.
    pub filter: &'a AncestorFilter,
    /// Su atributo `style`.
    pub inline: Option<&'a DeclarationBlock>,
    /// Sus atributos que son estilo, como `bgcolor` o `width`. En la raíz, también lo que pida un `<meta name="color-scheme">`.
    pub hints: Option<&'a DeclarationBlock>,
    /// Lo que le imponen las animaciones en este momento.
    pub animations: &'a AnimatedValues,
    /// Lo que le imponen las transiciones.
    pub transitions: &'a AnimatedValues,
    /// Contenedores de consultas en los que está, del más cercano al más lejano. Para un pseudoelemento, el primero puede ser el
    /// propio elemento.
    pub query_containers: &'a [Container<'a>],
    /// Lo que se recuerda de otros elementos, si se quiere aprovechar. Solo para los del propio documento, y no los de un árbol de sombra.
    pub sharing: Option<(&'a Sharing, Lineage)>,
    /// Incluye las reglas de `@starting-style`: se pide para saber de dónde parte la transición de un elemento que acaba de aparecer.
    pub starting: bool,
}

// Son todo referencias: se copia aunque el elemento no se pueda copiar.
impl<E> Clone for StyleRequest<'_, E> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<E> Copy for StyleRequest<'_, E> {}

impl<'a, E: Element> StyleRequest<'a, E> {
    /// Lo imprescindible; lo demás está vacío y se puede rellenar.
    pub fn new(
        element: &'a E,
        trees: &'a [Tree<'a>],
        matcher: &'a Matcher,
        metrics: &'a dyn Fn(&ComputedStyle) -> FontMetrics,
    ) -> StyleRequest<'a, E> {
        // Deja pasar todos los selectores: sin conocer a los antepasados no se puede descartar ninguno.
        static UNKNOWN: AncestorFilter = AncestorFilter::FULL;
        static NOTHING: AnimatedValues = AnimatedValues::new();
        StyleRequest {
            element,
            trees,
            matcher,
            metrics,
            parent: None,
            container_box: None,
            root: None,
            body: None,
            filter: &UNKNOWN,
            inline: None,
            hints: None,
            animations: &NOTHING,
            transitions: &NOTHING,
            query_containers: &[],
            sharing: None,
            starting: false,
        }
    }
}

/// Lo que ha salido de buscar reglas.
#[derive(Default)]
pub(super) struct Matching<'a> {
    pub blocks: Vec<Matched<'a>>,
    /// Alguna regla está en un `@container`, se cumpla o no.
    in_containers: bool,
}

impl Matching<'_> {
    /// De qué depende que hayan salido esos bloques y no otros.
    pub fn dependencies(&self) -> Dependencies {
        if self.in_containers { Dependencies::CONTAINER } else { Dependencies::default() }
    }
}

/// Da estilo a los elementos de un documento.
///
/// Guarda lo que es igual para todos: el dispositivo, la hoja del navegador, la de la persona que navega y las variables registradas.
/// Las reglas de la página van aparte, en un [`RuleSet`] por árbol.
#[derive(Debug)]
pub struct Stylist {
    device: Device,
    quirks: bool,
    user_agent: RuleSet,
    user: Option<RuleSet>,
    registry: Registry,
}

/// La hoja del navegador y la que se le añade en modo de compatibilidad.
static USER_AGENT: LazyLock<[Stylesheet; 2]> = LazyLock::new(|| {
    let cx = ParseContext { user_agent: true, ..ParseContext::default() };
    [include_str!("../ua.css"), include_str!("../quirks.css")].map(|text| Stylesheet::parse(text, &cx))
});

fn user_agent_rules(device: &Device, quirks: bool) -> RuleSet {
    let sheets: Vec<SheetSource<'_>> = USER_AGENT
        .iter()
        .take(if quirks { 2 } else { 1 })
        .map(|sheet| SheetSource { sheet, media: None, owner: None })
        .collect();
    RuleSet::new(&sheets, device)
}

impl Stylist {
    /// Uno para un documento. `quirks` es el modo de compatibilidad.
    pub fn new(device: Device, quirks: bool) -> Stylist {
        let user_agent = user_agent_rules(&device, quirks);
        Stylist { device, quirks, user_agent, user: None, registry: HashMap::default() }
    }

    /// Dónde se enseña el documento.
    pub fn device(&self) -> &Device {
        &self.device
    }

    /// Verdadero en modo de compatibilidad.
    pub fn quirks(&self) -> bool {
        self.quirks
    }

    /// Pone o quita el modo de compatibilidad, que no se sabe hasta que se ha empezado a leer la página.
    pub fn set_quirks(&mut self, quirks: bool) {
        if self.quirks != quirks {
            self.quirks = quirks;
            self.user_agent = user_agent_rules(&self.device, quirks);
        }
    }

    /// Cambia el dispositivo. Los [`RuleSet`] de la página hay que mirarlos aparte con [`RuleSet::is_current`]; los estilos ya
    /// calculados que dependen de la ventana lo dicen en [`ComputedStyle::dependencies`].
    pub fn set_device(&mut self, device: Device) {
        self.device = device;
        if !self.user_agent.is_current(&self.device) {
            self.user_agent = user_agent_rules(&self.device, self.quirks);
        }
    }

    /// Pone las reglas de la persona que navega.
    pub fn set_user_rules(&mut self, rules: RuleSet) {
        self.user = Some(rules);
    }

    /// Fija las variables registradas, que son las de los `@property` del documento ([`RuleSet::registered_properties`]) y las de
    /// `CSS.registerProperty()`. Entre dos con el mismo nombre vale la última.
    pub fn set_registered_properties<'p>(&mut self, properties: impl IntoIterator<Item = &'p RegisteredProperty>) {
        self.registry = properties.into_iter().map(|property| (property.name.clone(), property.clone())).collect();
    }

    /// La variable registrada con ese nombre.
    pub fn registered_property(&self, name: &str) -> Option<&RegisteredProperty> {
        self.registry.get(name)
    }

    /// Las reglas de la hoja del navegador.
    pub fn user_agent(&self) -> &RuleSet {
        &self.user_agent
    }

    /// A quién puede cambiar de estilo un cambio en un elemento, contando las reglas de esos árboles y las del navegador.
    pub fn effect_of<'t>(&'t self, change: Change<'_>, trees: impl IntoIterator<Item = &'t RuleSet>) -> Effect {
        let mut out = Effect::default();
        self.all_rules(trees).for_each(|rules| out |= rules.effect_of(change));
        out
    }

    /// Las reglas que se le aplican a un documento: las de sus hojas, y las del navegador y las del usuario.
    fn all_rules<'t>(&'t self, trees: impl IntoIterator<Item = &'t RuleSet>) -> impl Iterator<Item = &'t RuleSet> {
        std::iter::once(&self.user_agent).chain(&self.user).chain(trees)
    }

    /// Lo mismo cuando lo que cambia son los hermanos de un elemento, o sus hijos: `place` es dónde está él y `seen`, cómo se llama.
    pub fn effect_on<'t>(
        &'t self,
        place: Place,
        seen: &Names<'_>,
        trees: impl IntoIterator<Item = &'t RuleSet>,
    ) -> Effect {
        let mut out = Effect::default();
        self.all_rules(trees).for_each(|rules| out |= rules.effect_on(place, seen));
        out
    }

    /// Alguna regla mira eso.
    pub fn looks_at<'t>(&'t self, place: Place, trees: impl IntoIterator<Item = &'t RuleSet>) -> bool {
        self.all_rules(trees).any(|rules| rules.looks_at(place))
    }

    /// Lo mismo cuando lo que cambia es la respuesta de un `:has()`.
    pub fn effect_of_answer<'t>(&'t self, list: &SelectorList, trees: impl IntoIterator<Item = &'t RuleSet>) -> Effect {
        let mut out = Effect::default();
        self.all_rules(trees).for_each(|rules| out |= rules.effect_of_answer(list));
        out
    }

    /// El estilo de un elemento.
    pub fn style<E: Element>(&self, request: &StyleRequest<'_, E>) -> ComputedStyle {
        let parent = request.parent.unwrap_or_else(|| ComputedStyle::initial());
        let container_box = request.container_box.unwrap_or(parent);
        let wearer = Wearer::of(request.element);
        self.finish(request, &self.matching(request, None), parent, container_box, &wearer, None)
    }

    /// El estilo de un pseudoelemento del elemento. `None` si no se muestra: porque ninguna regla habla de él o, en `::before` y
    /// `::after`, porque no tiene contenido.
    ///
    /// `parent` es el estilo del que hereda, y casi siempre es el del propio elemento. Pero la primera línea y la primera letra se meten
    /// donde caiga el texto (CSS Pseudo-Elements 4 §2.3). En `<div><p>Hola <b>a todos`:
    ///
    /// - `div::first-line` hereda de `p`, que es donde está esa línea, y `p::first-line` hereda de `div::first-line`;
    /// - la primera letra hereda de la primera línea;
    /// - lo que hay de `<b>` en esa línea también, así que tiene ahí otro estilo: el que da [`style`](Self::style) con la primera línea
    ///   como [`parent`](StyleRequest::parent).
    ///
    /// En un [resaltado del texto](PseudoElement::is_highlight) solo cuenta lo que se dice de este elemento. Lo que toma del resaltado de
    /// su padre lo añade [`highlight`](Self::highlight).
    pub fn pseudo_style<E: Element>(
        &self,
        request: &StyleRequest<'_, E>,
        parent: &ComputedStyle,
        pseudo: &PseudoElement,
    ) -> Option<ComputedStyle> {
        if pseudo.is_highlight() {
            return self.highlight(request, parent, None, pseudo).map(Highlight::into_style);
        }
        let matching = match self.matching_pseudo(request, pseudo) {
            None if *pseudo == PseudoElement::Marker => Matching::default(),
            matching => matching?,
        };
        self.shown(request, &matching, parent, pseudo)
    }

    /// El estilo de un pseudoelemento con esas reglas, si se muestra.
    fn shown<E: Element>(
        &self,
        request: &StyleRequest<'_, E>,
        matching: &Matching<'_>,
        parent: &ComputedStyle,
        pseudo: &PseudoElement,
    ) -> Option<ComputedStyle> {
        let style = self.finish(request, matching, parent, parent, &Wearer::of_pseudo(pseudo), accepted(pseudo));
        let generated = matches!(pseudo, PseudoElement::Before | PseudoElement::After);
        (!generated || *style.content() != Content::None).then_some(style)
    }

    /// El estilo que tiene un pseudoelemento aunque no se muestre, que es lo que contesta `getComputedStyle(elemento, "::before")`.
    pub fn computed_pseudo_style<E: Element>(
        &self,
        request: &StyleRequest<'_, E>,
        parent: &ComputedStyle,
        pseudo: &PseudoElement,
    ) -> ComputedStyle {
        let matching = self.matching(request, Some(pseudo));
        let accepted = accepted(pseudo);
        if let Some(accepted) = accepted.filter(|_| pseudo.is_highlight()) {
            return self.computed_highlight(request, parent, None, accepted, Some(&matching)).into_style();
        }
        self.finish(request, &matching, parent, parent, &Wearer::of_pseudo(pseudo), accepted)
    }

    /// Verdadero si alguna regla `!important` fija una de esas propiedades: entonces las animaciones no la mueven.
    pub fn insists_on<E: Element>(
        &self,
        request: &StyleRequest<'_, E>,
        pseudo: Option<&PseudoElement>,
        names: &[&str],
    ) -> bool {
        let matching = self.matching(request, pseudo);
        let mut blocks = matching.blocks.iter().filter(|block| block.contents.has(Contents::IMPORTANT));
        blocks.any(|block| names.iter().any(|name| block.declarations.is_important(name)))
    }

    /// Los bloques que valen para uno de los pseudoelementos del elemento, o `None` si no hay ninguno.
    pub(super) fn matching_pseudo<'r, E: Element>(
        &'r self,
        request: &StyleRequest<'r, E>,
        pseudo: &PseudoElement,
    ) -> Option<Matching<'r>> {
        let matching = self.styles_pseudo(request, pseudo).then(|| self.matching(request, Some(pseudo)));
        matching.filter(|matching| !matching.blocks.is_empty())
    }

    /// Verdadero si alguna de las reglas que le pueden tocar al elemento es para ese pseudoelemento.
    fn styles_pseudo<E>(&self, request: &StyleRequest<'_, E>, pseudo: &PseudoElement) -> bool {
        let trees = request.trees.iter().map(|tree| tree.rules);
        let mut rules = std::iter::once(&self.user_agent).chain(&self.user).chain(trees);
        rules.any(|rules| rules.styles_pseudo(pseudo))
    }

    /// Prepara la memoria para un recorrido del documento, que tiene estas reglas. Verdadero si ha tenido que empezar de cero: los [linajes](Lineage)
    /// que se hubieran guardado ya no valen.
    pub fn begin(&self, sharing: &Sharing, rules: Option<&RuleSet>) -> bool {
        let all: Vec<&RuleSet> = std::iter::once(&self.user_agent).chain(&self.user).chain(rules).collect();
        sharing.begin(&all, self.quirks)
    }

    /// Lo mismo que [`style`](Self::style) o que [`pseudo_style`](Self::pseudo_style), pero si algún otro elemento tiene que salir igual se
    /// aprovecha el suyo. `old` es el estilo que tenía hasta ahora.
    pub fn shared_style<E: Element>(
        &self,
        request: &StyleRequest<'_, E>,
        kin: Kin<'_>,
        pseudo: Option<&PseudoElement>,
        old: Option<&ComputedStyle>,
    ) -> Option<Arc<ComputedStyle>> {
        let Kin { parent, container_box, root, body } = kin;
        let finished = |mut style: ComputedStyle| {
            if let Some(old) = old {
                style.reuse_variables(old);
            }
            Arc::new(style)
        };
        let plainly = || match pseudo {
            None => Some(finished(self.style(request))),
            Some(pseudo) => self.pseudo_style(request, parent, pseudo).map(finished),
        };
        let has_own = pseudo.is_none() && (request.inline.is_some() || request.hints.is_some());
        let is_moving = !request.animations.is_empty() || !request.transitions.is_empty();
        let is_odd = pseudo.is_some_and(PseudoElement::is_highlight) || request.element.is_root();
        let Some((sharing, _)) = request.sharing.filter(|_| !has_own && !is_moving && !is_odd) else {
            return plainly();
        };
        // De la mayoría de los pseudoelementos no habla nadie. Solo la viñeta de una lista existe sin que la pidan.
        let is_uncalled = pseudo.is_some_and(|pseudo| *pseudo != PseudoElement::Marker);
        if is_uncalled && pseudo.is_some_and(|pseudo| !self.styles_pseudo(request, pseudo)) {
            return None;
        }
        let Some((hits, in_containers)) = self.shared_matching(request, pseudo) else { return plainly() };
        if is_uncalled && sharing.hits(hits).is_empty() {
            return None;
        }
        let wearer = match pseudo {
            None => Wearer::of(request.element),
            Some(pseudo) => Wearer::of_pseudo(pseudo),
        };
        let build = || {
            let matching = self.shared_blocks(request, sharing, pseudo, hits, in_containers);
            let style = match pseudo {
                None => Some(self.finish(request, &matching, parent, container_box, &wearer, None)),
                Some(pseudo) => self.shown(request, &matching, parent, pseudo),
            };
            style.map(finished)
        };
        if in_containers {
            // Depende de lo que mida el contenedor, que no está en la clave.
            return build();
        }
        let (control, [on_top, is_wrapped, is_collapsed]) = wearer.traits();
        let key = StyleKey {
            hits,
            heritage: sharing.heritage(hits, pseudo, [parent, container_box]),
            pseudo: pseudo.cloned(),
            tag: sharing.signature(request.element, request.matcher).tag,
            control,
            traits: [on_top, is_wrapped, is_collapsed, is_figure(request.element)],
        };
        let around = [root, body];
        if let Some(known) = sharing.style(&key, around) {
            debug_assert!(
                match (&known, StyleRequest { sharing: None, ..*request }) {
                    (None, plain) => pseudo.is_some_and(|pseudo| self.pseudo_style(&plain, parent, pseudo).is_none()),
                    (Some(known), plain) => match pseudo {
                        None => known.is_identical(&self.style(&plain)),
                        Some(pseudo) =>
                            self.pseudo_style(&plain, parent, pseudo).is_some_and(|style| known.is_identical(&style)),
                    },
                },
                "<{}> no es como el que se le parecía",
                request.element.local_name()
            );
            return known;
        }
        let style = build();
        let dependencies = style.as_ref().map_or(Dependencies::default(), |style| style.dependencies());
        sharing.keep(key, around, [parent, container_box], style.clone(), dependencies);
        style
    }

    /// El número de la lista de reglas que valen para el elemento, buscando solo las que no se sepan ya, y si alguna está en un `@container`.
    /// `None` si no se puede aprovechar nada.
    fn shared_matching<E: Element>(
        &self,
        request: &StyleRequest<'_, E>,
        pseudo: Option<&PseudoElement>,
    ) -> Option<(u32, bool)> {
        let (sharing, lineage) = request.sharing?;
        let author = match request.trees {
            [] => None,
            [tree] if tree.relation == Relation::Contains && tree.host.is_none() => Some(tree.rules),
            _ => return None,
        };
        if request.starting {
            return None;
        }
        let sources =
            [(Some(&self.user_agent), Origin::UserAgent), (self.user.as_ref(), Origin::User), (author, Origin::Author)];
        let in_containers = Cell::new(false);
        let containers = |rule: &RuleData| {
            in_containers.set(true);
            self.container_rules_hold(request, rule)
        };
        let search = self.search(request, pseudo, &containers);
        let look = |drawer: Drawer, out: &mut Vec<Hit>| {
            for (i, (rules, origin)) in (0..).zip(sources) {
                let Some(rules) = rules else { continue };
                let source = Source { rules, origin, tree: 0, reach: Reach::Inside, host: None };
                search.collect(&source, &[drawer], |rule, matched| {
                    out.push(Hit { priority: matched.priority, source: i, rule });
                });
            }
        };
        let own = sharing.signature(request.element, request.matcher).own;
        let plain = sharing.found(lineage, own, pseudo).unwrap_or_else(|| {
            let mut hits = Vec::new();
            look(Drawer::Plain, &mut hits);
            let number = sharing.number(hits);
            sharing.learn(lineage, own, pseudo, number);
            number
        });
        let mut special = Vec::new();
        look(Drawer::Special, &mut special);
        let number = if special.is_empty() {
            plain
        } else {
            special.extend_from_slice(&sharing.hits(plain));
            sharing.number(special)
        };
        Some((number, in_containers.get()))
    }

    /// Los bloques de una lista de reglas y los del propio elemento.
    fn shared_blocks<'r, E: Element>(
        &'r self,
        request: &StyleRequest<'r, E>,
        sharing: &Sharing,
        pseudo: Option<&PseudoElement>,
        number: u32,
        in_containers: bool,
    ) -> Matching<'r> {
        let author = request.trees.first().map(|tree| tree.rules);
        let block = |hit: &Hit| {
            let rules = [Some(&self.user_agent), self.user.as_ref(), author][usize::from(hit.source)];
            let rule = &rules.expect("la regla salió de ahí").rules[hit.rule as usize];
            Matched { declarations: &rule.declarations, contents: rule.contents, priority: hit.priority }
        };
        let mut blocks: Vec<Matched<'r>> = sharing.hits(number).iter().map(block).collect();
        blocks.extend(attached(request, pseudo, 0));
        Matching { blocks, in_containers }
    }

    fn search<'s, E: Element>(
        &self,
        request: &StyleRequest<'s, E>,
        pseudo: Option<&'s PseudoElement>,
        containers: &'s dyn Fn(&RuleData) -> bool,
    ) -> Search<'s, E> {
        Search { element: request.element, pseudo, matcher: request.matcher, filter: request.filter, containers }
    }

    /// Los bloques que valen para el elemento, o para uno de sus pseudoelementos.
    pub(super) fn matching<'r, E: Element>(
        &'r self,
        request: &StyleRequest<'r, E>,
        pseudo: Option<&PseudoElement>,
    ) -> Matching<'r> {
        if let Some((sharing, _)) = request.sharing
            && let Some((number, in_containers)) = self.shared_matching(request, pseudo)
        {
            return self.shared_blocks(request, sharing, pseudo, number, in_containers);
        }
        let in_containers = Cell::new(false);
        let containers = |rule: &RuleData| {
            in_containers.set(true);
            self.container_rules_hold(request, rule)
        };
        let search = self.search(request, pseudo, &containers);
        let drawers: &[Drawer] = if request.starting { &Drawer::ALL } else { &Drawer::USUAL };
        let mut matched = Vec::with_capacity(32);
        let own_tree = self.each_source(request, |source| {
            search.collect(source, drawers, |_, block| matched.push(block));
        });
        matched.extend(attached(request, pseudo, own_tree));
        Matching { blocks: matched, in_containers: in_containers.get() }
    }

    /// Verdadero si alguna regla de un `@starting-style` vale para el elemento, o para uno de sus pseudoelementos. Si no, el estilo del que parte es el
    /// que tiene.
    pub fn has_starting_style<E: Element>(
        &self,
        request: &StyleRequest<'_, E>,
        pseudo: Option<&PseudoElement>,
    ) -> bool {
        let containers = |rule: &RuleData| self.container_rules_hold(request, rule);
        let search = self.search(request, pseudo, &containers);
        let mut found = false;
        self.each_source(request, |source| {
            if source.rules.has_starting_styles() && !found {
                search.collect(source, &[Drawer::Starting], |_, _| found = true);
            }
        });
        found
    }

    /// Da todos los conjuntos de reglas que le pueden tocar al elemento, cada uno con su sitio en la cascada. Devuelve cuál es el árbol en el que está él.
    fn each_source<'r, E>(&'r self, request: &StyleRequest<'r, E>, mut collect: impl FnMut(&Source<'r>)) -> usize {
        for (rules, origin) in [(Some(&self.user_agent), Origin::UserAgent), (self.user.as_ref(), Origin::User)] {
            if let Some(rules) = rules {
                collect(&Source { rules, origin, tree: 0, reach: Reach::Inside, host: None });
            }
        }
        let mut own_tree = 0;
        for (i, tree) in request.trees.iter().enumerate() {
            let reach = match tree.relation {
                Relation::Contains => Reach::Inside,
                Relation::Hosted => Reach::Host,
                Relation::Slots => Reach::Slotted,
                Relation::Encloses => Reach::Part,
            };
            if tree.relation == Relation::Contains {
                own_tree = i;
            }
            let source = Source { rules: tree.rules, origin: Origin::Author, tree: i, reach, host: tree.host };
            collect(&source);
            // Un componente también puede llamar a sus propias piezas: `:host::part(titulo)`.
            if tree.relation == Relation::Contains && tree.host.is_some() {
                collect(&Source { reach: Reach::Part, ..source });
            }
        }
        own_tree
    }

    fn finish<E: Element>(
        &self,
        request: &StyleRequest<'_, E>,
        matching: &Matching<'_>,
        parent: &ComputedStyle,
        container_box: &ComputedStyle,
        wearer: &Wearer<'_>,
        accepted: Option<&LonghandSet>,
    ) -> ComputedStyle {
        let mut style = self.with_surroundings(request, parent, accepted, |around| {
            compute(&matching.blocks, request.animations, request.transitions, around)
        });
        style.dependencies = style.dependencies.union(matching.dependencies());
        adjust(&mut style, container_box, wearer);
        style.settle_anchors(parent);
        let zoom = outer_zoom(request.element, parent).map_or(1.0, |outer| outer * style.zoom());
        style.magnified_by(zoom, parent, &self.device)
    }

    pub(super) fn with_surroundings<E: Element, T>(
        &self,
        request: &StyleRequest<'_, E>,
        parent: &ComputedStyle,
        accepted: Option<&LonghandSet>,
        f: impl FnOnce(&Surroundings<'_>) -> T,
    ) -> T {
        // Contar hermanos es caro en listas largas: solo se hace si alguien pregunta.
        let siblings = || request.matcher.position(request.element);
        let attribute = |name: &str| request.element.attribute(name).map(str::to_owned);
        f(&Surroundings {
            parent: parent.natural(),
            outer_zoom: outer_zoom(request.element, parent).unwrap_or(1.0),
            highlight: None,
            root: request.root.map(ComputedStyle::natural),
            body: request.body.map(ComputedStyle::natural),
            device: &self.device,
            quirks: self.quirks,
            container: container_size(request.query_containers, self.device.viewport),
            registry: &self.registry,
            accepted,
            siblings: &siblings,
            attribute: &attribute,
            metrics: request.metrics,
        })
    }

    /// Lo que vale un elemento en un fotograma: las propiedades que el fotograma toca y el estilo que tendría con ellas. `base` es su
    /// estilo sin animaciones.
    pub fn keyframe_style<E: Element>(
        &self,
        request: &StyleRequest<'_, E>,
        base: &ComputedStyle,
        keyframe: &Keyframe,
    ) -> (LonghandSet, ComputedStyle) {
        self.block_style(request, base, &keyframe.declarations)
    }

    /// Unas declaraciones sueltas encima del estilo de un elemento: las propiedades que tocan y lo que resulta.
    pub(super) fn block_style<E: Element>(
        &self,
        request: &StyleRequest<'_, E>,
        base: &ComputedStyle,
        declarations: &DeclarationBlock,
    ) -> (LonghandSet, ComputedStyle) {
        let parent = request.parent.unwrap_or_else(|| ComputedStyle::initial());
        let (touched, style) =
            self.with_surroundings(request, parent, None, |around| compute_block(declarations, base.natural(), around));
        (touched, style.magnified_like(base, &self.device))
    }

    /// Verdadero si se cumplen todos los `@container` en los que está una regla.
    fn container_rules_hold<E: Element>(&self, request: &StyleRequest<'_, E>, rule: &RuleData) -> bool {
        let mut chain = rule.containers.as_deref();
        while let Some(link) = chain {
            let holds = link.rule.conditions.iter().any(|condition| {
                let Some(place) = condition.select(request.query_containers) else { return false };
                let (container, outer) = (&request.query_containers[place], &request.query_containers[place + 1..]);
                self.with_container(request, container, outer, |cx| {
                    let style = &mut |feature: &StyleFeature| self.style_feature_holds(feature, container, outer, cx);
                    condition.matches(container, cx, style)
                })
            });
            if !holds {
                return false;
            }
            chain = link.outer.as_deref();
        }
        true
    }

    /// Verdadero si se cumple una pregunta de `style()` sobre las variables de un contenedor. `outer` son los que tiene por encima,
    /// empezando por su padre.
    fn style_feature_holds(
        &self,
        feature: &StyleFeature,
        container: &Container<'_>,
        outer: &[Container<'_>],
        cx: &ComputeContext<'_>,
    ) -> bool {
        let environment = Environment {
            registry: &self.registry,
            device: &self.device,
            attribute: &|_| None,
            copied: &std::cell::Cell::default(),
        };
        let variables = container.style.variables();
        let own = environment.variable(&feature.name, variables);
        let Some(wanted) = &feature.value else { return own.is_some() };
        let parent = outer.first().map(|parent| parent.style.variables());
        own == hypothetical_value((&feature.name, wanted), variables, parent, &environment, cx).as_deref()
    }

    /// Contexto en el que se leen las longitudes de una consulta: el del propio contenedor. `outer` son los que tiene por encima.
    fn with_container<E: Element, T>(
        &self,
        request: &StyleRequest<'_, E>,
        container: &Container<'_>,
        outer: &[Container<'_>],
        f: impl FnOnce(&ComputeContext<'_>) -> T,
    ) -> T {
        let style = container.style.natural();
        let root = request.root.map_or(style, ComputedStyle::natural);
        let (load, load_root) = (|| (request.metrics)(style), || (request.metrics)(root));
        let basis = |style: &ComputedStyle| (style.font_size().px, style.line_height().to_px(style.font_size().px));
        let ((size, line), (root_size, root_line)) = (basis(style), basis(root));
        f(&ComputeContext {
            parent: style,
            is_root: false,
            body_color: *root.color(),
            monospace: false,
            quirks: self.quirks,
            font: FontBasis::new(size, line, &load),
            root_font: &FontBasis::new(root_size, root_line, &load_root),
            viewport: self.device.viewport,
            container: container_size(outer, self.device.viewport),
            vertical: style.axes().vertical,
            device_pixel_ratio: self.device.device_pixel_ratio,
            dark: self.device.dark,
            siblings: &|| (1, 1),
            dependencies: &std::cell::Cell::default(),
        })
    }
}

/// Medidas del contenedor más cercano en cada eje, o las de la ventana.
/// Los bloques del propio elemento, que no son de sus pseudoelementos.
fn attached<'r, E>(
    request: &StyleRequest<'r, E>,
    pseudo: Option<&PseudoElement>,
    tree: usize,
) -> impl Iterator<Item = Matched<'r>> {
    let hints = request.hints.map(|block| Matched::attached(block, Origin::Hint, tree));
    let inline = request.inline.map(|block| Matched::attached(block, Origin::Author, tree));
    hints.into_iter().chain(inline).filter(move |_| pseudo.is_none())
}

fn container_size(containers: &[Container<'_>], viewport: Size) -> Size {
    let offered =
        |container: &Container<'_>| container.style.container_type().physical(container.style.axes().vertical);
    let width = containers.iter().find(|c| offered(c).width).and_then(|c| c.natural_size().0);
    let height = containers.iter().find(|c| offered(c).height).and_then(|c| c.natural_size().1);
    Size { width: width.unwrap_or(viewport.width), height: height.unwrap_or(viewport.height) }
}
