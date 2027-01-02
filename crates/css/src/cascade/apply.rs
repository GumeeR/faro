//! De los bloques que valen para un elemento a su estilo calculado.

use faro_base::hash::{HashMap, HashSet};
use std::borrow::Cow;
use std::cell::Cell;
use std::sync::Arc;

use faro_base::Size;

use super::collect::{Matched, is_author, origin_floor};
use super::controls::{is_control, takes_over};
use super::rules::Contents;
use crate::animate::AnimatedValues;
use crate::conditions::{Device, MediaList};
use crate::context::{ComputeContext, Dependencies, FontBasis, FontMetrics};
use crate::declarations::{DeclarationBlock, Declared, wide_keyword};
use crate::properties::{
    Axes, ComputedStyle, DeclaredValue, FontGroup, LonghandId, LonghandSet, PropertyValue, TextGroup, Unparsed,
    WideKeyword,
};
use crate::syntax::with_parser;
use crate::values::AbsoluteColor;
use crate::variables::{
    CustomDeclaration, CustomProperties, Environment, References, RegisteredProperty, compute_registered, resolve,
    substitute,
};

/// Variables registradas, por nombre.
pub(crate) type Registry = HashMap<Arc<str>, RegisteredProperty>;

/// Lo que rodea al elemento cuyo estilo se calcula.
#[derive(Clone, Copy)]
pub(crate) struct Surroundings<'a> {
    pub parent: &'a ComputedStyle,
    /// Lo que agrandan al elemento los que lo contienen. Aquí todos los estilos están a su tamaño natural; esto solo sirve para redondear a
    /// píxeles de la pantalla.
    pub outer_zoom: f32,
    /// En un resaltado del texto, de dónde se toma lo que nadie dice, que son todas las propiedades se hereden o no. Con `parent`, que es
    /// su elemento, solo se mide.
    pub highlight: Option<&'a ComputedStyle>,
    /// Estilo del elemento raíz; `None` si es este.
    pub root: Option<&'a ComputedStyle>,
    pub body: Option<&'a ComputedStyle>,
    pub device: &'a Device,
    /// Modo de compatibilidad.
    pub quirks: bool,
    /// Medidas del contenedor de consultas más cercano en cada eje.
    pub container: Size,
    pub registry: &'a Registry,
    /// Propiedades que se le pueden cambiar, si no son todas. No va con las reglas del navegador.
    pub accepted: Option<&'a LonghandSet>,
    pub siblings: &'a dyn Fn() -> (u32, u32),
    pub attribute: &'a dyn Fn(&str) -> Option<String>,
    pub metrics: &'a dyn Fn(&ComputedStyle) -> FontMetrics,
}

impl<'a> Surroundings<'a> {
    fn environment<'b>(
        &'b self,
        attribute: &'b dyn Fn(&str) -> Option<String>,
        copied: &'b Cell<usize>,
    ) -> Environment<'b> {
        Environment { registry: self.registry, device: self.device, attribute, copied }
    }
}

/// Un paso de la cascada, del que más manda al que menos.
pub(super) struct Step<'a> {
    source: Source<'a>,
    /// Del bloque solo cuentan las declaraciones importantes, o solo las que no lo son.
    important: bool,
    /// Sitio de su capa, para `revert-layer`.
    position: u32,
    contents: Contents,
}

impl Step<'_> {
    fn is_from_user_agent(&self) -> bool {
        origin_floor(self.position) == 0
    }
}

#[derive(Clone, Copy)]
enum Source<'a> {
    Block(&'a DeclarationBlock),
    /// Animaciones y transiciones, que ya están calculadas.
    Animated(&'a AnimatedValues),
}

/// Lo que ha ganado en una propiedad.
#[derive(Clone, Copy)]
enum Winner<'a> {
    /// Con el nombre con el que se declaró, que puede ser el lógico.
    Declared(LonghandId, &'a DeclaredValue),
    /// De una animación o de una transición.
    Computed(&'a PropertyValue, &'a AnimatedValues),
}

/// Lo que hay que hacer con una propiedad.
pub(super) enum Outcome<'a> {
    Value(Cow<'a, PropertyValue>),
    Computed(Cow<'a, PropertyValue>),
    Initial,
    Inherit,
    Unset,
}

/// Hasta dónde se puede retroceder tras un `revert`.
#[derive(Default)]
struct Bounds {
    /// Solo valen los pasos con una posición menor.
    below: Option<u32>,
    /// Bloques descartados por `revert-rule`.
    excluded: Vec<*const DeclarationBlock>,
}

impl Bounds {
    fn admit(&self, step: &Step<'_>) -> bool {
        let excluded = |block: &DeclarationBlock| self.excluded.contains(&std::ptr::from_ref(block));
        self.below.is_none_or(|limit| step.position < limit)
            && !matches!(step.source, Source::Block(block) if excluded(block))
    }

    /// Anota un `revert` del tipo que sea. Falso si la palabra no era una de ellas.
    fn revert(&mut self, wide: WideKeyword, step: &Step<'_>) -> bool {
        let below = match wide {
            WideKeyword::Revert => origin_floor(step.position),
            WideKeyword::RevertLayer => step.position,
            WideKeyword::RevertRule => {
                if let Source::Block(block) = step.source {
                    self.excluded.push(block);
                }
                return true;
            }
            _ => return false,
        };
        self.below = Some(self.below.map_or(below, |old| old.min(below)));
        true
    }
}

/// Todos los pasos: transiciones, importantes, animaciones y normales.
pub(super) fn steps<'a>(
    matched: &[Matched<'a>],
    animations: &'a AnimatedValues,
    transitions: &'a AnimatedValues,
) -> Vec<Step<'a>> {
    let mut out = Vec::with_capacity(matched.len() + 2);
    let animated = |values: &'a AnimatedValues| {
        let contents = if values.has_variables() { Contents::VARIABLES } else { Contents::default() };
        (!values.is_empty()).then_some(Step {
            source: Source::Animated(values),
            important: false,
            position: u32::MAX,
            contents,
        })
    };
    let step = |matched: &Matched<'a>, important| Step {
        source: Source::Block(matched.declarations),
        important,
        position: matched.priority.position(),
        contents: matched.contents,
    };
    out.extend(animated(transitions));
    let mut important: Vec<&Matched<'a>> = matched.iter().filter(|m| m.contents.has(Contents::IMPORTANT)).collect();
    important.sort_unstable_by_key(|m| std::cmp::Reverse(m.priority.important()));
    out.extend(important.into_iter().map(|m| step(m, true)));
    out.extend(animated(animations));
    let mut normal: Vec<&Matched<'a>> = matched.iter().filter(|m| m.contents.has(Contents::NORMAL)).collect();
    normal.sort_unstable_by_key(|m| std::cmp::Reverse(m.priority));
    out.extend(normal.into_iter().map(|m| step(m, false)));
    out
}

/// El estilo que resulta de unos bloques.
pub(super) fn compute(
    matched: &[Matched<'_>],
    animations: &AnimatedValues,
    transitions: &AnimatedValues,
    around: &Surroundings<'_>,
) -> ComputedStyle {
    let steps = steps(matched, animations, transitions);
    let (dependencies, copied) = (Cell::default(), Cell::default());
    let mut style = ComputedStyle::inheriting(around.parent);
    let declared = custom_winners(&steps);
    set_variables(&mut style, &declared, around, &dependencies, &copied);
    set_animated_variables(&mut style.variables, &steps, around.registry);

    let mut cascade = Cascade::new(&steps, around, &dependencies, &copied);
    if steps.iter().any(|step| step.contents.has(Contents::AXES)) {
        cascade.axes(&mut style);
    }
    cascade.apply(&mut style, &declared);
    style.restyled = is_control(&style) && takes_over(&cascade.by_author);
    cascade.note_margins(&mut style);
    style.dependencies = dependencies.get();
    style.stirring = animations.stirring().and(transitions.stirring());
    style
}

/// Pone en un estilo las variables del elemento: las que toma de su padre y las que declara.
pub(super) fn set_variables(
    style: &mut ComputedStyle,
    declared: &[(&Arc<str>, &CustomDeclaration)],
    around: &Surroundings<'_>,
    dependencies: &Cell<Dependencies>,
    copied: &Cell<usize>,
) {
    let parent = &around.parent.variables;
    let base = if parent.is_empty() {
        CustomProperties::initial(around.registry.values())
    } else {
        CustomProperties::inheriting(parent)
    };
    if declared.is_empty() {
        style.variables = base;
        return;
    }
    let attribute = |name: &str| attribute(around, dependencies, name);
    style.variables = resolve(declared, base, parent, &around.environment(&attribute, copied));
}

/// Calcula unas declaraciones sueltas, sin cascada, sobre el estilo de un elemento: las de un fotograma. Devuelve las propiedades que
/// tocan y el estilo que queda.
pub(crate) fn compute_block(
    block: &DeclarationBlock,
    base: &ComputedStyle,
    around: &Surroundings<'_>,
) -> (LonghandSet, ComputedStyle) {
    let contents = Contents::of(block);
    let steps = [Step { source: Source::Block(block), important: false, position: u32::MAX, contents }];
    let (dependencies, copied) = (Cell::default(), Cell::default());
    let mut style = base.clone();
    let declared = custom_winners(&steps);
    if !declared.is_empty() {
        let attribute = |name: &str| attribute(around, &dependencies, name);
        let environment = around.environment(&attribute, &copied);
        style.variables = resolve(&declared, base.variables.clone(), &around.parent.variables, &environment);
    }
    let mut cascade = Cascade::new(&steps, around, &dependencies, &copied);
    let touched = cascade.apply(&mut style, &declared);
    style.restyled |= is_control(&style) && takes_over(&cascade.by_author);
    cascade.note_margins(&mut style);
    style.dependencies = style.dependencies.union(dependencies.get().only(Dependencies::ANCHORS));
    (touched, style)
}

fn attribute(around: &Surroundings<'_>, dependencies: &Cell<Dependencies>, name: &str) -> Option<String> {
    dependencies.set(dependencies.get().union(Dependencies::ATTRIBUTES));
    (around.attribute)(name)
}

/// La declaración que gana en cada variable.
pub(super) fn custom_winners<'a>(steps: &[Step<'a>]) -> Vec<(&'a Arc<str>, &'a CustomDeclaration)> {
    let mut seen: HashSet<&'a str> = HashSet::default();
    let mut out = Vec::new();
    for (i, step) in steps.iter().enumerate().filter(|(_, step)| step.contents.has(Contents::VARIABLES)) {
        let Source::Block(block) = step.source else { continue };
        for declaration in block.declarations().iter().rev().filter(|d| d.important == step.important) {
            let Declared::Custom(name, value) = &declaration.property else { continue };
            if !seen.insert(name) {
                continue;
            }
            // Un `revert` busca más abajo; si no hay nada, es como no haber dicho nada.
            let mut bounds = Bounds::default();
            let mut found = Some((i, value));
            while let Some((at, CustomDeclaration::Wide(wide))) = found
                && bounds.revert(*wide, &steps[at])
            {
                found = custom_below(steps, name, at + 1, &bounds);
            }
            out.extend(found.map(|(_, value)| (name, value)));
        }
    }
    out
}

fn custom_below<'a>(
    steps: &[Step<'a>],
    name: &str,
    from: usize,
    bounds: &Bounds,
) -> Option<(usize, &'a CustomDeclaration)> {
    steps.iter().enumerate().skip(from).filter(|(_, step)| bounds.admit(step)).find_map(|(i, step)| {
        let Source::Block(block) = step.source else { return None };
        block.declarations().iter().rev().find_map(|declaration| match &declaration.property {
            Declared::Custom(own, value) if **own == *name && declaration.important == step.important => {
                Some((i, value))
            }
            _ => None,
        })
    })
}

/// Verdadero si los hijos toman esa variable.
fn inherits(registry: &Registry, name: &str) -> bool {
    registry.get(name).is_none_or(RegisteredProperty::inherits)
}

fn set_animated_variables(variables: &mut CustomProperties, steps: &[Step<'_>], registry: &Registry) {
    // Primero lo que menos manda, para que lo pise lo demás.
    for step in steps.iter().rev() {
        if let Source::Animated(values) = step.source {
            for (name, value) in values.variables() {
                variables.set(name, Some(value.clone()), inherits(registry, name));
            }
        }
    }
}

/// Propiedades que hay que calcular antes que las demás, porque de ellas dependen las unidades y los colores.
fn is_early(id: LonghandId) -> bool {
    id <= LonghandId::LineHeight || matches!(id, LonghandId::ColorScheme | LonghandId::Zoom)
}

pub(super) struct Cascade<'s, 'a> {
    steps: &'s [Step<'a>],
    around: &'s Surroundings<'s>,
    dependencies: &'s Cell<Dependencies>,
    /// Texto de variables que se ha copiado.
    copied: &'s Cell<usize>,
    /// Abreviadas con variables ya sustituidas: sus largas comparten el mismo texto, y basta con analizarlo una vez.
    expansions: Vec<(*const Unparsed, Vec<(LonghandId, DeclaredValue)>)>,
    /// Variables medidas en `em` con las que se quiere decir cuánto mide un `em`.
    cyclic: Vec<Arc<str>>,
    /// Propiedades en las que ha ganado la página.
    pub by_author: LonghandSet,
}

impl<'s, 'a> Cascade<'s, 'a> {
    pub fn new(
        steps: &'s [Step<'a>],
        around: &'s Surroundings<'s>,
        dependencies: &'s Cell<Dependencies>,
        copied: &'s Cell<usize>,
    ) -> Cascade<'s, 'a> {
        let (expansions, cyclic, by_author) = Default::default();
        Cascade { steps, around, dependencies, copied, expansions, cyclic, by_author }
    }

    /// Verdadero si las declaraciones de un paso pueden tocar esa propiedad física.
    fn may_set(&self, step: &Step<'_>, id: LonghandId) -> bool {
        self.around.accepted.is_none_or(|accepted| accepted.contains(id) || step.is_from_user_agent())
    }

    /// Lo que hay que hacer con una propiedad física, o `None` si nadie habla de ella.
    pub fn outcome_of(&mut self, style: &ComputedStyle, id: LonghandId) -> Option<Outcome<'a>> {
        let (winner, step) = self.below(id, style.axes(), 0, &Bounds::default())?;
        Some(self.resolve(style, id, style.axes(), winner, step))
    }

    /// Las propiedades físicas de las que habla alguien, y lo que gana en cada una con el paso en el que está.
    fn winners(&self, axes: Axes) -> (LonghandSet, Vec<(LonghandId, Winner<'a>, usize)>) {
        let mut seen = LonghandSet::default();
        let mut out = Vec::with_capacity(48);
        for (i, step) in self.steps.iter().enumerate() {
            let block = match step.source {
                Source::Block(block) => block,
                Source::Animated(values) => {
                    out.extend(
                        values
                            .longhands()
                            .filter(|(id, _)| seen.insert(*id))
                            .map(|(id, v)| (id, Winner::Computed(v, values), i)),
                    );
                    continue;
                }
            };
            for declaration in block.declarations().iter().rev().filter(|d| d.important == step.important) {
                match &declaration.property {
                    Declared::Longhand(id, value) => {
                        let physical = id.to_physical(axes);
                        if self.may_set(step, physical) && seen.insert(physical) {
                            out.push((physical, Winner::Declared(*id, value), i));
                        }
                    }
                    Declared::All(value) => {
                        let physical = LonghandId::ALL[..LonghandId::PHYSICAL_COUNT].iter();
                        let rest = physical.filter(|id| id.is_reset_by_all() && self.may_set(step, **id));
                        out.extend(
                            rest.filter(|id| seen.insert(**id)).map(|id| (*id, Winner::Declared(*id, value), i)),
                        );
                    }
                    Declared::Custom(..) => {}
                }
            }
        }
        (seen, out)
    }

    /// Lo que gana en una propiedad a partir de un paso y con unos límites.
    fn below(&self, id: LonghandId, axes: Axes, from: usize, bounds: &Bounds) -> Option<(Winner<'a>, usize)> {
        let admitted = |step: &Step<'a>| bounds.admit(step) && self.may_set(step, id);
        self.steps.iter().enumerate().skip(from).filter(|(_, step)| admitted(step)).find_map(|(i, step)| {
            let block = match step.source {
                Source::Block(block) => block,
                Source::Animated(values) => {
                    return values
                        .longhands()
                        .find(|(own, _)| *own == id)
                        .map(|(_, value)| (Winner::Computed(value, values), i));
                }
            };
            let mut candidates = block.declarations().iter().rev().filter(|d| d.important == step.important);
            candidates.find_map(|declaration| match &declaration.property {
                Declared::Longhand(own, value) if own.to_physical(axes) == id => {
                    Some((Winner::Declared(*own, value), i))
                }
                Declared::All(value) if id.is_reset_by_all() => Some((Winner::Declared(id, value), i)),
                _ => None,
            })
        })
    }

    /// Apunta qué márgenes son de la página.
    fn note_margins(&self, style: &mut ComputedStyle) {
        if self.around.quirks {
            style.authored_margins.top |= self.by_author.contains(LonghandId::MarginTop);
            style.authored_margins.bottom |= self.by_author.contains(LonghandId::MarginBottom);
        }
    }

    /// Calcula las tres propiedades de las que dependen los ejes, y con ellos a qué lado va cada propiedad lógica.
    fn axes(&mut self, style: &mut ComputedStyle) {
        let axes = style.axes();
        for id in [LonghandId::WritingMode, LonghandId::Direction, LonghandId::TextOrientation] {
            if let Some((winner, step)) = self.below(id, axes, 0, &Bounds::default()) {
                let outcome = self.resolve(style, id, axes, winner, step);
                // Son palabras: no hay nada que calcular con ellas.
                crate::context::with_absolute_context(|cx| self.store(style, id, &outcome, cx));
            }
        }
    }

    /// Sigue los `revert` y sustituye las variables hasta saber qué hacer.
    fn resolve(
        &mut self,
        style: &ComputedStyle,
        id: LonghandId,
        axes: Axes,
        winner: Winner<'a>,
        step: usize,
    ) -> Outcome<'a> {
        let mut bounds = Bounds::default();
        let mut current = Some((winner, step));
        while let Some((winner, step)) = current {
            match self.outcome(style, id, winner) {
                Ok(outcome) => {
                    if is_author(self.steps[step].position) {
                        self.by_author.insert(id);
                    }
                    return outcome;
                }
                Err(revert) => bounds.revert(revert, &self.steps[step]),
            };
            current = self.below(id, axes, step + 1, &bounds);
        }
        Outcome::Unset
    }

    /// Lo que manda hacer una declaración, o la palabra con la que dice que se mire más abajo.
    fn outcome(
        &mut self,
        style: &ComputedStyle,
        id: LonghandId,
        winner: Winner<'a>,
    ) -> Result<Outcome<'a>, WideKeyword> {
        let (own, value) = match winner {
            Winner::Computed(value, values) => {
                // La letra ya está puesta: es de lo primero que se calcula.
                return Ok(Outcome::Computed(values.at_font_size(id, value, style.font_size().px)));
            }
            Winner::Declared(own, value) => (own, value),
        };
        let wide = match value {
            DeclaredValue::Value(value) => return Ok(Outcome::Value(Cow::Borrowed(value))),
            DeclaredValue::Wide(wide) => *wide,
            DeclaredValue::Unparsed(unparsed) => match self.substitute(style, own, unparsed) {
                Some(DeclaredValue::Value(value)) => return Ok(Outcome::Value(Cow::Owned(value))),
                Some(DeclaredValue::Wide(wide)) => wide,
                // Si al sustituir no sale un valor correcto, ya es tarde para recuperar otra declaración.
                Some(DeclaredValue::Unparsed(_)) | None => return Ok(Outcome::Unset),
            },
        };
        match wide {
            WideKeyword::Initial => Ok(Outcome::Initial),
            WideKeyword::Inherit => Ok(Outcome::Inherit),
            WideKeyword::Unset => Ok(Outcome::Unset),
            revert => Err(revert),
        }
    }

    /// El valor de una propiedad que cita variables, ya analizado.
    fn substitute(&mut self, style: &ComputedStyle, id: LonghandId, unparsed: &Arc<Unparsed>) -> Option<DeclaredValue> {
        let address = Arc::as_ptr(unparsed);
        let find = |list: &[(LonghandId, DeclaredValue)]| {
            list.iter().find(|(own, _)| *own == id).map(|(_, value)| value.clone())
        };
        if let Some((_, values)) = self.expansions.iter().find(|(known, _)| *known == address) {
            return find(values);
        }
        let mut text = String::new();
        let around = self.around;
        let attribute = |name: &str| attribute(around, self.dependencies, name);
        let mut references = ElementReferences {
            variables: &style.variables,
            environment: around.environment(&attribute, self.copied),
            cyclic: (id == LonghandId::FontSize).then_some(&mut self.cyclic),
        };
        with_parser(&unparsed.text, |p| substitute(*p, &mut references, &mut text))?;
        let values = with_parser(&text, |p| match unparsed.shorthand {
            _ if let Some(wide) = wide_keyword(*p) => vec![(id, DeclaredValue::Wide(wide))],
            None => id.parse(p, &unparsed.cx).map(|value| (id, DeclaredValue::Value(value))).into_iter().collect(),
            Some(shorthand) => shorthand.parse(p, &unparsed.cx).unwrap_or_default(),
        });
        let own = find(&values);
        // Una palabra global vale para todas las largas, y cada una la vuelve a leer.
        if unparsed.shorthand.is_some() && !matches!(own, Some(DeclaredValue::Wide(_))) {
            self.expansions.push((address, values));
        }
        own
    }

    fn store(&self, style: &mut ComputedStyle, id: LonghandId, outcome: &Outcome<'_>, cx: &ComputeContext<'_>) {
        match outcome {
            Outcome::Value(value) => style.store(id, value, cx),
            Outcome::Computed(value) => style.restore(id, value, cx),
            Outcome::Initial if id == LonghandId::Color => {
                Arc::make_mut(&mut style.ink).color = AbsoluteColor::initial_text(cx.dark);
            }
            Outcome::Initial => style.copy_from(id, ComputedStyle::initial()),
            Outcome::Inherit | Outcome::Unset if let Some(outer) = self.around.highlight => style.copy_from(id, outer),
            Outcome::Unset if !id.is_inherited() => style.copy_from(id, ComputedStyle::initial()),
            Outcome::Inherit | Outcome::Unset => {
                if !id.is_inherited() {
                    cx.depend(Dependencies::PARENT);
                }
                style.copy_from(id, self.around.parent);
            }
        }
    }

    /// Calcula los valores que han ganado, en el orden que piden las unidades, y dice en qué propiedades ha ganado alguno. `declared` son
    /// las variables que declara el elemento, que ya están puestas.
    pub fn apply(&mut self, style: &mut ComputedStyle, declared: &[(&Arc<str>, &CustomDeclaration)]) -> LonghandSet {
        let around = self.around;
        let axes = style.axes();
        let (touched, winners) = self.winners(axes);
        let (mut early, late): (Vec<_>, Vec<_>) = winners.into_iter().partition(|(id, ..)| is_early(*id));
        // En la tabla van primero la familia y el tamaño, y al final el alto de línea.
        early.sort_unstable_by_key(|(id, ..)| *id);

        let initial = ComputedStyle::initial();
        let root_style = around.root.unwrap_or(initial);
        let load_root = || (around.metrics)(root_style);
        let root_font = basis(root_style, &load_root);
        let load_parent = || (around.metrics)(around.parent);
        let mut cx = ComputeContext {
            parent: around.parent,
            is_root: around.root.is_none(),
            body_color: *around.body.unwrap_or(around.parent).color(),
            monospace: false,
            quirks: around.quirks,
            font: basis(around.parent, &load_parent),
            root_font: &root_font,
            viewport: around.device.viewport,
            container: around.container,
            vertical: axes.vertical,
            device_pixel_ratio: around.device.device_pixel_ratio,
            dark: false,
            siblings: around.siblings,
            dependencies: self.dependencies,
        };
        let mut rest = early.as_slice();
        for id in [LonghandId::FontFamily, LonghandId::FontSize] {
            let mut copied_from = Some(around.parent);
            if let Some(((_, winner, step), after)) = rest.split_first().filter(|((own, ..), _)| *own == id) {
                rest = after;
                let outcome = self.resolve(style, id, axes, *winner, *step);
                self.store(style, id, &outcome, &cx);
                copied_from = match outcome {
                    Outcome::Inherit | Outcome::Unset => Some(around.parent),
                    Outcome::Initial => Some(initial),
                    Outcome::Value(_) | Outcome::Computed(_) => None,
                };
                for name in std::mem::take(&mut self.cyclic) {
                    let registered = &around.registry[&name];
                    let value = registered.fallback(&around.parent.variables).map(Arc::from);
                    style.variables.set(&name, value, registered.inherits());
                }
            }
            if id == LonghandId::FontSize
                && let Some(from) = copied_from
            {
                adjust_copied_size(style, from, around.quirks);
            }
            cx.monospace = style.font_family().is_only_monospace();
        }

        // Desde aquí `em` es el tamaño del propio elemento. Pedir medidas de una fuente es caro y casi nunca hace falta: se guarda lo
        // necesario para preparar, solo si alguien las pide, un estilo con lo que mira quien las busca.
        let metrics = |font: &Arc<FontGroup>, text: &Arc<TextGroup>| {
            (around.metrics)(&ComputedStyle { font: font.clone(), text: text.clone(), ..initial.clone() })
        };
        let size = style.font_size().px;
        let parent_line = cx.font.line_height;
        for (id, winner, step) in rest {
            let (font, text) = (style.font.clone(), style.text.clone());
            let load = || metrics(&font, &text);
            // `lh` en `line-height` es el del padre.
            let own = ComputeContext { font: FontBasis::new(size, parent_line, &load), root_font: &root_font, ..cx };
            let outcome = self.resolve(style, *id, axes, *winner, *step);
            self.store(style, *id, &outcome, &own);
        }

        let (font, text) = (style.font.clone(), style.text.clone());
        let load = || metrics(&font, &text);
        let own_font = basis(style, &load);
        let cx = ComputeContext {
            font: basis(style, &load),
            // En la raíz, `rem` es su propio tamaño salvo para decir cuál es ese tamaño.
            root_font: if cx.is_root { &own_font } else { &root_font },
            device_pixel_ratio: cx.device_pixel_ratio * around.outer_zoom * style.zoom(),
            dark: style.color_scheme().is_dark(around.device.dark),
            ..cx
        };
        compute_registered(&mut style.variables, declared, around.registry, &cx);
        style.variables.compact();
        for (id, winner, step) in late {
            let outcome = self.resolve(style, id, axes, winner, step);
            self.store(style, id, &outcome, &cx);
        }
        touched
    }
}

/// Al pasar de una familia corriente a `monospace`, o al revés, cambia el tamaño que se copia de otro estilo si nadie lo ha fijado.
fn adjust_copied_size(style: &mut ComputedStyle, from: &ComputedStyle, quirks: bool) {
    let monospace = style.font_family().is_only_monospace();
    if monospace != from.font_family().is_only_monospace() {
        let size = style.font_size().adjust_for_monospace(monospace, quirks);
        if size != *style.font_size() {
            Arc::make_mut(&mut style.font).font_size = size;
        }
    }
}

/// La base de las unidades relativas a la fuente de un estilo.
fn basis<'a>(style: &ComputedStyle, load: &'a dyn Fn() -> FontMetrics) -> FontBasis<'a> {
    let size = style.font_size().px;
    FontBasis::new(size, style.line_height().to_px(size), load)
}

/// Variables y atributos de un elemento.
struct ElementReferences<'a> {
    variables: &'a CustomProperties,
    environment: Environment<'a>,
    /// Si es para el tamaño de letra, dónde apuntar las que dependen de él.
    cyclic: Option<&'a mut Vec<Arc<str>>>,
}

impl References for ElementReferences<'_> {
    fn variable(&mut self, name: &str, _: u16) -> Option<&str> {
        let value = self.environment.variable(name, self.variables)?;
        if let (Some(cyclic), Some(registered)) = (&mut self.cyclic, self.environment.registry.get(name))
            && registered.measures_font(value)
        {
            cyclic.push(registered.name.clone());
            return None;
        }
        Some(value)
    }

    fn attribute(&mut self, name: &str) -> Option<String> {
        self.environment.attribute(name)
    }

    fn media(&self, media: &MediaList) -> bool {
        media.matches(self.environment.device)
    }
}
