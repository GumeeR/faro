//! Guardar lo que se descarga.

use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind, Write as _};
use std::path::{Path, PathBuf};

/// Lo deja en una carpeta sin pisar nada: si el nombre ya está cogido, le pone un número. Si no cabe, no deja un trozo.
pub(crate) fn save(dir: &Path, name: &str, body: &[u8]) -> io::Result<PathBuf> {
    let (stem, end) = name.rsplit_once('.').map_or((name, String::new()), |(stem, end)| (stem, format!(".{end}")));
    for n in 1..10_000 {
        let path = dir.join(if n == 1 { name.to_owned() } else { format!("{stem} {n}{end}") });
        let mut file = match OpenOptions::new().write(true).create_new(true).open(&path) {
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            file => file?,
        };
        // Antes de escribir nada, para que en ningún momento parezca un archivo de casa.
        faro_window::mark_as_downloaded(&path);
        return match file.write_all(body) {
            Ok(()) => Ok(path),
            Err(error) => {
                drop(fs::remove_file(&path));
                Err(error)
            }
        };
    }
    Err(io::Error::new(ErrorKind::AlreadyExists, "ya hay demasiados archivos con ese nombre"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn una_descarga_no_pisa_nada_y_lleva_la_marca_de_internet() {
        let dir = std::env::temp_dir().join(format!("faro-descargas-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("se puede crear");
        // Un enlace puesto ahí a propósito tampoco se sigue.
        #[cfg(unix)]
        std::os::unix::fs::symlink(dir.join("otro"), dir.join("a.tar.gz")).expect("se puede enlazar");
        let names: Vec<String> = (0..3)
            .map(|i| save(&dir, "a.tar.gz", &[i]).expect("se guarda"))
            .map(|path| path.file_name().unwrap_or_default().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["a.tar 2.gz", "a.tar 3.gz", "a.tar 4.gz"]);
        assert!(!dir.join("otro").exists());
        assert_eq!(fs::read(dir.join("a.tar 3.gz")).expect("está"), [1]);
        #[cfg(target_os = "macos")]
        {
            let marks = std::process::Command::new("/usr/bin/xattr").arg(dir.join("a.tar 2.gz")).output();
            let marks = String::from_utf8(marks.expect("está en macOS").stdout).expect("es texto");
            assert!(marks.contains("com.apple.quarantine"), "{marks:?}");
        }
        fs::remove_dir_all(&dir).expect("se puede borrar");
        assert!(save(&dir, "x", b"").is_err());
    }
}
