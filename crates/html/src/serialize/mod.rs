//! Del árbol al texto: como HTML, lo que devuelve `innerHTML`, y como XML, lo que devuelve `XMLSerializer`.

mod html;
mod xml;

pub use html::{Serializer, serialize, serialize_outer};
pub use xml::serialize_xml;

/// Añade `text` a `out` cambiando cada carácter al que `escape` le encuentre sustituto. Solo se le pregunta por los que `matters` dice que
/// pueden tenerlo: casi todo el texto se copia de una vez.
fn push_escaped(out: &mut String, text: &str, matters: fn(char) -> bool, escape: fn(char) -> &'static str) {
    let mut copied = 0;
    for (at, c) in text.match_indices(matters) {
        out.push_str(&text[copied..at]);
        out.push_str(c.chars().next().map_or("", escape));
        copied = at + c.len();
    }
    out.push_str(&text[copied..]);
}
