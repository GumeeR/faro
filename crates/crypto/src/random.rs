use std::fs::File;
use std::io::{self, Read};

/// De dónde salen los bytes imprevisibles: claves efímeras y números de un solo uso.
///
/// Es un parámetro, y no una función global, para que las pruebas puedan repetir una conversación byte por byte.
pub trait Random {
    /// Llena `out` de bytes que nadie más puede adivinar.
    fn fill(&mut self, out: &mut [u8]) -> io::Result<()>;
}

/// El generador del sistema operativo, `/dev/urandom`.
///
/// En macOS y en Linux es un generador criptográfico que el núcleo alimenta con ruido del hardware. Se lee como un archivo porque
/// llamar a `getentropy` exigiría `unsafe`.
#[derive(Debug)]
pub struct SystemRandom(File);

impl SystemRandom {
    /// Abre el generador. Falla si el sistema no lo tiene, y entonces no hay alternativa segura.
    pub fn new() -> io::Result<SystemRandom> {
        File::open("/dev/urandom").map(SystemRandom)
    }
}

impl Random for SystemRandom {
    fn fill(&mut self, out: &mut [u8]) -> io::Result<()> {
        self.0.read_exact(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_azar_del_sistema_no_se_repite() {
        let mut random = SystemRandom::new().unwrap();
        let (mut a, mut b) = ([0; 32], [0; 32]);
        random.fill(&mut a).unwrap();
        random.fill(&mut b).unwrap();
        assert_ne!(a, b);
        assert_ne!(a, [0; 32]);
    }
}
