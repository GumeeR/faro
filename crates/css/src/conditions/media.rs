//! Consultas de medios (Media Queries 4): `screen and (min-width: 400px)`.

use std::fmt::{self, Display, Formatter};

use faro_base::Size;

use super::features::{Actual, Feature, FeatureTable, Kind};
use super::{Condition, Enclosed, Truth};
use crate::context::{ComputeContext, with_initial_context};
use crate::syntax::{Parser, with_parser};
use crate::values::Identifier;

/// Para qué se prepara la página.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MediaType {
    /// Una pantalla.
    #[default]
    Screen,
    /// Papel.
    Print,
}

/// Dónde se enseña la página y qué prefiere quien la mira.
#[derive(Debug, Clone, PartialEq)]
pub struct Device {
    /// Tamaño de la ventana en píxeles CSS.
    pub viewport: Size,
    /// Tamaño de la pantalla en píxeles CSS.
    pub screen: Size,
    /// Píxeles de la pantalla por píxel CSS.
    pub device_pixel_ratio: f32,
    /// Pantalla o papel.
    pub media_type: MediaType,
    /// Prefiere los colores oscuros.
    pub dark: bool,
    /// Prefiere que las cosas se muevan lo menos posible.
    pub reduced_motion: bool,
    /// Se maneja con el dedo, y no con un ratón.
    pub touch: bool,
    /// Se ejecutan guiones.
    pub scripting: bool,
    /// La ventana ocupa toda la pantalla.
    pub full_screen: bool,
}

impl Device {
    /// Una ventana de ese tamaño en un ordenador corriente.
    pub fn new(viewport: Size) -> Device {
        Device {
            viewport,
            screen: viewport,
            device_pixel_ratio: 1.0,
            media_type: MediaType::Screen,
            dark: false,
            reduced_motion: false,
            touch: false,
            scripting: true,
            full_screen: false,
        }
    }

    /// Lo que vale una característica.
    fn feature(&self, name: &str) -> Option<Actual> {
        let ratio = |size: Size| Actual::Ratio(f64::from(size.width), f64::from(size.height));
        let word = |yes: bool, a: &'static str, b: &'static str| Actual::Word(if yes { a } else { b });
        let printing = self.media_type == MediaType::Print;
        Some(match name {
            "width" => Actual::Px(self.viewport.width.into()),
            "height" => Actual::Px(self.viewport.height.into()),
            "aspect-ratio" => ratio(self.viewport),
            "orientation" => word(self.viewport.height >= self.viewport.width, "portrait", "landscape"),
            "device-width" => Actual::Px(self.screen.width.into()),
            "device-height" => Actual::Px(self.screen.height.into()),
            "device-aspect-ratio" => ratio(self.screen),
            "resolution" => Actual::Dppx(self.device_pixel_ratio.into()),
            "-webkit-device-pixel-ratio" => Actual::Number(self.device_pixel_ratio.into()),
            "-webkit-transform-3d" => Actual::Number(1.0),
            "color" => Actual::Number(8.0),
            "color-index" | "monochrome" | "grid" => Actual::Number(0.0),
            "horizontal-viewport-segments" | "vertical-viewport-segments" => Actual::Number(1.0),
            "device-posture" => Actual::Word("continuous"),
            "update" => word(printing, "none", "fast"),
            // Cómo barre la imagen un televisor de tubo. Una pantalla de ordenador, de ninguna de las dos maneras.
            "scan" => Actual::Word("none"),
            "overflow-block" => word(printing, "paged", "scroll"),
            "overflow-inline" => word(printing, "none", "scroll"),
            "hover" | "any-hover" => word(self.touch, "none", "hover"),
            "pointer" | "any-pointer" => word(self.touch, "coarse", "fine"),
            "color-gamut" => Actual::Word("srgb"),
            "dynamic-range" => Actual::Word("standard"),
            "display-mode" => word(self.full_screen, "fullscreen", "browser"),
            "prefers-color-scheme" => word(self.dark, "dark", "light"),
            "prefers-reduced-motion" => word(self.reduced_motion, "reduce", "no-preference"),
            "prefers-reduced-transparency" | "prefers-contrast" => Actual::Word("no-preference"),
            "forced-colors" => Actual::Word("none"),
            "scripting" => word(self.scripting, "enabled", "none"),
            _ => return None,
        })
    }
}

const FEATURES: &FeatureTable = &[
    ("width", Kind::Length),
    ("height", Kind::Length),
    ("aspect-ratio", Kind::Ratio),
    ("orientation", Kind::Words(&["portrait", "landscape"])),
    ("device-width", Kind::Length),
    ("device-height", Kind::Length),
    ("device-aspect-ratio", Kind::Ratio),
    ("resolution", Kind::Resolution),
    ("-webkit-device-pixel-ratio", Kind::Number),
    ("-webkit-transform-3d", Kind::Flag),
    ("color", Kind::Integer),
    ("color-index", Kind::Integer),
    ("monochrome", Kind::Integer),
    ("grid", Kind::Flag),
    ("horizontal-viewport-segments", Kind::Integer),
    ("vertical-viewport-segments", Kind::Integer),
    ("device-posture", Kind::Words(&["continuous", "folded"])),
    ("update", Kind::Words(&["none", "slow", "fast"])),
    ("scan", Kind::Words(&["interlace", "progressive"])),
    ("overflow-block", Kind::Words(&["none", "scroll", "paged"])),
    ("overflow-inline", Kind::Words(&["none", "scroll"])),
    ("hover", Kind::Words(&["none", "hover"])),
    ("any-hover", Kind::Words(&["none", "hover"])),
    ("pointer", Kind::Words(&["none", "coarse", "fine"])),
    ("any-pointer", Kind::Words(&["none", "coarse", "fine"])),
    ("color-gamut", Kind::Words(&["srgb", "p3", "rec2020"])),
    ("dynamic-range", Kind::Words(&["standard", "high"])),
    (
        "display-mode",
        Kind::Words(&[
            "fullscreen",
            "standalone",
            "minimal-ui",
            "browser",
            "window-controls-overlay",
            "picture-in-picture",
            "tabbed",
            "unframed",
        ]),
    ),
    ("prefers-color-scheme", Kind::Words(&["light", "dark"])),
    ("prefers-reduced-motion", Kind::Words(&["no-preference", "reduce"])),
    ("prefers-reduced-transparency", Kind::Words(&["no-preference", "reduce"])),
    ("prefers-contrast", Kind::Words(&["no-preference", "more", "less", "custom"])),
    ("forced-colors", Kind::Words(&["none", "active"])),
    ("scripting", Kind::Words(&["none", "initial-only", "enabled"])),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Qualifier {
    Not,
    /// No significa nada: existe para que los navegadores de los noventa se saltaran la consulta.
    Only,
}

/// Una sola consulta: `not screen and (color)`.
#[derive(Debug, Clone, PartialEq)]
struct MediaQuery {
    qualifier: Option<Qualifier>,
    /// `None` si solo hay una condición, que vale para cualquier medio.
    media_type: Option<Box<str>>,
    condition: Option<Condition<Feature>>,
}

/// Una característica entre paréntesis. Las consultas de medios no tienen funciones.
fn leaf(enclosed: Enclosed<'_>) -> Option<Feature> {
    match enclosed {
        Enclosed::Parentheses(inside) => Feature::parse(inside, FEATURES),
        Enclosed::Function(..) => None,
    }
}

impl MediaQuery {
    /// En lo que se convierte una consulta mal escrita: algo que nunca se cumple.
    fn never() -> MediaQuery {
        MediaQuery { qualifier: Some(Qualifier::Not), media_type: Some("all".into()), condition: None }
    }

    fn parse(p: Parser<'_>) -> Option<MediaQuery> {
        if let Some(condition) = Condition::parse(p, &mut leaf) {
            return Some(MediaQuery { qualifier: None, media_type: None, condition: Some(condition) });
        }
        let mut p = p;
        let qualifier = if p.keyword("not") {
            Some(Qualifier::Not)
        } else if p.keyword("only") {
            Some(Qualifier::Only)
        } else {
            None
        };
        let media_type = p.ident()?.to_ascii_lowercase();
        if matches!(&*media_type, "not" | "only" | "and" | "or" | "layer") {
            return None;
        }
        let condition = if p.is_done() {
            None
        } else {
            p.keyword("and").then_some(())?;
            Some(Condition::parse_until(&mut p, &mut leaf, false)?)
        };
        p.finish()?;
        Some(MediaQuery { qualifier, media_type: Some(media_type.into()), condition })
    }

    fn matches(&self, device: &Device, cx: &ComputeContext<'_>) -> bool {
        let right_type = self.media_type.as_deref().is_none_or(|name| match name {
            "all" => true,
            "screen" => device.media_type == MediaType::Screen,
            "print" => device.media_type == MediaType::Print,
            _ => false,
        });
        let evaluate = |feature: &Feature| feature.evaluate(device.feature(feature.name()), cx);
        let condition = self.condition.as_ref().map_or(Truth::True, |condition| condition.evaluate(&mut { evaluate }));
        match self.qualifier {
            // Lo que no se sabe tampoco se cumple negado.
            Some(Qualifier::Not) => !right_type || condition == Truth::False,
            Some(Qualifier::Only) | None => right_type && condition.is_true(),
        }
    }
}

impl Display for MediaQuery {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        // Con una condición detrás, un `all` a secas no dice nada.
        let implied = self.qualifier.is_none() && self.condition.is_some();
        let media_type = self.media_type.as_deref().filter(|name| !(implied && *name == "all"));
        match self.qualifier {
            Some(Qualifier::Not) => f.write_str("not ")?,
            Some(Qualifier::Only) => f.write_str("only ")?,
            None => {}
        }
        if let Some(name) = media_type {
            Identifier(name).fmt(f)?;
        }
        match &self.condition {
            Some(condition) if media_type.is_some() => write!(f, " and {condition}"),
            Some(condition) => condition.fmt(f),
            None => Ok(()),
        }
    }
}

/// Lista de consultas de medios. Se cumple si lo hace alguna, o si no hay ninguna.
///
/// ```
/// use faro_base::Size;
/// use faro_css::{Device, MediaList};
///
/// let device = Device::new(Size { width: 800.0, height: 600.0 });
/// let list = MediaList::parse("print, SCREEN and (400px<=width<=900px)");
/// assert_eq!(list.to_string(), "print, screen and (400px <= width <= 900px)");
/// assert!(list.matches(&device));
/// ```
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MediaList(Vec<MediaQuery>);

impl MediaList {
    /// Analiza una lista. Las consultas mal escritas se quedan en `not all`.
    pub fn parse(text: &str) -> MediaList {
        with_parser(text, |p| MediaList::from_parser(*p))
    }

    pub(crate) fn from_parser(p: Parser<'_>) -> MediaList {
        if p.is_done() {
            return MediaList::default();
        }
        let query = |part| MediaQuery::parse(part).unwrap_or_else(MediaQuery::never);
        MediaList(p.split_commas().into_iter().map(query).collect())
    }

    /// Lo que va dentro de `media()` en un `if()`: una condición sin tipo de medio, o una característica sin sus paréntesis.
    pub(crate) fn from_test(p: Parser<'_>) -> Option<MediaList> {
        let condition = Feature::parse(p, FEATURES).map(Condition::Leaf).or_else(|| Condition::parse(p, &mut leaf))?;
        Some(MediaList(vec![MediaQuery { qualifier: None, media_type: None, condition: Some(condition) }]))
    }

    /// Verdadero si se cumple.
    pub fn matches(&self, device: &Device) -> bool {
        self.0.is_empty() || with_initial_context(device, |cx| self.0.iter().any(|query| query.matches(device, cx)))
    }

    /// Cuántas consultas hay.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Verdadero si no hay ninguna.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Texto de una de las consultas.
    pub fn item(&self, index: usize) -> Option<String> {
        self.0.get(index).map(ToString::to_string)
    }

    /// Añade una consulta al final, quitando la que hubiera igual. No hace nada si el texto es una lista.
    pub fn append(&mut self, text: &str) {
        if let Some(query) = single(text) {
            self.0.retain(|known| *known != query);
            self.0.push(query);
        }
    }

    /// Quita una consulta. Devuelve si estaba.
    pub fn delete(&mut self, text: &str) -> bool {
        let before = self.0.len();
        if let Some(query) = single(text) {
            self.0.retain(|known| *known != query);
        }
        self.0.len() != before
    }
}

/// La única consulta de un texto.
fn single(text: &str) -> Option<MediaQuery> {
    let mut list = MediaList::parse(text);
    if list.0.len() == 1 { list.0.pop() } else { None }
}

impl Display for MediaList {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        self.0.iter().enumerate().try_for_each(|(i, query)| write!(f, "{}{query}", if i > 0 { ", " } else { "" }))
    }
}
