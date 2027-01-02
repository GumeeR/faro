//! Trozos de CSS de verdad revueltos al azar.
//!
//! Con ruido puro casi todo se descarta en el primer token. Mezclando pedazos correctos se llega mucho más adentro, y entonces se puede
//! exigir algo más que no caerse: lo que se escribe a partir de lo leído se tiene que volver a leer, y dar lo mismo.

use faro_base::Size;
use faro_base::rng::{Rng, check};
use faro_css::properties::LonghandId;
use faro_css::{
    ComputedStyle, DeclarationBlock, Device, Finder, Matcher, MediaList, ParseContext, RuleId, RuleSet, SelectorList,
    SheetSource, Stylesheet, supports_condition,
};

use crate::arbol::Document;

const DECLARATIONS: &str = include_str!("../datos/declaraciones.tsv");
const SHEETS: &str = include_str!("../casos/hojas.txt");
const SELECTORS: &str = include_str!("../casos/selectores/casos.txt");
const QUERIES: &str = include_str!("../casos/medios.txt");

/// Lo que más estorba en cualquier sitio.
const JUNK: &[&str] = &[
    "(",
    ")",
    "[",
    "]",
    "{",
    "}",
    ",",
    ";",
    ":",
    "::",
    "/",
    "*",
    "!",
    "!important",
    "\"",
    "'",
    "\\",
    "\n",
    " ",
    "@",
    "#",
    "$",
    "%",
    "&",
    "&&",
    "||",
    "+",
    "-",
    "--",
    "-->",
    "<!--",
    "/*",
    "*/",
    "url(",
    "calc(",
    "var(--a)",
    "var(--a,",
    "env(",
    "attr(a)",
    "0",
    "-0",
    "1e999",
    "-1e999",
    "1e38",
    "9e37%",
    "1e999%",
    "-1e38px",
    "NaN",
    "infinity",
    "1px",
    "50%",
    "1em",
    "1e3px",
    "none",
    "auto",
    "initial",
    "inherit",
    "revert",
    "\0",
    "\u{fffd}",
    "ñ",
    "𝒳",
    "U+26",
    "of",
    "not",
    "and",
    "or",
    "n",
    "2n+1",
    "|",
    "~",
    ">",
    "=",
    "^=",
    ".",
    "é.1",
];

/// Los pedazos de un texto: palabras, signos y espacios.
fn pieces(text: &str) -> Vec<&str> {
    let is_word = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | '%' | '#' | '@' | '\\');
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let end = if is_word(first) { rest.find(|c| !is_word(c)).unwrap_or(rest.len()) } else { first.len_utf8() };
        out.push(&rest[..end]);
        rest = &rest[end..];
    }
    out
}

/// Un texto con pedazos cambiados de sitio, repetidos, quitados, o traídos de otro.
fn shuffled(rng: &mut Rng, text: &str, other: &str) -> String {
    let (mut own, foreign) = (pieces(text), pieces(other));
    for _ in 0..rng.below(6) {
        if own.is_empty() {
            break;
        }
        let at = rng.below(own.len());
        match rng.below(6) {
            0 => drop(own.remove(at)),
            1 => own.insert(at, own[at]),
            2 => own.insert(at, *rng.pick(JUNK)),
            3 if !foreign.is_empty() => own.insert(at, *rng.pick(&foreign)),
            4 if !foreign.is_empty() => own[at] = *rng.pick(&foreign),
            _ => {
                let with = rng.below(own.len());
                own.swap(at, with);
            }
        }
    }
    own.concat()
}

/// Verdadero si no deja nada abierto. Lo que acaba a medias se da por cerrado al leerlo, pero, como en Chromium, no al escribirlo.
fn is_closed(text: &str, before: &str, after: &str) -> bool {
    let sheet = Stylesheet::parse(&format!("{before}{text}{after}\nlast {{}}"), &ParseContext::default());
    sheet.rules().last().is_some_and(|id| sheet.css_text(*id) == "last { }")
}

fn useful_lines(text: &str) -> Vec<&str> {
    text.lines().filter(|line| !line.is_empty() && !line.starts_with("##")).collect()
}

/// Las propiedades y los valores con los que se compara con Chromium.
fn known_declarations() -> Vec<(&'static str, &'static str)> {
    let fields = |line: &'static str| {
        let mut fields = line.split('\t');
        Some((fields.next()?, fields.next()?))
    };
    DECLARATIONS.lines().filter_map(fields).collect()
}

#[test]
fn declaraciones() {
    let rows = known_declarations();
    let cx = ParseContext::default();
    check("declaraciones revueltas", 8_000, |rng| {
        let (property, value) = *rng.pick(&rows);
        let property = if rng.chance(0.2) { rng.pick(&rows).0 } else { property };
        let other = rng.pick(&rows).1;
        let value = shuffled(rng, value, other);
        let text = format!("{property}: {value}");
        let block = DeclarationBlock::parse(&text, &cx);
        let css = block.css_text();
        let again = DeclarationBlock::parse(&css, &cx).css_text();
        // Tampoco se vuelve a leer igual en Chromium lo que solo vale con el nombre antiguo, `-webkit-mask-clip: text`, porque se escribe
        // con el nuevo; ni un centro que no se dijo, que se escribe como si se hubiera dicho a medias; ni una transición de una propiedad
        // que se llame como una curva.
        let known = property.starts_with("-webkit-mask")
            || property == "-webkit-background-origin"
            || css.contains("-webkit-radial-gradient(center,")
            || css.contains("-webkit-repeating-radial-gradient(center,")
            || property.ends_with("transition")
                && ["ease", "linear", "normal", "step"].iter().any(|w| value.contains(w))
            || !is_closed(&text, "a {", "}");
        assert!(css == again || known, "de {text:?} sale {css:?}, y de ahí {again:?}");
        // Calculado, y vuelto a calcular desde lo que se ve en `getComputedStyle()`.
        let names: Vec<&str> =
            (0..block.len()).filter_map(|i| block.item(i)).filter(|name| !name.starts_with("--")).collect();
        let write = |style: &ComputedStyle| -> String {
            names.iter().map(|name| format!("{name}: {};\n", style.resolved_value(name, None))).collect()
        };
        let computed = write(&ComputedStyle::initial().with(&block));
        // Quien maqueta echa cuentas con esto: ni con el número más absurdo puede salir algo que no lo sea. En los colores, el mayor
        // que cabe se escribe `calc(infinity)`.
        let mentioned = ["nan", "inf"].iter().any(|word| text.to_ascii_lowercase().contains(word));
        let finite = !computed.replace("calc(infinity)", "").replace("calc(-infinity)", "").contains("infinity");
        assert!(mentioned || (finite && !computed.contains("NaN")), "{text:?}: {computed:?}");
        let again = write(&ComputedStyle::initial().with(&DeclarationBlock::parse(&computed, &cx)));
        // Un alto de línea sin unidad puede salirse de lo que admite una longitud.
        let known = known || computed.contains("e+");
        assert!(computed == again || known, "de {text:?} sale {computed:?}, y de ahí {again:?}");
    });
}

#[test]
fn bloques_que_se_van_cambiando() {
    let rows = known_declarations();
    let cx = ParseContext::default();
    check("cambios en un bloque", 2_000, |rng| {
        let mut block = DeclarationBlock::default();
        for _ in 0..rng.below(20) {
            let (property, value) = *rng.pick(&rows);
            let (before, length) = (block.css_text(), block.len());
            if rng.chance(0.3) {
                let old = block.property_value(property);
                assert_eq!(block.remove_property(property), old, "{property} en {before:?}");
                assert_eq!(block.property_value(property), "", "{property} en {before:?}");
                // Para quitar una de las que abarca un `all` hay que decir las demás.
                assert!(block.len() <= length || before.contains("all: "), "{property} en {before:?}");
                continue;
            }
            let important = rng.chance(0.3);
            if value.trim().is_empty() {
                continue;
            }
            if block.set_property(property, value, important, &cx) {
                // En `inherit` y en lo que lleva variables, Chromium admite la importancia escrita en el valor.
                let important = important || value.contains("!important");
                assert_eq!(block.is_important(property), important, "{property}: {value}");
                // `all` es una sola declaración, y se lleva por delante las que abarca.
                assert!(block.len() >= length || property == "all", "{property}: {value} en {before:?}");
            } else {
                assert_eq!(block.css_text(), before, "{property}: {value} no vale y ha cambiado algo");
            }
        }
        let names: Vec<&str> = (0..block.len()).filter_map(|i| block.item(i)).collect();
        assert!(names.iter().enumerate().all(|(i, name)| !names[..i].contains(name)), "repetidas: {names:?}");
        assert_eq!(block.item(names.len()), None);
        // Se vacía quitando siempre la primera. Un `all` da para todas las que hay.
        for _ in 0..LonghandId::ALL.len() + 20 {
            let Some(name) = block.item(0).map(str::to_owned) else { break };
            block.remove_property(&name);
        }
        assert!(block.is_empty(), "queda {:?}", block.css_text());
    });
}

#[test]
fn hojas() {
    let sheets = useful_lines(SHEETS);
    let cx = ParseContext::default();
    let device = Device::new(Size { width: 800.0, height: 600.0 });
    let write = |sheet: &Stylesheet| sheet.rules().iter().map(|id| sheet.css_text(*id) + "\n").collect::<String>();
    check("hojas revueltas", 5_000, |rng| {
        let (own, other) = (*rng.pick(&sheets), *rng.pick(&sheets));
        let text = shuffled(rng, own, other);
        let mut sheet = Stylesheet::parse(&text, &cx);
        let css = write(&sheet);
        let again = write(&Stylesheet::parse(&css, &cx));
        // Chromium escribe sin comillas hasta los nombres de animación que no se pueden leer sin ellas, como `none`.
        let unquoted = text.contains("keyframes") && text.contains(['"', '\'']);
        // Y deja sin valor lo que queda de una abreviada con variables al cambiarle una parte.
        let pending = css.contains(": ;");
        let known = unquoted || pending || !is_closed(&text, "", "");
        assert!(css == again || known, "de {text:?} sale {css:?}, y de ahí {again:?}");
        let _ = RuleSet::new(&[SheetSource { sheet: &sheet, media: None, owner: None }], &device);
        // Poner y quitar reglas en cualquier sitio.
        for _ in 0..rng.below(8) {
            let parent = random_rule(rng, &sheet);
            let siblings = parent.map_or(sheet.rules(), |id| sheet.children(id)).len();
            if rng.chance(0.3) {
                let deleted = sheet.delete_rule(parent, rng.below(siblings + 1));
                assert!(deleted.is_err() || siblings > 0);
            } else {
                let rule = *rng.pick(&sheets);
                let rule = shuffled(rng, rule, "");
                if let Ok(id) = sheet.insert_rule(parent, &rule, rng.below(siblings + 2)) {
                    assert_eq!(sheet.parent(id), parent);
                    assert_eq!(parent.map_or(sheet.rules(), |id| sheet.children(id)).len(), siblings + 1);
                }
            }
        }
        let _ = RuleSet::new(&[SheetSource { sheet: &sheet, media: None, owner: None }], &device);
        write(&sheet);
    });
}

/// Una regla cualquiera de la hoja, o ninguna, que es la propia hoja.
fn random_rule(rng: &mut Rng, sheet: &Stylesheet) -> Option<RuleId> {
    let mut at = None;
    while rng.chance(0.6) {
        let children = at.map_or(sheet.rules(), |id| sheet.children(id));
        if children.is_empty() {
            break;
        }
        at = Some(*rng.pick(children));
    }
    at
}

#[test]
fn selectores() {
    let selectors = useful_lines(SELECTORS);
    let names = ["div", "p", "span.a", "ul#x.b.c", "li.a.b", "a.clase", "svg", "input#y"];
    check("selectores revueltos", 8_000, |rng| {
        let (own, other) = (*rng.pick(&selectors), *rng.pick(&selectors));
        let text = shuffled(rng, own, other);
        let Ok(list) = SelectorList::parse(&text) else { return };
        let css = list.to_string();
        let again = SelectorList::parse(&css).unwrap_or_else(|_| panic!("no se vuelve a leer {css:?}, de {text:?}"));
        assert_eq!(css, again.to_string(), "al volver a leer lo que se escribe de {text:?}");
        assert_eq!(list.specificities().collect::<Vec<_>>(), again.specificities().collect::<Vec<_>>(), "{text:?}");
        let mut document = Document::default();
        document.add(None, "html");
        for i in 1..rng.between(2, 30) as usize {
            document.add(Some(rng.below(i)), rng.pick(&names));
        }
        let quirks = rng.chance(0.3);
        let (matcher, other) = (Matcher::new(quirks), Matcher::new(quirks));
        for element in document.elements() {
            let found = matcher.matches(&list, &element, None);
            assert_eq!(found, other.matches(&again, &element, None), "{text:?} y {css:?}");
        }
        // Quien busca entre muchos mira antes lo que más distingue, y tiene que decir lo mismo.
        let scope = document.elements().nth(rng.below(document.elements().count()));
        let finder = Finder::new(&list, quirks, scope.as_ref(), None);
        for element in document.elements() {
            let expected = matcher.matches(&list, &element, scope.as_ref());
            assert_eq!(finder.finds(&element), expected, "{text:?} al buscar");
        }
    });
}

#[test]
fn consultas() {
    let queries = useful_lines(QUERIES);
    let device = Device::new(Size { width: 800.0, height: 600.0 });
    check("consultas revueltas", 5_000, |rng| {
        let (own, other) = (*rng.pick(&queries), *rng.pick(&queries));
        let text = shuffled(rng, own, other);
        let list = MediaList::parse(&text);
        supports_condition(&text);
        let css = list.to_string();
        let again = MediaList::parse(&css);
        if is_closed(&text, "@media ", "{}") {
            assert_eq!(css, again.to_string(), "al volver a leer lo que se escribe de {text:?}");
            assert_eq!(list.matches(&device), again.matches(&device), "{text:?} y {css:?}");
        }
    });
}

#[test]
fn todas_las_propiedades_se_vuelven_a_leer() {
    let cx = ParseContext::default();
    let initial = ComputedStyle::initial();
    for id in LonghandId::ALL {
        let text = initial.computed_text(*id);
        let block = DeclarationBlock::parse(&format!("{}: {text}", id.name()), &cx);
        assert_eq!(block.len(), 1, "no se entiende el valor inicial de {}: {text}", id.name());
        assert_eq!(initial.with(&block).computed_text(*id), text, "{}", id.name());
    }
}

/// `a:has(> b c)` es lo mismo que buscar, entre todos, alguno que cumpla `:scope > b c` visto desde `a`.
#[test]
fn has_encuentra_lo_mismo_que_mirar_a_todos() {
    let names = ["a", "b", "i.x", "a.x", "b.y"];
    let parts = ["a", "b", "i", ".x", ".y", "*", ":is(a, b)", ":not(.x)", ":nth-child(2)", "a.x"];
    let combinators = [" ", " > ", " + ", " ~ "];
    check("búsquedas relativas", 3_000, |rng| {
        let mut document = Document::default();
        document.add(None, "a");
        for i in 1..rng.between(2, 25) as usize {
            document.add(Some(rng.below(i)), rng.pick(&names));
        }
        let mut relative = String::new();
        for _ in 0..rng.between(1, 4) {
            relative += rng.pick(&combinators);
            relative += rng.pick(&parts);
        }
        let has = SelectorList::parse(&format!(":has({relative})")).expect("se entiende");
        let scoped = SelectorList::parse(&format!(":scope{relative}")).expect("se entiende");
        let (matcher, plain) = (Matcher::new(false), Matcher::new(false));
        for element in document.elements() {
            let expected = document.elements().any(|other| plain.matches(&scoped, &other, Some(&element)));
            assert_eq!(matcher.matches(&has, &element, None), expected, "{relative:?} desde el {}", element.index);
        }
    });
}
