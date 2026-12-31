//! El estilo de los resaltados del texto: `::selection`, `::target-text` y los que se les parecen (CSS Pseudo-Elements 4 §3.5).
//!
//! Un resaltado no es una caja, sino otra manera de pintar un texto que ya tiene su estilo. Lo que una página diga de un artículo vale
//! también para lo que se seleccione en sus enlaces y en sus negritas, así que no hereda del elemento en el que está, sino del mismo
//! resaltado de su padre. Del elemento solo toma con qué medir, que son la fuente y las variables, y el color que tenía el texto.

use std::cell::Cell;

use super::apply::{Cascade, Outcome, Surroundings, custom_winners, set_variables, steps};
use super::collect::Matched;
use super::pseudo::accepted;
use super::stylist::{Matching, StyleRequest, Stylist};
use crate::animate::AnimatedValues;
use crate::properties::{ComputedStyle, LonghandId, LonghandSet};
use crate::selectors::{Element, PseudoElement};
use crate::values::TextColor;

/// El estilo de un trozo resaltado del texto de un elemento.
#[derive(Debug, Clone)]
pub struct Highlight {
    style: ComputedStyle,
    /// El texto se queda del color que tenía. Se apunta porque lo que se hereda es la decisión, y no el color: en un enlace azul de un
    /// párrafo negro sigue siendo azul.
    keeps_color: bool,
    has_colors: bool,
}

impl Highlight {
    /// Su estilo. De él solo cuentan los colores, las sombras y las líneas del texto: lo demás es cosa del elemento.
    pub fn style(&self) -> &ComputedStyle {
        &self.style
    }

    /// Verdadero si la página ha dicho de qué color es el texto o el fondo. Si no, los dos los pone el sistema: uno de cada sitio podrían
    /// no distinguirse.
    pub fn has_colors(&self) -> bool {
        self.has_colors
    }

    pub(super) fn into_style(self) -> ComputedStyle {
        self.style
    }

    /// El de un elemento del que no habla ninguna regla, a su tamaño natural.
    fn inheriting(own: &ComputedStyle, outer: Option<&Highlight>, accepted: &LonghandSet) -> Highlight {
        let own = own.natural();
        let mut style = ComputedStyle::inheriting(own);
        let from = outer.map_or(ComputedStyle::initial(), |outer| outer.style.natural());
        accepted.iter().for_each(|id| style.copy_from(id, from));
        let keeps_color = outer.is_none_or(|outer| outer.keeps_color);
        if keeps_color {
            style.copy_from(LonghandId::Color, own);
        }
        Highlight { style, keeps_color, has_colors: outer.is_some_and(|outer| outer.has_colors) }
    }

    /// Pone encima lo que dicen las reglas.
    fn apply(&mut self, matched: &[Matched<'_>], around: &Surroundings<'_>) {
        let start = self.style.clone();
        let around = &Surroundings { highlight: Some(&start), ..*around };
        // Un resaltado no se anima.
        let nothing = AnimatedValues::new();
        let steps = steps(matched, &nothing, &nothing);
        let (dependencies, copied) = (Cell::default(), Cell::default());
        let declared = custom_winners(&steps);
        set_variables(&mut self.style, &declared, around, &dependencies, &copied);
        let mut cascade = Cascade::new(&steps, around, &dependencies, &copied);
        match cascade.outcome_of(&self.style, LonghandId::Color) {
            None | Some(Outcome::Inherit | Outcome::Unset) => {}
            Some(Outcome::Value(value)) => self.keeps_color = value.get().is_some_and(TextColor::is_current),
            Some(Outcome::Initial | Outcome::Computed(_)) => self.keeps_color = false,
        }
        cascade.apply(&mut self.style, &declared);
        let colors = [LonghandId::Color, LonghandId::BackgroundColor];
        self.has_colors |= colors.iter().any(|id| cascade.by_author.contains(*id));
        self.style.dependencies = dependencies.get();
    }
}

impl Stylist {
    /// El estilo de un resaltado del texto de un elemento: el de `::selection`, por ejemplo, o cualquier otro que
    /// [lo sea](PseudoElement::is_highlight). `None` si la página no dice nada de él, y entonces se pinta como en el resto del sistema.
    ///
    /// `own` es el estilo del elemento y `outer`, el mismo resaltado en su padre, del que toma lo que no digan sus reglas. Hay que
    /// pedirlo, por tanto, desde la raíz hacia abajo.
    pub fn highlight<E: Element>(
        &self,
        request: &StyleRequest<'_, E>,
        own: &ComputedStyle,
        outer: Option<&Highlight>,
        pseudo: &PseudoElement,
    ) -> Option<Highlight> {
        let accepted = accepted(pseudo).filter(|_| pseudo.is_highlight())?;
        let matching = self.matching_pseudo(request, pseudo);
        let is_styled = matching.is_some() || outer.is_some();
        is_styled.then(|| self.computed_highlight(request, own, outer, accepted, matching.as_ref()))
    }

    /// El de un resaltado con esos bloques, aunque no haya ninguno.
    pub(super) fn computed_highlight<E: Element>(
        &self,
        request: &StyleRequest<'_, E>,
        own: &ComputedStyle,
        outer: Option<&Highlight>,
        accepted: &LonghandSet,
        matching: Option<&Matching<'_>>,
    ) -> Highlight {
        let mut highlight = Highlight::inheriting(own, outer, accepted);
        if let Some(matching) = matching {
            self.with_surroundings(request, own, Some(accepted), |around| highlight.apply(&matching.blocks, around));
            highlight.style.dependencies = highlight.style.dependencies.union(matching.dependencies());
        }
        Highlight { style: highlight.style.magnified_by(own.effective_zoom(), own, self.device()), ..highlight }
    }
}
