//! Pruebas del almacén sin páginas: turnos, vuelta atrás, cortes, archivos estropeados y cupos.

use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};

use super::*;

const LIMITS: Limits = Limits { stored: 1 << 20, all_stored: 3 << 20, held: 1 << 20, all_held: 4 << 20 };

/// Una carpeta que se borra al acabar.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let path = std::env::temp_dir().join(format!("faro-datos-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        Folder(path)
    }

    fn vault(&self) -> Arc<Vault> {
        Vault::with_limits(&self.0, LIMITS).expect("se puede usar")
    }

    /// Los archivos de las bases.
    fn files(&self) -> Vec<PathBuf> {
        let dirs =
            fs::read_dir(&self.0).expect("existe").flatten().map(|entry| entry.path()).filter(|path| path.is_dir());
        let files = dirs.flat_map(|dir| fs::read_dir(dir).expect("existe").flatten().map(|entry| entry.path()));
        files.filter(|path| path.extension().is_some_and(|kind| kind == "db")).collect()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Un documento de mentira.
struct Client {
    desk: Desk,
    news: Receiver<News>,
    /// La conexión y el almacén que usan las pruebas cortas.
    own: RefCell<(u64, u32)>,
}

impl Client {
    fn new(vault: &Arc<Vault>, site: &str) -> Client {
        let (sender, news) = channel();
        let sender = Mutex::new(sender);
        let listener = Arc::new(move |news| drop(lock(&sender).send(news)));
        Client { desk: Desk::new(vault, site, listener), news, own: RefCell::default() }
    }

    fn next(&self) -> News {
        self.news.try_recv().expect("hay una noticia")
    }

    fn is_quiet(&self) -> bool {
        self.news.try_recv().is_err()
    }

    /// Abre la base con un almacén «a», creándolo si hace falta.
    fn open(&self, version: u64) {
        self.desk.open(b"base", Some(version), false);
        self.opened();
    }

    fn opened(&self) {
        let News::Opened { connection, upgrade, plan, .. } = self.next() else { panic!("no se abre") };
        let mut store = plan.stores.first().map_or(0, |store| store.id);
        if let Some(upgrade) = upgrade {
            if store == 0 {
                store = self.desk.create_store(upgrade, b"a", String::new(), false).expect("cabe");
            }
            self.desk.commit(upgrade).expect("se guarda");
        }
        *self.own.borrow_mut() = (connection, store);
    }

    fn begin(&self, mode: Mode) -> (u64, bool) {
        let (connection, store) = *self.own.borrow();
        self.desk.begin(connection, vec![store], mode, false).expect("está abierta")
    }

    fn put(&self, transaction: u64, key: &[u8], value: &[u8]) -> Result<(), Trouble> {
        self.desk.put(transaction, self.own.borrow().1, key, value.to_vec(), Vec::new(), false)
    }

    fn save(&self, key: &[u8], value: &[u8]) -> Result<(), Trouble> {
        let (transaction, _) = self.begin(Mode::Write);
        let result = self.put(transaction, key, value);
        if result.is_err() {
            self.desk.abort(transaction);
            return result;
        }
        self.desk.commit(transaction)
    }

    /// Todo lo que hay, como `clave=valor`.
    fn all(&self) -> String {
        let (transaction, _) = self.begin(Mode::Read);
        let range = Range::default();
        let rows = self.desk.rows(transaction, &whole(self.own.borrow().1, &range)).expect("se lee");
        self.desk.abort(transaction);
        let show = |row: &desk::Row| {
            let value = row.value.as_ref().expect("se ha pedido");
            format!("{}={}", String::from_utf8_lossy(&row.key), String::from_utf8_lossy(value))
        };
        rows.iter().map(show).collect::<Vec<_>>().join(" ")
    }
}

fn whole(store: u32, range: &Range) -> Walk<'_> {
    Walk {
        store,
        index: 0,
        range,
        is_back: false,
        is_unique: false,
        after: None,
        skip: 0,
        most: usize::MAX,
        room: usize::MAX,
        wants_values: true,
    }
}

#[test]
fn se_guarda_y_se_vuelve_a_leer() {
    let folder = Folder::new("guardar");
    {
        let vault = folder.vault();
        // Otro programa no puede usar la misma carpeta a la vez.
        assert!(Vault::with_limits(&folder.0, LIMITS).is_err());
        let client = Client::new(&vault, "https://a.test");
        client.open(1);
        client.save(b"uno", b"1").expect("cabe");
        client.save(b"dos", b"2").expect("cabe");
        client.save(b"uno", b"11").expect("cabe");
        let (transaction, _) = client.begin(Mode::Write);
        client.put(transaction, b"tres", b"3").expect("cabe");
        // Se va sin confirmarla.
    }
    let vault = folder.vault();
    let client = Client::new(&vault, "https://a.test");
    assert_eq!(client.desk.list(), [(b"base"[..].into(), 1)]);
    client.open(1);
    assert_eq!(client.all(), "dos=2 uno=11");
    // Cada origen ve solo lo suyo.
    assert!(Client::new(&vault, "https://b.test").desk.list().is_empty());
}

#[test]
fn deshacer_lo_deja_todo_igual() {
    let vault = Vault::in_memory();
    let client = Client::new(&vault, "a");
    client.desk.open(b"base", Some(1), false);
    let News::Opened { connection, upgrade: Some(upgrade), .. } = client.next() else { panic!("es nueva") };
    let desk = &client.desk;
    let store = desk.create_store(upgrade, b"a", String::new(), true).expect("cabe");
    let plan = IndexPlan { name: b"i"[..].into(), path: String::new(), is_unique: true, is_multiple: false };
    let index = desk.create_index(upgrade, store, plan).expect("cabe");
    let entry = |key: &[u8]| vec![(index, key.into())];
    desk.put(upgrade, store, b"1", b"x".to_vec(), entry(b"p"), true).expect("cabe");
    desk.put(upgrade, store, b"2", b"y".to_vec(), entry(b"q"), true).expect("cabe");
    desk.commit(upgrade).expect("se guarda");
    let before = desk.estimate().usage;
    let look = || {
        let (transaction, _) = desk.begin(connection, vec![store], Mode::Read, false).expect("está abierta");
        let range = Range::default();
        let mut out = Vec::new();
        for index in [0, index] {
            for row in desk.rows(transaction, &Walk { index, ..whole(store, &range) }).expect("se lee") {
                out.push((row.key, row.primary, row.value.expect("se ha pedido").to_vec()));
            }
        }
        desk.abort(transaction);
        out
    };
    let old = look();
    assert_eq!(old.len(), 4);
    let changes: [&dyn Fn(u64); 6] = [
        &|t| desk.put(t, store, b"1", b"z".to_vec(), entry(b"r"), false).expect("cabe"),
        &|t| desk.delete(t, store, &Range::default()).expect("se puede"),
        &|t| desk.clear(t, store).expect("se puede"),
        &|t| desk.put(t, store, b"3", vec![0; 1000], entry(b"p"), false).unwrap_or(()),
        &|t| desk.put(t, store, b"4", vec![0; 1000], entry(b"p"), false).unwrap_or(()),
        &|t| assert!(desk.next_key(t, store).expect("se puede").is_some()),
    ];
    // Todos los órdenes de tres cambios.
    for n in 0..changes.len().pow(3) {
        let (transaction, _) = desk.begin(connection, vec![store], Mode::Write, false).expect("está abierta");
        for change in [n % 6, n / 6 % 6, n / 36] {
            changes[change](transaction);
        }
        desk.abort(transaction);
        assert_eq!(look(), old, "{n}");
        assert_eq!(desk.estimate().usage, before, "{n}");
    }
    let (transaction, _) = desk.begin(connection, vec![store], Mode::Write, false).expect("está abierta");
    assert_eq!(desk.next_key(transaction, store), Ok(Some(1)));
    let repeated = desk.put(transaction, store, b"5", Vec::new(), entry(b"p"), false);
    assert_eq!(repeated, Err(Trouble::Repeated(b"i"[..].into())));
    assert_eq!(desk.put(transaction, store, b"1", Vec::new(), Vec::new(), true), Err(Trouble::Exists));
}

#[test]
fn cambios_de_version_deshechos() {
    let vault = Vault::in_memory();
    let client = Client::new(&vault, "a");
    client.open(1);
    client.save(b"k", b"v").expect("cabe");
    let (connection, store) = *client.own.borrow();
    client.desk.close(connection);
    client.desk.open(b"base", Some(2), false);
    let News::Opened { upgrade: Some(upgrade), plan, old: 1, .. } = client.next() else { panic!("cambia") };
    assert_eq!((plan.version, plan.stores.len()), (2, 1));
    client.desk.remove(upgrade, store, None).expect("se puede");
    let other = client.desk.create_store(upgrade, b"b", String::new(), false).expect("cabe");
    client.desk.put(upgrade, other, b"x", b"y".to_vec(), Vec::new(), true).expect("cabe");
    client.desk.abort(upgrade);
    client.open(1);
    assert_eq!(client.all(), "k=v");
    // Una que no llega a crearse no existe.
    client.desk.open(b"otra", None, false);
    let News::Opened { upgrade: Some(upgrade), .. } = client.next() else { panic!("es nueva") };
    assert_eq!(client.desk.list().len(), 1);
    client.desk.abort(upgrade);
    assert_eq!(client.desk.list().len(), 1);
}

#[test]
fn cada_transaccion_espera_su_turno() {
    let vault = Vault::in_memory();
    let (a, b) = (Client::new(&vault, "a"), Client::new(&vault, "a"));
    a.open(1);
    b.open(1);
    // Dos que leen van a la vez; la que escribe espera a las dos, y la siguiente que lee, a la que escribe.
    let (first, second) = (a.begin(Mode::Read), b.begin(Mode::Read));
    let (third, fourth) = (a.begin(Mode::Write), b.begin(Mode::Read));
    assert_eq!([first.1, second.1, third.1, fourth.1], [true, true, false, false]);
    assert_eq!(a.put(third.0, b"k", b"v"), Err(Trouble::Gone));
    a.desk.commit(first.0).expect("se guarda");
    assert!(a.is_quiet());
    b.desk.commit(second.0).expect("se guarda");
    assert!(matches!(a.next(), News::Ready { transaction } if transaction == third.0));
    a.put(third.0, b"k", b"v").expect("cabe");
    assert!(b.is_quiet());
    // Si quien la tenía se va, no bloquea a nadie, y lo que hizo no queda.
    drop(a);
    assert!(matches!(b.next(), News::Ready { transaction } if transaction == fourth.0));
    b.desk.commit(fourth.0).expect("se guarda");
    assert_eq!(b.all(), "");
}

#[test]
fn cambiar_la_version_espera_a_los_demas() {
    let vault = Vault::in_memory();
    let (a, b) = (Client::new(&vault, "a"), Client::new(&vault, "a"));
    a.open(1);
    b.desk.open(b"base", Some(2), false);
    let old = a.own.borrow().0;
    assert!(matches!(a.next(), News::VersionChange { connection, old: 1, new: Some(2) } if connection == old));
    assert!(b.is_quiet());
    a.desk.heard(old);
    assert!(matches!(b.next(), News::Blocked { old: 1, new: Some(2), .. }));
    // Las que se pidan mientras tanto van detrás.
    a.desk.open(b"base", None, true);
    // Cerrar espera a lo que esté en marcha.
    let (transaction, _) = a.begin(Mode::Write);
    a.desk.close(old);
    assert!(b.is_quiet());
    a.desk.commit(transaction).expect("se guarda");
    b.opened();
    assert!(matches!(b.next(), News::VersionChange { old: 2, new: None, .. }));
    drop(b);
    assert!(matches!(a.next(), News::Deleted { old: 2, .. }));
    assert!(a.desk.list().is_empty());
    // Una versión menor no se puede.
    a.open(3);
    a.desk.open(b"base", Some(2), false);
    assert!(matches!(a.next(), News::Failed { trouble: Trouble::Older(3), .. }));
}

#[test]
fn cortado_por_cualquier_parte() {
    let folder = Folder::new("cortes");
    {
        let vault = folder.vault();
        let client = Client::new(&vault, "a");
        client.open(1);
        for n in 1..=6u8 {
            let (transaction, _) = client.begin(Mode::Write);
            // En cada una cambian dos cosas: o están las dos o ninguna.
            client.put(transaction, b"a", &[b'0' + n]).expect("cabe");
            client.put(transaction, b"b", &[b'0' + n]).expect("cabe");
            client.desk.commit(transaction).expect("se guarda");
        }
    }
    let file = folder.files().remove(0);
    let whole = fs::read(&file).expect("se lee");
    let mut seen = Vec::new();
    for end in (0..whole.len()).rev() {
        // Además de cortarlo, se ensucia lo último que se escribió.
        for dirt in [0, 1] {
            let mut bytes = whole[..end].to_vec();
            if let Some(last) = bytes.last_mut() {
                *last ^= dirt;
            }
            fs::write(&file, bytes).expect("se escribe");
            let vault = folder.vault();
            let client = Client::new(&vault, "a");
            client.open(1);
            let all = client.all();
            let n = all.split(['=', ' ']).nth(1).unwrap_or("");
            assert_eq!(all, if n.is_empty() { String::new() } else { format!("a={n} b={n}") }, "{end}");
            // Y se puede seguir usando.
            client.save(b"c", b"x").expect("cabe");
            assert!(client.all().ends_with("c=x"));
            if !seen.contains(&all) {
                seen.push(all);
            }
        }
        // Si había que empezar de nuevo, el archivo es otro.
        for other in folder.files() {
            fs::remove_file(other).expect("se borra");
        }
    }
    assert_eq!(seen.len(), 7);
}

#[test]
fn basura_en_el_archivo() {
    let folder = Folder::new("basura");
    {
        let vault = folder.vault();
        let client = Client::new(&vault, "a");
        client.open(1);
        client.save(b"a", b"hola").expect("cabe");
        client.save(b"b", b"adios").expect("cabe");
    }
    let file = folder.files().remove(0);
    let whole = fs::read(&file).expect("se lee");
    for at in 0..whole.len() {
        for change in [0xFF, 0x01] {
            let mut bytes = whole.clone();
            bytes[at] ^= change;
            fs::write(&file, bytes).expect("se escribe");
            let vault = folder.vault();
            let client = Client::new(&vault, "a");
            client.desk.list();
            client.open(1);
            // No tiene que estar todo, pero nada puede ser mentira.
            let (transaction, _) = client.begin(Mode::Read);
            let range = Range::default();
            match client.desk.rows(transaction, &self::whole(client.own.borrow().1, &range)) {
                Ok(rows) => {
                    for row in rows {
                        let value = row.value.expect("se ha pedido");
                        assert!(matches!((&*row.key, &*value), (b"a", b"hola") | (b"b", b"adios")), "{at}");
                    }
                }
                Err(trouble) => assert!(matches!(trouble, Trouble::Disk(_)), "{trouble:?}"),
            }
            drop(client);
            drop(vault);
            for other in folder.files() {
                fs::remove_file(other).expect("se borra");
            }
        }
    }
}

#[test]
fn el_archivo_no_crece_sin_fin() {
    let folder = Folder::new("crecer");
    let vault = Vault::with_limits(&folder.0, Limits { all_stored: 64 << 20, ..LIMITS }).expect("se puede usar");
    let client = Client::new(&vault, "a");
    client.open(1);
    client.save(b"fijo", b"sigue").expect("cabe");
    for n in 0..60u8 {
        client.save(b"grande", &vec![n; 300 << 10]).expect("cabe");
        let size = fs::metadata(&folder.files()[0]).expect("existe").len();
        assert!(size < 1 << 20, "{size}");
    }
    // Vaciarla no engaña a las cuentas: lo que sigue en el disco se cuenta.
    client.save(b"grande", &vec![59; 300 << 10]).expect("cabe");
    let size = fs::metadata(&folder.files()[0]).expect("existe").len() as usize;
    assert!(client.desk.estimate().usage >= size / 2);
    let (transaction, _) = client.begin(Mode::Read);
    let range = Range::default();
    let rows = client.desk.rows(transaction, &whole(client.own.borrow().1, &range)).expect("se lee");
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1].value.as_deref(), Some(&vec![59; 300 << 10][..]));
}

#[test]
fn escribir_el_archivo_de_nuevo_con_otra_a_medias() {
    let folder = Folder::new("medias");
    let look = |client: &Client, store: u32| {
        let (transaction, _) =
            client.desk.begin(client.own.borrow().0, vec![store], Mode::Read, false).expect("abierta");
        let range = Range::default();
        let rows = client.desk.rows(transaction, &whole(store, &range)).expect("se lee");
        client.desk.abort(transaction);
        rows.iter().map(|row| (row.key.to_vec(), row.value.as_ref().expect("se ha pedido")[0])).collect::<Vec<_>>()
    };
    let other;
    {
        let vault = folder.vault();
        let client = Client::new(&vault, "a");
        client.open(1);
        client.desk.close(client.own.borrow().0);
        client.desk.open(b"base", Some(2), false);
        let News::Opened { connection, upgrade: Some(upgrade), .. } = client.next() else { panic!("cambia") };
        other = client.desk.create_store(upgrade, b"b", String::new(), false).expect("cabe");
        client.desk.put(upgrade, other, b"x", b"viejo".to_vec(), Vec::new(), true).expect("cabe");
        client.desk.commit(upgrade).expect("se guarda");
        client.own.borrow_mut().0 = connection;
        // Mientras una cambia un almacén, en el otro se escribe tanto que sobra casi todo el archivo.
        let (slow, is_ready) = client.desk.begin(connection, vec![other], Mode::Write, false).expect("abierta");
        assert!(is_ready);
        client.desk.put(slow, other, b"x", b"nuevo".to_vec(), Vec::new(), false).expect("cabe");
        client.desk.put(slow, other, b"y", b"nuevo".to_vec(), Vec::new(), false).expect("cabe");
        for n in 0..8 {
            client.save(b"grande", &vec![n; 100 << 10]).expect("cabe");
        }
        client.desk.abort(slow);
        assert_eq!(look(&client, other), [(b"x".to_vec(), b'v')]);
        // Al acabar esa ya se ha podido limpiar.
        assert!(fs::metadata(&folder.files()[0]).expect("existe").len() < 300 << 10);
        assert_eq!(look(&client, client.own.borrow().1), [(b"grande".to_vec(), 7)]);
    }
    let vault = folder.vault();
    let client = Client::new(&vault, "a");
    client.open(2);
    assert_eq!(look(&client, other), [(b"x".to_vec(), b'v')]);
}

#[test]
fn el_cupo_de_cada_uno_y_el_de_todos() {
    let folder = Folder::new("cupo");
    let vault = folder.vault();
    let half = vec![7; 600 << 10];
    let client = Client::new(&vault, "a");
    client.open(1);
    client.save(b"uno", &half).expect("cabe");
    assert_eq!(client.save(b"dos", &half), Err(Trouble::Full));
    // Lo que falla no gasta, y borrando se hace sitio.
    client.save(b"uno", b"").expect("cabe");
    client.save(b"dos", &half).expect("cabe");
    let (transaction, _) = client.begin(Mode::Write);
    // Ni poniendo y quitando se puede ocupar toda la memoria con una transacción.
    let mut is_full = false;
    for n in 0..100_000u32 {
        let key = [&n.to_be_bytes()[..], &[1; 200]].concat();
        let own = Range { lower: Some((key.clone(), false)), upper: Some((key.clone(), false)) };
        if client.put(transaction, &key, b"").is_err() {
            is_full = true;
            break;
        }
        client.desk.delete(transaction, client.own.borrow().1, &own).expect("se puede");
    }
    assert!(is_full);
    client.desk.abort(transaction);
    drop(client);
    // Entre todos caben tres. Para el cuarto se borra lo del que hace más que no se usa, salvo que haya pedido quedarse.
    for (n, name) in ["a", "b", "c", "d", "e"].iter().enumerate() {
        std::thread::sleep(std::time::Duration::from_millis(3));
        let client = Client::new(&vault, name);
        client.open(1);
        if n > 0 {
            client.save(b"uno", &vec![7; 900 << 10]).expect("cabe");
        } else {
            assert!(client.desk.persist());
        }
    }
    let left = |name| !Client::new(&vault, name).desk.list().is_empty();
    assert_eq!(["a", "b", "c", "d", "e"].map(left), [true, false, false, true, true]);
    // Muchas vacías tampoco caben.
    let client = Client::new(&vault, "f");
    let mut made = 0;
    loop {
        client.desk.open(format!("base {made}").as_bytes(), None, false);
        match client.next() {
            News::Opened { upgrade: Some(upgrade), .. } => client.desk.commit(upgrade).expect("se guarda"),
            News::Failed { trouble: Trouble::Full, .. } => break,
            other => panic!("{other:?}"),
        }
        made += 1;
    }
    assert!((20..=33).contains(&made), "{made}");
}

#[test]
fn borrarlo_todo() {
    let folder = Folder::new("borrar");
    let vault = folder.vault();
    let client = Client::new(&vault, "a");
    client.open(1);
    client.save(b"a", b"1").expect("cabe");
    let (transaction, _) = client.begin(Mode::Write);
    vault.clear();
    assert!(matches!(client.next(), News::Closed { .. }));
    assert_eq!(client.desk.commit(transaction), Err(Trouble::Gone));
    assert!(folder.files().is_empty());
    assert_eq!(client.desk.estimate().usage, 0);
    client.open(1);
    assert_eq!(client.all(), "");
}

#[test]
fn recorridos() {
    let vault = Vault::in_memory();
    let client = Client::new(&vault, "a");
    client.desk.open(b"base", Some(1), false);
    let News::Opened { upgrade: Some(transaction), .. } = client.next() else { panic!("es nueva") };
    let desk = &client.desk;
    let store = desk.create_store(transaction, b"a", String::new(), false).expect("cabe");
    let plan = IndexPlan { name: b"i"[..].into(), path: String::new(), is_unique: false, is_multiple: false };
    let index = desk.create_index(transaction, store, plan).expect("cabe");
    for (key, entry) in [(b"1", b"x"), (b"2", b"y"), (b"3", b"x"), (b"4", b"z"), (b"5", b"y")] {
        desk.put(transaction, store, key, Vec::new(), vec![(index, entry[..].into())], true).expect("cabe");
    }
    let walk = |index: u32, range: &Range, flags: (bool, bool), after: Option<(&[u8], &[u8])>| {
        let after = after.map(|(key, primary)| (key.to_vec(), primary.to_vec()));
        let walk = Walk { index, is_back: flags.0, is_unique: flags.1, after, ..whole(store, range) };
        let rows = desk.rows(transaction, &walk).expect("se lee");
        let show = |row: desk::Row| String::from_utf8([&row.key[..], &row.primary[..]].concat()).expect("son letras");
        rows.into_iter().map(show).collect::<Vec<_>>().join(" ")
    };
    let all = Range::default();
    let between = |low: &[u8], low_open, high: &[u8], high_open| Range {
        lower: Some((low.to_vec(), low_open)),
        upper: Some((high.to_vec(), high_open)),
    };
    assert_eq!(walk(0, &all, (false, false), None), "11 22 33 44 55");
    assert_eq!(walk(0, &all, (true, false), Some((b"4", b"4"))), "33 22 11");
    assert_eq!(walk(0, &between(b"2", true, b"4", false), (false, false), None), "33 44");
    assert_eq!(walk(index, &all, (false, false), None), "x1 x3 y2 y5 z4");
    assert_eq!(walk(index, &all, (true, false), None), "z4 y5 y2 x3 x1");
    assert_eq!(walk(index, &all, (false, true), None), "x1 y2 z4");
    assert_eq!(walk(index, &all, (true, true), None), "z4 y2 x1");
    assert_eq!(walk(index, &all, (false, false), Some((b"x", b"1"))), "x3 y2 y5 z4");
    assert_eq!(walk(index, &all, (true, false), Some((b"y", b"5"))), "y2 x3 x1");
    assert_eq!(walk(index, &all, (false, true), Some((b"x", b"1"))), "y2 z4");
    assert_eq!(walk(index, &all, (true, true), Some((b"y", b"2"))), "x1");
    assert_eq!(walk(index, &between(b"x", false, b"x", false), (true, false), None), "x3 x1");
    assert_eq!(walk(index, &between(b"x", true, b"z", true), (false, false), None), "y2 y5");
    assert_eq!(walk(index, &between(b"z", true, b"z", false), (false, false), None), "");
    assert_eq!(desk.count(transaction, store, index, &between(b"x", false, b"y", false)), Ok(4));
}
