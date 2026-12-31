//! De los nombres que escribe la gente a las propiedades.

use faro_base::hash::HashMap;
use std::sync::LazyLock;

use super::{LonghandId, ShorthandId};

/// Propiedad que se puede nombrar en una declaración.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PropertyName {
    /// Una larga.
    Longhand(LonghandId),
    /// Una abreviada.
    Shorthand(ShorthandId),
    /// `all`: todas las largas menos `direction` y `unicode-bidi`.
    All,
}

/// Nombres antiguos y el de la propiedad que los sustituye. Los que solo añaden `-webkit-` delante van en [`PREFIXED`].
const RENAMED: &[(&str, &str)] = &[
    ("-epub-caption-side", "caption-side"),
    ("-epub-text-combine", "-webkit-text-combine"),
    ("-epub-text-emphasis", "text-emphasis"),
    ("-epub-text-emphasis-color", "text-emphasis-color"),
    ("-epub-text-emphasis-style", "text-emphasis-style"),
    ("-epub-text-orientation", "-webkit-text-orientation"),
    ("-epub-text-transform", "text-transform"),
    ("-epub-word-break", "word-break"),
    ("-epub-writing-mode", "-webkit-writing-mode"),
    ("-webkit-border-after", "border-block-end"),
    ("-webkit-border-after-color", "border-block-end-color"),
    ("-webkit-border-after-style", "border-block-end-style"),
    ("-webkit-border-after-width", "border-block-end-width"),
    ("-webkit-border-before", "border-block-start"),
    ("-webkit-border-before-color", "border-block-start-color"),
    ("-webkit-border-before-style", "border-block-start-style"),
    ("-webkit-border-before-width", "border-block-start-width"),
    ("-webkit-border-end", "border-inline-end"),
    ("-webkit-border-end-color", "border-inline-end-color"),
    ("-webkit-border-end-style", "border-inline-end-style"),
    ("-webkit-border-end-width", "border-inline-end-width"),
    ("-webkit-border-start", "border-inline-start"),
    ("-webkit-border-start-color", "border-inline-start-color"),
    ("-webkit-border-start-style", "border-inline-start-style"),
    ("-webkit-border-start-width", "border-inline-start-width"),
    ("-webkit-border-image", "border-image"),
    ("-webkit-logical-height", "block-size"),
    ("-webkit-logical-width", "inline-size"),
    ("-webkit-margin-after", "margin-block-end"),
    ("-webkit-margin-before", "margin-block-start"),
    ("-webkit-margin-end", "margin-inline-end"),
    ("-webkit-margin-start", "margin-inline-start"),
    ("-webkit-max-logical-height", "max-block-size"),
    ("-webkit-max-logical-width", "max-inline-size"),
    ("-webkit-min-logical-height", "min-block-size"),
    ("-webkit-min-logical-width", "min-inline-size"),
    ("-webkit-padding-after", "padding-block-end"),
    ("-webkit-padding-before", "padding-block-start"),
    ("-webkit-padding-end", "padding-inline-end"),
    ("-webkit-padding-start", "padding-inline-start"),
    ("grid-column-gap", "column-gap"),
    ("grid-gap", "gap"),
    ("grid-row-gap", "row-gap"),
    ("word-wrap", "overflow-wrap"),
];

/// Propiedades que también se pueden escribir con `-webkit-` delante.
const PREFIXED: &[&str] = &[
    "align-content",
    "align-items",
    "align-self",
    "animation",
    "animation-delay",
    "animation-direction",
    "animation-duration",
    "animation-fill-mode",
    "animation-iteration-count",
    "animation-name",
    "animation-play-state",
    "animation-timing-function",
    "appearance",
    "backface-visibility",
    "background-clip",
    "background-origin",
    "border-bottom-left-radius",
    "border-bottom-right-radius",
    "border-radius",
    "border-top-left-radius",
    "border-top-right-radius",
    "box-decoration-break",
    "box-shadow",
    "box-sizing",
    "clip-path",
    "column-count",
    "column-gap",
    "column-rule",
    "column-rule-color",
    "column-rule-style",
    "column-rule-width",
    "column-span",
    "column-width",
    "columns",
    "filter",
    "flex",
    "flex-basis",
    "flex-direction",
    "flex-flow",
    "flex-grow",
    "flex-shrink",
    "flex-wrap",
    "font-feature-settings",
    "hyphenate-character",
    "justify-content",
    "mask",
    "mask-clip",
    "mask-composite",
    "mask-image",
    "mask-origin",
    "mask-position",
    "mask-repeat",
    "mask-size",
    "opacity",
    "order",
    "perspective",
    "perspective-origin",
    "print-color-adjust",
    "shape-image-threshold",
    "shape-margin",
    "shape-outside",
    "text-emphasis",
    "text-emphasis-color",
    "text-emphasis-position",
    "text-emphasis-style",
    "text-size-adjust",
    "transform",
    "transform-origin",
    "transform-style",
    "transition",
    "transition-delay",
    "transition-duration",
    "transition-property",
    "transition-timing-function",
    "user-select",
];

static NAMES: LazyLock<HashMap<&'static str, (PropertyName, bool)>> = LazyLock::new(|| {
    let mut names: HashMap<&'static str, (PropertyName, bool)> = HashMap::default();
    names.extend(LonghandId::ALL.iter().map(|id| (id.name(), (PropertyName::Longhand(*id), false))));
    names.extend(ShorthandId::ALL.iter().map(|id| (id.name(), (PropertyName::Shorthand(*id), false))));
    names.insert("all", (PropertyName::All, false));
    for (old, new) in RENAMED {
        let (name, _) = names[new];
        names.insert(old, (name, old.starts_with("-webkit-")));
    }
    for name in PREFIXED {
        let (property, _) = names[name];
        // Se construye una vez y dura lo que el programa.
        names.insert(String::leak(format!("-webkit-{name}")), (property, true));
    }
    names
});

impl PropertyName {
    /// La propiedad que se llama así, y si el nombre es uno antiguo con prefijo. No distingue mayúsculas.
    pub(crate) fn lookup(name: &str) -> Option<(PropertyName, bool)> {
        if let Some(found) = NAMES.get(name) {
            return Some(*found);
        }
        if name.bytes().any(|b| b.is_ascii_uppercase()) {
            NAMES.get(&*name.to_ascii_lowercase()).copied()
        } else {
            None
        }
    }

    /// La propiedad que se llama así, sin distinguir mayúsculas. También entiende los nombres antiguos.
    pub fn from_name(name: &str) -> Option<PropertyName> {
        PropertyName::lookup(name).map(|(name, _)| name)
    }

    /// Cómo se escribe.
    pub fn name(self) -> &'static str {
        match self {
            PropertyName::Longhand(id) => id.name(),
            PropertyName::Shorthand(id) => id.name(),
            PropertyName::All => "all",
        }
    }
}

/// Verdadero si hay una propiedad con ese nombre, en minúsculas.
pub(crate) fn is_property_name(name: &str) -> bool {
    NAMES.contains_key(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn todos_los_nombres_antiguos_llevan_a_alguna_parte() {
        assert_eq!(PropertyName::from_name("-WebKit-Margin-Start"), PropertyName::from_name("margin-inline-start"));
        assert_eq!(PropertyName::lookup("-webkit-transform"), PropertyName::from_name("transform").map(|p| (p, true)));
        assert_eq!(PropertyName::from_name("word-wrap").map(PropertyName::name), Some("overflow-wrap"));
        assert_eq!(PropertyName::from_name("-webkit-width"), None);
        assert_eq!(PropertyName::from_name("--x"), None);
    }
}
