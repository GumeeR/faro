//! Tablas y algoritmos de Unicode.
//!
//! - **Propiedades** de cada carácter: [`general_category`], [`script`], [`script_extensions`], [`bidi_class`], [`joining_type`],
//!   [`east_asian_width`], [`combining_class`], y las de sí o no con [`has_property`]. [`property_set`] da el conjunto entero de
//!   `\p{…}`, que es lo que necesitan las expresiones regulares.
//! - **Dónde cortar**: líneas ([`line_breaks`]), grafemas ([`next_grapheme`], [`graphemes`]) y palabras ([`words`]).
//! - **Sentido del texto**: [`bidi_levels`] y [`visual_order`].
//! - **Transformar**: [`normalize`], [`uppercase`], [`lowercase`], [`capitalize_word`] y [`fold`].
//! - **Ordenar**: [`Collator`].
//!
//! ```
//! use faro_unicode::{CaseLanguage, Collator, Script, graphemes, nfc, script, uppercase};
//!
//! assert_eq!(graphemes("🇪🇸 año").count(), 5);
//! assert_eq!(nfc("an\u{303}o"), "año");
//! assert_eq!(uppercase("straße", CaseLanguage::Other), "STRASSE");
//! assert_eq!(script('я'), Script::Cyrillic);
//! assert!(Collator::default().compare("nube", "ñu").is_lt());
//! ```
//!
//! Las tablas son de Unicode 18 y las genera `herramientas/unicode_tablas.mjs` a partir de Node y de la ICU de macOS. Las propiedades que
//! Node no enseña de los caracteres nuevos de esa versión (cortes de línea, bidi, anchura) se deducen de las demás.
//!
//! # Lo que no hace
//!
//! - No tiene diccionarios. El tailandés, el lao, el jemer y el birmano no separan las palabras con espacios, y aquí sus líneas solo se
//!   cortan en los espacios y signos que haya; los navegadores encuentran las palabras con una lista. Por lo mismo, [`words`] da el
//!   chino y el japonés letra a letra.
//! - El orden alfabético es el común, más la `ñ` del español. No conoce el propio de otros idiomas, como el sueco, que pone la `å` al
//!   final, ni ordena los ideogramas por pronunciación o por trazos.
//! - No parte el texto en frases ni pone guiones al final de la línea.

mod bidi;
mod case;
mod collate;
mod grapheme;
mod linebreak;
mod normalize;
mod properties;
mod sets;
mod tables;
mod word;

pub use bidi::{BaseDirection, bidi_levels, first_strong_direction, visual_order};
pub use case::{
    CaseLanguage, capitalize_word, fold, fold_simple, lowercase, to_lower, to_upper, unfold_simple, uppercase,
};
pub use collate::{Collator, Sensitivity};
pub use grapheme::{graphemes, next_grapheme, previous_grapheme};
pub use linebreak::{LineBreak, LineBreakOptions, Strictness, WordBreak, line_breaks, line_breaks_in_language};
pub use normalize::{Form, compose_pair, is_normalized, nfc, nfd, nfkc, nfkd, normalize};
pub use properties::{
    bidi_class, combining_class, east_asian_width, general_category, has_property, is_id_continue, is_id_start,
    joining_type, mirrored, script, script_extensions,
};
pub use sets::{CodePointSet, StringSet, property_set, string_property};
pub use tables::{BidiClass, Category, JoiningType, Property, Script, Width};
pub use word::{WordSegment, words};
