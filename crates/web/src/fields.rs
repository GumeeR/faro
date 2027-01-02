//! Lo que la persona o un guion han puesto en los campos de los formularios. El documento solo dice cómo empezaron.

use faro_base::hash::HashMap;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use faro_css::ElementState;
use faro_css::properties::Change;
use faro_dom::{Document, Name, NodeId, names};
use faro_layout::{DatePart, DatePiece};
use faro_paint::Control;

use crate::dates::{self, Desk, Done, Kind, Pattern, Patterns, Piece, Steps, Typing, Unit, Values, number};
use crate::languages::Languages;
use crate::pickers::suggestions;

/// Lo que ha cambiado en un campo. Lo que falta sigue como en el documento.
#[derive(Clone, Default, Debug)]
pub(crate) struct Field {
    value: Option<String>,
    /// Lo que se está escribiendo, si todavía no es un valor válido: un `-` en un campo de números.
    typed: Option<String>,
    /// Casilla marcada, u opción elegida.
    checked: Option<bool>,
    is_indeterminate: bool,
    /// Lo seleccionado, en unidades UTF-16. El cursor está al final.
    pub selection: Option<(usize, usize)>,
    /// Las partes de una fecha a medio poner. Cuando forman un valor, salen de él.
    pieces: Option<Values>,
    typing: Typing,
}

/// Las marcas que se dibujan en un deslizador: más, no se distinguen.
const MARKS: usize = 1000;

#[derive(Default)]
pub(crate) struct Fields {
    known: HashMap<NodeId, Field>,
    patterns: Patterns,
    /// La opción elegida de las listas por las que se ha preguntado, y la versión del documento con la que valen.
    chosen: RefCell<(u64, HashMap<NodeId, Option<NodeId>>)>,
}

/// El tipo de un `<input>`, en minúsculas; `text` si no se dice o no se conoce.
pub(crate) fn input_type(document: &Document, node: NodeId) -> String {
    let kind = document.attr(node, &names::TYPE).unwrap_or("text").trim().to_ascii_lowercase();
    let is_known = [
        "text",
        "hidden",
        "search",
        "tel",
        "url",
        "email",
        "password",
        "date",
        "month",
        "week",
        "time",
        "datetime-local",
        "number",
        "range",
        "color",
        "checkbox",
        "radio",
        "file",
        "submit",
        "image",
        "reset",
        "button",
    ];
    if is_known.contains(&kind.as_str()) { kind } else { "text".to_owned() }
}

/// Se escribe en él con el teclado.
pub(crate) fn is_text(document: &Document, node: NodeId) -> bool {
    if document.is_html(node, &names::TEXTAREA) {
        return true;
    }
    let kinds = ["text", "search", "tel", "url", "email", "password", "number"];
    document.is_html(node, &names::INPUT) && kinds.contains(&input_type(document, node).as_str())
}

/// Se escribe en él, aunque sea por partes, como en una fecha.
pub(crate) fn is_typed(document: &Document, node: NodeId) -> bool {
    is_text(document, node) || document.is_html(node, &names::INPUT) && Kind::of(&input_type(document, node)).is_some()
}

pub(crate) fn options(document: &Document, select: NodeId) -> Vec<NodeId> {
    document.descendants(select).filter(|n| document.is_html(*n, &names::OPTION)).collect()
}

fn owner_select(document: &Document, option: NodeId) -> Option<NodeId> {
    document.ancestors(option).find(|n| document.is_html(*n, &names::SELECT))
}

pub(crate) fn option_value(document: &Document, option: NodeId) -> String {
    match document.attr(option, &names::VALUE) {
        Some(value) => value.to_owned(),
        None => {
            let text = document.text_content(option).unwrap_or_default();
            text.split_ascii_whitespace().collect::<Vec<_>>().join(" ")
        }
    }
}

/// Arregla un valor según el tipo de campo (HTML §4.10.5.1).
fn sanitize(document: &Document, node: NodeId, value: String) -> String {
    let one_line = |v: String| if v.contains(['\n', '\r']) { v.replace(['\n', '\r'], "") } else { v };
    match input_type(document, node).as_str() {
        "text" | "search" | "tel" | "password" => one_line(value),
        "url" | "email" => one_line(value).trim_ascii().to_owned(),
        "number" => {
            if number(&value).is_some() {
                value
            } else {
                String::new()
            }
        }
        "color" => {
            let color = faro_css::parse_absolute_color(&value).map(|color| color.to_srgb());
            let [r, g, b, _] = color.map_or([0; 4], faro_base::Color::to_rgba8);
            format!("#{r:02x}{g:02x}{b:02x}")
        }
        "range" => {
            let steps = Steps::of(document, node, "range");
            steps.map_or(value.clone(), |steps| dates::number_text(dates::range_value(&steps, &value)))
        }
        kind => match Kind::of(kind) {
            Some(kind) => dates::clean(kind, value),
            None => value,
        },
    }
}

impl Fields {
    /// Con las fechas escritas en ese idioma.
    pub fn new(languages: Languages) -> Fields {
        Fields { patterns: Patterns::new(languages), ..Fields::default() }
    }

    fn get(&self, node: NodeId) -> Option<&Field> {
        self.known.get(&node)
    }

    pub fn entry(&mut self, node: NodeId) -> &mut Field {
        self.chosen.get_mut().1.clear();
        self.known.entry(node).or_default()
    }

    /// Lo que vale un campo: `element.value`.
    pub fn value(&self, document: &Document, node: NodeId) -> String {
        if document.is_html(node, &names::SELECT) {
            return self.selected(document, node).map_or(String::new(), |o| option_value(document, o));
        }
        if document.is_html(node, &names::OPTION) {
            return option_value(document, node);
        }
        if let Some(value) = self.get(node).and_then(|f| f.value.clone()) {
            // Si han cambiado el tipo o los límites, lo que había puede haber dejado de valer.
            let is_input = document.is_html(node, &names::INPUT);
            return if is_input { sanitize(document, node, value) } else { value };
        }
        if document.is_html(node, &names::TEXTAREA) {
            return document.text_content(node).unwrap_or_default().replace("\r\n", "\n");
        }
        let value = document.attr(node, &names::VALUE);
        if document.is_html(node, &names::INPUT) {
            return match input_type(document, node).as_str() {
                "checkbox" | "radio" => value.unwrap_or("on").to_owned(),
                "file" => String::new(),
                _ => sanitize(document, node, value.unwrap_or("").to_owned()),
            };
        }
        value.unwrap_or("").to_owned()
    }

    /// Ha cambiado el tipo de un campo: lo que no valga en el nuevo se pierde para siempre.
    pub fn retype(&mut self, document: &Document, node: NodeId) {
        let Some(field) = self.known.get_mut(&node) else { return };
        (field.typed, field.pieces) = (None, None);
        field.typing.go(None);
        field.value = field.value.take().map(|value| sanitize(document, node, value));
        // Los que no dicen qué hay elegido en ellos lo olvidan.
        if !matches!(input_type(document, node).as_str(), "text" | "search" | "tel" | "url" | "password") {
            field.selection = None;
        }
    }

    /// Ha cambiado un atributo. Devuelve lo que hay que rehacer si es de los que cambian un control sin cambiar su estilo.
    pub fn touched(&mut self, document: &Document, node: NodeId, name: &Name) -> Change {
        let Some(element) = document.html_name(node) else { return Change::None };
        let is_one_of = |list: &[Name]| list.contains(name);
        match *element {
            names::INPUT if *name == names::TYPE => {
                self.retype(document, node);
                Change::Rebuild
            }
            names::INPUT
                if is_one_of(&[
                    names::VALUE,
                    names::MIN,
                    names::MAX,
                    names::STEP,
                    names::LIST,
                    names::SIZE,
                    names::CHECKED,
                    names::DISABLED,
                    names::PLACEHOLDER,
                    names::MULTIPLE,
                ]) =>
            {
                Change::Rebuild
            }
            names::TEXTAREA if is_one_of(&[names::ROWS, names::COLS, names::PLACEHOLDER]) => Change::Rebuild,
            names::SELECT if is_one_of(&[names::SIZE, names::MULTIPLE]) => Change::Rebuild,
            names::OPTION | names::OPTGROUP
                if is_one_of(&[names::LABEL, names::VALUE, names::SELECTED, names::DISABLED]) =>
            {
                Change::Rebuild
            }
            names::DETAILS if *name == names::OPEN => Change::Rebuild,
            names::PROGRESS | names::METER => Change::Paint,
            _ => Change::None,
        }
    }

    /// Escribe un campo de texto. En los demás tipos, `element.value = …` cambia el atributo, y eso lo hace quien llama.
    pub fn set_value(&mut self, document: &Document, node: NodeId, value: String) {
        let value = if document.is_html(node, &names::INPUT) {
            sanitize(document, node, value)
        } else {
            value.replace("\r\n", "\n").replace('\r', "\n")
        };
        let has_changed = self.value(document, node) != value;
        let field = self.entry(node);
        if has_changed {
            let end = value.encode_utf16().count();
            field.selection = Some((end, end));
        }
        field.value = Some(value);
        (field.typed, field.pieces) = (None, None);
        field.typing.go(field.typing.at);
    }

    /// Escribe en un campo de números lo que ha tecleado la persona, que puede estar a medias.
    pub fn type_number(&mut self, document: &Document, node: NodeId, text: String) {
        self.set_value(document, node, text.clone());
        self.entry(node).typed = Some(text);
    }

    /// Lo que hay escrito en un campo de texto, valga o no.
    pub fn typed(&self, document: &Document, node: NodeId) -> String {
        self.get(node).and_then(|f| f.typed.clone()).unwrap_or_else(|| self.value(document, node))
    }

    pub fn is_checked(&self, document: &Document, node: NodeId) -> bool {
        if document.is_html(node, &names::OPTION) {
            return match owner_select(document, node) {
                Some(select) if document.attr(select, &names::MULTIPLE).is_none() => {
                    self.selected(document, select) == Some(node)
                }
                _ => self.is_marked(document, node),
            };
        }
        self.get(node).and_then(|f| f.checked).unwrap_or_else(|| document.attr(node, &names::CHECKED).is_some())
    }

    fn is_marked(&self, document: &Document, option: NodeId) -> bool {
        self.get(option).and_then(|f| f.checked).unwrap_or_else(|| document.attr(option, &names::SELECTED).is_some())
    }

    /// La opción elegida de una lista: la última marcada o, si ninguna lo está y es desplegable, la primera que se pueda elegir.
    pub fn selected(&self, document: &Document, select: NodeId) -> Option<NodeId> {
        // Con cada estilo nuevo se le pregunta a cada opción si es ella, y buscarla es recorrerlas todas.
        let mut chosen = self.chosen.borrow_mut();
        if chosen.0 != document.version() {
            *chosen = (document.version(), HashMap::default());
        }
        *chosen.1.entry(select).or_insert_with(|| self.find_selected(document, select))
    }

    fn find_selected(&self, document: &Document, select: NodeId) -> Option<NodeId> {
        let options = options(document, select);
        let is_multiple = document.attr(select, &names::MULTIPLE).is_some();
        let is_marked = |o: &&NodeId| self.is_marked(document, **o);
        // Con varias, la elegida es la primera; con una, manda la última que se haya marcado.
        let marked = if is_multiple { options.iter().find(is_marked) } else { options.iter().rfind(is_marked) };
        if let Some(option) = marked {
            return Some(*option);
        }
        let shows_many = document.element(select).is_some_and(|element| faro_layout::list_rows(element).is_some());
        // Con `selectedIndex = -1` no hay ninguna.
        if shows_many || self.get(select).is_some_and(|f| f.checked == Some(false)) {
            return None;
        }
        let is_disabled = |o: &&NodeId| document.attr(**o, &names::DISABLED).is_some();
        options.iter().find(|o| !is_disabled(o)).copied()
    }

    /// Elige una opción, o ninguna. Devuelve lo que ha podido cambiar de aspecto: la lista y las opciones que lo estaban o pasan a estarlo.
    pub fn select(&mut self, document: &Document, select: NodeId, option: Option<NodeId>) -> Vec<NodeId> {
        // La primera de un desplegable está elegida sin estar marcada.
        let before = self.selected(document, select);
        let mut changed = vec![select];
        for other in options(document, select) {
            let is_chosen = Some(other) == option;
            if is_chosen || Some(other) == before || self.is_marked(document, other) {
                changed.push(other);
            }
            self.entry(other).checked = Some(is_chosen);
        }
        self.entry(select).checked = Some(option.is_some());
        changed
    }

    /// Marca o desmarca una casilla. De un grupo de botones de radio solo puede haber uno marcado. Devuelve los que han cambiado.
    pub fn set_checked(&mut self, document: &Document, node: NodeId, value: bool) -> Vec<NodeId> {
        if document.is_html(node, &names::OPTION) {
            let select = owner_select(document, node);
            let Some(select) = select else {
                self.entry(node).checked = Some(value);
                return vec![node];
            };
            let is_multiple = document.attr(select, &names::MULTIPLE).is_some();
            if value && !is_multiple {
                return self.select(document, select, Some(node));
            }
            let before = self.selected(document, select);
            self.entry(node).checked = Some(value);
            // La lista también cambia (`value`, y si vale), y en un desplegable puede pasar a verse otra.
            let after = if is_multiple { None } else { self.selected(document, select) };
            return [Some(select), Some(node), before.filter(|_| !is_multiple), after].into_iter().flatten().collect();
        }
        let mut changed = vec![node];
        if value && document.is_html(node, &names::INPUT) && input_type(document, node) == "radio" {
            for other in radio_group(document, node) {
                if other != node && self.is_checked(document, other) {
                    self.entry(other).checked = Some(false);
                    changed.push(other);
                }
            }
        }
        self.entry(node).checked = Some(value);
        changed
    }

    pub fn is_indeterminate(&self, node: NodeId) -> bool {
        self.get(node).is_some_and(|f| f.is_indeterminate)
    }

    pub fn set_indeterminate(&mut self, node: NodeId, value: bool) {
        self.entry(node).is_indeterminate = value;
    }

    /// Lo seleccionado en un campo de texto. Sin nada, el cursor está al principio.
    pub fn selection(&self, node: NodeId) -> (usize, usize) {
        self.get(node).and_then(|f| f.selection).unwrap_or((0, 0))
    }

    /// Vuelve a lo que dice el documento.
    pub fn reset(&mut self, document: &Document, node: NodeId) {
        self.chosen.get_mut().1.clear();
        let before = self.known.remove(&node).filter(|_| is_text(document, node));
        if let Some(before) = before {
            // El cursor se queda donde estaba, salvo que cambie lo que pone.
            let now = self.value(document, node);
            let has_changed = before.value.is_some_and(|value| value != now);
            let end = now.encode_utf16().count();
            self.entry(node).selection = if has_changed { Some((end, end)) } else { before.selection };
        }
        if document.is_html(node, &names::SELECT) {
            for option in options(document, node) {
                self.known.remove(&option);
            }
        }
    }

    pub fn forget(&mut self, document: &Document) {
        self.known.retain(|node, _| document.is_alive(*node));
    }

    // ------------------------------------------------------------------ lo que se ve

    /// El texto que enseña, si no es el del documento.
    pub fn shown_text(&self, document: &Document, node: NodeId) -> Option<Arc<str>> {
        let is_password = document.is_html(node, &names::INPUT) && input_type(document, node) == "password";
        if is_password {
            let value = self.value(document, node);
            return Some("•".repeat(value.chars().count()).into());
        }
        let field = self.get(node)?;
        field.typed.as_deref().or(field.value.as_deref()).map(Arc::from)
    }

    /// Lo que cambia en los estados que se deducen del documento.
    pub fn adjust_state(&self, document: &Document, node: NodeId, state: &mut ElementState) {
        use ElementState as S;
        let Some(name) = document.html_name(node) else { return };
        let mut put = |which: ElementState, on: bool| *state = if on { *state | which } else { state.without(which) };
        match *name {
            names::OPTION => put(S::CHECKED, self.is_checked(document, node)),
            names::INPUT | names::TEXTAREA => {
                let field = self.get(node);
                if let Some(checked) = field.and_then(|f| f.checked) {
                    put(S::CHECKED, checked);
                }
                if self.is_indeterminate(node) {
                    put(S::INDETERMINATE, true);
                }
                if let Some(value) = field.and_then(|f| f.value.as_ref()) {
                    let has_hint = document.attr(node, &names::PLACEHOLDER).is_some();
                    put(S::PLACEHOLDER_SHOWN, has_hint && value.is_empty());
                }
                if *name == names::INPUT && !is_text(document, node) {
                    // Los demás no tienen texto de ejemplo.
                    *state = state.without(S::PLACEHOLDER_SHOWN);
                }
                self.adjust_validity(document, node, state);
            }
            names::SELECT => self.adjust_validity(document, node, state),
            _ => {}
        }
    }

    fn adjust_validity(&self, document: &Document, node: NodeId, state: &mut ElementState) {
        use ElementState as S;
        // Lo que no se puede cambiar no se comprueba.
        if state.intersects(S::DISABLED) || document.attr(node, &names::READONLY).is_some() {
            return;
        }
        *state |= if self.problem(document, node).is_none() { S::VALID } else { S::INVALID };
        let kind = if document.is_html(node, &names::INPUT) { input_type(document, node) } else { String::new() };
        let Some(steps) = Steps::of(document, node, &kind) else { return };
        *state |= match self.number(document, node, &kind) {
            // Sin nada puesto, Chromium dice que está dentro aunque no haya de qué.
            None => S::IN_RANGE,
            Some(_) if steps.min.is_none() && steps.max.is_none() => S::NONE,
            Some(value) if steps.is_outside(value) == (false, false) => S::IN_RANGE,
            Some(_) => S::OUT_OF_RANGE,
        };
    }

    /// El valor de un campo de números o de fechas, como número.
    pub fn number(&self, document: &Document, node: NodeId, input_type: &str) -> Option<f64> {
        let value = self.value(document, node);
        match Kind::of(input_type) {
            Some(kind) => dates::parse(kind, &value),
            None if matches!(input_type, "number" | "range") => number(&value),
            None => None,
        }
    }

    /// El primer motivo por el que no vale lo que hay en un campo. `None` si vale.
    pub fn problem(&self, document: &Document, node: NodeId) -> Option<&'static str> {
        self.problems(document, node).first().copied()
    }

    /// Por qué no vale lo que hay en un campo, con los nombres de `ValidityState`.
    pub fn problems(&self, document: &Document, node: NodeId) -> Vec<&'static str> {
        let attr = |name: Name| document.attr(node, &name);
        let kind = if document.is_html(node, &names::INPUT) { input_type(document, node) } else { String::new() };
        let mut out = Vec::new();
        if matches!(kind.as_str(), "hidden" | "submit" | "reset" | "button" | "image") {
            return out;
        }
        if self.is_half_done(node) {
            out.push("badInput");
        }
        let value = self.value(document, node);
        let can_change = attr(names::DISABLED).is_none() && attr(names::READONLY).is_none();
        if attr(names::REQUIRED).is_some() && can_change {
            let is_missing = match kind.as_str() {
                "checkbox" => !self.is_checked(document, node),
                "radio" => {
                    !self.is_checked(document, node)
                        && !radio_group(document, node).iter().any(|n| self.is_checked(document, *n))
                }
                _ => value.is_empty(),
            };
            if is_missing {
                out.push("valueMissing");
            }
        }
        if value.is_empty() || matches!(kind.as_str(), "checkbox" | "radio") {
            return out;
        }
        let is_mistyped = match kind.as_str() {
            "email" => !is_email(&value, attr(names::MULTIPLE).is_some()),
            "url" => faro_url::Url::parse(&value).is_err(),
            _ => false,
        };
        if is_mistyped {
            out.push("typeMismatch");
        }
        // Las longitudes solo cuentan para lo que se ha escrito, no para lo que ya venía.
        if self.get(node).is_some_and(|f| f.value.is_some()) {
            let length = value.encode_utf16().count() as f64;
            if attr(names::MINLENGTH).and_then(number).is_some_and(|min| length < min) {
                out.push("tooShort");
            }
        }
        if let Some(steps) = Steps::of(document, node, &kind)
            && let Some(own) = self.number(document, node, &kind)
        {
            let (is_under, is_over) = steps.is_outside(own);
            if is_under {
                out.push("rangeUnderflow");
            }
            if is_over {
                out.push("rangeOverflow");
            }
            // Un deslizador se pone solo donde puede.
            if kind != "range" && steps.is_off_step(own) {
                out.push("stepMismatch");
            }
        }
        out
    }

    /// Lo escrito está a medias y no es un valor: un `-` en un campo de números, o una fecha sin año.
    fn is_half_done(&self, node: NodeId) -> bool {
        self.get(node).is_some_and(|f| {
            let is_number_off = f.typed.as_ref().is_some_and(|text| !text.is_empty() && number(text).is_none());
            is_number_off || f.pieces.is_some_and(|pieces| !pieces.is_empty())
        })
    }

    // ------------------------------------------------------------------ fechas por partes

    /// Lo que hay en un campo de fecha: cómo se escribe, qué límites tiene y qué valores hay puestos.
    fn date(&self, document: &Document, node: NodeId) -> Option<(Rc<Pattern>, Steps, Values)> {
        if !document.is_html(node, &names::INPUT) {
            return None;
        }
        let input_type = input_type(document, node);
        let kind = Kind::of(&input_type)?;
        let steps = Steps::of(document, node, &input_type)?;
        let known = self.get(node).and_then(|f| f.pieces);
        let values = known.unwrap_or_else(|| Values::of(kind, &self.value(document, node)));
        // Los segundos solo se enseñan si sirven de algo.
        let step = steps.step.unwrap_or(steps.default_step);
        let is_loose = |unit: f64| step % unit != 0.0 || steps.min.is_some_and(|min| min % unit != 0.0);
        let has = |unit: Unit| values.get(unit).is_some_and(|value| value != 0);
        let has_millis = kind.has_time() && (is_loose(1000.0) || has(Unit::Milli));
        let has_seconds = kind.has_time() && (is_loose(60_000.0) || has(Unit::Second));
        let pattern = self.patterns.get(kind, has_seconds, has_millis);
        // Las partes guardadas ya están como en la pantalla.
        let values = if known.is_some() { values } else { values.on_clock(&pattern) };
        Some((pattern, steps, values))
    }

    /// Las partes de un campo de fecha, para dibujarlas. Ninguna en los demás.
    pub fn date_parts(&self, document: &Document, node: NodeId) -> Vec<DatePart> {
        let Some((pattern, steps, values)) = self.date(document, node) else { return Vec::new() };
        let typing = self.get(node).map(|f| &f.typing);
        let mut index = 0;
        let part = |piece: &Piece| {
            let unit = match piece {
                Piece::Text(text) => {
                    return DatePart { piece: DatePiece::Text, text: Arc::from(&**text), widest: Vec::new() };
                }
                Piece::Unit(unit) => *unit,
            };
            let is_here = typing.is_some_and(|typing| typing.at == Some(index));
            index += 1;
            // Mientras se escribe, un cero se ve aunque todavía no valga nada.
            let pending = typing.filter(|_| is_here && values.get(unit).is_none()).and_then(Typing::pending);
            let text = match values.get(unit).or(pending) {
                Some(value) => pattern.text(unit, value),
                None => pattern.blank(unit),
            };
            let widest = match unit {
                Unit::Month if !pattern.months.is_empty() => pattern.months.clone(),
                Unit::Meridiem => pattern.halves.clone(),
                _ => vec![pattern.text(unit, dates::range(&pattern, &steps, unit).1)],
            };
            let widest = widest.into_iter().chain([pattern.blank(unit)]).map(Arc::from).collect();
            DatePart { piece: piece_of(unit), text: text.into(), widest }
        };
        pattern.pieces.iter().map(part).collect()
    }

    /// En qué parte de un campo de fecha está el teclado.
    pub fn focused_piece(&self, document: &Document, node: NodeId) -> Option<DatePiece> {
        let at = self.get(node)?.typing.at?;
        let (pattern, ..) = self.date(document, node)?;
        Some(pattern.units().nth(at).map_or(DatePiece::Button, piece_of))
    }

    /// Pone el teclado en una parte: la primera, el botón del final o la de debajo del ratón. Sin ninguna, se queda en la que estaba.
    pub fn focus_piece(&mut self, document: &Document, node: NodeId, piece: Option<DatePiece>) {
        let Some((pattern, ..)) = self.date(document, node) else { return };
        let old = self.get(node).and_then(|f| f.typing.at);
        let at = match piece {
            Some(DatePiece::Button) => Some(pattern.units().count()),
            Some(piece) => pattern.units().position(|unit| piece_of(unit) == piece).or(old),
            None => old,
        };
        self.entry(node).typing.go(at.or(Some(0)));
    }

    /// El teclado se ha ido a otra parte.
    pub fn leave_pieces(&mut self, node: NodeId) {
        if let Some(field) = self.known.get_mut(&node) {
            field.typing.go(None);
        }
    }

    /// Hace algo en un campo de fecha y pone el valor que resulte.
    pub fn edit_date(
        &mut self,
        document: &Document,
        node: NodeId,
        year: i64,
        work: impl FnOnce(&mut Desk<'_>) -> Done,
    ) -> Done {
        let Some((pattern, steps, mut values)) = self.date(document, node) else { return Done::Nothing };
        let mut typing = self.entry(node).typing.clone();
        let mut desk = Desk { pattern: &pattern, steps: &steps, values: &mut values, typing: &mut typing, year };
        let done = work(&mut desk);
        let field = self.entry(node);
        field.typing = typing;
        if done == Done::Changed {
            let value = values.number(&pattern).and_then(|number| dates::write(pattern.kind, number));
            field.pieces = if value.is_some() { None } else { Some(values) };
            field.value = Some(value.unwrap_or_default());
        }
        done
    }

    /// Da unos pasos: `stepUp`, `stepDown` y las flechas. `None` si no hay que cambiar nada.
    pub fn walked(&self, document: &Document, node: NodeId, count: f64) -> Option<String> {
        let input_type = input_type(document, node);
        let steps = Steps::of(document, node, &input_type)?;
        let now = self.number(document, node, &input_type).unwrap_or(0.0);
        let to = steps.walk(now, &self.value(document, node), count)?;
        match Kind::of(&input_type) {
            Some(kind) => dates::write(kind, to),
            None => Some(dates::step_text(to)),
        }
    }

    /// Cómo hay que dibujar un control.
    pub fn control(&self, document: &Document, node: NodeId) -> Control {
        let mut control = Control::from_document(document, node);
        control.is_checked = self.is_checked(document, node);
        control.is_indeterminate = self.is_indeterminate(node);
        if document.is_html(node, &names::INPUT) {
            let value = self.value(document, node);
            match input_type(document, node).as_str() {
                "range" => {
                    let Some(steps) = Steps::of(document, node, "range") else { return control };
                    control.fraction = number(&value).map(|value| steps.fraction(value));
                    let marks = suggestions(document, node).filter_map(|s| number(&s.value));
                    let marks = marks.filter(|v| steps.is_outside(*v) == (false, false) && !steps.is_off_step(*v));
                    control.marks = marks.take(MARKS).map(|v| steps.fraction(v)).collect();
                }
                "color" => {
                    let hex = u32::from_str_radix(value.trim_start_matches('#'), 16).ok();
                    control.color = hex.map(faro_base::Color::from_hex);
                }
                kind if Kind::of(kind).is_some() => control.piece = self.focused_piece(document, node),
                _ => {
                    control.has_list = is_text(document, node)
                        && document.attr(node, &names::LIST).is_some()
                        && suggestions(document, node).next().is_some();
                }
            }
        }
        control
    }
}

fn piece_of(unit: Unit) -> DatePiece {
    match unit {
        Unit::Day => DatePiece::Day,
        Unit::Month => DatePiece::Month,
        Unit::Year => DatePiece::Year,
        Unit::Week => DatePiece::Week,
        Unit::Hour => DatePiece::Hour,
        Unit::Minute => DatePiece::Minute,
        Unit::Second => DatePiece::Second,
        Unit::Milli => DatePiece::Milli,
        Unit::Meridiem => DatePiece::Meridiem,
    }
}

/// Verdadero si es una dirección de correo, o varias separadas por comas.
fn is_email(value: &str, is_list: bool) -> bool {
    let is_word =
        |s: &str, extra: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || extra.contains(c));
    let is_valid = |email: &str| {
        email.split_once('@').is_some_and(|(user, host)| {
            is_word(user, ".!#$%&'*+/=?^_`{|}~-")
                && host
                    .split('.')
                    .all(|part| is_word(part, "-") && !part.starts_with('-') && !part.ends_with('-') && part.len() < 64)
        })
    };
    if is_list { value.split(',').all(|e| is_valid(e.trim())) } else { is_valid(value) }
}

/// Los botones de radio del mismo grupo: el mismo nombre y el mismo formulario.
pub(crate) fn radio_group(document: &Document, node: NodeId) -> Vec<NodeId> {
    let name = document.attr(node, &names::NAME).unwrap_or("");
    if name.is_empty() {
        return vec![node];
    }
    let form = document.form_owner(node);
    let is_same = |n: &NodeId| {
        document.is_html(*n, &names::INPUT)
            && document.attr(*n, &names::NAME) == Some(name)
            && input_type(document, *n) == "radio"
            && document.form_owner(*n) == form
    };
    document.descendants(document.tree_root(node)).filter(is_same).collect()
}
