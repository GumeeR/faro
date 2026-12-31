//! Bloques de declaraciones: lo que va entre las llaves de una regla o en un atributo `style`, y su cara en el CSSOM.

use faro_base::hash::HashSet;
use std::fmt::Write;
use std::sync::Arc;

use crate::context::ParseContext;
use crate::properties::{
    DeclaredValue, LonghandId, LonghandSet, PropertyName, ShorthandId, Unparsed, WideKeyword, system_font_word,
};
use crate::syntax::{Parser, declarations, has_loose_end, is_any_value, mixes_block, split_important, with_parser};
use crate::values::{ToCss, serialize_identifier};
use crate::variables::{CustomDeclaration, has_references};

/// Lo que se declara.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Declared {
    Longhand(LonghandId, DeclaredValue),
    /// `all`, que solo admite palabras globales. Se guarda como una sola declaración y no como trescientas.
    All(DeclaredValue),
    /// Una variable, con sus dos guiones.
    Custom(Arc<str>, CustomDeclaration),
}

impl Declared {
    fn name(&self) -> &str {
        match self {
            Declared::Longhand(id, _) => id.name(),
            Declared::All(_) => "all",
            Declared::Custom(name, _) => name,
        }
    }

    fn value_text(&self) -> String {
        match self {
            Declared::Longhand(_, value) | Declared::All(value) => value.to_css_string(),
            Declared::Custom(_, value) => value.text().to_owned(),
        }
    }

    fn same_property(&self, other: &Declared) -> bool {
        match (self, other) {
            (Declared::Longhand(a, _), Declared::Longhand(b, _)) => a == b,
            (Declared::All(_), Declared::All(_)) => true,
            (Declared::Custom(a, _), Declared::Custom(b, _)) => a == b,
            _ => false,
        }
    }

    /// Verdadero si son propiedades distintas que pueden decidir lo mismo, y entonces manda la que va detrás.
    fn overlaps(&self, other: &Declared) -> bool {
        match (self, other) {
            (Declared::Longhand(a, _), Declared::Longhand(b, _)) => a.overlaps(*b),
            (Declared::Longhand(id, _), Declared::All(_)) | (Declared::All(_), Declared::Longhand(id, _)) => {
                id.is_reset_by_all()
            }
            _ => false,
        }
    }
}

/// Una declaración: propiedad, valor e importancia.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Declaration {
    pub property: Declared,
    pub important: bool,
}

/// Lista de declaraciones sin repetidas, como la de una regla o la de `element.style`.
///
/// Las abreviadas se guardan repartidas en sus largas y se reconstruyen al leerlas. `all` es la excepción: cuenta como una sola, aunque
/// abarque casi todas, y se reparte si se quita alguna.
///
/// ```
/// use faro_css::{DeclarationBlock, ParseContext};
///
/// let cx = ParseContext::default();
/// let mut style = DeclarationBlock::parse("margin: 1px 2px; color: red; nada: 3", &cx);
/// assert_eq!(style.css_text(), "margin: 1px 2px; color: red;");
/// assert_eq!(style.property_value("margin-left"), "2px");
/// style.set_property("margin-top", "0", false, &cx);
/// assert_eq!(style.property_value("margin"), "0px 2px 1px");
/// assert_eq!(style.remove_property("color"), "red");
/// ```
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DeclarationBlock {
    list: Vec<Declaration>,
}

impl DeclarationBlock {
    /// Analiza el contenido de un bloque, sin las llaves. Las declaraciones que no se entienden se ignoran.
    pub fn parse(text: &str, cx: &ParseContext) -> DeclarationBlock {
        with_parser(text, |p| {
            let mut list = Vec::new();
            for raw in declarations(*p) {
                parse_declaration(raw.name, raw.value, raw.important, cx, &mut list);
            }
            DeclarationBlock::from_list(list)
        })
    }

    /// Bloque con lo que quede después de quitar las repetidas: de cada propiedad vale la última, salvo que una anterior sea
    /// importante y ella no. De las que pisa un `all` no queda rastro: si hay una larga junto a él, es la que manda. Las importantes
    /// van detrás de las demás.
    pub(crate) fn from_list(list: Vec<Declaration>) -> DeclarationBlock {
        if let [a, b] = &list[..] {
            let all = [a, b].iter().any(|d| matches!(d.property, Declared::All(_)));
            let variables = [a, b].iter().all(|d| matches!(d.property, Declared::Custom(..)));
            // Entre dos largas distintas no hay nada que quitar, y Chromium las deja como están.
            if !all && !variables && !a.property.same_property(&b.property) {
                return DeclarationBlock { list };
            }
        }
        let mut seen = Seen::default();
        let (important, normal): (Vec<Declaration>, Vec<Declaration>) = list.into_iter().partition(|d| d.important);
        // Se llena desde el final y se le da la vuelta.
        let newest_first = important.into_iter().rev().chain(normal.into_iter().rev());
        let mut list: Vec<Declaration> = newest_first.filter(|d| seen.insert(&d.property)).collect();
        list.reverse();
        DeclarationBlock { list }
    }

    /// Las declaraciones, en orden.
    pub(crate) fn declarations(&self) -> &[Declaration] {
        &self.list
    }

    /// Las variables que declara, con sus guiones.
    pub(crate) fn variables(&self) -> impl Iterator<Item = &Arc<str>> {
        self.list.iter().filter_map(|d| if let Declared::Custom(name, _) = &d.property { Some(name) } else { None })
    }

    /// Cuántas propiedades largas hay declaradas.
    pub fn len(&self) -> usize {
        self.list.len()
    }

    /// Verdadero si no hay ninguna.
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// Nombre de la propiedad que ocupa ese lugar.
    pub fn item(&self, index: usize) -> Option<&str> {
        self.list.get(index).map(|d| d.property.name())
    }

    /// La declaración que decide una larga: la suya o, si no la hay, la de `all`.
    fn find(&self, id: LonghandId) -> Option<&Declaration> {
        let own = self.list.iter().find(|d| matches!(d.property, Declared::Longhand(own, _) if own == id));
        own.or_else(|| self.list.iter().find(|d| matches!(d.property, Declared::All(_)) && id.is_reset_by_all()))
    }

    /// Las declaraciones que hay que mirar para una propiedad: ella misma, o las largas de una abreviada. Vacío si falta alguna.
    fn find_all(&self, name: &str) -> Vec<&Declaration> {
        if name.starts_with("--") {
            return self
                .list
                .iter()
                .filter(|d| matches!(&d.property, Declared::Custom(own, _) if **own == *name))
                .collect();
        }
        match PropertyName::from_name(name) {
            None => Vec::new(),
            Some(PropertyName::Longhand(id)) => self.find(id).into_iter().collect(),
            Some(PropertyName::All) => self.list.iter().filter(|d| matches!(d.property, Declared::All(_))).collect(),
            Some(PropertyName::Shorthand(id)) => {
                id.longhands().iter().map(|id| self.find(*id)).collect::<Option<Vec<_>>>().unwrap_or_default()
            }
        }
    }

    /// Valor de una propiedad, larga o abreviada; vacío si no está o si no se puede expresar.
    pub fn property_value(&self, name: &str) -> String {
        let found = self.find_all(name);
        if let Some(PropertyName::Shorthand(id)) = PropertyName::from_name(name) {
            return write_shorthand(id, &found).unwrap_or_default();
        }
        found.first().map(|d| d.property.value_text()).unwrap_or_default()
    }

    /// Verdadero si la propiedad está declarada con `!important`. Una abreviada, solo si lo están todas sus largas.
    pub fn is_important(&self, name: &str) -> bool {
        let found = self.find_all(name);
        !found.is_empty() && found.iter().all(|d| d.important)
    }

    /// Declara una propiedad, o la quita si el valor está vacío. Devuelve si ha cambiado algo: un valor que no se entiende deja
    /// el bloque como estaba.
    pub fn set_property(&mut self, name: &str, value: &str, important: bool, cx: &ParseContext) -> bool {
        // En una variable un valor en blanco es válido; solo quita la declaración el que no tiene ni eso.
        let blank = if name.starts_with("--") { value.is_empty() } else { value.trim().is_empty() };
        if blank {
            let before = self.list.len();
            self.remove_property(name);
            return self.list.len() != before;
        }
        let mut new = Vec::new();
        with_parser(value, |p| {
            if !parse_declaration(name, *p, important, cx, &mut new) {
                // La norma no deja poner aquí `!important`, y Chromium tampoco, salvo en los valores que no llega a analizar.
                let (value, true) = split_important(*p) else { return };
                if name.starts_with("--") {
                    return;
                }
                if !mixes_block(*p) && (wide_keyword(value).is_some() || has_references(value) == Some(true)) {
                    parse_declaration(name, value, true, cx, &mut new);
                }
            }
        });
        let mut changed = false;
        for declaration in new {
            changed |= self.put(declaration);
        }
        changed
    }

    /// Pone una declaración en el lugar de la que hubiera de esa propiedad o, si no la había, al final. Devuelve si cambia algo.
    fn put(&mut self, new: Declaration) -> bool {
        let before = self.list.len();
        if matches!(new.property, Declared::All(_)) {
            self.list.retain(|d| !d.property.overlaps(&new.property));
        }
        if let Some(i) = self.list.iter().position(|d| d.property.same_property(&new.property)) {
            // Si detrás hay otra que puede decidir lo mismo, la nueva tiene que quedar después de ella para que se note.
            if !self.list[i + 1..].iter().any(|d| d.property.overlaps(&new.property)) {
                let changed = self.list[i] != new || self.list.len() != before;
                self.list[i] = new;
                return changed;
            }
            self.list.remove(i);
        }
        self.list.push(new);
        true
    }

    /// Cambia `all` por las largas que abarca y no están, para poder quitar alguna.
    fn expand_all(&mut self) {
        let Some(i) = self.list.iter().position(|d| matches!(d.property, Declared::All(_))) else { return };
        let Declaration { property: Declared::All(value), important } = self.list.remove(i) else { return };
        let own: LonghandSet = self.list.iter().filter_map(|d| longhand(&d.property)).collect();
        let covered = LonghandId::ALL[..LonghandId::PHYSICAL_COUNT].iter();
        let rest = covered.filter(|id| id.is_reset_by_all() && !own.contains(**id));
        self.list.extend(
            rest.map(|id| Declaration { property: Declared::Longhand(*id, value.clone()), important })
                .collect::<Vec<_>>(),
        );
    }

    /// Quita una propiedad, o todas las largas de una abreviada. Devuelve el valor que tenía.
    pub fn remove_property(&mut self, name: &str) -> String {
        let old = self.property_value(name);
        let property = PropertyName::from_name(name);
        if !old.is_empty() && matches!(property, Some(PropertyName::Longhand(_) | PropertyName::Shorthand(_))) {
            self.expand_all();
        }
        self.list.retain(|d| match (&d.property, property) {
            (Declared::Custom(own, _), _) => **own != *name,
            (Declared::Longhand(own, _), Some(PropertyName::Longhand(id))) => *own != id,
            (Declared::Longhand(own, _), Some(PropertyName::Shorthand(id))) => !id.longhands().contains(own),
            (Declared::All(_), Some(PropertyName::All)) => false,
            _ => true,
        });
        old
    }

    /// El bloque como texto, con las abreviadas reconstruidas (CSSOM §6.6.1).
    pub fn css_text(&self) -> String {
        let mut out = String::new();
        let mut written = LonghandSet::default();
        let present: LonghandSet = self.list.iter().filter_map(|d| longhand(&d.property)).collect();
        for declaration in &self.list {
            let Some(id) = longhand(&declaration.property) else {
                write_declaration(
                    &mut out,
                    declaration.property.name(),
                    &declaration.property.value_text(),
                    declaration.important,
                );
                continue;
            };
            if written.contains(id) {
                continue;
            }
            // La primera abreviada que tenga todas sus largas aquí, sin escribir y con la misma importancia.
            let shorthand = shorthands_of(id).iter().find_map(|shorthand| {
                let longhands = shorthand.longhands();
                if longhands.iter().any(|id| !present.contains(*id) || written.contains(*id)) {
                    return None;
                }
                let found: Vec<&Declaration> = longhands.iter().filter_map(|id| self.find(*id)).collect();
                write_shorthand(*shorthand, &found).filter(|text| !text.is_empty()).map(|text| (*shorthand, text))
            });
            if let Some((shorthand, text)) = shorthand {
                shorthand.longhands().iter().for_each(|id| {
                    written.insert(*id);
                });
                write_declaration(&mut out, shorthand.name(), &text, declaration.important);
                continue;
            }
            written.insert(id);
            match &declaration.property {
                // `-webkit-writing-mode: var(--a)` no es de la larga hasta que se sustituya la variable.
                Declared::Longhand(_, DeclaredValue::Unparsed(unparsed))
                    if let Some(old) = unparsed.shorthand.filter(|shorthand| shorthand.is_legacy()) =>
                {
                    write_declaration(&mut out, old.name(), &unparsed.text, declaration.important);
                }
                property => write_declaration(&mut out, id.name(), &property.value_text(), declaration.important),
            }
        }
        out
    }
}

/// Propiedades ya vistas al buscar repetidas.
#[derive(Default)]
struct Seen {
    longhands: LonghandSet,
    all: bool,
    custom: HashSet<Arc<str>>,
}

impl Seen {
    /// Apunta una propiedad y dice si es la primera vez. Como se recorren de la que más manda a la que menos, después de `all`
    /// ya no cuenta ninguna de las que abarca.
    fn insert(&mut self, property: &Declared) -> bool {
        match property {
            Declared::Longhand(id, _) => !(self.all && id.is_reset_by_all()) && self.longhands.insert(*id),
            Declared::All(_) => !std::mem::replace(&mut self.all, true),
            Declared::Custom(name, _) => self.custom.insert(name.clone()),
        }
    }
}

fn longhand(property: &Declared) -> Option<LonghandId> {
    if let Declared::Longhand(id, _) = property { Some(*id) } else { None }
}

/// Abreviadas en las que puede ir una larga, de la que más abarca a la que menos.
fn shorthands_of(id: LonghandId) -> &'static [ShorthandId] {
    use std::sync::LazyLock;
    static BY_LONGHAND: LazyLock<Vec<Vec<ShorthandId>>> = LazyLock::new(|| {
        let mut out = vec![Vec::new(); LonghandId::ALL.len()];
        for shorthand in ShorthandId::ALL.iter().filter(|shorthand| !shorthand.is_legacy()) {
            for id in shorthand.longhands() {
                out[*id as usize].push(*shorthand);
            }
        }
        out
    });
    &BY_LONGHAND[id as usize]
}

/// El texto de una abreviada a partir de sus declaraciones, que deben estar todas y con la misma importancia.
fn write_shorthand(id: ShorthandId, found: &[&Declaration]) -> Option<String> {
    let first = found.first()?;
    if found.len() != id.longhands().len() || found.iter().any(|d| d.important != first.important) {
        return None;
    }
    let values: Vec<&DeclaredValue> = found
        .iter()
        .filter_map(|d| match &d.property {
            Declared::Longhand(_, value) | Declared::All(value) => Some(value),
            Declared::Custom(..) => None,
        })
        .collect();
    id.write(&values)
}

fn write_declaration(out: &mut String, name: &str, value: &str, important: bool) {
    if !out.is_empty() {
        out.push(' ');
    }
    if name.starts_with("--") {
        serialize_identifier(out, name);
    } else {
        out.push_str(name);
    }
    // Una variable vacía se escribe `--x: ;`.
    let _ = write!(out, ": {value}{};", if important { " !important" } else { "" });
}

/// Analiza `nombre: valor` y añade las declaraciones que resulten. Devuelve si se entendió.
pub(crate) fn parse_declaration(
    name: &str,
    value: Parser<'_>,
    important: bool,
    cx: &ParseContext,
    out: &mut Vec<Declaration>,
) -> bool {
    if name.starts_with("--") {
        let Some(value) = parse_custom(name, value) else { return false };
        out.push(Declaration { property: Declared::Custom(name.into(), value), important });
        return true;
    }
    let Some((property, prefixed)) = PropertyName::lookup(name) else { return false };
    let Some(values) = parse_value(property, prefixed, value, cx) else { return false };
    out.extend(values.into_iter().map(|property| Declaration { property, important }));
    true
}

/// La palabra global que ocupa todo el valor, si es una.
pub(crate) fn wide_keyword(mut p: Parser<'_>) -> Option<WideKeyword> {
    let wide = WideKeyword::from_keyword(p.ident()?)?;
    p.is_done().then_some(wide)
}

/// Analiza el valor de una variable. `name` lleva sus guiones.
pub(crate) fn parse_custom(name: &str, value: Parser<'_>) -> Option<CustomDeclaration> {
    if name.len() == 2 {
        // `--` está reservado.
        return None;
    }
    if let Some(wide) = wide_keyword(value) {
        return Some(CustomDeclaration::Wide(wide));
    }
    if !is_any_value(value) || has_loose_end(value) {
        return None;
    }
    let references = has_references(value)?;
    Some(CustomDeclaration::Text(value.text().into(), references))
}

/// Analiza el valor de una propiedad normal.
fn parse_value(property: PropertyName, prefixed: bool, value: Parser<'_>, cx: &ParseContext) -> Option<Vec<Declared>> {
    let longhands = |value: &dyn Fn() -> DeclaredValue| match property {
        PropertyName::Longhand(id) => vec![Declared::Longhand(id, value())],
        PropertyName::All => vec![Declared::All(value())],
        PropertyName::Shorthand(id) => id.wide_longhands().iter().map(|id| Declared::Longhand(*id, value())).collect(),
    };
    if let Some(wide) = wide_keyword(value) {
        return Some(longhands(&|| DeclaredValue::Wide(wide)));
    }
    let prefixed_cx;
    let cx = if prefixed {
        prefixed_cx = ParseContext { prefixed: true, ..cx.clone() };
        &prefixed_cx
    } else {
        cx
    };
    let unparsed = |text: &str, shorthand| Arc::new(Unparsed { text: text.into(), shorthand, cx: cx.clone() });
    if property == PropertyName::Shorthand(ShorthandId::Font)
        && let Some(word) = system_font_word(value)
    {
        let unparsed = unparsed(word, Some(ShorthandId::Font));
        return Some(longhands(&|| DeclaredValue::Unparsed(unparsed.clone())));
    }
    let mut p = value;
    let parsed = match property {
        PropertyName::Longhand(id) => {
            id.parse(&mut p, cx).map(|value| vec![Declared::Longhand(id, DeclaredValue::Value(value))])
        }
        PropertyName::Shorthand(id) => id
            .parse(&mut p, cx)
            .map(|values| values.into_iter().map(|(id, value)| Declared::Longhand(id, value)).collect()),
        PropertyName::All => None,
    };
    if parsed.is_some() {
        return parsed;
    }
    if !is_any_value(value) || has_loose_end(value) || mixes_block(value) || !has_references(value)? {
        return None;
    }
    let unparsed = unparsed(value.text(), if let PropertyName::Shorthand(id) = property { Some(id) } else { None });
    Some(longhands(&|| DeclaredValue::Unparsed(unparsed.clone())))
}

/// `CSS.supports(propiedad, valor)`: verdadero si la declaración se entendería.
///
/// ```
/// assert!(faro_css::supports_declaration("display", "grid"));
/// assert!(!faro_css::supports_declaration("display", "rejilla"));
/// ```
pub fn supports_declaration(name: &str, value: &str) -> bool {
    with_parser(value, |p| is_supported_declaration(name, *p))
}

pub(crate) fn is_supported_declaration(name: &str, value: Parser<'_>) -> bool {
    parse_declaration(name, value, false, &ParseContext::default(), &mut Vec::new())
}
