//! Los archivos del perfil: se leen con desconfianza y se cambian enteros.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, ErrorKind, Read as _, Write as _};
use std::path::Path;
use std::time::{Duration, Instant, SystemTime};

/// Lo más que ocupa un archivo del perfil. Uno mayor no lo ha escrito Faro.
const MAX_FILE: u64 = 256 << 20;
/// Lo que se espera a que otra ventana de Faro termine de guardar.
const PATIENCE: Duration = Duration::from_secs(1);

/// Con qué se reconoce que un archivo es el mismo que se dejó.
pub(super) type Stamp = Option<(u64, SystemTime)>;

pub(super) fn stamp(dir: &Path, name: &str) -> Stamp {
    let metadata = fs::metadata(dir.join(name)).ok()?;
    Some((metadata.len(), metadata.modified().ok()?))
}

/// Lo que hay en un archivo; vacío si no existe. Si no se puede leer se aparta: lo siguiente que se guarde ocupará su sitio, y a lo mejor alguien
/// puede sacar algo de él.
pub(super) fn read(dir: &Path, name: &str) -> String {
    match read_bytes(&dir.join(name)) {
        Ok(bytes) => String::from_utf8(bytes).unwrap_or_else(|error| {
            set_aside(dir, name);
            String::from_utf8_lossy(error.as_bytes()).into_owned()
        }),
        Err(error) if error.kind() == ErrorKind::NotFound => String::new(),
        Err(error) => {
            eprintln!("faro: no se puede leer {}: {error}", dir.join(name).display());
            drop(fs::rename(dir.join(name), spoiled(dir, name)));
            String::new()
        }
    }
}

fn read_bytes(path: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let metadata = fs::metadata(path)?;
    if !metadata.is_file() {
        return Err(io::Error::new(ErrorKind::InvalidInput, "no es un archivo"));
    }
    if metadata.len() > MAX_FILE {
        return Err(io::Error::new(ErrorKind::FileTooLarge, "es demasiado grande"));
    }
    File::open(path)?.take(MAX_FILE).read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn spoiled(dir: &Path, name: &str) -> std::path::PathBuf {
    dir.join(format!("{name}.dañado"))
}

/// Guarda una copia de un archivo del que no se ha entendido todo.
pub(super) fn set_aside(dir: &Path, name: &str) {
    if fs::copy(dir.join(name), spoiled(dir, name)).is_ok() {
        eprintln!("faro: hay partes de {} que no se entienden; queda una copia al lado", dir.join(name).display());
    }
}

pub(super) fn remove(dir: &Path, name: &str) {
    drop(fs::remove_file(dir.join(name)));
}

/// Quita también lo que se hubiera apartado.
pub(super) fn remove_spoiled(dir: &Path, name: &str) {
    drop(fs::remove_file(spoiled(dir, name)));
}

fn private_options() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.write(true).create(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
}

/// Crea la carpeta, que solo puede ver su dueño.
pub(super) fn create(dir: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)
}

/// Escribe un archivo que solo puede leer su dueño. Si algo falla a medias, sigue estando el anterior.
pub(super) fn write(dir: &Path, name: &str, text: &str) -> io::Result<()> {
    let new = dir.join(format!("{name}.nuevo"));
    let mut file = private_options().truncate(true).open(&new)?;
    let done = file.write_all(text.as_bytes()).and_then(|()| file.sync_all());
    let done = done.and_then(|()| fs::rename(&new, dir.join(name)));
    if done.is_err() {
        // Con el disco lleno, lo que se quede a medias quita sitio para la próxima.
        drop(fs::remove_file(new));
    }
    done
}

/// Un cerrojo entre programas: dura mientras viva el archivo. Espera un poco si lo tiene otro.
pub(super) fn lock(dir: &Path) -> io::Result<File> {
    let file = private_options().open(dir.join("cerrojo"))?;
    let end = Instant::now() + PATIENCE;
    loop {
        match file.try_lock() {
            Err(TryLockError::WouldBlock) if Instant::now() < end => std::thread::sleep(Duration::from_millis(5)),
            Err(TryLockError::WouldBlock) => {
                return Err(io::Error::new(ErrorKind::ResourceBusy, "otra ventana de Faro no termina de guardar"));
            }
            // Hay discos sin cerrojos: allí se guarda igual.
            Ok(()) | Err(TryLockError::Error(_)) => return Ok(file),
        }
    }
}

/// Lo mismo, para quien lo quiere mientras dure el programa y no espera.
pub(super) fn own(dir: &Path) -> Option<File> {
    create(dir).ok()?;
    let file = private_options().open(dir.join("en-uso")).ok()?;
    file.try_lock().is_ok().then_some(file)
}
