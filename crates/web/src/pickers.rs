//! Lo que se abre encima de la página para elegir un valor: el calendario, el selector de color y las sugerencias de un `<datalist>`.

use faro_base::{Point, Rect};
use faro_dom::{Document, NodeId, names};
use faro_layout::{DatePiece, Pseudo, Source};

use crate::core::Core;
use crate::dates::{Kind, Steps, parse};
use crate::fields::{input_type, option_value};
use crate::input::Popup;

/// Lo que puede elegirse en un campo de fecha. Los valores van como en `valueAsNumber`: milisegundos desde 1970, o meses en un campo de meses.
#[derive(Clone, PartialEq, Debug)]
pub struct Calendar {
    /// El tipo del campo: `date`, `time`, `datetime-local`, `month` o `week`.
    pub kind: &'static str,
    /// Lo elegido.
    pub value: Option<f64>,
    /// Lo primero que vale.
    pub min: Option<f64>,
    /// Lo último.
    pub max: Option<f64>,
    /// De cuánto en cuánto. `None` si vale todo.
    pub step: Option<f64>,
    /// Desde dónde se cuentan los pasos.
    pub base: f64,
}

/// Algo que propone un `<datalist>`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Suggestion {
    /// Lo que se escribe en el campo al elegirlo.
    pub value: String,
    /// Lo que se lee al lado, si no es lo mismo.
    pub label: String,
}

/// Las sugerencias que se enseñan como mucho, y las opciones que se miran para encontrarlas.
const SHOWN: usize = 200;
const SEEN: usize = 20_000;

/// Las opciones del `<datalist>` de un campo que se pueden elegir.
pub(crate) fn suggestions(document: &Document, node: NodeId) -> impl Iterator<Item = Suggestion> + '_ {
    let list = document.attr(node, &names::LIST).filter(|id| !id.is_empty());
    let list = list.and_then(|id| document.element_by_id_in(document.tree_root(node), id));
    let list = list.filter(|list| document.is_html(*list, &names::DATALIST));
    let options = list.into_iter().flat_map(|list| document.descendants(list));
    let options = options.filter(|n| document.is_html(*n, &names::OPTION)).take(SEEN);
    options.filter(|option| document.attr(*option, &names::DISABLED).is_none()).filter_map(|option| {
        let value = option_value(document, option);
        let own = document.attr(option, &names::LABEL).filter(|label| !label.is_empty());
        let label = own.map_or_else(|| document.text_content(option).unwrap_or_default(), str::to_owned);
        let label = label.split_ascii_whitespace().collect::<Vec<_>>().join(" ");
        let label = if label == value { String::new() } else { label };
        (!value.is_empty()).then_some(Suggestion { value, label })
    })
}

impl Core {
    /// Lo que se puede proponer en un campo con lo que lleva escrito, esté donde esté dentro de la sugerencia. Sin `text`, todo.
    pub fn suggestions(&self, node: NodeId, text: &str) -> Vec<Suggestion> {
        let kind = input_type(&self.document, node);
        let wanted = text.to_lowercase();
        let is_fit = |s: &Suggestion| {
            let is_valid = match kind.as_str() {
                "color" => faro_css::parse_absolute_color(&s.value).is_some(),
                kind => Kind::of(kind).is_none_or(|kind| parse(kind, &s.value).is_some()),
            };
            is_valid && (s.value.to_lowercase().contains(&wanted) || s.label.to_lowercase().contains(&wanted))
        };
        suggestions(&self.document, node).filter(is_fit).take(SHOWN).collect()
    }

    /// Lo que se abre para elegir el valor de un campo de fecha o de color.
    pub fn picker(&mut self, node: NodeId) -> Option<Popup> {
        let rect = self.bounding_rect(node);
        let suggestions = self.suggestions(node, "");
        let input_type = input_type(&self.document, node);
        if input_type == "color" {
            return Some(Popup::Color { node, rect, value: self.fields.value(&self.document, node), suggestions });
        }
        let kind = Kind::of(&input_type)?;
        let steps = Steps::of(&self.document, node, &input_type)?;
        let calendar = Calendar {
            kind: kind.name(),
            value: self.fields.number(&self.document, node, &input_type),
            min: steps.min,
            max: steps.max,
            step: steps.step,
            base: steps.base,
        };
        Some(Popup::Date { node, rect, calendar, suggestions })
    }

    /// La parte de un campo de fecha que hay en un punto de la ventana.
    pub fn date_piece_at(&mut self, field: NodeId, point: Point) -> Option<DatePiece> {
        self.with_view(|core, view| {
            let hits = view.tree.hit_test_all(view.stacking(), &core.scroll, point);
            hits.into_iter().find_map(|hit| match view.tree[hit.id].source {
                Source::Pseudo(node, Pseudo::Date(piece)) if node == field => Some(piece),
                _ => None,
            })
        })?
        .filter(|piece| {
            use DatePiece as P;
            !matches!(piece, P::Frame | P::Edit | P::Fields | P::Text)
        })
    }

    /// El trozo del final de un campo con sugerencias, donde va la flecha que las abre.
    pub fn is_on_list_button(&mut self, field: NodeId, point: Point) -> bool {
        let area: Rect = self.bounding_rect(field);
        let is_rtl = self.style_of(field).is_some_and(|style| style.direction().as_str() == "rtl");
        let from = if is_rtl { area.x } else { area.right() - LIST_BUTTON };
        (from..from + LIST_BUTTON).contains(&point.x) && (area.y..area.bottom()).contains(&point.y)
    }
}

/// Lo ancho que es ese trozo.
const LIST_BUTTON: f32 = 20.0;
