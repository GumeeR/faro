//! Tablas de medidas generales: `head`, `hhea`, `OS/2`, `post` y `hmtx`.

use crate::bytes::{Bytes, Read};

/// `head`: lo que vale para toda la fuente.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Head {
    /// En cuántas unidades se divide el tamaño de la letra: 1000 o 2048 casi siempre.
    pub units_per_em: u16,
    /// Verdadero si `loca` usa 32 bits.
    pub long_loca: bool,
}

impl Head {
    pub fn parse(data: &[u8]) -> Option<Head> {
        // La norma admite de 16 a 16384 unidades; fuera de eso es basura y dividir por ella daría medidas absurdas.
        let units_per_em = data.u16_at(18).filter(|u| (16..=16384).contains(u))?;
        Some(Head { units_per_em, long_loca: data.i16_at(50)? != 0 })
    }
}

/// `hhea`: medidas verticales de una línea, según Apple.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Hhea {
    pub ascender: i16,
    /// Negativo hacia abajo.
    pub descender: i16,
    pub line_gap: i16,
    /// Cuántos glifos tienen avance propio en `hmtx`; los demás repiten el último.
    pub metric_count: u16,
}

impl Hhea {
    pub fn parse(data: &[u8]) -> Option<Hhea> {
        Some(Hhea {
            ascender: data.i16_at(4)?,
            descender: data.i16_at(6)?,
            line_gap: data.i16_at(8)?,
            metric_count: data.u16_at(34)?,
        })
    }
}

/// `OS/2`: medidas según Microsoft, y peso, anchura y estilo.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Os2 {
    /// De 1 a 1000, como `font-weight`.
    pub weight: u16,
    /// De 1 (ultracondensada) a 9 (ultraexpandida).
    pub width: u16,
    pub strikeout_size: i16,
    pub strikeout_position: i16,
    /// Aspecto general, según IBM: el byte alto dice si tiene remates, si es manuscrita…
    pub family_class: u16,
    /// Grosor según PANOSE, de 2 (finísima) a 11 (la más negra). Cero si no lo dice o no es una letra corriente.
    pub panose_weight: u8,
    /// Bit 0, cursiva; bit 9, oblicua. El bit 7 pide usar las medidas `typo`, pero en macOS nadie le hace caso.
    pub selection: u16,
    pub typo_ascender: i16,
    pub typo_descender: i16,
    pub typo_line_gap: i16,
    pub win_ascent: u16,
    pub win_descent: u16,
    /// Cero si la versión de la tabla no la trae.
    pub x_height: i16,
    pub cap_height: i16,
}

/// Las letras corrientes, en el primer número de PANOSE. Los demás significan otra cosa en las manuscritas y en las
/// decorativas.
const PANOSE_TEXT: u8 = 2;

impl Os2 {
    pub const ITALIC: u16 = 1;
    pub const OBLIQUE: u16 = 1 << 9;

    pub fn parse(data: &[u8]) -> Option<Os2> {
        let version = data.u16_at(0)?;
        // Las tablas más antiguas de Apple acaban antes de las medidas `typo`: lo que falte vale cero.
        let signed = |at| data.i16_at(at).unwrap_or(0);
        let height = |at| if version >= 2 { signed(at) } else { 0 };
        Some(Os2 {
            weight: data.u16_at(4)?,
            width: data.u16_at(6)?,
            strikeout_size: signed(26),
            strikeout_position: signed(28),
            family_class: data.u16_at(30).unwrap_or(0),
            panose_weight: data.u8_at(34).filter(|_| data.u8_at(32) == Some(PANOSE_TEXT)).unwrap_or(0),
            selection: data.u16_at(62).unwrap_or(0),
            typo_ascender: signed(68),
            typo_descender: signed(70),
            typo_line_gap: signed(72),
            win_ascent: data.u16_at(74).unwrap_or(0),
            win_descent: data.u16_at(76).unwrap_or(0),
            x_height: height(86),
            cap_height: height(88),
        })
    }
}

/// `post`: subrayado y anchura fija. Los nombres de los glifos no se leen: solo sirven a las impresoras.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Post {
    /// Borde superior del subrayado, negativo bajo la línea de base.
    pub underline_position: i16,
    pub underline_thickness: i16,
    /// Todas las letras ocupan lo mismo.
    pub is_fixed_pitch: bool,
}

impl Post {
    pub fn parse(data: &[u8]) -> Option<Post> {
        Some(Post {
            underline_position: data.i16_at(8)?,
            underline_thickness: data.i16_at(10)?,
            is_fixed_pitch: data.u32_at(12).is_some_and(|fixed| fixed != 0),
        })
    }
}

/// `hmtx`: avance y margen izquierdo de cada glifo.
pub(crate) struct HorizontalMetrics {
    data: Bytes,
    count: usize,
}

impl HorizontalMetrics {
    pub fn new(data: Bytes, metric_count: u16) -> HorizontalMetrics {
        let count = usize::from(metric_count).min(data.len() / 4);
        HorizontalMetrics { data, count }
    }

    /// Avance en unidades de la fuente.
    pub fn advance(&self, glyph: u16) -> u16 {
        // Las fuentes de ancho fijo guardan un solo avance, que vale para todos los glifos siguientes.
        let index = usize::from(glyph).min(self.count.saturating_sub(1));
        if self.count == 0 { 0 } else { self.data.u16_at(index * 4).unwrap_or(0) }
    }

    /// Margen izquierdo: la x del borde izquierdo del glifo cuando el lápiz está en cero.
    pub fn side_bearing(&self, glyph: u16) -> Option<i16> {
        let glyph = usize::from(glyph);
        match glyph.checked_sub(self.count) {
            None => self.data.i16_at(glyph * 4 + 2),
            Some(rest) => self.data.i16_at(self.count * 4 + rest * 2),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_ultimo_avance_se_repite() {
        // Dos métricas largas y dos márgenes sueltos.
        let data: Vec<u8> = [500i16, 10, 600, 20, 30, 40].iter().flat_map(|v| v.to_be_bytes()).collect();
        let m = HorizontalMetrics::new(Bytes::new(data), 2);
        assert_eq!([0, 1, 2, 3, 99].map(|g| m.advance(g)), [500, 600, 600, 600, 600]);
        assert_eq!([0, 1, 2, 3, 4].map(|g| m.side_bearing(g)), [Some(10), Some(20), Some(30), Some(40), None]);
        assert_eq!(HorizontalMetrics::new(Bytes::empty(), 9).advance(0), 0);
    }

    #[test]
    fn unidades_absurdas() {
        let mut head = vec![0; 54];
        assert!(Head::parse(&head).is_none(), "cero unidades por eme");
        head[18..20].copy_from_slice(&1000u16.to_be_bytes());
        assert_eq!(Head::parse(&head).unwrap().units_per_em, 1000);
        assert!(Head::parse(&head[..50]).is_none());
    }
}
