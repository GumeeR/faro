//! Espacios de color y conversiones entre ellos (CSS Color 4 §10).
//!
//! Todo pasa por XYZ con blanco D65, salvo los pares que son dos formas de escribir lo mismo (rgb y hsl, lab y lch), que se
//! convierten entre sí directamente para no perder cifras.

/// Espacio en el que están los componentes de un color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorSpace {
    /// sRGB escrito a la antigua: `rgb()`, `#rrggbb` o un nombre. Componentes de 0 a 1.
    Rgb,
    /// Tono en grados, saturación y luminosidad de 0 a 100.
    Hsl,
    /// Tono en grados, blancura y negrura de 0 a 100.
    Hwb,
    /// CIE Lab con blanco D50.
    Lab,
    /// CIE Lab en coordenadas polares.
    Lch,
    /// Oklab.
    Oklab,
    /// Oklab en coordenadas polares.
    Oklch,
    /// `color(srgb …)`.
    Srgb,
    /// sRGB sin curva gamma.
    SrgbLinear,
    /// Display P3.
    DisplayP3,
    /// Display P3 sin curva gamma.
    DisplayP3Linear,
    /// Adobe RGB (1998).
    A98Rgb,
    /// ProPhoto RGB, con blanco D50.
    ProphotoRgb,
    /// ITU-R BT.2020.
    Rec2020,
    /// CIE XYZ con blanco D50.
    XyzD50,
    /// CIE XYZ con blanco D65.
    XyzD65,
}

/// Papel de un componente. Al convertir, un componente que falta sigue faltando si el destino tiene uno del mismo papel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Role {
    Red,
    Green,
    Blue,
    Lightness,
    Colorfulness,
    Hue,
    OpponentA,
    OpponentB,
    Other,
}

impl ColorSpace {
    /// El espacio de `color()` o de `in …` que se llama así.
    pub(crate) fn from_name(name: &str) -> Option<ColorSpace> {
        [
            ("srgb", ColorSpace::Srgb),
            ("srgb-linear", ColorSpace::SrgbLinear),
            ("display-p3", ColorSpace::DisplayP3),
            ("display-p3-linear", ColorSpace::DisplayP3Linear),
            ("a98-rgb", ColorSpace::A98Rgb),
            ("prophoto-rgb", ColorSpace::ProphotoRgb),
            ("rec2020", ColorSpace::Rec2020),
            ("xyz", ColorSpace::XyzD65),
            ("xyz-d50", ColorSpace::XyzD50),
            ("xyz-d65", ColorSpace::XyzD65),
            ("lab", ColorSpace::Lab),
            ("lch", ColorSpace::Lch),
            ("oklab", ColorSpace::Oklab),
            ("oklch", ColorSpace::Oklch),
            ("hsl", ColorSpace::Hsl),
            ("hwb", ColorSpace::Hwb),
        ]
        .into_iter()
        .find_map(|(text, space)| name.eq_ignore_ascii_case(text).then_some(space))
    }

    /// Cómo se llama en `color()` y en `in …`.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            ColorSpace::Rgb => "rgb",
            ColorSpace::Srgb => "srgb",
            ColorSpace::SrgbLinear => "srgb-linear",
            ColorSpace::DisplayP3 => "display-p3",
            ColorSpace::DisplayP3Linear => "display-p3-linear",
            ColorSpace::A98Rgb => "a98-rgb",
            ColorSpace::ProphotoRgb => "prophoto-rgb",
            ColorSpace::Rec2020 => "rec2020",
            ColorSpace::XyzD50 => "xyz-d50",
            ColorSpace::XyzD65 => "xyz-d65",
            ColorSpace::Lab => "lab",
            ColorSpace::Lch => "lch",
            ColorSpace::Oklab => "oklab",
            ColorSpace::Oklch => "oklch",
            ColorSpace::Hsl => "hsl",
            ColorSpace::Hwb => "hwb",
        }
    }

    /// Verdadero si se escribe con `color()`.
    pub(crate) const fn uses_color_function(self) -> bool {
        matches!(
            self,
            ColorSpace::Srgb
                | ColorSpace::SrgbLinear
                | ColorSpace::DisplayP3
                | ColorSpace::DisplayP3Linear
                | ColorSpace::A98Rgb
                | ColorSpace::ProphotoRgb
                | ColorSpace::Rec2020
                | ColorSpace::XyzD50
                | ColorSpace::XyzD65
        )
    }

    /// Posición del tono, si lo tiene.
    pub(crate) const fn hue_index(self) -> Option<usize> {
        match self {
            ColorSpace::Hsl | ColorSpace::Hwb => Some(0),
            ColorSpace::Lch | ColorSpace::Oklch => Some(2),
            _ => None,
        }
    }

    pub(crate) const fn roles(self) -> [Role; 3] {
        match self {
            ColorSpace::Hsl => [Role::Hue, Role::Colorfulness, Role::Lightness],
            ColorSpace::Hwb => [Role::Hue, Role::Other, Role::Other],
            ColorSpace::Lab | ColorSpace::Oklab => [Role::Lightness, Role::OpponentA, Role::OpponentB],
            ColorSpace::Lch | ColorSpace::Oklch => [Role::Lightness, Role::Colorfulness, Role::Hue],
            _ => [Role::Red, Role::Green, Role::Blue],
        }
    }
}

type Vector = [f64; 3];
type Matrix = [Vector; 3];

const SRGB_TO_XYZ: Matrix = [
    [506752.0 / 1228815.0, 87881.0 / 245763.0, 12673.0 / 70218.0],
    [87098.0 / 409605.0, 175762.0 / 245763.0, 12673.0 / 175545.0],
    [7918.0 / 409605.0, 87881.0 / 737289.0, 1001167.0 / 1053270.0],
];
const P3_TO_XYZ: Matrix = [
    [608311.0 / 1250200.0, 189793.0 / 714400.0, 198249.0 / 1000160.0],
    [35783.0 / 156275.0, 247089.0 / 357200.0, 198249.0 / 2500400.0],
    [0.0, 32229.0 / 714400.0, 5220557.0 / 5000800.0],
];
const A98_TO_XYZ: Matrix = [
    [573536.0 / 994567.0, 263643.0 / 1420810.0, 187206.0 / 994567.0],
    [591459.0 / 1989134.0, 6239551.0 / 9945670.0, 374412.0 / 4972835.0],
    [53769.0 / 1989134.0, 351524.0 / 4972835.0, 4929758.0 / 4972835.0],
];
const REC2020_TO_XYZ: Matrix = [
    [63426534.0 / 99577255.0, 20160776.0 / 139408157.0, 47086771.0 / 278816314.0],
    [26158966.0 / 99577255.0, 472592308.0 / 697040785.0, 8267143.0 / 139408157.0],
    [0.0, 19567812.0 / 697040785.0, 295819943.0 / 278816314.0],
];
const PROPHOTO_TO_XYZ_D50: Matrix = [
    [0.797_766_644_900_642_3, 0.135_181_297_400_533_08, 0.031_347_734_128_392_2],
    [0.288_074_828_819_401_3, 0.711_835_234_241_873, 0.000_089_936_938_725_64],
    [0.0, 0.0, 0.825_104_602_510_460_2],
];
/// Adaptación cromática de Bradford.
const D65_TO_D50: Matrix = [
    [1.047_929_792_544_996_9, 0.022_946_870_601_609_652, -0.050_192_266_289_205_24],
    [0.029_627_808_770_055_99, 0.990_434_426_753_879_9, -0.017_073_799_063_418_826],
    [-0.009_243_040_646_204_504, 0.015_055_191_490_298_152, 0.751_874_281_428_137_1],
];
const XYZ_TO_LMS: Matrix = [
    [0.819_022_437_996_703, 0.361_906_260_052_890_4, -0.128_873_781_520_987_9],
    [0.032_983_653_932_388_5, 0.929_286_861_586_343_4, 0.036_144_666_350_642_4],
    [0.048_177_189_359_624_2, 0.264_239_531_752_730_8, 0.633_547_828_469_430_9],
];
const LMS_TO_OKLAB: Matrix = [
    [0.210_454_268_309_314, 0.793_617_774_702_305_4, -0.004_072_043_011_619_3],
    [1.977_998_532_431_168_4, -2.428_592_242_048_58, 0.450_593_709_617_411],
    [0.025_904_042_465_547_8, 0.782_771_712_457_529_6, -0.808_675_754_923_077_4],
];
const XYZ_TO_SRGB: Matrix = invert(&SRGB_TO_XYZ);
const XYZ_TO_P3: Matrix = invert(&P3_TO_XYZ);
const XYZ_TO_A98: Matrix = invert(&A98_TO_XYZ);
const XYZ_TO_REC2020: Matrix = invert(&REC2020_TO_XYZ);
const XYZ_D50_TO_PROPHOTO: Matrix = invert(&PROPHOTO_TO_XYZ_D50);
const D50_TO_D65: Matrix = invert(&D65_TO_D50);
const LMS_TO_XYZ: Matrix = invert(&XYZ_TO_LMS);
const OKLAB_TO_LMS: Matrix = invert(&LMS_TO_OKLAB);
/// Blanco D50, al que se refiere Lab.
const WHITE_D50: Vector = [0.3457 / 0.3585, 1.0, (1.0 - 0.3457 - 0.3585) / 0.3585];

/// Inversa por adjuntos. Así las parejas de matrices son inversas de verdad y no dos copias que podrían no coincidir.
const fn invert(m: &Matrix) -> Matrix {
    let c00 = m[1][1] * m[2][2] - m[1][2] * m[2][1];
    let c01 = m[1][2] * m[2][0] - m[1][0] * m[2][2];
    let c02 = m[1][0] * m[2][1] - m[1][1] * m[2][0];
    let det = m[0][0] * c00 + m[0][1] * c01 + m[0][2] * c02;
    [
        [c00 / det, (m[0][2] * m[2][1] - m[0][1] * m[2][2]) / det, (m[0][1] * m[1][2] - m[0][2] * m[1][1]) / det],
        [c01 / det, (m[0][0] * m[2][2] - m[0][2] * m[2][0]) / det, (m[0][2] * m[1][0] - m[0][0] * m[1][2]) / det],
        [c02 / det, (m[0][1] * m[2][0] - m[0][0] * m[2][1]) / det, (m[0][0] * m[1][1] - m[0][1] * m[1][0]) / det],
    ]
}

fn mul(m: &Matrix, v: Vector) -> Vector {
    m.map(|row| row[0] * v[0] + row[1] * v[1] + row[2] * v[2])
}

/// Aplica una curva a la magnitud conservando el signo: los colores fuera de gama también se convierten.
fn signed(v: f64, f: impl Fn(f64) -> f64) -> f64 {
    f(v.abs()).copysign(v)
}

fn srgb_decode(v: f64) -> f64 {
    signed(v, |v| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) })
}

fn srgb_encode(v: f64) -> f64 {
    signed(v, |v| if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 })
}

const REC2020_ALPHA: f64 = 1.099_296_826_809_44;
const REC2020_BETA: f64 = 0.018_053_968_510_807;

fn rec2020_decode(v: f64) -> f64 {
    signed(v, |v| {
        if v < REC2020_BETA * 4.5 { v / 4.5 } else { ((v + REC2020_ALPHA - 1.0) / REC2020_ALPHA).powf(1.0 / 0.45) }
    })
}

fn rec2020_encode(v: f64) -> f64 {
    signed(v, |v| if v < REC2020_BETA { v * 4.5 } else { REC2020_ALPHA * v.powf(0.45) - (REC2020_ALPHA - 1.0) })
}

fn prophoto_decode(v: f64) -> f64 {
    signed(v, |v| if v <= 16.0 / 512.0 { v / 16.0 } else { v.powf(1.8) })
}

fn prophoto_encode(v: f64) -> f64 {
    signed(v, |v| if v >= 1.0 / 512.0 { v.powf(1.0 / 1.8) } else { v * 16.0 })
}

fn to_polar([l, a, b]: Vector) -> Vector {
    [l, a.hypot(b), b.atan2(a).to_degrees().rem_euclid(360.0)]
}

fn from_polar([l, c, h]: Vector) -> Vector {
    let (sin, cos) = h.to_radians().sin_cos();
    [l, c * cos, c * sin]
}

fn lab_to_xyz_d50([l, a, b]: Vector) -> Vector {
    const KAPPA: f64 = 24389.0 / 27.0;
    let fy = (l + 16.0) / 116.0;
    let cube = |f: f64| if f.powi(3) > 216.0 / 24389.0 { f.powi(3) } else { (116.0 * f - 16.0) / KAPPA };
    let y = if l > 8.0 { fy.powi(3) } else { l / KAPPA };
    [cube(a / 500.0 + fy) * WHITE_D50[0], y * WHITE_D50[1], cube(fy - b / 200.0) * WHITE_D50[2]]
}

fn xyz_d50_to_lab(xyz: Vector) -> Vector {
    let f = |v: f64| if v > 216.0 / 24389.0 { v.cbrt() } else { (24389.0 / 27.0 * v + 16.0) / 116.0 };
    let [x, y, z] = std::array::from_fn(|i| f(xyz[i] / WHITE_D50[i]));
    [116.0 * y - 16.0, 500.0 * (x - y), 200.0 * (y - z)]
}

pub(super) fn hsl_to_rgb([h, s, l]: Vector) -> Vector {
    let (s, l) = (s / 100.0, l / 100.0);
    let channel = |n: f64| {
        let k = (n + h / 30.0).rem_euclid(12.0);
        l - s * l.min(1.0 - l) * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
    };
    [channel(0.0), channel(8.0), channel(4.0)]
}

/// Tono en grados. Cero en los grises.
fn hue([r, g, b]: Vector) -> f64 {
    let max = r.max(g).max(b);
    let d = max - r.min(g).min(b);
    let sixth = match () {
        () if d < 1e-9 => 0.0,
        () if max == r => (g - b) / d + if g < b { 6.0 } else { 0.0 },
        () if max == g => (b - r) / d + 2.0,
        () => (r - g) / d + 4.0,
    };
    60.0 * sixth
}

fn rgb_to_hsl(rgb: Vector) -> Vector {
    let [r, g, b] = rgb;
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let (l, d) = ((max + min) / 2.0, max - min);
    if d.abs() < 1e-9 {
        return [0.0, 0.0, l * 100.0];
    }
    let mut s = if l == 0.0 || l == 1.0 { 0.0 } else { (max - l) / l.min(1.0 - l) };
    let mut h = hue(rgb);
    // Fuera de gama la saturación puede salir negativa: es el tono opuesto.
    if s < 0.0 {
        h += 180.0;
        s = -s;
    }
    [h.rem_euclid(360.0), s * 100.0, l * 100.0]
}

fn hwb_to_rgb([h, w, b]: Vector) -> Vector {
    let (w, b) = (w / 100.0, b / 100.0);
    if w + b >= 1.0 {
        return [w / (w + b); 3];
    }
    hsl_to_rgb([h, 100.0, 50.0]).map(|v| v * (1.0 - w - b) + w)
}

fn rgb_to_hwb(rgb: Vector) -> Vector {
    let [r, g, b] = rgb;
    // El tono es el de verdad también fuera de gama: aquí no hay ninguna saturación negativa que lo cambie por el opuesto.
    [hue(rgb), r.min(g).min(b) * 100.0, (1.0 - r.max(g).max(b)) * 100.0]
}

fn to_xyz(space: ColorSpace, v: Vector) -> Vector {
    match space {
        ColorSpace::Rgb | ColorSpace::Srgb => mul(&SRGB_TO_XYZ, v.map(srgb_decode)),
        ColorSpace::Hsl => to_xyz(ColorSpace::Srgb, hsl_to_rgb(v)),
        ColorSpace::Hwb => to_xyz(ColorSpace::Srgb, hwb_to_rgb(v)),
        ColorSpace::SrgbLinear => mul(&SRGB_TO_XYZ, v),
        ColorSpace::DisplayP3 => mul(&P3_TO_XYZ, v.map(srgb_decode)),
        ColorSpace::DisplayP3Linear => mul(&P3_TO_XYZ, v),
        ColorSpace::A98Rgb => mul(&A98_TO_XYZ, v.map(|c| signed(c, |c| c.powf(563.0 / 256.0)))),
        ColorSpace::ProphotoRgb => mul(&D50_TO_D65, mul(&PROPHOTO_TO_XYZ_D50, v.map(prophoto_decode))),
        ColorSpace::Rec2020 => mul(&REC2020_TO_XYZ, v.map(rec2020_decode)),
        ColorSpace::XyzD50 => mul(&D50_TO_D65, v),
        ColorSpace::XyzD65 => v,
        ColorSpace::Lab => mul(&D50_TO_D65, lab_to_xyz_d50(v)),
        ColorSpace::Lch => to_xyz(ColorSpace::Lab, from_polar(v)),
        ColorSpace::Oklab => mul(&LMS_TO_XYZ, mul(&OKLAB_TO_LMS, v).map(|c| c.powi(3))),
        ColorSpace::Oklch => to_xyz(ColorSpace::Oklab, from_polar(v)),
    }
}

fn from_xyz(space: ColorSpace, v: Vector) -> Vector {
    match space {
        ColorSpace::Rgb | ColorSpace::Srgb => mul(&XYZ_TO_SRGB, v).map(srgb_encode),
        ColorSpace::Hsl => rgb_to_hsl(from_xyz(ColorSpace::Srgb, v)),
        ColorSpace::Hwb => rgb_to_hwb(from_xyz(ColorSpace::Srgb, v)),
        ColorSpace::SrgbLinear => mul(&XYZ_TO_SRGB, v),
        ColorSpace::DisplayP3 => mul(&XYZ_TO_P3, v).map(srgb_encode),
        ColorSpace::DisplayP3Linear => mul(&XYZ_TO_P3, v),
        ColorSpace::A98Rgb => mul(&XYZ_TO_A98, v).map(|c| signed(c, |c| c.powf(256.0 / 563.0))),
        ColorSpace::ProphotoRgb => mul(&XYZ_D50_TO_PROPHOTO, mul(&D65_TO_D50, v)).map(prophoto_encode),
        ColorSpace::Rec2020 => mul(&XYZ_TO_REC2020, v).map(rec2020_encode),
        ColorSpace::XyzD50 => mul(&D65_TO_D50, v),
        ColorSpace::XyzD65 => v,
        ColorSpace::Lab => xyz_d50_to_lab(mul(&D65_TO_D50, v)),
        ColorSpace::Lch => to_polar(from_xyz(ColorSpace::Lab, v)),
        ColorSpace::Oklab => mul(&LMS_TO_OKLAB, mul(&XYZ_TO_LMS, v).map(f64::cbrt)),
        ColorSpace::Oklch => to_polar(from_xyz(ColorSpace::Oklab, v)),
    }
}

/// Convierte tres componentes de un espacio a otro.
pub(crate) fn convert(from: ColorSpace, to: ColorSpace, v: Vector) -> Vector {
    use ColorSpace::{Hsl, Hwb, Lab, Lch, Oklab, Oklch, Rgb, Srgb};
    let rgb = |v| match from {
        Hsl => hsl_to_rgb(v),
        Hwb => hwb_to_rgb(v),
        _ => v,
    };
    match (from, to) {
        _ if from == to => v,
        (Lab, Lch) | (Oklab, Oklch) => to_polar(v),
        (Lch, Lab) | (Oklch, Oklab) => from_polar(v),
        (Rgb | Srgb | Hsl | Hwb, Rgb | Srgb) => rgb(v),
        (Rgb | Srgb | Hsl | Hwb, Hsl) => rgb_to_hsl(rgb(v)),
        (Rgb | Srgb | Hsl | Hwb, Hwb) => rgb_to_hwb(rgb(v)),
        _ => from_xyz(to, to_xyz(from, v)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(got: Vector, expected: Vector, tolerance: f64) {
        for (g, e) in got.iter().zip(expected) {
            assert!((g - e).abs() <= tolerance, "{got:?} no es {expected:?}");
        }
    }

    #[test]
    fn valores_de_chromium() {
        use ColorSpace::*;
        close(convert(Rgb, Lab, [1.0, 0.0, 0.0]), [54.29, 80.82, 69.9], 0.03);
        close(convert(Rgb, Oklch, [1.0, 0.0, 0.0]), [0.627966, 0.257704, 29.2346], 1e-3);
        close(convert(Rgb, DisplayP3, [1.0, 0.0, 0.0]), [0.91753, 0.200241, 0.138502], 1e-4);
        close(convert(ProphotoRgb, Srgb, [0.5, 0.2, 0.1]), [0.760561, 0.0288841, 0.0823975], 3e-4);
        close(convert(A98Rgb, Srgb, [0.5, 0.2, 0.1]), [0.577363, 0.186309, 0.0642011], 2e-4);
        close(convert(Rec2020, Srgb, [0.5, 0.2, 0.1]), [0.662894, 0.190995, 0.127686], 2e-4);
        close(convert(XyzD50, Srgb, [0.3, 0.2, 0.1]), [0.778296, 0.33709, 0.375494], 2e-4);
        close(convert(Oklab, Srgb, [0.5, 0.1, -0.1]), [0.504972, 0.272504, 0.602169], 2e-4);
        close(convert(Lch, Srgb, [50.0, 40.0, 120.0]), [0.387489, 0.501016, 0.220844], 2e-4);
    }

    #[test]
    fn hwb_fuera_de_gama_conserva_el_tono() {
        for rgb in [[0.04, -0.07, 0.0], [1.5, 1.2, 1.3], [-0.2, 0.1, -0.3], [2.0, 1.1, 1.9]] {
            close(
                convert(ColorSpace::Hwb, ColorSpace::Srgb, convert(ColorSpace::Srgb, ColorSpace::Hwb, rgb)),
                rgb,
                1e-9,
            );
        }
    }

    #[test]
    fn toda_conversion_tiene_vuelta() {
        use ColorSpace::*;
        let spaces = [
            Rgb,
            Hsl,
            Hwb,
            Lab,
            Lch,
            Oklab,
            Oklch,
            SrgbLinear,
            DisplayP3,
            DisplayP3Linear,
            A98Rgb,
            ProphotoRgb,
            Rec2020,
            XyzD50,
            XyzD65,
        ];
        faro_base::rng::check("conversiones", 200, |rng| {
            let rgb = [rng.f64(), rng.f64(), rng.f64()];
            for space in spaces {
                close(convert(space, Rgb, convert(Rgb, space, rgb)), rgb, 1e-6);
            }
        });
    }
}
