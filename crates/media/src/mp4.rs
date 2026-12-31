//! MP4 (ISO/IEC 14496-12), entero o en fragmentos.
//!
//! Un MP4 es una lista de cajas. `moov` describe las pistas y dice dónde está cada muestra; los datos van en `mdat`. En los archivos por fragmentos cada
//! `moof` describe las muestras del `mdat` que lo sigue.

use std::collections::VecDeque;

use crate::demuxer::{Input, Output};
use crate::reader::{Reader, to_time};
use crate::{Codec, Error, Header, Kind, Sample, Time, Track};

/// Muestras que puede describir un archivo: más de un día a cien por segundo.
const MAX_SAMPLES: usize = 10_000_000;

/// Lo que mide como mucho una caja que hay que leer entera.
const MAX_BOX: u64 = 256 << 20;

/// Los tipos de caja con los que puede empezar un archivo.
pub(crate) fn is_start(kind: &[u8]) -> bool {
    matches!(
        kind,
        b"ftyp" | b"styp" | b"moov" | b"moof" | b"mdat" | b"free" | b"skip" | b"wide" | b"sidx" | b"emsg" | b"prft"
    )
}

/// Dónde está una muestra y cuándo toca.
struct Entry {
    offset: u64,
    size: u32,
    sample: Timing,
}

impl Entry {
    fn read(&self, input: &Input) -> Option<Sample> {
        let data = input.part(self.offset, self.size as usize)?;
        let Timing { track, at, order, duration, is_key } = self.sample;
        Some(Sample { track, at, order, duration, is_key, data: data.into() })
    }
}

#[derive(Clone, Copy)]
struct Timing {
    track: u32,
    at: Time,
    order: Time,
    duration: Time,
    is_key: bool,
}

/// Lo que hay que recordar de una pista para entender sus fragmentos.
struct Plan {
    id: u32,
    scale: u32,
    /// Lo que se suma a las horas, por la lista de edición, en unidades de la pista.
    shift: i64,
    duration: u32,
    size: u32,
    flags: u32,
    /// Dónde sigue si un fragmento no lo dice.
    next: u64,
}

#[derive(Default)]
pub(crate) struct Parser {
    /// Por dónde se va leyendo.
    at: u64,
    plans: Vec<Plan>,
    has_header: bool,
    /// Todas las muestras que describe `moov`, en el orden del archivo, y por cuál se va.
    table: Vec<Entry>,
    next: usize,
    /// Las de los fragmentos que faltan por entregar.
    wanted: VecDeque<Entry>,
}

impl Parser {
    /// Se va a seguir por esa posición del archivo.
    pub fn restart(&mut self, at: u64) {
        self.wanted.clear();
        self.next = self.table.partition_point(|entry| entry.offset < at);
        // Con la tabla no hace falta volver a mirar las cajas.
        self.at = if self.table.is_empty() || at == 0 { at } else { u64::MAX };
    }

    /// Lo siguiente que hace falta está en otra parte: detrás de los datos, si aún no se ha visto su descripción, o delante de lo que se ha recibido.
    pub fn wants(&self, input: &Input) -> Option<u64> {
        if !self.has_header {
            return (self.at > input.end()).then_some(self.at);
        }
        self.table.get(self.next).map(|entry| entry.offset).filter(|offset| *offset < input.start())
    }

    /// Desde dónde hay que leer para enseñar un momento.
    pub fn locate(&self, at: Time) -> Option<u64> {
        let place = |plan: &Plan| {
            let own = self.table.iter().filter(|entry| entry.sample.track == plan.id && entry.sample.is_key);
            own.clone().filter(|entry| entry.sample.at <= at).max_by_key(|entry| entry.sample.at).or(own.clone().next())
        };
        self.plans.iter().filter_map(place).map(|entry| entry.offset).min()
    }

    /// Lee lo que se pueda y dice desde qué posición sigue haciendo falta lo recibido.
    pub fn read(&mut self, input: &Input, out: &mut Output) -> Result<u64, Error> {
        while let Some((kind, head, size)) = next_box(input.from(self.at))? {
            let end = self.at.saturating_add(size);
            match &kind {
                b"moov" | b"moof" => {
                    if size > MAX_BOX {
                        return Err(Error::TooLarge);
                    }
                    let Some(body) = input.part(self.at, size as usize) else { break };
                    let body = Reader::new(&body[head..]);
                    if &kind == b"moov" {
                        self.movie(body, out)?;
                    } else if self.has_header {
                        self.fragment(body, self.at)?;
                    } else {
                        return Err(Error::Broken("un fragmento sin cabecera"));
                    }
                }
                // Lo de dentro se busca por su posición. Lo demás no hace falta.
                _ => {}
            }
            if end > input.end() && &kind == b"mdat" {
                // El resto de la caja aún está por llegar, pero lo que ya está se puede ir entregando.
                self.at = end;
                break;
            }
            self.at = end;
        }
        while let Some(entry) = self.table.get(self.next) {
            let Some(sample) = entry.read(input) else { break };
            out.samples.push_back(sample);
            self.next += 1;
        }
        while let Some(sample) = self.wanted.front().and_then(|entry| entry.read(input)) {
            out.samples.push_back(sample);
            self.wanted.pop_front();
        }
        Ok(match self.table.get(self.next).or(self.wanted.front()) {
            Some(entry) => entry.offset.min(self.at),
            None if self.has_header => self.at,
            // Los datos van delante de su descripción: hay que guardarlos.
            None => 0,
        })
    }

    // ------------------------------------------------------------------ moov

    fn movie(&mut self, body: Reader<'_>, out: &mut Output) -> Result<(), Error> {
        let (mut header, mut plans, mut entries) = (Header::default(), Vec::new(), Vec::new());
        let (mut is_encrypted, mut length) = (false, None);
        let mut movie_scale = 1;
        for (kind, content) in boxes(body) {
            match &kind {
                b"mvhd" => {
                    let (scale, duration) = scale_and_duration(content)?;
                    movie_scale = scale;
                    length = duration.map(|units| to_time(units, scale));
                }
                b"trak" => match track(content, movie_scale) {
                    Ok(Some((track, plan, tables))) => {
                        tables.entries(&plan, &mut entries)?;
                        header.tracks.push(track);
                        plans.push(plan);
                    }
                    Ok(None) => {}
                    Err(Error::Encrypted) => is_encrypted = true,
                    Err(error) => return Err(error),
                },
                _ => {}
            }
        }
        if let Some(extends) = find(body, b"mvex") {
            for (kind, mut content) in boxes(extends) {
                match &kind {
                    b"mehd" => {
                        let version = content.u32()? >> 24;
                        let units = if version == 1 { content.u64()? } else { u64::from(content.u32()?) };
                        length = Some(to_time(units as i64, movie_scale));
                    }
                    b"trex" => {
                        content.u32()?;
                        let id = content.u32()?;
                        content.u32()?;
                        let defaults = (content.u32()?, content.u32()?, content.u32()?);
                        if let Some(plan) = plans.iter_mut().find(|plan| plan.id == id) {
                            (plan.duration, plan.size, plan.flags) = defaults;
                        }
                    }
                    _ => {}
                }
            }
        }
        if header.tracks.is_empty() {
            return Err(if is_encrypted { Error::Encrypted } else { Error::Unknown });
        }
        header.duration = length.filter(|length| *length > 0);
        entries.sort_by_key(|entry| entry.offset);
        (self.plans, self.has_header, self.table, self.next) = (plans, true, entries, 0);
        self.wanted.clear();
        out.set_header(header);
        Ok(())
    }

    // ------------------------------------------------------------------ moof

    fn fragment(&mut self, body: Reader<'_>, start: u64) -> Result<(), Error> {
        let mut entries = Vec::new();
        // Donde acaban los datos de una pista empiezan los de la siguiente, si no dice otra cosa.
        let mut end = start;
        for (kind, content) in boxes(body) {
            if &kind == b"traf" {
                self.track_fragment(content, start, &mut end, &mut entries)?;
            }
        }
        if self.wanted.len() + entries.len() > MAX_SAMPLES {
            return Err(Error::TooLarge);
        }
        entries.sort_by_key(|entry| entry.offset);
        self.wanted.extend(entries);
        Ok(())
    }

    fn track_fragment(
        &mut self,
        body: Reader<'_>,
        start: u64,
        end: &mut u64,
        entries: &mut Vec<Entry>,
    ) -> Result<(), Error> {
        let mut header = find(body, b"tfhd").ok_or(Error::Broken("un fragmento sin tfhd"))?;
        let flags = header.u32()? & 0xff_ffff;
        let id = header.u32()?;
        // De una pista que no se entiende no se quiere nada.
        let Some(plan) = self.plans.iter_mut().find(|plan| plan.id == id) else { return Ok(()) };
        let mut base = if flags & 1 != 0 { header.u64()? } else { start };
        if flags & 1 == 0 && flags & 0x2_0000 == 0 {
            base = *end;
        }
        if flags & 2 != 0 {
            header.u32()?;
        }
        let duration = if flags & 8 != 0 { header.u32()? } else { plan.duration };
        let size = if flags & 0x10 != 0 { header.u32()? } else { plan.size };
        let default_flags = if flags & 0x20 != 0 { header.u32()? } else { plan.flags };
        if let Some(mut time) = find(body, b"tfdt") {
            let version = time.u32()? >> 24;
            plan.next = if version == 1 { time.u64()? } else { u64::from(time.u32()?) };
        }
        let mut offset = base;
        for (kind, mut run) in boxes(body) {
            if &kind != b"trun" {
                continue;
            }
            let word = run.u32()?;
            let (version, flags) = (word >> 24, word & 0xff_ffff);
            let count = run.u32()? as usize;
            if flags & 1 != 0 {
                offset = base.saturating_add_signed(i64::from(run.u32()? as i32));
            }
            let first_flags = if flags & 4 != 0 { Some(run.u32()?) } else { None };
            if entries.len() + count > MAX_SAMPLES {
                return Err(Error::TooLarge);
            }
            for i in 0..count {
                let duration = if flags & 0x100 != 0 { run.u32()? } else { duration };
                let size = if flags & 0x200 != 0 { run.u32()? } else { size };
                let own = if flags & 0x400 != 0 { Some(run.u32()?) } else { None };
                let own = own.or(first_flags.filter(|_| i == 0)).unwrap_or(default_flags);
                let delay = if flags & 0x800 != 0 { signed(run.u32()?, version) } else { 0 };
                entries.push(Entry {
                    offset,
                    size,
                    sample: plan.timing(plan.next, delay, duration, own & 0x1_0000 == 0),
                });
                offset = offset.saturating_add(u64::from(size));
                plan.next = plan.next.saturating_add(u64::from(duration));
            }
        }
        *end = offset;
        Ok(())
    }
}

/// El retraso de una imagen puede ser negativo en la versión 1. En la 0 no debería, pero hay quien lo escribe así.
fn signed(value: u32, _version: u32) -> i64 {
    i64::from(value as i32)
}

impl Plan {
    fn timing(&self, order: u64, delay: i64, duration: u32, is_key: bool) -> Timing {
        let order = (order.min(1 << 60) as i64).saturating_add(self.shift);
        let (from, to) = (to_time(order + delay, self.scale), to_time(order + delay + i64::from(duration), self.scale));
        Timing { track: self.id, at: from, order: to_time(order, self.scale), duration: to - from, is_key }
    }
}

// ---------------------------------------------------------------------- cajas

/// El tipo de la primera caja, lo que mide su cabecera y lo que mide entera. `None` si falta por llegar.
fn next_box(data: &[u8]) -> Result<Option<([u8; 4], usize, u64)>, Error> {
    let mut reader = Reader::new(data);
    if data.len() < 8 {
        return Ok(None);
    }
    let size = reader.u32()?;
    let mut kind = [0; 4];
    kind.copy_from_slice(reader.take(4)?);
    let (head, size) = match size {
        // Hasta el final del archivo.
        0 => (8, u64::MAX),
        1 if data.len() < 16 => return Ok(None),
        1 => (16, reader.u64()?),
        size => (8, u64::from(size)),
    };
    if size < head {
        Err(Error::Broken("una caja más pequeña que su cabecera"))
    } else {
        Ok(Some((kind, head as usize, size)))
    }
}

/// Las cajas que hay dentro de otra. Se para en la primera que no quepa.
fn boxes(reader: Reader<'_>) -> impl Iterator<Item = ([u8; 4], Reader<'_>)> {
    let mut data = reader.rest();
    std::iter::from_fn(move || {
        let (kind, head, size) = next_box(data).ok()??;
        let size = if size == u64::MAX { data.len() } else { usize::try_from(size).ok()? };
        let (one, rest) = data.split_at_checked(size)?;
        data = rest;
        Some((kind, Reader::new(&one[head..])))
    })
}

fn find<'a>(reader: Reader<'a>, kind: &[u8; 4]) -> Option<Reader<'a>> {
    boxes(reader).find(|(own, _)| own == kind).map(|(_, content)| content)
}

fn need<'a>(reader: Reader<'a>, kind: &[u8; 4]) -> Result<Reader<'a>, Error> {
    find(reader, kind).ok_or(Error::Broken("falta una caja obligatoria"))
}

/// Las unidades por segundo y la duración de `mvhd` y `mdhd`, que empiezan igual.
fn scale_and_duration(mut content: Reader<'_>) -> Result<(u32, Option<i64>), Error> {
    let version = content.u32()? >> 24;
    let wide = if version == 1 { 8 } else { 4 };
    content.take(wide * 2)?;
    let scale = content.u32()?;
    let duration = content.number(wide)?;
    let is_unknown = duration == if version == 1 { u64::MAX } else { u64::from(u32::MAX) };
    if scale == 0 {
        return Err(Error::Broken("un reloj que no avanza"));
    }
    Ok((scale, (!is_unknown).then_some(duration.min(1 << 60) as i64)))
}

// ---------------------------------------------------------------------- trak

fn track(body: Reader<'_>, movie_scale: u32) -> Result<Option<(Track, Plan, Tables)>, Error> {
    let mut header = need(body, b"tkhd")?;
    let version = header.u32()? >> 24;
    header.take(if version == 1 { 16 } else { 8 })?;
    let id = header.u32()?;
    let media = need(body, b"mdia")?;
    let (scale, _) = scale_and_duration(need(media, b"mdhd")?)?;
    let table = need(need(media, b"minf")?, b"stbl")?;
    let Some((kind, codec, config)) = description(need(table, b"stsd")?)? else { return Ok(None) };
    let shift = find(body, b"edts").and_then(|edits| find(edits, b"elst"));
    let shift = shift.map_or(Ok(0), |edits| edit_shift(edits, scale, movie_scale))?;
    let plan = Plan { id, scale, shift, duration: 0, size: 0, flags: 0, next: 0 };
    Ok(Some((Track { id, kind, codec, config: config.into() }, plan, Tables::read(table)?)))
}

/// Cuánto hay que mover las horas de una pista. Se entienden las listas de edición corrientes: una espera al principio, y quitar lo primero.
fn edit_shift(mut edits: Reader<'_>, scale: u32, movie_scale: u32) -> Result<i64, Error> {
    let version = edits.u32()? >> 24;
    let count = edits.u32()?;
    let mut wait = 0i64;
    for _ in 0..count.min(16) {
        let (length, from) = if version == 1 {
            (edits.u64()?, edits.u64()? as i64)
        } else {
            (u64::from(edits.u32()?), i64::from(edits.u32()? as i32))
        };
        edits.u32()?;
        if from >= 0 {
            return Ok(wait.saturating_sub(from.min(1 << 60)));
        }
        let length = i128::from(length) * i128::from(scale) / i128::from(movie_scale.max(1));
        wait = wait.saturating_add(length.clamp(0, 1 << 60) as i64);
    }
    Ok(wait)
}

/// Qué lleva una pista y con qué. `None` si no se entiende.
fn description(mut table: Reader<'_>) -> Result<Option<(Kind, Codec, Vec<u8>)>, Error> {
    table.u64()?;
    for (kind, mut entry) in boxes(table) {
        entry.take(8)?;
        match &kind {
            b"encv" | b"enca" => return Err(Error::Encrypted),
            b"avc1" | b"avc3" | b"hvc1" | b"hev1" | b"vp09" | b"av01" => {
                entry.take(16)?;
                let (width, height) = (u32::from(entry.u16()?), u32::from(entry.u16()?));
                entry.take(50)?;
                let (codec, config) = match &kind {
                    b"avc1" | b"avc3" => (Codec::H264, b"avcC"),
                    b"hvc1" | b"hev1" => (Codec::Hevc, b"hvcC"),
                    b"vp09" => (Codec::Vp9, b"vpcC"),
                    _ => (Codec::Av1, b"av1C"),
                };
                let config = need(entry, config)?.rest().to_vec();
                return Ok(Some((Kind::Video { width, height }, codec, config)));
            }
            b"mp4a" | b"Opus" | b"fLaC" | b".mp3" => {
                let version = entry.u16()?;
                entry.take(6)?;
                let channels = u32::from(entry.u16()?);
                entry.take(6)?;
                let rate = entry.u32()? >> 16;
                // QuickTime alarga la entrada.
                entry.take(match version {
                    1 => 16,
                    2 => 36,
                    _ => 0,
                })?;
                let audio = Kind::Audio { rate, channels };
                return Ok(match &kind {
                    b".mp3" => Some((audio, Codec::Mp3, Vec::new())),
                    b"Opus" => Some((audio, Codec::Opus, opus_head(need(entry, b"dOps")?)?)),
                    b"fLaC" => {
                        let mut config = need(entry, b"dfLa")?;
                        config.u32()?;
                        Some((audio, Codec::Flac, config.rest().to_vec()))
                    }
                    _ => {
                        let content = find(entry, b"esds").or_else(|| find(find(entry, b"wave")?, b"esds"));
                        let (codec, config) = stream_descriptor(content.ok_or(Error::Broken("sonido sin esds"))?)?;
                        codec.map(|codec| (audio, codec, config))
                    }
                });
            }
            _ => {}
        }
    }
    Ok(None)
}

/// El `OpusHead` que dice lo mismo que un `dOps`: cambian el principio y el orden de los octetos.
fn opus_head(mut config: Reader<'_>) -> Result<Vec<u8>, Error> {
    config.u8()?;
    let mut out = b"OpusHead\x01".to_vec();
    out.push(config.u8()?);
    out.extend(config.u16()?.to_le_bytes());
    out.extend(config.u32()?.to_le_bytes());
    out.extend(config.u16()?.to_le_bytes());
    out.extend(config.rest());
    Ok(out)
}

/// Los descriptores de MPEG-4: qué códec es y su configuración.
fn stream_descriptor(mut content: Reader<'_>) -> Result<(Option<Codec>, Vec<u8>), Error> {
    content.u32()?;
    let mut codec = None;
    while !content.is_empty() {
        let tag = content.u8()?;
        let mut size = 0usize;
        for _ in 0..4 {
            let byte = content.u8()?;
            size = size << 7 | usize::from(byte & 0x7f);
            if byte & 0x80 == 0 {
                break;
            }
        }
        match tag {
            3 => {
                content.u16()?;
                let flags = content.u8()?;
                if flags & 0x80 != 0 {
                    content.u16()?;
                }
                if flags & 0x40 != 0 {
                    let count = content.u8()?;
                    content.take(usize::from(count))?;
                }
                if flags & 0x20 != 0 {
                    content.u16()?;
                }
            }
            4 => {
                codec = match content.u8()? {
                    0x40 | 0x66..=0x68 => Some(Codec::Aac),
                    0x69 | 0x6b => return Ok((Some(Codec::Mp3), Vec::new())),
                    0xad => Some(Codec::Opus),
                    _ => None,
                };
                content.take(12)?;
            }
            5 => return Ok((codec, content.take(size)?.to_vec())),
            _ => {
                content.take(size)?;
            }
        }
    }
    Err(Error::Broken("sonido sin configuración"))
}

// ---------------------------------------------------------------------- las tablas de muestras

/// Las tablas de un `stbl`, sin desplegar.
#[derive(Default)]
struct Tables {
    /// `(cuántas, unidades)`.
    durations: Vec<(u32, u32)>,
    delays: Vec<(u32, i64)>,
    /// `(primer grupo, muestras por grupo)`.
    groups: Vec<(u32, u32)>,
    sizes: Sizes,
    offsets: Vec<u64>,
    /// Las que son clave, si no lo son todas.
    keys: Option<Vec<u32>>,
}

enum Sizes {
    All(u32, u32),
    Each(Vec<u32>),
}

impl Default for Sizes {
    fn default() -> Sizes {
        Sizes::All(0, 0)
    }
}

impl Tables {
    fn read(table: Reader<'_>) -> Result<Tables, Error> {
        let mut out = Tables::default();
        for (kind, mut content) in boxes(table) {
            if !matches!(&kind, b"stts" | b"ctts" | b"stsc" | b"stsz" | b"stz2" | b"stco" | b"co64" | b"stss") {
                continue;
            }
            let version = content.u32()? >> 24;
            // Cada tabla se lee hasta donde llega de verdad, diga lo que diga.
            match &kind {
                b"stts" => out.durations = rows(content, 8, |r| Ok((r.u32()?, r.u32()?)))?,
                b"ctts" => out.delays = rows(content, 8, |r| Ok((r.u32()?, signed(r.u32()?, version))))?,
                b"stsc" => {
                    out.groups = rows(content, 12, |r| {
                        let row = (r.u32()?, r.u32()?);
                        r.u32()?;
                        Ok(row)
                    })?;
                }
                b"stco" => out.offsets = rows(content, 4, |r| Ok(u64::from(r.u32()?)))?,
                b"co64" => out.offsets = rows(content, 8, |r| r.u64())?,
                b"stss" => out.keys = Some(rows(content, 4, |r| r.u32())?),
                b"stsz" => {
                    let size = content.u32()?;
                    out.sizes = if size != 0 {
                        Sizes::All(size, content.u32()?)
                    } else {
                        Sizes::Each(rows(content, 4, |r| r.u32())?)
                    };
                }
                _ => {
                    let bits = content.u32()? & 0xff;
                    out.sizes = Sizes::Each(match bits {
                        8 => rows(content, 1, |r| Ok(u32::from(r.u8()?)))?,
                        16 => rows(content, 2, |r| Ok(u32::from(r.u16()?)))?,
                        _ => return Err(Error::Broken("medidas de cuatro bits")),
                    });
                }
            }
        }
        Ok(out)
    }

    fn entries(&self, plan: &Plan, out: &mut Vec<Entry>) -> Result<(), Error> {
        let count = match &self.sizes {
            Sizes::All(_, count) => *count as usize,
            Sizes::Each(sizes) => sizes.len(),
        };
        let mut durations =
            self.durations.iter().flat_map(|(count, units)| std::iter::repeat_n(*units, *count as usize));
        let mut delays = self.delays.iter().flat_map(|(count, units)| std::iter::repeat_n(*units, *count as usize));
        let mut keys = self.keys.as_ref().map(|keys| keys.iter().peekable());
        let (mut index, mut order) = (0usize, 0u64);
        let mut group = 0;
        for (i, offset) in self.offsets.iter().enumerate() {
            while self.groups.get(group + 1).is_some_and(|(first, _)| *first as usize <= i + 1) {
                group += 1;
            }
            let Some((_, per_group)) = self.groups.get(group) else { break };
            let mut offset = *offset;
            for _ in 0..*per_group {
                if index >= count {
                    return Ok(());
                }
                if out.len() >= MAX_SAMPLES {
                    return Err(Error::TooLarge);
                }
                let size = match &self.sizes {
                    Sizes::All(size, _) => *size,
                    Sizes::Each(sizes) => sizes[index],
                };
                index += 1;
                let is_key = keys.as_mut().is_none_or(|keys| {
                    while keys.next_if(|key| (**key as usize) < index).is_some() {}
                    keys.peek().is_some_and(|key| **key as usize == index)
                });
                let duration = durations.next().unwrap_or(0);
                let sample = plan.timing(order, delays.next().unwrap_or(0), duration, is_key);
                out.push(Entry { offset, size, sample });
                offset = offset.saturating_add(u64::from(size));
                order = order.saturating_add(u64::from(duration));
            }
        }
        Ok(())
    }
}

/// Las filas de una tabla que empieza por cuántas tiene.
fn rows<'a, T>(
    mut content: Reader<'a>,
    size: usize,
    mut read: impl FnMut(&mut Reader<'a>) -> Result<T, Error>,
) -> Result<Vec<T>, Error> {
    let count = (content.u32()? as usize).min(content.rest().len() / size);
    (0..count).map(|_| read(&mut content)).collect()
}
