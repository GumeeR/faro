//! Lo que hay que saber de una pista de vídeo para descodificarla, y cómo cambia según llegan imágenes.

use faro_media::Codec;

use crate::h26x::ParameterSets;
use crate::vp9::{self, KeyHeader};
use crate::{Error, av1};

/// Lo que puede medir un lado de una imagen.
const MAX_SIDE: u32 = 8192;

/// Los píxeles de la imagen más grande que se admite: 8K, tumbada o de pie.
const MAX_AREA: u64 = 8192 * 4352;

/// Con qué fórmula se pasa a RGB.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Matrix {
    Bt601,
    Bt709,
    Smpte240,
    Bt2020,
    /// No lo dice.
    Unknown,
}

impl Matrix {
    /// Por su número en la norma H.273, que es el de todos los códecs salvo VP9.
    pub fn from_code(code: u32) -> Matrix {
        match code {
            1 => Matrix::Bt709,
            4..=6 => Matrix::Bt601,
            7 => Matrix::Smpte240,
            9 | 10 => Matrix::Bt2020,
            _ => Matrix::Unknown,
        }
    }
}

/// Cómo se leen los colores de una pista.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Color {
    pub matrix: Matrix,
    /// El negro es 0 y el blanco 255, en vez de 16 y 235.
    pub is_full: bool,
}

/// Lo que se sabe de la pista.
#[derive(Clone, Debug)]
pub enum Format {
    H264(ParameterSets),
    Hevc(ParameterSets),
    Vp9 {
        key: Option<KeyHeader>,
        /// Lo que dice el contenedor, que vale cuando la imagen no lo dice.
        told: Option<Color>,
    },
    Av1(Option<av1::Sequence>),
}

impl Format {
    /// Lo que dice la configuración de la pista. Puede no bastar para empezar: ver [`is_ready`](Self::is_ready).
    pub fn new(codec: Codec, config: &[u8]) -> Result<Format, Error> {
        let format = match codec {
            Codec::H264 => Format::H264(ParameterSets::new(false, config)?),
            Codec::Hevc => Format::Hevc(ParameterSets::new(true, config)?),
            Codec::Vp9 => Format::Vp9 { key: None, told: vp9::config_color(config) },
            Codec::Av1 => Format::Av1(av1::from_config(config)),
            _ => return Err(Error::Unsupported),
        };
        format.check_size()?;
        Ok(format)
    }

    /// Mira si una muestra trae otra configuración, y se la queda. Dice si ha cambiado.
    pub fn absorb(&mut self, data: &[u8], is_key: bool) -> Result<bool, Error> {
        let has_changed = match self {
            Format::H264(sets) | Format::Hevc(sets) => sets.absorb(data),
            // En estos solo puede cambiar en una imagen clave.
            _ if !is_key => false,
            Format::Vp9 { key, .. } => replace(key, vp9::key_header(data)),
            Format::Av1(sequence) => replace(sequence, av1::find_sequence(data)),
        };
        if has_changed {
            self.check_size()?;
        }
        Ok(has_changed)
    }

    /// Ya se sabe lo suficiente para crear el descodificador.
    pub fn is_ready(&self) -> bool {
        match self {
            Format::H264(sets) | Format::Hevc(sets) => sets.is_ready(),
            Format::Vp9 { key, .. } => key.is_some(),
            Format::Av1(sequence) => sequence.is_some(),
        }
    }

    /// Lo que miden las imágenes, contando lo que luego se recorta. Cero si no se sabe.
    pub fn size(&self) -> (u32, u32) {
        match self {
            Format::H264(sets) | Format::Hevc(sets) => (sets.sequence().width, sets.sequence().height),
            Format::Vp9 { key, .. } => key.map_or((0, 0), |key| (key.width, key.height)),
            Format::Av1(sequence) => sequence.as_ref().map_or((0, 0), |sequence| (sequence.width, sequence.height)),
        }
    }

    fn check_size(&self) -> Result<(), Error> {
        let (width, height) = self.size();
        let fits = width.max(height) <= MAX_SIDE && u64::from(width) * u64::from(height) <= MAX_AREA;
        if fits { Ok(()) } else { Err(Error::TooLarge) }
    }

    /// Cuántas imágenes hay que tener esperando para saber cuál va antes.
    pub fn reorder(&self) -> usize {
        match self {
            Format::H264(sets) | Format::Hevc(sets) => sets.sequence().reorder,
            // Estos dos mandan las imágenes en el orden de enseñarlas: las que se adelantan van escondidas.
            Format::Vp9 { .. } | Format::Av1(_) => 0,
        }
    }

    /// Si nada de lo que venga desde esta imagen clave se enseña antes que lo anterior a ella.
    pub fn is_refresh(&self, data: &[u8]) -> bool {
        match self {
            Format::H264(sets) | Format::Hevc(sets) => sets.is_refresh(data),
            _ => true,
        }
    }

    /// Los colores de VP9 y AV1. Los de H.264 y HEVC los lee el sistema.
    pub fn color(&self) -> Option<Color> {
        match self {
            Format::Vp9 { key: Some(key), told } if key.color.matrix == Matrix::Unknown => told.or(Some(key.color)),
            Format::Vp9 { key, .. } => key.map(|key| key.color),
            Format::Av1(sequence) => sequence.as_ref().map(|sequence| sequence.color),
            _ => None,
        }
    }
}

fn replace<T: PartialEq>(old: &mut Option<T>, new: Option<T>) -> bool {
    let has_changed = new.is_some() && *old != new;
    if has_changed {
        *old = new;
    }
    has_changed
}
