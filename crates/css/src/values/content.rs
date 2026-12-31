//! Contenido generado, contadores y viñetas (CSS Content 3, CSS Lists 3).

use std::sync::Arc;

use super::generic::NoneOrList;
use super::ident::CustomIdent;
use super::macros::{keywords, plain, staged};
use super::numeric::Integer;
use super::{Animate, Blend, CssWriter, Image, Magnify, Parse, Specified, Stage, ToComputed, ToCss};
use crate::context::{ComputeContext, ParseContext};
use crate::syntax::{Parser, Token};

keywords! {
    /// Cómo se repiten los símbolos de `symbols()`.
    pub enum SymbolsSystem {
        Cyclic = "cyclic",
        Numeric = "numeric",
        Alphabetic = "alphabetic",
        Symbolic = "symbolic",
        Fixed = "fixed",
    }
}

/// Estilo de un contador: con qué signos se escribe un número.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CounterStyle {
    /// Uno con nombre, predefinido (`lower-roman`) o de `@counter-style`.
    Named(CustomIdent),
    /// `symbols()`: definido sobre la marcha.
    Symbols(SymbolsSystem, Arc<[Arc<str>]>),
}

/// Nombres predefinidos, que se leen sin distinguir mayúsculas. Los del autor sí las distinguen.
const PREDEFINED: &[&str] = &[
    "disc",
    "circle",
    "square",
    "disclosure-open",
    "disclosure-closed",
    "decimal",
    "decimal-leading-zero",
    "arabic-indic",
    "bengali",
    "cambodian",
    "khmer",
    "devanagari",
    "gujarati",
    "gurmukhi",
    "kannada",
    "lao",
    "malayalam",
    "mongolian",
    "myanmar",
    "oriya",
    "persian",
    "urdu",
    "telugu",
    "tibetan",
    "thai",
    "tamil",
    "lower-roman",
    "upper-roman",
    "lower-greek",
    "lower-alpha",
    "lower-latin",
    "upper-alpha",
    "upper-latin",
    "cjk-earthly-branch",
    "cjk-heavenly-stem",
    "ethiopic-halehame",
    "ethiopic-halehame-am",
    "ethiopic-halehame-ti-er",
    "ethiopic-halehame-ti-et",
    "hangul",
    "hangul-consonant",
    "korean-hangul-formal",
    "korean-hanja-formal",
    "korean-hanja-informal",
    "hebrew",
    "armenian",
    "lower-armenian",
    "upper-armenian",
    "georgian",
    "cjk-decimal",
    "cjk-ideographic",
    "simp-chinese-formal",
    "simp-chinese-informal",
    "trad-chinese-formal",
    "trad-chinese-informal",
    "hiragana",
    "katakana",
    "hiragana-iroha",
    "katakana-iroha",
    "japanese-formal",
    "japanese-informal",
    "ethiopic-numeric",
];

impl CounterStyle {
    /// Uno con ese nombre.
    pub fn named(name: &str) -> CounterStyle {
        CounterStyle::Named(CustomIdent(name.into()))
    }

    /// Lee el nombre de un estilo que no sea ninguno de esos.
    pub(crate) fn parse_name(p: &mut Parser<'_>, reserved: &[&str]) -> Option<CustomIdent> {
        CustomIdent::parse_except(p, reserved).map(|name| name.or_keyword(PREDEFINED))
    }

    /// Verdadero si es ese estilo predefinido.
    pub fn is(&self, name: &str) -> bool {
        matches!(self, CounterStyle::Named(own) if *own.0 == *name)
    }
}

impl Parse for CounterStyle {
    fn parse(p: &mut Parser<'_>, _: &ParseContext) -> Option<Self> {
        if let Some(mut args) = p.function_named("symbols") {
            let system = args.attempt(|p| SymbolsSystem::from_keyword(p.ident()?)).unwrap_or(SymbolsSystem::Symbolic);
            let symbols: Vec<Arc<str>> = args.sequence(|p| p.string().map(Arc::from))?;
            args.finish()?;
            // Estos dos sistemas necesitan al menos dos cifras para contar.
            let positional = matches!(system, SymbolsSystem::Numeric | SymbolsSystem::Alphabetic);
            return (!positional || symbols.len() >= 2).then(|| CounterStyle::Symbols(system, symbols.into()));
        }
        CounterStyle::parse_name(p, &["none"]).map(CounterStyle::Named)
    }
}

impl ToCss for CounterStyle {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            CounterStyle::Named(name) => name.to_css(w),
            CounterStyle::Symbols(system, symbols) => {
                w.raw("symbols(");
                if *system != SymbolsSystem::Symbolic {
                    w.part(system);
                }
                for symbol in symbols.iter() {
                    w.space();
                    w.string(symbol);
                }
                w.char(')');
            }
        }
    }
}

plain! { CounterStyle }

/// Valor de `list-style-type`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListStyleType {
    /// Sin viñeta.
    None,
    /// La que resulte de contar.
    Counter(CounterStyle),
    /// Siempre el mismo texto.
    Text(Arc<str>),
}

impl ListStyleType {
    pub(crate) fn disc() -> ListStyleType {
        ListStyleType::Counter(CounterStyle::named("disc"))
    }
}

impl Parse for ListStyleType {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        if p.keyword("none") {
            return Some(ListStyleType::None);
        }
        if let Some(text) = p.string() {
            return Some(ListStyleType::Text(text.into()));
        }
        CounterStyle::parse(p, cx).map(ListStyleType::Counter)
    }
}

impl ToCss for ListStyleType {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            ListStyleType::None => w.raw("none"),
            ListStyleType::Counter(style) => style.to_css(w),
            ListStyleType::Text(text) => w.string(text),
        }
    }
}

plain! { ListStyleType }

keywords! {
    /// `list-style-position`.
    pub enum ListStylePosition { Outside = "outside", Inside = "inside" }
}

staged! {
    /// Cambio de un contador: su nombre y un número.
    pub struct CounterChange<S> {
        /// Nombre.
        pub name: CustomIdent,
        /// Valor con el que empieza, o lo que se le suma.
        pub value: S::Integer,
    }
}

impl<S: Stage> ToCss for CounterChange<S> {
    fn to_css(&self, w: &mut CssWriter) {
        self.name.to_css(w);
        w.part(&self.value);
    }
}

/// Lista de cambios. `DEFAULT` es el número que se sobreentiende: 1 al incrementar y 0 al empezar.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CounterChanges<const DEFAULT: i32>(NoneOrList<CounterChange<Specified>, false>);

impl<const DEFAULT: i32> Parse for CounterChanges<DEFAULT> {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        if p.keyword("none") {
            return Some(CounterChanges(NoneOrList::none()));
        }
        let changes = p.sequence(|p| {
            let name = CustomIdent::parse_except(p, &["none"])?;
            let value = Integer::parse(p, cx).unwrap_or(Integer::literal(DEFAULT));
            Some(CounterChange { name, value })
        })?;
        Some(CounterChanges(NoneOrList::from(changes)))
    }
}

impl<const DEFAULT: i32> ToCss for CounterChanges<DEFAULT> {
    fn to_css(&self, w: &mut CssWriter) {
        self.0.to_css(w);
    }
}

impl<const DEFAULT: i32> ToComputed for CounterChanges<DEFAULT> {
    type Computed = NoneOrList<CounterChange, false>;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> Self::Computed {
        self.0.to_computed(cx)
    }
}

impl Animate for NoneOrList<CounterChange, false> {
    fn animate(&self, to: &Self, _: Blend) -> Option<Self> {
        (self == to).then(|| self.clone())
    }
}

keywords! {
    /// Comillas de `content`.
    pub enum ContentQuote {
        Open = "open-quote",
        Close = "close-quote",
        NoOpen = "no-open-quote",
        NoClose = "no-close-quote",
    }
}

/// Trozo del contenido generado.
#[derive(Debug, Clone, PartialEq)]
pub enum ContentItem<I = Image> {
    /// Texto.
    Text(Arc<str>),
    /// Una imagen.
    Image(I),
    /// `counter()`: el más cercano con ese nombre.
    Counter(CustomIdent, CounterStyle),
    /// `counters()`: todos los anidados con ese nombre, con un texto en medio.
    Counters(CustomIdent, Arc<str>, CounterStyle),
    /// Comillas.
    Quote(ContentQuote),
}

/// Valor de `content`.
#[derive(Debug, Clone, PartialEq)]
pub enum Content<I = Image> {
    /// El contenido de siempre; en un pseudoelemento, nada.
    Normal,
    /// Nada.
    None,
    /// Lo que se genera.
    Items {
        /// Trozos.
        items: Vec<ContentItem<I>>,
        /// Texto alternativo para quien no lo ve, si se dio.
        alt: Vec<ContentItem<I>>,
    },
}

type SpecifiedImage = Image<Specified>;

/// `counter()` o `counters()`.
fn counter(p: &mut Parser<'_>, cx: &ParseContext) -> Option<ContentItem<SpecifiedImage>> {
    p.attempt(|p| {
        let (name, mut args) = p.function()?;
        let nested = name.eq_ignore_ascii_case("counters");
        if !nested && !name.eq_ignore_ascii_case("counter") {
            return None;
        }
        let counter = CustomIdent::parse_except(&mut args, &[])?;
        let separator: Option<Arc<str>> = if nested {
            args.comma().then_some(())?;
            Some(args.string()?.into())
        } else {
            None
        };
        let style = if args.comma() {
            if args.keyword("none") { CounterStyle::named("none") } else { CounterStyle::parse(&mut args, cx)? }
        } else {
            CounterStyle::named("decimal")
        };
        args.finish()?;
        Some(match separator {
            Some(separator) => ContentItem::Counters(counter, separator, style),
            None => ContentItem::Counter(counter, style),
        })
    })
}

impl Parse for Content<SpecifiedImage> {
    fn parse(p: &mut Parser<'_>, cx: &ParseContext) -> Option<Self> {
        if p.keyword("normal") {
            return Some(Content::Normal);
        }
        if p.keyword("none") {
            return Some(Content::None);
        }
        let text = |p: &mut Parser<'_>| p.string().map(|t| ContentItem::Text(t.into()));
        let items = p.sequence(|p| {
            if let Some(item) = text(p) {
                return Some(item);
            }
            if let Some(quote) = ContentQuote::parse(p, cx) {
                return Some(ContentItem::Quote(quote));
            }
            counter(p, cx).or_else(|| {
                matches!(p.peek(), Some(Token::Function(_) | Token::Url(_)))
                    .then(|| Image::parse(p, cx))?
                    .map(ContentItem::Image)
            })
        })?;
        let alt = if p.delim('/') { p.sequence(|p| text(p).or_else(|| counter(p, cx)))? } else { Vec::new() };
        Some(Content::Items { items, alt })
    }
}

impl<I: ToCss> ToCss for ContentItem<I> {
    fn to_css(&self, w: &mut CssWriter) {
        let style = |w: &mut CssWriter, style: &CounterStyle| {
            if !style.is("decimal") {
                w.raw(", ");
                style.to_css(w);
            }
            w.char(')');
        };
        match self {
            ContentItem::Text(text) => w.string(text),
            ContentItem::Image(image) => image.to_css(w),
            ContentItem::Counter(name, counter_style) => {
                w.raw("counter(");
                name.to_css(w);
                style(w, counter_style);
            }
            ContentItem::Counters(name, separator, counter_style) => {
                w.raw("counters(");
                name.to_css(w);
                w.raw(", ");
                w.string(separator);
                style(w, counter_style);
            }
            ContentItem::Quote(quote) => quote.to_css(w),
        }
    }
}

impl<I: ToCss> ToCss for Content<I> {
    fn to_css(&self, w: &mut CssWriter) {
        match self {
            Content::Normal => w.raw("normal"),
            Content::None => w.raw("none"),
            Content::Items { items, alt } => {
                w.list(items, " ");
                if !alt.is_empty() {
                    w.raw(" / ");
                    w.list(alt, " ");
                }
            }
        }
    }
}

impl ToComputed for Content<SpecifiedImage> {
    type Computed = Content;
    fn to_computed(&self, cx: &ComputeContext<'_>) -> Content {
        let (items, alt) = match self {
            Content::Normal => return Content::Normal,
            Content::None => return Content::None,
            Content::Items { items, alt } => (items, alt),
        };
        let compute = |items: &[ContentItem<SpecifiedImage>], join: bool| {
            let mut out: Vec<ContentItem> = Vec::with_capacity(items.len());
            for item in items {
                let item = match item {
                    ContentItem::Text(text) => match out.last_mut() {
                        Some(ContentItem::Text(previous)) if join => {
                            *previous = format!("{previous}{text}").into();
                            continue;
                        }
                        _ => ContentItem::Text(text.clone()),
                    },
                    ContentItem::Image(image) => ContentItem::Image(image.to_computed(cx)),
                    ContentItem::Counter(name, style) => ContentItem::Counter(name.clone(), style.clone()),
                    ContentItem::Counters(name, separator, style) => {
                        ContentItem::Counters(name.clone(), separator.clone(), style.clone())
                    }
                    ContentItem::Quote(quote) => ContentItem::Quote(*quote),
                };
                out.push(item);
            }
            out
        };
        // Los textos seguidos se juntan, salvo en la alternativa.
        Content::Items { items: compute(items, true), alt: compute(alt, false) }
    }
}

impl Animate for Content {
    fn animate(&self, to: &Self, _: Blend) -> Option<Self> {
        (self == to).then(|| self.clone())
    }
}

impl Magnify for Content {
    fn magnify(&mut self, factor: f32) {
        let Content::Items { items, .. } = self else { return };
        for item in items {
            if let ContentItem::Image(image) = item {
                image.magnify(factor);
            }
        }
    }
}
