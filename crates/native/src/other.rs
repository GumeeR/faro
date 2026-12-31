//! Donde no se sabe ejecutar código recién escrito.

/// Aquí no se puede crear ninguno.
#[derive(Debug)]
pub enum Space {}

#[allow(missing_docs)]
impl Space {
    pub const MAX_PART: usize = 4 << 10;

    /// Siempre `None`.
    pub fn new() -> Option<Space> {
        None
    }

    pub fn reserve(&mut self, _: usize) -> Option<usize> {
        match *self {}
    }

    pub fn add(&mut self, _: &[u32]) -> Option<usize> {
        match *self {}
    }

    pub fn redirect(&mut self, _: usize, _: usize) {
        match *self {}
    }

    /// No hay código al que llamar.
    ///
    /// # Safety
    ///
    /// Ninguna condición.
    pub unsafe fn enter(_: usize, _: usize, _: usize) -> u64 {
        unreachable!("no hay ningún programa")
    }

    pub fn size(&self) -> usize {
        match *self {}
    }
}
