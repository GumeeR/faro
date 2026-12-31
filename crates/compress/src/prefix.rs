//! Tablas para decodificar códigos de prefijo canónicos: los de Huffman de DEFLATE, de Brotli y de WebP sin pérdidas.
//!
//! La tabla principal se indexa con los primeros `root` bits del código. Los códigos más largos, que son raros, siguen en una tabla
//! secundaria: así las tablas caben en la caché y casi todos los símbolos se decodifican con una sola lectura.
//!
//! Una entrada ocupa 32 bits. Los ocho más bajos dicen cuántos bits se gastan: los del código, que se suman aquí, y los que añada cada
//! formato. El resto lo decide el formato, salvo que [`SUBTABLE`] marca un enlace: el desplazamiento en los 16 bits altos y, en los bajos, cuántos bits indexan la tabla secundaria.

/// La entrada enlaza con una tabla secundaria.
pub const SUBTABLE: u32 = 1 << 15;
/// Ningún código válido empieza así.
pub const INVALID: u32 = 1 << 14;

/// Longitud máxima de un código en los tres formatos.
pub const MAX_BITS: usize = 15;

/// Símbolos que puede tener un alfabeto. El mayor es el de WebP sin pérdidas: 256 verdes, 24 longitudes y 2048 colores recientes.
pub const MAX_SYMBOLS: usize = 256 + 24 + 2048;

/// Cómo de lleno está el espacio de códigos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fill {
    /// Justo lleno, como manda la norma.
    Complete,
    /// Sobran códigos; el número es la longitud del más largo que hay (0 si no hay ninguno).
    Incomplete(usize),
    /// Hay más códigos de los que caben: no se puede construir la tabla.
    Over,
}

/// Construye en `table`, a partir de su posición `base`, la tabla de unas longitudes. `entry` da la parte propia de cada símbolo y recibe
/// también la longitud de su código. Caben [`MAX_SYMBOLS`] símbolos con código; con más, entra en pánico. Si el espacio de códigos no está lleno, los huecos quedan como [`INVALID`]; si se desborda, la tabla no
/// sirve.
///
/// ```
/// use faro_compress::prefix::{Fill, build};
///
/// // Tres símbolos, con los códigos 0, 10 y 11.
/// let mut table = Vec::new();
/// assert_eq!(build(&mut table, &[1, 2, 2], 4, |symbol, _| (symbol as u32) << 16), Fill::Complete);
/// // Los bits llegan de menor a mayor peso: «10» es el índice 0b01. Gasta dos bits y es el símbolo 1.
/// assert_eq!(table[0b01], 1 << 16 | 2);
/// ```
pub fn build(table: &mut Vec<u32>, lengths: &[u8], root: u32, entry: impl Fn(usize, u32) -> u32) -> Fill {
    let base = table.len();
    table.resize(base + (1 << root), INVALID);

    let mut count = [0u32; MAX_BITS + 1];
    for &l in lengths {
        count[usize::from(l)] += 1;
    }
    count[0] = 0;
    let mut left = 1i32;
    for &n in &count[1..] {
        left = (left << 1) - n as i32;
        if left < 0 {
            return Fill::Over;
        }
    }

    // Los símbolos en el orden de sus códigos: por longitud y, dentro de cada una, por número.
    let mut offsets = [0u32; MAX_BITS + 2];
    for l in 1..=MAX_BITS {
        offsets[l + 1] = offsets[l] + count[l];
    }
    let total = offsets[MAX_BITS + 1] as usize;
    let mut sorted = [0u16; MAX_SYMBOLS];
    for (symbol, &l) in lengths.iter().enumerate() {
        if l != 0 {
            sorted[offsets[usize::from(l)] as usize] = symbol as u16;
            offsets[usize::from(l)] += 1;
        }
    }

    let (mut code, mut previous, mut sub_base) = (0u32, 0u32, 0usize);
    let mut prefix = u32::MAX;
    let mut remaining = count;
    for &symbol in &sorted[..total] {
        let len = u32::from(lengths[usize::from(symbol)]);
        code <<= len - previous;
        previous = len;
        remaining[len as usize] -= 1;
        let value = entry(usize::from(symbol), len) + len;
        // El primer bit que llega es el de más peso del código, así que el índice va al revés.
        let reversed = code.reverse_bits() >> (32 - len);
        if len <= root {
            for slot in table[base..base + (1 << root)][reversed as usize..].iter_mut().step_by(1 << len) {
                *slot = value;
            }
        } else {
            let head = reversed & ((1 << root) - 1);
            if head != prefix {
                // Primera vez con este principio: la tabla secundaria crece hasta que quepan los códigos que lo comparten, que son los
                // siguientes en orden.
                prefix = head;
                let mut sub_bits = len - root;
                let mut free = (1i32 << sub_bits) - 1 - remaining[len as usize] as i32;
                while free > 0 && (sub_bits + root) < MAX_BITS as u32 {
                    sub_bits += 1;
                    free = (free << 1) - remaining[(sub_bits + root) as usize] as i32;
                }
                sub_base = table.len();
                table.resize(sub_base + (1 << sub_bits), INVALID);
                table[base + head as usize] = ((sub_base - base) as u32) << 16 | SUBTABLE | sub_bits;
            }
            for slot in table[sub_base..][(reversed >> root) as usize..].iter_mut().step_by(1 << (len - root)) {
                *slot = value;
            }
        }
        code += 1;
    }
    let longest = count.iter().rposition(|&n| n != 0).unwrap_or(0);
    if left == 0 { Fill::Complete } else { Fill::Incomplete(longest) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Decodifica como lo hacen los descompresores.
    fn decode(table: &[u32], root: u32, bits: u32) -> u32 {
        let mut e = table[(bits & ((1 << root) - 1)) as usize];
        if e & SUBTABLE != 0 {
            e = table[(e >> 16) as usize + ((bits >> root) & ((1 << (e & 15)) - 1)) as usize];
        }
        e
    }

    #[test]
    fn el_alfabeto_mas_grande() {
        // 1768 códigos de once bits y 560 de doce llenan justo el espacio.
        let mut lengths = vec![11; 1768];
        lengths.resize(MAX_SYMBOLS, 12);
        let mut table = Vec::new();
        assert_eq!(build(&mut table, &lengths, 8, |s, _| (s as u32) << 16), Fill::Complete);
        assert_eq!(decode(&table, 8, 0) >> 16, 0);
        assert_eq!(decode(&table, 8, u32::MAX) >> 16, MAX_SYMBOLS as u32 - 1);
    }

    #[test]
    fn codigos_cortos_y_largos() {
        // Un código de cada longitud del 1 al 14 y dos de 15: el árbol más desequilibrado que hay.
        let lengths: Vec<u8> = (1..=15).chain([15]).collect();
        for root in [6, 8, 11] {
            let mut table = Vec::new();
            assert_eq!(build(&mut table, &lengths, root, |s, _| (s as u32) << 16), Fill::Complete);
            for s in 0..16u32 {
                // `s` unos y un cero (el último son quince unos).
                let e = decode(&table, root, (1 << s.min(15)) - 1);
                assert_eq!((e >> 16, e & 255), (s, (s + 1).min(15)), "raíz {root}");
            }
        }
    }

    #[test]
    fn espacio_incompleto_o_desbordado() {
        let mut t = Vec::new();
        assert_eq!(build(&mut t, &[1, 1, 1], 8, |_, _| 0), Fill::Over);
        t.clear();
        assert_eq!(build(&mut t, &[0, 1, 0], 8, |_, _| 0), Fill::Incomplete(1));
        assert_eq!((t[0], t[1]), (1, INVALID));
        t.clear();
        assert_eq!(build(&mut t, &[0; 30], 8, |_, _| 0), Fill::Incomplete(0));
        assert!(t.iter().all(|&e| e == INVALID));
    }
}
