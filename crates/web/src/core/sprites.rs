//! Los archivos de los que la página copia dibujos con `<use href="iconos.svg#lupa">`.
//!
//! Cada uno se pide una vez, aunque lo usen cien, y se queda mientras lo nombre alguien. Lo que se ha dibujado sin él se rehace al llegar, y nada más.

use faro_base::hash::{HashMap, HashSet};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use faro_css::Device;
use faro_css::properties::Change;
use faro_dom::NodeId;
use faro_font::FontContext;
use faro_svg::Elsewhere;
use faro_url::Url;

use super::Core;
use crate::network::{Outcome, Purpose};
use crate::sheets::decode_as;
use crate::vector::{Opened, Sprite, fragment, is_use, use_href};

/// Lo que se conserva, en octetos de texto, de los que ya no nombra nadie: al cambiar de sitio dentro de una web suelen volver a hacer falta.
const MAX_UNNAMED: usize = 1 << 20;

/// De qué tipo tiene que decir que es. Los navegadores no lo adivinan.
const KINDS: [&str; 4] = ["image/svg+xml", "text/xml", "application/xml", "application/xhtml+xml"];

enum State {
    /// Alguien lo quiere y todavía no se ha pedido.
    Wanted,
    Loading,
    Failed,
    Ready(Rc<Sprite>),
}

struct Entry {
    state: State,
    /// Los octetos que llegaron.
    weight: usize,
    /// Cuándo lo nombró alguien por última vez, en veces de cualquiera.
    used: u64,
    /// Los `<svg>` que se han dibujado sin él.
    gaps: HashSet<NodeId>,
    /// Falta en algún recorte, máscara o filtro.
    is_in_effects: bool,
}

/// Los de una página, por su dirección sin el `#`.
#[derive(Default)]
pub(crate) struct Sprites {
    entries: RefCell<HashMap<Arc<str>, Entry>>,
    requests: HashMap<u64, Arc<str>>,
    /// De cuál copia cada `<use>`.
    users: HashMap<NodeId, Arc<str>>,
    /// Los `<use>` a los que hay que avisar de cómo acaba el suyo, por orden.
    waiting: Vec<NodeId>,
    uses: Cell<u64>,
}

impl Sprites {
    fn with<R>(&self, address: &str, read: impl FnOnce(&mut Entry) -> R) -> R {
        let mut entries = self.entries.borrow_mut();
        self.uses.set(self.uses.get() + 1);
        if !entries.contains_key(address) {
            let (state, gaps) = (State::Wanted, HashSet::default());
            entries.insert(address.into(), Entry { state, weight: 0, used: 0, gaps, is_in_effects: false });
        }
        let entry = entries.get_mut(address).expect("se acaba de poner");
        entry.used = self.uses.get();
        read(entry)
    }

    /// Lo que señala el `href` de un `<use>`, al hacer el dibujo de `outer` o, sin él, algún efecto. Si falta el archivo, queda apuntado quién lo echa en falta.
    pub fn pointed(
        &self,
        (page, base): (&Url, &Url),
        fonts: &Rc<FontContext>,
        (user, href): (NodeId, &str),
        outer: Option<NodeId>,
    ) -> Option<Elsewhere> {
        let id = fragment(href);
        // La dirección se completó al ponerla: un `<base>` posterior no la cambia.
        let address = match self.users.get(&user) {
            Some(address) => address.clone(),
            None => {
                let url = base.join(href).ok()?;
                if url.eq_ignoring_fragment(page) {
                    return id.map(Elsewhere::Here);
                }
                url.without_fragment().href().into()
            }
        };
        let sprite = self.with(&address, |entry| {
            if let State::Ready(sprite) = &entry.state {
                return Some(sprite.clone());
            }
            entry.gaps.extend(outer);
            entry.is_in_effects |= outer.is_none();
            None
        })?;
        let target = sprite.target(id.as_deref())?;
        Some(Elsewhere::File(Rc::new(Opened { sprite, fonts: fonts.clone() }), target))
    }

    /// Un `<use>` copia ahora de ahí, o de ningún archivo.
    fn note(&mut self, node: NodeId, address: Option<Arc<str>>) {
        let Some(address) = address else {
            if self.users.remove(&node).is_some() {
                self.waiting.retain(|waiting| *waiting != node);
            }
            return;
        };
        // Si solo cambia el `#`, no hay nada que pedir ni de lo que avisar.
        if self.users.get(&node) == Some(&address) {
            return;
        }
        // Lo que falló se vuelve a intentar cuando lo nombra otro.
        self.with(&address, |entry| {
            if let State::Failed = entry.state {
                entry.state = State::Wanted;
            }
        });
        if self.users.insert(node, address).is_none() || !self.waiting.contains(&node) {
            self.waiting.push(node);
        }
    }

    fn take_wanted(&mut self) -> Vec<Arc<str>> {
        let entries = self.entries.get_mut().iter_mut();
        let wanted = entries.filter(|(_, entry)| matches!(entry.state, State::Wanted));
        let mut wanted: Vec<_> = wanted
            .map(|(address, entry)| {
                entry.state = State::Loading;
                (entry.used, address.clone())
            })
            .collect();
        wanted.sort();
        wanted.into_iter().map(|(_, address)| address).collect()
    }

    /// Ese número es el de uno de estos.
    pub fn expects(&self, id: u64) -> bool {
        self.requests.contains_key(&id)
    }

    /// Entrega uno que ha llegado, o por qué no ha podido ser. Devuelve qué `<svg>` se dibujaron sin él, y si falta en algún efecto.
    fn receive(&mut self, id: u64, outcome: Outcome, page: &Device) -> (HashSet<NodeId>, bool) {
        let Some(address) = self.requests.remove(&id) else { return (HashSet::default(), false) };
        let answer = outcome.ok().filter(|answer| {
            let is_drawing = answer.mime.as_deref().is_some_and(|mime| KINDS.contains(&mime));
            answer.is_ok() && is_drawing
        });
        let Some(answer) = answer else {
            self.with(&address, |entry| entry.state = State::Failed);
            return (HashSet::default(), false);
        };
        let sprite = Sprite::new(&decode_as(&answer, None), answer.url.without_fragment(), page);
        self.with(&address, |entry| {
            (entry.state, entry.weight) = (State::Ready(Rc::new(sprite)), answer.body.len());
            (std::mem::take(&mut entry.gaps), std::mem::take(&mut entry.is_in_effects))
        })
    }

    /// Los `<use>` cuyo archivo ya ha llegado, o ya se sabe que no. Cada uno se dice una vez.
    fn take_done(&mut self) -> Vec<(NodeId, bool)> {
        if self.waiting.is_empty() {
            return Vec::new();
        }
        let (entries, users, mut done) = (self.entries.get_mut(), &self.users, Vec::new());
        self.waiting.retain(|node| {
            let state = users.get(node).and_then(|address| entries.get(address)).map(|entry| &entry.state);
            if let Some(State::Ready(_) | State::Failed) = state {
                done.push((*node, matches!(state, Some(State::Ready(_)))));
                return false;
            }
            state.is_some()
        });
        done
    }

    pub fn forget_freed(&mut self, is_alive: impl Fn(&NodeId) -> bool) {
        self.users.retain(|node, _| is_alive(node));
        self.waiting.retain(|node| is_alive(node));
        self.entries.get_mut().values_mut().for_each(|entry| entry.gaps.retain(|node| is_alive(node)));
    }

    /// Olvida los que no nombra nadie, salvo los últimos usados.
    pub fn sweep(&mut self) {
        let entries = self.entries.get_mut();
        if entries.is_empty() {
            return;
        }
        let named: HashSet<&Arc<str>> = self.users.values().collect();
        let is_idle = |entry: &Entry| matches!(entry.state, State::Ready(_) | State::Failed);
        let idle = entries.iter().filter(|(address, entry)| is_idle(entry) && !named.contains(address));
        let mut idle: Vec<_> = idle.map(|(address, entry)| (entry.used, entry.weight, address.clone())).collect();
        idle.sort_by_key(|(used, ..)| std::cmp::Reverse(*used));
        let mut kept = 0;
        for (_, weight, address) in idle {
            kept += weight + address.len();
            if kept > MAX_UNNAMED {
                entries.remove(&address);
            }
        }
    }
}

impl Core {
    /// Mira de dónde copia un `<use>`, que acaba de llegar o de cambiar, y va a buscar el archivo si es otro. Aunque no se vea, como los navegadores.
    pub fn note_use(&mut self, node: NodeId) {
        let address = self.sprite_of(node);
        self.sprites.note(node, address);
        self.request_sprites();
    }

    /// El archivo del que copia un `<use>`. `None` si copia algo de la página, o si es de un documento que no está en ninguna ventana.
    fn sprite_of(&self, node: NodeId) -> Option<Arc<str>> {
        let element = self.document.element(node).filter(|element| is_use(element))?;
        if self.document.owner_document(node) != Some(self.document.root()) {
            return None;
        }
        let href = use_href(element).filter(|href| !href.starts_with('#'))?;
        let url = self.base().join(href).ok().filter(|url| !url.eq_ignoring_fragment(&self.url))?;
        Some(url.without_fragment().href().into())
    }

    /// Solo se copia del mismo sitio, aunque el otro dé permiso. Tampoco vale una dirección `data:`.
    fn may_copy_from(&self, url: &Url) -> bool {
        url.scheme() == "blob" || !self.line.is_opaque && url.origin() == self.address().origin()
    }

    pub(super) fn request_sprites(&mut self) {
        for address in self.sprites.take_wanted() {
            let url = Url::parse(&address).ok().filter(|url| self.may_copy_from(url));
            if let Some(url) = url {
                let id = self.line.start(url, Purpose::Sprite);
                self.sprites.requests.insert(id, address);
            } else {
                self.sprites.with(&address, |entry| entry.state = State::Failed);
            }
        }
    }

    /// Ha llegado un archivo, o no ha podido ser. Se rehacen los dibujos en los que faltaba; lo que miden sus cajas no depende de él.
    pub(super) fn sprite_arrived(&mut self, id: u64, outcome: Outcome) {
        let (gaps, is_in_effects) = self.sprites.receive(id, outcome, self.styles.device());
        if gaps.is_empty() && !is_in_effects {
            return;
        }
        gaps.iter().for_each(|outer| drop(self.vectors.remove(outer)));
        if is_in_effects {
            self.effects = None;
        }
        self.stirs += 1;
        self.forget_look();
        self.stale = self.stale.max(Change::Paint);
    }

    /// Los `<use>` a los que hay que avisar de cómo ha acabado su archivo. A los que no están en la página no se les dice nada, ni ahora ni después.
    pub fn take_finished_uses(&mut self) -> Vec<(NodeId, bool)> {
        let mut done = self.sprites.take_done();
        done.retain(|(node, _)| self.document.is_connected(*node));
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::network::Answer;
    use faro_base::Size;

    fn arrive(sprites: &mut Sprites, address: &str, bytes: usize) {
        sprites.take_wanted();
        sprites.requests.insert(7, address.into());
        let url = Url::parse(address).expect("es una dirección");
        let text = format!("<svg xmlns='http://www.w3.org/2000/svg'>{}</svg>", " ".repeat(bytes));
        sprites.receive(7, Ok(Answer::local(url, Some(KINDS[0]), text.into_bytes())), &Device::new(Size::default()));
    }

    #[test]
    fn se_sueltan_los_que_no_nombra_nadie() {
        let mut document = faro_dom::Document::new();
        let node = document.create_fragment();
        let mut sprites = Sprites::default();
        for i in 0..4 {
            // El mismo elemento va pasando de uno a otro.
            let address = format!("https://a.test/{i}.svg");
            sprites.note(node, Some(address.as_str().into()));
            arrive(&mut sprites, &address, MAX_UNNAMED / 2 - 200);
        }
        sprites.note(node, Some("https://a.test/0.svg".into()));
        sprites.sweep();
        let known =
            |sprites: &Sprites, i: u32| sprites.entries.borrow().contains_key(&*format!("https://a.test/{i}.svg"));
        // El nombrado y los dos últimos.
        assert_eq!([0, 1, 2, 3].map(|i| known(&sprites, i)), [true, false, true, true]);
        sprites.forget_freed(|_| false);
        arrive(&mut sprites, "https://a.test/4.svg", MAX_UNNAMED);
        sprites.sweep();
        assert!((0..5).all(|i| !known(&sprites, i)), "ya no cabe ninguno con el último");
        assert!(sprites.users.is_empty() && sprites.waiting.is_empty());
    }
}
