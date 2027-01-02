//! Las hojas de estilos de un documento: los `<style>`, los `<link rel=stylesheet>`, lo que importen con `@import` y las que se hacen con
//! JavaScript. El documento y cada raíz de sombra son ámbitos distintos, cada uno con las suyas.

use faro_base::hash::{HashMap, HashSet};
use std::sync::Arc;

use faro_css::{MediaList, ParseContext, RuleId, SheetSource, Stylesheet, UrlResolver, charset_label};
use faro_dom::{Document, Mutation, Name, NodeId, names};
use faro_html::encoding::Encoding;
use faro_style::StyleTree;
use faro_url::Url;

use crate::network::{Answer, Purpose};

/// Cuántas hojas pueden importarse unas a otras en cadena.
const MAX_IMPORT_DEPTH: usize = 32;

/// Una hoja del documento.
struct Entry {
    media: Option<MediaList>,
    /// Lo que decía el elemento cuando se leyó: el texto de un `<style>` o la dirección de un `<link>`.
    origin: String,
    sheet: Option<Stylesheet>,
    /// Se está esperando su archivo o el de alguna que importa.
    waiting: usize,
    is_disabled: bool,
    /// Hecha con `new CSSStyleSheet()`. Su elemento no está en ningún sitio: solo sirve para nombrarla.
    is_constructed: bool,
    /// De un documento que no está en ninguna ventana: no pinta nada y solo se lee si alguien pregunta por ella.
    is_aside: bool,
    /// Cambia cada vez que se lee de nuevo: la de antes ya no es la de su elemento.
    serial: u32,
}

/// El documento o una raíz de sombra.
struct Scope {
    root: NodeId,
    /// Sus hojas por orden, con las adoptadas al final.
    order: Vec<NodeId>,
}

/// A quién hay que dar una hoja cuando llegue.
struct Pending {
    element: NodeId,
    origin: String,
    /// El camino de `@import` que lleva hasta ella, desde la hoja del elemento. Vacío si es la del propio `<link>`.
    path: Vec<RuleId>,
}

/// Todas las hojas de un documento, en el orden en que aparecen.
#[derive(Default)]
pub(crate) struct Sheets {
    entries: HashMap<NodeId, Entry>,
    scopes: Vec<Scope>,
    /// Las que cada ámbito ha adoptado.
    adopted: HashMap<NodeId, Vec<NodeId>>,
    pending: HashMap<u64, Pending>,
    /// Hay que volver a mirar qué elementos hay.
    is_stale: bool,
    /// Ámbitos cuyas hojas hay que volver a dar a quien calcula los estilos.
    changed: HashSet<NodeId>,
    /// Hay que darlos todos.
    all_changed: bool,
    /// Los que ya los tiene quien calcula los estilos.
    given: HashSet<NodeId>,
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
        let scope = self.scopes.iter().find(|s| s.root == root);
        let is_ready = |n: &NodeId| self.entries.get(n).is_some_and(|e| e.sheet.is_some() && !e.is_constructed);
        scope.into_iter().flat_map(|s| s.order.iter().copied()).filter(is_ready)
    }

    /// El número de la hoja de un elemento, o 0 si no da ninguna o no ha llegado.
    pub fn serial(&self, owner: NodeId) -> u32 {
        self.entries.get(&owner).filter(|e| e.sheet.is_some() && !e.is_aside).map_or(0, |e| e.serial)
    }

    /// Lo mismo, si su documento no está en ninguna ventana. La lee si no se había leído, o si ha cambiado.
    pub fn serial_aside(&mut self, document: &Document, owner: NodeId, base: &Url, quirks: bool) -> u32 {
        let origin = is_style(document, owner).then(|| origin_of(document, owner, base)).flatten();
        let Some(origin) = origin else {
            self.entries.remove(&owner);
            return 0;
        };
        if let Some(entry) = self.entries.get(&owner).filter(|e| e.is_aside && e.origin == origin) {
            return entry.serial;
        }
        self.last_serial += 1;
        let entry = Entry {
            sheet: Some(Stylesheet::parse(&origin, &context(base, quirks))),
            origin,
            media: None,
            waiting: 0,
            is_disabled: false,
            is_constructed: false,
            is_aside: true,
            serial: self.last_serial,
        };
        self.entries.insert(owner, entry);
        self.last_serial
    }

    fn next_serial(&mut self) -> u32 {
        self.last_serial += 1;
        self.last_serial
    }

    /// Hace una hoja que no está en el documento, o cambia todo lo que dice.
    pub fn construct(&mut self, owner: NodeId, css: &str, media: Option<MediaList>, cx: &ParseContext) {
        let sheet = Some(Stylesheet::parse(css, cx));
        let new = Entry {
            media,
            origin: String::new(),
            sheet: None,
            waiting: 0,
            is_disabled: false,
            is_constructed: true,
            is_aside: false,
            serial: self.next_serial(),
        };
        self.entries.entry(owner).or_insert(new).sheet = sheet;
        self.touch(owner);
    }

    /// Dice qué hojas construidas usa un ámbito, además de las de sus elementos.
    pub fn adopt(&mut self, root: NodeId, owners: Vec<NodeId>) {
        self.adopted.insert(root, owners);
        self.is_stale = true;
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

    /// Ha cambiado la hoja de un elemento: hay que volver a dar los ámbitos que la usan.
    fn touch(&mut self, owner: NodeId) {
        self.changed.extend(self.scopes.iter().filter(|s| s.order.contains(&owner)).map(|s| s.root));
    }

    /// La hoja de un elemento, o la que importa por ese camino de `@import`.
    pub fn sheet(&self, owner: NodeId, path: &[RuleId]) -> Option<&Stylesheet> {
        let top = self.entries.get(&owner)?.sheet.as_ref()?;
        path.iter().try_fold(top, |sheet, id| match sheet.rule(*id) {
            faro_css::Rule::Import(rule) => rule.sheet.as_deref(),
            _ => None,
        })
    }

    /// La misma, para cambiarla.
    pub fn sheet_mut(&mut self, owner: NodeId, path: &[RuleId]) -> Option<&mut Stylesheet> {
        self.touch(owner);
        descend(self.entries.get_mut(&owner)?.sheet.as_mut()?, path)
    }

    /// Activa o desactiva una hoja.
    pub fn set_disabled(&mut self, owner: NodeId, is_disabled: bool) {
        if let Some(entry) = self.entries.get_mut(&owner) {
            entry.is_disabled = is_disabled;
            self.touch(owner);
        }
    }

    /// Si está desactivada.
    pub fn is_disabled(&self, owner: NodeId) -> bool {
        self.entries.get(&owner).is_some_and(|e| e.is_disabled)
    }

    /// Mira si unos cambios del documento pueden tocar alguna hoja.
    pub fn note(&mut self, document: &Document, mutations: &[Mutation]) {
        let is_sheet = |n: NodeId| is_style(document, n) || document.is_html(n, &names::LINK);
        let matters = |n: NodeId| is_sheet(n) || document.shadow_root(n).is_some();
        self.is_stale = self.is_stale
            || mutations.iter().any(|mutation| match mutation {
                Mutation::Children { parent, added, removed, .. } => {
                    is_sheet(*parent)
                        || added.iter().chain(removed).any(|n| document.inclusive_descendants(*n).any(matters))
                }
                Mutation::Attribute { element, .. } => is_sheet(*element),
                Mutation::Text { node, .. } => document.parent(*node).is_some_and(is_sheet),
                Mutation::Shadow { .. } => true,
            });
    }

    /// Olvida las hojas construidas que ya no tiene nadie. Las de los elementos se van al quitarlos.
    pub fn forget_freed(&mut self, is_alive: impl Fn(&NodeId) -> bool) {
        self.entries.retain(|node, entry| !(entry.is_constructed || entry.is_aside) || is_alive(node));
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

    /// Falta alguna hoja sin la que la página se vería mal.
    pub fn is_blocking(&self) -> bool {
        self.entries.values().any(|entry| entry.waiting > 0)
    }

    /// Se pone al día con el documento. `start` hace una petición y devuelve su número.
    pub fn sync(&mut self, document: &Document, base: &Url, quirks: bool, start: &mut dyn FnMut(Url, Purpose) -> u64) {
        if !std::mem::take(&mut self.is_stale) {
            return;
        }
        let mut roots = vec![document.root()];
        let mut found: Vec<(NodeId, NodeId, String)> = Vec::new();
        let mut at = 0;
        while let Some(root) = roots.get(at).copied() {
            for node in document.inclusive_descendants(root) {
                roots.extend(document.shadow_root(node));
                found.extend(origin_of(document, node, base).map(|origin| (root, node, origin)));
            }
            at += 1;
        }
        let present: HashSet<NodeId> = found.iter().map(|(_, node, _)| *node).collect();
        self.entries.retain(|node, e| {
            if e.is_constructed || e.is_aside { document.is_alive(*node) } else { present.contains(node) }
        });
        self.adopted.retain(|root, _| document.is_alive(*root));
        for (root, node, origin) in &found {
            let attr = |name: Name| document.attr(*node, &name);
            let media = attr(names::MEDIA).filter(|m| !m.trim().is_empty()).map(MediaList::parse);
            let is_disabled = document.is_html(*node, &names::LINK) && attr(names::DISABLED).is_some();
            if let Some(entry) = self.entries.get_mut(node).filter(|e| e.origin == *origin && !e.is_aside) {
                if entry.media != media || entry.is_disabled != is_disabled {
                    self.changed.insert(*root);
                }
                (entry.media, entry.is_disabled) = (media, is_disabled);
                continue;
            }
            self.changed.insert(*root);
            let mut entry = Entry {
                media,
                origin: origin.clone(),
                sheet: None,
                waiting: 0,
                is_disabled,
                is_constructed: false,
                is_aside: false,
                serial: self.next_serial(),
            };
            let is_link = document.is_html(*node, &names::LINK);
            if is_link {
                if let Ok(url) = Url::parse(origin) {
                    let id = start(url, Purpose::Style);
                    self.pending.insert(id, Pending { element: *node, origin: origin.clone(), path: Vec::new() });
                    entry.waiting = 1;
                }
                self.entries.insert(*node, entry);
                self.settle(*node);
            } else {
                let cx = context(base, quirks);
                entry.sheet = Some(Stylesheet::parse(origin, &cx));
                self.entries.insert(*node, entry);
                self.request_imports(*node, &[], start);
                self.settle(*node);
            }
        }
        let mut orders: HashMap<NodeId, Vec<NodeId>> = HashMap::default();
        for (root, node, _) in found {
            orders.entry(root).or_default().push(node);
        }
        for (root, owners) in &self.adopted {
            // Si se adopta dos veces, vale la última.
            let is_last = |(i, n): &(usize, &NodeId)| !owners[i + 1..].contains(n) && self.entries.contains_key(n);
            orders.entry(*root).or_default().extend(owners.iter().enumerate().filter(is_last).map(|(_, n)| *n));
        }
        let mut before: HashMap<NodeId, Vec<NodeId>> = self.scopes.drain(..).map(|s| (s.root, s.order)).collect();
        for root in roots {
            let order = orders.remove(&root).unwrap_or_default();
            if before.remove(&root).unwrap_or_default() != order {
                self.changed.insert(root);
            }
            self.scopes.push(Scope { root, order });
        }
        // Las raíces que ya no están.
        self.changed.extend(before.into_keys().filter(|root| self.given.contains(root)));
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
        let cx = context(&answer.url, quirks);
        let sheet = Stylesheet::parse(&decode(answer), &cx);
        match pending.path.split_last() {
            None => entry.sheet = Some(sheet),
            Some((rule, outer)) => {
                let Some(parent) = entry.sheet.as_mut().and_then(|top| descend(top, outer)) else { return true };
                parent.set_imported(*rule, sheet);
            }
        }
        self.touch(pending.element);
        self.request_imports(pending.element, &pending.path, start);
        self.settle(pending.element);
        true
    }

    /// Pide lo que importa la hoja que está al final de `path`.
    fn request_imports(&mut self, element: NodeId, path: &[RuleId], start: &mut dyn FnMut(Url, Purpose) -> u64) {
        let Some(entry) = self.entries.get_mut(&element).filter(|_| path.len() < MAX_IMPORT_DEPTH) else { return };
        let Some(sheet) = entry.sheet.as_mut().and_then(|top| descend(top, path)) else { return };
        let imports: Vec<(RuleId, String)> =
            sheet.imports().map(|(id, rule)| (id, rule.url.as_str().to_owned())).collect();
        for (rule, url) in imports {
            let Ok(url) = Url::parse(&url) else { continue };
            let mut path = path.to_vec();
            path.push(rule);
            let id = start(url, Purpose::Style);
            self.pending.insert(id, Pending { element, origin: entry.origin.clone(), path });
            entry.waiting += 1;
        }
    }

    /// Da las hojas a quien calcula los estilos, si han cambiado.
    pub fn apply(&mut self, document: &Document, styles: &mut StyleTree) -> bool {
        let (all, changed) = (std::mem::take(&mut self.all_changed), std::mem::take(&mut self.changed));
        if !all && changed.is_empty() {
            return false;
        }
        let present: HashSet<NodeId> = self.scopes.iter().map(|s| s.root).collect();
        self.given.retain(|root| {
            let is_present = present.contains(root);
            if !is_present {
                styles.remove_scope(*root);
            }
            is_present
        });
        for scope in &self.scopes {
            let is_known = self.given.contains(&scope.root);
            // Una raíz de sombra sin hojas no necesita nada.
            let is_idle = scope.order.is_empty() && !is_known && scope.root != document.root();
            if is_idle || (is_known && !all && !changed.contains(&scope.root)) {
                continue;
            }
            let source = |node: &NodeId| {
                let entry = self.entries.get(node).filter(|e| !e.is_disabled)?;
                let owner = document.parent_element(*node).map(NodeId::index);
                Some(SheetSource { sheet: entry.sheet.as_ref()?, media: entry.media.as_ref(), owner })
            };
            let sources: Vec<SheetSource<'_>> = scope.order.iter().filter_map(source).collect();
            styles.set_sheets(scope.root, &sources);
            self.given.insert(scope.root);
        }
        true
    }
}

/// Baja desde una hoja por sus `@import`.
fn descend<'s>(top: &'s mut Stylesheet, path: &[RuleId]) -> Option<&'s mut Stylesheet> {
    path.iter().try_fold(top, |sheet, rule| sheet.imported_mut(*rule))
}

/// Un `<style>`, de HTML o de SVG.
fn is_style(document: &Document, node: NodeId) -> bool {
    document.is_html(node, &names::STYLE) || document.element(node).is_some_and(|e| e.is_svg(&names::STYLE))
}

/// El texto de un `<style>` o la dirección de un `<link rel=stylesheet>`. `None` si el elemento no da ninguna hoja.
fn origin_of(document: &Document, node: NodeId, base: &Url) -> Option<String> {
    let attr = |name: Name| document.attr(node, &name);
    let is_css = attr(names::TYPE).is_none_or(|t| t.trim().is_empty() || t.trim().eq_ignore_ascii_case("text/css"));
    if is_style(document, node) {
        return is_css.then(|| document.text_content(node).unwrap_or_default());
    }
    if !document.is_html(node, &names::LINK) {
        return None;
    }
    let mut kinds = attr(names::REL)?.split_ascii_whitespace();
    let is_sheet = kinds.clone().any(|k| k.eq_ignore_ascii_case("stylesheet"));
    // Una alternativa solo se usa si alguien la elige, y no hay dónde.
    let is_alternate = kinds.any(|k| k.eq_ignore_ascii_case("alternate"));
    let href = attr(names::HREF).map(str::trim).filter(|h| !h.is_empty() && is_css && is_sheet && !is_alternate)?;
    Some(base.join(href).ok()?.href())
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
