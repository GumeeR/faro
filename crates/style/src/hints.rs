//! Atributos que son estilo: `<table width=100 bgcolor=red>` (HTML §15 «Rendering» y SVG 2 §6.6).
//!
//! En la cascada van justo por debajo de las hojas de la página, así que cualquier regla los sustituye. Se escriben como declaraciones de CSS,
//! y así no hay otra lista de valores que mantener.

use faro_css::{DeclarationBlock, ParseContext};
use faro_dom::{Document, Element, Name, Namespace, NodeId, names};

/// Las declaraciones que equivalen a los atributos de un elemento. `None` si no tiene ninguna.
pub fn presentation(document: &Document, node: NodeId, cx: &ParseContext) -> Option<DeclarationBlock> {
    let element = document.element(node)?;
    let mut out = Hints { block: DeclarationBlock::default(), cx };
    match element.namespace() {
        Namespace::Html => html(document, node, element, &mut out),
        Namespace::Svg => {
            let mut cx = cx.clone();
            cx.svg_attribute = true;
            svg(element, &mut Hints { block: DeclarationBlock::default(), cx: &cx }, &mut out);
        }
        _ => {}
    }
    if let Some(lang) = element.attr_ns(&Namespace::Xml, "lang").or_else(|| element.attr(&names::LANG)) {
        let quoted = if lang.is_empty() { "auto".to_owned() } else { quoted(lang) };
        out.set("-webkit-locale", &quoted);
    }
    Some(out.block).filter(|block| !block.is_empty())
}

/// Verdadero si cambiar ese atributo de un elemento puede cambiar también lo que se deduce para sus descendientes.
pub fn reaches_descendants(document: &Document, node: NodeId, name: &Name) -> bool {
    let is_table = document.is_html(node, &names::TABLE);
    (is_table && matches!(*name, names::BORDER | names::CELLPADDING | names::RULES | names::BORDERCOLOR))
        || (document.is_html(node, &names::BODY) && matches!(*name, names::LINK | names::VLINK | names::ALINK))
}

struct Hints<'a> {
    block: DeclarationBlock,
    cx: &'a ParseContext,
}

impl Hints<'_> {
    fn set(&mut self, name: &str, value: &str) {
        if !value.is_empty() {
            self.block.set_property(name, value, false, self.cx);
        }
    }

    fn set_all(&mut self, names: &[&str], value: &str) {
        names.iter().for_each(|name| self.set(name, value));
    }

    /// Una medida: `100`, `50%`, `12.5abc`. Lo que no empieza por un número se ignora.
    fn length(&mut self, name: &str, value: Option<&str>) {
        if let Some(length) = value.and_then(dimension) {
            self.set(name, &length);
        }
    }

    fn color(&mut self, name: &str, value: Option<&str>) {
        if let Some(color) = value.and_then(legacy_color) {
            self.set(name, &color);
        }
    }

    fn background(&mut self, element: &Element) {
        self.color("background-color", element.attr(&names::BGCOLOR));
        if let Some(url) = element.attr(&names::BACKGROUND).filter(|url| !url.trim().is_empty()) {
            self.set("background-image", &format!("url({})", quoted(url.trim())));
        }
    }
}

fn html(document: &Document, node: NodeId, e: &Element, out: &mut Hints<'_>) {
    let align = e.attr(&names::ALIGN).unwrap_or("").to_ascii_lowercase();
    match *e.local_name() {
        names::BODY => {
            out.background(e);
            out.color("color", e.attr(&names::TEXT));
            for (attributes, properties) in [
                ([&names::MARGINHEIGHT, &names::TOPMARGIN], ["margin-top", "margin-bottom"]),
                ([&names::MARGINWIDTH, &names::LEFTMARGIN], ["margin-left", "margin-right"]),
            ] {
                if let Some(value) = attributes.iter().find_map(|a| e.attr(a)) {
                    properties.iter().for_each(|p| out.length(p, Some(value)));
                }
            }
        }
        names::A if e.has_attr(&names::HREF) => {
            let body = document.body(document.root()).and_then(|body| document.element(body));
            out.color("color", body.and_then(|body| body.attr(&names::LINK)));
        }
        names::TABLE => table(e, &align, out),
        names::TD | names::TH => {
            out.background(e);
            cell_align(&align, out);
            vertical_align(e, out);
            // Un ancho cero no quiere decir nada.
            out.length("width", e.attr(&names::WIDTH).filter(|v| !is_zero(v)));
            out.length("height", e.attr(&names::HEIGHT).filter(|v| !is_zero(v)));
            if e.has_attr(&names::NOWRAP) {
                out.set("white-space", "nowrap");
            }
            let table = document.ancestors(node).find(|a| document.is_html(*a, &names::TABLE));
            if let Some(table) = table.and_then(|table| document.element(table)) {
                cell_in_table(table, out);
            }
        }
        names::TR | names::THEAD | names::TBODY | names::TFOOT => {
            out.background(e);
            cell_align(&align, out);
            vertical_align(e, out);
            if *e.local_name() == names::TR {
                out.length("height", e.attr(&names::HEIGHT));
            }
        }
        names::COL | names::COLGROUP => {
            cell_align(&align, out);
            vertical_align(e, out);
            out.length("width", e.attr(&names::WIDTH));
        }
        names::CAPTION => match &*align {
            "bottom" => out.set("caption-side", "bottom"),
            "top" => out.set("caption-side", "top"),
            _ => {}
        },
        names::DIV | names::P => block_align(&align, out),
        names::BR => {
            let clear = e.attr(&names::CLEAR).unwrap_or("");
            out.set("clear", if clear.eq_ignore_ascii_case("all") { "both" } else { clear });
        }
        names::HR => rule(e, &align, out),
        names::FONT => font(e, out),
        names::IMG | names::IFRAME | names::VIDEO | names::OBJECT | names::EMBED | names::INPUT | names::CANVAS => {
            embedded(e, &align, out);
        }
        names::UL | names::OL | names::LI => list(e, out),
        names::PRE if e.has_attr(&names::WRAP) => out.set("white-space", "pre-wrap"),
        names::TEXTAREA if e.attr(&names::WRAP).is_some_and(|w| w.eq_ignore_ascii_case("off")) => {
            out.set("white-space", "pre");
        }
        names::MARQUEE => {
            out.color("background-color", e.attr(&names::BGCOLOR));
            out.length("width", e.attr(&names::WIDTH));
            out.length("height", e.attr(&names::HEIGHT));
        }
        _ => {}
    }
    // En los que no le dan otro sentido, `align` es como están las letras.
    let is_own = matches!(
        *e.local_name(),
        names::TABLE
            | names::CAPTION
            | names::COL
            | names::COLGROUP
            | names::THEAD
            | names::TBODY
            | names::TFOOT
            | names::TR
            | names::TD
            | names::TH
            | names::DIV
            | names::P
            | names::HR
            | names::IMG
            | names::IFRAME
            | names::OBJECT
            | names::EMBED
            | names::INPUT
            | names::BUTTON
            | names::SELECT
            | names::TEXTAREA
            | names::MARQUEE
    );
    if !is_own {
        out.set("text-align", if align == "middle" { "center" } else { &align });
    }
    if e.attr(&names::CONTENTEDITABLE).and_then(faro_css::editing) == Some(true) {
        out.set("overflow-wrap", "break-word");
    }
}

fn table(e: &Element, align: &str, out: &mut Hints<'_>) {
    out.background(e);
    if align == "center" {
        out.set("margin-inline", "auto");
    } else {
        out.set("float", align);
    }
    out.length("width", e.attr(&names::WIDTH).filter(|v| !is_zero(v)));
    out.length("height", e.attr(&names::HEIGHT).filter(|v| !is_zero(v)));
    out.length("border-spacing", e.attr(&names::CELLSPACING));
    if let Some(border) = e.attr(&names::BORDER) {
        // `border` sin valor, o con uno que no es un número, vale uno.
        let width = integer(border).unwrap_or(1).max(0);
        out.set("border-width", &format!("{width}px"));
        out.set("border-style", "outset");
    }
    if let Some(color) = e.attr(&names::BORDERCOLOR).and_then(legacy_color) {
        out.set("border-color", &color);
        out.set("border-style", "solid");
    }
    let frame = e.attr(&names::FRAME).unwrap_or("").to_ascii_lowercase();
    let sides: Option<[bool; 4]> = match &*frame {
        "void" => Some([false; 4]),
        "above" => Some([true, false, false, false]),
        "below" => Some([false, false, true, false]),
        "hsides" => Some([true, false, true, false]),
        "vsides" => Some([false, true, false, true]),
        "lhs" => Some([false, false, false, true]),
        "rhs" => Some([false, true, false, false]),
        "box" | "border" => Some([true; 4]),
        _ => None,
    };
    if let Some(sides) = sides {
        out.set("border-width", "thin");
        out.set("border-style", &sides.map(|on| if on { "solid" } else { "hidden" }).join(" "));
    }
    let rules = e.attr(&names::RULES).unwrap_or("").to_ascii_lowercase();
    if matches!(&*rules, "none" | "groups" | "rows" | "cols" | "all") {
        out.set("border-collapse", "collapse");
        if !e.has_attr(&names::BORDER) && sides.is_none() {
            out.set("border-style", "hidden");
        }
    }
}

/// Lo que una tabla antigua da a sus celdas.
fn cell_in_table(table: &Element, out: &mut Hints<'_>) {
    out.length("padding", table.attr(&names::CELLPADDING));
    let has_border = table.attr(&names::BORDER).is_some_and(|b| integer(b) != Some(0));
    let rules = table.attr(&names::RULES).unwrap_or("").to_ascii_lowercase();
    match &*rules {
        "none" | "groups" => out.set("border-style", "none"),
        "rows" => {
            out.set("border-width", "1px");
            out.set("border-style", "solid none");
        }
        "cols" => {
            out.set("border-width", "1px");
            out.set("border-style", "none solid");
        }
        "all" => {
            out.set("border-width", "1px");
            out.set("border-style", "solid");
        }
        _ if has_border => {
            out.set("border-width", "1px");
            out.set("border-style", if table.has_attr(&names::BORDERCOLOR) { "solid" } else { "inset" });
        }
        _ => return,
    }
    out.set("border-color", "inherit");
}

/// `align` donde también mueve las cajas de dentro. Chromium reconoce unas pocas palabras y lo demás se lo da al lector de CSS: por eso vale también con un
/// espacio de más, y lo mismo pasa con `valign` y con `clear`.
fn block_align(align: &str, out: &mut Hints<'_>) {
    let value = match align {
        "center" | "middle" => "-webkit-center",
        "left" => "-webkit-left",
        "right" => "-webkit-right",
        _ => align,
    };
    out.set("text-align", value);
}

fn cell_align(align: &str, out: &mut Hints<'_>) {
    if align == "absmiddle" { out.set("text-align", "center") } else { block_align(align, out) }
}

fn vertical_align(e: &Element, out: &mut Hints<'_>) {
    out.set("vertical-align", e.attr(&names::VALIGN).unwrap_or(""));
}

/// Imágenes, marcos y vídeos.
fn embedded(e: &Element, align: &str, out: &mut Hints<'_>) {
    let is_input = *e.local_name() == names::INPUT;
    let is_image = !is_input || e.attr(&names::TYPE).is_some_and(|t| t.eq_ignore_ascii_case("image"));
    if !is_image {
        return;
    }
    // A los vídeos y a los lienzos no los mueve.
    let moves = !matches!(*e.local_name(), names::VIDEO | names::CANVAS);
    match if moves { align } else { "" } {
        "left" | "right" => {
            out.set("float", align);
            out.set("vertical-align", "top");
        }
        "top" | "texttop" => out.set("vertical-align", if align == "top" { "top" } else { "text-top" }),
        "middle" | "center" => out.set("vertical-align", "-webkit-baseline-middle"),
        "absmiddle" | "abscenter" => out.set("vertical-align", "middle"),
        "bottom" | "baseline" => out.set("vertical-align", "baseline"),
        "absbottom" => out.set("vertical-align", "bottom"),
        _ => {}
    }
    // En un lienzo el tamaño es el de su dibujo, no estilo.
    if *e.local_name() != names::CANVAS {
        out.length("width", e.attr(&names::WIDTH));
        out.length("height", e.attr(&names::HEIGHT));
    }
    if matches!(*e.local_name(), names::IMG | names::VIDEO | names::CANVAS) || is_input {
        let number = |name| e.attr(name).and_then(dimension).filter(|d| !d.ends_with('%'));
        if let (Some(width), Some(height)) = (number(&names::WIDTH), number(&names::HEIGHT)) {
            let (width, height) = (width.trim_end_matches("px"), height.trim_end_matches("px"));
            out.set("aspect-ratio", &format!("auto {width} / {height}"));
        }
    }
    for (attribute, properties) in
        [(&names::HSPACE, ["margin-left", "margin-right"]), (&names::VSPACE, ["margin-top", "margin-bottom"])]
    {
        properties.iter().for_each(|p| out.length(p, e.attr(attribute)));
    }
    if *e.local_name() == names::IFRAME {
        if e.attr(&names::FRAMEBORDER).is_some_and(|f| matches!(f.trim(), "0" | "no" | "NO" | "No")) {
            out.set("border-width", "0");
        }
    } else if let Some(border) = e.attr(&names::BORDER).and_then(dimension) {
        out.set("border-width", &border);
        out.set("border-style", "solid");
    }
}

/// `<hr>`.
fn rule(e: &Element, align: &str, out: &mut Hints<'_>) {
    match align {
        "left" => {
            out.set("margin-left", "0");
            out.set("margin-right", "auto");
        }
        "right" => {
            out.set("margin-left", "auto");
            out.set("margin-right", "0");
        }
        "center" => out.set("margin-inline", "auto"),
        _ => {}
    }
    out.length("width", e.attr(&names::WIDTH));
    let color = e.attr(&names::COLOR).and_then(legacy_color);
    let is_flat = color.is_some() || e.has_attr(&names::NOSHADE);
    if is_flat {
        out.set("border-style", "solid");
        let color = color.unwrap_or_else(|| "gray".to_owned());
        out.set_all(&["border-color", "background-color"], &color);
    }
    if let Some(size) = e.attr(&names::SIZE).and_then(integer).filter(|s| *s >= 0) {
        match size {
            0 | 1 => out.set("border-bottom-width", "0"),
            _ => out.set("height", &format!("{}px", size - 2)),
        }
    }
}

fn font(e: &Element, out: &mut Hints<'_>) {
    out.color("color", e.attr(&names::COLOR));
    if let Some(face) = e.attr(&names::FACE).filter(|face| !face.trim().is_empty()) {
        out.set("font-family", face);
    }
    let Some(size) = e.attr(&names::SIZE).map(str::trim_ascii) else { return };
    let relative = size.starts_with(['+', '-']);
    let Some(number) = integer(size.trim_start_matches('+')) else { return };
    let step = if relative { 3 + number } else { number };
    let keyword = match step {
        i64::MIN..=1 => "x-small",
        2 => "small",
        3 => "medium",
        4 => "large",
        5 => "x-large",
        6 => "xx-large",
        7..=i64::MAX => "xxx-large",
    };
    out.set("font-size", keyword);
}

/// `type` de una lista, que en las numeradas distingue mayúsculas.
fn list(e: &Element, out: &mut Hints<'_>) {
    let Some(kind) = e.attr(&names::TYPE) else { return };
    let style = match kind {
        "1" => "decimal",
        "a" => "lower-alpha",
        "A" => "upper-alpha",
        "i" => "lower-roman",
        "I" => "upper-roman",
        _ => match kind.to_ascii_lowercase().as_str() {
            "disc" => "disc",
            "circle" => "circle",
            "square" => "square",
            "none" => "none",
            _ => return,
        },
    };
    out.set("list-style-type", style);
}

/// Atributos de presentación de SVG: los que se llaman como la propiedad.
fn svg(e: &Element, own: &mut Hints<'_>, out: &mut Hints<'_>) {
    const EVERYWHERE: &[&str] = &[
        "alignment-baseline",
        "baseline-shift",
        "clip",
        "clip-path",
        "clip-rule",
        "color",
        "color-interpolation",
        "color-interpolation-filters",
        "cursor",
        "direction",
        "display",
        "dominant-baseline",
        "fill",
        "fill-opacity",
        "fill-rule",
        "filter",
        "flood-color",
        "flood-opacity",
        "font-family",
        "font-size",
        "font-size-adjust",
        "font-stretch",
        "font-style",
        "font-variant",
        "font-weight",
        "image-rendering",
        "letter-spacing",
        "lighting-color",
        "marker-end",
        "marker-mid",
        "marker-start",
        "mask",
        "mask-type",
        "opacity",
        "overflow",
        "paint-order",
        "pointer-events",
        "shape-rendering",
        "stop-color",
        "stop-opacity",
        "stroke",
        "stroke-dasharray",
        "stroke-dashoffset",
        "stroke-linecap",
        "stroke-linejoin",
        "stroke-miterlimit",
        "stroke-opacity",
        "stroke-width",
        "text-anchor",
        "text-decoration",
        "text-overflow",
        "text-rendering",
        "transform-origin",
        "unicode-bidi",
        "vector-effect",
        "visibility",
        "white-space",
        "word-spacing",
        "writing-mode",
    ];
    let geometry: &[&str] = match e.local_name().as_str() {
        "rect" => &["x", "y", "width", "height", "rx", "ry"],
        "circle" => &["cx", "cy", "r"],
        "ellipse" => &["cx", "cy", "rx", "ry"],
        "image" | "foreignObject" | "use" => &["x", "y", "width", "height"],
        "svg" => &["x", "y", "width", "height"],
        _ => &[],
    };
    for attr in e.attrs().iter().filter(|a| *a.namespace() == Namespace::None) {
        let name = attr.local_name().as_str();
        if EVERYWHERE.contains(&name) || geometry.contains(&name) {
            own.set(name, attr.value());
        } else if name == "transform"
            && !matches!(e.local_name().as_str(), "pattern" | "linearGradient" | "radialGradient")
        {
            own.set("transform", &transform(attr.value()));
        }
    }
    std::mem::swap(&mut own.block, &mut out.block);
}

/// `rotate(45 10 10)` de SVG como lo escribiría CSS: con unidades y sin el centro.
fn transform(value: &str) -> String {
    let mut out = String::new();
    let mut rest = value;
    while let Some(open) = rest.find('(') {
        let name = rest[..open].trim_matches(|c: char| c.is_whitespace() || c == ',');
        let Some(close) = rest[open..].find(')') else { return String::new() };
        let numbers: Option<Vec<f64>> = split_numbers(&rest[open + 1..open + close]);
        rest = &rest[open + close + 1..];
        let Some(n) = numbers else { return String::new() };
        let text = match (name, n.as_slice()) {
            ("translate", [x]) => format!("translate({x}px)"),
            ("translate", [x, y]) => format!("translate({x}px, {y}px)"),
            ("scale", [s]) => format!("scale({s})"),
            ("scale", [x, y]) => format!("scale({x}, {y})"),
            ("rotate", [a]) => format!("rotate({a}deg)"),
            ("rotate", [a, x, y]) => format!("translate({x}px, {y}px) rotate({a}deg) translate({}px, {}px)", -x, -y),
            ("skewX", [a]) => format!("skewX({a}deg)"),
            ("skewY", [a]) => format!("skewY({a}deg)"),
            ("matrix", [a, b, c, d, e, f]) => format!("matrix({a}, {b}, {c}, {d}, {e}, {f})"),
            _ => return String::new(),
        };
        out.push_str(&text);
        out.push(' ');
    }
    if rest.trim().is_empty() { out } else { String::new() }
}

/// Números de una lista de SVG: `1,2 -3.5.5e1` son cuatro.
fn split_numbers(text: &str) -> Option<Vec<f64>> {
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_whitespace() || bytes[i] == b',' {
            i += 1;
            continue;
        }
        let start = i;
        let (mut dot, mut exponent) = (false, false);
        if matches!(bytes[i], b'+' | b'-') {
            i += 1;
        }
        while i < bytes.len() {
            match bytes[i] {
                b'0'..=b'9' => {}
                b'.' if !dot && !exponent => dot = true,
                b'e' | b'E' if !exponent && i > start => {
                    exponent = true;
                    if matches!(bytes.get(i + 1), Some(b'+' | b'-')) {
                        i += 1;
                    }
                }
                _ => break,
            }
            i += 1;
        }
        out.push(text[start..i].parse().ok()?);
    }
    Some(out)
}

/// Un texto entre comillas, como lo escribiría CSS.
fn quoted(text: &str) -> String {
    let mut out = String::new();
    faro_css::serialize_string(&mut out, text);
    out
}

fn is_zero(value: &str) -> bool {
    dimension(value).is_some_and(|d| matches!(&*d, "0px" | "0%"))
}

/// Entero al principio de un texto (HTML §2.3.4.1).
fn integer(text: &str) -> Option<i64> {
    let text = text.trim_ascii_start();
    let (sign, digits) = match text.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, text.strip_prefix('+').unwrap_or(text)),
    };
    let end = digits.bytes().take_while(u8::is_ascii_digit).count();
    digits[..end].parse::<i64>().ok().map(|n| sign * n.min(1 << 31))
}

/// Medida de un atributo (HTML §2.3.4.4): `100`, `100px` y `100abc` son cien píxeles, y `50%`, la mitad.
fn dimension(text: &str) -> Option<String> {
    let text = text.trim_ascii_start();
    let text = text.strip_prefix('+').unwrap_or(text);
    let whole = text.bytes().take_while(u8::is_ascii_digit).count();
    if whole == 0 {
        return None;
    }
    let mut end = whole;
    if text[end..].starts_with('.') {
        let fraction = text[end + 1..].bytes().take_while(u8::is_ascii_digit).count();
        if fraction > 0 {
            end += 1 + fraction;
        }
    }
    let number: f64 = text[..end].parse().ok()?;
    let is_percentage = text[end..].starts_with('%');
    Some(format!("{}{}", number.min(1e9), if is_percentage { "%" } else { "px" }))
}

/// Color de un atributo antiguo, como se escribe en CSS. Casi cualquier texto lo es: `chucknorris` es un rojo.
fn legacy_color(text: &str) -> Option<String> {
    use faro_css::values::ToCss;
    faro_css::parse_legacy_color(text).map(|color| color.to_css_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hints(tag: &str, attributes: &[(&str, &str)]) -> String {
        let mut document = Document::new();
        let node = document.create_element(tag);
        for (name, value) in attributes {
            document.set_attr(node, *name, *value);
        }
        presentation(&document, node, &ParseContext::default()).map_or_else(String::new, |b| b.css_text())
    }

    #[test]
    fn medidas_de_atributos() {
        let all = ["100", " 50%", "12.5abc", "1.", "abc", "-5", ""].map(|t| dimension(t).unwrap_or_default());
        assert_eq!(all, ["100px", "50%", "12.5px", "1px", "", "", ""]);
    }

    #[test]
    fn cualquier_texto_es_un_color() {
        // Comprobado con Chromium.
        let color = |t| legacy_color(t).unwrap_or_default();
        assert_eq!(color("chucknorris"), "rgb(192, 0, 0)");
        assert_eq!(color("ff0000"), "rgb(255, 0, 0)");
        assert_eq!(color("#abc"), "rgb(170, 187, 204)");
        assert_eq!(color("red"), "rgb(255, 0, 0)");
        assert_eq!(color("#ffff00000"), "rgb(255, 240, 0)");
        assert_eq!(color("#12"), "rgb(1, 2, 0)");
        assert_eq!(color("123456789abcdef"), "rgb(18, 103, 188)");
        assert_eq!(color("rgb(1,2,3)"), "rgb(0, 16, 48)");
        assert_eq!(color(""), "");
        assert_eq!(color("transparent"), "");
        assert_eq!(color("ñ"), "rgb(0, 0, 0)");
    }

    #[test]
    fn tablas_e_imagenes_antiguas() {
        assert_eq!(
            hints("table", &[("width", "50%"), ("bgcolor", "#eee"), ("cellspacing", "0")]),
            "background-color: rgb(238, 238, 238); width: 50%; border-spacing: 0px;"
        );
        assert_eq!(
            hints("img", &[("width", "40"), ("height", "20"), ("align", "left")]),
            "float: left; vertical-align: top; width: 40px; height: 20px; aspect-ratio: auto 40 / 20;"
        );
        assert_eq!(hints("font", &[("size", "+2"), ("color", "red")]), "color: rgb(255, 0, 0); font-size: x-large;");
        assert_eq!(hints("td", &[("width", "0"), ("nowrap", "")]), "white-space: nowrap;");
        assert_eq!(hints("span", &[("width", "10")]), "", "en un `<span>` no es estilo");
    }

    #[test]
    fn el_transform_de_svg_lleva_unidades() {
        assert_eq!(transform("translate(10,20) scale(2)").trim(), "translate(10px, 20px) scale(2)");
        assert_eq!(transform("rotate(45 5 6)").trim(), "translate(5px, 6px) rotate(45deg) translate(-5px, -6px)");
        assert_eq!(transform("rotate(45"), "");
        assert_eq!(split_numbers("1,2 -3.5.5e1"), Some(vec![1.0, 2.0, -3.5, 5.0]));
    }
}
