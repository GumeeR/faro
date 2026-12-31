//! El búfer de salida, que es a la vez la historia a la que apuntan las copias.

/// Lo que puede pasarse de largo una copia rápida.
pub(crate) const SLACK: usize = 32;

/// `buf[floor..pos]` es lo ya escrito y todavía al alcance; lo que hay desde `pos`, sitio libre.
#[derive(Default)]
pub(crate) struct Output {
    pub buf: Vec<u8>,
    pub pos: usize,
    /// Dónde empieza la historia válida: un miembro de gzip no puede copiar del anterior.
    pub floor: usize,
}

impl Output {
    pub fn room(&self) -> usize {
        self.buf.len() - self.pos
    }

    /// Bytes ya escritos a los que se puede apuntar.
    pub fn history(&self) -> usize {
        self.pos - self.floor
    }

    /// Escribe todo lo que quepa y dice cuánto ha sido.
    pub fn write(&mut self, data: &[u8]) -> usize {
        let n = data.len().min(self.room());
        self.buf[self.pos..self.pos + n].copy_from_slice(&data[..n]);
        self.pos += n;
        n
    }

    /// Repite lo escrito hace `distance` bytes, `len` bytes o los que quepan, y dice cuántos han sido. La distancia debe estar en la
    /// historia; puede ser menor que la longitud, y entonces el patrón se repite.
    #[inline]
    pub fn copy(&mut self, distance: usize, len: usize) -> usize {
        let len = len.min(self.room());
        if self.room() >= len + SLACK {
            copy_fast(&mut self.buf, self.pos, distance, len);
        } else {
            for i in self.pos..self.pos + len {
                self.buf[i] = self.buf[i - distance];
            }
        }
        self.pos += len;
        len
    }

    /// Descarta la historia más antigua que `window` bytes.
    pub fn slide(&mut self, window: usize) {
        let drop = self.pos.saturating_sub(window);
        self.buf.copy_within(drop..self.pos, 0);
        self.pos -= drop;
        self.floor = self.floor.saturating_sub(drop);
    }
}

/// Copia por bloques de 16 bytes. Puede escribir hasta [`SLACK`] bytes de más, que se pisan después.
#[inline(always)]
pub(crate) fn copy_fast(buf: &mut [u8], pos: usize, distance: usize, len: usize) {
    let end = pos + len;
    let (mut at, mut distance) = (pos, distance);
    if distance < 16 {
        if distance == 1 {
            let byte = buf[pos - 1];
            buf[pos..end].fill(byte);
            return;
        }
        // Se escribe el patrón a mano hasta que haya un múltiplo suyo de 16 bytes o más, y desde ahí ya no se solapa.
        let head = len.min(16);
        for i in pos..pos + head {
            buf[i] = buf[i - distance];
        }
        at += head;
        distance *= 16usize.div_ceil(distance);
        // Tras `head` bytes hay `head + distancia original` de patrón, siempre suficiente para el múltiplo elegido.
    }
    while at < end {
        buf.copy_within(at - distance..at - distance + 16, at);
        at += 16;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_copia_rapida_equivale_a_la_lenta() {
        for distance in 1..40 {
            for len in 0..80 {
                let mut fast: Vec<u8> = (0..200u32).map(|i| (i * 37 % 251) as u8).collect();
                let mut slow = fast.clone();
                copy_fast(&mut fast, 50, distance, len);
                for i in 50..50 + len {
                    slow[i] = slow[i - distance];
                }
                assert_eq!(fast[..50 + len], slow[..50 + len], "distancia {distance}, longitud {len}");
                assert_eq!(fast[50 + len + SLACK..], slow[50 + len + SLACK..]);
            }
        }
    }
}
