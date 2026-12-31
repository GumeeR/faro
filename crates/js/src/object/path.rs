//! El camino de objetos anidados por el que va un recorrido.
//!
//! `JSON.stringify`, `join` y la consola entran en los objetos que hay dentro de otros, y tienen que darse cuenta de que uno se
//! contiene a sí mismo. Con unos pocos niveles lo más rápido es mirarlos todos; con miles, eso haría que el tiempo creciera con
//! el cuadrado de la profundidad, y ahí se usa una tabla.

use faro_base::hash::HashMap;

use super::Object;

/// Niveles que se miran de uno en uno.
const SCANNED: usize = 32;

/// Los objetos en los que se está, del más exterior al más interior, con algo que recordar de cada uno.
pub(crate) struct Path<T = ()> {
    open: Vec<(Object, T)>,
    /// En qué nivel están los que pasan de [`SCANNED`].
    deep: HashMap<Object, usize>,
}

impl<T> Default for Path<T> {
    fn default() -> Path<T> {
        Path { open: Vec::new(), deep: HashMap::default() }
    }
}

impl<T> Path<T> {
    /// El nivel de un objeto, si ya se está dentro de él.
    pub(crate) fn position(&self, object: &Object) -> Option<usize> {
        let scanned = self.open.iter().take(SCANNED).position(|(open, _)| open == object);
        scanned.or_else(|| if self.deep.is_empty() { None } else { self.deep.get(object).copied() })
    }

    pub(crate) fn contains(&self, object: &Object) -> bool {
        self.position(object).is_some()
    }

    pub(crate) fn enter(&mut self, object: &Object, detail: T) {
        if self.open.len() >= SCANNED {
            self.deep.entry(object.clone()).or_insert(self.open.len());
        }
        self.open.push((object.clone(), detail));
    }

    /// Sale del último objeto.
    pub(crate) fn leave(&mut self) {
        let Some((object, _)) = self.open.pop() else { return };
        // Puede estar dos veces: manda la primera.
        if self.deep.get(&object) == Some(&self.open.len()) {
            self.deep.remove(&object);
        }
    }

    /// Los objetos que hay a partir de un nivel.
    pub(crate) fn from(&self, start: usize) -> &[(Object, T)] {
        self.open.get(start..).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Context;

    #[test]
    fn se_encuentran_a_cualquier_profundidad() {
        let mut ctx = Context::new();
        let objects: Vec<Object> = (0..100).map(|_| ctx.new_object()).collect();
        let mut path = Path::default();
        objects.iter().for_each(|object| path.enter(object, ()));
        for (level, object) in objects.iter().enumerate() {
            assert_eq!(path.position(object), Some(level));
        }
        // Entrar otra vez en uno no cambia dónde estaba la primera.
        path.enter(&objects[50], ());
        path.leave();
        assert_eq!(path.position(&objects[50]), Some(50));
        (0..60).for_each(|_| path.leave());
        assert!(path.contains(&objects[39]) && !path.contains(&objects[40]) && !path.contains(&objects[99]));
        assert_eq!(path.from(38).len(), 2);
    }
}
