//! Reglas y elementos en árboles distintos: `:host`, `::slotted()` y `::part()`, y quién gana a quién.
//!
//! Los datos los escribe `herramientas/css_selectores.mjs` a partir de `tests/casos/selectores/sombra.{html,txt}`: el documento, el
//! componente `caja` y, dentro de su sombra, el componente `hoja`.

use crate::comun::arbol::{Handle, Tree as Document};
use crate::comun::{Known, Report, fields, read};
use faro_base::Size;
use faro_css::{
    ComputedStyle, Device, Element, FontMetrics, Matcher, ParseContext, PseudoElement, Relation, RuleSet, SheetSource,
    StyleRequest, Stylesheet, Stylist, Tree,
};

/// Las reglas de cada árbol, con su anfitrión: primero el documento.
type Scopes = Vec<(Option<usize>, RuleSet)>;

/// Los árboles que le tocan a un elemento, como los da la crate `style`.
fn trees<'a>(element: &Handle<'_>, scopes: &'a Scopes) -> Vec<Tree<'a>> {
    let host = |of: &Handle<'_>| of.containing_host().map(|host| host.key());
    let tree = |relation, host: Option<usize>| {
        scopes.iter().find(|(own, _)| *own == host).map(|(_, rules)| Tree { rules, relation, host })
    };
    let outer = std::iter::successors(element.containing_host(), Element::containing_host);
    let mut out: Vec<Tree<'_>> = outer.filter_map(|outer| tree(Relation::Encloses, host(&outer))).collect();
    // Van de fuera adentro.
    out.reverse();
    out.extend(tree(Relation::Contains, host(element)));
    out.extend(tree(Relation::Hosted, Some(element.key())));
    let slots = std::iter::successors(element.assigned_slot(), Element::assigned_slot);
    out.extend(slots.filter_map(|slot| tree(Relation::Slots, host(&slot))));
    out
}

#[test]
fn arboles_de_sombra() {
    let document = Document::load("sombra.json");
    let with_id = |id: &str| document.elements().find(|e| e.id() == Some(id)).map(|e| e.key());
    let hosts = [None, with_id("caja"), with_id("hoja")];
    let device = Device::new(Size { width: 800.0, height: 600.0 });
    let stylist = Stylist::new(device, false);
    let metrics = |style: &ComputedStyle| FontMetrics::fallback(style.font_size().px);
    let mut report = Report::new(Known::load("diferencias-sombra.txt"));
    for line in read("sombra.tsv").lines() {
        let row = fields(line);
        let [outer, middle, inner, own_expected, before_expected] = &row[..] else { panic!("fila incompleta: {line}") };
        let rules = |css: &String| {
            let sheet = Stylesheet::parse(css, &ParseContext::default());
            RuleSet::new(&[SheetSource { sheet: &sheet, media: None, owner: None }], stylist.device())
        };
        let scopes: Scopes = hosts.into_iter().zip([outer, middle, inner].map(rules)).collect();
        let matcher = Matcher::new(false);
        let (mut own, mut before) = (Vec::new(), Vec::new());
        for element in document.elements().filter(Handle::is_placed) {
            let trees = trees(&element, &scopes);
            let request = StyleRequest::new(&element, &trees, &matcher, &metrics);
            let style = stylist.style(&request);
            let pseudo = stylist.computed_pseudo_style(&request, &style, &PseudoElement::Before);
            for (out, style) in [(&mut own, &style), (&mut before, &pseudo)] {
                let value = style.resolved_value("z-index", None);
                if value != "auto" {
                    out.push(format!("{}:{value}", element.key()));
                }
            }
        }
        let (own, before) = (own.join(" "), before.join(" "));
        let same = own == *own_expected && before == *before_expected;
        report.case(
            &[outer.as_str(), middle, inner].join(" ⟶ "),
            (!same).then(|| format!("    esperado {own_expected} | {before_expected}\n    obtenido {own} | {before}")),
        );
    }
    report.finish("árboles de sombra");
}
