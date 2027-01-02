//! Lo que una página pide abrir por encima de ella: lo enseña la interfaz.

use faro_base::Rect;
use faro_web::Suggestion;

use super::*;

/// Dónde está un campo de la página dentro de la ventana.
fn place(rect: Rect, top: f64) -> [Arg<'static>; 4] {
    [f64::from(rect.x), f64::from(rect.y) + top, f64::from(rect.width), f64::from(rect.height)].map(Arg::Number)
}

/// Las sugerencias, como una lista de pares de JavaScript.
fn offers(list: &[Suggestion]) -> String {
    let pairs = list.iter().map(|s| interface::list([s.value.as_str(), s.label.as_str()]));
    format!("[{}]", pairs.collect::<Vec<_>>().join(","))
}

impl Browser {
    pub(super) fn popup(&mut self, window: &Window, id: u64, popup: Popup) {
        match popup {
            Popup::Options { node, rect, options, selected } => {
                self.select = Some((id, node));
                let items = options.iter().enumerate().map(|(i, option)| {
                    let (text, off) = (crate::text::quote(&option.label), option.is_disabled);
                    let group = option.group.as_deref().map_or("null".to_owned(), crate::text::quote);
                    format!("{{id:{i},text:{text},off:{off},mark:{},group:{group}}}", selected == Some(i))
                });
                let list = format!("[{}]", items.collect::<Vec<_>>().join(","));
                let [x, y, width, height] = place(rect, self.top());
                self.call("faroUI.options", &[Arg::Code(list), x, y, width, height]);
            }
            Popup::Date { node, rect, calendar, suggestions } => {
                self.select = Some((id, node));
                let number = |n: Option<f64>| n.map_or("null".to_owned(), |n| n.to_string());
                let code = format!(
                    "{{kind:{},value:{},min:{},max:{},step:{},base:{},offers:{}}}",
                    crate::text::quote(calendar.kind),
                    number(calendar.value),
                    number(calendar.min),
                    number(calendar.max),
                    number(calendar.step),
                    calendar.base,
                    offers(&suggestions)
                );
                let [x, y, width, height] = place(rect, self.top());
                self.call("faroUI.calendar", &[Arg::Code(code), x, y, width, height]);
            }
            Popup::Color { node, rect, value, suggestions } => {
                self.select = Some((id, node));
                let [x, y, width, height] = place(rect, self.top());
                let list = Arg::Code(offers(&suggestions));
                self.call("faroUI.color", &[Arg::Text(&value), list, x, y, width, height]);
            }
            Popup::Suggestions { node, rect, suggestions, selected } => {
                if suggestions.is_empty() {
                    self.call("faroUI.hideOffers", &[]);
                    return;
                }
                self.select = Some((id, node));
                let [x, y, width, height] = place(rect, self.top());
                let selected = Arg::Number(selected.map_or(-1.0, |i| i as f64));
                self.call("faroUI.showOffers", &[Arg::Code(offers(&suggestions)), selected, x, y, width, height]);
            }
            Popup::Files { node, is_multiple } => {
                self.outside(window, move |browser| {
                    let paths = pick_files(is_multiple);
                    if let Some(side) = browser.side_mut(id).filter(|_| !paths.is_empty()) {
                        side.tell(Command::Files(node, paths));
                    }
                });
            }
        }
    }
}
