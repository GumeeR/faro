//! Los controles de formulario, que el navegador dibuja a su manera mientras la página le deje.
//!
//! Un botón sin estilo no se pinta con el borde ni con el fondo que dice la hoja, y una casilla no hace caso de los suyos aunque los
//! ponga la página. Ninguna norma dice cuándo: todo lo de aquí se ha sacado preguntando a Chromium y comparando capturas.

use std::sync::{Arc, LazyLock};

use crate::properties::{ComputedStyle, LonghandId, LonghandSet, ShorthandId};
use crate::selectors::Element;
use crate::values::{
    Appearance, Display, DisplayInside, DisplayInternal, DisplayOutside, LengthOrPercentage, LineHeight, Pair,
};

/// El borde entero, con sus radios y su imagen, y del fondo todo menos si se repite y cómo se mezcla.
static DECORATION: LazyLock<LonghandSet> = LazyLock::new(|| {
    let shorthands = [ShorthandId::Border, ShorthandId::BorderRadius, ShorthandId::Background];
    let all = shorthands.iter().flat_map(|shorthand| shorthand.longhands()).copied();
    all.filter(|id| *id != LonghandId::BackgroundRepeat).collect()
});

/// Verdadero si el navegador tiene su propia manera de dibujarlo. De lo demás no interesa saber quién le ha puesto el fondo: contaría como
/// un cambio cada vez que se le pasara el ratón por encima.
pub(super) fn is_control(style: &ComputedStyle) -> bool {
    *style.appearance() != Appearance::None
}

/// Verdadero si entre esas propiedades, que son en las que ha ganado la página, hay alguna de las que quitan a un control su aspecto.
pub(super) fn takes_over(by_author: &LonghandSet) -> bool {
    by_author.iter().any(|id| DECORATION.contains(id))
}

/// Un control, según lo que la página no le puede cambiar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Control {
    Checkbox,
    Radio,
    /// Un campo con una fecha o una hora.
    Date,
    /// Los botones que solo llevan un texto: `<input type=submit>` y el de los campos de archivos, pero no `<button>`.
    PushButton,
    /// Lista desplegable.
    Menu,
    /// Otro cualquiera.
    Other,
}

impl Control {
    /// El que es un elemento de HTML, si es alguno.
    pub(super) fn of<E: Element>(element: &E) -> Option<Control> {
        let is = |value: &str, known: &[&str]| known.iter().any(|known| value.eq_ignore_ascii_case(known));
        match element.local_name() {
            "input" => {
                let kind = element.attribute("type").unwrap_or_default();
                match () {
                    // Estos no tienen aspecto propio.
                    () if is(kind, &["file", "image", "hidden"]) => None,
                    () if is(kind, &["checkbox"]) => Some(Control::Checkbox),
                    () if is(kind, &["radio"]) => Some(Control::Radio),
                    () if is(kind, &["button", "submit", "reset"]) => Some(Control::PushButton),
                    () if is(kind, &["date", "datetime-local", "month", "time", "week"]) => Some(Control::Date),
                    () => Some(Control::Other),
                }
            }
            "select" => {
                let is_list = element.attribute("multiple").is_some()
                    || element.attribute("size").is_some_and(|size| !is(size, &["", "0", "1"]));
                Some(if is_list { Control::Other } else { Control::Menu })
            }
            "button" | "textarea" | "meter" | "progress" => Some(Control::Other),
            _ => None,
        }
    }

    /// Deshace lo que la página no le puede cambiar mientras lo dibuje el navegador.
    pub(super) fn adjust(self, style: &mut ComputedStyle) {
        match self {
            Control::Menu => reset_line_height(style),
            Control::PushButton if *style.appearance() != Appearance::Button && !style.restyled => {
                reset_line_height(style);
            }
            Control::Checkbox | Control::Radio => {
                let initial = ComputedStyle::initial();
                for shorthand in [ShorthandId::Border, ShorthandId::Padding] {
                    shorthand.longhands().iter().for_each(|id| style.copy_from(*id, initial));
                }
                let half = LengthOrPercentage::Percentage(50.0);
                let round = Pair::both(if self == Control::Radio { half } else { LengthOrPercentage::ZERO });
                let border = Arc::make_mut(&mut style.border);
                border.border_top_left_radius = round.clone();
                border.border_top_right_radius = round.clone();
                border.border_bottom_right_radius = round.clone();
                border.border_bottom_left_radius = round;
            }
            Control::Date | Control::PushButton | Control::Other => {}
        }
    }
}

fn reset_line_height(style: &mut ComputedStyle) {
    if *style.line_height() != LineHeight::Normal {
        Arc::make_mut(&mut style.font).line_height = LineHeight::Normal;
    }
}

/// La caja de un control que dibuja el navegador. No tiene partes, así que no puede ser una tabla, ni un trozo de una, ni llevar viñeta.
pub(super) fn control_display(display: Display) -> Display {
    match display {
        Display::Box { outside: DisplayOutside::Block, inside: DisplayInside::Table, .. }
        | Display::Box { outside: DisplayOutside::Block, inside: DisplayInside::Flow, .. } => Display::BLOCK,
        Display::Box { outside: DisplayOutside::Inline, inside: DisplayInside::Table, .. } | Display::INLINE => {
            Display::INLINE_BLOCK
        }
        Display::Internal(part) if part != DisplayInternal::RubyText => Display::INLINE_BLOCK,
        other => other,
    }
}
