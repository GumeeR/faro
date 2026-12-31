//! Conversión a sRGB de las imágenes que declaran otro espacio de color.
//!
//! Se entienden los perfiles de matriz: cada canal se lineariza con una curva y una matriz lleva los tres al espacio de conexión, XYZ con
//! blanco D50. Desde ahí, la matriz y la curva de sRGB hacen el camino contrario.

use faro_base::Image;

use crate::reader::Reader;

type Matrix = [[f64; 3]; 3];

/// Primarios de sRGB en XYZ con blanco D50, por columnas: los de su perfil ICC oficial.
const SRGB_TO_XYZ: Matrix = [
    [0.436_065_674, 0.385_147_095, 0.143_066_406],
    [0.222_488_403, 0.716_873_169, 0.060_607_910],
    [0.013_916_016, 0.097_076_416, 0.714_096_069],
];

const D50: [f64; 3] = [0.9642, 1.0, 0.8249];

/// Cómo pasa un canal de lo guardado (0 a 1) a intensidad de luz.
#[derive(Debug, Clone, PartialEq)]
enum Curve {
    /// `(a·x + b)^g + e` desde `d`; por debajo, `c·x + f`. Es la forma general de ICC, con sRGB como caso particular.
    Parametric {
        g: f64,
        a: f64,
        b: f64,
        c: f64,
        d: f64,
        e: f64,
        f: f64,
    },
    Table(Vec<u16>),
}

impl Curve {
    const SRGB: Curve =
        Curve::Parametric { g: 2.4, a: 1.0 / 1.055, b: 0.055 / 1.055, c: 1.0 / 12.92, d: 0.04045, e: 0.0, f: 0.0 };

    fn gamma(g: f64) -> Curve {
        Curve::Parametric { g, a: 1.0, b: 0.0, c: 0.0, d: 0.0, e: 0.0, f: 0.0 }
    }

    fn eval(&self, x: f64) -> f64 {
        match self {
            &Curve::Parametric { g, a, b, c, d, e, f } => {
                if x >= d {
                    (a * x + b).max(0.0).powf(g) + e
                } else {
                    c * x + f
                }
            }
            Curve::Table(points) => {
                let at = x * (points.len() - 1) as f64;
                let i = (at as usize).min(points.len() - 2);
                let (low, high) = (f64::from(points[i]), f64::from(points[i + 1]));
                (low + (high - low) * (at - i as f64)) / 65535.0
            }
        }
    }

    /// Etiqueta `curv` o `para` de un perfil.
    fn parse(data: &[u8]) -> Option<Curve> {
        let mut r = Reader::new(data);
        let kind: [u8; 4] = r.array().ok()?;
        r.u32_be().ok()?;
        let fixed = |r: &mut Reader| r.u32_be().ok().map(|v| f64::from(v as i32) / 65536.0);
        match &kind {
            b"curv" => match r.u32_be().ok()? as usize {
                0 => Some(Curve::gamma(1.0)),
                1 => Some(Curve::gamma(f64::from(r.u16_be().ok()?) / 256.0)),
                n => {
                    let points = r.take(n.checked_mul(2)?).ok()?;
                    Some(Curve::Table(points.as_chunks().0.iter().map(|&b| u16::from_be_bytes(b)).collect()))
                }
            },
            b"para" => {
                let shape = r.u16_be().ok()?;
                r.u16_be().ok()?;
                let count = *[1, 3, 4, 5, 7].get(usize::from(shape))?;
                let mut p = [0.0; 7];
                for slot in &mut p[..count] {
                    *slot = fixed(&mut r)?;
                }
                let [g, a, b, c, d, e, f] = p;
                Some(match shape {
                    0 => Curve::gamma(g),
                    1 => Curve::Parametric { g, a, b, c: 0.0, d: -b / a, e: 0.0, f: 0.0 },
                    2 => Curve::Parametric { g, a, b, c: 0.0, d: -b / a, e: c, f: c },
                    3 => Curve::Parametric { g, a, b, c, d, e: 0.0, f: 0.0 },
                    _ => Curve::Parametric { g, a, b, c, d, e, f },
                })
            }
            _ => None,
        }
    }
}

/// Un espacio de color de tres canales.
#[derive(Debug, Clone, PartialEq)]
struct Space {
    curves: [Curve; 3],
    /// Primarios en XYZ con blanco D50, por columnas.
    to_xyz: Matrix,
}

/// Convierte píxeles de un espacio concreto a sRGB.
#[derive(Debug, Clone)]
pub(crate) struct Converter {
    /// Intensidad de luz de cada valor de cada canal.
    linear: Box<[[f32; 256]; 3]>,
    /// A sRGB lineal.
    matrix: [[f32; 3]; 3],
    /// Vuelta a 8 bits: el índice es la intensidad en [`ENCODE_STEPS`] pasos.
    encode: Vec<u8>,
}

/// Con menos pasos, los tonos más oscuros, donde la curva es más empinada, saltarían de dos en dos.
const ENCODE_STEPS: usize = 1 << 14;

impl Converter {
    /// `None` si convertir no cambiaría nada apreciable, que es lo normal: casi todos los perfiles son de sRGB.
    fn new(space: &Space) -> Option<Converter> {
        let to_srgb = multiply(&invert(&SRGB_TO_XYZ)?, &space.to_xyz);
        let converter = Converter {
            linear: Box::new(std::array::from_fn(|channel| {
                std::array::from_fn(|i| space.curves[channel].eval(i as f64 / 255.0) as f32)
            })),
            matrix: to_srgb.map(|row| row.map(|v| v as f32)),
            encode: (0..=ENCODE_STEPS)
                .map(|i| {
                    let x = i as f64 / ENCODE_STEPS as f64;
                    let y = if x <= 0.003_130_8 { x * 12.92 } else { 1.055 * x.powf(1.0 / 2.4) - 0.055 };
                    (y * 255.0).round() as u8
                })
                .collect(),
        };
        let steps = || (0..=255u8).step_by(51);
        let changes = steps().any(|r| {
            steps().any(|g| {
                steps().any(|b| {
                    converter.convert([r, g, b]).iter().zip([r, g, b]).any(|(&new, old)| new.abs_diff(old) > 1)
                })
            })
        });
        changes.then_some(converter)
    }

    /// Lee un perfil ICC de color o de grises. `None` si no hace falta convertir o si no es de los que se entienden.
    pub fn from_icc(profile: &[u8]) -> Option<Converter> {
        Converter::new(&parse_icc(profile)?)
    }

    fn convert(&self, rgb: [u8; 3]) -> [u8; 3] {
        let light: [f32; 3] = std::array::from_fn(|i| self.linear[i][usize::from(rgb[i])]);
        self.matrix.map(|[x, y, z]| {
            let v = x * light[0] + y * light[1] + z * light[2];
            // La conversión satura: lo negativo queda en cero.
            self.encode[((v * ENCODE_STEPS as f32 + 0.5) as usize).min(ENCODE_STEPS)]
        })
    }

    pub fn apply(&self, image: &mut Image) {
        let (mut last, mut result) = ([0; 3], self.convert([0; 3]));
        for [r, g, b, _] in image.data_mut().as_chunks_mut::<4>().0 {
            // Los colores iguales suelen ir seguidos.
            if [*r, *g, *b] != last {
                last = [*r, *g, *b];
                result = self.convert(last);
            }
            [*r, *g, *b] = result;
        }
    }
}

fn parse_icc(profile: &[u8]) -> Option<Space> {
    if profile.get(36..40)? != b"acsp" {
        return None;
    }
    let mut r = Reader::at(profile, 128);
    let count = r.u32_be().ok()?;
    let table = r;
    let tag = |name: &[u8; 4]| {
        let mut r = table;
        for _ in 0..count.min(200) {
            let (signature, offset, size) = (r.array::<4>().ok()?, r.u32_be().ok()?, r.u32_be().ok()?);
            if signature == *name {
                return profile.get(offset as usize..)?.get(..size as usize);
            }
        }
        None
    };
    match profile.get(16..20)? {
        b"GRAY" => {
            let curve = Curve::parse(tag(b"kTRC")?)?;
            Some(Space { curves: [curve.clone(), curve.clone(), curve], to_xyz: SRGB_TO_XYZ })
        }
        // Un perfil con tablas propias no se describe con una matriz, aunque la traiga como aproximación.
        b"RGB " if tag(b"A2B0").is_none() => {
            let column = |name| {
                let mut r = Reader::at(tag(name)?, 8);
                let mut next = || r.u32_be().ok().map(|v| f64::from(v as i32) / 65536.0);
                Some([next()?, next()?, next()?])
            };
            let columns = [column(b"rXYZ")?, column(b"gXYZ")?, column(b"bXYZ")?];
            let curves = [Curve::parse(tag(b"rTRC")?)?, Curve::parse(tag(b"gTRC")?)?, Curve::parse(tag(b"bTRC")?)?];
            Some(Space { curves, to_xyz: std::array::from_fn(|row| columns.map(|c| c[row])) })
        }
        _ => None,
    }
}

/// Coordenadas `x, y` del blanco y de los primarios.
#[derive(Debug, Clone, Copy)]
struct Chromaticities {
    white: [f64; 2],
    primaries: [[f64; 2]; 3],
}

impl Chromaticities {
    const D65: [f64; 2] = [0.3127, 0.3290];

    /// La matriz que lleva estos primarios a XYZ con blanco D50.
    fn to_xyz(self) -> Option<Matrix> {
        let xyz = |[x, y]: [f64; 2]| (y > 0.0).then(|| [x / y, 1.0, (1.0 - x - y) / y]);
        let [r, g, b] = self.primaries;
        let (columns, white) = ([xyz(r)?, xyz(g)?, xyz(b)?], xyz(self.white)?);
        let primaries: Matrix = std::array::from_fn(|row| columns.map(|c| c[row]));
        // Cuánto de cada primario hace falta para que los tres juntos den el blanco.
        let amounts = apply(&invert(&primaries)?, white);
        let scaled: Matrix = std::array::from_fn(|row| std::array::from_fn(|i| primaries[row][i] * amounts[i]));
        // Adaptación de Bradford al blanco D50.
        const BRADFORD: Matrix = [[0.8951, 0.2664, -0.1614], [-0.7502, 1.7135, 0.0367], [0.0389, -0.0685, 1.0296]];
        let (from, to) = (apply(&BRADFORD, white), apply(&BRADFORD, D50));
        let gains: Matrix =
            std::array::from_fn(|i| std::array::from_fn(|j| if i == j { to[i] / from[i] } else { 0.0 }));
        let adapt = multiply(&invert(&BRADFORD)?, &multiply(&gains, &BRADFORD));
        Some(multiply(&adapt, &scaled))
    }
}

/// Lo que dicen del color los trozos de un PNG. Si hay varios, manda el más preciso: `cICP`, `iCCP`, `sRGB` y, por último, `gAMA` con `cHRM`.
#[derive(Debug, Default)]
pub(crate) struct PngSpace {
    code_points: Option<Option<Space>>,
    /// El primer perfil, o `None` dentro si no se entiende: los que vengan detrás no se miran, porque cada uno puede costar megabytes.
    profile: Option<Option<Vec<u8>>>,
    is_srgb: bool,
    gamma: Option<f64>,
    chromaticities: Option<Chromaticities>,
}

impl PngSpace {
    pub fn read_chunk(&mut self, kind: &[u8; 4], data: &[u8]) {
        let mut r = Reader::new(data);
        let mut number = || r.u32_be().ok().map(|v| f64::from(v) / 100_000.0);
        match kind {
            b"cICP" => {
                if let &[primaries, transfer, 0, _] = data {
                    self.code_points = Some(from_code_points(primaries, transfer));
                }
            }
            b"iCCP" if self.profile.is_none() => {
                // Nombre acabado en cero, método de compresión y perfil. Ninguno de verdad pasa de unos megabytes.
                let packed = data.iter().position(|&b| b == 0).and_then(|end| data.get(end + 2..));
                self.profile = Some(packed.and_then(|packed| faro_compress::zlib::decompress(packed, 4 << 20).ok()));
            }
            b"sRGB" => self.is_srgb = true,
            b"gAMA" => self.gamma = number().filter(|&g| g > 0.0),
            b"cHRM" => {
                let values: Option<Vec<f64>> = (0..8).map(|_| number()).collect();
                if let Some(&[wx, wy, rx, ry, gx, gy, bx, by]) = values.as_deref() {
                    self.chromaticities =
                        Some(Chromaticities { white: [wx, wy], primaries: [[rx, ry], [gx, gy], [bx, by]] });
                }
            }
            _ => {}
        }
    }

    /// Lo que hace falta para llegar a sRGB, si hace falta algo. Un perfil solo vale si es del mismo tipo que la imagen.
    pub fn converter(&self, is_gray: bool) -> Option<Converter> {
        if let Some(space) = &self.code_points {
            return Converter::new(space.as_ref()?);
        }
        if let Some(Some(profile)) = &self.profile {
            let expected: &[u8] = if is_gray { b"GRAY" } else { b"RGB " };
            return (profile.get(16..20)? == expected).then(|| Converter::from_icc(profile))?;
        }
        if self.is_srgb {
            return None;
        }
        let curve = Curve::gamma(1.0 / self.gamma?);
        // Sin primarios, los de sRGB.
        let to_xyz = self.chromaticities.map_or(Some(SRGB_TO_XYZ), Chromaticities::to_xyz)?;
        Converter::new(&Space { curves: [curve.clone(), curve.clone(), curve], to_xyz })
    }
}

/// Los números de primarios y de curva de la recomendación H.273. Los de alto rango dinámico quedan fuera.
fn from_code_points(primaries: u8, transfer: u8) -> Option<Space> {
    let primaries = match primaries {
        1 => [[0.640, 0.330], [0.300, 0.600], [0.150, 0.060]],
        9 => [[0.708, 0.292], [0.170, 0.797], [0.131, 0.046]],
        12 => [[0.680, 0.320], [0.265, 0.690], [0.150, 0.060]],
        _ => return None,
    };
    let curve = match transfer {
        // La norma de vídeo da la curva de la cámara; la de la pantalla es este exponente, y es la que usa Chromium.
        1 | 6 | 14 | 15 => Curve::gamma(2.4),
        13 => Curve::SRGB,
        4 => Curve::gamma(2.2),
        5 => Curve::gamma(2.8),
        8 => Curve::gamma(1.0),
        _ => return None,
    };
    let to_xyz = Chromaticities { white: Chromaticities::D65, primaries }.to_xyz()?;
    Some(Space { curves: [curve.clone(), curve.clone(), curve], to_xyz })
}

fn apply(m: &Matrix, v: [f64; 3]) -> [f64; 3] {
    m.map(|row| row[0] * v[0] + row[1] * v[1] + row[2] * v[2])
}

fn multiply(a: &Matrix, b: &Matrix) -> Matrix {
    a.map(|row| std::array::from_fn(|j| (0..3).map(|k| row[k] * b[k][j]).sum()))
}

/// `None` si no tiene inversa: unos primarios alineados no forman un espacio de color.
fn invert(m: &Matrix) -> Option<Matrix> {
    let minor = |i: usize, j: usize| {
        let (r, c) = ([(i + 1) % 3, (i + 2) % 3], [(j + 1) % 3, (j + 2) % 3]);
        m[r[0]][c[0]] * m[r[1]][c[1]] - m[r[0]][c[1]] * m[r[1]][c[0]]
    };
    let determinant: f64 = (0..3).map(|j| m[0][j] * minor(0, j)).sum();
    (determinant.abs() > 1e-9).then(|| std::array::from_fn(|i| std::array::from_fn(|j| minor(j, i) / determinant)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn srgb_no_cambia_nada() {
        assert!(from_code_points(1, 13).and_then(|s| Converter::new(&s)).is_none());
        // Las coordenadas de sRGB dan la matriz de su perfil oficial.
        let computed = from_code_points(1, 13).unwrap().to_xyz;
        for (a, b) in computed.iter().flatten().zip(SRGB_TO_XYZ.iter().flatten()) {
            assert!((a - b).abs() < 5e-4, "{a} {b}");
        }
    }

    #[test]
    fn colores_de_display_p3() {
        let p3 = Converter::new(&from_code_points(12, 13).unwrap()).unwrap();
        // Los grises son iguales; los colores se salen un poco de sRGB y se recortan.
        assert_eq!(p3.convert([128, 128, 128]), [128, 128, 128]);
        assert_eq!(p3.convert([255, 0, 0]), [255, 0, 0]);
        // `color(display-p3 0.6 0.4 0.2)` y `color(display-p3 0 1 0)` en un canvas de Chromium.
        assert_eq!(p3.convert([153, 102, 51]), [162, 99, 38]);
        assert_eq!(p3.convert([0, 255, 0]), [0, 255, 0]);
    }

    #[test]
    fn perfiles_estropeados() {
        assert!(Converter::from_icc(&[]).is_none());
        assert!(Converter::from_icc(&[0; 200]).is_none());
        let mut profile = vec![0; 128];
        profile[16..20].copy_from_slice(b"RGB ");
        profile[36..40].copy_from_slice(b"acsp");
        profile.extend([255; 40]);
        assert!(Converter::from_icc(&profile).is_none());
        assert!(invert(&[[1.0, 2.0, 3.0], [2.0, 4.0, 6.0], [0.0, 1.0, 0.0]]).is_none());
    }
}
