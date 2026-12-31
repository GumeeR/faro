//! Dónde están los casos de un banco.

use std::path::{Path, PathBuf};

/// Los programas de una carpeta, por orden alfabético. Una carpeta con `principal.mjs` es un solo caso.
pub fn find_cases(folder: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let entries = std::fs::read_dir(folder).unwrap_or_else(|e| panic!("{}: {e}", folder.display()));
    let mut entries: Vec<PathBuf> = entries.map(|entry| entry.expect("se puede leer").path()).collect();
    entries.sort();
    for path in entries {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if name.starts_with('.') || name == "ayuda.js" {
            continue;
        }
        if path.join("principal.mjs").is_file() {
            found.push(path.join("principal.mjs"));
        } else if path.is_dir() {
            found.append(&mut find_cases(&path));
        } else if path.extension().is_some_and(|e| e == "js" || e == "mjs") {
            found.push(path);
        }
    }
    found
}
