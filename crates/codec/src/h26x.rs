//! H.264 y HEVC: sus juegos de parámetros, y lo poco que hay que leer de ellos.
//!
//! Los dos se parten en unidades (NAL). Unas son trozos de imagen y otras son los «juegos de parámetros» (SPS, PPS y, en HEVC, VPS), que dicen cómo leer las
//! demás. Vienen en la configuración de la pista, pero también pueden venir por el medio, y entonces mandan estos.

use crate::Error;
use crate::bits::{Bits, unescape};

/// Juegos que se guardan de cada clase. La norma no admite más de 256 de ninguna.
const MAX_SETS: usize = 256;

/// Lo que mide como mucho un juego de parámetros. Los de verdad no llegan a mil octetos.
const MAX_SET_LEN: usize = 1 << 16;

/// Los juegos de parámetros en vigor.
#[derive(Clone, Debug)]
pub struct ParameterSets {
    is_hevc: bool,
    /// Con cuántos octetos se dice lo que mide cada unidad.
    length_size: usize,
    /// VPS, SPS y PPS, sin quitarles los octetos de relleno.
    sets: [Vec<Vec<u8>>; 3],
    sequence: Sequence,
}

/// Lo que interesa de un SPS.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Sequence {
    pub width: u32,
    pub height: u32,
    /// Cuántas imágenes puede haber que se descodifiquen antes que otra y se enseñen después.
    pub reorder: usize,
}

impl ParameterSets {
    /// Los de un `avcC` o un `hvcC`. Sin configuración, hay que esperar a que vengan con las imágenes.
    pub fn new(is_hevc: bool, config: &[u8]) -> Result<ParameterSets, Error> {
        let sets = [const { Vec::new() }; 3];
        let mut all = ParameterSets { is_hevc, length_size: 4, sets, sequence: Sequence::default() };
        if !config.is_empty() {
            let read = if is_hevc { all.read_hvcc(config) } else { all.read_avcc(config) };
            read.ok_or(Error::Broken("la configuración del vídeo"))?;
            // Los descodificadores del sistema no admiten 3.
            if all.length_size == 3 {
                return Err(Error::Unsupported);
            }
            if all.is_ready() && !all.read_sequence() {
                return Err(Error::Broken("los parámetros del vídeo"));
            }
        }
        Ok(all)
    }

    fn read_avcc(&mut self, config: &[u8]) -> Option<()> {
        self.length_size = usize::from(config.get(4)? & 3) + 1;
        let (count, mut rest) = (config.get(5)? & 31, config.get(6..)?);
        for _ in 0..count {
            self.keep(take_set(&mut rest)?);
        }
        let (count, mut rest) = rest.split_first()?;
        for _ in 0..*count {
            self.keep(take_set(&mut rest)?);
        }
        Some(())
    }

    fn read_hvcc(&mut self, config: &[u8]) -> Option<()> {
        self.length_size = usize::from(config.get(21)? & 3) + 1;
        let (groups, mut rest) = (*config.get(22)?, config.get(23..)?);
        for _ in 0..groups {
            let count = u16::from_be_bytes([*rest.get(1)?, *rest.get(2)?]);
            rest = &rest[3..];
            for _ in 0..count {
                self.keep(take_set(&mut rest)?);
            }
        }
        Some(())
    }

    /// Guarda una unidad si es un juego de parámetros. Sustituye al que tuviera el mismo número. Dice si ha cambiado algo.
    fn keep(&mut self, unit: &[u8]) -> bool {
        let Some(kind) = self.set_kind(unit) else { return false };
        let Some(id) = self.set_id(kind, unit).filter(|_| unit.len() <= MAX_SET_LEN) else { return false };
        let known = self.sets[kind].iter().position(|set| self.set_id(kind, set) == Some(id));
        match known {
            Some(i) if self.sets[kind][i] == unit => return false,
            Some(i) => self.sets[kind][i] = unit.to_vec(),
            None if self.sets[kind].len() < MAX_SETS => self.sets[kind].push(unit.to_vec()),
            None => return false,
        }
        true
    }

    /// Qué clase de unidad es, con los números de su códec.
    fn unit_type(&self, unit: &[u8]) -> u8 {
        let first = unit.first().copied().unwrap_or(0);
        if self.is_hevc { first >> 1 & 63 } else { first & 31 }
    }

    fn set_kind(&self, unit: &[u8]) -> Option<usize> {
        match (self.is_hevc, self.unit_type(unit)) {
            (true, 32) => Some(0),
            (true, 33) | (false, 7) => Some(1),
            (true, 34) | (false, 8) => Some(2),
            _ => None,
        }
    }

    fn set_id(&self, kind: usize, unit: &[u8]) -> Option<u32> {
        // El número está muy al principio, salvo en un SPS de HEVC con muchas capas.
        let plain = unescape(unit.get(if self.is_hevc { 2 } else { 1 }..)?.get(..128.min(unit.len() - 2))?);
        let mut bits = Bits::new(&plain);
        match (self.is_hevc, kind) {
            (true, 0) => bits.read(4),
            (true, 1) => {
                skip_hevc_profile(&mut bits)?;
                bits.golomb()
            }
            (false, 1) => {
                bits.skip(24)?;
                bits.golomb()
            }
            _ => bits.golomb(),
        }
    }

    /// Las unidades de una muestra. Si alguna dice que mide más de lo que hay, se acaba ahí.
    pub fn units<'a>(&self, data: &'a [u8]) -> impl Iterator<Item = &'a [u8]> + use<'a> {
        let (size, mut rest) = (self.length_size, data);
        std::iter::from_fn(move || {
            let (len, after) = rest.split_at_checked(size)?;
            let len = len.iter().fold(0usize, |n, byte| n << 8 | usize::from(*byte));
            let (unit, after) = after.split_at_checked(len)?;
            rest = after;
            Some(unit)
        })
    }

    /// Recoge los juegos de parámetros que traiga una muestra. Dice si ha cambiado alguno.
    pub fn absorb(&mut self, data: &[u8]) -> bool {
        let mut has_changed = false;
        for unit in self.units(data) {
            has_changed |= self.keep(unit);
        }
        has_changed && self.read_sequence()
    }

    /// Hay de todas las clases que hacen falta.
    pub fn is_ready(&self) -> bool {
        self.sets.iter().skip(usize::from(!self.is_hevc)).all(|sets| !sets.is_empty())
    }

    /// Todos, en el orden que espera el sistema.
    pub fn all(&self) -> Vec<&[u8]> {
        self.sets.iter().flatten().map(Vec::as_slice).collect()
    }

    pub fn length_size(&self) -> usize {
        self.length_size
    }

    /// Lo que dicen los SPS. Si hay varios, lo más grande de cada cosa.
    pub fn sequence(&self) -> Sequence {
        self.sequence
    }

    fn read_sequence(&mut self) -> bool {
        let read = if self.is_hevc { hevc_sequence } else { h264_sequence };
        let all = self.sets[1].iter().filter_map(|set| read(&unescape(set)));
        let most = all.reduce(|a, b| Sequence {
            width: a.width.max(b.width),
            height: a.height.max(b.height),
            reorder: a.reorder.max(b.reorder),
        });
        self.sequence = most.unwrap_or_default();
        most.is_some()
    }

    /// Si la muestra es una imagen a partir de la cual nada depende de lo anterior, ni al descodificar ni al enseñar.
    pub fn is_refresh(&self, data: &[u8]) -> bool {
        let is_refresh = |unit: &[u8]| match (self.is_hevc, self.unit_type(unit)) {
            (true, kind @ 0..32) => Some(matches!(kind, 19 | 20)),
            (false, kind @ 1..=5) => Some(kind == 5),
            _ => None,
        };
        self.units(data).find_map(is_refresh).unwrap_or(false)
    }
}

fn take_set<'a>(rest: &mut &'a [u8]) -> Option<&'a [u8]> {
    let len = usize::from(u16::from_be_bytes([*rest.first()?, *rest.get(1)?]));
    let (set, after) = rest[2..].split_at_checked(len)?;
    *rest = after;
    Some(set)
}

/// Las imágenes que caben en la memoria de referencia más grande que admiten las normas (nivel 6.2), con un máximo de 16.
fn most_frames(width: u32, height: u32) -> usize {
    let blocks = u64::from(width.div_ceil(16)) * u64::from(height.div_ceil(16));
    (696_320 / blocks.max(1)).clamp(1, 16) as usize
}

/// Lee un SPS de H.264, con su octeto de cabecera.
fn h264_sequence(set: &[u8]) -> Option<Sequence> {
    let mut bits = Bits::new(set.get(1..)?);
    let profile = bits.read(8)?;
    bits.skip(8)?;
    let level = bits.read(8)?;
    bits.golomb()?;
    if matches!(profile, 44 | 83 | 86 | 100 | 110 | 118 | 122 | 128 | 134 | 135 | 138 | 139 | 244) {
        let chroma = bits.golomb()?;
        if chroma == 3 {
            bits.skip(1)?;
        }
        bits.golomb()?;
        bits.golomb()?;
        bits.skip(1)?;
        if bits.flag()? {
            for i in 0..if chroma == 3 { 12 } else { 8 } {
                if bits.flag()? {
                    skip_scaling_list(&mut bits, if i < 6 { 16 } else { 64 })?;
                }
            }
        }
    }
    bits.golomb()?;
    let order_type = bits.golomb()?;
    if order_type == 0 {
        bits.golomb()?;
    } else if order_type == 1 {
        bits.skip(1)?;
        bits.golomb()?;
        bits.golomb()?;
        for _ in 0..bits.golomb()?.min(255) {
            bits.golomb()?;
        }
    }
    bits.golomb()?;
    bits.skip(1)?;
    let width = bits.golomb()?.checked_add(1)?.checked_mul(16)?;
    let height = bits.golomb()?.checked_add(1)?;
    // Con imágenes entrelazadas, las filas son de media imagen.
    let is_whole = bits.flag()?;
    let height = height.checked_mul(if is_whole { 16 } else { 32 })?;

    let most = most_frames(width, height);
    // Sin imágenes B, o con el orden de enseñar igual que el de descodificar, no hay nada que esperar.
    let default = if profile == 66 || order_type == 2 { 0 } else { h264_buffer(level, width, height).min(most) };
    let told = h264_reorder(&mut bits, is_whole).flatten();
    Some(Sequence { width, height, reorder: told.map_or(default, |told| (told as usize).min(most)) })
}

/// Lo que queda de un SPS, hasta donde dice cuántas imágenes se desordenan. `Some(None)` si no lo dice.
fn h264_reorder(bits: &mut Bits<'_>, is_whole: bool) -> Option<Option<u32>> {
    if !is_whole {
        bits.skip(1)?;
    }
    bits.skip(1)?;
    if bits.flag()? {
        for _ in 0..4 {
            bits.golomb()?;
        }
    }
    if !bits.flag()? {
        return Some(None);
    }
    if bits.flag()? && bits.read(8)? == 255 {
        bits.skip(32)?;
    }
    if bits.flag()? {
        bits.skip(1)?;
    }
    if bits.flag()? {
        bits.skip(4)?;
        if bits.flag()? {
            bits.skip(24)?;
        }
    }
    if bits.flag()? {
        bits.golomb()?;
        bits.golomb()?;
    }
    if bits.flag()? {
        bits.skip(65)?;
    }
    let mut has_rates = false;
    for _ in 0..2 {
        if bits.flag()? {
            has_rates = true;
            let count = bits.golomb()?.min(31) + 1;
            bits.skip(8)?;
            for _ in 0..count {
                bits.golomb()?;
                bits.golomb()?;
                bits.skip(1)?;
            }
            bits.skip(20)?;
        }
    }
    if has_rates {
        bits.skip(1)?;
    }
    bits.skip(1)?;
    if !bits.flag()? {
        return Some(None);
    }
    bits.skip(1)?;
    for _ in 0..4 {
        bits.golomb()?;
    }
    Some(Some(bits.golomb()?))
}

fn skip_scaling_list(bits: &mut Bits<'_>, size: usize) -> Option<()> {
    let (mut last, mut next) = (8, 8);
    for _ in 0..size {
        if next != 0 {
            next = (last + bits.signed_golomb()?.clamp(-128, 127)).rem_euclid(256);
        }
        last = if next == 0 { last } else { next };
    }
    Some(())
}

/// Las imágenes de referencia que caben en un nivel de H.264: la tabla A-1 de la norma.
fn h264_buffer(level: u32, width: u32, height: u32) -> usize {
    let blocks = match level {
        0..=10 => 396,
        11 => 900,
        12..=20 => 2376,
        21 => 4752,
        22..=30 => 8100,
        31 => 18_000,
        32 => 20_480,
        33..=41 => 32_768,
        42 => 34_816,
        43..=50 => 110_400,
        51 | 52 => 184_320,
        _ => 696_320,
    };
    let size = u64::from(width / 16) * u64::from(height / 16);
    (blocks / size.max(1)).min(16) as usize
}

/// Lee un SPS de HEVC, con sus dos octetos de cabecera.
fn hevc_sequence(set: &[u8]) -> Option<Sequence> {
    let mut bits = Bits::new(set.get(2..)?);
    let layers = skip_hevc_profile(&mut bits)?;
    bits.golomb()?;
    if bits.golomb()? == 3 {
        bits.skip(1)?;
    }
    let (width, height) = (bits.golomb()?, bits.golomb()?);
    if bits.flag()? {
        for _ in 0..4 {
            bits.golomb()?;
        }
    }
    for _ in 0..3 {
        bits.golomb()?;
    }
    // La última capa es la que se descodifica.
    let mut reorder = 0;
    for _ in if bits.flag()? { 0 } else { layers }..=layers {
        bits.golomb()?;
        reorder = bits.golomb()?;
        bits.golomb()?;
    }
    Some(Sequence { width, height, reorder: (reorder as usize).min(most_frames(width, height)) })
}

/// Salta desde el principio de un SPS de HEVC hasta su número. Devuelve cuántas capas tiene además de la primera.
fn skip_hevc_profile(bits: &mut Bits<'_>) -> Option<u32> {
    bits.skip(4)?;
    let layers = bits.read(3)?;
    bits.skip(1 + 96)?;
    let mut present = 0;
    for _ in 0..layers {
        present += 88 * bits.read(1)? + 8 * bits.read(1)?;
    }
    if layers > 0 {
        bits.skip(2 * (8 - layers as usize))?;
    }
    bits.skip(present as usize)?;
    Some(layers)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Para escribir cabeceras de prueba bit a bit.
    #[derive(Default)]
    struct Writer(Vec<bool>);

    impl Writer {
        fn bits(mut self, value: u32, count: u32) -> Self {
            self.0.extend((0..count).rev().map(|i| value >> i & 1 == 1));
            self
        }

        fn golomb(self, value: u32) -> Self {
            let size = (value + 1).ilog2();
            self.bits(0, size).bits(value + 1, size + 1)
        }

        fn bytes(mut self) -> Vec<u8> {
            self.0.push(true);
            self.0.resize(self.0.len().next_multiple_of(8), false);
            self.0.chunks(8).map(|byte| byte.iter().fold(0, |n, bit| n << 1 | u8::from(*bit))).collect()
        }
    }

    /// Un SPS de H.264 de 1920×1088, nivel 4.0, sin decir cuántas imágenes se desordenan.
    fn h264(profile: u32, id: u32, order_type: u32) -> Vec<u8> {
        let head = Writer::default().bits(0x67, 8).bits(profile, 8).bits(0, 8).bits(40, 8).golomb(id);
        let head = if profile == 100 { head.golomb(1).golomb(0).golomb(0).bits(0, 2) } else { head };
        let head = head.golomb(0).golomb(order_type);
        let head = if order_type == 0 { head.golomb(2) } else { head };
        head.golomb(4).bits(0, 1).golomb(119).golomb(67).bits(1, 1).bits(1, 1).bits(0, 1).bits(0, 1).bytes()
    }

    #[test]
    fn sin_decirlo_se_supone_el_mayor_desorden_del_nivel() {
        let read = |profile, order_type| h264_sequence(&h264(profile, 0, order_type)).unwrap();
        assert_eq!(read(100, 0), Sequence { width: 1920, height: 1088, reorder: 4 });
        assert_eq!(read(66, 0).reorder, 0);
        assert_eq!(read(77, 2).reorder, 0);
    }

    fn config(sets: &[Vec<u8>], pictures: &[&[u8]]) -> Vec<u8> {
        let mut config = vec![1, 100, 0, 40, 0xff, 0xe0 | sets.len() as u8];
        let with_len = |set: &[u8]| [&(set.len() as u16).to_be_bytes()[..], set].concat();
        config.extend(sets.iter().flat_map(|set| with_len(set)));
        config.push(pictures.len() as u8);
        config.extend(pictures.iter().flat_map(|set| with_len(set)));
        config
    }

    #[test]
    fn los_parametros_de_en_medio_sustituyen_a_los_de_su_numero() {
        let mut sets = ParameterSets::new(false, &config(&[h264(100, 0, 0)], &[&[0x68, 0x80, 1]])).unwrap();
        assert!(sets.is_ready());
        let sample = |unit: &[u8]| [&(unit.len() as u32).to_be_bytes()[..], unit].concat();
        assert!(!sets.absorb(&sample(&h264(100, 0, 0))), "es el mismo");
        assert!(sets.absorb(&sample(&h264(66, 0, 0))));
        assert_eq!((sets.all().len(), sets.sequence().reorder), (2, 0));
        assert!(sets.absorb(&sample(&h264(100, 1, 0))));
        assert_eq!((sets.all().len(), sets.sequence().reorder), (3, 4));
        assert!(sets.is_refresh(&sample(&[0x65, 1, 2])) && !sets.is_refresh(&sample(&[0x41, 1, 2])));
    }

    #[test]
    fn una_configuracion_cortada_es_un_error() {
        let whole = config(&[h264(100, 0, 0)], &[&[0x68, 0x80, 1]]);
        for len in 1..whole.len() {
            let _ = ParameterSets::new(false, &whole[..len]).map(|sets| assert!(!sets.is_ready() || len > 6));
            let _ = ParameterSets::new(true, &whole[..len]);
        }
        assert!(ParameterSets::new(false, &whole[..whole.len() - 1]).is_err());
        assert!(!ParameterSets::new(true, &[]).unwrap().is_ready());
    }
}
