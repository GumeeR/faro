//! Qué fuentes hay en un archivo, leyendo solo lo que hace falta para elegir entre ellas.
//!
//! Un equipo tiene cientos de archivos y una página usa tres o cuatro. De cada uno se leen los nombres, el peso, la
//! anchura y la inclinación, que son unos pocos kilobytes, y se vuelve a cerrar.

use std::path::Path;

use crate::bytes::Read;
use crate::file::{FontFile, Record};
use crate::matching::BOLD;
use crate::tables::cmap::{Cmap, Pages};
use crate::tables::fvar::{Fvar, NamedInstance};
use crate::tables::head::{Os2, Post};
use crate::tables::name::{self, Name};
use crate::{Error, Face, Tag};

/// Negrita y cursiva en el campo `macStyle` de `head`.
const MAC_BOLD: u16 = 1;
const MAC_ITALIC: u16 = 2;

/// Una fuente, o una de las variantes con nombre de una fuente variable.
#[derive(Debug, Clone)]
pub(crate) struct Scanned {
    /// Cuál es dentro del archivo.
    pub index: u32,
    /// Con qué valores de los ejes. Ninguno si no es variable o es su diseño por defecto.
    pub axes: Vec<(Tag, f32)>,
    /// Nombres de su familia, en todos los idiomas.
    pub families: Vec<String>,
    pub postscript_name: String,
    pub full_name: String,
    pub traits: Traits,
    pub style: Style,
    /// Lo gruesa que se ve, en la escala de CoreText.
    pub heaviness: f32,
    /// La variante corriente de su familia: ni negrita, ni cursiva, ni «contorneada».
    pub is_regular: bool,
}

/// Lo que compara el algoritmo de elección de CSS.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Traits {
    /// De 1 a 1000.
    pub weight: f32,
    /// En tanto por ciento.
    pub stretch: f32,
    pub is_slanted: bool,
}

/// Aspecto general de una fuente. De él depende con cuáles se completa.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Style {
    Serif,
    SansSerif,
    Monospace,
    Script,
    /// La de los menús y sus compañeras.
    System,
}

/// Familias de Apple que no dicen en su archivo que tienen remates. CoreText lo sabe de memoria.
const SERIF_FAMILIES: &[&str] = &[
    "Academy Engraved LET",
    "AppleMyungjo",
    "Big Caslon",
    "Bodoni 72",
    "Bodoni 72 Oldstyle",
    "Bodoni 72 Smallcaps",
    "Cochin",
    "Copperplate",
    "Devanagari MT",
    "Didot",
    "Gujarati MT",
    "Hoefler Text",
    "ITF Devanagari",
    "ITF Devanagari Marathi",
    "Kannada MN",
    "Khmer MN",
    "Lao MN",
    "Malayalam MN",
    "Mshtakan",
    "Myanmar MN",
    "Oriya MN",
    "Palatino",
    "Party LET",
    "Plantagenet Cherokee",
    "Raanana",
    "STIX Two Math",
    "STIX Two Text",
    "STSong",
    "Savoye LET",
    "Sinhala MN",
    "Songti SC",
    "Songti TC",
    "Tamil MN",
    "Telugu MN",
    "Times",
];
/// Las que tampoco dicen que imitan la escritura a mano.
const SCRIPT_FAMILIES: &[&str] = &[
    "Apple Chancery",
    "Bradley Hand",
    "Chalkboard",
    "Chalkboard SE",
    "Kokonor",
    "Luminari",
    "Marker Felt",
    "Noteworthy",
    "SignPainter",
    "Snell Roundhand",
];

impl Style {
    /// El de una fuente ya abierta.
    pub fn of(face: &Face) -> Style {
        *face.style.get_or_init(|| {
            let names = face.table(b"name").map(|table| name::parse(&table, |_| true)).unwrap_or_default();
            let is_internal = name::best(&names, name::id::POSTSCRIPT).is_some_and(|name| name.starts_with('.'));
            Style::new(is_internal, &family_names(&names), face.os2(), face.post())
        })
    }

    fn new(is_internal: bool, families: &[String], os2: Option<&Os2>, post: &Post) -> Style {
        let is_one_of = |known: &[&str]| families.iter().any(|family| known.contains(&family.as_str()));
        match os2.map_or(0, |os2| os2.family_class >> 8) {
            _ if is_internal => Style::System,
            _ if post.is_fixed_pitch => Style::Monospace,
            _ if is_one_of(SCRIPT_FAMILIES) => Style::Script,
            _ if is_one_of(SERIF_FAMILIES) => Style::Serif,
            1..=5 | 7 => Style::Serif,
            10 => Style::Script,
            _ => Style::SansSerif,
        }
    }
}

impl Scanned {
    /// Si es una de las que Apple guarda para sus menús, que empiezan por un punto: se usan, pero no se pueden pedir
    /// por su nombre.
    pub fn is_internal(&self) -> bool {
        self.postscript_name.starts_with('.') || self.families.iter().all(|family| family.starts_with('.'))
    }
}

/// Qué caracteres puede tener una fuente. Abre el archivo y lo vuelve a cerrar.
pub(crate) fn pages(path: &Path, index: u32) -> Option<Pages> {
    let file = FontFile::open_lazily(path).ok()?;
    let directory = file.directory(index).ok()?;
    let record = directory.binary_search_by_key(&Tag::new(b"cmap"), |r| r.tag).ok()?;
    Some(Cmap::parse(file.read_clamped(directory[record])?).pages())
}

/// Lee las fuentes de un archivo.
pub(crate) fn scan(path: &Path) -> Result<Vec<Scanned>, Error> {
    let file = FontFile::open_lazily(path)?;
    let mut found = Vec::new();
    for index in 0..file.face_count() {
        if let Ok(directory) = file.directory(index) {
            scan_face(&file, &directory, index, &mut found);
        }
    }
    Ok(found)
}

fn scan_face(file: &FontFile, directory: &[Record], index: u32, found: &mut Vec<Scanned>) {
    let table = |tag: &[u8; 4]| {
        let record = directory.binary_search_by_key(&Tag::new(tag), |r| r.tag).ok()?;
        file.read_clamped(directory[record])
    };
    let Some(names) = table(b"name").map(|data| name::parse(&data, |_| true)) else { return };
    let os2 = table(b"OS/2").and_then(|data| Os2::parse(&data));
    let mac_style = table(b"head").and_then(|data| data.u16_at(44)).unwrap_or(0);
    let post = table(b"post").and_then(|data| Post::parse(&data)).unwrap_or_default();

    let best = |ids: [u16; 2]| ids.iter().find_map(|id| name::best(&names, *id)).unwrap_or("");
    let style_name = best([name::id::TYPOGRAPHIC_STYLE, name::id::STYLE]);
    let postscript_name = best([name::id::POSTSCRIPT; 2]);
    let traits = traits(os2.as_ref(), mac_style, style_name);
    let mut base = Scanned {
        index,
        axes: Vec::new(),
        families: family_names(&names),
        postscript_name: postscript_name.to_owned(),
        full_name: best([name::id::FULL, name::id::POSTSCRIPT]).to_owned(),
        traits,
        heaviness: heaviness(
            traits.weight,
            postscript_name,
            style_name,
            looks_bold(os2.as_ref(), mac_style, style_name),
        ),
        style: Style::System,
        is_regular: matches!(style_name, "Regular" | "Roman" | "Book" | "Normal"),
    };
    base.style = Style::new(base.is_internal(), &base.families, os2.as_ref(), &post);
    let fvar = table(b"fvar").and_then(|data| Fvar::parse(&data)).unwrap_or_default();
    let count = found.len();
    for instance in &fvar.instances {
        found.extend(variant(&base, &names, &fvar, instance));
    }
    if found.len() == count {
        found.push(base);
    }
}

/// Una de las variantes con nombre de una fuente variable.
fn variant(base: &Scanned, names: &[Name], fvar: &Fvar, instance: &NamedInstance) -> Option<Scanned> {
    let axes = || fvar.axes.iter().zip(instance.values.iter().copied());
    let value = |tag: &[u8; 4]| axes().find(|(axis, _)| axis.tag == Tag::new(tag)).map(|(_, value)| value);
    let style = name::best(names, instance.style_name).unwrap_or_default();
    let mut variant = base.clone();
    // Las primeras fuentes variables de Apple, como Skia, tienen ejes propios en los que lo normal es el 1.
    variant.traits.weight = value(b"wght").filter(|w| *w >= 50.0).unwrap_or(base.traits.weight);
    variant.traits.stretch = value(b"wdth").filter(|w| *w >= 10.0).unwrap_or(base.traits.stretch);
    variant.heaviness = heaviness(variant.traits.weight, "", style, false);
    if base.is_internal() {
        // Las anchuras solo las tiene la de los menús, y para esas se mueve el eje.
        if variant.traits.stretch != base.traits.stretch {
            return None;
        }
        // En estas los números del eje no son los de CSS: en alguna la normal es un 542. El nombre no engaña.
        variant.traits.weight = weight_of(style).unwrap_or(variant.traits.weight);
        variant.heaviness = super::cascade::heaviness(variant.traits.weight);
    }
    variant.axes = axes().map(|(axis, value)| (axis.tag, value)).collect();
    if axes().any(|(axis, value)| axis.default != value) {
        let own = instance.postscript_name.and_then(|id| name::best(names, id)).map(str::to_owned);
        // Sin nombre propio, el de la fuente y el del estilo con guiones.
        variant.postscript_name =
            own.unwrap_or_else(|| format!("{}_{}", base.postscript_name, style.replace(' ', "-")));
        let family = [name::id::TYPOGRAPHIC_FAMILY, name::id::FAMILY].iter().find_map(|id| name::best(names, *id));
        variant.full_name = format!("{} {style}", family.unwrap_or_default());
        variant.is_regular = weight_of(style) == Some(400.0);
    }
    Some(variant)
}

/// El peso que corresponde al nombre de un estilo.
fn weight_of(style: &str) -> Option<f32> {
    const NAMES: [(&str, f32); 9] = [
        ("Ultralight", 100.0),
        ("Thin", 200.0),
        ("Light", 300.0),
        ("Regular", 400.0),
        ("Medium", 500.0),
        ("Semibold", 600.0),
        ("Bold", 700.0),
        ("Heavy", 800.0),
        ("Black", 900.0),
    ];
    NAMES.iter().find(|(name, _)| style.contains(name)).map(|(_, weight)| *weight)
}

fn family_names(names: &[Name]) -> Vec<String> {
    let mut families: Vec<String> = Vec::new();
    let mut add = |name: &str| {
        if !families.iter().any(|family| family == name) {
            families.push(name.to_owned());
        }
    };
    names.iter().filter(|name| name.id == name::id::TYPOGRAPHIC_FAMILY).for_each(|name| add(&name.text));
    // Cuando la familia tiene muchos estilos, el nombre antiguo solo junta los cuatro básicos: «Avenir Next Heavy».
    // También vale, pero solo en inglés.
    if names.iter().any(|name| name.id == name::id::TYPOGRAPHIC_FAMILY) {
        name::best(names, name::id::FAMILY).into_iter().for_each(add);
    } else {
        names.iter().filter(|name| name.id == name::id::FAMILY).for_each(|name| add(&name.text));
    }
    families
}

fn traits(os2: Option<&Os2>, mac_style: u16, style_name: &str) -> Traits {
    /// Tanto por ciento de cada una de las nueve anchuras de `OS/2`.
    const STRETCH: [f32; 9] = [50.0, 62.5, 75.0, 87.5, 100.0, 112.5, 125.0, 150.0, 200.0];
    // Hay cursivas que solo lo dicen en el nombre.
    let is_slanted =
        mac_style & MAC_ITALIC != 0 || ["Italic", "Oblique", "Inclined"].iter().any(|word| style_name.contains(word));
    let Some(os2) = os2 else {
        return Traits { weight: if mac_style & MAC_BOLD != 0 { 700.0 } else { 400.0 }, stretch: 100.0, is_slanted };
    };
    // Algunas fuentes viejas cuentan el peso de 1 a 9.
    let weight = match os2.weight {
        0 => 400,
        1..=9 => os2.weight * 100,
        weight => weight.min(1000),
    };
    Traits {
        weight: weight.into(),
        stretch: usize::from(os2.width).checked_sub(1).and_then(|i| STRETCH.get(i)).copied().unwrap_or(100.0),
        is_slanted: is_slanted || os2.selection & (Os2::ITALIC | Os2::OBLIQUE) != 0,
    }
}

/// Las negritas que dicen tener un peso normal, que son unas cuantas.
fn looks_bold(os2: Option<&Os2>, mac_style: u16, style_name: &str) -> bool {
    const PANOSE_BOLD: u8 = 8;
    let is_dark = os2.is_some_and(|os2| os2.weight == 400 && os2.panose_weight >= PANOSE_BOLD);
    is_dark || mac_style & MAC_BOLD != 0 || style_name.contains("Bold")
}

fn heaviness(weight: f32, postscript_name: &str, style_name: &str, looks_bold: bool) -> f32 {
    /// A qué peso equivale cada número de la Hiragino de los menús.
    const INTERFACE: [f32; 10] = [50.0, 100.0, 200.0, 300.0, 400.0, 600.0, 700.0, 800.0, 900.0, 950.0];
    // Las Hiragino numeran sus pesos del 0 al 9. En las que se pueden pedir la corriente es la 3, aunque para CSS sea
    // un 300.
    let number =
        postscript_name.rsplit_once("-W").and_then(|(_, number)| number.parse::<u8>().ok()).filter(|n| *n < 10);
    let weight = match number {
        Some(number) if postscript_name.starts_with('.') => INTERFACE[usize::from(number)],
        Some(number) => 100.0 * (f32::from(number) + 1.0),
        None if looks_bold && weight < BOLD => 700.0,
        // Muchas fuentes viejas, como Lucida Grande, llaman 500 a su peso normal.
        None if weight == 500.0 && !style_name.contains("Medium") => 400.0,
        // Para CoreText una «Heavy» no llega a negra.
        None if postscript_name.ends_with("-Heavy") => 800.0,
        None => weight,
    };
    super::cascade::heaviness(weight)
}
