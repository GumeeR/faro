//! JPEG: secuencial y progresivo, de 8 bits y con códigos de Huffman, que es todo lo que hay en la web.
//!
//! Las cuentas son las de libjpeg-turbo, la biblioteca de todos los navegadores, y dan los mismos píxeles.

mod color;
mod huffman;
mod idct;
mod scan;

use faro_base::Image;

use self::color::{ColorSpace, Plane, convert_row};
use self::huffman::Table;
use self::scan::Scan;
use crate::color::Converter;
use crate::exif::Orientation;
use crate::reader::Reader;
use crate::{Error, Options, Result};

/// En qué posición del bloque va cada coeficiente: de los más suaves a los más finos.
const ZIGZAG: [u8; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21,
    28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54,
    47, 55, 62, 63,
];

/// Un archivo no puede hacer que se recorra la imagen más veces: con unos pocos bytes por pasada se podría colgar el programa. Los de verdad
/// rara vez pasan de diez.
const MAX_SCANS: usize = 200;
/// En una secuencial cada componente viene entero en una pasada, así que sobran con cuatro. Se dejan algunas más por si se repite alguna.
const MAX_SEQUENTIAL_SCANS: usize = 10;

/// Uno de los planos de la imagen.
#[derive(Debug, Default)]
struct Component {
    id: u8,
    /// Factores de muestreo: bloques que aporta a cada unidad.
    h: usize,
    v: usize,
    quantization_index: usize,
    /// Se fija con la primera pasada en la que aparece: después el archivo puede reutilizar el número.
    quantization: Option<[u16; 64]>,
    /// Bloques con datos.
    blocks_wide: usize,
    blocks_high: usize,
    /// Bloques reservados, con el relleno hasta completar unidades.
    padded_wide: usize,
    /// Los coeficientes de una imagen progresiva, que se completan entre varias pasadas.
    coefficients: Vec<[i16; 64]>,
    plane: Plane,
}

/// La cabecera `SOF` y lo que se deduce de ella.
#[derive(Debug)]
struct Frame {
    width: usize,
    height: usize,
    progressive: bool,
    components: Vec<Component>,
    /// Unidades (grupos de bloques de todos los componentes) a lo ancho y a lo alto.
    units_wide: usize,
    units_high: usize,
    max_v: usize,
}

impl Frame {
    fn parse(marker: u8, data: &[u8]) -> Result<Frame> {
        let mut r = Reader::new(data);
        let precision = r.u8()?;
        let (height, width) = (usize::from(r.u16_be()?), usize::from(r.u16_be()?));
        let count = r.u8()?;
        if precision != 8 {
            return Err(Error::Unsupported("JPEG de más de 8 bits"));
        }
        if width == 0 || height == 0 {
            return Err(Error::Invalid("mide cero píxeles"));
        }
        if !matches!(count, 1 | 3 | 4) {
            return Err(Error::Unsupported("número de componentes de JPEG"));
        }
        let mut components = Vec::new();
        for _ in 0..count {
            let [id, sampling, table] = r.array()?;
            let (h, v) = (usize::from(sampling >> 4), usize::from(sampling & 15));
            if !(1..=4).contains(&h) || !(1..=4).contains(&v) || table > 3 {
                return Err(Error::Invalid("componente de JPEG"));
            }
            components.push(Component { id, h, v, quantization_index: table.into(), ..Component::default() });
        }
        let max_h = components.iter().map(|c| c.h).max().unwrap_or(1);
        let max_v = components.iter().map(|c| c.v).max().unwrap_or(1);
        let (units_wide, units_high) = (width.div_ceil(8 * max_h), height.div_ceil(8 * max_v));
        for c in &mut components {
            if !max_h.is_multiple_of(c.h) || !max_v.is_multiple_of(c.v) {
                return Err(Error::Unsupported("muestreo fraccionario de JPEG"));
            }
            let (w, h) = ((width * c.h).div_ceil(max_h), (height * c.v).div_ceil(max_v));
            (c.blocks_wide, c.blocks_high) = (w.div_ceil(8), h.div_ceil(8));
            c.padded_wide = units_wide * c.h;
            c.plane = Plane {
                samples: Vec::new(),
                stride: c.padded_wide * 8,
                width: w,
                height: h,
                across: max_h / c.h,
                down: max_v / c.v,
            };
        }
        Ok(Frame { width, height, progressive: marker == 0xc2, components, units_wide, units_high, max_v })
    }

    /// Reserva sitio para los píxeles, ya comprobadas las medidas.
    fn allocate(&mut self) {
        for c in &mut self.components {
            let blocks = c.padded_wide * self.units_high * c.v;
            c.plane.samples = vec![0; blocks * 64];
            if self.progressive {
                c.coefficients = vec![[0; 64]; blocks];
            }
        }
    }
}

/// Un marcador y su contenido.
struct Segment<'a> {
    marker: u8,
    data: &'a [u8],
}

/// El siguiente marcador a partir de `pos`, que avanza hasta detrás de él. Salta la basura que haya en medio, como libjpeg.
fn next_segment<'a>(data: &'a [u8], pos: &mut usize) -> Option<Segment<'a>> {
    loop {
        let rest = data.get(*pos..)?;
        let at = rest.windows(2).position(|w| w[0] == 0xff && !matches!(w[1], 0 | 0xff))?;
        let marker = rest[at + 1];
        *pos += at + 2;
        match marker {
            // Sin contenido.
            0x01 | 0xd0..=0xd8 => continue,
            0xd9 => return Some(Segment { marker, data: &[] }),
            _ => {}
        }
        let mut r = Reader::at(data, *pos);
        let len = usize::from(r.u16_be().ok()?);
        let body = r.take(len.checked_sub(2)?).ok()?;
        *pos = r.pos();
        return Some(Segment { marker, data: body });
    }
}

fn is_frame_header(marker: u8) -> bool {
    matches!(marker, 0xc0..=0xcf) && !matches!(marker, 0xc4 | 0xc8 | 0xcc)
}

/// Un trozo de EXIF con la orientación.
fn read_exif(segment: &Segment) -> Option<Orientation> {
    let tiff = segment.data.strip_prefix(b"Exif\0").and_then(|rest| rest.get(1..))?;
    (segment.marker == 0xe1).then(|| Orientation::read(tiff))
}

pub(crate) fn dimensions(data: &[u8]) -> Result<(u32, u32)> {
    let (mut pos, mut orientation) = (2, None);
    while let Some(segment) = next_segment(data, &mut pos) {
        if is_frame_header(segment.marker) {
            let frame = Frame::parse(segment.marker, segment.data)?;
            let orientation = orientation.unwrap_or(Orientation::NORMAL);
            return Ok(orientation.size(frame.width as u32, frame.height as u32));
        }
        if segment.marker == 0xd9 {
            return Err(Error::Invalid("JPEG sin imagen"));
        }
        orientation = orientation.or_else(|| read_exif(&segment));
    }
    Err(Error::Truncated)
}

/// Las medidas, si [`decode`] va a poder enseñar algo. Lee hasta donde empiezan los píxeles de la primera pasada: a partir de ahí nada impide que salga
/// alguna fila, salvo que el archivo se acabe.
pub(crate) fn foresee(data: &[u8], options: &Options) -> Option<(u32, u32)> {
    let (mut decoder, mut pos) = (Decoder::default(), 2);
    loop {
        let segment = next_segment(data, &mut pos)?;
        match segment.marker {
            0xd9 => return None,
            0xda => break drop(decoder.open_scan(&segment).ok()?.tables(&decoder.dc_tables, &decoder.ac_tables).ok()?),
            _ => decoder.segment(&segment, options).ok()?,
        }
    }
    let frame = decoder.frame?;
    // El marcador del final suele ser lo último, pero hay quien escribe algo detrás.
    let end = &data[pos.max(data.len().saturating_sub(1024))..];
    let is_whole = frame.progressive || end.array_windows().any(|pair| *pair == [0xff, 0xd9]);
    is_whole.then(|| decoder.orientation.unwrap_or(Orientation::NORMAL).size(frame.width as u32, frame.height as u32))
}

/// Lo que se va reuniendo al leer los marcadores.
#[derive(Default)]
struct Decoder {
    quantization: [Option<[u16; 64]>; 4],
    dc_tables: [Option<Box<Table>>; 4],
    ac_tables: [Option<Box<Table>>; 4],
    restart_interval: usize,
    frame: Option<Frame>,
    has_jfif: bool,
    /// Transformación de color que declara el marcador de Adobe.
    adobe: Option<u8>,
    orientation: Option<Orientation>,
    /// Los trozos del perfil de color, con su número.
    profile: Vec<(u8, Vec<u8>)>,
    /// Pasadas leídas.
    scans: usize,
}

/// Decodifica un JPEG, ya girado como pida su EXIF. Devuelve también si está entero.
pub(crate) fn decode(data: &[u8], options: &Options) -> Result<(Image, bool)> {
    let mut decoder = Decoder::default();
    let mut pos = 2;
    // Filas de unidades que se pueden enseñar, y si se llegó al final sin tropiezos.
    let (mut rows, mut complete) = (0, false);
    let outcome = loop {
        let Some(segment) = next_segment(data, &mut pos) else { break Ok(()) };
        match segment.marker {
            0xd9 => {
                complete = decoder.scans > 0;
                break Ok(());
            }
            0xda => {
                let is_progressive = decoder.frame.as_ref().is_some_and(|frame| frame.progressive);
                if decoder.scans == if is_progressive { MAX_SCANS } else { MAX_SEQUENTIAL_SCANS } {
                    break Ok(());
                }
                match decoder.scan(&segment, data, &mut pos) {
                    Ok(scanned) => {
                        rows = scanned.rows.max(rows);
                        decoder.scans += 1;
                        if scanned.cut {
                            break Ok(());
                        }
                    }
                    Err(e) => break Err(e),
                }
            }
            _ => {
                if let Err(e) = decoder.segment(&segment, options) {
                    break Err(e);
                }
            }
        }
    };
    if rows == 0 {
        outcome?;
        return Err(Error::Truncated);
    }
    let complete = complete && outcome.is_ok();
    Ok((decoder.finish(rows), complete))
}

impl Decoder {
    fn segment(&mut self, segment: &Segment, options: &Options) -> Result<()> {
        let data = segment.data;
        match segment.marker {
            0xc4 => self.read_huffman_tables(data),
            0xdb => self.read_quantization(data),
            0xdd => {
                self.restart_interval = usize::from(Reader::new(data).u16_be()?);
                Ok(())
            }
            0xe0 => {
                self.has_jfif |= data.starts_with(b"JFIF\0");
                Ok(())
            }
            0xe1 => {
                // Solo cuenta lo que va delante de los píxeles, como en libjpeg.
                if self.scans == 0 {
                    self.orientation = self.orientation.or_else(|| read_exif(segment));
                }
                Ok(())
            }
            0xe2 => {
                if let Some([number, _, rest @ ..]) = data.strip_prefix(b"ICC_PROFILE\0") {
                    self.profile.push((*number, rest.to_vec()));
                }
                Ok(())
            }
            0xee => {
                if let (true, Some(&transform)) = (data.starts_with(b"Adobe"), data.get(11)) {
                    self.adobe = Some(transform);
                }
                Ok(())
            }
            0xc0..=0xc2 => {
                if self.frame.is_some() {
                    return Err(Error::Invalid("dos imágenes en un JPEG"));
                }
                let frame = Frame::parse(segment.marker, data)?;
                options.check(frame.width as u32, frame.height as u32)?;
                self.frame = Some(frame);
                Ok(())
            }
            marker if is_frame_header(marker) => Err(Error::Unsupported("JPEG aritmético, jerárquico o sin pérdidas")),
            _ => Ok(()),
        }
    }

    fn read_quantization(&mut self, data: &[u8]) -> Result<()> {
        let mut r = Reader::new(data);
        while !r.rest().is_empty() {
            let head = r.u8()?;
            let slot = self.quantization.get_mut(usize::from(head & 15)).ok_or(Error::Invalid("tabla de JPEG"))?;
            let mut table = [0; 64];
            for &at in &ZIGZAG {
                table[usize::from(at)] = if head >> 4 == 0 { u16::from(r.u8()?) } else { r.u16_be()? };
            }
            *slot = Some(table);
        }
        Ok(())
    }

    fn read_huffman_tables(&mut self, data: &[u8]) -> Result<()> {
        let mut r = Reader::new(data);
        while !r.rest().is_empty() {
            let head = r.u8()?;
            let counts: [u8; 16] = r.array()?;
            let values = r.take(counts.iter().map(|&c| usize::from(c)).sum())?;
            let tables = if head >> 4 == 0 { &mut self.dc_tables } else { &mut self.ac_tables };
            let slot = tables.get_mut(usize::from(head & 15)).ok_or(Error::Invalid("tabla de JPEG"))?;
            *slot = Some(Box::new(Table::new(&counts, values)?));
        }
        Ok(())
    }

    /// Lee la cabecera de una pasada.
    fn open_scan(&mut self, segment: &Segment) -> Result<Scan> {
        let frame = self.frame.as_mut().ok_or(Error::Invalid("píxeles de JPEG antes de la cabecera"))?;
        let scan = Scan::parse(segment.data, frame)?;
        for &(index, ..) in &scan.components {
            let c = &mut frame.components[index];
            if c.quantization.is_none() {
                let table = self.quantization[c.quantization_index];
                c.quantization = Some(table.ok_or(Error::Invalid("falta una tabla de cuantización de JPEG"))?);
            }
        }
        Ok(scan)
    }

    /// Lee una pasada: su cabecera y los datos comprimidos que la siguen, hasta donde deja `pos`.
    fn scan(&mut self, segment: &Segment, data: &[u8], pos: &mut usize) -> Result<scan::Scanned> {
        let scan = self.open_scan(segment)?;
        let frame = self.frame.as_mut().expect("la pasada es de alguna imagen");
        if self.scans == 0 {
            frame.allocate();
        }
        let tables = scan.tables(&self.dc_tables, &self.ac_tables)?;
        let (scanned, end) = scan.run(frame, &tables, self.restart_interval, data, *pos)?;
        *pos = end;
        Ok(scanned)
    }

    /// Lo que significan los componentes, con las mismas reglas que libjpeg.
    fn color_space(&self, frame: &Frame) -> ColorSpace {
        let ids: Vec<u8> = frame.components.iter().map(|c| c.id).collect();
        match (ids.len(), self.adobe) {
            (1, _) => ColorSpace::Gray,
            (3, _) if self.has_jfif => ColorSpace::YCbCr,
            (3, Some(0)) => ColorSpace::Rgb,
            (3, None) if ids == *b"RGB" => ColorSpace::Rgb,
            (3, _) => ColorSpace::YCbCr,
            (_, None | Some(0)) => ColorSpace::Cmyk,
            _ => ColorSpace::Ycck,
        }
    }

    /// De los coeficientes o las muestras a los píxeles.
    fn finish(mut self, rows: usize) -> Image {
        let mut frame = self.frame.take().expect("se han leído filas de una imagen");
        if frame.progressive {
            frame.components.iter_mut().for_each(scan::reconstruct);
        }
        for c in frame.components.iter_mut().filter(|c| c.quantization.is_none()) {
            // Ninguna pasada ha hablado de él: es neutro.
            c.plane.samples.fill(128);
        }
        let space = self.color_space(&frame);
        let mut image = Image::new(frame.width as u32, frame.height as u32);
        let mut lines = vec![vec![0; frame.width]; frame.components.len()];
        let mut sums = Vec::new();
        let mut visible = rows * 8 * frame.max_v;
        if rows < frame.units_high && frame.components.iter().any(|c| c.plane.down == 2) {
            // Para interpolar las últimas filas hacen falta las siguientes, que no están.
            visible -= frame.max_v;
        }
        for (y, out) in image.data_mut().chunks_exact_mut(frame.width * 4).enumerate().take(visible) {
            for (c, line) in frame.components.iter().zip(&mut lines) {
                c.plane.upsample(y, line, &mut sums);
            }
            convert_row(space, &lines, out);
        }
        drop(frame);
        // Un perfil de imprenta describe tintas, y a estas alturas ya no quedan.
        if !matches!(space, ColorSpace::Cmyk | ColorSpace::Ycck) {
            self.profile.sort_by_key(|&(number, _)| number);
            let profile: Vec<u8> = self.profile.into_iter().flat_map(|(_, piece)| piece).collect();
            if let Some(converter) = Converter::from_icc(&profile) {
                converter.apply(&mut image);
            }
        }
        self.orientation.unwrap_or(Orientation::NORMAL).apply(image)
    }
}
