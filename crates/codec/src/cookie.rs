//! Preparar la configuración de una pista de sonido como la quiere AudioToolbox, que la llama «galleta mágica».

use faro_media::{Codec, Kind, Track};

use crate::Error;
use crate::sound::RATES;

/// Lo que puede medir una configuración. La de Vorbis lleva sus tablas y es la más larga: unos pocos miles de octetos.
const MAX_CONFIG: usize = 1 << 20;

/// Lo que AudioToolbox necesita saber de una pista.
#[derive(Clone, PartialEq, Debug)]
pub struct Description {
    /// El nombre de cuatro letras del códec.
    pub id: [u8; 4],
    pub rate: u32,
    pub channels: u32,
    /// Muestras de cada paquete, o cero si varían.
    pub frames: u32,
    pub flags: u32,
    pub cookie: Vec<u8>,
    /// Muestras del principio que solo sirven para que el descodificador coja carrerilla.
    pub skip: u32,
}

/// Lee la configuración de la pista. En AAC, de `rate` y `channels` manda la galleta.
pub fn describe(track: &Track) -> Result<Description, Error> {
    let Kind::Audio { rate, channels } = track.kind else { return Err(Error::Unsupported) };
    let config = &*track.config;
    if config.len() > MAX_CONFIG {
        return Err(Error::TooLarge);
    }
    let broken = Error::Broken("la configuración del sonido");
    let plain = Description { id: *b"aac ", rate, channels, frames: 0, flags: 0, cookie: Vec::new(), skip: 0 };
    let all = match track.codec {
        Codec::Aac => {
            if config.len() < 2 {
                return Err(broken);
            }
            Description { frames: 1024, cookie: stream_descriptor(config), ..plain }
        }
        Codec::Mp3 => Description { id: *b".mp3", frames: if rate < 32_000 { 576 } else { 1152 }, ..plain },
        Codec::Opus => {
            let [b'O', b'p', b'u', b's', b'H', b'e', b'a', b'd', _, channels, low, high, ..] = config else {
                return Err(broken);
            };
            let skip = u32::from(u16::from_le_bytes([*low, *high]));
            let channels = u32::from(*channels);
            // Opus suena siempre a 48 kHz, venga de donde venga.
            Description { id: *b"opus", rate: 48_000, channels, cookie: config.to_vec(), skip, ..plain }
        }
        Codec::Vorbis => {
            let (rate, channels) = vorbis_header(config).ok_or(broken)?;
            Description { id: *b"vorb", rate, channels, cookie: config.to_vec(), ..plain }
        }
        Codec::Flac => flac(config, plain).ok_or(broken)?,
        _ => return Err(Error::Unsupported),
    };
    if all.id != *b"aac " && !(1..=8).contains(&all.channels) {
        return Err(Error::Unsupported);
    }
    if all.id != *b"aac " && !RATES.contains(&all.rate) {
        return Err(Error::Unsupported);
    }
    Ok(all)
}

/// Las muestras que lleva un paquete de Opus, a 48 kHz: lo dice su primer octeto y, si lleva muchos trozos, el segundo.
pub fn opus_frames(packet: &[u8]) -> Option<u32> {
    let first = *packet.first()?;
    let each = match first >> 3 {
        kind @ 0..12 => [480, 960, 1920, 2880][usize::from(kind & 3)],
        kind @ 12..16 => [480, 960][usize::from(kind & 1)],
        kind => [120, 240, 480, 960][usize::from(kind & 3)],
    };
    let count = match first & 3 {
        0 => 1,
        1 | 2 => 2,
        _ => u32::from(packet.get(1)? & 63),
    };
    Some(each * count)
}

/// Los descriptores de MPEG-4 alrededor de un `AudioSpecificConfig`, como los lleva un `esds`.
fn stream_descriptor(config: &[u8]) -> Vec<u8> {
    let tagged = |tag: u8, content: &[u8]| {
        let len = content.len() as u32;
        // Lo que mide, siempre con cuatro octetos de siete bits.
        let size = [21, 14, 7, 0].map(|shift| (len >> shift & 127) as u8 | if shift > 0 { 128 } else { 0 });
        [&[tag][..], &size, content].concat()
    };
    // 0x40: MPEG-4. 0x15: sonido. Los once ceros son medidas que nadie mira.
    let decoder = [&[0x40, 0x15][..], &[0; 11], &tagged(5, config)].concat();
    tagged(3, &[&[0, 0, 0][..], &tagged(4, &decoder), &tagged(6, &[2])].concat())
}

/// La frecuencia y los canales de Vorbis, de la primera de sus cabeceras. Comprueba que estén las tres.
fn vorbis_header(config: &[u8]) -> Option<(u32, u32)> {
    let (2, mut rest) = (*config.first()?, config.get(1..)?) else { return None };
    let mut sizes = [0; 2];
    for size in &mut sizes {
        loop {
            let (byte, after) = rest.split_first()?;
            rest = after;
            *size += usize::from(*byte);
            if *byte < 255 {
                break;
            }
        }
    }
    let first = rest.get(..sizes[0])?;
    let last = rest.get(sizes[0].checked_add(sizes[1])?..)?;
    if first.get(..7)? != b"\x01vorbis" || last.get(..7)? != b"\x05vorbis" {
        return None;
    }
    let rate = u32::from_le_bytes(first.get(12..16)?.try_into().ok()?);
    Some((rate, u32::from(first[11])))
}

/// FLAC: lo que dice su primer bloque de metadatos, y la caja `dfLa` entera que quiere el sistema.
fn flac(config: &[u8], plain: Description) -> Option<Description> {
    let info = config.get(4..38).filter(|_| config[0] & 127 == 0 && config[1..4] == [0, 0, 34])?;
    let sizes = [u16::from_be_bytes([info[0], info[1]]), u16::from_be_bytes([info[2], info[3]])];
    let packed = u32::from_be_bytes([info[10], info[11], info[12], info[13]]);
    let (rate, channels, bits) = (packed >> 12, (packed >> 9 & 7) + 1, (packed >> 4 & 31) + 1);
    // El número con el que CoreAudio dice de cuántos bits era el original.
    let flags = match bits {
        0..=16 => 1,
        17..=20 => 2,
        21..=24 => 3,
        _ => 4,
    };
    let frames = if sizes[0] == sizes[1] { u32::from(sizes[1]) } else { 0 };
    // Solo este bloque: los demás son carátulas y comentarios.
    let cookie = [&[0, 0, 0, 50][..], b"dfLa", &[0; 4], &[0x80, 0, 0, 34], info].concat();
    Some(Description { id: *b"flac", rate, channels, frames, flags, cookie, ..plain })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(codec: Codec, config: &[u8]) -> Track {
        Track { id: 1, kind: Kind::Audio { rate: 44_100, channels: 2 }, codec, config: config.into() }
    }

    #[test]
    fn el_descriptor_de_aac_lleva_dentro_su_configuracion() {
        let all = describe(&track(Codec::Aac, &[0x11, 0x88])).unwrap();
        assert_eq!(all.cookie[..5], [3, 0x80, 0x80, 0x80, 34]);
        assert_eq!(all.cookie.len(), 5 + 34);
        assert!(all.cookie.windows(7).any(|part| part == [5, 0x80, 0x80, 0x80, 2, 0x11, 0x88]));
        assert!(describe(&track(Codec::Aac, &[])).is_err());
    }

    #[test]
    fn opus_dice_lo_que_hay_que_saltar() {
        let all = describe(&track(Codec::Opus, b"OpusHead\x01\x02\x38\x01\x80\xbb\0\0\0\0\0")).unwrap();
        assert_eq!((all.rate, all.channels, all.skip), (48_000, 2, 312));
        assert!(describe(&track(Codec::Opus, b"OpusHead\x01")).is_err());
        assert!(describe(&track(Codec::Opus, b"OpusHead\x01\x00\x38\x01\x80\xbb\0\0\0\0\0")).is_err());
    }

    #[test]
    fn un_paquete_de_opus_dice_lo_que_dura() {
        assert_eq!(
            [&[0xfc][..], &[0xfd], &[0x0b, 3], &[0xe0], &[0x68]].map(opus_frames),
            [Some(960), Some(1920), Some(2880), Some(120), Some(960)]
        );
        assert_eq!((opus_frames(&[]), opus_frames(&[3])), (None, None));
    }

    #[test]
    fn flac_describe_su_primer_bloque() {
        let mut config = vec![0x80, 0, 0, 34, 0x12, 0, 0x12, 0, 0, 0, 0, 0, 0, 0, 0x0a, 0xc4, 0x42, 0xf0];
        config.resize(38, 0);
        let all = describe(&track(Codec::Flac, &config)).unwrap();
        assert_eq!((all.rate, all.channels, all.frames, all.flags), (44_100, 2, 4608, 1));
        assert_eq!(all.cookie.len(), 50);
        assert!(describe(&track(Codec::Flac, &config[..37])).is_err());
    }
}
