//! Controles de formulario: lo que muestran y cuánto miden (HTML §15.5).

use std::borrow::Cow;
use std::sync::Arc;

use faro_base::Lu;
use faro_css::ComputedStyle;
use faro_css::values::{AlignKeyword, Appearance, BoxSize, Overflow, TextOverflow};
use faro_dom::{Element, Name, NodeId, names};

use super::replaced::alternative;
use super::{Builder, Proto};
use crate::engine::Edge;
use crate::inline;
use crate::input::{DatePart, NaturalSize};
use crate::sizing;
use crate::tree::{BoxKind, DatePiece, FieldText, Pseudo, Replaced, ReplacedKind, Source};

impl Builder<'_> {
    /// Llena la caja de un elemento que no muestra a sus hijos tal cual. `false` si se llena como cualquier otro.
    pub(super) fn fill_special(&mut self, node: NodeId, style: &Arc<ComputedStyle>, proto: &mut Proto) -> bool {
        let document = self.document;
        let Some(element) = document.element(node) else { return false };
        // Ningún control se estira a lo ancho, ni siendo un bloque: mide lo que lleva dentro.
        match document.html_name(node) {
            Some(&names::BUTTON) => {
                proto.b.shrinks = true;
                (proto.b.content_edge, proto.b.content_spills) = (Edge::Center, false);
                false
            }
            Some(&names::INPUT) => {
                self.input(node, element, style, proto);
                true
            }
            Some(&names::TEXTAREA) => {
                let own = self.content.control_text(node);
                let text: Arc<str> =
                    own.or_else(|| document.text_content(node).map(Arc::<str>::from)).unwrap_or_default();
                self.shown_text(node, &text, element, style, proto);
                let number = |name: &Name, default| positive(element.attr(name)).unwrap_or(default);
                let columns = number(&names::COLS, 20);
                // Deja sitio para la barra aunque no se vea.
                let has_bar = proto.b.overflow[1] != Overflow::Hidden;
                let bar = if has_bar { Lu::px(16) } else { Lu::ZERO };
                proto.b.shrinks = true;
                proto.b.auto_size.width = Some(inline::field_width(self.fonts, style, columns, false) + bar);
                let rows = i32::try_from(number(&names::ROWS, 2)).unwrap_or(i32::MAX);
                proto.b.auto_size.height = Some(inline::line_height(self.fonts, style) * rows);
                true
            }
            // Una lista siempre a la vista lleva sus opciones como cualquier otra caja; el desplegable cerrado, solo la elegida.
            Some(&names::SELECT) if list_rows(element).is_some() => {
                proto.b.shrinks = true;
                false
            }
            Some(&names::SELECT) => {
                self.select(node, style, proto);
                true
            }
            Some(&names::OPTION) if self.select_above(node) => {
                let label = self.option_label(node);
                let children = vec![Proto::text(Source::Generated(node), &label, style.clone())];
                self.arrange(proto, children);
                true
            }
            Some(&names::IMG) => {
                let text = alternative(element).unwrap_or("");
                let children = vec![Proto::text(Source::Generated(node), text, style.clone())];
                self.arrange(proto, children);
                true
            }
            _ => false,
        }
    }

    fn input(&mut self, node: NodeId, element: &Element, style: &Arc<ComputedStyle>, proto: &mut Proto) {
        let kind = element.attr(&names::TYPE).unwrap_or("").to_ascii_lowercase();
        let value = self.content.control_text(node);
        let value = value.or_else(|| element.attr(&names::VALUE).map(Arc::from));
        (proto.b.content_edge, proto.b.content_spills, proto.b.shrinks) = (Edge::Center, false, true);
        let label = match kind.as_str() {
            "submit" => Some(value.clone().unwrap_or_else(|| "Enviar".into())),
            "reset" => Some(value.clone().unwrap_or_else(|| "Restablecer".into())),
            "button" => Some(value.clone().unwrap_or_default()),
            _ => None,
        };
        if let Some(label) = label {
            self.arrange(proto, vec![Proto::text(Source::Generated(node), &label, style.clone())]);
            return;
        }
        // El texto de un campo se queda en medio aunque no quepa.
        proto.b.content_spills = true;
        if kind == "file" {
            self.file(node, element.attr(&names::MULTIPLE).is_some(), style, proto);
            return;
        }
        let parts = self.content.date_parts(node);
        if !parts.is_empty() {
            self.date(node, &parts, kind == "time", style, proto);
            return;
        }
        self.field_text(node, value.as_deref().unwrap_or_default(), element, style, proto);
        let size = positive(element.attr(&names::SIZE)).unwrap_or(20);
        proto.b.auto_size.width = Some(inline::field_width(self.fonts, style, size, true));
        proto.b.auto_size.height = Some(inline::field_line_height(self.fonts, style));
    }

    /// Un campo de fecha: sus partes, y al final el botón que abre el calendario.
    fn date(&mut self, node: NodeId, parts: &[DatePart], is_time: bool, style: &Arc<ComputedStyle>, proto: &mut Proto) {
        /// El relleno de los lados de cada parte, que Blink suma sin mirar si la página lo ha cambiado.
        const PADDING: f32 = 2.0;
        let look = |piece: DatePiece| {
            let own = self.styles.pseudo(node, Pseudo::Date(piece)).cloned();
            own.unwrap_or_else(|| Arc::new(ComputedStyle::inheriting(style)))
        };
        let source = |piece: DatePiece| Source::Pseudo(node, Pseudo::Date(piece));
        let edit_style = look(DatePiece::Edit);
        let measure = |text: &str| inline::text_width(self.fonts, &edit_style, text).to_f32();
        let (mut fields, mut width) = (Vec::with_capacity(parts.len()), 0.0);
        for part in parts {
            let own = look(part.piece);
            let widest = part.widest.iter().chain([&part.text]).map(|text| measure(text)).fold(0.0, f32::max);
            width += widest + if part.widest.is_empty() { 0.0 } else { PADDING };
            if !own.display().is_none() {
                let mut field = Proto::inline(source(part.piece), BoxKind::Inline, own.clone());
                field.children.push(Proto::text(source(part.piece), &part.text, own));
                fields.push(field);
            }
        }
        let boxed = |this: &mut Self, piece: DatePiece, children: Vec<Proto>| {
            let own = look(piece);
            let (kind, inline_level) = super::kind_for(&own);
            let mut out = this.styled_box(source(piece), own, kind, inline_level);
            this.arrange(&mut out, children);
            out
        };
        let fields = boxed(self, DatePiece::Fields, fields);
        let mut edit = boxed(self, DatePiece::Edit, vec![fields]);
        edit.b.auto_size.width = Some(Lu::from_f32(width.ceil()));
        let mut children = vec![edit];
        let own = look(DatePiece::Button);
        if !own.display().is_none() {
            let kind = if is_time { ReplacedKind::Clock } else { ReplacedKind::Calendar };
            let icon = Replaced { kind, natural: NaturalSize::default(), image: None };
            children.push(self.styled_box(source(DatePiece::Button), own, BoxKind::Replaced(icon), false));
        }
        children.retain(|child| !child.b.style.display().is_none());
        let frame = boxed(self, DatePiece::Frame, children);
        self.arrange(proto, vec![frame]);
    }

    /// Selector de archivos: un botón, que tiene su propio estilo, y el nombre de lo elegido.
    fn file(&mut self, node: NodeId, is_multiple: bool, style: &Arc<ComputedStyle>, proto: &mut Proto) {
        let mut children = Vec::new();
        if let Some(own) = self.styles.pseudo(node, Pseudo::FileButton).cloned().filter(|s| !s.display().is_none()) {
            let source = Source::Pseudo(node, Pseudo::FileButton);
            let (kind, inline_level) = super::kind_for(&own);
            let mut button = self.styled_box(source, own.clone(), kind, inline_level);
            button.b.content_edge = Edge::Center;
            let label = if is_multiple { "Elegir archivos" } else { "Seleccionar archivo" };
            self.arrange(&mut button, vec![Proto::text(source, label, own)]);
            children.push(button);
        }
        let chosen = self.content.control_text(node).unwrap_or_else(|| "Sin archivos seleccionados".into());
        children.push(Proto::text(Source::Generated(node), &chosen, style.clone()));
        self.arrange(proto, children);
        proto.b.content_edge = Edge::Start;
    }

    /// Lo escrito en un campo de una línea o, si está vacío, el texto de ejemplo. Los saltos que lleve no se ven.
    fn field_text(
        &mut self,
        node: NodeId,
        value: &str,
        element: &Element,
        style: &Arc<ComputedStyle>,
        proto: &mut Proto,
    ) {
        let value = one_line(value);
        let hint = if value.is_empty() { one_line(element.attr(&names::PLACEHOLDER).unwrap_or("")) } else { "".into() };
        let (mut text, shows) = if !hint.is_empty() {
            (self.hint(node, &hint, style), FieldText::Hint)
        } else if value.is_empty() {
            (Proto::inline(Source::Generated(node), BoxKind::LineBreak, style.clone()), FieldText::Value)
        } else {
            let is_typing = *style.text_overflow() != TextOverflow::Clip && self.content.is_typing(node);
            let shows = if is_typing { FieldText::Typing } else { FieldText::Value };
            (Proto::text(Source::Generated(node), &value, style.clone()), shows)
        };
        super::text::Collapser::keeping().run(std::slice::from_mut(&mut text));
        proto.children.push(text);
        proto.b.field = Some(shows);
    }

    /// El texto de ejemplo de un campo.
    fn hint(&self, node: NodeId, text: &str, style: &Arc<ComputedStyle>) -> Proto {
        let own = self.styles.pseudo(node, Pseudo::Placeholder).cloned();
        Proto::text(Source::Pseudo(node, Pseudo::Placeholder), text, own.unwrap_or_else(|| style.clone()))
    }

    /// Lo escrito en un `<textarea>` o, si está vacío, el texto de ejemplo.
    fn shown_text(
        &mut self,
        node: NodeId,
        value: &str,
        element: &Element,
        style: &Arc<ComputedStyle>,
        proto: &mut Proto,
    ) {
        let hint = element.attr(&names::PLACEHOLDER).unwrap_or("");
        let text = if value.is_empty() && !hint.is_empty() {
            self.hint(node, hint, style)
        } else if value.is_empty() {
            // Un campo vacío también tiene una línea: es donde está el cursor, y con ella se alinea con el texto de al lado.
            Proto::inline(Source::Generated(node), BoxKind::LineBreak, style.clone())
        } else {
            Proto::text(Source::Generated(node), value, style.clone())
        };
        let mut children = vec![text];
        self.lines(&mut children, false);
        proto.children.append(&mut children);
    }

    /// Lo que se lee de una opción: su `label` o, si no lo tiene, su texto, con los espacios juntados.
    fn option_label(&self, option: NodeId) -> String {
        let text = self.document.attr(option, &names::LABEL).filter(|label| !label.is_empty()).map(str::to_string);
        let text = text.unwrap_or_else(|| self.document.text_content(option).unwrap_or_default());
        text.split_ascii_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// Está dentro de un `<select>`, directamente o en un grupo.
    fn select_above(&self, node: NodeId) -> bool {
        let document = self.document;
        document.ancestors(node).take(2).any(|n| document.is_html(n, &names::SELECT))
    }

    /// El título de un grupo de una lista, que va encima de sus opciones. No es un elemento: ocupa lo que una opción.
    pub(super) fn group_label(&mut self, node: NodeId, style: &Arc<ComputedStyle>) -> Option<Proto> {
        let document = self.document;
        if !document.is_html(node, &names::OPTGROUP) || !self.select_above(node) {
            return None;
        }
        let text = document.attr(node, &names::LABEL).unwrap_or("");
        let text = text.split_ascii_whitespace().collect::<Vec<_>>().join(" ");
        let own = Arc::new(ComputedStyle::inheriting(style));
        let source = Source::Generated(node);
        let mut label = Proto::new(source, BoxKind::Block, own.clone());
        // El relleno de una opción: dos píxeles a cada lado y uno por debajo, y 1.2em como poco.
        label.b.content_indent = Lu::px(2);
        label.b.auto_size.width = Some(inline::text_width(self.fonts, &own, &text) + Lu::px(4));
        let line = inline::line_height(self.fonts, &own).max(Lu::from_f32(1.2 * own.font_size().px));
        label.b.auto_size.height = Some(line + Lu::px(1));
        self.arrange(&mut label, vec![Proto::text(source, &text, own)]);
        Some(label)
    }

    /// El alto de una lista: tantas filas como diga, cada una del alto de su primera opción.
    pub(super) fn list_height(&self, node: NodeId, style: &ComputedStyle, proto: &mut Proto) {
        let Some(element) = self.document.element(node) else { return };
        let is_select = self.document.is_html(node, &names::SELECT);
        let Some(rows) = list_rows(element).filter(|_| is_select) else { return };
        let row = match self.first_option(proto) {
            Some(option) => {
                let own = &option.b.style;
                let fixed = |size: &BoxSize| match size {
                    BoxSize::Length(length) => sizing::definite_length(length, None),
                    _ => None,
                };
                let line = inline::line_height(self.fonts, own);
                let content =
                    fixed(own.height()).unwrap_or_else(|| fixed(own.min_height()).unwrap_or(Lu::ZERO).max(line));
                content + sizing::edges(&option.b, None).insets().vertical()
            }
            // Sin opciones, Chromium reserva 1.2em por fila.
            None => Lu::from_f32((1.2 * style.font_size().px).floor()),
        };
        proto.b.auto_size.height = Some(row * i32::try_from(rows).unwrap_or(i32::MAX));
    }

    fn first_option<'p>(&self, proto: &'p Proto) -> Option<&'p Proto> {
        proto.children.iter().find_map(|child| match child.b.source {
            Source::Element(node) if self.document.is_html(node, &names::OPTION) => Some(child),
            _ => self.first_option(child),
        })
    }

    /// Lista desplegable cerrada: se ve la opción elegida, y mide lo que la más larga.
    fn select(&mut self, node: NodeId, style: &Arc<ComputedStyle>, proto: &mut Proto) {
        let document = self.document;
        let options: Vec<NodeId> =
            document.descendants(node).filter(|n| document.is_html(*n, &names::OPTION)).collect();
        let marked = || options.iter().rfind(|o| document.attr(**o, &names::SELECTED).is_some()).copied();
        let chosen = self.content.selected_option(node).or_else(marked).or(options.first().copied());
        let widths = options.iter().map(|o| inline::text_width(self.fonts, style, &self.option_label(*o)));
        let width = Lu::px(widths.max().unwrap_or(Lu::ZERO).ceil());
        // Con su aspecto propio lleva la flecha, y un píxel por encima y por debajo de las letras sin contar `line-height`.
        let is_native = *style.appearance() != Appearance::None;
        // El sitio de la flecha y lo que rodea a las letras no salen del estilo, y crecen con `zoom`.
        let own = |px: f32| Lu::from_f32(px * style.effective_zoom());
        proto.b.auto_size.width = Some(if is_native { width + own(16.0) } else { width });
        proto.b.auto_size.height = Some(if is_native {
            Lu::px(inline::font_metrics(self.fonts, style).height().round()) + own(2.0)
        } else {
            inline::line_height(self.fonts, style)
        });
        // Es el único control en el que `align-items` mueve el texto.
        proto.b.content_edge = match style.align_items().keyword {
            AlignKeyword::Start | AlignKeyword::SelfStart | AlignKeyword::FlexStart | AlignKeyword::FlowStart => {
                Edge::Start
            }
            AlignKeyword::End | AlignKeyword::SelfEnd | AlignKeyword::FlexEnd | AlignKeyword::FlowEnd => Edge::End,
            _ => Edge::Center,
        };
        proto.b.shrinks = true;
        proto.b.content_indent = if is_native { own(4.0) } else { Lu::ZERO };
        let text = chosen.map(|o| self.option_label(o)).unwrap_or_default();
        self.arrange(proto, vec![Proto::text(Source::Generated(node), &text, style.clone())]);
    }
}

/// Un texto sin sus saltos de línea.
fn one_line(text: &str) -> Cow<'_, str> {
    if text.contains(['\n', '\r']) { text.replace(['\n', '\r'], "").into() } else { text.into() }
}

impl crate::tree::LayoutBox {
    /// Puede tener cajas dentro.
    pub(super) fn kind_has_children(&self) -> bool {
        !matches!(
            self.kind,
            BoxKind::Replaced(_)
                | BoxKind::LineBreak
                | BoxKind::WordBreak
                | BoxKind::Text(_)
                | BoxKind::Marker(_)
                | BoxKind::TableColumn
        )
    }
}

/// Las filas que enseña un `<select>` que es una lista siempre a la vista: las de `size`, o cuatro si se pueden elegir varias. `None` si es
/// un desplegable.
pub fn list_rows(element: &Element) -> Option<u32> {
    let size = positive(element.attr(&names::SIZE));
    let is_multiple = element.attr(&names::MULTIPLE).is_some();
    size.filter(|size| is_multiple || *size > 1).or(is_multiple.then_some(4))
}

/// Entero mayor que cero de un atributo.
fn positive(text: Option<&str>) -> Option<u32> {
    let text = text?.trim_ascii_start();
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    // Un valor disparatado no debe pedir una caja imposible.
    text[..digits].parse::<u32>().ok().filter(|n| *n > 0).map(|n| n.min(10_000))
}
