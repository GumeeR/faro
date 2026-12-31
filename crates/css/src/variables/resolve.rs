//! Cálculo de las variables de un elemento: herencia, referencias entre ellas y ciclos.

use faro_base::hash::HashMap;
use std::sync::Arc;

use super::{CustomProperties, Environment, References, RegisteredProperty, substitute};
use crate::conditions::MediaList;
use crate::context::ComputeContext;
use crate::properties::WideKeyword;
use crate::syntax::with_parser;

/// Valor declarado de una variable.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum CustomDeclaration {
    /// El texto, y si cita a otras.
    Text(Arc<str>, bool),
    Wide(WideKeyword),
}

impl CustomDeclaration {
    /// Cómo se escribe.
    pub fn text(&self) -> &str {
        match self {
            CustomDeclaration::Text(text, _) => text,
            CustomDeclaration::Wide(wide) => wide.as_str(),
        }
    }
}

/// Cómo va el cálculo de una variable.
enum State {
    /// Sin mirar.
    Pending,
    /// Se está calculando: si alguien la pide, hay un ciclo. Guarda a qué profundidad empezó.
    Active(usize),
    Done,
}

/// Cuántas variables se pueden citar en cadena, contando también los bloques en los que está metida cada cita. Nadie llega a cien, y
/// sin tope una hoja hostil agotaría la pila.
const MAX_DEPTH: usize = 400;

struct Resolver<'a> {
    declared: HashMap<&'a str, (&'a Arc<str>, &'a CustomDeclaration)>,
    states: HashMap<&'a str, State>,
    environment: &'a Environment<'a>,
    parent: &'a CustomProperties,
    values: CustomProperties,
    depth: usize,
    /// La menor profundidad a la que se ha cerrado un ciclo: todo lo que esté por encima forma parte de él.
    cycle: usize,
}

/// Las variables que quedan al poner sobre `base` las que se declaran, una por nombre: la que ha ganado la cascada. Las de `parent`, que son
/// las del padre, hacen falta para `inherit`. Las registradas con un tipo distinto de `*` quedan sin calcular hasta
/// [`compute_registered`].
pub(crate) fn resolve(
    declared: &[(&Arc<str>, &CustomDeclaration)],
    base: CustomProperties,
    parent: &CustomProperties,
    environment: &Environment<'_>,
) -> CustomProperties {
    let mut resolver = Resolver {
        declared: declared.iter().map(|(name, value)| (&***name, (*name, *value))).collect(),
        states: declared.iter().map(|(name, _)| (&***name, State::Pending)).collect(),
        environment,
        parent,
        values: base,
        depth: 0,
        cycle: usize::MAX,
    };
    for (name, _) in declared {
        resolver.resolve(name);
    }
    resolver.values
}

impl<'a> Resolver<'a> {
    fn resolve(&mut self, name: &str) {
        let Some((name, declaration)) = self.declared.get(name).copied() else { return };
        match self.states.get(&**name) {
            Some(State::Done) | None => return,
            Some(State::Active(depth)) => {
                self.cycle = self.cycle.min(*depth);
                return;
            }
            Some(State::Pending) => {}
        }
        let depth = self.depth;
        if depth >= MAX_DEPTH {
            return;
        }
        self.states.insert(name, State::Active(depth));
        self.depth += 1;
        let registered = self.environment.registry.get(name);
        let value = match declaration {
            CustomDeclaration::Text(text, false) => Some(text.clone()),
            CustomDeclaration::Text(text, true) => {
                let mut out = String::new();
                let done = with_parser(text, |p| substitute(*p, self, &mut out));
                done.map(|()| out.into())
            }
            CustomDeclaration::Wide(wide) => {
                let inherits = registered.is_none_or(|r| r.inherits);
                match wide {
                    WideKeyword::Inherit => self.parent.get(name).map(Arc::from),
                    WideKeyword::Initial => registered.and_then(|r| r.initial.clone()),
                    _ if inherits => self.parent.get(name).map(Arc::from),
                    _ => registered.and_then(|r| r.initial.clone()),
                }
            }
        };
        self.depth = depth;
        // Si el ciclo pasa por aquí, no vale nada de lo calculado.
        let in_cycle = self.cycle <= depth;
        if self.cycle == depth {
            self.cycle = usize::MAX;
        }
        let value = if in_cycle { None } else { value };
        // Un tipo que no encaja es como no haber dicho nada.
        let valid =
            value.as_deref().is_none_or(|v| registered.is_none_or(|r| with_parser(v, |p| r.syntax.accepts(*p))));
        let value = match (valid && value.is_some(), registered) {
            (true, _) => value,
            (false, Some(r)) if r.inherits => self.parent.get(name).map(Arc::from).or_else(|| r.initial.clone()),
            (false, Some(r)) => r.initial.clone(),
            (false, None) => None,
        };
        self.values.set(name, value, registered.is_none_or(|r| r.inherits));
        self.states.insert(name, State::Done);
    }
}

impl References for Resolver<'_> {
    fn variable(&mut self, name: &str, depth: u16) -> Option<&str> {
        let own = self.depth;
        self.depth += usize::from(depth);
        self.resolve(name);
        self.depth = own;
        // Sin terminar: o cierra un ciclo o está demasiado lejos.
        if matches!(self.states.get(name), Some(State::Active(_) | State::Pending)) {
            return None;
        }
        self.environment.variable(name, &self.values)
    }

    fn attribute(&mut self, name: &str) -> Option<String> {
        self.environment.attribute(name)
    }

    fn media(&self, media: &MediaList) -> bool {
        media.matches(self.environment.device)
    }
}

/// Variables que ya no van a cambiar, las de un elemento calculado.
struct Settled<'a> {
    values: &'a CustomProperties,
    environment: &'a Environment<'a>,
}

impl References for Settled<'_> {
    fn variable(&mut self, name: &str, _: u16) -> Option<&str> {
        self.environment.variable(name, self.values)
    }

    fn attribute(&mut self, name: &str) -> Option<String> {
        self.environment.attribute(name)
    }

    fn media(&self, media: &MediaList) -> bool {
        media.matches(self.environment.device)
    }
}

/// Lo que valdría una variable de un elemento ya calculado si se declarara así: con eso se compara en `style(--x: valor)`. `parent` son
/// las variables de su padre.
pub(crate) fn hypothetical_value(
    (name, declaration): (&str, &CustomDeclaration),
    values: &CustomProperties,
    parent: Option<&CustomProperties>,
    environment: &Environment<'_>,
    cx: &ComputeContext<'_>,
) -> Option<String> {
    let registered = environment.registry.get(name);
    let initial = || registered.and_then(|r| r.initial.as_deref()).map(str::to_owned);
    let text = match declaration {
        CustomDeclaration::Text(text, false) => text.to_string(),
        CustomDeclaration::Text(text, true) => {
            let mut out = String::new();
            with_parser(text, |p| substitute(*p, &mut Settled { values, environment }, &mut out))?;
            out
        }
        CustomDeclaration::Wide(wide) => {
            let inherits = match wide {
                WideKeyword::Inherit => true,
                WideKeyword::Initial => false,
                _ => registered.is_none_or(|r| r.inherits),
            };
            let inherited = || parent?.get(name).map(str::to_owned);
            return if inherits { inherited().or_else(initial) } else { initial() };
        }
    };
    match registered.filter(|r| !r.syntax.is_universal()) {
        Some(registered) => with_parser(&text, |p| registered.syntax.compute(*p, cx)),
        None => Some(text),
    }
}

/// Pasa a su forma calculada las variables registradas con tipo que declara el elemento: `10em` queda en píxeles.
pub(crate) fn compute_registered(
    values: &mut CustomProperties,
    declared: &[(&Arc<str>, &CustomDeclaration)],
    registry: &HashMap<Arc<str>, RegisteredProperty>,
    cx: &ComputeContext<'_>,
) {
    for (name, _) in declared {
        let Some(registered) = registry.get(*name).filter(|r| !r.syntax.is_universal()) else { continue };
        let computed = values.get(name).and_then(|text| with_parser(text, |p| registered.syntax.compute(*p, cx)));
        if let Some(computed) = computed {
            values.set(name, Some(computed.into()), registered.inherits);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::conditions::Device;
    use crate::variables::has_references;

    fn with_nothing<T>(f: impl FnOnce(&Environment<'_>) -> T) -> T {
        let device = Device::new(faro_base::Size { width: 800.0, height: 600.0 });
        f(&Environment { registry: &HashMap::default(), device: &device, attribute: &|_| None, copied: &Cell::new(0) })
    }

    fn run(declared: &[(&str, &str)], names: &[&str]) -> Vec<Option<String>> {
        let owned: Vec<(Arc<str>, CustomDeclaration)> = declared
            .iter()
            .map(|(name, text)| {
                let references = with_parser(text, |p| has_references(*p)).unwrap();
                (Arc::from(*name), CustomDeclaration::Text((*text).into(), references))
            })
            .collect();
        let borrowed: Vec<_> = owned.iter().map(|(name, value)| (name, value)).collect();
        let mut parent = CustomProperties::default();
        parent.set(&"--padre".into(), Some("p".into()), true);
        let values =
            with_nothing(|environment| resolve(&borrowed, CustomProperties::inheriting(&parent), &parent, environment));
        names.iter().map(|name| values.get(name).map(str::to_owned)).collect()
    }

    #[test]
    fn se_citan_en_cualquier_orden() {
        let values =
            run(&[("--a", "var(--b) x"), ("--b", "var(--padre)"), ("--c", "var(--nada, 1)")], &["--a", "--b", "--c"]);
        assert_eq!(values, [Some("p x".to_owned()), Some("p".to_owned()), Some("1".to_owned())]);
    }

    #[test]
    fn un_ciclo_anula_a_todas_las_que_participan_y_a_ninguna_mas() {
        let declared = [
            ("--a", "var(--b, 1)"),
            ("--b", "var(--c)"),
            ("--c", "var(--a)"),
            ("--fuera", "var(--a, ok)"),
            ("--sola", "var(--sola)"),
        ];
        let values = run(&declared, &["--a", "--b", "--c", "--fuera", "--sola"]);
        assert_eq!(values, [None, None, None, Some("ok".to_owned()), None]);
        // Da igual por cuál se empiece.
        let values = run(&[("--fuera", "var(--b, ok)"), ("--b", "var(--a)"), ("--a", "var(--b)")], &["--fuera", "--a"]);
        assert_eq!(values, [Some("ok".to_owned()), None]);
    }

    #[test]
    fn una_cadena_interminable_no_agota_la_pila() {
        let names: Vec<String> = (0..2_000).map(|i| format!("--v{i}")).collect();
        let texts: Vec<String> = (1..=2_000).map(|i| format!("var(--v{i})")).collect();
        let mut declared: Vec<(&str, &str)> = names.iter().zip(&texts).map(|(a, b)| (&**a, &**b)).collect();
        declared[1_999].1 = "fin";
        let values = run(&declared, &["--v0", "--v1999", "--v1700"]);
        assert_eq!(values, [None, Some("fin".to_owned()), Some("fin".to_owned())]);
    }
}
