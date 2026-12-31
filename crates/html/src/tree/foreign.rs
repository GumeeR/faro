//! SVG y MathML dentro de HTML.

use std::cmp::Ordering;

use faro_dom::{Attr, Document, Name, Namespace, NodeId, QualName, names};

use super::Flow::{self, Done};
use super::stack::{Open, Space};
use super::{Builder, MAX_DEPTH, StartTag, Token, is_blank};

impl Builder<'_> {
    /// «The rules for parsing tokens in foreign content».
    pub(super) fn foreign_content(&mut self, token: &mut Token) -> Flow {
        match token {
            Token::Null => {
                self.insert_text("\u{fffd}");
                Done
            }
            Token::Space(text) | Token::Text(text) => {
                self.insert_text(text);
                self.s.frameset_ok = self.s.frameset_ok && is_blank(text);
                Done
            }
            Token::Comment(data) => self.insert_comment(data),
            Token::Instruction(target, data) => self.insert_instruction(target, data),
            Token::Start(tag) if breaks_out(tag) => self.leave_foreign(token),
            Token::Start(tag) => {
                let space = self.s.adjusted_current().map_or(Space::Html, |open| open.space);
                self.insert_foreign(tag, space);
                Done
            }
            Token::End(names::BR | names::P) => self.leave_foreign(token),
            Token::End(name) => {
                // La norma compara sin distinguir mayúsculas. Chromium corrige el nombre como en las de apertura, y se nota: dentro de
                // `<math>` no lo hace, y ahí `</foreignObject>` no cierra nada.
                if self.s.adjusted_current().is_some_and(|open| open.space == Space::Svg) {
                    *name = adjust(name, &SVG_TAGS);
                }
                let name = name.clone();
                self.end_in_foreign(&name, token)
            }
            Token::Doctype(_) | Token::Eof => Done,
        }
    }

    /// Una etiqueta que es claramente de HTML cierra el dibujo o la fórmula, que alguien habrá olvidado cerrar.
    fn leave_foreign(&mut self, token: &mut Token) -> Flow {
        while self.s.stack.current().is_some_and(|open| {
            open.space != Space::Html && !open.is_html_integration_point() && !open.is_text_integration_point()
        }) {
            self.pop();
        }
        self.by_mode(token)
    }

    fn end_in_foreign(&mut self, name: &Name, token: &mut Token) -> Flow {
        let is_script = |open: &Open| open.space == Space::Svg && open.name == names::SCRIPT;
        if *name == names::SCRIPT && self.s.stack.current().is_some_and(is_script) {
            if let Some(script) = self.pop() {
                self.run_script(script.id);
            }
            return Done;
        }
        for index in (0..self.s.stack.len()).rev() {
            let open = &self.s.stack.as_slice()[index];
            // La norma no llega a mirar la raíz. Los navegadores sí, y se nota en `svg.innerHTML = '<b></b>'`.
            if open.space == Space::Html {
                return self.by_mode(token);
            }
            if open.name == *name {
                self.pop_to(index);
                return Done;
            }
        }
        Done
    }

    /// «Insert a foreign element», con los nombres como se escriben en SVG y MathML.
    pub(super) fn insert_foreign(&mut self, tag: &mut StartTag, space: Space) {
        let name = if space == Space::Svg { adjust(&tag.name, &SVG_TAGS) } else { tag.name.clone() };
        let attrs: Vec<Attr> =
            std::mem::take(&mut tag.attrs).into_iter().map(|attr| adjust_attribute(attr, space)).collect();
        let holds_html = space == Space::MathMl && name == names::ANNOTATION_XML && encodes_html(&attrs);
        let namespace = if space == Space::Svg { Namespace::Svg } else { Namespace::MathMl };
        let id = self.doc.create_element_in(
            self.s.document,
            QualName { namespace, prefix: None, local: name.clone() },
            attrs,
        );
        let is_script = space == Space::Svg && name == names::SCRIPT;
        if is_script {
            self.mark_script(id);
        }
        if tag.self_closing {
            self.insert_leaf(id);
            if is_script {
                self.run_script(id);
            }
        } else {
            self.insert_at(self.place(MAX_DEPTH), id);
            self.s.stack.push(Open { id, space, name, contents: None, holds_html });
        }
    }
}

/// El elemento de contexto de un fragmento, como si lo hubiera abierto el analizador. Nada si no es de HTML, SVG ni MathML: entonces todo se
/// trata como HTML.
pub(super) fn open_existing(doc: &Document, id: NodeId) -> Option<Open> {
    let element = doc.element(id)?;
    let space = match element.namespace() {
        Namespace::Html => Space::Html,
        Namespace::Svg => Space::Svg,
        Namespace::MathMl => Space::MathMl,
        _ => return None,
    };
    let name = element.local_name().clone();
    let holds_html = space == Space::MathMl && name == names::ANNOTATION_XML && encodes_html(element.attrs());
    Some(Open { id, space, name, contents: None, holds_html })
}

fn encodes_html(attrs: &[Attr]) -> bool {
    let encoding = attrs.iter().find(|attr| *attr.local_name() == names::ENCODING).map(Attr::value);
    encoding.is_some_and(|e| e.eq_ignore_ascii_case("text/html") || e.eq_ignore_ascii_case("application/xhtml+xml"))
}

fn breaks_out(tag: &StartTag) -> bool {
    match tag.name {
        names::B
        | names::BIG
        | names::BLOCKQUOTE
        | names::BODY
        | names::BR
        | names::CENTER
        | names::CODE
        | names::DD
        | names::DIV
        | names::DL
        | names::DT
        | names::EM
        | names::EMBED
        | names::H1
        | names::H2
        | names::H3
        | names::H4
        | names::H5
        | names::H6
        | names::HEAD
        | names::HR
        | names::I
        | names::IMG
        | names::LI
        | names::LISTING
        | names::MENU
        | names::META
        | names::NOBR
        | names::OL
        | names::P
        | names::PRE
        | names::RUBY
        | names::S
        | names::SMALL
        | names::SPAN
        | names::STRONG
        | names::STRIKE
        | names::SUB
        | names::SUP
        | names::TABLE
        | names::TT
        | names::U
        | names::UL
        | names::VAR => true,
        // SVG tiene su propio `<font>`: solo es el de HTML si lleva sus atributos.
        names::FONT => [names::COLOR, names::FACE, names::SIZE].iter().any(|name| tag.attr(name).is_some()),
        _ => false,
    }
}

/// Nombres de elementos de SVG con mayúsculas, por orden de su forma en minúsculas.
const SVG_TAGS: [&str; 37] = [
    "altGlyph",
    "altGlyphDef",
    "altGlyphItem",
    "animateColor",
    "animateMotion",
    "animateTransform",
    "clipPath",
    "feBlend",
    "feColorMatrix",
    "feComponentTransfer",
    "feComposite",
    "feConvolveMatrix",
    "feDiffuseLighting",
    "feDisplacementMap",
    "feDistantLight",
    "feDropShadow",
    "feFlood",
    "feFuncA",
    "feFuncB",
    "feFuncG",
    "feFuncR",
    "feGaussianBlur",
    "feImage",
    "feMerge",
    "feMergeNode",
    "feMorphology",
    "feOffset",
    "fePointLight",
    "feSpecularLighting",
    "feSpotLight",
    "feTile",
    "feTurbulence",
    "foreignObject",
    "glyphRef",
    "linearGradient",
    "radialGradient",
    "textPath",
];

/// Lo mismo con los atributos.
const SVG_ATTRIBUTES: [&str; 58] = [
    "attributeName",
    "attributeType",
    "baseFrequency",
    "baseProfile",
    "calcMode",
    "clipPathUnits",
    "diffuseConstant",
    "edgeMode",
    "filterUnits",
    "glyphRef",
    "gradientTransform",
    "gradientUnits",
    "kernelMatrix",
    "kernelUnitLength",
    "keyPoints",
    "keySplines",
    "keyTimes",
    "lengthAdjust",
    "limitingConeAngle",
    "markerHeight",
    "markerUnits",
    "markerWidth",
    "maskContentUnits",
    "maskUnits",
    "numOctaves",
    "pathLength",
    "patternContentUnits",
    "patternTransform",
    "patternUnits",
    "pointsAtX",
    "pointsAtY",
    "pointsAtZ",
    "preserveAlpha",
    "preserveAspectRatio",
    "primitiveUnits",
    "refX",
    "refY",
    "repeatCount",
    "repeatDur",
    "requiredExtensions",
    "requiredFeatures",
    "specularConstant",
    "specularExponent",
    "spreadMethod",
    "startOffset",
    "stdDeviation",
    "stitchTiles",
    "surfaceScale",
    "systemLanguage",
    "tableValues",
    "targetX",
    "targetY",
    "textLength",
    "viewBox",
    "viewTarget",
    "xChannelSelector",
    "yChannelSelector",
    "zoomAndPan",
];

/// Devuelve las mayúsculas a un nombre que las perdió en el tokenizador.
fn adjust(name: &Name, table: &[&str]) -> Name {
    let compare =
        |candidate: &&str| -> Ordering { candidate.bytes().map(|b| b.to_ascii_lowercase()).cmp(name.bytes()) };
    table.binary_search_by(compare).map_or_else(|_| name.clone(), |index| Name::new(table[index]))
}

fn adjust_attribute(attr: Attr, space: Space) -> Attr {
    let name = attr.local_name();
    if name.starts_with('x')
        && let Some(name) = foreign_attribute(name)
    {
        return Attr::with_name(name, attr.value());
    }
    let adjusted = match space {
        Space::Svg => adjust(name, &SVG_ATTRIBUTES),
        _ if *name == "definitionurl" => names::DEFINITION_URL,
        _ => return attr,
    };
    if adjusted == *name { attr } else { Attr::new(adjusted, attr.value()) }
}

/// Los únicos atributos con prefijo que HTML entiende. En cualquier otro, los dos puntos son una letra más.
fn foreign_attribute(name: &str) -> Option<QualName> {
    let (namespace, prefix, local) = match name {
        "xlink:actuate" | "xlink:arcrole" | "xlink:href" | "xlink:role" | "xlink:show" | "xlink:title"
        | "xlink:type" => (Namespace::XLink, Some(names::XLINK), &name[6..]),
        "xml:lang" | "xml:space" => (Namespace::Xml, Some(names::XML), &name[4..]),
        "xmlns" => (Namespace::Xmlns, None, name),
        "xmlns:xlink" => (Namespace::Xmlns, Some(names::XMLNS), &name[6..]),
        _ => return None,
    };
    Some(QualName { namespace, prefix, local: Name::new(local) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn las_tablas_de_nombres_estan_ordenadas() {
        for table in [&SVG_TAGS[..], &SVG_ATTRIBUTES[..]] {
            assert!(table.windows(2).all(|w| w[0].to_ascii_lowercase() < w[1].to_ascii_lowercase()));
            for name in table {
                assert_eq!(adjust(&Name::new(&name.to_ascii_lowercase()), table), *name);
            }
        }
        assert_eq!(adjust(&names::RECT, &SVG_TAGS), names::RECT);
    }
}
