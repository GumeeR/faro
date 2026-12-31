//! El archivo por fuera: en memoria o en disco, con una fuente o con varias.
//!
//! Los archivos grandes no se cargan enteros. El de los emoji de macOS ocupa 190 MB, y para dibujar una cara bastan
//! unos pocos kilobytes: las tablas pequeñas se leen de una vez, y las enormes, a trozos con [`Table`].

use std::borrow::Cow;
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use crate::bytes::{Bytes, Read};
use crate::{Error, Tag, container};

/// Hasta este tamaño sale más barato leer el archivo entero que guardar un descriptor abierto, de los que un programa
/// de escritorio solo tiene 256.
const SMALL_FILE: u64 = 1 << 20;

/// Un archivo de fuentes abierto: TrueType, OpenType o una colección de cualquiera de las dos.
pub struct FontFile {
    source: Source,
    /// Dónde empieza el directorio de tablas de cada fuente.
    faces: Vec<u32>,
}

enum Source {
    Memory(Bytes),
    #[cfg(unix)]
    Disk {
        file: std::fs::File,
        len: u64,
    },
}

/// Una entrada del directorio de tablas.
#[derive(Clone, Copy)]
pub(crate) struct Record {
    pub tag: Tag,
    pub offset: u32,
    pub len: u32,
}

impl FontFile {
    /// Abre un archivo del disco leyendo solo su cabecera.
    ///
    /// # Errors
    ///
    /// Si no se puede leer o no es una fuente.
    pub fn open(path: &Path) -> Result<FontFile, Error> {
        #[cfg(unix)]
        {
            let file = std::fs::File::open(path)?;
            let len = file.metadata()?.len();
            if len > SMALL_FILE {
                return FontFile::new(Source::Disk { file, len });
            }
        }
        FontFile::from_bytes(std::fs::read(path)?)
    }

    /// Como [`open`](Self::open), sin cargar nunca el archivo entero: para mirar un par de tablas y cerrarlo.
    pub(crate) fn open_lazily(path: &Path) -> Result<FontFile, Error> {
        #[cfg(unix)]
        {
            let file = std::fs::File::open(path)?;
            let len = file.metadata()?.len();
            FontFile::new(Source::Disk { file, len })
        }
        #[cfg(not(unix))]
        FontFile::open(path)
    }

    /// Usa una fuente que ya está en memoria, como las que se descargan con `@font-face`.
    ///
    /// # Errors
    ///
    /// Si no es una fuente o está en un formato que no se lee.
    pub fn from_bytes(data: Vec<u8>) -> Result<FontFile, Error> {
        FontFile::new(Source::Memory(Bytes::new(container::unpack(data)?)))
    }

    fn new(source: Source) -> Result<FontFile, Error> {
        let head = source.read(0, 12).ok_or(Error::NotAFont)?;
        let faces = match &head[..4] {
            b"ttcf" => {
                let count = head.offset32_at(8).ok_or(Error::NotAFont)?;
                // Si el número de fuentes es falso, la lista no cabe en el archivo y aquí no se reserva nada.
                let list = source.read(12, count.saturating_mul(4)).ok_or(Error::NotAFont)?;
                (0..count).filter_map(|i| list.u32_at(i * 4)).collect()
            }
            [0, 1, 0, 0] | b"OTTO" | b"true" => vec![0],
            _ => return Err(Error::NotAFont),
        };
        Ok(FontFile { source, faces })
    }

    /// Cuántas fuentes contiene: una, salvo en las colecciones `.ttc`.
    pub fn face_count(&self) -> u32 {
        self.faces.len() as u32
    }

    /// El directorio de una fuente, ordenado por etiqueta.
    pub(crate) fn directory(&self, index: u32) -> Result<Vec<Record>, Error> {
        let start = *self.faces.get(index as usize).ok_or(Error::NoSuchFace(index))? as usize;
        let head = self.source.read(start, 12).ok_or(Error::NotAFont)?;
        let count = head.offset16_at(4).ok_or(Error::NotAFont)?;
        let list = self.source.read(start + 12, count * 16).ok_or(Error::NotAFont)?;
        let mut records: Vec<Record> = list
            .as_chunks::<16>()
            .0
            .iter()
            .filter_map(|r| Some(Record { tag: Tag::from_u32(r.u32_at(0)?), offset: r.u32_at(8)?, len: r.u32_at(12)? }))
            .collect();
        // La norma pide que vengan ordenadas, pero hay archivos que no lo cumplen.
        records.sort_by_key(|r| r.tag);
        Ok(records)
    }

    /// Lee un trozo del archivo, o `None` si no está entero.
    pub(crate) fn read(&self, at: usize, len: usize) -> Option<Bytes> {
        self.source.read(at, len)
    }

    /// Lee una tabla. Si dice ser más larga que el archivo, se queda con lo que hay, como hacen los demás lectores.
    pub(crate) fn read_clamped(&self, record: Record) -> Option<Bytes> {
        let (start, len) = self.clamp(record);
        self.read(start, len)
    }

    fn clamp(&self, record: Record) -> (usize, usize) {
        let start = record.offset as usize;
        (start, (record.len as usize).min(self.source.len().saturating_sub(start)))
    }
}

impl Source {
    fn len(&self) -> usize {
        match self {
            Source::Memory(data) => data.len(),
            #[cfg(unix)]
            Source::Disk { len, .. } => *len as usize,
        }
    }

    fn read(&self, at: usize, len: usize) -> Option<Bytes> {
        // Se comprueba contra el tamaño real antes de reservar: la longitud la declara el propio archivo.
        let end = at.checked_add(len).filter(|end| *end <= self.len())?;
        match self {
            Source::Memory(data) => data.slice(at..end),
            #[cfg(unix)]
            Source::Disk { file, .. } => {
                let mut buffer = vec![0; len];
                std::os::unix::fs::FileExt::read_exact_at(file, &mut buffer, at as u64).ok()?;
                Some(Bytes::new(buffer))
            }
        }
    }
}

/// Una tabla que se consulta a trozos, sin cargarla entera si es grande y está en disco.
#[derive(Clone)]
pub(crate) enum Table {
    Loaded(Bytes),
    OnDisk { file: Arc<FontFile>, start: usize, len: usize },
}

impl Table {
    /// Tablas de hasta este tamaño se cargan enteras: leerlas a trozos costaría una llamada al sistema por glifo.
    const SMALL: usize = 1 << 20;

    pub fn new(file: &Arc<FontFile>, record: Record) -> Table {
        let (start, len) = file.clamp(record);
        if (matches!(file.source, Source::Memory(_)) || len <= Table::SMALL)
            && let Some(data) = file.read(start, len)
        {
            return Table::Loaded(data);
        }
        Table::OnDisk { file: file.clone(), start, len }
    }

    pub fn len(&self) -> usize {
        match self {
            Table::Loaded(data) => data.len(),
            Table::OnDisk { len, .. } => *len,
        }
    }

    /// Los bytes de un trozo, o `None` si se sale de la tabla.
    pub fn read(&self, range: Range<usize>) -> Option<Cow<'_, [u8]>> {
        match self {
            Table::Loaded(data) => data.get(range).map(Cow::Borrowed),
            Table::OnDisk { file, start, len } => {
                let size = range.end.checked_sub(range.start).filter(|_| range.end <= *len)?;
                file.read(start + range.start, size).map(|b| Cow::Owned(b.to_vec()))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cabeceras_falsas() {
        let error = |data: &[u8]| FontFile::from_bytes(data.to_vec()).err();
        assert_eq!(error(b""), Some(Error::NotAFont));
        assert_eq!(error(b"%PDF-1.4 no es una fuente"), Some(Error::NotAFont));
        // Una colección que dice tener cuatro mil millones de fuentes.
        assert_eq!(error(b"ttcf\x00\x01\x00\x00\xff\xff\xff\xff\x00\x00\x00\x00"), Some(Error::NotAFont));
        let empty = FontFile::from_bytes(b"\x00\x01\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00".to_vec()).unwrap();
        assert_eq!(empty.face_count(), 1);
        assert!(empty.directory(0).unwrap().is_empty());
        assert_eq!(empty.directory(1).err(), Some(Error::NoSuchFace(1)));
    }

    #[test]
    fn las_tablas_se_leen_a_trozos() {
        let mut data = b"\x00\x01\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00".to_vec();
        data.extend(0..100);
        let file = Arc::new(FontFile::from_bytes(data).unwrap());
        let table = Table::new(&file, Record { tag: Tag::new(b"test"), offset: 12, len: 1000 });
        assert_eq!(table.len(), 100, "se recorta a lo que hay");
        assert_eq!(table.read(3..6).unwrap(), &[3, 4, 5][..]);
        assert!(table.read(99..101).is_none());
        let split = Table::OnDisk { file: file.clone(), start: 12, len: 100 };
        assert_eq!(split.read(3..6).unwrap(), &[3, 4, 5][..]);
        assert!(split.read(99..101).is_none());
    }
}
