//! Las hojas de estilos de un documento: los `<style>`, los `<link rel=stylesheet>`, lo que importen con `@import` y las que se hacen con
//! JavaScript. El documento y cada raíz de sombra son ámbitos distintos, cada uno con las suyas.

mod library;

use faro_base::hash::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use faro_css::{MediaList, ParseContext, RuleId, RuleSet, SheetSource, Stylesheet, UrlResolver, charset_label};
use faro_dom::{Document, Mutation, Name, NodeId, names};
use faro_html::encoding::Encoding;
use faro_style::StyleTree;
use faro_url::Url;

use crate::network::{Answer, Purpose};
use library::{Digest, Library};

/// Cuántas hojas pueden importarse unas a otras en cadena.
const MAX_IMPORT_DEPTH: usize = 32;

/// Lo que decía un elemento cuando se leyó.
#[derive(Clone, PartialEq, Eq)]
enum Origin {
    /// Un `<style>`, su texto.
    Text(Digest),
    /// Un `<link>`, la dirección.
    Address(String),
    /// Una hecha con `new CSSStyleSheet()`, nada.
    Script,
    /// Un `<style>` que ha salido de su sitio. Aunque vuelva, lo que le haya cambiado un guion se pierde.
    Gone,
}

/// Una hoja del documento.
struct Entry {
    /// El ámbito en el que está.
    root: NodeId,
    media: Option<MediaList>,
    origin: Origin,
    /// La comparten las que dicen lo mismo. Quien la cambie, que la copie antes: ver [`Sheets::sheet_mut`].
    sheet: Option<Rc<Stylesheet>>,
    /// Qué dice: dos con el mismo número dicen lo mismo.
    number: u64,
    /// Se está esperando su archivo o el de alguna que importa.
    waiting: usize,
    is_disabled: bool,
    /// Tenía el atributo `disabled`.
    had_disabled: bool,
    /// De un documento que no está en ninguna ventana: no pinta nada y solo se lee si alguien pregunta por ella.
    is_aside: bool,
    /// Cambia cada vez que se lee de nuevo: la de antes ya no es la de su elemento.
    serial: u32,
}

impl Entry {
    /// Una que aún no dice nada.
    fn new(root: NodeId, origin: Origin, serial: u32) -> Entry {
        Entry {
            root,
            media: None,
            origin,
            sheet: None,
            number: 0,
            waiting: 0,
            is_disabled: false,
            had_disabled: false,
            is_aside: false,
            serial,
        }
    }

    /// Su elemento no está en ningún sitio: solo sirve para nombrarla.
    fn is_constructed(&self) -> bool {
        self.origin == Origin::Script
    }
}

/// El documento o una raíz de sombra.
#[derive(Default)]
struct Scope {
    /// Los elementos que le dan hojas, por orden.
    own: Vec<NodeId>,
    /// Lo mismo con las adoptadas al final.
    order: Vec<NodeId>,
}

/// A quién hay que dar una hoja cuando llegue.
struct Pending {
    element: NodeId,
    origin: Origin,
    /// El camino de `@import` que lleva hasta ella, desde la hoja del elemento. Vacío si es la del propio `<link>`.
    path: Vec<RuleId>,
}

/// Lo que distingue a una lista de hojas de otra: qué dice cada una y con qué `media`.
type List = Vec<(u64, String)>;

/// Las reglas de una lista.
struct Prepared {
    /// Dónde estaban. Solo importa si las reglas [dependen de eso](RuleSet::depends_on_owner).
    owners: Vec<Option<usize>>,
    rules: Rc<RuleSet>,
}

/// Todas las hojas de un documento, en el orden en que aparecen.
#[derive(Default)]
pub(crate) struct Sheets {
    entries: HashMap<NodeId, Entry>,
    scopes: HashMap<NodeId, Scope>,
    library: Library,
    /// Las listas que usa alguien, ya preparadas: la misma vale para todas las raíces que la repiten.
    prepared: HashMap<List, Vec<Prepared>>,
    /// Las que cada ámbito ha adoptado.
    adopted: HashMap<NodeId, Vec<NodeId>>,
    pending: HashMap<u64, Pending>,
    /// Hay que volver a mirar el documento entero.
    is_stale: bool,
    /// Raíces de sombra que han entrado y no se han mirado.
    fresh: Vec<NodeId>,
    /// Elementos que dan una hoja, o la daban, a los que les ha pasado algo. Puede haber repetidos.
    suspects: Vec<NodeId>,
    /// Ámbitos que han adoptado otras.
    readopted: Vec<NodeId>,
    /// Ha salido del documento algo con una raíz de sombra dentro.
    has_departures: bool,
    /// Hojas que dicen otra cosa.
    touched: HashSet<NodeId>,
    /// Ámbitos cuyas hojas hay que volver a dar a quien calcula los estilos. Puede haber repetidos.
    changed: Vec<NodeId>,
    /// Hay que darlos todos.
    all_changed: bool,
    /// Ámbitos que ya no están.
    gone: Vec<NodeId>,
    /// Elementos a los que hay que avisar de que lo suyo ha llegado, o de que no ha podido ser.
    news: Vec<(NodeId, bool)>,
    last_serial: u32,
}

/// Completa las direcciones de una hoja con la suya.
pub(crate) fn resolver(base: &Url) -> UrlResolver {
    let base = base.clone();
    Arc::new(move |text: &str| base.join(text).ok().map(|url| url.href()))
}

pub(crate) fn context(base: &Url, quirks: bool) -> ParseContext {
    let mut cx = ParseContext::default();
    (cx.quirks, cx.resolver) = (quirks, Some(resolver(base)));
    cx
}

impl Sheets {
    /// Los elementos que dan hojas a un ámbito, por orden. Solo las que ya han llegado, y sin las adoptadas.
    pub fn owners(&self, root: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        let is_ready = |n: &NodeId| self.entries.get(n).is_some_and(|e| e.sheet.is_some());
        self.scopes.get(&root).into_iter().flat_map(|s| s.own.iter().copied()).filter(is_ready)
    }

    /// El número de la hoja de un elemento, o 0 si no da ninguna o no ha llegado.
    pub fn serial(&self, owner: NodeId) -> u32 {
        self.entries.get(&owner).filter(|e| e.sheet.is_some() && !e.is_aside).map_or(0, |e| e.serial)
    }

    /// Lo mismo, si su documento no está en ninguna ventana. La lee si no se había leído, o si ha cambiado.
    pub fn serial_aside(&mut self, document: &Document, owner: NodeId, base: &Url, quirks: bool) -> u32 {
        let text = is_style(document, owner).then(|| style_text(document, owner)).flatten();
        let Some(text) = text else {
            self.entries.remove(&owner);
            return 0;
        };
        let origin = Origin::Text(Digest::of(&text));
        if let Some(entry) = self.entries.get(&owner).filter(|e| e.is_aside && e.origin == origin) {
            return entry.serial;
        }
        let mut entry = Entry::new(document.root(), origin, self.next_serial());
        let (sheet, number) = self.library.read(&text, base, quirks);
        (entry.sheet, entry.number, entry.is_aside) = (Some(sheet), number, true);
        self.entries.insert(owner, entry);
        self.last_serial
    }

    fn next_serial(&mut self) -> u32 {
        self.last_serial += 1;
        self.last_serial
    }

    /// Hace una hoja que no está en el documento, o cambia todo lo que dice.
    pub fn construct(&mut self, owner: NodeId, css: &str, media: Option<MediaList>, base: &Url, quirks: bool) {
        let (sheet, number) = self.library.read(css, base, quirks);
        let new = Entry { media, ..Entry::new(owner, Origin::Script, self.next_serial()) };
        let entry = self.entries.entry(owner).or_insert(new);
        (entry.sheet, entry.number) = (Some(sheet), number);
        self.touched.insert(owner);
    }

    /// Dice qué hojas construidas usa un ámbito, además de las de sus elementos.
    pub fn adopt(&mut self, root: NodeId, owners: Vec<NodeId>) {
        self.adopted.insert(root, owners);
        self.readopted.push(root);
    }

    /// Un elemento tiene ya todo lo que pedía, o no lo va a tener.
    pub fn announce(&mut self, owner: NodeId, is_ok: bool) {
        self.news.push((owner, is_ok));
    }

    /// A quién hay que avisar con `load`, o con `error`.
    pub fn take_news(&mut self) -> Vec<(NodeId, bool)> {
        std::mem::take(&mut self.news)
    }

    /// Esos mismos elementos.
    pub fn noticed(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.news.iter().map(|(owner, _)| *owner)
    }

    /// Hay alguien a quien avisar.
    pub fn has_news(&self) -> bool {
        !self.news.is_empty()
    }

    /// Avisa al elemento si ya no espera nada.
    fn settle(&mut self, owner: NodeId) {
        if let Some(entry) = self.entries.get(&owner).filter(|e| e.waiting == 0) {
            self.news.push((owner, entry.sheet.is_some()));
        }
    }

    /// La hoja de un elemento, o la que importa por ese camino de `@import`.
    pub fn sheet(&self, owner: NodeId, path: &[RuleId]) -> Option<&Stylesheet> {
        let top = self.entries.get(&owner)?.sheet.as_deref()?;
        path.iter().try_fold(top, |sheet, id| match sheet.rule(*id) {
            faro_css::Rule::Import(rule) => rule.sheet.as_deref(),
            _ => None,
        })
    }

    /// La misma, para cambiarla. Las demás que decían lo mismo no se enteran.
    pub fn sheet_mut(&mut self, owner: NodeId, path: &[RuleId]) -> Option<&mut Stylesheet> {
        let entry = self.entries.get_mut(&owner)?;
        let sheet = Rc::make_mut(entry.sheet.as_mut()?);
        entry.number = self.library.fresh();
        self.touched.insert(owner);
        descend(sheet, path)
    }

    /// Activa o desactiva una hoja.
    pub fn set_disabled(&mut self, owner: NodeId, is_disabled: bool) {
        if let Some(entry) = self.entries.get_mut(&owner) {
            entry.is_disabled = is_disabled;
            self.touched.insert(owner);
        }
    }

    /// Si está desactivada.
    pub fn is_disabled(&self, owner: NodeId) -> bool {
        self.entries.get(&owner).is_some_and(|e| e.is_disabled)
    }

    /// Apunta qué hojas pueden haber cambiado con unos cambios del documento.
    pub fn note(&mut self, document: &Document, mutations: &[Mutation]) {
        for mutation in mutations {
            let suspect = match mutation {
                Mutation::Children { parent, added, removed, .. } => {
                    for node in added.iter().flat_map(|top| document.inclusive_descendants(*top)) {
                        self.suspects.extend(Some(node).filter(|node| is_sheet(document, *node)));
                        self.fresh.extend(document.shadow_root(node).filter(|root| !self.scopes.contains_key(root)));
                    }
                    for node in removed.iter().flat_map(|top| document.inclusive_descendants(*top)) {
                        if let Some(entry) = self.entries.get_mut(&node) {
                            if matches!(entry.origin, Origin::Text(_)) {
                                entry.origin = Origin::Gone;
                            }
                            self.suspects.push(node);
                        }
                        self.has_departures |= document.shadow_root(node).is_some();
                    }
                    Some(*parent)
                }
                Mutation::Attribute { element, .. } => Some(*element),
                Mutation::Text { node, .. } => document.parent(*node),
                Mutation::Shadow { host } => {
                    let new = document.shadow_root(*host).filter(|root| !self.scopes.contains_key(root));
                    self.fresh.extend(new);
                    None
                }
            };
            self.suspects.extend(suspect.filter(|node| is_sheet(document, *node)));
        }
    }

    /// Olvida las hojas construidas que ya no tiene nadie. Las de los elementos se van al quitarlos.
    pub fn forget_freed(&mut self, is_alive: impl Fn(&NodeId) -> bool) {
        self.entries.retain(|node, entry| !(entry.is_constructed() || entry.is_aside) || is_alive(node));
        self.adopted.retain(|root, _| is_alive(root));
    }

    /// Obliga a mirar el documento entero.
    pub fn invalidate(&mut self) {
        self.is_stale = true;
    }

    /// Obliga a volver a calcular qué reglas valen: ha cambiado la ventana.
    pub fn reapply(&mut self) {
        self.all_changed = true;
    }

    /// Hay hojas que mirar o que dar a quien calcula los estilos.
    pub fn is_due(&self) -> bool {
        let is_noted = self.is_stale || self.has_departures || self.all_changed || !self.touched.is_empty();
        is_noted
            || [&self.fresh, &self.suspects, &self.readopted, &self.changed, &self.gone]
                .iter()
                .any(|list| !list.is_empty())
    }

    /// Falta alguna hoja sin la que la página se vería mal.
    pub fn is_blocking(&self) -> bool {
        self.entries.values().any(|entry| entry.waiting > 0)
    }

    /// Se pone al día con el documento. `start` hace una petición y devuelve su número.
    pub fn sync(&mut self, document: &Document, base: &Url, quirks: bool, start: &mut dyn FnMut(Url, Purpose) -> u64) {
        let is_whole = std::mem::take(&mut self.is_stale);
        let mut roots = std::mem::take(&mut self.fresh);
        let mut suspects = std::mem::take(&mut self.suspects);
        let mut mixed = std::mem::take(&mut self.readopted);
        let has_departures = std::mem::take(&mut self.has_departures);
        if !is_whole && !has_departures && roots.is_empty() && suspects.is_empty() && mixed.is_empty() {
            return;
        }
        if is_whole {
            (roots, suspects) = (vec![document.root()], Vec::new());
        }
        // Los elementos que ya no están en su ámbito. Pueden haberse ido a otro.
        let mut left: Vec<(NodeId, NodeId)> = Vec::new();
        if is_whole || has_departures {
            self.scopes.retain(|root, scope| {
                let stays = document.is_in_page(*root);
                if !stays {
                    left.extend(scope.own.iter().map(|owner| (*owner, *root)));
                    self.gone.push(*root);
                }
                stays
            });
        }
        // Se quitan todos de donde estaban antes de buscarles sitio: el de uno puede depender de otro que también se ha movido.
        let mut once = HashSet::default();
        suspects.retain(|owner| once.insert(*owner));
        for owner in &suspects {
            let Some(entry) = self.entries.get_mut(owner) else { continue };
            if entry.is_constructed() {
                // No está en ningún sitio, y lo único que dice su elemento es cuándo vale.
                entry.media = media_of(document, *owner);
                self.touched.insert(*owner);
                continue;
            }
            let root = entry.root;
            left.push((*owner, root));
            if let Some(scope) = self.scopes.get_mut(&root) {
                scope.own.retain(|known| known != owner);
                mixed.push(root);
            }
        }
        let mut seen: HashSet<NodeId> = HashSet::default();
        let mut at = 0;
        while let Some(root) = roots.get(at).copied() {
            at += 1;
            if !document.is_in_page(root) || !seen.insert(root) {
                continue;
            }
            let mut own = Vec::new();
            for node in document.inclusive_descendants(root) {
                let inner = document.shadow_root(node);
                roots.extend(inner.filter(|inner| is_whole || !self.scopes.contains_key(inner)));
                if self.look_at(document, root, node, base, quirks, start) {
                    own.push(node);
                }
            }
            let before = std::mem::replace(&mut self.scopes.entry(root).or_default().own, own);
            left.extend(before.into_iter().map(|owner| (owner, root)));
            mixed.push(root);
        }
        for owner in suspects.into_iter().filter(|owner| document.is_in_page(*owner)) {
            let root = document.tree_root(owner);
            if !seen.contains(&root) && self.look_at(document, root, owner, base, quirks, start) {
                self.insert(document, root, owner);
                mixed.push(root);
                // Aunque diga lo mismo, las reglas pueden depender de dónde está.
                self.changed.push(root);
            }
        }
        for (owner, root) in left {
            let stays = |scope: &Scope| scope.own.contains(&owner);
            let is_gone = |entry: &Entry| entry.root == root && !entry.is_aside;
            if self.entries.get(&owner).is_some_and(is_gone) && !self.scopes.get(&root).is_some_and(stays) {
                self.entries.remove(&owner);
            }
        }
        let mut once = HashSet::default();
        mixed.into_iter().filter(|root| once.insert(*root)).for_each(|root| self.put_in_order(root));
        #[cfg(debug_assertions)]
        self.check(document, base);
    }

    /// En las pruebas, mirar solo lo nuevo tiene que dar lo mismo que mirarlo todo.
    #[cfg(debug_assertions)]
    fn check(&self, document: &Document, base: &Url) {
        let (mut roots, mut at) = (vec![document.root()], 0);
        while let Some(root) = roots.get(at).copied() {
            at += 1;
            let mut own = Vec::new();
            for node in document.inclusive_descendants(root) {
                roots.extend(document.shadow_root(node));
                own.extend(origin_of(document, node, base).map(|_| node));
            }
            let known = self.scopes.get(&root).map(|scope| &scope.own);
            assert_eq!(known, Some(&own), "las hojas de {root:?} no son las que se sabían");
            assert!(own.iter().all(|owner| self.entries.get(owner).is_some_and(|entry| entry.root == root)));
        }
        assert_eq!(self.scopes.len(), roots.len(), "sobran ámbitos");
    }

    /// Apunta un elemento entre los que dan hojas a un ámbito, en su sitio.
    fn insert(&mut self, document: &Document, root: NodeId, owner: NodeId) {
        let Some(scope) = self.scopes.get_mut(&root) else { return };
        let mut before = std::iter::successors(document.preceding(owner, root), |node| document.preceding(*node, root))
            .filter(|node| is_sheet(document, *node));
        let place = before.find_map(|node| scope.own.iter().rposition(|known| *known == node));
        scope.own.insert(place.map_or(0, |place| place + 1), owner);
    }

    /// Mira lo que dice un elemento de un ámbito, y lee su hoja si es nueva. Devuelve si da alguna.
    fn look_at(
        &mut self,
        document: &Document,
        root: NodeId,
        node: NodeId,
        base: &Url,
        quirks: bool,
        start: &mut dyn FnMut(Url, Purpose) -> u64,
    ) -> bool {
        let Some((origin, text)) = origin_of(document, node, base) else { return false };
        let media = media_of(document, node);
        let has_disabled = document.is_html(node, &names::LINK) && document.attr(node, &names::DISABLED).is_some();
        if let Some(entry) = self.entries.get_mut(&node).filter(|e| e.origin == origin && !e.is_aside) {
            entry.root = root;
            if entry.media != media {
                entry.media = media;
                self.changed.push(root);
            }
            if entry.had_disabled != has_disabled {
                (entry.had_disabled, entry.is_disabled) = (has_disabled, has_disabled);
                self.changed.push(root);
            }
            return true;
        }
        self.changed.push(root);
        let mut entry = Entry { media, ..Entry::new(root, origin.clone(), self.next_serial()) };
        (entry.had_disabled, entry.is_disabled) = (has_disabled, has_disabled);
        match (&origin, text) {
            (Origin::Address(address), _) => {
                if let Ok(url) = Url::parse(address) {
                    let id = start(url, Purpose::Style);
                    self.pending.insert(id, Pending { element: node, origin, path: Vec::new() });
                    entry.waiting = 1;
                }
                self.entries.insert(node, entry);
            }
            (_, text) => {
                let (sheet, number) = self.library.read(&text.unwrap_or_default(), base, quirks);
                (entry.sheet, entry.number) = (Some(sheet), number);
                self.entries.insert(node, entry);
                self.request_imports(node, &[], start);
            }
        }
        self.settle(node);
        true
    }

    /// Junta las hojas de los elementos de un ámbito con las que ha adoptado.
    fn put_in_order(&mut self, root: NodeId) {
        let Some(scope) = self.scopes.get_mut(&root) else { return };
        let mut order = scope.own.clone();
        if let Some(owners) = self.adopted.get(&root) {
            // Si se adopta dos veces, vale la última.
            let is_last = |(i, n): &(usize, &NodeId)| !owners[i + 1..].contains(n) && self.entries.contains_key(n);
            order.extend(owners.iter().enumerate().filter(is_last).map(|(_, n)| *n));
        }
        if scope.order != order {
            scope.order = order;
            self.changed.push(root);
        }
    }

    /// Entrega una hoja que ha llegado, o `None` si no ha podido ser. Devuelve si el número era de una de estas peticiones.
    pub fn receive(
        &mut self,
        id: u64,
        answer: Option<&Answer>,
        quirks: bool,
        start: &mut dyn FnMut(Url, Purpose) -> u64,
    ) -> bool {
        let Some(pending) = self.pending.remove(&id) else { return false };
        let Some(entry) = self.entries.get_mut(&pending.element).filter(|e| e.origin == pending.origin) else {
            return true;
        };
        entry.waiting -= 1;
        // Una hoja que ha hecho la propia página lo es diga lo que diga.
        let is_css = |a: &Answer| a.url.scheme() == "blob" || a.mime.as_deref().is_none_or(|m| m == "text/css");
        let answer = answer.filter(|a| a.is_ok() && (quirks || is_css(a)));
        let Some(answer) = answer else {
            self.settle(pending.element);
            return true;
        };
        let text = decode(answer);
        if pending.path.is_empty() {
            let (sheet, number) = self.library.read(&text, &answer.url, quirks);
            (entry.sheet, entry.number) = (Some(sheet), number);
        } else {
            let Some(top) = entry.sheet.as_mut() else { return true };
            // Si la regla que la pedía ya no está, no hay dónde ponerla.
            entry.number = self.library.import(top, entry.number, &pending.path, &text, &answer.url, quirks);
        }
        self.touched.insert(pending.element);
        self.request_imports(pending.element, &pending.path, start);
        self.settle(pending.element);
        true
    }

    /// Pide lo que importa la hoja que está al final de `path`.
    fn request_imports(&mut self, element: NodeId, path: &[RuleId], start: &mut dyn FnMut(Url, Purpose) -> u64) {
        let Some(sheet) = self.sheet(element, path).filter(|_| path.len() < MAX_IMPORT_DEPTH) else { return };
        let imports: Vec<(RuleId, String)> =
            sheet.imports().map(|(id, rule)| (id, rule.url.as_str().to_owned())).collect();
        let Some(entry) = self.entries.get_mut(&element) else { return };
        for (rule, url) in imports {
            let Ok(url) = Url::parse(&url) else { continue };
            let mut path = path.to_vec();
            path.push(rule);
            let id = start(url, Purpose::Style);
            self.pending.insert(id, Pending { element, origin: entry.origin.clone(), path });
            entry.waiting += 1;
        }
    }

    /// Da las hojas a quien calcula los estilos, si han cambiado. Devuelve si alguien tiene ahora otras reglas.
    pub fn apply(&mut self, document: &Document, styles: &mut StyleTree) -> bool {
        let is_whole = std::mem::take(&mut self.all_changed);
        let (touched, gone) = (std::mem::take(&mut self.touched), std::mem::take(&mut self.gone));
        let mut changed = std::mem::take(&mut self.changed);
        if is_whole {
            // Las que dependen de la ventana pueden decir otra cosa.
            self.prepared.values_mut().for_each(|lists| lists.retain(|list| list.rules.is_current(styles.device())));
        }
        if is_whole || !touched.is_empty() {
            let uses = |scope: &Scope| is_whole || scope.order.iter().any(|owner| touched.contains(owner));
            changed.extend(self.scopes.iter().filter(|(_, scope)| uses(scope)).map(|(root, _)| *root));
        }
        let mut is_other = false;
        for root in gone.into_iter().filter(|root| !self.scopes.contains_key(root)) {
            is_other |= styles.set_rules(document, root, None);
        }
        // Siempre en el mismo orden, que entre las que dicen algo de toda la página decide cuál manda.
        changed.sort_unstable_by_key(|root| root.index());
        changed.dedup();
        for root in &changed {
            let rules = self.prepare(document, *root, styles);
            is_other |= styles.set_rules(document, *root, rules);
        }
        if is_other || is_whole {
            self.prepared.retain(|_, lists| {
                lists.retain(|list| Rc::strong_count(&list.rules) > 1);
                !lists.is_empty()
            });
        }
        is_other
    }

    /// Las reglas de un ámbito. `None` si no tiene hojas.
    fn prepare(&mut self, document: &Document, root: NodeId, styles: &StyleTree) -> Option<Rc<RuleSet>> {
        let order = &self.scopes.get(&root)?.order;
        let source = |node: &NodeId| {
            let entry = self.entries.get(node).filter(|e| !e.is_disabled)?;
            let owner = document.parent_element(*node).map(NodeId::index);
            let source = SheetSource { sheet: entry.sheet.as_ref()?, media: entry.media.as_ref(), owner };
            Some((source, (entry.number, entry.media.as_ref().map_or(String::new(), MediaList::to_string))))
        };
        let (sources, list): (Vec<SheetSource<'_>>, List) = order.iter().filter_map(source).unzip();
        if list.is_empty() && root != document.root() {
            return None;
        }
        let owners = || sources.iter().map(|source| source.owner);
        let known = self.prepared.entry(list).or_default();
        let fits = |known: &&Prepared| !known.rules.depends_on_owner() || known.owners.iter().copied().eq(owners());
        if let Some(known) = known.iter().find(fits) {
            return Some(known.rules.clone());
        }
        let rules = Rc::new(styles.prepare(&sources));
        known.push(Prepared { owners: owners().collect(), rules: rules.clone() });
        Some(rules)
    }
}

/// Baja desde una hoja por sus `@import`.
fn descend<'s>(top: &'s mut Stylesheet, path: &[RuleId]) -> Option<&'s mut Stylesheet> {
    path.iter().try_fold(top, |sheet, rule| sheet.imported_mut(*rule))
}

/// Un elemento de los que pueden dar una hoja.
fn is_sheet(document: &Document, node: NodeId) -> bool {
    is_style(document, node) || document.is_html(node, &names::LINK)
}

/// El atributo `media` de un elemento, si dice algo.
pub(crate) fn media_of(document: &Document, node: NodeId) -> Option<MediaList> {
    document.attr(node, &names::MEDIA).filter(|m| !m.trim().is_empty()).map(MediaList::parse)
}

/// Un `<style>`, de HTML o de SVG.
fn is_style(document: &Document, node: NodeId) -> bool {
    document.is_html(node, &names::STYLE) || document.element(node).is_some_and(|e| e.is_svg(&names::STYLE))
}

/// Si el atributo `type` de un elemento deja que dé una hoja.
fn is_css(document: &Document, node: NodeId) -> bool {
    let kind = document.attr(node, &names::TYPE).unwrap_or_default().trim();
    kind.is_empty() || kind.eq_ignore_ascii_case("text/css")
}

/// Lo que dice un `<style>`, si es de CSS.
fn style_text(document: &Document, node: NodeId) -> Option<String> {
    is_css(document, node).then(|| document.text_content(node).unwrap_or_default())
}

/// De dónde sale la hoja de un elemento, y su texto si lo lleva dentro. `None` si no da ninguna.
fn origin_of(document: &Document, node: NodeId, base: &Url) -> Option<(Origin, Option<String>)> {
    let attr = |name: Name| document.attr(node, &name);
    if is_style(document, node) {
        let text = style_text(document, node)?;
        return Some((Origin::Text(Digest::of(&text)), Some(text)));
    }
    if !document.is_html(node, &names::LINK) {
        return None;
    }
    let mut kinds = attr(names::REL)?.split_ascii_whitespace();
    let is_sheet = kinds.clone().any(|k| k.eq_ignore_ascii_case("stylesheet"));
    // Una alternativa solo se usa si alguien la elige, y no hay dónde.
    let is_alternate = kinds.any(|k| k.eq_ignore_ascii_case("alternate"));
    let href = attr(names::HREF).map(str::trim).filter(|h| !h.is_empty() && is_sheet && !is_alternate)?;
    let address = base.join(href).ok().filter(|_| is_css(document, node))?;
    Some((Origin::Address(address.href()), None))
}

/// Lo mismo, con la codificación que diga quien lo pide si no la dice nadie más.
pub(crate) fn decode_as(answer: &Answer, label: Option<&str>) -> String {
    if Encoding::for_bom(&answer.body).is_some() || answer.charset.is_some() {
        return decode(answer);
    }
    label.and_then(Encoding::for_label).unwrap_or(Encoding::Utf8).decode(&answer.body)
}

/// De bytes a texto: manda la marca de orden, luego el servidor, luego `@charset`, y si nadie dice nada, UTF-8.
pub(crate) fn decode(answer: &Answer) -> String {
    if let Some((encoding, length)) = Encoding::for_bom(&answer.body) {
        return encoding.decode(&answer.body[length..]);
    }
    let label = answer.charset.as_deref().or_else(|| charset_label(&answer.body));
    label.and_then(Encoding::for_label).unwrap_or(Encoding::Utf8).decode(&answer.body)
}

#[cfg(test)]
mod tests {
    use faro_base::Size;
    use faro_css::Device;
    use faro_dom::{Recording, ShadowInit};

    use super::*;

    /// Mete un componente con la hoja escrita dentro.
    fn component(document: &mut Document, css: &str) -> NodeId {
        let host = document.create_element("div");
        let shadow = document.attach_shadow(host, ShadowInit::default()).unwrap();
        let style = document.create_element("style");
        let text = document.create_text(css);
        document.append_child(style, text).unwrap();
        document.append_child(shadow, style).unwrap();
        host
    }

    /// Mil componentes que dicen lo mismo leen y preparan una hoja, y cuando se van no queda nada de ella.
    #[test]
    fn lo_escrito_igual_se_lee_y_se_prepara_una_vez() {
        let base = Url::parse("https://ejemplo.test/").unwrap();
        let (mut document, mut sheets) = (Document::new(), Sheets::default());
        let mut styles = StyleTree::new(Device::new(Size::new(800.0, 600.0)), false, None);
        document.set_recording(Recording::Changes);
        let top = document.create_element("html");
        document.append_child(document.root(), top).unwrap();
        sheets.invalidate();
        let mut step = |document: &mut Document, sheets: &mut Sheets| {
            let changes = document.take_mutations();
            sheets.note(document, &changes);
            sheets.sync(document, &base, false, &mut |_, _| unreachable!("no hay nada que pedir"));
            sheets.apply(document, &mut styles);
        };
        let mut hosts = Vec::new();
        for i in 0..50 {
            let host = component(&mut document, if i % 2 == 0 { "p { color: red }" } else { "p { color: blue }" });
            document.append_child(top, host).unwrap();
            hosts.push(host);
        }
        step(&mut document, &mut sheets);
        let distinct = |sheets: &Sheets| {
            let of = sheets.entries.values().filter_map(|entry| entry.sheet.as_ref()).map(Rc::as_ptr);
            of.collect::<std::collections::BTreeSet<_>>().len()
        };
        assert_eq!((sheets.entries.len(), distinct(&sheets), sheets.prepared.len()), (50, 2, 2));

        // Cambiar la de uno no cambia la de los demás.
        let shadow = document.shadow_root(hosts[0]).unwrap();
        let style = document.first_element_child(shadow).unwrap();
        sheets.sheet_mut(style, &[]).unwrap();
        step(&mut document, &mut sheets);
        assert_eq!((distinct(&sheets), sheets.prepared.len()), (3, 3));

        let kept: Vec<_> =
            sheets.entries.values().filter_map(|entry| entry.sheet.as_ref().map(Rc::downgrade)).collect();
        for host in hosts {
            document.detach(host);
        }
        step(&mut document, &mut sheets);
        sheets.forget_freed(|_| false);
        step(&mut document, &mut sheets);
        assert!(sheets.entries.is_empty() && sheets.prepared.is_empty());
        assert!(kept.iter().all(|sheet| sheet.upgrade().is_none()));
    }
}
