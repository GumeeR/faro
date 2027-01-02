//! BMP: las variantes de Windows y OS/2, y el BMP sin cabecera de archivo que llevan los iconos.

use faro_base::Image;

use crate::reader::Reader;
use crate::{Error, Options, Result};

const FILE_HEADER: usize = 14;

/// Cómo están guardados los píxeles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Encoding {
    Plain,
    /// Repeticiones de índices de 8 o de 4 bits.
    Rle8,
    Rle4,
    /// Los canales están donde digan unas máscaras.
    Fields,
}

#[derive(Debug)]
struct Header {
    width: u32,
    height: u32,
    /// Lo normal es que la primera fila guardada sea la de abajo.
    top_down: bool,
    bits: u16,
    encoding: Encoding,
    /// Máscaras de rojo, verde, azul y opacidad.
    masks: [u32; 4],
    colors: usize,
    /// Bytes de cada color de la paleta: tres en las cabeceras más antiguas.
    color_bytes: usize,
    /// Dónde empieza la paleta.
    palette_at: usize,
}

impl Header {
    /// Lee la cabecera que empieza en `start`.
    fn parse(data: &[u8], start: usize) -> Result<Header> {
        let mut r = Reader::at(data, start);
        let size = r.u32_le()? as usize;
        if size == 12 {
            let (width, height) = (u32::from(r.u16_le()?), u32::from(r.u16_le()?));
            r.u16_le()?;
            let bits = r.u16_le()?;
            let header = Header {
                width,
                height,
                top_down: false,
                bits,
                encoding: Encoding::Plain,
                masks: default_masks(bits),
                colors: palette_len(bits, 0),
                color_bytes: 3,
                palette_at: start + size,
            };
            return header.check();
        }
        if !(16..=4096).contains(&size) {
            return Err(Error::Invalid("tamaño de la cabecera de BMP"));
        }
        // Las cabeceras de OS/2 se pueden cortar en cualquier campo: los que faltan valen cero.
        let body = r.rest();
        let whole = body.get(..size - 4).or_else(|| body.get(..size.min(40) - 4)).ok_or(Error::Truncated)?;
        let field = |at: usize| match whole.get(at - 4..at) {
            Some(b) => u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            None => 0,
        };
        let (width, height) = (field(4) as i32, field(8) as i32);
        let bits = (field(12) >> 16) as u16;
        let is_os2 = matches!(size, 16 | 64);
        let encoding = match (field(16), bits) {
            (0, _) => Encoding::Plain,
            (1, 8) => Encoding::Rle8,
            (2, 4) => Encoding::Rle4,
            (3, 16 | 32) if !is_os2 => Encoding::Fields,
            (6, 16 | 32) if !is_os2 => Encoding::Fields,
            (4 | 5, _) => return Err(Error::Unsupported("BMP con otro formato dentro")),
            _ => return Err(Error::Invalid("compresión de BMP")),
        };
        let mut masks = default_masks(bits);
        let mut palette_at = start + size;
        if encoding == Encoding::Fields {
            // En la cabecera de 40 bytes las máscaras van detrás; en las siguientes forman parte de ella.
            let count = if field(16) == 6 || size >= 56 { 4 } else { 3 };
            let mut r = Reader::at(data, start + 40);
            masks[3] = 0;
            for mask in &mut masks[..count] {
                *mask = r.u32_le()?;
            }
            palette_at = palette_at.max(start + 40 + count * 4);
        }
        let header = Header {
            width: u32::try_from(width).map_err(|_| Error::Invalid("ancho negativo en BMP"))?,
            height: height.unsigned_abs(),
            top_down: height < 0,
            bits,
            encoding,
            masks,
            colors: palette_len(bits, field(32)),
            color_bytes: 4,
            palette_at,
        };
        header.check()
    }

    fn check(self) -> Result<Header> {
        if !matches!(self.bits, 1 | 2 | 4 | 8 | 16 | 24 | 32) {
            return Err(Error::Invalid("bits por píxel de BMP"));
        }
        if self.width == 0 || self.height == 0 {
            return Err(Error::Invalid("mide cero píxeles"));
        }
        if self.top_down && matches!(self.encoding, Encoding::Rle4 | Encoding::Rle8) {
            return Err(Error::Invalid("BMP comprimido y de arriba abajo"));
        }
        Ok(self)
    }

    /// Bytes de una fila, que siempre es múltiplo de cuatro.
    fn stride(&self) -> usize {
        (self.width as usize * usize::from(self.bits)).div_ceil(32) * 4
    }

    fn palette(&self, data: &[u8]) -> Vec<[u8; 4]> {
        let bytes = data.get(self.palette_at..).unwrap_or(&[]);
        let mut colors: Vec<_> =
            bytes.chunks_exact(self.color_bytes).take(self.colors).map(|c| [c[2], c[1], c[0], 255]).collect();
        // Un índice que se sale de la paleta es negro.
        colors.resize(256, [0, 0, 0, 255]);
        colors
    }

    /// Dónde acaba la paleta, que es donde deberían empezar los píxeles.
    fn palette_end(&self) -> usize {
        self.palette_at + self.colors * self.color_bytes
    }

    /// Dónde empiezan los píxeles de un archivo. Los hay con el desplazamiento a cero o apuntando dentro de la cabecera.
    fn pixels_at(&self, data: &[u8]) -> Result<usize> {
        let offset = Reader::at(data, 10).u32_le()? as usize;
        Ok(if offset < self.palette_at { self.palette_end() } else { offset })
    }

    /// Fila de la imagen que corresponde a la fila `i` del archivo.
    fn row(&self, i: u32) -> u32 {
        if self.top_down { i } else { self.height - 1 - i }
    }
}

fn palette_len(bits: u16, declared: u32) -> usize {
    match (bits, declared as usize) {
        (9.., n) => n.min(256),
        (_, 0) => 1 << bits,
        (_, n) => n.min(1 << bits),
    }
}

fn default_masks(bits: u16) -> [u32; 4] {
    if bits == 16 { [0x7c00, 0x03e0, 0x001f, 0] } else { [0x00ff_0000, 0x0000_ff00, 0x0000_00ff, 0] }
}

/// Un canal dentro de un píxel de 16 o 32 bits.
#[derive(Clone, Copy)]
struct Field {
    shift: u32,
    max: u32,
}

impl Field {
    fn new(mask: u32) -> Field {
        let shift = mask.trailing_zeros() % 32;
        // De los canales de más de ocho bits solo cuentan los ocho de más peso.
        let extra = (32 - (mask >> shift).leading_zeros()).saturating_sub(8);
        Field { shift: shift + extra, max: mask >> (shift + extra) }
    }

    /// El valor de 0 a 255.
    fn get(self, pixel: u32) -> u8 {
        let value = (pixel >> self.shift) & self.max;
        match self.max {
            0 => 0,
            0xff => value as u8,
            max => ((value * 255 + max / 2) / max) as u8,
        }
    }
}

pub(crate) fn dimensions(data: &[u8]) -> Result<(u32, u32)> {
    let header = Header::parse(data, FILE_HEADER)?;
    Ok((header.width, header.height))
}

/// Un archivo BMP. Devuelve también si estaban todos los píxeles.
pub(crate) fn decode(data: &[u8], options: &Options) -> Result<(Image, bool)> {
    let header = Header::parse(data, FILE_HEADER)?;
    options.check(header.width, header.height)?;
    read_pixels(&header, data, header.pixels_at(data)?, options)
}

/// Las medidas, si [`decode`] va a poder enseñar algo: le basta con que haya algún píxel.
pub(crate) fn foresee(data: &[u8], options: &Options) -> Option<(u32, u32)> {
    let header = Header::parse(data, FILE_HEADER).ok()?;
    options.check(header.width, header.height).ok()?;
    (header.pixels_at(data).ok()? < data.len()).then_some((header.width, header.height))
}

/// La imagen de un icono: un BMP sin cabecera de archivo y con el doble de alto, porque detrás de los colores va una máscara de un bit con
/// lo que es transparente.
pub(crate) fn decode_icon(data: &[u8], options: &Options) -> Result<(Image, bool)> {
    let mut header = Header::parse(data, 0)?;
    header.height /= 2;
    options.check(header.width, header.height)?;
    if header.bits == 32 && header.encoding == Encoding::Plain {
        header.masks[3] = 0xff00_0000;
        header.encoding = Encoding::Fields;
    }
    let start = header.palette_end();
    let (mut image, complete) = read_pixels(&header, data, start, options)?;
    // La opacidad de verdad sustituye a la máscara. Muchos programas la dejan toda a cero porque no la usan: entonces no cuenta.
    if header.bits == 32 {
        let pixels = image.data_mut().as_chunks_mut::<4>().0;
        if pixels.iter().any(|p| p[3] != 0) {
            return Ok((image, complete));
        }
        pixels.iter_mut().for_each(|p| p[3] = 255);
    }
    let mask_at = start + header.stride() * header.height as usize;
    let mask_stride = (header.width as usize).div_ceil(32) * 4;
    let mask = data.get(mask_at..).unwrap_or(&[]);
    for (i, bits) in mask.chunks_exact(mask_stride).take(header.height as usize).enumerate() {
        let y = header.row(i as u32);
        for x in (0..header.width).filter(|x| bits[*x as usize / 8] >> (7 - x % 8) & 1 == 1) {
            image.set_pixel(x, y, [0; 4]);
        }
    }
    let has_mask = mask.len() >= mask_stride * header.height as usize;
    Ok((image, complete && has_mask))
}

/// Medidas de la imagen de un icono.
pub(crate) fn icon_dimensions(data: &[u8]) -> Result<(u32, u32)> {
    let header = Header::parse(data, 0)?;
    Ok((header.width, header.height / 2))
}

/// Bits por píxel de la imagen de un icono.
pub(crate) fn icon_bits(data: &[u8]) -> Option<u16> {
    Header::parse(data, 0).ok().map(|h| h.bits)
}

fn read_pixels(header: &Header, data: &[u8], start: usize, options: &Options) -> Result<(Image, bool)> {
    options.check(header.width, header.height)?;
    let pixels = data.get(start..).filter(|p| !p.is_empty()).ok_or(Error::Truncated)?;
    let mut image = Image::new(header.width, header.height);
    let complete = match header.encoding {
        Encoding::Rle8 | Encoding::Rle4 => read_rle(header, pixels, &header.palette(data), &mut image),
        _ => read_rows(header, pixels, &header.palette(data), &mut image),
    };
    Ok((image, complete))
}

fn read_rows(header: &Header, pixels: &[u8], palette: &[[u8; 4]], image: &mut Image) -> bool {
    let fields = header.masks.map(Field::new);
    let has_alpha = header.masks[3] != 0;
    let width = header.width as usize;
    let color = |pixel: u32| {
        let [r, g, b, a] = fields.map(|f| f.get(pixel));
        [r, g, b, if has_alpha { a } else { 255 }]
    };
    let mut rows = 0;
    for (i, row) in pixels.chunks_exact(header.stride()).take(header.height as usize).enumerate() {
        rows += 1;
        let y = header.row(i as u32) as usize;
        let out = &mut image.data_mut().as_chunks_mut::<4>().0[y * width..][..width];
        match header.bits {
            32 => out.iter_mut().zip(row.as_chunks().0).for_each(|(o, &p)| *o = color(u32::from_le_bytes(p))),
            24 => out.iter_mut().zip(row.as_chunks().0).for_each(|(o, &[b, g, r])| *o = [r, g, b, 255]),
            16 => out.iter_mut().zip(row.as_chunks().0).for_each(|(o, &p)| *o = color(u16::from_le_bytes(p).into())),
            bits => {
                let per_byte = 8 / usize::from(bits);
                let mask = ((1u16 << bits) - 1) as u8;
                for (x, o) in out.iter_mut().enumerate() {
                    let shift = 8 - usize::from(bits) * (x % per_byte + 1);
                    *o = palette[usize::from(row[x / per_byte] >> shift & mask)];
                }
            }
        }
    }
    rows == header.height
}

/// Por dónde va la escritura de una imagen comprimida por repeticiones.
struct RleWriter<'a> {
    header: &'a Header,
    palette: &'a [[u8; 4]],
    image: &'a mut Image,
    x: u32,
    /// Fila en el orden del archivo.
    row: u32,
    /// Filas que ya no son transparentes.
    ready: u32,
}

impl RleWriter<'_> {
    /// Pasa a otra posición. Lo que se salta es negro, como todo lo que no se escriba en las filas por las que se pasa.
    fn go_to(&mut self, x: u32, row: u32) {
        (self.x, self.row) = (x, row);
        while self.ready <= row && self.ready < self.header.height {
            let start = self.header.row(self.ready) as usize * self.header.width as usize;
            let line = &mut self.image.data_mut().as_chunks_mut::<4>().0[start..][..self.header.width as usize];
            line.fill([0, 0, 0, 255]);
            self.ready += 1;
        }
    }

    fn put(&mut self, index: u8) {
        if self.row < self.header.height {
            self.image.set_pixel(self.x, self.header.row(self.row), self.palette[usize::from(index)]);
        }
        self.x = self.x.saturating_add(1);
    }
}

/// Deshace la compresión por repeticiones. Devuelve si la imagen está entera.
fn read_rle(header: &Header, pixels: &[u8], palette: &[[u8; 4]], image: &mut Image) -> bool {
    let nibbles = header.encoding == Encoding::Rle4;
    // De un byte, el índice número `k`: en los de cuatro bits va primero el de más peso.
    let index = |byte: u8, k: usize| if nibbles { byte >> (4 * (1 - k % 2)) & 15 } else { byte };
    let mut w = RleWriter { header, palette, image, x: 0, row: 0, ready: 0 };
    w.go_to(0, 0);
    let mut r = Reader::new(pixels);
    while let Ok([count, value]) = r.array::<2>() {
        match (count, value) {
            (0, 0) => w.go_to(0, w.row + 1),
            (0, 1) => {
                w.go_to(0, header.height);
                return true;
            }
            (0, 2) => {
                let Ok([dx, dy]) = r.array::<2>() else { return false };
                w.go_to(w.x.saturating_add(dx.into()), w.row + u32::from(dy));
            }
            (0, n) => {
                // Índices sueltos, hasta una dirección par.
                let bytes = if nibbles { usize::from(n).div_ceil(2) } else { usize::from(n) };
                let literal = r.take_up_to(bytes);
                for k in 0..usize::from(n) {
                    let Some(&byte) = literal.get(if nibbles { k / 2 } else { k }) else { return false };
                    w.put(index(byte, k));
                }
                r.take_up_to(bytes % 2);
            }
            (n, value) => (0..usize::from(n)).for_each(|k| w.put(index(value, k))),
        }
        if w.row >= header.height {
            return true;
        }
    }
    // Sin la marca de final, está entera si se llegó a la última fila.
    w.row + 1 == header.height && w.x >= header.width
}
