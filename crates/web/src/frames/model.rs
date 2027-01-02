//! El mundo ya preparado del que salen los de los marcos.
//!
//! Preparar un mundo es ejecutar toda la parte del navegador escrita en JavaScript. En una página con varios marcos del mismo origen sale siempre lo
//! mismo, así que se guarda uno que no ha tocado nadie y los demás son copias suyas. Con un solo marco no compensa: se guarda al preparar el segundo.

use faro_js::{Context, Realm};

use super::Agent;
use crate::js::{Setup, World};

/// Lo que hace que un mundo recién preparado no sea igual que otro.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Recipe {
    /// Hay cosas que solo existen en las páginas seguras.
    pub is_secure: bool,
    /// La clase del documento.
    pub document: &'static str,
}

/// Un mundo preparado, con sus clases y sus funciones sueltas.
struct Model {
    realm: Realm,
    /// Lo que estaba apuntado en el estado del suyo. Ver [`World::setup`].
    setup: Setup,
}

/// Cómo va lo de guardar un modelo de una clase de mundos.
enum Stage {
    /// Ya se ha preparado uno.
    Once,
    Ready(Model),
    /// Hay algo que no se puede copiar.
    Never,
}

/// Los modelos de un montón. Hay muy pocos: uno por cada clase de mundo.
#[derive(Default)]
pub(super) struct Models(Vec<(Recipe, Stage)>);

/// Un mundo nuevo para un marco, copiado del modelo. Con él va lo que hay que apuntar en su estado con [`World::adopt_setup`].
pub(super) fn copy(ctx: &mut Context, agent: &Agent, recipe: Recipe) -> Option<(Realm, Setup)> {
    let models = agent.models.borrow();
    let model = models.0.iter().find_map(|(own, stage)| match stage {
        Stage::Ready(model) if *own == recipe => Some(model),
        _ => None,
    })?;
    duplicate(ctx, &model.realm, &model.setup)
}

/// Acaba de prepararse el mundo actual y la página no lo ha tocado todavía: si ya ha habido otro igual, se guarda una copia.
pub(super) fn note(ctx: &mut Context, agent: &Agent, recipe: Recipe, world: &World) {
    let mut models = agent.models.borrow_mut();
    let Some((_, stage)) = models.0.iter_mut().find(|(own, _)| *own == recipe) else {
        models.0.push((recipe, Stage::Once));
        return;
    };
    if matches!(stage, Stage::Once) {
        let realm = ctx.realm();
        let copy = duplicate(ctx, &realm, &world.setup());
        *stage = copy.map_or(Stage::Never, |(realm, setup)| Stage::Ready(Model { realm, setup }));
    }
}

fn duplicate(ctx: &mut Context, realm: &Realm, setup: &Setup) -> Option<(Realm, Setup)> {
    let objects: Vec<_> = setup.iter().map(|(_, object)| object.clone()).collect();
    let (realm, copies) = ctx.prepare(|ctx| ctx.fork_realm(realm, &objects))?;
    Some((realm, setup.iter().map(|(noted, _)| noted.clone()).zip(copies).collect()))
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;
    use std::time::Duration;

    use faro_base::Size;
    use faro_url::Url;

    use super::*;
    use crate::{Answer, Network, Options, Order, Page, Reply, STACK_SIZE};

    struct Offline;

    impl Network for Offline {
        fn start(&self, _: Order, _: Reply) {}
    }

    /// Cómo van los modelos del montón de la página: uno por clase de mundo.
    fn stages(page: &Page) -> String {
        let living = page.tree.top().living.borrow().clone().expect("hay documento");
        let models = living.agent.models.borrow();
        let show = |(recipe, stage): &(Recipe, Stage)| {
            let stage = match stage {
                Stage::Once => "uno",
                Stage::Ready(_) => "listo",
                Stage::Never => "nunca",
            };
            format!("{} {stage}", recipe.document)
        };
        models.0.iter().map(show).collect::<Vec<_>>().join(", ")
    }

    #[test]
    fn se_guarda_con_el_segundo_marco() {
        let work = || {
            let url = Url::parse("https://a.test/").expect("es una dirección");
            let answer = Answer::local(url, Some("text/html"), b"<!DOCTYPE html><body>".to_vec());
            let mut page = Page::open(&answer, Rc::new(Offline), Options::new(Size::new(800.0, 600.0)));
            page.run_until(Duration::from_millis(50));
            // La página no cuenta: si no tiene marcos, no gasta nada en esto.
            assert_eq!(stages(&page), "");
            let add = "{ const f = document.createElement('iframe'); document.body.append(f); f.contentDocument; f.remove(); } 0";
            for expected in ["uno", "listo", "listo"] {
                page.evaluate(add).expect("se puede");
                assert_eq!(stages(&page), format!("HTMLDocument {expected}"));
            }
            // Los de un origen suelto están solos en su montón.
            page.evaluate(&add.replace("document.body.append", "f.sandbox = ''; document.body.append"))
                .expect("se puede");
            assert_eq!(stages(&page), "HTMLDocument listo");
        };
        let thread = std::thread::Builder::new().stack_size(STACK_SIZE).spawn(work).expect("hay memoria");
        thread.join().expect("no falla");
    }
}
