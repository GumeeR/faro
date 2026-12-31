//! Expresiones regulares de ECMAScript 2025, con el anexo B y los mensajes de error de V8.
//!
//! [`Regex::new`] traduce el patrón a un programa y [`Searcher`] lo ejecuta sobre un texto en UTF-16 o en Latin-1, sin convertirlo.
//!
//! ```
//! use faro_regex::{Flags, Regex};
//!
//! let date = Regex::from_str(r"(?<year>\d{4})-(?<month>\d\d)", Flags::default()).unwrap();
//! let found = date.find(b"hoy es 2025-03-14".as_slice(), 0).unwrap().unwrap();
//! assert_eq!(found.range(), 7..14);
//! assert_eq!(found.group(2), Some(12..14));
//! assert_eq!(found.named("year"), Some(7..11));
//! assert_eq!(date.find(b"nunca".as_slice(), 0), Ok(None));
//! ```
//!
//! # Cómo funciona
//!
//! El texto del patrón pasa a un árbol (`parser`) y el árbol a una lista de instrucciones (`compile`). La máquina (`exec`) las sigue
//! probando caminos y volviendo atrás, que es como la norma define el resultado: qué coincidencia sale, y con qué grupos, depende del orden
//! en que se prueban. Lo que ahorra tiempo es no probar: `analysis` averigua por qué letras puede empezar cada parte.
//!
//! # Límites
//!
//! - Volver atrás puede costar un tiempo exponencial con patrones como `(a+)+$`. [`Searcher::with_step_limit`] pone un máximo.
//! - Las alternativas pendientes ocupan como mucho unos 80 MB; si hacen falta más, la búsqueda da [`MatchError::TooManyAlternatives`]. V8 se
//!   planta en 64 MB, con un error parecido.
//! - Los paréntesis se pueden anidar hasta mil niveles, y las clases de la marca `v` hasta 250. Más allá, el patrón es «demasiado grande».
//! - `g`, `d` y el avance de `lastIndex` son cosa de quien llama, que es quien sabe cuándo repetir la búsqueda.

mod analysis;
mod ast;
mod compile;
mod error;
mod exec;
mod flags;
mod fold;
mod input;
mod parser;
mod program;

use std::ops::Range;
use std::sync::Arc;

pub use error::{MatchError, SyntaxError};
use exec::{Scratch, UNSET};
pub use flags::Flags;
pub use input::Text;
use program::Program;

/// Los nombres de los grupos, por orden de aparición, y los números de los que lo llevan.
type GroupNames = Arc<[(String, Vec<u32>)]>;

/// Una expresión regular compilada. Clonarla es barato.
#[derive(Clone, Debug)]
pub struct Regex {
    program: Arc<Program>,
    flags: Flags,
    group_count: u32,
    names: GroupNames,
}

impl Regex {
    /// Compila un patrón, sin las barras que lo rodean en el código.
    pub fn new(pattern: &[u16], flags: Flags) -> Result<Regex, SyntaxError> {
        let parsed = parser::parse(pattern, flags).map_err(|problem| SyntaxError::new(pattern, flags, problem))?;
        Ok(Regex {
            program: Arc::new(compile::compile(&parsed, flags.is_unicode())),
            flags,
            group_count: parsed.group_count,
            names: parsed.names.into(),
        })
    }

    /// Como [`Regex::new`], desde un texto de Rust.
    #[allow(clippy::should_implement_trait)]
    pub fn from_str(pattern: &str, flags: Flags) -> Result<Regex, SyntaxError> {
        Regex::new(&pattern.encode_utf16().collect::<Vec<_>>(), flags)
    }

    /// Las marcas con las que se compiló.
    pub fn flags(&self) -> Flags {
        self.flags
    }

    /// Cuántos grupos con captura tiene, sin contar la coincidencia entera.
    pub fn group_count(&self) -> usize {
        self.group_count as usize
    }

    /// Los nombres de los grupos, por orden de aparición y sin repetir: es el orden de las propiedades de `groups`.
    pub fn group_names(&self) -> impl Iterator<Item = &str> {
        self.names.iter().map(|(name, _)| name.as_str())
    }

    /// La primera coincidencia a partir de la posición `from`. Con la marca `y`, solo si empieza justo ahí.
    ///
    /// Para buscar muchas veces es mejor un [`Searcher`], que aprovecha la memoria y admite un máximo de pasos.
    pub fn find<T: Text>(&self, text: T, from: usize) -> Result<Option<Match>, MatchError> {
        Searcher::default().find(self, text, from)
    }
}

/// Quien ejecuta las búsquedas. Guarda la memoria de trabajo entre una y otra.
///
/// ```
/// use faro_regex::{Flags, MatchError, Regex, Searcher};
///
/// let slow = Regex::from_str("(a+)+$", Flags::default()).unwrap();
/// let text = "a".repeat(40) + "b";
/// assert_eq!(Searcher::with_step_limit(100_000).find(&slow, text.as_bytes(), 0), Err(MatchError::StepLimit));
/// ```
#[derive(Clone, Debug)]
pub struct Searcher {
    scratch: Scratch,
    step_limit: u64,
}

impl Default for Searcher {
    /// Sin máximo de pasos.
    fn default() -> Searcher {
        Searcher::with_step_limit(u64::MAX)
    }
}

impl Searcher {
    /// Con un máximo de pasos por búsqueda. Un paso es una instrucción o un carácter recorrido, y cuesta alrededor de un nanosegundo.
    pub fn with_step_limit(step_limit: u64) -> Searcher {
        Searcher { scratch: Scratch::default(), step_limit }
    }

    /// Como [`Regex::find`].
    pub fn find<T: Text>(&mut self, regex: &Regex, text: T, from: usize) -> Result<Option<Match>, MatchError> {
        let sticky = regex.flags.sticky;
        if !exec::find(&regex.program, text, from, sticky, self.step_limit, &mut self.scratch)? {
            return Ok(None);
        }
        let registers = &self.scratch.registers[..2 * (regex.group_count() + 1)];
        let groups = registers.as_chunks::<2>().0.iter().map(|pair| {
            let is_set = pair[0] != UNSET && pair[1] != UNSET;
            is_set.then(|| pair[0] as usize..pair[1] as usize)
        });
        Ok(Some(Match { groups: groups.collect(), names: regex.names.clone() }))
    }
}

/// Una coincidencia. Las posiciones son unidades UTF-16 (o bytes de Latin-1) del texto.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Match {
    groups: Box<[Option<Range<usize>>]>,
    names: GroupNames,
}

impl Match {
    /// Lo que abarca entera.
    pub fn range(&self) -> Range<usize> {
        self.groups[0].clone().expect("la coincidencia entera siempre está")
    }

    /// Lo que encontró el grupo de ese número, o `None` si no participó o no existe. El cero es la coincidencia entera.
    pub fn group(&self, number: usize) -> Option<Range<usize>> {
        self.groups.get(number)?.clone()
    }

    /// Todos los grupos, empezando por la coincidencia entera.
    pub fn groups(&self) -> &[Option<Range<usize>>] {
        &self.groups
    }

    /// Lo que encontró el grupo de ese nombre. Si lo llevan varios, el que haya participado.
    pub fn named(&self, name: &str) -> Option<Range<usize>> {
        let (_, numbers) = self.names.iter().find(|(known, _)| known == name)?;
        numbers.iter().find_map(|&number| self.group(number as usize))
    }
}
