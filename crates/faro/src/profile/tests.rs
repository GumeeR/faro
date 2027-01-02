use std::fs;

use super::*;

#[test]
fn lo_guardado_se_recupera_igual() {
    let dir = std::env::temp_dir().join(format!("faro-perfil-{}", std::process::id()));
    let mut one = Profile::open(Some(dir.clone()));
    one.visit("https://a.es/", "Título\tcon\ntrampas \\n", true);
    one.toggle_bookmark("https://b.es/", "B");
    one.set_storage("https://a.es", vec![("k\t".into(), "v\r\n".into())]);
    one.save();
    let two = Profile::open(Some(dir.clone()));
    assert_eq!(two.seen, one.seen);
    assert_eq!(two.bookmarks, one.bookmarks);
    assert_eq!(two.storage("https://a.es"), [("k\t".to_owned(), "v\r\n".to_owned())]);
    assert_eq!(["https://b.es", "https://a.es"].map(|origin| two.has_bookmark_in(origin)), [true, false]);
    // La segunda ventana no puede usar la misma carpeta de bases de datos, pero tiene dónde guardar.
    let vaults = [one.vault(), two.vault(), Profile::default().vault()].map(|vault| format!("{vault:?}"));
    assert_eq!(vaults.map(|text| text.contains("faro-perfil")), [true, false, false]);
    fs::remove_dir_all(dir).expect("se puede borrar");
}

#[test]
fn se_sugiere_primero_lo_que_empieza_igual_y_lo_mas_visto() {
    let mut p = Profile::default();
    for (url, times) in [("https://noticias.es/rust", 1), ("https://www.rust-lang.org/", 1), ("https://docs.rs/", 3)] {
        (0..times).for_each(|_| p.visit(url, "Rust", true));
    }
    let urls: Vec<String> = p.suggest("rust", 5).into_iter().map(|(u, _)| u).collect();
    assert_eq!(urls, ["https://www.rust-lang.org/", "https://docs.rs/", "https://noticias.es/rust"]);
    assert!(p.suggest("rust python", 5).is_empty());
}

/// Una carpeta para una prueba, que se borra al acabar.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let dir = std::env::temp_dir().join(format!("faro-perfil-{name}-{}", std::process::id()));
        drop(fs::remove_dir_all(&dir));
        Folder(dir)
    }

    fn open(&self) -> Profile {
        Profile::open(Some(self.0.clone()))
    }

    fn put(&self, name: &str, bytes: &[u8]) {
        fs::create_dir_all(&self.0).expect("se puede crear");
        fs::write(self.0.join(name), bytes).expect("se puede escribir");
    }

    fn get(&self, name: &str) -> Option<Vec<u8>> {
        fs::read(self.0.join(name)).ok()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

fn urls(profile: &Profile) -> Vec<&str> {
    profile.seen.iter().map(|seen| seen.url.as_str()).collect()
}

fn marks(profile: &Profile) -> Vec<&str> {
    profile.bookmarks.iter().map(|(url, _)| url.as_str()).collect()
}

#[test]
fn un_archivo_estropeado_no_se_lleva_lo_demas() {
    let dir = Folder::new("estropeado");
    // Un octeto que no es UTF-8, una línea cortada, otra de una versión posterior y otra sin sentido.
    let spoiled =
        b"5\t1\thttps://a.es/\tA\xff\n6\t2\thttps://b.es/\tB\totra cosa\nbasura\n7\t1\thttps://c.es/\tC\n8\t1";
    dir.put(HISTORY, spoiled);
    dir.put(BOOKMARKS, b"https://m.es/\tM\n\xf0\x9f");
    let mut profile = dir.open();
    assert_eq!(urls(&profile), ["https://a.es/", "https://b.es/", "https://c.es/"]);
    assert_eq!(marks(&profile), ["https://m.es/"]);
    profile.visit("https://d.es/", "", true);
    profile.save();
    assert_eq!(urls(&dir.open()).len(), 4);
    assert_eq!(dir.get("historial.dañado").as_deref(), Some(&spoiled[..]), "se guarda una copia de lo que había");
}

#[test]
fn lo_que_no_se_puede_leer_se_aparta_y_no_se_pisa() {
    let dir = Folder::new("ilegible");
    fs::create_dir_all(dir.0.join(BOOKMARKS)).expect("se puede crear");
    let mut profile = dir.open();
    profile.toggle_bookmark("https://a.es/", "A");
    profile.save();
    assert_eq!(marks(&dir.open()), ["https://a.es/"]);
    assert!(dir.0.join("marcadores.dañado").is_dir());
}

#[test]
fn si_no_se_puede_guardar_se_vuelve_a_intentar() {
    let dir = Folder::new("cerrado");
    // Donde debería estar la carpeta hay un archivo.
    fs::write(&dir.0, "").expect("se puede escribir");
    let mut profile = dir.open();
    profile.visit("https://a.es/", "A", true);
    profile.toggle_bookmark("https://a.es/", "A");
    profile.save();
    fs::remove_file(&dir.0).expect("se puede borrar");
    profile.save();
    assert_eq!(urls(&dir.open()), ["https://a.es/"]);
    // Uno que no se puede cambiar no impide guardar los demás.
    fs::create_dir_all(dir.0.join("historial.nuevo")).expect("se puede crear");
    profile.visit("https://b.es/", "B", true);
    profile.toggle_bookmark("https://b.es/", "B");
    profile.save();
    assert_eq!(marks(&dir.open()), ["https://a.es/", "https://b.es/"]);
    fs::remove_dir(dir.0.join("historial.nuevo")).expect("se puede borrar");
    profile.save();
    assert_eq!(urls(&dir.open()), ["https://a.es/", "https://b.es/"]);
}

#[test]
fn dos_ventanas_con_el_mismo_perfil_no_se_pisan() {
    let dir = Folder::new("dos");
    let mut first = dir.open();
    for url in ["https://1.es/", "https://2.es/"] {
        first.visit(url, "", true);
        first.toggle_bookmark(url, "");
    }
    first.set_storage("https://1.es", vec![("k".into(), "0".into())]);
    first.cookies = "9\t-\tLax\t1.es\t/\ta\t0\n9\t-\tLax\t1.es\t/\tb\t0\n".into();
    first.save();
    let (mut one, mut two) = (dir.open(), dir.open());
    one.visit("https://uno.es/", "", true);
    one.toggle_bookmark("https://uno.es/", "");
    one.toggle_bookmark("https://1.es/", "");
    one.set_storage("https://1.es", vec![("k".into(), "1".into())]);
    one.cookies = one.cookies.replace("a\t0", "a\t1");
    two.visit("https://dos.es/", "", true);
    two.toggle_bookmark("https://dos.es/", "");
    two.unvisit("https://2.es/");
    two.set_storage("https://2.es", vec![("k".into(), "2".into())]);
    two.cookies = two.cookies.replace("b\t0", "b\t2");
    assert_eq!(one.save(), "");
    let news = two.save();
    assert!(news.contains("a\t1") && !news.contains("b\t"), "{news:?}");
    let last = dir.open();
    assert_eq!(marks(&last), ["https://2.es/", "https://dos.es/", "https://uno.es/"]);
    let mut seen = urls(&last);
    seen.sort_unstable();
    assert_eq!(seen, ["https://1.es/", "https://dos.es/", "https://uno.es/"]);
    let kept = ["https://1.es", "https://2.es"].map(|origin| last.storage(origin)[0].1.clone());
    assert_eq!(kept, ["1", "2"]);
}

#[test]
fn muchas_ventanas_guardando_a_la_vez() {
    let dir = Folder::new("muchas");
    std::thread::scope(|scope| {
        for who in 0..4 {
            let mut profile = dir.open();
            scope.spawn(move || {
                for i in 0..8 {
                    profile.visit(&format!("https://{who}.es/{i}"), "", true);
                    profile.toggle_bookmark(&format!("https://{who}.es/{i}"), "");
                    profile.save();
                }
            });
        }
    });
    let last = dir.open();
    assert_eq!((last.seen.len(), last.bookmarks.len()), (32, 32));
}

#[test]
fn tras_un_cierre_brusco_se_sabe_que_habia_abierto() {
    let dir = Folder::new("brusco");
    let tab = |url: &str| (url.to_owned(), "título".to_owned());
    let mut one = dir.open();
    assert!(one.interrupted.is_empty());
    one.keep_session(&[tab("https://a.es/"), tab("https://b.es/")]);
    // Otra ventana a la vez ni se entera ni lo estropea.
    let mut other = dir.open();
    assert!(other.interrupted.is_empty());
    other.keep_session(&[tab("https://z.es/")]);
    other.end_session();
    drop((one, other));
    let mut two = dir.open();
    assert_eq!(two.interrupted, [tab("https://a.es/"), tab("https://b.es/")]);
    // Si vuelve a caerse antes de haberlas abierto, siguen ahí.
    two.keep_session(&[tab("https://b.es/")]);
    drop(two);
    let mut three = dir.open();
    assert_eq!(three.interrupted.len(), 2);
    three.end_session();
    drop(three);
    assert!(dir.open().interrupted.is_empty(), "se cerró bien");
}

#[test]
fn borrar_el_historial_no_deja_copias() {
    let dir = Folder::new("borrar");
    dir.put(HISTORY, b"5\t1\thttps://secreto.es/\t\nbasura\n");
    let mut profile = dir.open();
    profile.keep_session(&[("https://secreto.es/".into(), String::new())]);
    profile.forget();
    profile.save();
    profile.keep_session(&[]);
    for entry in fs::read_dir(&dir.0).expect("está") {
        let path = entry.expect("se puede leer").path();
        let text = fs::read(&path).unwrap_or_default();
        assert!(!String::from_utf8_lossy(&text).contains("secreto"), "{}", path.display());
    }
}

#[test]
fn en_privado_no_se_toca_el_disco() {
    let mut profile = Profile::open(None);
    profile.visit("https://a.es/", "", true);
    profile.keep_session(&[("https://a.es/".into(), String::new())]);
    assert_eq!(profile.save(), "");
    assert!(profile.dir.is_none() && profile.owner.is_none() && profile.is_dirty);
}

#[test]
fn donde_no_se_bloquea_se_recuerda() {
    let dir = Folder::new("escudo");
    let trust = |names: &[&str]| names.iter().map(|&name| name.to_owned()).collect();
    let mut one = dir.open();
    assert_eq!(one.shield(), Choice::default());
    one.set_shield(&Choice { is_off: true, trusted: trust(&["a.es", "b.es"]) });
    one.save();
    let mut two = dir.open();
    assert_eq!(two.shield(), Choice { is_off: true, trusted: trust(&["b.es", "a.es"]) });
    // Los sitios se olvidan con el historial; el ajuste, no.
    two.forget();
    two.save();
    assert_eq!(dir.open().shield(), Choice { is_off: true, trusted: trust(&[]) });
    two.set_shield(&Choice::default());
    two.save();
    assert_eq!(dir.open().shield(), Choice::default());
}
