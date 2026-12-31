//! WebM, que es Matroska con menos cosas: elementos EBML unos dentro de otros.
//!
//! Un elemento lleva un identificador, su medida y su contenido. La medida puede ser desconocida, en lo que se genera sobre la marcha: entonces acaba donde
//! empieza otro que no puede ir dentro.

use crate::demuxer::{Input, Output};
use crate::reader::Reader;
use crate::{Codec, Error, Header, Kind, Sample, Time, Track};

const EBML: u32 = 0x1a45_dfa3;
const SEGMENT: u32 = 0x1853_8067;
const INFO: u32 = 0x1549_a966;
const TRACKS: u32 = 0x1654_ae6b;
const CLUSTER: u32 = 0x1f43_b675;
const TIMESTAMP: u32 = 0xe7;
const SIMPLE_BLOCK: u32 = 0xa3;
const BLOCK_GROUP: u32 = 0xa0;
const CUES: u32 = 0x1c53_bb6b;

/// Lo que mide como mucho un elemento que hay que leer entero.
const MAX_ELEMENT: u64 = 256 << 20;

/// Pistas que se miran.
const MAX_TRACKS: usize = 64;

struct Lane {
    number: u64,
    /// Lo que dura cada muestra, si es fijo.
    duration: Time,
    is_audio: bool,
    /// Lo que se adelanta: el sonido del principio que solo sirve para que el descodificador arranque.
    delay: Time,
}

pub(crate) struct Parser {
    at: u64,
    /// Nanosegundos por unidad de tiempo.
    scale: u64,
    duration: Option<Time>,
    lanes: Vec<Lane>,
    has_header: bool,
    /// La hora del grupo en el que se está.
    cluster: u64,
    /// Dónde empieza lo de dentro del segmento: las posiciones se cuentan desde ahí.
    segment: u64,
    /// El índice, si lo lleva y ya ha llegado: hora y posición de algunos grupos.
    cues: Vec<(Time, u64)>,
}

impl Default for Parser {
    fn default() -> Parser {
        Parser {
            at: 0,
            scale: 1_000_000,
            duration: None,
            lanes: Vec::new(),
            has_header: false,
            cluster: 0,
            segment: 0,
            cues: Vec::new(),
        }
    }
}

impl Parser {
    /// Se va a seguir por esa posición del archivo.
    pub fn restart(&mut self, at: u64) {
        (self.at, self.cluster) = (at, 0);
    }

    /// Desde dónde hay que leer para enseñar un momento.
    pub fn locate(&self, at: Time) -> Option<u64> {
        self.cues.iter().filter(|cue| cue.0 <= at).max_by_key(|cue| cue.0).or(self.cues.first()).map(|cue| cue.1)
    }

    /// Lee lo que se pueda y dice desde qué posición sigue haciendo falta lo recibido.
    pub fn read(&mut self, input: &Input, out: &mut Output) -> Result<u64, Error> {
        while let Some((id, head, size)) = next_element(input.from(self.at))? {
            // En estos se entra: lo de dentro se lee como si fuera de fuera, y así da igual que no se sepa dónde acaban.
            if matches!(id, SEGMENT | CLUSTER) {
                self.at += head as u64;
                if id == SEGMENT {
                    self.segment = self.at;
                }
                continue;
            }
            let size = size.ok_or(Error::Broken("un elemento sin medida"))?;
            let end = self.at.saturating_add(head as u64).saturating_add(size);
            if matches!(id, EBML | INFO | TRACKS | TIMESTAMP | SIMPLE_BLOCK | BLOCK_GROUP | CUES) {
                if size > MAX_ELEMENT {
                    return Err(Error::TooLarge);
                }
                let Some(all) = input.part(self.at, head + size as usize) else { break };
                self.element(id, Reader::new(&all[head..]), out)?;
            }
            self.at = end;
        }
        Ok(self.at)
    }

    fn element(&mut self, id: u32, mut content: Reader<'_>, out: &mut Output) -> Result<(), Error> {
        match id {
            INFO => {
                let mut length = None;
                for (id, content) in elements(content) {
                    match id {
                        0x2a_d7b1 => self.scale = unsigned(content)?.clamp(1, 1_000_000_000),
                        0x4489 => length = Some(float(content)?),
                        _ => {}
                    }
                }
                let length = length.filter(|units| units.is_finite() && *units > 0.0);
                self.duration = length.map(|units| (units * self.scale as f64 / 1000.0) as Time);
            }
            TRACKS => {
                let (mut header, mut is_encrypted) = (Header { duration: self.duration, ..Header::default() }, false);
                self.lanes.clear();
                for (_, entry) in elements(content).filter(|(id, _)| *id == 0xae).take(MAX_TRACKS) {
                    match track(entry) {
                        Ok(Some((track, lane))) => {
                            header.tracks.push(track);
                            self.lanes.push(lane);
                        }
                        Ok(None) => {}
                        Err(Error::Encrypted) => is_encrypted = true,
                        Err(error) => return Err(error),
                    }
                }
                if header.tracks.is_empty() {
                    return Err(if is_encrypted { Error::Encrypted } else { Error::Unknown });
                }
                self.has_header = true;
                out.set_header(header);
            }
            CUES => {
                self.cues.clear();
                for (_, point) in elements(content).filter(|(id, _)| *id == 0xbb) {
                    let mut found = (None, None);
                    for (id, content) in elements(point) {
                        match id {
                            0xb3 => found.0 = Some(unsigned(content)?),
                            0xb7 => {
                                let place = elements(content).find(|(id, _)| *id == 0xf1);
                                found.1 = place.map(|(_, content)| unsigned(content)).transpose()?;
                            }
                            _ => {}
                        }
                    }
                    if let (Some(units), Some(place)) = found {
                        let at = (u128::from(units) * u128::from(self.scale) / 1000).min(1 << 60) as Time;
                        self.cues.push((at, self.segment.saturating_add(place)));
                    }
                }
            }
            TIMESTAMP => self.cluster = unsigned(content)?,
            SIMPLE_BLOCK => self.block(&mut content, None, None, out)?,
            BLOCK_GROUP => {
                let (mut block, mut duration, mut is_key) = (None, None, true);
                for (id, content) in elements(content) {
                    match id {
                        0xa1 => block = Some(content),
                        0x9b => duration = Some(unsigned(content)?),
                        // Depende de otra.
                        0xfb => is_key = false,
                        _ => {}
                    }
                }
                if let Some(mut block) = block {
                    self.block(&mut block, duration, Some(is_key), out)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn block(
        &self,
        block: &mut Reader<'_>,
        duration: Option<u64>,
        is_key: Option<bool>,
        out: &mut Output,
    ) -> Result<(), Error> {
        if !self.has_header {
            return Err(Error::Broken("datos antes que las pistas"));
        }
        let number = variable(block, true)?.unwrap_or_default();
        let shift = i64::from(block.u16()? as i16);
        let flags = block.u8()?;
        let Some(lane) = self.lanes.iter().find(|lane| lane.number == number) else { return Ok(()) };
        let to_time =
            |units: i64| (i128::from(units) * i128::from(self.scale) / 1000).clamp(-(1 << 60), 1 << 60) as Time;
        let at = to_time((self.cluster.min(1 << 60) as i64).saturating_add(shift)) - lane.delay;
        let is_key = lane.is_audio || is_key.unwrap_or(flags & 0x80 != 0);
        let parts = unlace(block, flags >> 1 & 3)?;
        let each = match duration {
            Some(units) => to_time(units.min(1 << 60) as i64) / parts.len().max(1) as Time,
            None => lane.duration,
        };
        for (i, data) in parts.into_iter().enumerate() {
            let at = at + each * i as Time;
            out.samples.push_back(Sample {
                track: number as u32,
                at,
                order: at,
                duration: each,
                is_key,
                data: data.into(),
            });
        }
        Ok(())
    }
}

/// Los trozos de un bloque que lleva varios.
fn unlace<'a>(block: &mut Reader<'a>, how: u8) -> Result<Vec<&'a [u8]>, Error> {
    if how == 0 {
        return Ok(vec![block.rest()]);
    }
    let count = usize::from(block.u8()?) + 1;
    let mut sizes = Vec::with_capacity(count);
    match how {
        1 => {
            for _ in 1..count {
                let mut size = 0;
                loop {
                    let byte = usize::from(block.u8()?);
                    size += byte;
                    if byte < 255 {
                        break;
                    }
                }
                sizes.push(size);
            }
        }
        2 => sizes.resize(count - 1, block.rest().len() / count),
        _ => {
            let mut size = 0i64;
            for i in 1..count {
                let before = block.rest().len();
                let value = variable(block, true)?.ok_or(Error::Broken("un trozo sin medida"))? as i64;
                let bytes = before - block.rest().len();
                // El primero va tal cual; los demás son lo que cambian respecto al anterior.
                size = if i == 1 { value } else { size + value - ((1i64 << (7 * bytes - 1)) - 1) };
                sizes.push(usize::try_from(size).map_err(|_| Error::Broken("un trozo de medida negativa"))?);
            }
        }
    }
    let mut parts = sizes.into_iter().map(|size| block.take(size)).collect::<Result<Vec<_>, _>>()?;
    parts.push(block.rest());
    Ok(parts)
}

fn track(entry: Reader<'_>) -> Result<Option<(Track, Lane)>, Error> {
    let (mut number, mut kind, mut codec, mut config, mut duration) = (0, 0, &[][..], &[][..], 0);
    let mut delay = 0;
    let (mut width, mut height, mut rate, mut channels) = (0, 0, 8000.0, 1);
    for (id, content) in elements(entry) {
        match id {
            0xd7 => number = unsigned(content)?,
            0x83 => kind = unsigned(content)?,
            0x86 => codec = content.rest(),
            0x63a2 => config = content.rest(),
            0x23_e383 => duration = unsigned(content)?,
            0x56aa => delay = unsigned(content)?,
            0xe0 => {
                for (id, content) in elements(content) {
                    match id {
                        0xb0 => width = unsigned(content)?,
                        0xba => height = unsigned(content)?,
                        _ => {}
                    }
                }
            }
            0xe1 => {
                for (id, content) in elements(content) {
                    match id {
                        0xb5 => rate = float(content)?,
                        0x9f => channels = unsigned(content)?,
                        _ => {}
                    }
                }
            }
            // ContentEncodings: comprimido o cifrado.
            0x6d80 => {
                let is_encrypted = elements(content).any(|(_, one)| elements(one).any(|(id, _)| id == 0x5035));
                return if is_encrypted { Err(Error::Encrypted) } else { Ok(None) };
            }
            _ => {}
        }
    }
    let codec = codec.split(|b| *b == 0).next().unwrap_or_default();
    let (codec, is_audio) = match codec {
        b"V_VP9" => (Codec::Vp9, false),
        b"V_AV1" => (Codec::Av1, false),
        b"V_MPEG4/ISO/AVC" => (Codec::H264, false),
        b"V_MPEGH/ISO/HEVC" => (Codec::Hevc, false),
        b"A_OPUS" => (Codec::Opus, true),
        b"A_VORBIS" => (Codec::Vorbis, true),
        b"A_FLAC" => (Codec::Flac, true),
        b"A_AAC" => (Codec::Aac, true),
        b"A_MPEG/L3" => (Codec::Mp3, true),
        _ => return Ok(None),
    };
    if number == 0 || number > u64::from(u32::MAX) || is_audio != (kind == 2) {
        return Err(Error::Broken("una pista mal descrita"));
    }
    // Delante de los metadatos de FLAC va su marca, que en MP4 no está.
    let config = if codec == Codec::Flac { config.strip_prefix(b"fLaC").unwrap_or(config) } else { config };
    let kind = if is_audio {
        let rate = if rate.is_finite() { rate.clamp(1.0, 768_000.0) as u32 } else { 48_000 };
        Kind::Audio { rate, channels: channels.clamp(1, 64) as u32 }
    } else {
        Kind::Video { width: width.min(1 << 16) as u32, height: height.min(1 << 16) as u32 }
    };
    let lane = Lane {
        number,
        duration: (duration / 1000).min(1 << 40) as Time,
        is_audio,
        delay: (delay / 1000).min(1 << 40) as Time,
    };
    Ok(Some((Track { id: number as u32, kind, codec, config: config.into() }, lane)))
}

// ---------------------------------------------------------------------- EBML

/// El identificador del primer elemento, lo que mide su cabecera y lo que mide su contenido, si lo dice. `None` si falta por llegar.
fn next_element(data: &[u8]) -> Result<Option<(u32, usize, Option<u64>)>, Error> {
    let Some(first) = data.first() else { return Ok(None) };
    let id_size = first.leading_zeros() as usize + 1;
    if id_size > 4 {
        return Err(Error::Broken("un identificador imposible"));
    }
    let Some(second) = data.get(id_size) else { return Ok(None) };
    let head = id_size + second.leading_zeros() as usize + 1;
    if data.len() < head {
        return Ok(None);
    }
    let mut reader = Reader::new(data);
    let id = reader.number(id_size)? as u32;
    Ok(Some((id, head, variable(&mut reader, false)?)))
}

/// Un número de longitud variable: los ceros de delante dicen cuántos octetos son. Todo unos es «no se sabe», salvo que `is_plain`.
fn variable(reader: &mut Reader<'_>, is_plain: bool) -> Result<Option<u64>, Error> {
    let first = *reader.rest().first().ok_or(Error::Broken("se acaba antes de tiempo"))?;
    let size = first.leading_zeros() as usize + 1;
    if size > 8 {
        return Err(Error::Broken("una medida imposible"));
    }
    let mask = (1u64 << (7 * size)) - 1;
    let value = reader.number(size)? & mask;
    Ok((is_plain || value != mask).then_some(value))
}

fn elements(reader: Reader<'_>) -> impl Iterator<Item = (u32, Reader<'_>)> {
    let mut data = reader.rest();
    std::iter::from_fn(move || {
        let (id, head, size) = next_element(data).ok()??;
        let end = head.checked_add(usize::try_from(size?).ok()?)?;
        let (one, rest) = data.split_at_checked(end)?;
        data = rest;
        Some((id, Reader::new(&one[head..])))
    })
}

fn unsigned(mut content: Reader<'_>) -> Result<u64, Error> {
    let size = content.rest().len();
    if size > 8 { Err(Error::Broken("un número demasiado largo")) } else { content.number(size) }
}

fn float(mut content: Reader<'_>) -> Result<f64, Error> {
    match content.rest().len() {
        0 => Ok(0.0),
        4 => Ok(f64::from(f32::from_bits(content.u32()?))),
        8 => Ok(f64::from_bits(content.u64()?)),
        _ => Err(Error::Broken("un número con decimales de medida rara")),
    }
}
