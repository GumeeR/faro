//! Modos de mezcla: los de CSS y los operadores de Porter-Duff de canvas.
//!
//! Se mezcla en sRGB tal como viene, sin pasar a luz lineal, porque así lo hacen todos los navegadores y las páginas están
//! diseñadas contando con ello.

use crate::pixel::{CLEAR, Pixel, div255};

/// Cómo se combina lo que se dibuja (la fuente) con lo que ya había (el fondo).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum BlendMode {
    /// La fuente encima del fondo: `normal` en CSS, `source-over` en canvas.
    #[default]
    SourceOver,
    /// El fondo encima de la fuente.
    DestinationOver,
    /// La fuente, solo donde hay fondo.
    SourceIn,
    /// El fondo, solo donde hay fuente. Con una capa, sirve de máscara.
    DestinationIn,
    /// La fuente, solo donde no hay fondo.
    SourceOut,
    /// El fondo, solo donde no hay fuente: una goma de borrar.
    DestinationOut,
    /// La fuente encima del fondo, pero sin salirse de él.
    SourceAtop,
    /// El fondo encima de la fuente, sin salirse de ella.
    DestinationAtop,
    /// Cada uno donde no está el otro.
    Xor,
    /// Suma: `lighter` en canvas, `plus-lighter` en CSS.
    Plus,
    /// La fuente sustituye al fondo, también donde es transparente: `copy` en canvas.
    Copy,
    /// Borra.
    Clear,
    /// Producto: oscurece.
    Multiply,
    /// Producto de los complementarios: aclara.
    Screen,
    /// `Multiply` donde el fondo es oscuro y `Screen` donde es claro.
    Overlay,
    /// El menor de los dos en cada canal.
    Darken,
    /// El mayor de los dos en cada canal.
    Lighten,
    /// Aclara el fondo según la fuente.
    ColorDodge,
    /// Oscurece el fondo según la fuente.
    ColorBurn,
    /// `Multiply` donde la fuente es oscura y `Screen` donde es clara.
    HardLight,
    /// Como `HardLight`, más suave.
    SoftLight,
    /// La distancia entre los dos.
    Difference,
    /// Como `Difference`, con menos contraste.
    Exclusion,
    /// El tono de la fuente con la saturación y la luminosidad del fondo.
    Hue,
    /// La saturación de la fuente con el tono y la luminosidad del fondo.
    Saturation,
    /// El tono y la saturación de la fuente con la luminosidad del fondo.
    Color,
    /// La luminosidad de la fuente con el tono y la saturación del fondo.
    Luminosity,
}

/// Todos los modos con su nombre en canvas, que en los de color es el mismo de CSS.
const NAMES: [(&str, BlendMode); 27] = [
    ("source-over", BlendMode::SourceOver),
    ("destination-over", BlendMode::DestinationOver),
    ("source-in", BlendMode::SourceIn),
    ("destination-in", BlendMode::DestinationIn),
    ("source-out", BlendMode::SourceOut),
    ("destination-out", BlendMode::DestinationOut),
    ("source-atop", BlendMode::SourceAtop),
    ("destination-atop", BlendMode::DestinationAtop),
    ("xor", BlendMode::Xor),
    ("lighter", BlendMode::Plus),
    ("copy", BlendMode::Copy),
    ("clear", BlendMode::Clear),
    ("multiply", BlendMode::Multiply),
    ("screen", BlendMode::Screen),
    ("overlay", BlendMode::Overlay),
    ("darken", BlendMode::Darken),
    ("lighten", BlendMode::Lighten),
    ("color-dodge", BlendMode::ColorDodge),
    ("color-burn", BlendMode::ColorBurn),
    ("hard-light", BlendMode::HardLight),
    ("soft-light", BlendMode::SoftLight),
    ("difference", BlendMode::Difference),
    ("exclusion", BlendMode::Exclusion),
    ("hue", BlendMode::Hue),
    ("saturation", BlendMode::Saturation),
    ("color", BlendMode::Color),
    ("luminosity", BlendMode::Luminosity),
];

impl BlendMode {
    /// El modo de un `globalCompositeOperation` de canvas. También entiende los nombres que solo existen en CSS:
    /// `normal` y `plus-lighter`.
    ///
    /// ```
    /// use faro_gfx::BlendMode;
    /// assert_eq!(BlendMode::from_name("lighter"), Some(BlendMode::Plus));
    /// assert_eq!(BlendMode::from_name("Multiply"), None, "canvas distingue mayúsculas");
    /// ```
    pub fn from_name(name: &str) -> Option<BlendMode> {
        match name {
            "normal" => Some(BlendMode::SourceOver),
            "plus-lighter" => Some(BlendMode::Plus),
            _ => NAMES.iter().find(|(n, _)| *n == name).map(|&(_, mode)| mode),
        }
    }

    /// Nombre en canvas.
    pub fn name(self) -> &'static str {
        NAMES.iter().find(|(_, mode)| *mode == self).expect("NAMES tiene todos los modos").0
    }

    /// Verdadero si una fuente transparente cambia el fondo. Esos operadores actúan sobre todo el recorte y no solo sobre
    /// la figura: con `source-in`, lo que la figura no tapa se borra.
    pub(crate) fn is_unbounded(self) -> bool {
        use BlendMode::*;
        matches!(self, SourceIn | DestinationIn | SourceOut | DestinationAtop | Copy | Clear)
    }

    /// Mezcla una fila de píxeles.
    pub(crate) fn blend(self, dst: &mut [Pixel], src: &[Pixel]) {
        use BlendMode::*;
        match self {
            SourceOver => porter_duff(dst, src, |_, _| 255, |sa, _| 255 - sa),
            DestinationOver => porter_duff(dst, src, |_, da| 255 - da, |_, _| 255),
            SourceIn => porter_duff(dst, src, |_, da| da, |_, _| 0),
            DestinationIn => porter_duff(dst, src, |_, _| 0, |sa, _| sa),
            SourceOut => porter_duff(dst, src, |_, da| 255 - da, |_, _| 0),
            DestinationOut => porter_duff(dst, src, |_, _| 0, |sa, _| 255 - sa),
            SourceAtop => porter_duff(dst, src, |_, da| da, |sa, _| 255 - sa),
            DestinationAtop => porter_duff(dst, src, |_, da| 255 - da, |sa, _| sa),
            Xor => porter_duff(dst, src, |_, da| 255 - da, |sa, _| 255 - sa),
            Plus => {
                for (d, s) in dst.as_flattened_mut().iter_mut().zip(src.as_flattened()) {
                    *d = d.saturating_add(*s);
                }
            }
            Copy => dst.copy_from_slice(src),
            Clear => dst.fill(CLEAR),
            Multiply => separable(dst, src, |s, d, _, _| s * d),
            Screen => separable(dst, src, |s, d, sa, da| s * da + d * sa - s * d),
            Overlay => separable(dst, src, |s, d, sa, da| hard_light(d, s, da, sa)),
            Darken => separable(dst, src, |s, d, sa, da| (s * da).min(d * sa)),
            Lighten => separable(dst, src, |s, d, sa, da| (s * da).max(d * sa)),
            ColorDodge => separable(dst, src, color_dodge),
            ColorBurn => separable(dst, src, color_burn),
            HardLight => separable(dst, src, hard_light),
            SoftLight => separable(dst, src, soft_light),
            Difference => separable(dst, src, |s, d, sa, da| (s * da - d * sa).abs()),
            Exclusion => separable(dst, src, |s, d, sa, da| s * da + d * sa - 2.0 * s * d),
            Hue => whole(dst, src, |s, d| set_luminosity(set_saturation(s, saturation(d)), luminosity(d))),
            Saturation => whole(dst, src, |s, d| set_luminosity(set_saturation(d, saturation(s)), luminosity(d))),
            Color => whole(dst, src, |s, d| set_luminosity(s, luminosity(d))),
            Luminosity => whole(dst, src, |s, d| set_luminosity(d, luminosity(s))),
        }
    }
}

/// `fuente · fa(αs, αd) + fondo · fb(αs, αd)`, con los factores en 255 partes.
///
/// La suma no pasa de 255² porque en todos los operadores uno de los factores crece cuando el otro mengua. Eso, si el color
/// no pasa del alfa: a un píxel mal formado se le recorta.
#[inline(always)]
fn porter_duff(dst: &mut [Pixel], src: &[Pixel], fa: impl Fn(u16, u16) -> u16, fb: impl Fn(u16, u16) -> u16) {
    for (d, s) in dst.iter_mut().zip(src) {
        let (sa, da) = (u16::from(s[3]), u16::from(d[3]));
        let (fa, fb) = (fa(sa, da), fb(sa, da));
        for c in 0..4 {
            d[c] = div255((u16::from(s[c]) * fa).saturating_add(u16::from(d[c]) * fb).min(255 * 255));
        }
    }
}

/// Modos que tratan cada canal por su cuenta. `mix` recibe fuente, fondo y sus alfas, todo entre 0 y 1 y premultiplicado, y
/// devuelve `αs·αd·B(Cd, Cs)`, siendo `B` la función de la norma (Compositing and Blending 1 §10.1).
#[inline(always)]
fn separable(dst: &mut [Pixel], src: &[Pixel], mix: impl Fn(f32, f32, f32, f32) -> f32) {
    for (d, s) in dst.iter_mut().zip(src) {
        let (sa, da) = (unit(s[3]), unit(d[3]));
        for c in 0..3 {
            let (sc, dc) = (unit(s[c]), unit(d[c]));
            d[c] = byte(sc * (1.0 - da) + dc * (1.0 - sa) + mix(sc, dc, sa, da));
        }
        d[3] = byte(sa + da - sa * da);
    }
}

/// Modos que miran los tres canales juntos. `mix` es la `B` de la norma, sobre colores sin premultiplicar.
#[inline(always)]
fn whole(dst: &mut [Pixel], src: &[Pixel], mix: impl Fn([f32; 3], [f32; 3]) -> [f32; 3]) {
    for (d, s) in dst.iter_mut().zip(src) {
        let (sa, da) = (unit(s[3]), unit(d[3]));
        let straight = |p: &Pixel| [0, 1, 2].map(|c| f32::from(p[c]) / f32::from(p[3].max(1)));
        let mixed = mix(straight(s), straight(d));
        for c in 0..3 {
            d[c] = byte(unit(s[c]) * (1.0 - da) + unit(d[c]) * (1.0 - sa) + sa * da * mixed[c]);
        }
        d[3] = byte(sa + da - sa * da);
    }
}

#[inline(always)]
fn unit(v: u8) -> f32 {
    f32::from(v) * (1.0 / 255.0)
}

#[inline(always)]
fn byte(v: f32) -> u8 {
    (v * 255.0 + 0.5) as u8
}

#[inline(always)]
fn hard_light(s: f32, d: f32, sa: f32, da: f32) -> f32 {
    if 2.0 * s <= sa { 2.0 * s * d } else { sa * da - 2.0 * (da - d) * (sa - s) }
}

#[inline(always)]
fn color_dodge(s: f32, d: f32, sa: f32, da: f32) -> f32 {
    if d <= 0.0 {
        0.0
    } else if s >= sa {
        sa * da
    } else {
        sa * da.min(d * sa / (sa - s))
    }
}

#[inline(always)]
fn color_burn(s: f32, d: f32, sa: f32, da: f32) -> f32 {
    if d >= da {
        sa * da
    } else if s <= 0.0 {
        0.0
    } else {
        sa * (da - da.min((da - d) * sa / s))
    }
}

#[inline(always)]
fn soft_light(s: f32, d: f32, sa: f32, da: f32) -> f32 {
    let base = if da > 0.0 { d / da } else { 0.0 };
    // `2·Cs − 1` multiplicado por el alfa.
    let k = 2.0 * s - sa;
    let shift = if k <= 0.0 {
        base * (1.0 - base)
    } else if base <= 0.25 {
        ((16.0 * base - 12.0) * base + 3.0) * base
    } else {
        base.sqrt() - base
    };
    da * (sa * base + k * shift)
}

fn luminosity([r, g, b]: [f32; 3]) -> f32 {
    0.3 * r + 0.59 * g + 0.11 * b
}

fn saturation([r, g, b]: [f32; 3]) -> f32 {
    r.max(g).max(b) - r.min(g).min(b)
}

fn set_saturation(color: [f32; 3], to: f32) -> [f32; 3] {
    let low = color[0].min(color[1]).min(color[2]);
    let range = saturation(color);
    if range > 0.0 { color.map(|v| (v - low) * to / range) } else { [0.0; 3] }
}

fn set_luminosity(color: [f32; 3], to: f32) -> [f32; 3] {
    let shift = to - luminosity(color);
    let color = color.map(|v| v + shift);
    // Lo que se sale del intervalo se acerca al gris de la misma luminosidad, para no cambiar el tono.
    let (low, high) = (color[0].min(color[1]).min(color[2]), color[0].max(color[1]).max(color[2]));
    let color = if low < 0.0 { color.map(|v| to + (v - to) * to / (to - low)) } else { color };
    if high > 1.0 { color.map(|v| to + (v - to) * (1.0 - to) / (high - to)) } else { color }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pixel::premultiply;
    use faro_base::Rng;

    fn pixel(rng: &mut Rng) -> Pixel {
        // Los extremos son los que rompen las fórmulas con divisiones.
        let mut v = || match rng.below(6) {
            0 => 0,
            1 => 255,
            _ => rng.below(256) as u8,
        };
        premultiply([v(), v(), v(), v()])
    }

    /// Las `B(Cb, Cs)` de Compositing and Blending 1 §10.1 y §10.2, tal como están escritas: sobre colores sin premultiplicar.
    fn spec(mode: BlendMode, b: [f64; 3], s: [f64; 3]) -> [f64; 3] {
        use BlendMode::*;
        let each = |f: &dyn Fn(f64, f64) -> f64| [0, 1, 2].map(|c| f(b[c], s[c]));
        let screen = |b: f64, s: f64| b + s - b * s;
        let hard = move |b: f64, s: f64| if s <= 0.5 { b * 2.0 * s } else { screen(b, 2.0 * s - 1.0) };
        let lum = |c: [f64; 3]| 0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2];
        let (min, max) = (|c: [f64; 3]| c[0].min(c[1]).min(c[2]), |c: [f64; 3]| c[0].max(c[1]).max(c[2]));
        let clip = |mut c: [f64; 3]| {
            let (l, n, x) = (lum(c), min(c), max(c));
            if n < 0.0 {
                c = c.map(|v| l + (v - l) * l / (l - n));
            }
            if x > 1.0 {
                c = c.map(|v| l + (v - l) * (1.0 - l) / (x - l));
            }
            c
        };
        let set_lum = |c: [f64; 3], l: f64| clip(c.map(|v| v + l - lum(c)));
        let sat = |c: [f64; 3]| max(c) - min(c);
        let set_sat = |c: [f64; 3], s: f64| c.map(|v| if sat(c) > 0.0 { (v - min(c)) * s / sat(c) } else { 0.0 });
        match mode {
            Multiply => each(&|b, s| b * s),
            Screen => each(&screen),
            Overlay => each(&|b, s| hard(s, b)),
            Darken => each(&f64::min),
            Lighten => each(&f64::max),
            ColorDodge => each(&|b, s| {
                if b == 0.0 {
                    0.0
                } else if s >= 1.0 {
                    1.0
                } else {
                    (b / (1.0 - s)).min(1.0)
                }
            }),
            ColorBurn => each(&|b, s| {
                if b >= 1.0 {
                    1.0
                } else if s <= 0.0 {
                    0.0
                } else {
                    1.0 - ((1.0 - b) / s).min(1.0)
                }
            }),
            HardLight => each(&hard),
            SoftLight => each(&|b, s| {
                let d = if b <= 0.25 { ((16.0 * b - 12.0) * b + 4.0) * b } else { b.sqrt() };
                if s <= 0.5 { b - (1.0 - 2.0 * s) * b * (1.0 - b) } else { b + (2.0 * s - 1.0) * (d - b) }
            }),
            Difference => each(&|b, s| (b - s).abs()),
            Exclusion => each(&|b, s| b + s - 2.0 * b * s),
            Hue => set_lum(set_sat(s, sat(b)), lum(b)),
            Saturation => set_lum(set_sat(b, sat(s)), lum(b)),
            Color => set_lum(s, lum(b)),
            Luminosity => set_lum(b, lum(s)),
            _ => unreachable!("los demás son de Porter-Duff"),
        }
    }

    /// Las fracciones de la fuente y del fondo de los operadores de Porter-Duff (§9.1).
    fn fractions(mode: BlendMode, a: f64, b: f64) -> Option<(f64, f64)> {
        use BlendMode::*;
        Some(match mode {
            Clear => (0.0, 0.0),
            Copy => (1.0, 0.0),
            SourceOver => (1.0, 1.0 - a),
            DestinationOver => (1.0 - b, 1.0),
            SourceIn => (b, 0.0),
            DestinationIn => (0.0, a),
            SourceOut => (1.0 - b, 0.0),
            DestinationOut => (0.0, 1.0 - a),
            SourceAtop => (b, 1.0 - a),
            DestinationAtop => (1.0 - b, a),
            Xor => (1.0 - b, 1.0 - a),
            Plus => (1.0, 1.0),
            _ => return None,
        })
    }

    #[test]
    fn cada_modo_es_la_formula_de_la_norma() {
        let mut rng = Rng::new(1);
        for (name, mode) in NAMES {
            for _ in 0..3000 {
                let (source, below) = (pixel(&mut rng), pixel(&mut rng));
                let mut got = [below];
                mode.blend(&mut got, &[source]);
                let [s, b] = [source, below].map(|p| p.map(|v| f64::from(v) / 255.0));
                let mut exact = [0.0; 4];
                if let Some((fa, fb)) = fractions(mode, s[3], b[3]) {
                    exact = std::array::from_fn(|c| (s[c] * fa + b[c] * fb).min(1.0));
                } else {
                    let straight = |p: [f64; 4]| [0, 1, 2].map(|c| if p[3] > 0.0 { p[c] / p[3] } else { 0.0 });
                    let mixed = spec(mode, straight(b), straight(s));
                    for c in 0..3 {
                        exact[c] = s[c] * (1.0 - b[3]) + b[c] * (1.0 - s[3]) + s[3] * b[3] * mixed[c];
                    }
                    exact[3] = s[3] + b[3] - s[3] * b[3];
                }
                for c in 0..4 {
                    let off = (f64::from(got[0][c]) - exact[c] * 255.0).abs();
                    assert!(off <= 0.51, "{name}: {source:?} sobre {below:?} da {:?} y no {exact:?}", got[0]);
                }
            }
        }
    }

    #[test]
    fn los_nombres_van_y_vuelven() {
        for (name, mode) in NAMES {
            assert_eq!((BlendMode::from_name(name), mode.name()), (Some(mode), name));
        }
    }

    #[test]
    fn un_pixel_con_mas_color_que_alfa_no_desborda() {
        let wrong = [[255, 255, 255, 0], [255, 200, 9, 100], [255; 4], [0; 4]];
        for (_, mode) in NAMES {
            for source in wrong {
                mode.blend(&mut wrong.clone(), &[source; 4]);
            }
        }
    }
}
