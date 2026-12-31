//! Color sRGB con transparencia.

/// Color sRGB (con su curva gamma) y alfa **sin premultiplicar**. Cada componente va de 0 a 1.
///
/// Se guarda en coma flotante y no en bytes porque CSS serializa el alfa tal como se escribió: `rgb(0 0 0 / .5)`
/// se lee de vuelta como `0.5`, y 128/255 daría `0.502`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color {
    /// Rojo.
    pub r: f32,
    /// Verde.
    pub g: f32,
    /// Azul.
    pub b: f32,
    /// Opacidad.
    pub a: f32,
}

impl Default for Color {
    /// Transparente.
    fn default() -> Self {
        Color::TRANSPARENT
    }
}

impl Color {
    /// Negro del todo transparente, el `transparent` de CSS.
    pub const TRANSPARENT: Color = Color::rgba(0.0, 0.0, 0.0, 0.0);
    /// Negro opaco.
    pub const BLACK: Color = Color::rgb(0.0, 0.0, 0.0);
    /// Blanco opaco.
    pub const WHITE: Color = Color::rgb(1.0, 1.0, 1.0);

    /// Color opaco.
    pub const fn rgb(r: f32, g: f32, b: f32) -> Color {
        Color { r, g, b, a: 1.0 }
    }

    /// Color con opacidad.
    pub const fn rgba(r: f32, g: f32, b: f32, a: f32) -> Color {
        Color { r, g, b, a }
    }

    /// A partir de bytes.
    pub const fn from_rgba8(r: u8, g: u8, b: u8, a: u8) -> Color {
        Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a: a as f32 / 255.0 }
    }

    /// A partir de `0xRRGGBB`.
    pub const fn from_hex(rgb: u32) -> Color {
        Color::from_rgba8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, 255)
    }

    /// En bytes, redondeando. Lo que se sale del intervalo se recorta.
    pub fn to_rgba8(self) -> [u8; 4] {
        [self.r, self.g, self.b, self.a].map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8)
    }

    /// En bytes con el color ya multiplicado por el alfa, como lo guardan las superficies de dibujo.
    pub fn to_premultiplied8(self) -> [u8; 4] {
        let a = self.a.clamp(0.0, 1.0);
        let c = |v: f32| (v.clamp(0.0, 1.0) * a * 255.0 + 0.5) as u8;
        [c(self.r), c(self.g), c(self.b), (a * 255.0 + 0.5) as u8]
    }

    /// El mismo color con otra opacidad.
    pub const fn with_alpha(self, a: f32) -> Color {
        Color { a, ..self }
    }

    /// El mismo color con la opacidad multiplicada.
    pub fn fade(self, factor: f32) -> Color {
        Color { a: self.a * factor, ..self }
    }

    /// Verdadero si no se ve.
    pub fn is_transparent(self) -> bool {
        self.a <= 0.0
    }

    /// Verdadero si tapa del todo lo que hay debajo.
    pub fn is_opaque(self) -> bool {
        self.a >= 1.0
    }

    /// Interpola con el color premultiplicado, como piden los degradados y las transiciones de CSS: de otro modo, ir
    /// de rojo a `transparent` pasaría por un rojo sucio.
    pub fn lerp(self, o: Color, t: f32) -> Color {
        let mix = |x: f32, y: f32| x + (y - x) * t;
        let a = mix(self.a, o.a);
        if a <= 0.0 {
            return Color::TRANSPARENT;
        }
        let c = |x: f32, y: f32| mix(x * self.a, y * o.a) / a;
        Color { r: c(self.r, o.r), g: c(self.g, o.g), b: c(self.b, o.b), a }
    }

    /// Luminancia relativa, de 0 (negro) a 1 (blanco).
    pub fn luminance(self) -> f32 {
        let linear = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        0.2126 * linear(self.r) + 0.7152 * linear(self.g) + 0.0722 * linear(self.b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn los_bytes_van_y_vuelven() {
        for v in 0..=255 {
            assert_eq!(Color::from_rgba8(v, 255 - v, v, v).to_rgba8(), [v, 255 - v, v, v]);
        }
        assert_eq!(Color::from_hex(0x12_34_56).to_rgba8(), [0x12, 0x34, 0x56, 255]);
        assert_eq!(Color::rgba(2.0, -1.0, f32::NAN, 1.0).to_rgba8(), [255, 0, 0, 255]);
    }

    #[test]
    fn interpolar_hacia_transparente_no_ensucia_el_color() {
        let half = Color::rgb(1.0, 0.0, 0.0).lerp(Color::TRANSPARENT, 0.5);
        assert_eq!(half, Color::rgba(1.0, 0.0, 0.0, 0.5));
    }
}
