//! Lo que contesta `getComputedStyle` (CSSOM 1 §9): el valor calculado con unos cuantos retoques y, cuando el elemento tiene caja, las
//! medidas de verdad en las propiedades que las enseñan.

use faro_base::{Sides, Size};

use crate::properties::{ComputedStyle, LonghandId, PropertyName, PropertyValue};
use crate::values::measures::to_f32;
use crate::values::{AlignKeyword, AutoOr, BorderStyle, CssWriter, LengthOrPercentage, LineHeight, Px, ToCss};

/// Lo que se sabe de la caja de un elemento después de maquetar. Todo en píxeles CSS y con su `zoom` puesto, como sale de la maquetación.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct UsedValues {
    /// Ancho y alto tal como los fija la propiedad `width`: los del contenido o, con `box-sizing: border-box`, los del borde. `None` en
    /// una caja de línea, que no tiene.
    pub size: Option<Size>,
    /// Caja del borde, a la que se refieren `transform`, `transform-origin` y `perspective-origin`.
    pub border_box: Size,
    /// Márgenes.
    pub margin: Sides,
    /// Rellenos.
    pub padding: Sides,
    /// `top`, `right`, `bottom` y `left`, si el elemento está posicionado. Ninguno en el lado que se queda en `auto`.
    pub inset: Option<Sides<Option<f32>>>,
    /// Columnas y filas de una rejilla, ya con sus medidas: `[a] 100px [b] 200px`.
    pub tracks: Option<(String, String)>,
    /// Está directamente en una caja flex o en una rejilla, donde `min-width: auto` significa algo.
    pub is_item: bool,
}

impl UsedValues {
    /// Las mismas medidas antes de crecer.
    fn before_zoom(&self, factor: f32) -> UsedValues {
        let shrink = |px: f32| px / factor;
        let size = |size: Size| Size { width: shrink(size.width), height: shrink(size.height) };
        // Los nombres de las líneas van entre corchetes, así que lo que acaba en `px` es una medida.
        let track = |word: &str| match word.strip_suffix("px").and_then(|number| number.parse().ok()) {
            Some(px) => Px(shrink(px)).to_css_string(),
            None => word.to_owned(),
        };
        let tracks = |text: &str| text.split(' ').map(track).collect::<Vec<_>>().join(" ");
        UsedValues {
            size: self.size.map(size),
            border_box: size(self.border_box),
            margin: self.margin.map(shrink),
            padding: self.padding.map(shrink),
            inset: self.inset.map(|inset| inset.map(|side| side.map(shrink))),
            tracks: self.tracks.as_ref().map(|(columns, rows)| (tracks(columns), tracks(rows))),
            is_item: self.is_item,
        }
    }
}

/// El valor de una larga, con el texto con el que se enseña.
struct Resolved {
    value: PropertyValue,
    text: String,
}

impl ComputedStyle {
    /// Lo que devuelve `getComputedStyle(elemento).getPropertyValue(nombre)`. `used` son las medidas de su caja; sin ella (con
    /// `display: none`, por ejemplo) se enseña lo calculado. Vacío si la propiedad no existe.
    ///
    /// Aquí no se nota el `zoom`: ni en lo que devuelve, aunque las medidas de la caja sí lo lleven puesto, ni en lo calculado.
    ///
    /// ```
    /// let style = faro_css::ComputedStyle::initial();
    /// assert_eq!(style.resolved_value("margin", None), "0px");
    /// assert_eq!(style.resolved_value("border-top-width", None), "0px");
    /// assert_eq!(style.resolved_value("nada", None), "");
    /// ```
    pub fn resolved_value(&self, name: &str, used: Option<&UsedValues>) -> String {
        if name.starts_with("--") {
            return self.variables.get(name).unwrap_or_default().to_owned();
        }
        if self.asks_anchors() {
            // Quien tiene las medidas de la caja trae ya el estilo con el que se colocó. Sin caja, no hay a qué anclarla.
            return self.answered(&mut |_| None).resolved_value(name, used);
        }
        let zoom = self.effective_zoom();
        if zoom != 1.0 {
            let used = used.map(|used| used.before_zoom(zoom));
            return self.natural().resolved_value(name, used.as_ref());
        }
        match PropertyName::from_name(name) {
            Some(PropertyName::Longhand(id)) => self.resolve(id, used).text,
            Some(PropertyName::Shorthand(id)) => {
                let parts = id.longhands().iter().map(|id| self.resolve(*id, used));
                id.write_computed(parts.map(|part| (part.value, part.text)).collect())
            }
            Some(PropertyName::All) | None => String::new(),
        }
    }

    fn resolve(&self, id: LonghandId, used: Option<&UsedValues>) -> Resolved {
        let id = id.to_physical(self.axes());
        let value = self.value(id);
        if let Some(text) = self.special(id, used) {
            // Quien reconstruye una abreviada mira el valor además del texto.
            let value = if is_border_width(id) { PropertyValue::new(self.border_width(id)) } else { value };
            return Resolved { value, text };
        }
        let mut w = CssWriter::resolving(*self.color());
        value.to_css(&mut w);
        Resolved { value, text: w.finish() }
    }

    /// El texto de las propiedades en las que no se enseña lo calculado.
    fn special(&self, id: LonghandId, used: Option<&UsedValues>) -> Option<String> {
        use {LengthOrPercentage::Length as Fixed, LonghandId as Id};
        let px = |value: f32| Px(value).to_css_string();
        if is_border_width(id) {
            return Some(self.border_width(id).to_css_string());
        }
        match id {
            // Aquí no se recorta a lo que cabe en la maquetación, como en `to_px`.
            Id::LineHeight => match *self.line_height() {
                LineHeight::Normal => None,
                LineHeight::Number(factor) => Some(px(to_f32(f64::from(factor) * f64::from(self.font_size().px)))),
                LineHeight::Length(length) => Some(length.to_css_string()),
            },
            Id::MinWidth if self.min_width().is_auto() => {
                Some(if used.is_some_and(|used| used.is_item) { "auto" } else { "0px" }.into())
            }
            Id::MinHeight if self.min_height().is_auto() => {
                Some(if used.is_some_and(|used| used.is_item) { "auto" } else { "0px" }.into())
            }
            // Sin caja no hay medidas con las que hacer la matriz.
            Id::Transform => match used {
                Some(used) if !self.transform().is_empty() => {
                    Some(self.transform().matrix(used.border_box).to_css_string())
                }
                _ => Some("none".to_owned()),
            },
            Id::CaretColor if self.caret_color().is_keyword() => Some(self.color().to_css_string()),
            Id::Width => used?.size.map(|size| px(size.width)),
            Id::Height => used?.size.map(|size| px(size.height)),
            // Una longitud se enseña como es; en cajas mide lo que quepa en 1/64 de píxel.
            Id::MarginTop if !matches!(self.margin_top(), AutoOr::Value(Fixed(_))) => Some(px(used?.margin.top)),
            Id::MarginRight if !matches!(self.margin_right(), AutoOr::Value(Fixed(_))) => Some(px(used?.margin.right)),
            Id::MarginBottom if !matches!(self.margin_bottom(), AutoOr::Value(Fixed(_))) => {
                Some(px(used?.margin.bottom))
            }
            Id::MarginLeft if !matches!(self.margin_left(), AutoOr::Value(Fixed(_))) => Some(px(used?.margin.left)),
            Id::PaddingTop if self.padding_top().has_percentage() => Some(px(used?.padding.top)),
            Id::PaddingRight if self.padding_right().has_percentage() => Some(px(used?.padding.right)),
            Id::PaddingBottom if self.padding_bottom().has_percentage() => Some(px(used?.padding.bottom)),
            Id::PaddingLeft if self.padding_left().has_percentage() => Some(px(used?.padding.left)),
            Id::Top if !matches!(self.top(), AutoOr::Value(Fixed(_))) => used?.inset?.top.map(px),
            Id::Right if !matches!(self.right(), AutoOr::Value(Fixed(_))) => used?.inset?.right.map(px),
            Id::Bottom if !matches!(self.bottom(), AutoOr::Value(Fixed(_))) => used?.inset?.bottom.map(px),
            Id::Left if !matches!(self.left(), AutoOr::Value(Fixed(_))) => used?.inset?.left.map(px),
            Id::GridTemplateColumns => used?.tracks.as_ref().map(|(columns, _)| columns.clone()),
            Id::GridTemplateRows => used?.tracks.as_ref().map(|(_, rows)| rows.clone()),
            Id::TransformOrigin => {
                let (origin, size) = (self.transform_origin(), used?.border_box);
                let (x, y) = (px(origin.x.resolve(size.width)), px(origin.y.resolve(size.height)));
                Some(if origin.z.0 == 0.0 { format!("{x} {y}") } else { format!("{x} {y} {}", px(origin.z.0)) })
            }
            Id::PerspectiveOrigin => {
                let (origin, size) = (self.perspective_origin(), used?.border_box);
                Some(format!("{} {}", px(origin.x.resolve(size.width)), px(origin.y.resolve(size.height))))
            }
            // Chromium no enseña si es segura.
            Id::AlignSelf if self.align_self().keyword == AlignKeyword::AnchorCenter => Some("anchor-center".into()),
            Id::JustifySelf if self.justify_self().keyword == AlignKeyword::AnchorCenter => {
                Some("anchor-center".into())
            }
            _ if (Id::MaskPositionX..=Id::MaskMode).contains(&id) => self.mask_layers(id),
            _ => None,
        }
    }

    /// Los valores de una propiedad de máscara, uno por imagen: si sobran se quitan y si faltan se repiten.
    fn mask_layers(&self, id: LonghandId) -> Option<String> {
        let mut w = CssWriter::resolving(*self.color());
        self.value(id).to_css(&mut w);
        let text = w.finish();
        let layers = crate::properties::split_layers(&text);
        let images = self.mask_image().len();
        (layers.len() != images).then(|| layers.iter().copied().cycle().take(images).collect::<Vec<_>>().join(", "))
    }

    /// Ancho de un borde: el que se declaró, salvo que el borde no exista.
    fn border_width(&self, id: LonghandId) -> Px {
        let border = &self.border;
        let (width, style) = match id {
            LonghandId::BorderTopWidth => (border.border_top_width, border.border_top_style),
            LonghandId::BorderRightWidth => (border.border_right_width, border.border_right_style),
            LonghandId::BorderBottomWidth => (border.border_bottom_width, border.border_bottom_style),
            _ => (border.border_left_width, border.border_left_style),
        };
        if matches!(style, BorderStyle::None | BorderStyle::Hidden) { Px(0.0) } else { width }
    }

    /// Ancho del borde superior; cero si no tiene estilo.
    pub fn border_top_width(&self) -> Px {
        self.border_width(LonghandId::BorderTopWidth)
    }

    /// Ancho del borde derecho; cero si no tiene estilo.
    pub fn border_right_width(&self) -> Px {
        self.border_width(LonghandId::BorderRightWidth)
    }

    /// Ancho del borde inferior; cero si no tiene estilo.
    pub fn border_bottom_width(&self) -> Px {
        self.border_width(LonghandId::BorderBottomWidth)
    }

    /// Ancho del borde izquierdo; cero si no tiene estilo.
    pub fn border_left_width(&self) -> Px {
        self.border_width(LonghandId::BorderLeftWidth)
    }
}

fn is_border_width(id: LonghandId) -> bool {
    (LonghandId::BorderTopWidth..=LonghandId::BorderLeftWidth).contains(&id)
}
