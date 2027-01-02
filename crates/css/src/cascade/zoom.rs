//! `zoom` (CSS Viewport 1 §6): un elemento más grande, con todo lo que tiene dentro.
//!
//! No es una lupa que se pone encima del dibujo, como `transform: scale()`: crecen las medidas, así que la caja ocupa más sitio y el texto
//! se parte por otra parte. Todas las longitudes de un [`ComputedStyle`] llevan ya puesto lo que les toca, y quien maqueta y quien pinta no
//! tienen que saber nada.
//!
//! La cascada tampoco. Hace sus cuentas con los estilos a su tamaño natural, los de antes de crecer, y al acabar se multiplica todo. Un
//! estilo que ha crecido guarda el natural, que hace falta después: es del que heredan los hijos, el que se anima y el que enseña
//! `getComputedStyle`, para el que `zoom` no cambia nada.

use std::sync::Arc;

use crate::conditions::Device;
use crate::properties::ComputedStyle;
use crate::selectors::Element;
use crate::values::Px;

const SVG_NAMESPACE: &str = "http://www.w3.org/2000/svg";

/// Lo más que se agranda o se encoge algo. Más allá todo llega al tope de las medidas o no se ve.
const LARGEST: f32 = 1e6;

/// De dónde sale un estilo que no está a su tamaño natural.
#[derive(Debug, Clone)]
pub(crate) struct Magnified {
    factor: f32,
    natural: ComputedStyle,
}

impl Magnified {
    pub(super) fn factor(&self) -> f32 {
        self.factor
    }

    pub(super) fn natural_mut(&mut self) -> &mut ComputedStyle {
        &mut self.natural
    }
}

/// Cuánto agranda a un elemento lo que tiene por encima, que es el estilo `parent`. `None` si no se agranda, ni aunque él lo pida: dentro de
/// un `<svg>` crece el dibujo entero, y no cada figura por su cuenta.
pub(super) fn outer_zoom<E: Element>(element: &E, parent: &ComputedStyle) -> Option<f32> {
    (!is_figure(element)).then(|| parent.effective_zoom())
}

/// Verdadero si está dentro de un `<svg>` y es parte de él.
pub(super) fn is_figure<E: Element>(element: &E) -> bool {
    let is_svg = |element: &E| element.namespace() == SVG_NAMESPACE;
    is_svg(element) && element.parent().is_some_and(|parent| is_svg(&parent))
}

impl ComputedStyle {
    /// Cuánto agranda `zoom` a este elemento: el suyo por los de todos los que lo contienen.
    ///
    /// Las longitudes de este estilo ya lo llevan puesto. A quien maqueta le queda aplicárselo a lo que no sale del estilo: el tamaño natural
    /// de una imagen y lo de dentro de un `<svg>`, que se dibuja a esta escala.
    ///
    /// ```
    /// use faro_css::{ComputedStyle, DeclarationBlock, ParseContext};
    ///
    /// let block = DeclarationBlock::parse("zoom: 150%; width: 10px; border-top: 1px solid", &ParseContext::default());
    /// let style = ComputedStyle::initial().with(&block);
    /// assert_eq!(style.effective_zoom(), 1.5);
    /// assert_eq!(style.border_top_width().0, 1.0, "las líneas miden píxeles enteros");
    /// assert_eq!(style.font_size().px, 24.0);
    /// assert_eq!(style.resolved_value("width", None), "10px");
    /// ```
    pub fn effective_zoom(&self) -> f32 {
        self.magnified.as_ref().map_or(1.0, |magnified| magnified.factor)
    }

    /// Este estilo a su tamaño natural.
    pub(crate) fn natural(&self) -> &ComputedStyle {
        self.magnified.as_ref().map_or(self, |magnified| &magnified.natural)
    }

    /// Un estilo natural, tantas veces más grande. `relative` es otro con el que puede que comparta cosas, como el del padre.
    pub(super) fn magnified_by(mut self, factor: f32, relative: &ComputedStyle, device: &Device) -> ComputedStyle {
        let factor = factor.clamp(LARGEST.recip(), LARGEST);
        if factor == 1.0 {
            return self;
        }
        let mut large = self.clone();
        large.magnify(factor, relative);
        snap_lines(&mut large, &mut self, factor, device.device_pixel_ratio);
        large.magnified = Some(Arc::new(Magnified { factor, natural: self }));
        large
    }

    /// Un estilo natural que es una variación de otro, tan grande como le toca en el mismo sitio.
    pub(super) fn magnified_like(self, original: &ComputedStyle, device: &Device) -> ComputedStyle {
        let outer = original.effective_zoom() / original.zoom();
        let factor = outer * self.zoom();
        self.magnified_by(factor, original, device)
    }

    /// Lo que recuerda del suyo un hijo sin reglas de un estilo que ha crecido.
    pub(crate) fn inherited_magnification(&self) -> Option<Arc<Magnified>> {
        self.magnified.as_ref().map(|magnified| {
            Arc::new(Magnified { factor: magnified.factor, natural: ComputedStyle::inheriting(&magnified.natural) })
        })
    }
}

/// Vuelve a redondear el grosor de las líneas, que son siempre píxeles enteros de la pantalla: con cada tamaño son otros. A los que se
/// declararon ya se les ha hecho al calcularlos, y faltan los que nadie dijo y los que se copiaron del padre.
fn snap_lines(large: &mut ComputedStyle, natural: &mut ComputedStyle, factor: f32, device_pixel_ratio: f32) {
    let snap = |large: &mut Px, natural: &mut Px| {
        *large = large.snapped(device_pixel_ratio);
        *natural = Px(large.0 / factor);
    };
    let (borders, own) = (Arc::make_mut(&mut large.border), Arc::make_mut(&mut natural.border));
    snap(&mut borders.border_top_width, &mut own.border_top_width);
    snap(&mut borders.border_right_width, &mut own.border_right_width);
    snap(&mut borders.border_bottom_width, &mut own.border_bottom_width);
    snap(&mut borders.border_left_width, &mut own.border_left_width);
    snap(&mut borders.outline_width, &mut own.outline_width);
    snap(&mut borders.outline_offset, &mut own.outline_offset);
    let (columns, own) = (Arc::make_mut(&mut large.columns), Arc::make_mut(&mut natural.columns));
    snap(&mut columns.column_rule_width, &mut own.column_rule_width);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::ParseContext;
    use crate::declarations::DeclarationBlock;
    use crate::properties::{LonghandId, PropertyName};

    fn style(css: &str) -> ComputedStyle {
        ComputedStyle::initial().with(&DeclarationBlock::parse(css, &ParseContext::default()))
    }

    /// Las longitudes que hay en un texto y lo que queda al quitarlas.
    fn lengths(text: &str) -> (Vec<f64>, String) {
        let (mut found, mut rest) = (Vec::new(), String::new());
        for piece in text.split_inclusive("px") {
            let body = piece.strip_suffix("px").unwrap_or(piece);
            let words = body.trim_end_matches(|c: char| c.is_ascii_digit() || "+-.e".contains(c));
            match body[words.len()..].parse() {
                Ok(number) if body.len() < piece.len() => {
                    found.push(number);
                    rest.push_str(words);
                }
                _ => rest.push_str(piece),
            }
        }
        (found, rest)
    }

    /// Con todos los valores que se le ocurrieron a quien probaba cada propiedad: si a un tipo se le olvida crecer, aquí se ve.
    #[test]
    fn crecen_las_longitudes_y_nada_mas() {
        let cases = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/datos/declaraciones.tsv"));
        let mut checked = 0;
        for line in cases.expect("está en el proyecto").lines() {
            let mut fields = line.split('\t');
            let (Some(property), Some(value)) = (fields.next(), fields.next()) else {
                panic!("fila incompleta: {line}")
            };
            let mut block = DeclarationBlock::default();
            if property == "zoom" || !block.set_property(property, value, false, &ParseContext::default()) {
                continue;
            }
            let style = ComputedStyle::initial().with(&block);
            let mut large = style.clone();
            large.magnify(2.0, ComputedStyle::initial());
            for name in (0..block.len()).filter_map(|i| block.item(i)) {
                let Some(PropertyName::Longhand(id)) = PropertyName::from_name(name) else { continue };
                let (before, after) = (style.computed_text(id), large.computed_text(id));
                // Los números sin unidad de una matriz y de un trazado también miden: se miran aparte.
                if before.contains("matrix") || before.contains("path(") {
                    continue;
                }
                let limit = if name == "font-size" { 10_000.0 } else { 33_554_429.0 };
                let ((old, rest), (new, new_rest)) = (lengths(&before), lengths(&after));
                let doubles = |(old, new): (&f64, &f64)| {
                    let expected = (old * 2.0).clamp(-limit, limit);
                    (new - expected).abs() <= 1e-5 * expected.abs()
                };
                let grows = rest == new_rest && old.len() == new.len() && old.iter().zip(&new).all(doubles);
                assert!(grows, "{property}: {value}\n    {name} pasa de {before} a {after}");
                checked += 1;
            }
        }
        assert!(checked > 5000, "solo se han mirado {checked}");
    }

    #[test]
    fn crecen_las_matrices_y_los_trazados() {
        for (css, expected) in [
            ("transform: matrix(1, 2, 3, 4, 5, 6)", "matrix(1, 2, 3, 4, 10, 12)"),
            (
                "transform: matrix3d(1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16)",
                "matrix3d(1, 2, 3, 2, 5, 6, 7, 4, 9, 10, 11, 6, 26, 28, 30, 16)",
            ),
            ("clip-path: path('M1 2 H3 v4 A5 6 30 1 0 7 8 Z')", "path(\"M 2 4 H 6 V 12 A 10 12 30 1 0 14 16 Z\")"),
        ] {
            let mut style = style(css);
            style.magnify(2.0, ComputedStyle::initial());
            let (name, _) = css.split_once(':').expect("es una declaración");
            let Some(PropertyName::Longhand(id)) = PropertyName::from_name(name) else { panic!("{name} es larga") };
            assert_eq!(style.computed_text(id), expected);
        }
    }

    #[test]
    fn se_multiplican_los_de_todos_los_antepasados() {
        let outer = style("zoom: 2; width: 10px; font-size: 20px; line-height: 30px");
        assert_eq!(
            (outer.effective_zoom(), outer.font_size().px, outer.width().clone()),
            (2.0, 40.0, style("width: 20px").width().clone())
        );
        // Una caja sin nombre de dentro, y otra con algo cambiado.
        let inner = ComputedStyle::inheriting(&outer);
        assert_eq!((inner.effective_zoom(), inner.font_size().px, *inner.zoom()), (2.0, 40.0, 1.0));
        let changed = inner.with(&DeclarationBlock::parse("zoom: 150%; width: 2em", &ParseContext::default()));
        assert_eq!((changed.effective_zoom(), changed.font_size().px), (3.0, 60.0));
        assert_eq!(changed.computed_text(LonghandId::Width), "40px");
        assert_eq!(changed.resolved_value("width", None), "40px");
        assert_eq!(changed.width(), style("width: 120px").width());
        // Nada llega a infinito.
        let huge = (0..9).fold(changed, |style, _| {
            style.with(&DeclarationBlock::parse("zoom: 1e30; width: 1px; border: solid", &ParseContext::default()))
        });
        assert_eq!((huge.effective_zoom(), huge.width()), (LARGEST, style("width: 1000000px").width()));
        assert!(huge.border_top_width().0.is_finite());
    }
}
