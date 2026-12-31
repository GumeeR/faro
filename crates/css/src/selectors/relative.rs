//! `:has()`: ¿hay cerca de este elemento, o dentro de él, alguien así?
//!
//! Lo demás se compara de derecha a izquierda, desde el elemento hacia lo que tiene delante y encima. Aquí se va al revés, de la primera parte
//! a la última, porque así lo que se encuentra a partir de un elemento no depende de quién pregunta: lo que se apunta para uno les vale a sus
//! hermanos y a sus antepasados, y mirar toda la página cuesta lo que la página y no su cuadrado.

use super::matching::{Matcher, Question, Subject, descendants, remember, siblings_from};
use super::{Combinator, Element, Selector, SelectorList};

/// Respuestas de `:has()` que se vigilan como mucho.
const MAX_WATCHED: usize = 1 << 17;

/// Empieza buscando entre los hermanos.
fn looks_aside(list: &SelectorList) -> bool {
    let first = |selector: &Selector| selector.compounds.iter().rev().nth(1).and_then(|compound| compound.combinator);
    list.selectors().iter().any(|selector| first(selector).is_some_and(Combinator::is_sibling))
}

impl Matcher {
    pub(super) fn has<E: Element>(&self, list: &SelectorList, element: &E, cx: &Subject) -> bool {
        let key = (list.address(), element.key(), cx.scope, cx.host);
        if let Some(known) = self.has.borrow().get(&key) {
            return *known;
        }
        let cx = Subject { anchor: Some(element.key()), nested: true, ..*cx };
        let found = list.selectors().iter().any(|selector| {
            if cx.host == Some(element.key()) {
                self.has_in_shadow(selector, element, &cx)
            } else {
                // La última parte es el propio elemento.
                self.ahead(selector, selector.compounds.len() - 1, element, &cx)
            }
        });
        self.watch(list, key, found);
        remember(&self.has, key, found)
    }

    /// Apunta una respuesta para poder comprobar más adelante si sigue siendo la misma.
    fn watch(&self, list: &SelectorList, key: Question, found: bool) {
        let mut watched = self.watched.borrow_mut();
        if watched.len() < MAX_WATCHED {
            watched.insert(key, (list.clone(), found));
        } else {
            self.lost_count.set(true);
        }
    }

    /// Repite las preguntas de `:has()` cuya respuesta puede haber cambiado, y devuelve las que ahora dan otra cosa. `near` dice si ha cambiado algo
    /// dentro de un elemento, y `element` da el que tiene una clave. `None` es que se han hecho demasiadas para llevar la cuenta.
    ///
    /// Antes hay que llamar a [`clear`](Matcher::clear).
    pub fn flipped<E: Element>(
        &self,
        near: impl Fn(&E) -> bool,
        element: impl Fn(usize) -> Option<E>,
    ) -> Option<Vec<(SelectorList, E)>> {
        if self.lost_count.get() {
            return None;
        }
        let watched = std::mem::take(&mut *self.watched.borrow_mut());
        let mut flipped = Vec::new();
        for (key, (list, before)) in watched {
            // Quien ya no está no le importa a nadie.
            let Some(asked) = element(key.1) else { continue };
            // Un `:has(+ a)` depende de los hermanos, que están dentro del padre.
            if near(&asked) || (looks_aside(&list) && asked.parent().is_some_and(|parent| near(&parent))) {
                let cx = Subject::new(key.2, key.3);
                if self.has(&list, &asked, &cx) != before {
                    flipped.push((list, asked));
                }
            } else {
                self.watched.borrow_mut().insert(key, (list, before));
            }
        }
        Some(flipped)
    }

    /// Olvida qué preguntas se han hecho. Hay que volver a comparar todos los elementos.
    pub fn forget_watched(&mut self) {
        self.watched.get_mut().clear();
        self.lost_count.set(false);
    }

    /// Lo que tiene debajo el anfitrión, visto desde dentro, es su árbol de sombra. Hermanos no tiene.
    fn has_in_shadow<E: Element>(&self, selector: &Selector, host: &E, cx: &Subject) -> bool {
        let [.., first, _] = &*selector.compounds else { return false };
        let matches = |candidate: &E| self.selector(selector, candidate, cx);
        !first.combinator.is_some_and(Combinator::is_sibling)
            && siblings_from(host.first_shadow_child()).any(|e| matches(&e) || descendants(&e).any(|e| matches(&e)))
    }

    /// Verdadero si a partir de un elemento, que cumple la parte `index` del selector, se encuentra todo lo que se escribió detrás.
    fn ahead<E: Element>(&self, selector: &Selector, index: usize, element: &E, cx: &Subject) -> bool {
        let Some(next) = index.checked_sub(1) else { return true };
        let compound = &selector.compounds[next];
        let fits = |candidate: &E| self.compound(compound, candidate, cx) && self.ahead(selector, next, candidate, cx);
        let key = |from: &E| (std::ptr::from_ref(compound) as usize, from.key(), cx.scope, cx.host);
        let known = |from: &E| self.ahead.borrow().get(&key(from)).copied();
        let note = |from: &E, found: bool| remember(&self.ahead, key(from), found);
        if let Some(known) = known(element) {
            return known;
        }
        match compound.combinator {
            Some(Combinator::Child) => note(element, siblings_from(element.first_child()).any(|e| fits(&e))),
            Some(Combinator::NextSibling) => element.next_sibling().is_some_and(|e| fits(&e)),
            Some(Combinator::LaterSibling) => {
                // A todos los que se pasan por el camino les espera lo mismo que a este.
                let mut passed = vec![element.clone()];
                let found = loop {
                    let Some(sibling) = passed.last().and_then(Element::next_sibling) else { break false };
                    if fits(&sibling) {
                        break true;
                    }
                    if let Some(known) = known(&sibling) {
                        break known;
                    }
                    passed.push(sibling);
                };
                passed.iter().for_each(|e| _ = note(e, found));
                found
            }
            _ => {
                // Los que están abiertos, de fuera adentro, y por qué hijo va cada uno. De los que se cierran ya se sabe que no lo tienen.
                let mut open = vec![(element.clone(), element.first_child())];
                while let Some((parent, child)) = open.last_mut() {
                    let Some(candidate) = child.take() else {
                        note(parent, false);
                        open.pop();
                        continue;
                    };
                    *child = candidate.next_sibling();
                    let inside = known(&candidate);
                    if inside == Some(true) || fits(&candidate) {
                        open.iter().for_each(|(e, _)| _ = note(e, true));
                        return true;
                    }
                    if inside.is_none() {
                        let first = candidate.first_child();
                        open.push((candidate, first));
                    }
                }
                false
            }
        }
    }
}
