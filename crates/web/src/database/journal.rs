//! Una base de datos en el disco: un archivo al que solo se le añade por el final.
//!
//! Cada transacción confirmada se escribe entera de una vez y acaba en una marca. Si se corta a medias (se cierra el programa, se va la luz), al abrir
//! se encuentra una última transacción sin marca, o con sumas que no cuadran, y se recorta: las anteriores están todas y esa no está.
//!
//! El archivo son *tramos*: lo que miden, una suma y el contenido. El valor de un registro va detrás de su tramo, con su propia suma, para que abrir
//! una base no sea leer todos sus valores: solo se comprueban los que se escribieron después de la última vez que el disco aseguró que lo tenía todo.

use std::fs::{File, OpenOptions};
use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{FileExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use faro_compress::Crc32;

use super::book::{Book, Changes, Index, IndexPlan, Key, Record, Slot, Store};

const MAGIC: &[u8; 8] = b"FaroBD1\n";

/// Cada cuánto se pide al disco que lo asegure, si nadie lo pide antes.
const SYNC_EVERY: u64 = 8 << 20;

/// Lo que puede medir un tramo sin su valor. Más es que el archivo está mal.
const MAX_FRAME: usize = 256 << 20;

const NAME: u8 = 1;
const PLAN: u8 = 2;
const PUT: u8 = 3;
const ENTRIES: u8 = 4;
const DELETE: u8 = 5;
const CLEAR: u8 = 6;
const COUNTER: u8 = 7;
const COMMIT: u8 = 8;
/// Todo lo anterior está de verdad en el disco.
const SYNC: u8 = 9;

/// Los archivos que se quedan abiertos. El sistema no deja tener muchos: los demás se abren cada vez que hacen falta.
const MAX_OPEN: usize = 48;
static OPEN: AtomicUsize = AtomicUsize::new(0);

/// Lo que se junta antes de escribirlo.
const CHUNK: usize = 1 << 20;

/// Un archivo que se queda abierto si caben más.
struct Handle(Option<File>);

impl Handle {
    fn new(file: File) -> Handle {
        if OPEN.fetch_add(1, Ordering::Relaxed) < MAX_OPEN {
            return Handle(Some(file));
        }
        OPEN.fetch_sub(1, Ordering::Relaxed);
        Handle(None)
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        if self.0.is_some() {
            OPEN.fetch_sub(1, Ordering::Relaxed);
        }
    }
}

pub(super) struct Journal {
    file: Handle,
    path: PathBuf,
    /// Hasta dónde llega lo confirmado.
    pub end: u64,
    /// Lo escrito desde la última vez que se aseguró.
    loose: u64,
}

fn sum(bytes: &[u8]) -> u32 {
    let mut crc = Crc32::new();
    crc.update(bytes);
    crc.value()
}

fn broken() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "la base de datos está dañada")
}

// ---------------------------------------------------------------------- escribir y leer tramos

/// Un tramo que se está escribiendo.
struct Frame<'a> {
    out: &'a mut Vec<u8>,
    start: usize,
}

impl Frame<'_> {
    fn new(out: &mut Vec<u8>, kind: u8) -> Frame<'_> {
        let start = out.len();
        out.extend_from_slice(&[0; 8]);
        out.push(kind);
        Frame { out, start }
    }

    fn number(&mut self, value: u64) -> &mut Self {
        self.out.extend_from_slice(&value.to_le_bytes());
        self
    }

    fn small(&mut self, value: u32) -> &mut Self {
        self.out.extend_from_slice(&value.to_le_bytes());
        self
    }

    fn bytes(&mut self, value: &[u8]) -> &mut Self {
        self.small(value.len() as u32).out.extend_from_slice(value);
        self
    }

    fn entries(&mut self, entries: &[(u32, Key)]) -> &mut Self {
        self.small(entries.len() as u32);
        for (index, key) in entries {
            self.small(*index).bytes(key);
        }
        self
    }

    fn end(&mut self) {
        let len = (self.out.len() - self.start - 8) as u32;
        let sum = sum(&self.out[self.start + 8..]);
        self.out[self.start..self.start + 4].copy_from_slice(&len.to_le_bytes());
        self.out[self.start + 4..self.start + 8].copy_from_slice(&sum.to_le_bytes());
    }
}

/// Lo que queda por leer de un tramo.
struct Fields<'a>(&'a [u8]);

impl<'a> Fields<'a> {
    fn take(&mut self, len: usize) -> io::Result<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(len).ok_or_else(broken)?;
        self.0 = rest;
        Ok(head)
    }

    fn number(&mut self) -> io::Result<u64> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().map_err(|_| broken())?))
    }

    fn small(&mut self) -> io::Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().map_err(|_| broken())?))
    }

    fn bytes(&mut self) -> io::Result<&'a [u8]> {
        let len = self.small()? as usize;
        self.take(len)
    }

    fn text(&mut self) -> io::Result<String> {
        String::from_utf8(self.bytes()?.to_vec()).map_err(|_| broken())
    }

    fn flag(&mut self) -> io::Result<bool> {
        Ok(self.small()? != 0)
    }

    fn entries(&mut self) -> io::Result<Vec<(u32, Key)>> {
        // Lo que diga que hay no se cree hasta leerlo.
        let count = self.small()?;
        (0..count).map(|_| Ok((self.small()?, self.bytes()?.into()))).collect()
    }
}

/// Un tramo que se acaba de leer, con el sitio de su valor si lo tiene.
struct Piece {
    body: Vec<u8>,
    value: Option<Slot>,
    end: u64,
}

struct Reader {
    file: BufReader<File>,
    at: u64,
    len: u64,
}

impl Reader {
    fn new(file: &File) -> io::Result<Reader> {
        let mut file = BufReader::with_capacity(1 << 16, file.try_clone()?);
        file.seek(SeekFrom::Start(0))?;
        let mut magic = [0; 8];
        let len = file.get_ref().metadata()?.len();
        file.read_exact(&mut magic)?;
        if magic != *MAGIC {
            return Err(broken());
        }
        Ok(Reader { file, at: 8, len })
    }

    /// El tramo siguiente, o nada si no está entero.
    fn next(&mut self) -> io::Result<Option<Piece>> {
        if self.len - self.at < 9 {
            return Ok(None);
        }
        let mut head = [0; 8];
        self.file.read_exact(&mut head)?;
        let word = |at: usize| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
        let (len, expected) = (word(0) as usize, word(4));
        if len == 0 || len > MAX_FRAME || self.len - self.at - 8 < len as u64 {
            return Ok(None);
        }
        let mut body = vec![0; len];
        self.file.read_exact(&mut body)?;
        if sum(&body) != expected {
            return Ok(None);
        }
        self.at += 8 + len as u64;
        let mut value = None;
        if body[0] == PUT {
            let mut fields = Fields(&body[1..]);
            let (size, sum) = (fields.small()?, fields.small()?);
            if self.len - self.at < u64::from(size) {
                return Ok(None);
            }
            value = Some(Slot::Disk { at: self.at, len: size, sum });
            self.file.seek_relative(i64::from(size))?;
            self.at += u64::from(size);
        }
        Ok(Some(Piece { body, value, end: self.at }))
    }
}

// ---------------------------------------------------------------------- qué lleva cada uno

/// Cómo es la base entera. Va siempre completo: cambia pocas veces.
fn write_plan(out: &mut Vec<u8>, book: &Book) {
    let mut frame = Frame::new(out, PLAN);
    frame.number(book.version).small(book.last_id).small(book.stores.len() as u32);
    for (id, store) in &book.stores {
        frame.small(*id).bytes(&store.name).bytes(store.path.as_bytes()).small(store.is_auto.into());
        frame.small(store.indexes.len() as u32);
        for (id, Index { plan, .. }) in &store.indexes {
            frame.small(*id).bytes(&plan.name).bytes(plan.path.as_bytes());
            frame.small(plan.is_unique.into()).small(plan.is_multiple.into());
        }
    }
    frame.end();
}

/// Aplica el plan leído a lo que ya hay: lo que no esté en él, se va.
fn read_plan(book: &mut Book, fields: &mut Fields<'_>) -> io::Result<()> {
    (book.version, book.last_id) = (fields.number()?, fields.small()?);
    let mut old = std::mem::take(&mut book.stores);
    for _ in 0..fields.small()? {
        let (id, name, path, is_auto) = (fields.small()?, Key::from(fields.bytes()?), fields.text()?, fields.flag()?);
        let mut store = old.remove(&id).unwrap_or_else(|| Store::new(name.clone(), path, is_auto));
        // Se le puede haber cambiado el nombre.
        store.name = name;
        let mut indexes = std::mem::take(&mut store.indexes);
        for _ in 0..fields.small()? {
            let id = fields.small()?;
            let (name, path) = (fields.bytes()?.into(), fields.text()?);
            let plan = IndexPlan { name, path, is_unique: fields.flag()?, is_multiple: fields.flag()? };
            let entries = indexes.remove(&id).map(|index| index.entries).unwrap_or_default();
            store.indexes.insert(id, Index { plan, entries });
        }
        book.stores.insert(id, store);
    }
    // Lo que ocupaban los que ya no están se quita con ellos.
    for (id, store) in old {
        let keys: Vec<Key> = store.records.keys().cloned().collect();
        book.stores.insert(id, store);
        keys.iter().for_each(|key| drop(book.replace(id, key, None)));
        book.stores.remove(&id);
    }
    Ok(())
}

fn apply(book: &mut Book, piece: &Piece) -> io::Result<()> {
    let mut fields = Fields(&piece.body[1..]);
    match piece.body[0] {
        PLAN => read_plan(book, &mut fields)?,
        PUT => {
            fields.take(8)?;
            let (store, key, entries) = (fields.small()?, fields.bytes()?, fields.entries()?);
            let value = piece.value.clone().ok_or_else(broken)?;
            book.replace(store, key, Some(Record { value, entries }));
        }
        ENTRIES => {
            let (store, key, entries) = (fields.small()?, fields.bytes()?, fields.entries()?);
            let old = book.stores.get(&store).and_then(|store| store.records.get(key)).ok_or_else(broken)?;
            let value = old.value.clone();
            book.replace(store, key, Some(Record { value, entries }));
        }
        DELETE => {
            let store = fields.small()?;
            book.replace(store, fields.bytes()?, None);
        }
        CLEAR => {
            let store = fields.small()?;
            let keys: Vec<Key> =
                book.stores.get(&store).map_or(Vec::new(), |own| own.records.keys().cloned().collect());
            keys.iter().for_each(|key| drop(book.replace(store, key, None)));
        }
        COUNTER => {
            let (store, next) = (fields.small()?, fields.number()?);
            if let Some(store) = book.stores.get_mut(&store) {
                store.next = next;
            }
        }
        _ => {}
    }
    Ok(())
}

fn open_file(path: &Path, is_new: bool) -> io::Result<File> {
    OpenOptions::new().read(true).write(true).create_new(is_new).mode(0o600).open(path)
}

/// El nombre de la base que hay en un archivo, sin leer nada más.
pub(super) fn name_of(path: &Path) -> io::Result<Vec<u8>> {
    let piece = Reader::new(&File::open(path)?)?.next()?.ok_or_else(broken)?;
    if piece.body[0] != NAME {
        return Err(broken());
    }
    Ok(Fields(&piece.body[1..]).bytes()?.to_vec())
}

impl Journal {
    /// Empieza un archivo para una base que no existía.
    pub fn create(path: &Path, name: &[u8]) -> io::Result<Journal> {
        let mut out = MAGIC.to_vec();
        Frame::new(&mut out, NAME).bytes(name).end();
        let mut file = open_file(path, true)?;
        file.write_all(&out)?;
        Ok(Journal { file: Handle::new(file), path: path.to_owned(), end: out.len() as u64, loose: out.len() as u64 })
    }

    /// Abre uno y lee lo que hay hasta su última transacción entera. Lo que haya después se recorta.
    pub fn open(path: &Path) -> io::Result<(Journal, Book)> {
        let file = open_file(path, false)?;
        // Una vuelta para saber hasta dónde estaba asegurado, que se puede creer, y otra para leerlo.
        let mut safe = 0;
        let mut reader = Reader::new(&file)?;
        while let Some(piece) = reader.next()? {
            if piece.body[0] == SYNC {
                safe = piece.end;
            }
        }
        let mut reader = Reader::new(&file)?;
        let first = reader.next()?.filter(|piece| piece.body[0] == NAME).ok_or_else(broken)?;
        let (mut end, mut book, mut waiting) = (first.end, Book::default(), Vec::new());
        while let Some(piece) = reader.next()? {
            if let Some(Slot::Disk { at, len, sum: expected }) = &piece.value
                && *at >= safe
            {
                let mut value = vec![0; *len as usize];
                file.read_exact_at(&mut value, *at)?;
                if sum(&value) != *expected {
                    break;
                }
            }
            match piece.body[0] {
                COMMIT => {
                    waiting.drain(..).try_for_each(|piece| apply(&mut book, &piece))?;
                    end = piece.end;
                }
                SYNC => end = piece.end,
                _ => waiting.push(piece),
            }
        }
        if end < file.metadata()?.len() {
            file.set_len(end)?;
        }
        book.measure_plan();
        Ok((Journal { file: Handle::new(file), path: path.to_owned(), end, loose: end - safe }, book))
    }

    fn with<T>(&self, work: impl FnOnce(&File) -> io::Result<T>) -> io::Result<T> {
        match &self.file.0 {
            Some(file) => work(file),
            None => work(&open_file(&self.path, false)?),
        }
    }

    pub fn read(&self, slot: &Slot) -> io::Result<Arc<[u8]>> {
        match slot {
            Slot::Memory(bytes) => Ok(bytes.clone()),
            Slot::Disk { at, len, sum: expected } => {
                let mut value = vec![0; *len as usize];
                self.with(|file| file.read_exact_at(&mut value, *at))?;
                if sum(&value) == *expected { Ok(value.into()) } else { Err(broken()) }
            }
        }
    }

    /// Escribe lo que ha cambiado una transacción. Si no se puede, el archivo se queda como estaba. Los valores pasan a estar en el disco.
    pub fn commit(&mut self, book: &mut Book, changes: &Changes, is_strict: bool) -> io::Result<()> {
        let start = (self.end, self.loose);
        let placed = match self.write_changes(book, changes) {
            Ok(placed) => placed,
            Err(error) => {
                (self.end, self.loose) = start;
                // Aunque no se pueda recortar, lo que sobra no tiene marca, y lo siguiente se escribe encima.
                let _ = self.with(|file| file.set_len(start.0));
                return Err(error);
            }
        };
        for (store, key, slot) in placed {
            book.settle(store, &key, slot);
        }
        if (is_strict || self.loose > SYNC_EVERY)
            && let Err(error) = self.sync()
            && is_strict
        {
            // Está escrito, así que no se puede deshacer; pero tampoco se puede prometer que dure.
            eprintln!("faro: no se puede asegurar {}: {error}", self.path.display());
        }
        Ok(())
    }

    /// Escribe el archivo de nuevo si le sobra más de la mitad y más de `waste`. Solo se puede si nadie está cambiando la base: lo que no se ha confirmado
    /// no debe guardarse, y quien tuviera que deshacerlo buscaría los valores donde ya no están.
    pub fn tidy(&mut self, book: &mut Book, waste: usize) {
        if self.end > (2 * book.size.stored + waste) as u64 {
            // Si no se puede, el de ahora sigue valiendo.
            let _ = self.rewrite(book);
        }
    }

    fn write_changes(&mut self, book: &Book, changes: &Changes) -> io::Result<Vec<(u32, Key, Slot)>> {
        let (start, mut out) = (self.end, Vec::new());
        if changes.has_new_plan {
            write_plan(&mut out, book);
        }
        for store in changes.cleared.iter().filter(|id| book.stores.contains_key(id)) {
            Frame::new(&mut out, CLEAR).small(*store).end();
        }
        for id in changes.counted.keys() {
            if let Some(store) = book.stores.get(id) {
                Frame::new(&mut out, COUNTER).small(*id).number(store.next).end();
            }
        }
        let mut placed = Vec::new();
        for ((store, key), only_entries) in &changes.touched {
            let Some(own) = book.stores.get(store) else { continue };
            match own.records.get(key) {
                None => Frame::new(&mut out, DELETE).small(*store).bytes(key).end(),
                Some(Record { value: Slot::Memory(value), entries }) => {
                    placed.push((*store, key.clone(), self.put(&mut out, *store, key, value, entries)));
                }
                Some(Record { entries, .. }) if *only_entries => {
                    Frame::new(&mut out, ENTRIES).small(*store).bytes(key).entries(entries).end();
                }
                Some(_) => {}
            }
            if out.len() > CHUNK {
                self.append(&out)?;
                out.clear();
            }
        }
        if !out.is_empty() || self.end > start {
            Frame::new(&mut out, COMMIT).end();
            self.append(&out)?;
        }
        Ok(placed)
    }

    /// Añade un registro a lo que se va a escribir, y dice dónde quedará su valor.
    fn put(&self, out: &mut Vec<u8>, store: u32, key: &[u8], value: &[u8], entries: &[(u32, Key)]) -> Slot {
        let (len, sum) = (value.len() as u32, sum(value));
        Frame::new(out, PUT).small(len).small(sum).small(store).bytes(key).entries(entries).end();
        let at = self.end + out.len() as u64;
        out.extend_from_slice(value);
        Slot::Disk { at, len, sum }
    }

    fn append(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.with(|file| file.write_all_at(bytes, self.end))?;
        self.end += bytes.len() as u64;
        self.loose += bytes.len() as u64;
        Ok(())
    }

    /// Pide al disco que lo tenga todo de verdad, y lo apunta.
    pub fn sync(&mut self) -> io::Result<()> {
        if self.loose == 0 {
            return Ok(());
        }
        self.with(File::sync_data)?;
        let mut mark = Vec::new();
        Frame::new(&mut mark, SYNC).end();
        self.append(&mark)?;
        self.loose = 0;
        Ok(())
    }

    /// Escribe el archivo de nuevo, solo con lo que hay, y lo pone en el sitio del viejo cuando ya está seguro.
    fn rewrite(&mut self, book: &mut Book) -> io::Result<()> {
        let path = self.path.with_extension("nuevo");
        let _ = std::fs::remove_file(&path);
        let mut new = Journal::create(&path, &name_of(&self.path)?)?;
        let mut out = Vec::new();
        write_plan(&mut out, book);
        let mut placed = Vec::new();
        for (id, store) in &book.stores {
            Frame::new(&mut out, COUNTER).small(*id).number(store.next).end();
            for (key, record) in &store.records {
                let value = self.read(&record.value)?;
                placed.push((*id, key.clone(), new.put(&mut out, *id, key, &value, &record.entries)));
                if out.len() > CHUNK {
                    new.append(&out)?;
                    out.clear();
                }
            }
        }
        Frame::new(&mut out, COMMIT).end();
        new.append(&out)?;
        new.sync()?;
        std::fs::rename(&path, &self.path)?;
        if let Some(dir) = self.path.parent() {
            let _ = File::open(dir).and_then(|dir| dir.sync_all());
        }
        new.path.clone_from(&self.path);
        for (store, key, slot) in placed {
            book.settle(store, &key, slot);
        }
        *self = new;
        Ok(())
    }
}
