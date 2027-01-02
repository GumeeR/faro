//! Lo que se retoca después de la cascada: combinaciones de propiedades que la norma, o la costumbre, convierte en otras.

use std::sync::Arc;

use super::controls::{Control, control_display, is_control};
use crate::properties::ComputedStyle;
use crate::selectors::{Element, ElementState, HTML_NAMESPACE, PseudoElement};
use crate::values::{
    Alignment, BoxOrient, Content, ContentVisibility, Direction, Display, DisplayInside, DisplayInternal,
    DisplayOutside, Float, ListStylePosition, NoneOr, Overflow, PositionScheme, TextAlign, TextWrapMode, UserModify,
    WhiteSpaceCollapse,
};

/// Qué es lo que lleva el estilo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Subject<'a> {
    /// El elemento raíz.
    Root,
    /// Un elemento de HTML, con su nombre.
    Html(&'a str),
    /// Cualquier otro elemento.
    Element,
    /// Un pseudoelemento de contenido generado: `::before` o `::after`.
    Generated,
    /// La viñeta de una lista.
    Marker,
    /// Otro pseudoelemento.
    Pseudo,
}

/// Quién lleva el estilo, con lo que hay que saber de él para retocarlo.
#[derive(Debug, Clone, Copy)]
pub(super) struct Wearer<'a> {
    subject: Subject<'a>,
    control: Option<Control>,
    /// Está en la capa superior, por encima de la página: un diálogo modal, un `popover` a la vista o un telón.
    on_top: bool,
    /// Entre su caja y la de su contenedor hay otras que pone el navegador, así que no es uno de sus elementos flex o grid.
    is_wrapped: bool,
    /// El navegador lo ha quitado de la vista.
    is_collapsed: bool,
}

impl<'a> Wearer<'a> {
    pub fn of<E: Element>(element: &'a E) -> Wearer<'a> {
        if element.is_root() {
            return Wearer {
                subject: Subject::Root,
                control: None,
                on_top: false,
                is_wrapped: false,
                is_collapsed: false,
            };
        }
        let on_top = ElementState::MODAL | ElementState::POPOVER_OPEN | ElementState::FULLSCREEN;
        let is_html = element.namespace() == HTML_NAMESPACE;
        // Casi ninguno está en ninguno de estos estados, y basta con preguntar una vez.
        let is_special = element.has_state(on_top | ElementState::COLLAPSED);
        Wearer {
            subject: if is_html { Subject::Html(element.local_name()) } else { Subject::Element },
            control: is_html.then(|| Control::of(element)).flatten(),
            on_top: is_special && element.has_state(on_top),
            is_wrapped: element.parent().is_some_and(|parent| wraps(&parent)),
            is_collapsed: is_special && element.has_state(ElementState::COLLAPSED),
        }
    }

    /// Lo que hay que saber de él además de su etiqueta.
    pub fn traits(&self) -> (Option<Control>, [bool; 3]) {
        (self.control, [self.on_top, self.is_wrapped, self.is_collapsed])
    }

    pub fn of_pseudo(pseudo: &PseudoElement) -> Wearer<'static> {
        let is_button = *pseudo == PseudoElement::FileSelectorButton;
        let subject = match pseudo {
            PseudoElement::Before | PseudoElement::After => Subject::Generated,
            PseudoElement::Marker => Subject::Marker,
            // Es un botón como los demás, que pone el navegador dentro del campo.
            _ if is_button => Subject::Html("input"),
            _ => Subject::Pseudo,
        };
        Wearer {
            subject,
            control: is_button.then_some(Control::PushButton),
            on_top: *pseudo == PseudoElement::Backdrop,
            is_wrapped: is_button,
            is_collapsed: false,
        }
    }
}

/// Verdadero si el navegador mete en otra caja todo lo que tiene dentro.
fn wraps<E: Element>(element: &E) -> bool {
    let wraps = match element.local_name() {
        "option" | "marquee" => true,
        "select" => Control::of(element) == Some(Control::Menu),
        _ => false,
    };
    wraps && element.namespace() == HTML_NAMESPACE
}

impl ComputedStyle {
    /// Verdadero si los hijos de un elemento con este estilo saldrían iguales con el otro: heredan lo mismo y sus cajas caben igual. Los
    /// que piden `inherit` en una propiedad que no se hereda lo dicen en [`dependencies`](Self::dependencies).
    ///
    /// Con `display: contents` no hay caja, y en sus hijos manda la de más arriba: si es esa la que cambia, también hay que mirarlos.
    pub fn inherits_the_same(&self, other: &ComputedStyle) -> bool {
        self.passes_down_the_same(other)
            && Fitting::of(self) == Fitting::of(other)
            && legacy_alignment(self) == legacy_alignment(other)
    }
}

/// Lo que hace un contenedor con las cajas que tiene dentro.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Fitting {
    /// Dejarlas como son.
    Free,
    /// Convertirlas en bloques: cada una es un elemento de flex o de grid.
    Blocks,
    /// Meterlas en la línea: son un texto y su lectura, que no se pueden partir en bloques.
    Inlines,
}

impl Fitting {
    pub fn of(container: &ComputedStyle) -> Fitting {
        let display = container.display();
        if container.in_ruby || *display == Display::Internal(DisplayInternal::RubyText) {
            return Fitting::Inlines;
        }
        match display.inside() {
            Some(DisplayInside::Flex | DisplayInside::Grid) => Fitting::Blocks,
            Some(DisplayInside::Ruby) => Fitting::Inlines,
            // En una lista de opciones la página no decide cómo se reparten, pero lo de dentro se convierte igual.
            Some(DisplayInside::FlowRoot)
                if matches!(container.computed_display().inside(), Some(DisplayInside::Flex | DisplayInside::Grid)) =>
            {
                Fitting::Blocks
            }
            _ => Fitting::Free,
        }
    }
}

/// El `justify-items` de un contenedor si lleva `legacy`, con el que pasa a los de dentro que no digan otra cosa.
pub(super) fn legacy_alignment(container: &ComputedStyle) -> Option<Alignment> {
    Some(*container.justify_items()).filter(|items| items.legacy)
}

/// Retoca un estilo recién calculado. `container` es el del antepasado más cercano con caja.
pub(super) fn adjust(style: &mut ComputedStyle, container: &ComputedStyle, wearer: &Wearer<'_>) {
    let subject = wearer.subject;
    // Mientras se dibuje como los del sistema, un control no deja que la página se lo cambie todo.
    let control = wearer.control.filter(|_| is_control(style));
    if let Some(control) = control {
        control.adjust(style);
    }
    if wearer.control == Some(Control::Date) && *style.direction() != Direction::Ltr {
        // Los números de una fecha van siempre en el mismo orden, pero el principio de sus márgenes sigue siendo el que diga la página.
        Arc::make_mut(&mut style.text).direction = Direction::Ltr;
    }
    adjust_box(style, container, wearer, control.is_some());
    adjust_table_part(style, container);
    if let Some(items) = legacy_alignment(container)
        && *style.justify_items() == Alignment::NORMAL
    {
        Arc::make_mut(&mut style.align).justify_items = items;
    }
    adjust_overflow(style, subject);
    if subject == Subject::Marker && is_marker_outside(style, container) {
        // El espacio que lleva detrás del número cuenta.
        let text = Arc::make_mut(&mut style.text);
        (text.white_space_collapse, text.text_wrap_mode) = (WhiteSpaceCollapse::Preserve, TextWrapMode::Nowrap);
    }
    adjust_spaces(style);
    if *style.content_visibility() == ContentVisibility::Auto {
        remember_size(style);
    }
    // `<center>` y `align` mueven la tabla y no lo que tiene dentro.
    let moved = matches!(style.text_align(), TextAlign::WebkitLeft | TextAlign::WebkitCenter | TextAlign::WebkitRight);
    if moved && subject == Subject::Html("table") && !style.display().is_none() {
        Arc::make_mut(&mut style.text).text_align = TextAlign::Start;
    }
    // Lo normal en un elemento es tener contenido y en `::before`, no tenerlo.
    match (style.content(), subject) {
        (Content::Normal, Subject::Generated) => Arc::make_mut(&mut style.boxes).content = Content::None,
        (Content::None, Subject::Root | Subject::Html(_) | Subject::Element) => {
            Arc::make_mut(&mut style.boxes).content = Content::Normal;
        }
        _ => {}
    }
}

/// Verdadero si la viñeta va al lado de su elemento. Si él mismo es un trozo de línea no hay lado, y va dentro (CSS Lists 3 §3.4).
fn is_marker_outside(marker: &ComputedStyle, item: &ComputedStyle) -> bool {
    let is_in_line = item.display().is_line() && matches!(item.display(), Display::Box { list_item: true, .. });
    *marker.list_style_position() == ListStylePosition::Outside && !is_in_line
}

/// Cómo se coloca: `position`, `float` y `display`, que dependen unas de otras.
fn adjust_box(style: &mut ComputedStyle, container: &ComputedStyle, wearer: &Wearer<'_>, is_native: bool) {
    if wearer.is_collapsed {
        (style.display, style.original_display) = (Display::None, Display::None);
        // De un marco, `getComputedStyle` sigue enseñando lo que diga la página, como en Chromium.
        if wearer.subject != Subject::Html("iframe") && !style.computed_display().is_none() {
            Arc::make_mut(&mut style.boxes).computed_display = Display::None;
        }
        return;
    }
    let mut display = *style.computed_display();
    if wearer.on_top && !display.is_none() && !style.position().is_out_of_flow() {
        Arc::make_mut(&mut style.boxes).position = PositionScheme::Absolute;
    }
    let mut floats = *style.float() != Float::None;
    if floats && style.position().is_out_of_flow() {
        Arc::make_mut(&mut style.boxes).float = Float::None;
        floats = false;
    }
    (style.display, style.original_display) = (display, display);
    if display.is_none() {
        return;
    }
    let fitting = if wearer.is_wrapped { Fitting::Free } else { Fitting::of(container) };
    if floats && fitting == Fitting::Inlines {
        // En una anotación no se flota: rompería la pareja de texto y lectura.
        Arc::make_mut(&mut style.boxes).float = Float::None;
        display = display.blockified();
    }
    let native = |display| if is_native { control_display(display) } else { display };
    display = own_display(display, style, container, wearer);
    let clamping = clamping_box(display, style);
    style.clamps = clamping.is_some();
    display = native(clamping.unwrap_or(display));
    style.original_display = whole_display(display, wearer);
    display = native(fit_display(display, style, container, wearer.subject, fitting));
    style.display = whole_display(display, wearer);
    style.in_ruby = fitting == Fitting::Inlines && style.display.is_line();
    if display != *style.computed_display() {
        Arc::make_mut(&mut style.boxes).computed_display = display;
    }
}

/// Un campo, un botón y un grupo de campos son siempre una caja entera y con su propio contexto (HTML §15.3.13 y §15.5.2): ni se parten
/// entre dos líneas, ni son un trozo de una tabla, ni dejan salir a los flotantes. Cómo se reparte lo de dentro solo lo decide la página en los botones
/// y en los grupos. `getComputedStyle` sigue enseñando lo que dice ella.
fn whole_display(display: Display, wearer: &Wearer<'_>) -> Display {
    let (can_flex, can_be_old) = match wearer.subject {
        Subject::Html("fieldset") => (true, true),
        Subject::Html("button") => (true, false),
        Subject::Html("input" | "select" | "textarea") => (false, false),
        _ => return display,
    };
    match display {
        Display::None | Display::Contents => display,
        Display::Box { inside: DisplayInside::Flex | DisplayInside::Grid, .. } if can_flex => display,
        Display::Box { inside: DisplayInside::WebkitBox, .. } if can_be_old => display,
        _ if display.outside() == Some(DisplayOutside::Inline) => Display::INLINE_BLOCK,
        _ => Display::Box { outside: DisplayOutside::Block, inside: DisplayInside::FlowRoot, list_item: false },
    }
}

/// Las filas y columnas no tienen escritura propia: sería otra tabla.
fn adjust_table_part(style: &mut ComputedStyle, container: &ComputedStyle) {
    use DisplayInternal::{RubyText, TableCaption, TableCell};
    if !matches!(style.display(), Display::Internal(part) if !matches!(part, TableCell | TableCaption | RubyText)) {
        return;
    }
    if style.writing_mode() != container.writing_mode() || style.text_orientation() != container.text_orientation() {
        let text = Arc::make_mut(&mut style.text);
        (text.writing_mode, text.text_orientation) = (*container.writing_mode(), *container.text_orientation());
    }
}

/// Qué caja es de verdad, esté donde esté.
fn own_display(display: Display, style: &ComputedStyle, container: &ComputedStyle, wearer: &Wearer<'_>) -> Display {
    match (wearer.subject, display) {
        (_, Display::Contents) if wearer.on_top || wearer.subject == Subject::Root => Display::BLOCK,
        (Subject::Root, _) => display.blockified(),
        (Subject::Html(name), _) => adjust_element(display, name),
        // Fuera de la línea es una caja aparte.
        (Subject::Marker, _) if is_marker_outside(style, container) => Display::INLINE_BLOCK,
        _ => display,
    }
}

/// Así se recorta un texto a unas pocas líneas desde hace quince años: con una caja antigua en vertical. Lo demás que hacía sobra, y queda un bloque corriente.
fn clamping_box(display: Display, style: &ComputedStyle) -> Option<Display> {
    let clamps = display.inside() == Some(DisplayInside::WebkitBox)
        && *style.box_orient() == BoxOrient::Vertical
        && *style.line_clamp() != NoneOr::None;
    let outside = display.outside().filter(|_| clamps)?;
    Some(Display::Box { outside, inside: DisplayInside::FlowRoot, list_item: false })
}

/// Qué caja puede ser en el sitio donde está.
fn fit_display(
    mut display: Display,
    style: &ComputedStyle,
    container: &ComputedStyle,
    subject: Subject<'_>,
    fitting: Fitting,
) -> Display {
    let is_apart = style.position().is_out_of_flow() || *style.float() != Float::None;
    if is_apart || fitting == Fitting::Blocks {
        return display.blockified();
    }
    if fitting == Fitting::Inlines {
        display = display.inlinified();
    }
    // Un trozo de línea no puede escribirse en otra dirección que la línea. Con el contenido generado, Chromium no lo mira.
    let is_element = matches!(subject, Subject::Html(_) | Subject::Element);
    if is_element && display == Display::INLINE && style.writing_mode() != container.writing_mode() {
        display = Display::INLINE_BLOCK;
    }
    display
}

/// Elementos que no se dibujan con sus hijos o que tienen su propia idea de qué caja son.
fn adjust_element(display: Display, name: &str) -> Display {
    let replaced = matches!(
        name,
        "audio"
            | "br"
            | "canvas"
            | "embed"
            | "frame"
            | "frameset"
            | "iframe"
            | "img"
            | "input"
            | "meter"
            | "object"
            | "progress"
            | "select"
            | "textarea"
            | "video"
            | "wbr"
    );
    match display {
        // Sin caja no queda nada: lo que tienen dentro no son cajas.
        Display::Contents if replaced => Display::None,
        // Va siempre en el borde de su `<fieldset>`, aunque no tenga ninguno.
        _ if name == "legend" => display.blockified(),
        other => other,
    }
}

/// Donde solo se puede escribir texto no se pierde ningún espacio: quien lo teclea tiene que verlo.
fn adjust_spaces(style: &mut ComputedStyle) {
    let loses_some = match style.white_space_collapse() {
        WhiteSpaceCollapse::Collapse => true,
        WhiteSpaceCollapse::PreserveBreaks => *style.text_wrap_mode() == TextWrapMode::Wrap,
        _ => false,
    };
    if loses_some && *style.user_modify() == UserModify::ReadWritePlaintextOnly {
        Arc::make_mut(&mut style.text).white_space_collapse = WhiteSpaceCollapse::Preserve;
    }
}

/// Lo que deja de dibujarse al salir de la vista recuerda lo que medía, para que la página no dé saltos (CSS Contain 2 §4.1).
fn remember_size(style: &mut ComputedStyle) {
    if !style.contain_intrinsic_width().auto || !style.contain_intrinsic_height().auto {
        let size = Arc::make_mut(&mut style.size);
        (size.contain_intrinsic_width.auto, size.contain_intrinsic_height.auto) = (true, true);
    }
}

/// Un eje no puede desbordar a la vista mientras el otro se desplaza (CSS Overflow 3 §3.1).
fn adjust_overflow(style: &mut ComputedStyle, subject: Subject<'_>) {
    let (mut x, mut y) = (*style.overflow_x(), *style.overflow_y());
    let free = |overflow: Overflow| matches!(overflow, Overflow::Visible | Overflow::Clip);
    let always_scrolls = subject == Subject::Html("textarea") && !style.display().is_none();
    if free(x) && free(y) && !always_scrolls {
        return;
    }
    if style.display().inside() == Some(DisplayInside::Table) {
        // Una tabla crece con su contenido: solo sabe recortar, y en los dos ejes.
        for axis in [&mut x, &mut y] {
            if *axis != Overflow::Hidden {
                *axis = Overflow::Visible;
            }
        }
        if x != y {
            (x, y) = (Overflow::Visible, Overflow::Visible);
        }
    } else {
        for axis in [&mut x, &mut y] {
            if *axis == Overflow::Visible {
                *axis = Overflow::Auto;
            }
        }
    }
    if (x, y) != (*style.overflow_x(), *style.overflow_y()) {
        let boxes = Arc::make_mut(&mut style.boxes);
        (boxes.overflow_x, boxes.overflow_y) = (x, y);
    }
}
