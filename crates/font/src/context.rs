//! La puerta de entrada: elegir fuentes y componer texto con ellas.

use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::catalog::Catalog;
use crate::compose::compose;
use crate::library::{self, Library};
use crate::web::{FaceId, FaceRule};
use crate::{Direction, Error, Face, Font, FontRequest, Glyph, Tag};

/// Las fuentes que puede usar una página: las del equipo y las que trae ella con `@font-face`.
///
/// Se puede compartir entre hilos. Las fuentes del equipo se miran una sola vez, la primera que hacen falta, y las
/// comparten todos los contextos.
pub struct FontContext {
    library: Mutex<Library>,
    version: AtomicU64,
}

/// Cada cambio en las fuentes de un contexto se lleva un número distinto, también de los de otros contextos.
static VERSIONS: AtomicU64 = AtomicU64::new(1);

/// Unos glifos seguidos de una misma fuente, de izquierda a derecha.
#[derive(Clone)]
pub struct ShapedRun {
    /// La fuente con la que se dibujan.
    pub font: Arc<Font>,
    /// Los glifos con su avance. En un texto de derecha a izquierda, el primero es el último que se lee.
    pub glyphs: Vec<Glyph>,
}

/// Una fuente abierta que todavía no usa nadie.
#[derive(Clone)]
pub struct OpenFont {
    face: Arc<Face>,
    /// Los ejes fijados, si es una variante con nombre de una fuente variable.
    axes: Vec<(Tag, f32)>,
}

impl OpenFont {
    /// Abre un archivo de fuente: TrueType, OpenType, WOFF o WOFF2.
    ///
    /// # Errors
    ///
    /// Si `data` no es una fuente que se pueda usar.
    pub fn new(data: Vec<u8>) -> Result<OpenFont, Error> {
        Ok(OpenFont { face: library::open(data)?, axes: Vec::new() })
    }
}

impl FontContext {
    /// Las fuentes del equipo, que se leen a medida que hacen falta.
    pub fn system() -> FontContext {
        FontContext::over(Library::new(Some(Catalog::system())))
    }

    /// Sin ninguna, para pruebas que no dependan del equipo: solo están las que se añadan como si fueran de
    /// `@font-face`.
    pub fn empty() -> FontContext {
        FontContext::over(Library::new(None))
    }

    fn over(library: Library) -> FontContext {
        let context = FontContext { library: Mutex::new(library), version: AtomicU64::new(0) };
        context.has_changed();
        context
    }

    /// Un número que cambia cada vez que se añade o se quita una fuente. Mientras sea el mismo, el mismo texto se compone igual.
    pub fn version(&self) -> u64 {
        self.version.load(Ordering::Acquire)
    }

    fn has_changed(&self) {
        self.version.store(VERSIONS.fetch_add(1, Ordering::Relaxed), Ordering::Release);
    }

    /// La primera fuente disponible de la lista: la que da la altura de la línea y las unidades `ex` y `ch`.
    pub fn primary(&self, request: &FontRequest) -> Arc<Font> {
        self.library().list(request).primary().clone()
    }

    /// Compone `text[range]`, que va todo en un sentido. El resto de `text` es contexto. Divide por escritura y busca
    /// otra fuente para lo que le falte a la primera. Los tramos y sus glifos van de izquierda a derecha.
    /// Si `range` está vacío, no hay ninguno.
    ///
    /// De lo que hay alrededor dependen la escritura de los signos comunes, la forma de las letras árabes de los bordes
    /// y el ancho de la puntuación china y japonesa, que se recorta si va junto a otra. Un signo que abra `text` se toma
    /// por el primero de la línea.
    ///
    /// # Panics
    ///
    /// Si `range` se sale del texto o parte un carácter.
    pub fn shape(
        &self,
        request: &FontRequest,
        text: &str,
        range: Range<usize>,
        direction: Direction,
    ) -> Vec<ShapedRun> {
        if range.is_empty() {
            return Vec::new();
        }
        let mut library = self.library();
        let list = library.list(request);
        compose(&mut library, &list, text, range, direction)
    }

    /// Añade una fuente descargada, con lo que diga su regla `@font-face`. A partir de ahora se usa donde se pida su
    /// familia.
    ///
    /// # Errors
    ///
    /// Si `data` no es una fuente que se pueda usar.
    pub fn add(&self, rule: FaceRule, data: Vec<u8>) -> Result<FaceId, Error> {
        Ok(self.add_open(rule, &OpenFont::new(data)?))
    }

    /// Añade una fuente que ya está abierta.
    pub fn add_open(&self, rule: FaceRule, font: &OpenFont) -> FaceId {
        let id = self.library().add(rule, font.face.clone(), font.axes.clone());
        self.has_changed();
        id
    }

    /// La fuente del equipo que tiene ese nombre completo o PostScript.
    pub fn installed(&self, name: &str) -> Option<OpenFont> {
        let (face, axes) = self.library().installed(name)?;
        Some(OpenFont { face, axes })
    }

    /// Añade una fuente del equipo como si fuera descargada: es lo que hace `src: local("…")`. `name` es su nombre
    /// completo o el PostScript. Devuelve `None` si no está instalada.
    pub fn add_local(&self, rule: FaceRule, name: &str) -> Option<FaceId> {
        let mut library = self.library();
        let (face, axes) = library.installed(name)?;
        let id = library.add(rule, face, axes);
        self.has_changed();
        Some(id)
    }

    /// Quita una fuente añadida. Devuelve si estaba.
    pub fn remove(&self, id: FaceId) -> bool {
        let was_there = self.library().remove(id);
        self.has_changed();
        was_there
    }

    fn library(&self) -> MutexGuard<'_, Library> {
        // Si otro hilo ha fallado con el cerrojo cogido, lo que hay dentro sigue valiendo: son cachés de cosas ya
        // terminadas.
        self.library.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
