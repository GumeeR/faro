//! Una fuente a un tamaño: lo que se usa para medir y dibujar.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, OnceLock};

use faro_base::{Affine, Path, Point};

use crate::color::{ColorGlyph, ColorLayer, GlyphImage};
use crate::emoji;
use crate::instance::{Instance, PlanKey};
use crate::metrics::FontMetrics;
use crate::shape::buffer::{Buffer, GlyphInfo, GlyphPosition, glyph_flag};
use crate::shape::plan::Plan;
use crate::shape::spaces::{self, Joint};
use crate::shape::{self, Direction, Feature, ShapeFont};
use crate::synth;
use crate::tables::otl::Interest;
use crate::web::FaceRule;
use crate::{Face, GlyphId, Script, Tag};

/// Una [`Face`] con tamaño, ejes y, si hace falta, negrita o cursiva fingidas. Se comparte entre hilos con `Arc`.
pub struct Font {
    id: u32,
    instance: Arc<Instance>,
    size: f32,
    style: Synthetic,
    /// La regla `@font-face` de la que viene.
    rule: Option<Arc<FaceRule>>,
    metrics: OnceLock<FontMetrics>,
}

/// Lo que se finge porque la familia no lo tiene.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub(crate) struct Synthetic {
    pub is_bold: bool,
    pub is_oblique: bool,
}

/// Cómo se compone un tramo de texto de una sola escritura y un solo sentido.
#[derive(Debug, Clone, Default)]
pub struct RunStyle<'a> {
    /// Escritura del tramo.
    pub script: Option<Script>,
    /// Idioma, como en el atributo `lang`.
    pub language: Option<&'a str>,
    /// Sentido.
    pub direction: Direction,
    /// Características que se encienden y se apagan además de las habituales.
    pub features: &'a [Feature],
}

/// Un glifo colocado. Las medidas van en píxeles y la y, hacia abajo.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glyph {
    /// Su número en la fuente.
    pub id: GlyphId,
    /// Posición en el texto, en bytes, del primer carácter al que representa.
    pub cluster: u32,
    /// Cuánto avanza el lápiz después de dibujarlo.
    pub advance: f32,
    /// Desplazamiento respecto al lápiz.
    pub x: f32,
    /// Desplazamiento respecto a la línea base.
    pub y: f32,
    /// Falso si cortar la línea justo delante obligaría a componer de nuevo los dos trozos.
    pub safe_to_break: bool,
}

/// Trazos de un glifo con todas sus capas: las que pasen de ahí no se dibujan.
const MAX_LAYER_COMMANDS: usize = 1 << 18;

impl Font {
    /// Una fuente a `size` píxeles por em, con los valores de los ejes que se quieran cambiar.
    pub fn new(face: Arc<Face>, size: f32, axes: &[(Tag, f32)]) -> Font {
        let coords = face.normalize(axes);
        let name = face.postscript_name();
        Font::build(Arc::new(Instance::new(face, &name, coords)), size, Synthetic::default(), None)
    }

    pub(crate) fn build(instance: Arc<Instance>, size: f32, style: Synthetic, rule: Option<Arc<FaceRule>>) -> Font {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        Font { id, instance, size, style, rule, metrics: OnceLock::new() }
    }

    pub(crate) fn instance(&self) -> &Arc<Instance> {
        &self.instance
    }

    pub(crate) fn style(&self) -> Synthetic {
        self.style
    }

    pub(crate) fn rule(&self) -> Option<&Arc<FaceRule>> {
        self.rule.as_ref()
    }

    /// Un número distinto para cada fuente creada. Con el de un glifo sirve de clave para guardar sus dibujos.
    pub fn id(&self) -> u32 {
        self.id
    }

    /// Su nombre PostScript: `Helvetica-Bold`. Sirve para enseñarlo, no para compararlo.
    pub fn name(&self) -> &str {
        &self.instance.name
    }

    /// La fuente sin tamaño.
    pub fn face(&self) -> &Arc<Face> {
        &self.instance.face
    }

    /// Tamaño en píxeles por em.
    pub fn size(&self) -> f32 {
        self.size
    }

    /// Medidas de una línea de texto con esta fuente.
    pub fn metrics(&self) -> &FontMetrics {
        self.metrics.get_or_init(|| FontMetrics::measure(&self.shape_font(), self.rule.as_deref()))
    }

    /// El dibujo de un glifo, en píxeles, con la y hacia abajo y el lápiz en el origen. Vacío si no se ve o si es una
    /// imagen.
    pub fn outline(&self, glyph: GlyphId) -> Path {
        let path = self.face().outline(glyph, &self.instance.coords);
        if path.is_empty() {
            return path;
        }
        let scale = self.scale();
        let slant = if self.style.is_oblique { synth::SLANT } else { 0.0 };
        let path = path.transform(&Affine::new(scale, 0.0, slant * scale, -scale, 0.0, 0.0));
        if self.style.is_bold { synth::embolden(&path, self.size) } else { path }
    }

    /// Verdadero si alguno de sus glifos es una imagen o tiene varios colores.
    pub fn has_color(&self) -> bool {
        self.face().has_color()
    }

    /// Un glifo con sus colores, o `None` si se pinta con el del texto y basta su [contorno](Self::outline). `scale` es
    /// cuántos píxeles de pantalla mide uno de CSS: de él depende qué imagen se elige.
    pub fn color_glyph(&self, glyph: GlyphId, scale: f32) -> Option<ColorGlyph> {
        if let Some(layers) = self.face().colr().and_then(|colr| colr.layers(glyph)) {
            let mut room = MAX_LAYER_COMMANDS;
            let layer = |(glyph, color)| {
                let path = self.outline(glyph);
                room = room.checked_sub(path.cmds().len())?;
                Some(ColorLayer { path, color })
            };
            return Some(ColorGlyph::Layers(layers.into_iter().map_while(layer).collect()));
        }
        let (size, corner) = if self.face().is_apple_emoji() {
            // CoreText la mide con los píxeles de la pantalla: al ampliar la página, los emoji pequeños dejan de sobresalir.
            let (size, scale) = (self.size * scale, scale.max(f32::MIN_POSITIVE));
            let side = emoji::drawn_size(size, self.style.is_oblique);
            (side / scale, Point::new(0.0, emoji::drawn_drop(size) / scale))
        } else {
            let [left, bottom, ..] = self.face().bounds(glyph, &[]);
            (self.size, Point::new(left * self.scale(), -bottom * self.scale()))
        };
        let bitmap = self.face().sbix()?.bitmap(glyph, size * scale)?;
        Some(ColorGlyph::Image(GlyphImage::new(bitmap, size, corner, self.style.is_oblique)))
    }

    /// Compone `text[start..end]`, que tiene que ser de una sola escritura. El resto del texto sirve de contexto.
    pub fn shape_run(&self, text: &str, start: usize, end: usize, style: &RunStyle) -> Vec<Glyph> {
        let chars = text[start..end].char_indices().map(|(i, c)| (c, (start + i) as u32));
        self.shape_chars(chars, [&text[..start], &text[end..]], style)
    }

    /// Compone unos caracteres, cada uno con la posición del texto a la que corresponde. `around` es lo que hay antes y
    /// después.
    pub(crate) fn shape_chars(
        &self,
        chars: impl Iterator<Item = (char, u32)>,
        around: [&str; 2],
        style: &RunStyle,
    ) -> Vec<Glyph> {
        let plan = self.plan(style);
        let info = chars.map(|(c, cluster)| GlyphInfo { code: c.into(), cluster, ..GlyphInfo::default() }).collect();
        let mut buffer = Buffer::new(style.direction == Direction::RightToLeft, info);
        shape::shape(&plan, &self.shape_font(), &mut buffer, around[0], around[1]);
        let scale = self.scale();
        let place = |(info, pos): (&GlyphInfo, &GlyphPosition)| Glyph {
            id: info.code as GlyphId,
            cluster: info.cluster,
            advance: pos.advance * scale,
            x: pos.x * scale,
            y: -pos.y * scale,
            safe_to_break: info.mask & glyph_flag::UNSAFE_TO_BREAK == 0,
        };
        buffer.info.iter().zip(&buffer.pos).map(place).collect()
    }

    fn plan(&self, style: &RunStyle) -> Arc<Plan> {
        let own = self.rule.as_ref().map_or(&[][..], |rule| &rule.features);
        self.instance.plan(&PlanKey {
            script: style.script.unwrap_or(Script::COMMON),
            language: style.language.map(Into::into),
            direction: style.direction,
            features: own.iter().chain(style.features).copied().collect(),
        })
    }

    /// Qué tiene que ver un espacio con la palabra que le sigue.
    pub(crate) fn space_interest(&self, style: &RunStyle) -> Interest {
        spaces::interest(&self.plan(style), &self.shape_font())
    }

    /// Cuánto se ajustan un espacio y el primer glifo de la palabra siguiente, en píxeles.
    pub(crate) fn joint(&self, style: &RunStyle, first: GlyphId) -> Joint {
        spaces::joint(&self.plan(style), &self.shape_font(), first, self.scale())
    }

    /// Verdadero si alguna sustitución de la fuente responde a `tag` en una escritura. Sirve para saber si tiene
    /// versalitas de verdad.
    pub(crate) fn can_substitute(&self, script: Script, language: Option<&str>, tag: Tag) -> bool {
        shape::can_substitute(self.face(), script, language, tag)
    }

    /// Verdadero si se usa para un carácter: siempre, salvo que su `unicode-range` lo excluya.
    pub(crate) fn is_for(&self, c: char) -> bool {
        self.ranges().is_none_or(|ranges| ranges.iter().any(|range| range.contains(&c.into())))
    }

    fn ranges(&self) -> Option<&[std::ops::RangeInclusive<u32>]> {
        self.rule.as_ref().map(|rule| &rule.unicode_range[..]).filter(|ranges| !ranges.is_empty())
    }

    /// Píxeles por unidad de la fuente.
    fn scale(&self) -> f32 {
        self.size / f32::from(self.face().units_per_em())
    }

    fn shape_font(&self) -> ShapeFont<'_> {
        ShapeFont {
            face: self.face(),
            coords: &self.instance.coords,
            hvar_scalars: &self.instance.hvar_scalars,
            gdef_scalars: &self.instance.gdef_scalars,
            size: self.size,
            advance_scale: if self.face().is_apple_emoji() { emoji::advance_scale(self.size) } else { 1.0 },
            ranges: self.ranges(),
        }
    }
}
