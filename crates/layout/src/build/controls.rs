//! Controles de formulario: lo que muestran y cuánto miden (HTML §15.5).

use std::sync::Arc;

use faro_base::Lu;
use faro_css::ComputedStyle;
use faro_css::values::{Appearance, Overflow};
use faro_dom::{Element, Name, NodeId, names};

use super::{Builder, Proto};
use crate::engine::Edge;
use crate::inline;
use crate::input::{DatePart, NaturalSize};
use crate::tree::{BoxKind, DatePiece, Pseudo, Replaced, ReplacedKind, Source};

impl Builder<'_> {
    /// Llena la caja de un elemento que no muestra a sus hijos tal cual. `false` si se llena como cualquier otro.
    pub(super) fn fill_special(&mut self, node: NodeId, style: &Arc<ComputedStyle>, proto: &mut Proto) -> bool {
        let document = self.document;
        let Some(element) = document.element(node) else { return false };
        match document.html_name(node) {
            Some(&names::BUTTON) => {
                proto.b.shrinks = true;
                proto.b.content_edge = Edge::Center;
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
                proto.b.auto_size.width = Some(inline::field_width(self.fonts, style, columns, false) + bar);
                let rows = i32::try_from(number(&names::ROWS, 2)).unwrap_or(i32::MAX);
                proto.b.auto_size.height = Some(inline::line_height(self.fonts, style) * rows);
                true
            }
            Some(&names::SELECT) => {
                self.select(node, style, proto);
                true
            }
            Some(&names::IMG) => {
                let alt = element.attr(&names::ALT).unwrap_or("");
                let children = vec![Proto::text(Source::Generated(node), alt, style.clone())];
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
        proto.b.content_edge = Edge::Center;
        let label = match kind.as_str() {
            "submit" => Some(value.clone().unwrap_or_else(|| "Enviar".into())),
            "reset" => Some(value.clone().unwrap_or_else(|| "Restablecer".into())),
            "button" => Some(value.clone().unwrap_or_default()),
            _ => None,
        };
        if let Some(label) = label {
            proto.b.shrinks = true;
            self.arrange(proto, vec![Proto::text(Source::Generated(node), &label, style.clone())]);
            return;
        }
        if kind == "file" {
            self.file(node, element.attr(&names::MULTIPLE).is_some(), style, proto);
            return;
        }
        let parts = self.content.date_parts(node);
        if !parts.is_empty() {
            self.date(node, &parts, kind == "time", style, proto);
            return;
        }
        self.shown_text(node, &value.unwrap_or_default(), element, style, proto);
        proto.b.scrolls_text = true;
        let size = positive(element.attr(&names::SIZE)).unwrap_or(20);
        proto.b.auto_size.width = Some(inline::field_width(self.fonts, style, size, true));
        proto.b.auto_size.height = Some(inline::line_height(self.fonts, style));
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
        proto.b.shrinks = true;
    }

    /// Lo escrito en un campo o, si está vacío, el texto de ayuda.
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
            let own = self.styles.pseudo(node, Pseudo::Placeholder).cloned();
            Proto::text(Source::Pseudo(node, Pseudo::Placeholder), hint, own.unwrap_or_else(|| style.clone()))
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

    /// Lista desplegable cerrada: se ve la opción elegida, y mide lo que la más larga.
    fn select(&mut self, node: NodeId, style: &Arc<ComputedStyle>, proto: &mut Proto) {
        let document = self.document;
        let options: Vec<NodeId> =
            document.descendants(node).filter(|n| document.is_html(*n, &names::OPTION)).collect();
        let marked = || options.iter().rfind(|o| document.attr(**o, &names::SELECTED).is_some()).copied();
        let chosen = self.content.selected_option(node).or_else(marked).or(options.first().copied());
        let label = |option: NodeId| {
            let text = document.attr(option, &names::LABEL).map(str::to_string);
            let text = text.unwrap_or_else(|| document.text_content(option).unwrap_or_default());
            text.split_ascii_whitespace().collect::<Vec<_>>().join(" ")
        };
        let widths = options.iter().map(|o| inline::text_width(self.fonts, style, &label(*o)));
        let width = Lu::px(widths.max().unwrap_or(Lu::ZERO).ceil());
        // Con su aspecto propio lleva la flecha, y un píxel por encima y por debajo de las letras sin contar `line-height`.
        let is_native = *style.appearance() != Appearance::None;
        proto.b.auto_size.width = Some(if is_native { width + Lu::px(16) } else { width });
        proto.b.auto_size.height = Some(if is_native {
            Lu::px(inline::font_metrics(self.fonts, style).height().round() + 2)
        } else {
            inline::line_height(self.fonts, style)
        });
        proto.b.content_edge = Edge::Center;
        proto.b.content_indent = if is_native { Lu::px(4) } else { Lu::ZERO };
        let text = chosen.map(label).unwrap_or_default();
        self.arrange(proto, vec![Proto::text(Source::Generated(node), &text, style.clone())]);
    }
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

/// Entero mayor que cero de un atributo.
fn positive(text: Option<&str>) -> Option<u32> {
    let text = text?.trim_ascii_start();
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    // Un valor disparatado no debe pedir una caja imposible.
    text[..digits].parse::<u32>().ok().filter(|n| *n > 0).map(|n| n.min(10_000))
}
