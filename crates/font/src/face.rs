//! Una fuente dentro de un archivo, con sus tablas leídas cuando hacen falta.

use std::sync::{Arc, OnceLock};

use faro_base::{Path, PathCmd, Point};

use crate::bytes::Bytes;
use crate::catalog::scan::Style;
use crate::file::{FontFile, Record, Table};
use crate::shape::aat::morx::Morx;
use crate::shape::kern::Kerning;
use crate::shape::synthesize_arabic_forms;
use crate::tables::aat::{Ankr, Feat, Trak};
use crate::tables::cff::Cff;
use crate::tables::cmap::Cmap;
use crate::tables::colr::Colr;
use crate::tables::fvar::{Avar, Axis, Fvar};
use crate::tables::glyf::Glyf;
use crate::tables::gvar::Gvar;
use crate::tables::head::{Head, Hhea, HorizontalMetrics, Os2, Post};
use crate::tables::hvgl::Hvgl;
use crate::tables::name;
use crate::tables::otl::{Gdef, LayoutTable};
use crate::tables::sbix::Sbix;
use crate::tables::varstore::{Hvar, Mvar};
use crate::{Error, GlyphId, Tag};

/// Una fuente tal como viene en el archivo: sin tamaño y en unidades de diseño.
///
/// Para medir y dibujar texto hace falta un [`Font`](crate::Font), que es una `Face` con tamaño y variaciones.
pub struct Face {
    file: Arc<FontFile>,
    index: u32,
    directory: Vec<Record>,
    pub(crate) head: Head,
    pub(crate) hhea: Hhea,
    glyph_count: u16,
    os2: OnceLock<Option<Os2>>,
    post: OnceLock<Post>,
    cmap: OnceLock<Cmap>,
    hmtx: OnceLock<HorizontalMetrics>,
    outlines: OnceLock<Outlines>,
    colr: OnceLock<Option<Colr>>,
    sbix: OnceLock<Option<Sbix>>,
    variations: OnceLock<Variations>,
    layout: LayoutTables,
    is_apple_emoji: OnceLock<bool>,
    /// Aspecto general, del que depende con qué otras se completa.
    pub(crate) style: OnceLock<Style>,
}

/// Tablas que solo se leen al componer texto. Si falta alguna o está rota, se compone sin ella.
#[derive(Default)]
struct LayoutTables {
    gsub: OnceLock<Option<LayoutTable>>,
    arabic_forms: OnceLock<Option<LayoutTable>>,
    gpos: OnceLock<Option<LayoutTable>>,
    gdef: OnceLock<Option<Gdef>>,
    morx: OnceLock<Option<Morx>>,
    kerx: OnceLock<Option<Kerning>>,
    kern: OnceLock<Option<Kerning>>,
    ankr: OnceLock<Option<Ankr>>,
    feat: OnceLock<Option<Feat>>,
    trak: OnceLock<Option<Trak>>,
}

/// De dónde salen los dibujos de los glifos.
enum Outlines {
    TrueType(Glyf),
    PostScript(Cff),
    Hierarchical(Hvgl),
    /// Fuentes que solo traen imágenes.
    None,
}

/// Lo que solo tienen las fuentes variables.
#[derive(Default)]
struct Variations {
    fvar: Fvar,
    avar: Option<Avar>,
    hvar: Option<Hvar>,
    mvar: Option<Mvar>,
}

/// Lo más lejos del origen que puede estar un punto, en unidades de la fuente. En las de verdad no pasan de unas decenas de miles.
const FARTHEST: f32 = 1e6;

/// Falso si alguno de los puntos está en el infinito, no es un número o está tan lejos que ningún dibujo lo puede usar. Los formatos que hacen
/// cuentas (CFF, `hvgl`) lo permiten, y quien pinta reservaría sitio para lo que hay entre medias.
fn is_drawable(cmd: &PathCmd) -> bool {
    let near = |p: Point| p.x.abs() <= FARTHEST && p.y.abs() <= FARTHEST;
    match *cmd {
        PathCmd::MoveTo(p) | PathCmd::LineTo(p) => near(p),
        PathCmd::QuadTo(a, b) => near(a) && near(b),
        PathCmd::CubicTo(a, b, c) => near(a) && near(b) && near(c),
        PathCmd::Close => true,
    }
}

impl Face {
    /// Abre la fuente número `index` de un archivo.
    ///
    /// # Errors
    ///
    /// Si no existe o le faltan `head`, `maxp` o `hhea`, sin las que no se puede medir nada.
    pub fn new(file: &Arc<FontFile>, index: u32) -> Result<Face, Error> {
        let directory = file.directory(index)?;
        let table = |tag: &[u8; 4]| {
            let tag = Tag::new(tag);
            read_table(file, &directory, tag).ok_or(Error::MissingTable(tag))
        };
        let bad = |tag: &[u8; 4]| Error::BadTable(Tag::new(tag));
        use crate::bytes::Read;
        let head = Head::parse(&table(b"head")?).ok_or_else(|| bad(b"head"))?;
        let hhea = Hhea::parse(&table(b"hhea")?).ok_or_else(|| bad(b"hhea"))?;
        let glyph_count = table(b"maxp")?.u16_at(4).ok_or_else(|| bad(b"maxp"))?;
        Ok(Face {
            file: file.clone(),
            index,
            directory,
            head,
            hhea,
            glyph_count,
            os2: OnceLock::new(),
            post: OnceLock::new(),
            cmap: OnceLock::new(),
            hmtx: OnceLock::new(),
            outlines: OnceLock::new(),
            colr: OnceLock::new(),
            sbix: OnceLock::new(),
            variations: OnceLock::new(),
            layout: LayoutTables::default(),
            is_apple_emoji: OnceLock::new(),
            style: OnceLock::new(),
        })
    }

    /// Qué lugar ocupa en su archivo.
    pub fn index(&self) -> u32 {
        self.index
    }

    /// Unidades de diseño por cada em.
    pub fn units_per_em(&self) -> u16 {
        self.head.units_per_em
    }

    /// Cuántos glifos tiene.
    pub fn glyph_count(&self) -> u16 {
        self.glyph_count
    }

    /// El glifo de un carácter, o `None` si la fuente no lo tiene.
    pub fn glyph(&self, c: char) -> Option<GlyphId> {
        self.cmap().glyph(c.into())
    }

    /// Verdadero si sus dibujos son de PostScript.
    pub(crate) fn is_cff(&self) -> bool {
        matches!(self.outlines(), Outlines::PostScript(_))
    }

    /// Verdadero si trae glifos con colores propios.
    pub(crate) fn has_color(&self) -> bool {
        self.has_table(b"sbix") || self.has_table(b"COLR")
    }

    /// El nombre PostScript. Vacío si no lo dice.
    pub(crate) fn postscript_name(&self) -> String {
        let names = self.table(b"name").map(|table| name::parse(&table, |id| id == name::id::POSTSCRIPT));
        names.as_deref().and_then(|names| name::best(names, name::id::POSTSCRIPT)).unwrap_or_default().to_owned()
    }

    /// Verdadero si es la fuente de emoji de Apple, que se mide de otra manera.
    pub(crate) fn is_apple_emoji(&self) -> bool {
        const NAMES: [&str; 2] = ["AppleColorEmoji", ".AppleColorEmojiUI"];
        let is_named_so = || NAMES.contains(&self.postscript_name().as_str());
        *self.is_apple_emoji.get_or_init(|| self.has_table(b"sbix") && is_named_so())
    }

    /// Los ejes de una fuente variable; ninguno si no lo es.
    pub fn axes(&self) -> &[Axis] {
        &self.variations().fvar.axes
    }

    /// Coordenadas normalizadas de unos valores de los ejes, como los de `font-variation-settings`.
    pub fn normalize(&self, values: &[(Tag, f32)]) -> Vec<f32> {
        let variations = self.variations();
        variations.fvar.normalize(variations.avar.as_ref(), values)
    }

    /// Contorno de un glifo en unidades de la fuente y **con la y hacia arriba**. `coords` son coordenadas
    /// normalizadas.
    pub fn outline(&self, glyph: GlyphId, coords: &[f32]) -> Path {
        let path = match self.outlines() {
            Outlines::TrueType(glyf) => glyf.outline(glyph, coords, self.hmtx()),
            Outlines::PostScript(cff) => cff.outline(glyph, coords, self.units_per_em()),
            Outlines::Hierarchical(hvgl) => hvgl.outline(glyph, coords),
            Outlines::None => Path::new(),
        };
        if path.cmds().iter().all(is_drawable) { path } else { Path::new() }
    }

    /// Caja de un glifo: `[izquierda, abajo, derecha, arriba]`, con la y hacia arriba. Toda a cero si no dibuja nada.
    pub(crate) fn bounds(&self, glyph: GlyphId, coords: &[f32]) -> [f32; 4] {
        if let (Outlines::TrueType(glyf), true) = (self.outlines(), coords.is_empty()) {
            return glyf.declared_bounds(glyph, self.hmtx()).unwrap_or_default();
        }
        control_box(&self.outline(glyph, coords))
    }

    /// Avance de un glifo. `scalars` es la influencia de las variaciones en `HVAR`: véase
    /// [`hvar_scalars`](Self::hvar_scalars).
    pub(crate) fn advance(&self, glyph: GlyphId, coords: &[f32], scalars: &[f32]) -> f32 {
        let advance = f32::from(self.hmtx().advance(glyph));
        if coords.is_empty() {
            return advance;
        }
        let delta = match (&self.variations().hvar, self.outlines()) {
            (Some(hvar), _) => hvar.advance_delta(glyph, scalars),
            // Sin `HVAR`, el avance se mueve con dos puntos invisibles del contorno.
            (None, Outlines::TrueType(glyf)) => glyf.advance_delta(glyph, coords, self.hmtx()),
            _ => 0.0,
        };
        (advance + delta).max(0.0)
    }

    /// Cuánto cambian las variaciones una de las medidas generales. `tag` es su etiqueta en `MVAR`.
    pub(crate) fn metric_delta(&self, tag: &[u8; 4], coords: &[f32]) -> f32 {
        if coords.is_empty() {
            return 0.0;
        }
        self.variations().mvar.as_ref().map_or(0.0, |mvar| mvar.delta(tag, coords))
    }

    pub(crate) fn hvar_scalars(&self, coords: &[f32]) -> Vec<f32> {
        self.variations().hvar.as_ref().map(|h| h.store.scalars(coords)).unwrap_or_default()
    }

    pub(crate) fn gdef_scalars(&self, coords: &[f32]) -> Vec<f32> {
        let store = self.gdef().and_then(|g| g.store.as_ref()).filter(|_| !coords.is_empty());
        store.map(|s| s.scalars(coords)).unwrap_or_default()
    }

    fn outlines(&self) -> &Outlines {
        self.outlines.get_or_init(|| {
            if let (Some(glyf), Some(loca)) = (self.lazy_table(b"glyf"), self.table(b"loca")) {
                let gvar = self.lazy_table(b"gvar").and_then(Gvar::parse);
                return Outlines::TrueType(Glyf::new(glyf, loca, self.head.long_loca, gvar));
            }
            if let Some(cff) = self.table(b"CFF2").or_else(|| self.table(b"CFF ")).and_then(Cff::parse) {
                return Outlines::PostScript(cff);
            }
            self.lazy_table(b"hvgl").and_then(Hvgl::parse).map_or(Outlines::None, Outlines::Hierarchical)
        })
    }

    pub(crate) fn colr(&self) -> Option<&Colr> {
        let read = || Some(Colr::parse(self.table(b"COLR")?, &self.table(b"CPAL")?));
        self.colr.get_or_init(read).as_ref()
    }

    pub(crate) fn sbix(&self) -> Option<&Sbix> {
        self.sbix.get_or_init(|| self.lazy_table(b"sbix").and_then(Sbix::parse)).as_ref()
    }

    fn variations(&self) -> &Variations {
        self.variations.get_or_init(|| {
            let Some(fvar) = self.table(b"fvar").and_then(|t| Fvar::parse(&t)) else { return Variations::default() };
            Variations {
                fvar,
                avar: self.table(b"avar").and_then(|t| Avar::parse(&t)),
                hvar: self.table(b"HVAR").and_then(|t| Hvar::parse(&t)),
                mvar: self.table(b"MVAR").and_then(Mvar::parse),
            }
        })
    }

    /// Una tabla entera, o `None` si no está.
    pub(crate) fn table(&self, tag: &[u8; 4]) -> Option<Bytes> {
        read_table(&self.file, &self.directory, Tag::new(tag))
    }

    /// Una tabla para leerla a trozos.
    pub(crate) fn lazy_table(&self, tag: &[u8; 4]) -> Option<Table> {
        find(&self.directory, Tag::new(tag)).map(|r| Table::new(&self.file, r))
    }

    pub(crate) fn has_table(&self, tag: &[u8; 4]) -> bool {
        find(&self.directory, Tag::new(tag)).is_some()
    }

    pub(crate) fn cmap(&self) -> &Cmap {
        self.cmap.get_or_init(|| Cmap::parse(self.table(b"cmap").unwrap_or_else(Bytes::empty)))
    }

    pub(crate) fn hmtx(&self) -> &HorizontalMetrics {
        self.hmtx.get_or_init(|| {
            HorizontalMetrics::new(self.table(b"hmtx").unwrap_or_else(Bytes::empty), self.hhea.metric_count)
        })
    }

    pub(crate) fn os2(&self) -> Option<&Os2> {
        self.os2.get_or_init(|| Os2::parse(&self.table(b"OS/2")?)).as_ref()
    }

    pub(crate) fn gsub(&self) -> Option<&LayoutTable> {
        self.layout.gsub.get_or_init(|| self.table(b"GSUB").and_then(LayoutTable::parse)).as_ref()
    }

    /// La `GSUB` que tendría una fuente árabe de las que solo traen las formas de las letras como caracteres.
    pub(crate) fn arabic_forms(&self) -> Option<&LayoutTable> {
        let build = || LayoutTable::parse(Bytes::new(synthesize_arabic_forms(|c| self.cmap().glyph(c))?));
        self.layout.arabic_forms.get_or_init(build).as_ref()
    }

    pub(crate) fn gpos(&self) -> Option<&LayoutTable> {
        self.layout.gpos.get_or_init(|| self.table(b"GPOS").and_then(LayoutTable::parse)).as_ref()
    }

    pub(crate) fn gdef(&self) -> Option<&Gdef> {
        let read = || {
            let sizes = [b"GDEF", b"GSUB", b"GPOS"].map(|tag| self.lazy_table(tag).map_or(0, |t| t.len()));
            self.table(b"GDEF").filter(|_| !Gdef::is_broken(sizes)).and_then(Gdef::parse)
        };
        self.layout.gdef.get_or_init(read).as_ref()
    }

    pub(crate) fn morx(&self) -> Option<&Morx> {
        let read = || Morx::parse(&self.table(b"morx")?, self.table(b"ltag").as_deref());
        self.layout.morx.get_or_init(read).as_ref()
    }

    pub(crate) fn kerx(&self) -> Option<&Kerning> {
        self.layout.kerx.get_or_init(|| self.table(b"kerx").and_then(|t| Kerning::parse_kerx(&t))).as_ref()
    }

    pub(crate) fn kern(&self) -> Option<&Kerning> {
        self.layout.kern.get_or_init(|| self.table(b"kern").and_then(|t| Kerning::parse_kern(&t))).as_ref()
    }

    pub(crate) fn ankr(&self) -> Option<&Ankr> {
        self.layout.ankr.get_or_init(|| self.table(b"ankr").map(Ankr)).as_ref()
    }

    pub(crate) fn feat(&self) -> Option<&Feat> {
        self.layout.feat.get_or_init(|| self.table(b"feat").map(Feat)).as_ref()
    }

    /// Solo en las fuentes con `STAT`: en las más antiguas CoreText no aplica esta tabla si no se le pide.
    pub(crate) fn trak(&self) -> Option<&Trak> {
        let read = || self.table(b"trak").filter(|_| self.has_table(b"STAT")).map(Trak);
        self.layout.trak.get_or_init(read).as_ref()
    }

    pub(crate) fn post(&self) -> &Post {
        self.post.get_or_init(|| self.table(b"post").and_then(|t| Post::parse(&t)).unwrap_or_default())
    }
}

fn find(directory: &[Record], tag: Tag) -> Option<Record> {
    directory.binary_search_by_key(&tag, |r| r.tag).ok().map(|i| directory[i])
}

fn read_table(file: &FontFile, directory: &[Record], tag: Tag) -> Option<Bytes> {
    file.read_clamped(find(directory, tag)?)
}

/// La caja de los puntos de un trazado, también de los que solo tiran de sus curvas. Es lo que CoreText y FreeType
/// llaman caja de un glifo.
fn control_box(path: &Path) -> [f32; 4] {
    let mut bounds: Option<[f32; 4]> = None;
    let mut add = |p: Point| {
        let [left, bottom, right, top] = bounds.unwrap_or([p.x, p.y, p.x, p.y]);
        bounds = Some([left.min(p.x), bottom.min(p.y), right.max(p.x), top.max(p.y)]);
    };
    for cmd in path.cmds() {
        match *cmd {
            PathCmd::MoveTo(p) | PathCmd::LineTo(p) => add(p),
            PathCmd::QuadTo(a, p) => [a, p].into_iter().for_each(&mut add),
            PathCmd::CubicTo(a, b, p) => [a, b, p].into_iter().for_each(&mut add),
            PathCmd::Close => {}
        }
    }
    bounds.unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn los_puntos_que_no_se_pueden_dibujar() {
        let near = Point::new(-30_000.0, 2048.0);
        assert!(is_drawable(&PathCmd::CubicTo(near, near, near)) && is_drawable(&PathCmd::Close));
        for wrong in [f32::INFINITY, f32::NEG_INFINITY, f32::NAN, 3e38] {
            let far = Point::new(0.0, wrong);
            assert!(!is_drawable(&PathCmd::LineTo(far)), "{wrong}");
            assert!(!is_drawable(&PathCmd::QuadTo(near, far)) && !is_drawable(&PathCmd::CubicTo(far, near, near)));
        }
    }
}
