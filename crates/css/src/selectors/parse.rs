//! De texto a selectores.

use std::sync::Arc;

use super::nth::{AnPlusB, NthKind};
use super::pseudo::{Followers, SCROLLBAR_CLASSES};
use super::{
    AttributeCase, AttributeOperator, AttributeSelector, Combinator, Compound, Cost, ElementState, Nth, PseudoClass,
    PseudoElement, PseudoElementSelector, Selector, SelectorList, Simple, Specificity, TypeSelector,
};
use crate::syntax::{Parser, Token};
use crate::values::Identifier;

/// Condiciones que puede sumar un selector, contando los de las reglas que lo contienen. En una hoja con reglas anidadas en las que
/// cada una escriba `& &`, el trabajo de comparar se duplica en cada nivel, y treinta niveles bastarían para no acabar nunca.
const MAX_SIZE: u32 = 10_000;

/// Partes separadas por combinadores, contando también las de dentro.
const MAX_REACH: u32 = 1_000;

/// Prefijos de espacios de nombres que ha declarado una hoja con `@namespace`.
#[derive(Debug, Clone, Default)]
pub struct Namespaces {
    /// El de las etiquetas sin prefijo.
    pub(crate) default: Option<Arc<str>>,
    pub(crate) prefixes: Vec<(Box<str>, Arc<str>)>,
}

impl Namespaces {
    pub(crate) const NONE: &'static Namespaces = &Namespaces { default: None, prefixes: Vec::new() };

    /// Declara un prefijo o, sin él, el espacio de nombres por defecto.
    pub(crate) fn declare(&mut self, prefix: Option<&str>, url: &str) {
        match prefix {
            Some(prefix) => self.prefixes.push((prefix.into(), url.into())),
            None => self.default = Some(url.into()),
        }
    }

    /// El espacio de nombres de un prefijo. `Some(None)` es cualquiera.
    fn resolve(&self, prefix: &str) -> Option<Option<Arc<str>>> {
        match prefix {
            "*" => Some(None),
            "" => Some(Some("".into())),
            // Gana la última declaración.
            name => self.prefixes.iter().rev().find(|(known, _)| **known == *name).map(|(_, url)| Some(url.clone())),
        }
    }
}

/// Dónde está la regla cuyo selector se analiza.
#[derive(Clone, Copy)]
pub(crate) enum Nesting<'a> {
    /// En la hoja, o en ninguna regla: es de `querySelector`.
    None,
    /// Dentro de otra regla de estilo. Son los selectores que significa `&`: los de esa regla sin los que acaban en un pseudoelemento
    /// ([`SelectorList::without_pseudo_elements`]).
    Rule(&'a SelectorList),
    /// Directamente dentro de `@scope`.
    Scope,
}

/// De qué depende el análisis además del texto.
#[derive(Clone, Copy)]
pub(crate) struct SelectorContext<'a> {
    pub namespaces: &'a Namespaces,
    pub nesting: Nesting<'a>,
    /// Los nombres distinguen mayúsculas, como en los documentos XML.
    pub xml: bool,
}

impl Default for SelectorContext<'_> {
    fn default() -> Self {
        SelectorContext { namespaces: Namespaces::NONE, nesting: Nesting::None, xml: false }
    }
}

impl SelectorContext<'_> {
    /// Analiza una lista entera.
    pub fn parse(&self, p: Parser<'_>) -> Option<SelectorList> {
        let mut reader = Reader { cx: self, is_anchored: false, forgiving: true };
        let mut p = p;
        p.comma_list(|p| reader.rule_selector(p)).map(SelectorList::from_iter)
    }
}

/// `@supports selector(…)`: un solo selector que se entienda entero, también lo que `:is()` perdonaría.
pub(crate) fn supports_selector(p: Parser<'_>, namespaces: &Namespaces) -> bool {
    let cx = SelectorContext { namespaces, ..SelectorContext::default() };
    let known = |selector: &Selector| !matches!(selector.pseudo_element(), Some(PseudoElementSelector::Named(PseudoElement::Other(name), _)) if is_invented(name));
    let mut reader = Reader { cx: &cx, is_anchored: false, forgiving: false };
    let mut p = p;
    reader.rule_selector(&mut p).filter(|_| p.is_done()).is_some_and(|selector| known(&selector))
}

/// Verdadero si un pseudoelemento de WebKit se admite solo porque se admiten todos los que empiezan así.
fn is_invented(name: &str) -> bool {
    let real = [
        "-webkit-scrollbar",
        "-webkit-resizer",
        "-webkit-search-",
        "-webkit-inner-spin-button",
        "-webkit-outer-spin-button",
        "-webkit-slider-",
        "-webkit-progress-",
        "-webkit-meter-",
        "-webkit-calendar-picker-indicator",
        "-webkit-date",
        "-webkit-color-swatch",
        "-webkit-details-marker",
        "-webkit-media-",
    ];
    name.starts_with("-webkit-") && !real.iter().any(|prefix| name.starts_with(prefix))
}

/// Lo que se admite en cada sitio.
#[derive(Clone, Copy)]
struct Place {
    /// Detrás de un pseudoelemento solo caben ciertas pseudoclases.
    after: Option<Followers>,
    /// Dentro de `:has()`, que no se puede anidar.
    in_has: bool,
    /// Dentro de los paréntesis de otro selector, donde no hay pseudoelementos.
    in_arguments: bool,
}

struct Reader<'a> {
    cx: &'a SelectorContext<'a>,
    /// El selector que se está leyendo ya dice qué tiene que ver con lo que lo contiene: ha aparecido un `&` o, en un `@scope`, `:scope`.
    is_anchored: bool,
    /// `:is()` y `:where()` se saltan los selectores que no entienden.
    forgiving: bool,
}

impl Reader<'_> {
    /// Un selector de una regla. En las anidadas, si no menciona a la regla que la contiene se le pone delante; y en un `@scope`, la
    /// raíz del ámbito.
    fn rule_selector(&mut self, p: &mut Parser<'_>) -> Option<Selector> {
        let place = Place { after: None, in_has: false, in_arguments: false };
        let mut ahead = *p;
        let leading = read_combinator(&mut ahead);
        let parent = match (self.cx.nesting, leading) {
            (Nesting::None, None) => return self.complex(p, place),
            (Nesting::None, Some(_)) => return None,
            (Nesting::Scope, _) => Simple::ImplicitScope,
            (Nesting::Rule(_), _) => self.nesting(),
        };
        if leading.is_some() {
            *p = ahead;
        }
        self.is_anchored = false;
        let compounds = self.compounds(p, place, leading)?;
        if leading.is_none() && self.is_anchored {
            return finish(compounds);
        }
        finish_relative(compounds, parent, leading.unwrap_or(Combinator::Descendant))
    }

    /// `&`, con los selectores de la regla que contiene a esta.
    fn nesting(&mut self) -> Simple {
        self.is_anchored = true;
        Simple::Nesting(match self.cx.nesting {
            Nesting::Rule(parent) => Some(parent.clone()),
            Nesting::Scope | Nesting::None => None,
        })
    }

    fn complex(&mut self, p: &mut Parser<'_>, place: Place) -> Option<Selector> {
        finish(self.compounds(p, place, None)?)
    }

    /// Las partes de un selector, de izquierda a derecha, hasta una coma o el final.
    fn compounds(&mut self, p: &mut Parser<'_>, place: Place, leading: Option<Combinator>) -> Option<Vec<Compound>> {
        let mut out: Vec<Compound> = Vec::new();
        let mut combinator = leading;
        loop {
            p.skip_space();
            let simples = self.compound(p, place)?;
            let closed = simples.iter().any(|s| matches!(s, Simple::PseudoElement(_)));
            out.push(Compound { simples: simples.into(), combinator });
            let space = p.skip_space();
            if matches!(p.peek_raw(), None | Some(Token::Comma)) {
                return Some(out);
            }
            if closed || out.len() == MAX_REACH as usize {
                return None;
            }
            combinator = Some(match read_combinator(p) {
                Some(combinator) => combinator,
                None if space => Combinator::Descendant,
                None => return None,
            });
        }
    }

    /// Condiciones pegadas unas a otras: `li.a:hover`.
    fn compound(&mut self, p: &mut Parser<'_>, place: Place) -> Option<Vec<Simple>> {
        let mut place = place;
        let mut out = Vec::new();
        let type_selector = if place.after.is_none() { self.type_selector(p)? } else { None };
        loop {
            let restricted = place.after.is_some();
            let simple = match p.peek_raw() {
                Some(Token::Colon) => self.pseudo(p, place)?,
                Some(Token::IdHash(id)) if !restricted => {
                    p.next_raw();
                    Simple::Id((&**id).into())
                }
                Some(Token::Delim('.')) if !restricted => {
                    p.next_raw();
                    Simple::Class(raw_ident(p)?.into())
                }
                Some(Token::OpenSquare) if !restricted => Simple::Attribute(Box::new(self.attribute(p)?)),
                Some(Token::Delim('&')) if !restricted => {
                    p.next_raw();
                    self.nesting()
                }
                _ => break,
            };
            if let Simple::PseudoElement(pseudo) = &simple {
                place.after = Some(Followers::of(pseudo));
                if let Some(Simple::PseudoElement(previous)) = out.last_mut() {
                    // `::before::marker` es otro pseudoelemento más, y no el `::marker` de este elemento.
                    if let Some(joined) = join(previous, pseudo)? {
                        **previous = joined;
                        continue;
                    }
                }
            }
            out.push(simple);
        }
        // Un `*` que no exige nada sobra si hay algo más, menos con `:host`: el anfitrión no es ni siquiera un `*`.
        let host = matches!(out.first(), Some(Simple::PseudoClass(_, PseudoClass::Host) | Simple::HostMatching { .. }));
        let is_redundant = |any: &TypeSelector| any.name.is_none() && any.prefix.is_none() && any.namespace.is_none();
        match type_selector {
            Some(any) if is_redundant(&any) && !out.is_empty() && !host => {}
            Some(selector) => out.insert(0, Simple::Type(Box::new(selector))),
            None if !out.is_empty() && !place.in_arguments && self.cx.namespaces.default.is_some() => {
                let namespace = self.cx.namespaces.default.clone();
                out.insert(
                    0,
                    Simple::Type(Box::new(TypeSelector { prefix: None, namespace, name: None, implicit: true })),
                );
            }
            None => {}
        }
        (!out.is_empty()).then_some(out)
    }

    /// Etiqueta o `*`. `Some(None)` si no empieza por ahí.
    fn type_selector(&mut self, p: &mut Parser<'_>) -> Option<Option<TypeSelector>> {
        let Some((prefix, name)) = qualified_name(p) else { return Some(None) };
        let namespaces = self.cx.namespaces;
        let namespace = match prefix {
            None => namespaces.default.clone(),
            Some(prefix) => namespaces.resolve(prefix)?,
        };
        // Sin espacio de nombres por defecto, `*|a` y `a` son lo mismo.
        let prefix = prefix.filter(|prefix| *prefix != "*" || namespaces.default.is_some());
        Some(Some(TypeSelector {
            prefix: prefix.map(Into::into),
            namespace,
            name: name.map(|name| self.name(name)),
            implicit: false,
        }))
    }

    /// Un nombre de etiqueta o de atributo.
    fn name(&self, name: &str) -> Box<str> {
        if self.cx.xml { name.into() } else { name.to_ascii_lowercase().into() }
    }

    fn attribute(&mut self, p: &mut Parser<'_>) -> Option<AttributeSelector> {
        let mut inside = p.block(&Token::OpenSquare)?;
        let p = &mut inside;
        p.skip_space();
        let (prefix, name) = qualified_name(p)?;
        let namespace = match prefix {
            None => Some("".into()),
            Some(prefix) => self.cx.namespaces.resolve(prefix)?,
        };
        let mut selector = AttributeSelector {
            prefix: prefix.filter(|prefix| !prefix.is_empty()).map(Into::into),
            namespace,
            name: self.name(name?),
            test: None,
            case: AttributeCase::ByDocument,
        };
        if p.is_done() {
            return Some(selector);
        }
        p.skip_space();
        let operator = match p.next_raw()? {
            Token::Delim('=') => AttributeOperator::Equals,
            Token::Delim(sign) => {
                let operator = match sign {
                    '~' => AttributeOperator::Includes,
                    '|' => AttributeOperator::Dash,
                    '^' => AttributeOperator::Prefix,
                    '$' => AttributeOperator::Suffix,
                    '*' => AttributeOperator::Substring,
                    _ => return None,
                };
                if p.next_raw() != Some(&Token::Delim('=')) {
                    return None;
                }
                operator
            }
            _ => return None,
        };
        let value = p.ident().or_else(|| p.string())?;
        selector.test = Some((operator, value.into()));
        if p.keyword("i") {
            selector.case = AttributeCase::Insensitive;
        } else if p.keyword("s") {
            selector.case = AttributeCase::Sensitive;
        }
        p.finish()?;
        Some(selector)
    }

    /// Lo que empieza por uno o dos puntos.
    fn pseudo(&mut self, p: &mut Parser<'_>, place: Place) -> Option<Simple> {
        p.next_raw();
        let double = p.peek_raw() == Some(&Token::Colon);
        if double {
            p.next_raw();
        }
        match p.peek_raw()? {
            Token::Ident(name) => {
                p.next_raw();
                let name = name.to_ascii_lowercase();
                // Los cuatro primeros se inventaron cuando aún se escribían con un solo punto.
                if double || matches!(&*name, "before" | "after" | "first-line" | "first-letter") {
                    let pseudo = PseudoElement::from_name(&name)?;
                    let text = Identifier(&name).to_string().into();
                    return pseudo_element(PseudoElementSelector::Named(pseudo, text), place);
                }
                let (name, class) = pseudo_class(&name)?;
                self.is_anchored |= class == PseudoClass::Scope && matches!(self.cx.nesting, Nesting::Scope);
                place.after.is_none_or(|after| after.accept(name, class)).then_some(Simple::PseudoClass(name, class))
            }
            Token::Function(_) => {
                let (name, mut args) = p.function()?;
                let name = name.to_ascii_lowercase();
                if double {
                    return pseudo_element(self.pseudo_element_function(&name, &mut args)?, place);
                }
                self.functional_pseudo_class(&name, &mut args, place)
            }
            _ => None,
        }
    }

    fn pseudo_element_function(&mut self, name: &str, args: &mut Parser<'_>) -> Option<PseudoElementSelector> {
        let place = Place { after: None, in_has: false, in_arguments: true };
        Some(match name {
            "slotted" => PseudoElementSelector::Slotted(self.single_compound(args, place)?),
            "part" => {
                let names = args.sequence(|p| p.ident().map(Into::into))?;
                args.finish()?;
                PseudoElementSelector::Part(names.into())
            }
            _ => {
                let argument = match name {
                    "highlight" => argument(args)?,
                    "picker" => args.keyword("select").then(|| "select".to_owned())?,
                    "scroll-button" => argument(args)
                        .filter(|side| SCROLL_BUTTONS.iter().any(|known| known.eq_ignore_ascii_case(side)))?,
                    "view-transition-group"
                    | "view-transition-image-pair"
                    | "view-transition-old"
                    | "view-transition-new" => {
                        // `.a` es `*.a`.
                        let has_name = args.peek() != Some(&Token::Delim('.'));
                        let mut name = if has_name { argument(args)? } else { "*".to_owned() };
                        while args.peek_raw() == Some(&Token::Delim('.')) {
                            args.next_raw();
                            name += &format!(".{}", Identifier(raw_ident(args)?));
                        }
                        name
                    }
                    "cue" => {
                        let compound = |p: &mut Parser<'_>| self.complex(p, place).filter(|s| s.compounds.len() == 1);
                        SelectorList::from_iter(args.comma_list(compound)?).to_string()
                    }
                    _ => return None,
                };
                args.finish()?;
                let text: Box<str> = format!("{name}({argument})").into();
                PseudoElementSelector::Named(PseudoElement::Other(text.clone()), text)
            }
        })
    }

    fn functional_pseudo_class(&mut self, name: &str, args: &mut Parser<'_>, place: Place) -> Option<Simple> {
        let inner = Place { in_arguments: true, ..place };
        let logical = matches!(name, "is" | "where" | "not");
        let anywhere = logical || matches!(name, "lang" | "dir" | "state");
        match place.after {
            Some(Followers::None) if matches!(name, "is" | "where") => {}
            Some(Followers::None | Followers::Nothing) => return None,
            Some(Followers::Element) if !anywhere => return None,
            Some(Followers::Element) | None => {}
            Some(_) if !logical => return None,
            Some(_) => {}
        }
        let nth = |kind| (kind, matches!(kind, NthKind::Child | NthKind::LastChild));
        let (kind, filtered) = match name {
            "is" => return Some(Simple::Is("is", self.forgiving_list(args, inner)?)),
            "where" => return Some(Simple::Where(self.forgiving_list(args, inner)?)),
            "not" => {
                let list = args.comma_list(|p| self.complex(p, inner))?;
                return Some(Simple::Not(list.into_iter().collect()));
            }
            "-webkit-any" => {
                let list = args.comma_list(|p| self.complex(p, inner).filter(|s| s.compounds.len() == 1))?;
                return Some(Simple::Is("-webkit-any", list.into_iter().collect()));
            }
            "has" if !place.in_has => {
                let place = Place { in_has: true, ..inner };
                let list = args.comma_list(|p| self.relative_selector(p, place))?;
                return Some(Simple::Has(list.into_iter().collect()));
            }
            "lang" => {
                let ranges = args.comma_list(language_range)?;
                return Some(Simple::Lang(ranges.into()));
            }
            "dir" => {
                let direction = args.ident()?.into();
                args.finish()?;
                return Some(Simple::Dir(direction));
            }
            "host" | "host-context" => {
                let argument = self.single_compound(args, inner)?;
                return Some(Simple::HostMatching { argument, context: name == "host-context" });
            }
            "state" | "active-view-transition-type" => {
                let names = args.comma_list(|p| p.ident().map(|name| Identifier(name).to_string()))?;
                return (name != "state" || names.len() == 1)
                    .then(|| Simple::Never(format!("{name}({})", names.join(", ")).into()));
            }
            "nth-child" => nth(NthKind::Child),
            "nth-last-child" => nth(NthKind::LastChild),
            "nth-of-type" => nth(NthKind::OfType),
            "nth-last-of-type" => nth(NthKind::LastOfType),
            _ => return None,
        };
        let formula = AnPlusB::parse(args)?;
        let of = if filtered && args.keyword("of") {
            Some(args.comma_list(|p| self.complex(p, inner))?.into_iter().collect())
        } else {
            None
        };
        args.finish()?;
        Some(Simple::Nth(Box::new(Nth { kind, formula, of })))
    }

    /// Lista en la que un selector que no se entiende se ignora en vez de invalidar la regla.
    fn forgiving_list(&mut self, args: &mut Parser<'_>, place: Place) -> Option<SelectorList> {
        if !self.forgiving {
            return args.comma_list(|p| self.complex(p, place)).map(SelectorList::from_iter);
        }
        let valid = |mut item: Parser<'_>| self.complex(&mut item, place).filter(|_| item.is_done());
        Some(args.split_commas().into_iter().filter_map(valid).collect())
    }

    /// Un selector de `:has()`: `> img` o, sin nada delante, un descendiente.
    fn relative_selector(&mut self, p: &mut Parser<'_>, place: Place) -> Option<Selector> {
        let leading = read_combinator(p).unwrap_or(Combinator::Descendant);
        finish_relative(self.compounds(p, place, Some(leading))?, Simple::Anchor, leading)
    }

    fn single_compound(&mut self, args: &mut Parser<'_>, place: Place) -> Option<SelectorList> {
        let selector = self.complex(args, place).filter(|s| s.compounds.len() == 1)?;
        args.finish()?;
        Some([selector].into_iter().collect())
    }
}

/// `>`, `+` o `~`, con los espacios de alrededor.
fn read_combinator(p: &mut Parser<'_>) -> Option<Combinator> {
    [('>', Combinator::Child), ('+', Combinator::NextSibling), ('~', Combinator::LaterSibling)]
        .into_iter()
        .find_map(|(sign, combinator)| p.delim(sign).then_some(combinator))
}

/// Un identificador pegado a lo anterior.
fn raw_ident<'a>(p: &mut Parser<'a>) -> Option<&'a str> {
    let Token::Ident(name) = p.peek_raw()? else { return None };
    p.next_raw();
    Some(name)
}

/// `prefijo|nombre`, donde ambos pueden ser `*` (el nombre, `None`) y el prefijo puede estar vacío.
fn qualified_name<'a>(p: &mut Parser<'a>) -> Option<(Option<&'a str>, Option<&'a str>)> {
    fn part<'a>(p: &mut Parser<'a>) -> Option<Option<&'a str>> {
        if let Some(name) = raw_ident(p) {
            return Some(Some(name));
        }
        (p.peek_raw() == Some(&Token::Delim('*'))).then(|| {
            p.next_raw();
            None
        })
    }
    let mut ahead = *p;
    let first = part(&mut ahead);
    let single = ahead;
    if ahead.peek_raw() == Some(&Token::Delim('|')) {
        ahead.next_raw();
        // En `[lang|=es]` la barra es parte de la comparación.
        if let Some(name) = part(&mut ahead) {
            *p = ahead;
            return Some((Some(first.map_or("", |prefix| prefix.unwrap_or("*"))), name));
        }
    }
    let name = first?;
    *p = single;
    Some((None, name))
}

fn language_range(p: &mut Parser<'_>) -> Option<Box<str>> {
    if p.delim('*') {
        // `*-CH` son dos tokens.
        let rest = raw_ident(p).unwrap_or_default();
        return (rest.is_empty() || rest.starts_with('-')).then(|| format!("*{rest}").into());
    }
    p.ident().or_else(|| p.string()).map(Into::into)
}

/// Un nombre, o `*`.
fn argument(p: &mut Parser<'_>) -> Option<String> {
    if p.delim('*') { Some("*".to_owned()) } else { p.ident().map(|name| Identifier(name).to_string()) }
}

/// Los botones de un carrusel: todos, o el que lleva hacia un lado.
const SCROLL_BUTTONS: [&str; 9] =
    ["*", "left", "right", "up", "down", "block-start", "block-end", "inline-start", "inline-end"];

fn pseudo_element(selector: PseudoElementSelector, place: Place) -> Option<Simple> {
    (!place.in_arguments).then(|| Simple::PseudoElement(Box::new(selector)))
}

/// Un pseudoelemento detrás de otro. `None` si no se puede; `Some(None)` si el primero solo dice en qué árbol buscar.
fn join(first: &PseudoElementSelector, second: &PseudoElementSelector) -> Option<Option<PseudoElementSelector>> {
    let PseudoElementSelector::Named(second_pseudo, second_name) = second else { return None };
    let (pseudo, name) = match first {
        PseudoElementSelector::Part(_) => return Some(None),
        PseudoElementSelector::Slotted(_) => {
            let generated = [
                PseudoElement::Before,
                PseudoElement::After,
                PseudoElement::Marker,
                PseudoElement::Placeholder,
                PseudoElement::FileSelectorButton,
                PseudoElement::Backdrop,
                PseudoElement::DetailsContent,
            ];
            let is_generated =
                generated.contains(second_pseudo) || matches!(&**second_name, "scroll-marker" | "checkmark");
            return is_generated.then_some(None);
        }
        PseudoElementSelector::Named(pseudo, name) => (pseudo, name),
    };
    let allowed = match pseudo {
        PseudoElement::Before | PseudoElement::After => *second_pseudo == PseudoElement::Marker,
        PseudoElement::DetailsContent => true,
        PseudoElement::Other(name) if name.starts_with("picker(") => true,
        PseudoElement::Other(name) => &**name == "column" && &**second_name == "scroll-marker",
        _ => false,
    };
    allowed.then(|| {
        let text: Box<str> = format!("{name}::{second_name}").into();
        Some(PseudoElementSelector::Named(PseudoElement::Other(text.clone()), text))
    })
}

/// Pseudoclases sin argumentos que no son un estado con su mismo nombre.
const PSEUDO_CLASSES: &[(&str, PseudoClass)] = &[
    ("first-child", PseudoClass::FirstChild),
    ("last-child", PseudoClass::LastChild),
    ("only-child", PseudoClass::OnlyChild),
    ("first-of-type", PseudoClass::FirstOfType),
    ("last-of-type", PseudoClass::LastOfType),
    ("only-of-type", PseudoClass::OnlyOfType),
    ("empty", PseudoClass::Empty),
    ("root", PseudoClass::Root),
    ("scope", PseudoClass::Scope),
    ("host", PseudoClass::Host),
    ("any-link", PseudoClass::State(ElementState::ANY_LINK)),
    ("-webkit-any-link", PseudoClass::State(ElementState::ANY_LINK)),
    ("-webkit-autofill", PseudoClass::State(ElementState::AUTOFILL)),
    ("-webkit-full-screen", PseudoClass::State(ElementState::FULLSCREEN)),
    ("read-only", PseudoClass::ReadOnly),
    ("-webkit-drag", PseudoClass::Never),
    ("-webkit-full-page-media", PseudoClass::Never),
    ("-webkit-full-screen-ancestor", PseudoClass::Never),
    ("active-view-transition", PseudoClass::Never),
    ("buffering", PseudoClass::Never),
    ("current", PseudoClass::Never),
    ("future", PseudoClass::Never),
    ("interest-source", PseudoClass::Never),
    ("past", PseudoClass::Never),
    ("picture-in-picture", PseudoClass::Never),
    ("seeking", PseudoClass::Never),
    ("stalled", PseudoClass::Never),
    ("target-current", PseudoClass::Never),
    ("volume-locked", PseudoClass::Never),
    ("xr-overlay", PseudoClass::Never),
];

fn pseudo_class(name: &str) -> Option<(&'static str, PseudoClass)> {
    if let Some(found) = PSEUDO_CLASSES.iter().find(|(known, _)| *known == name) {
        return Some(*found);
    }
    if let Some(known) = SCROLLBAR_CLASSES.iter().find(|known| **known == name) {
        return Some((*known, PseudoClass::Never));
    }
    ElementState::names()
        .iter()
        .find(|(known, _)| *known == name)
        .map(|(known, state)| (*known, PseudoClass::State(*state)))
}

/// Da la vuelta a las partes y calcula el peso. `None` si compararlo costaría demasiado.
fn finish(mut compounds: Vec<Compound>) -> Option<Selector> {
    let mut specificity = Specificity::default();
    let mut cost = Cost::default();
    for simple in compounds.iter().flat_map(|c| &c.simples) {
        specificity += simple.specificity();
        cost.size = cost.size.saturating_add(1);
        cost.has_scope |= simple.has_scope();
        cost.has_host |= matches!(simple, Simple::PseudoClass(_, PseudoClass::Host) | Simple::HostMatching { .. });
        if let Some(inside) = simple.list().map(|list| list.0.cost) {
            cost.size = cost.size.saturating_add(inside.size);
            cost.reach = cost.reach.max(inside.reach);
            cost.has_host |= inside.has_host;
        }
    }
    cost.reach = cost.reach.saturating_add(u32::try_from(compounds.len()).unwrap_or(u32::MAX));
    compounds.reverse();
    cost.needs_every_scope = cost.has_scope && !is_below_scope(&compounds);
    (cost.size <= MAX_SIZE && cost.reach <= MAX_REACH).then(|| Selector {
        compounds: compounds.into(),
        specificity,
        cost,
    })
}

/// La raíz del ámbito solo sale al final, por encima de todo lo demás.
fn is_below_scope(compounds: &[Compound]) -> bool {
    let [inside @ .., root] = compounds else { return false };
    inside.last().is_some_and(|nearest| nearest.combinator == Some(Combinator::Descendant))
        && matches!(*root.simples, [Simple::ImplicitScope])
        && !inside.iter().any(|compound| compound.simples.iter().any(Simple::has_scope))
}

/// Lo mismo con una condición más delante de todo.
fn finish_relative(mut compounds: Vec<Compound>, first: Simple, combinator: Combinator) -> Option<Selector> {
    compounds[0].combinator = Some(combinator);
    compounds.insert(0, Compound { simples: [first].into(), combinator: None });
    finish(compounds)
}

impl Simple {
    /// La lista que lleva entre paréntesis o, en `&`, la de la regla de fuera.
    pub(super) fn has_scope(&self) -> bool {
        matches!(self, Simple::PseudoClass(_, PseudoClass::Scope) | Simple::Nesting(None) | Simple::ImplicitScope)
            || self.list().is_some_and(SelectorList::has_scope)
    }

    fn list(&self) -> Option<&SelectorList> {
        match self {
            Simple::Is(_, list)
            | Simple::Where(list)
            | Simple::Not(list)
            | Simple::Has(list)
            | Simple::Nesting(Some(list))
            | Simple::HostMatching { argument: list, .. } => Some(list),
            Simple::Nth(nth) => nth.of.as_ref(),
            Simple::PseudoElement(pseudo) => match &**pseudo {
                PseudoElementSelector::Slotted(list) => Some(list),
                PseudoElementSelector::Named(..) | PseudoElementSelector::Part(_) => None,
            },
            _ => None,
        }
    }

    /// Lo que suma a la especificidad.
    fn specificity(&self) -> Specificity {
        let mut out = match self {
            Simple::Type(selector) if selector.name.is_none() => return Specificity::default(),
            // `:-webkit-any()` es anterior a que la especificidad saliera de los argumentos.
            Simple::Is("-webkit-any", _) => return Specificity::CLASS,
            Simple::Where(_) => return Specificity::default(),
            Simple::Is(..)
            | Simple::Not(_)
            | Simple::Has(_)
            | Simple::Nesting(_)
            | Simple::Anchor
            | Simple::ImplicitScope => Specificity::default(),
            Simple::Id(_) => Specificity::ID,
            Simple::Type(_) | Simple::PseudoElement(_) => Specificity::TYPE,
            Simple::Class(_)
            | Simple::Attribute(_)
            | Simple::PseudoClass(..)
            | Simple::Nth(_)
            | Simple::HostMatching { .. }
            | Simple::Lang(_)
            | Simple::Dir(_)
            | Simple::Never(_) => Specificity::CLASS,
        };
        out += self.list().map(|list| list.0.specificity).unwrap_or_default();
        out
    }
}
