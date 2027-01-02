//! Lo que se ve con su nombre como si fuera una propiedad: `window.miId`, `document.miFormulario` y `formulario.campo` (HTML §7.2.2.3, §3.1.7 y §4.10.3).
//!
//! Son tres maneras de hacer lo mismo, porque lo que cuesta cada una es distinto:
//! - **La ventana** tiene sus nombres en un objeto aparte, detrás de `Window.prototype`. Solo se llega a él con lo que no tiene nadie más, así que se busca
//!   cada vez.
//! - **El documento** tapa con ellos lo suyo, y de él se lee sin parar. Como en Chromium, cada nombre es una propiedad de verdad que se pone cuando aparece el
//!   primer elemento y se quita con el último: leer lo demás no cuesta nada.
//! - **Un formulario** también, pero sus campos cambian más y casi nadie los lee así. Se busca cada vez, y lo que no es un campo se recuerda hasta que pueda
//!   haber otros (`NamedAccess::knows`).

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use faro_base::hash::HashMap;
use faro_dom::{Document, Mutation, NodeId, names};
use faro_js::{
    Attrs, Context, Forker, IndexedAccess, InternalMethods, JsResult, JsString, KnowsName, NamedAccess, NativeData,
    Object, Property, PropertyKey, Value, WeakObject,
};

use super::list::{Source, collection, node_list};
use super::proxy::{behind, child_of, is_remote, window_of};
use super::target::Target;
use super::world::{World, world};
use crate::fields;

const ORDINARY: InternalMethods = InternalMethods::ORDINARY;

/// Los elementos con un nombre, o nada: si hay varios, una lista que los sigue, siempre la misma mientras alguien la tenga.
fn elements(ctx: &mut Context, found: &[NodeId], kind: char, name: &str, source: fn(String) -> Source) -> Value {
    let world = world(ctx);
    match *found {
        [] => Value::Undefined,
        [one] => world.object(ctx, one).into(),
        _ => {
            let key = format!("{kind}{name}");
            if let Some(known) = world.named_lists.borrow().get(&key).and_then(WeakObject::upgrade) {
                return known.into();
            }
            let list = collection(ctx, world.root(), source(name.to_owned()));
            if let Some(list) = list.as_object() {
                world.named_lists.borrow_mut().insert(key, list.downgrade());
            }
            list
        }
    }
}

// ---------------------------------------------------------------------- la ventana

/// El objeto que hay entre `Window.prototype` y `EventTarget.prototype`.
struct WindowNames;

faro_js::no_trace!(WindowNames);

impl NativeData for WindowNames {
    fn class_name(&self) -> &'static str {
        "WindowProperties"
    }

    fn methods(&self) -> Option<&'static InternalMethods> {
        static METHODS: InternalMethods = InternalMethods {
            get_own_property: |ctx, object, key| ctx.at_home(object, |ctx| window_property(ctx, object, key)),
            define_own_property: |_, _, _, _| Ok(false),
            // Quien hereda de él sí puede: `window.miId = 1` crea una variable que lo tapa.
            set: |ctx, object, key, value, receiver| {
                let is_own = receiver.as_object().is_some_and(|receiver| receiver.ptr_eq(object));
                if is_own { Ok(false) } else { (ORDINARY.set)(ctx, object, key, value, receiver) }
            },
            delete: |_, _, _| Ok(false),
            own_keys: |_, _| Ok(Vec::new()),
            prevent_extensions: |_, _| Ok(false),
            set_prototype_of: |ctx, object, proto| Ok(object.prototype(ctx)? == proto),
            ..ORDINARY
        };
        Some(&METHODS)
    }

    fn fork(&self, _: &mut Forker) -> Option<Rc<dyn NativeData>> {
        Some(Rc::new(WindowNames))
    }
}

fn window_property(ctx: &mut Context, object: &Object, key: &PropertyKey) -> JsResult<Option<Property>> {
    let Some(name) = key.as_string() else { return (ORDINARY.get_own_property)(ctx, object, key) };
    if let Some(proto) = object.prototype(ctx)?
        && proto.has_property(ctx, key)?
    {
        return Ok(None);
    }
    let (world, name) = (world(ctx), name.to_std_string());
    let value = match child_of(&world.place.frame, &name) {
        Some(child) => window_of(ctx, &child),
        None => {
            let found = world.read(|d| d.elements_named(&name));
            elements(ctx, &found, 'w', &name, Source::Window)
        }
    };
    let attrs = Attrs::WRITABLE.with(Attrs::CONFIGURABLE);
    Ok((!value.is_undefined()).then(|| Property::data(value, attrs)))
}

/// Lo crea, con el prototipo que se le dé.
pub(super) fn window_names(ctx: &mut Context, proto: &Object) -> JsResult<Object> {
    let object = ctx.new_object_with(proto, WindowNames);
    let tag = faro_js::ToKey::to_key(faro_js::WellKnownSymbol::ToStringTag, ctx);
    let name = Property::data("WindowProperties", Attrs::CONFIGURABLE);
    (ORDINARY.define_own_property)(ctx, &object, &tag, name.into())?;
    Ok(object)
}

/// Prepara el objeto de la ventana. Cuando ya está todo puesto en él: así definirlo no da el rodeo.
pub(super) fn prepare_window(ctx: &Context) {
    ctx.global().set_methods(&WINDOW);
}

/// `document` es lo que más se lee de la ventana, así que se guarda como un valor corriente. Quien pregunta cómo es ve lo que manda la norma: un `get`
/// que no se puede cambiar.
static WINDOW: InternalMethods = InternalMethods {
    get_own_property: |ctx, window, key| {
        let own = (ORDINARY.get_own_property)(ctx, window, key)?;
        if !own.as_ref().is_some_and(|own| is_document(key, own)) {
            return Ok(own);
        }
        let get = ctx.at_home(window, |ctx| world(ctx).hook_function("document"));
        Ok(Some(Property::Accessor { get, set: None, attrs: Attrs::ENUMERABLE }))
    },
    define_own_property: |ctx, window, key, new| {
        let is_document = key.as_string().is_some_and(|name| name == "document")
            && (ORDINARY.get_own_property)(ctx, window, key)?.is_some_and(|own| is_document(key, &own));
        if is_document {
            let get = ctx.at_home(window, |ctx| world(ctx).hook_function("document"));
            let is_same = new.value.is_none()
                && new.writable.is_none()
                && new.get.is_none_or(|new| new == get)
                && new.set.is_none_or(|new| new.is_none());
            return Ok(is_same && new.enumerable != Some(false) && new.configurable != Some(true));
        }
        (ORDINARY.define_own_property)(ctx, window, key, new)
    },
    ..ORDINARY
};

fn is_document(key: &PropertyKey, own: &Property) -> bool {
    // Casi todas las demás se pueden cambiar: ni se mira cómo se llaman.
    matches!(own, Property::Data { attrs, .. } if !attrs.is_configurable())
        && key.as_string().is_some_and(|name| name == "document")
}

/// Lo que da ese `get`, según con qué se llame: la ventana de donde sale, o la que se le diga.
pub(super) fn document_of(ctx: &mut Context, this: &Value) -> JsResult {
    let window = match this.as_object() {
        Some(object) => behind(object),
        None if this.is_nullish() => ctx.global(),
        None => return Err(ctx.type_error("Illegal invocation")),
    };
    if is_remote(&window) {
        // Le responde su fachada, que es la que dice que no.
        return window.get(ctx, "document");
    }
    if ctx.at_home(&window, |ctx| ctx.global()) != window {
        return Err(ctx.type_error("Illegal invocation"));
    }
    let key = faro_js::ToKey::to_key("document", ctx);
    match (ORDINARY.get_own_property)(ctx, &window, &key)? {
        Some(Property::Data { value, .. }) => Ok(value),
        _ => Ok(Value::Undefined),
    }
}

// ---------------------------------------------------------------------- el documento

/// Las propiedades de los nombres tienen dentro una función, para dar lo que haya en cada momento, pero por fuera son un valor corriente que no se deja
/// cambiar.
static DOCUMENT: InternalMethods = InternalMethods {
    get_own_property: |ctx, object, key| {
        let own = (ORDINARY.get_own_property)(ctx, object, key)?;
        let Some(name) = own.as_ref().and_then(|own| shown_name(ctx, object, key, own)) else { return Ok(own) };
        let value = ctx.at_home(object, |ctx| shown(ctx, &name));
        Ok(Some(Property::data(value, Attrs::ALL)))
    },
    define_own_property: |ctx, object, key, description| {
        let own = (ORDINARY.get_own_property)(ctx, object, key)?;
        if own.is_some_and(|own| shown_name(ctx, object, key, &own).is_some()) {
            return Ok(true);
        }
        (ORDINARY.define_own_property)(ctx, object, key, description)
    },
    ..ORDINARY
};

/// El nombre que es una clave, si esa propiedad es de las que se ponen por él.
fn shown_name(ctx: &mut Context, document: &Object, key: &PropertyKey, own: &Property) -> Option<String> {
    let name = key.as_string().filter(|_| matches!(own, Property::Accessor { .. }))?.to_std_string();
    ctx.at_home(document, |ctx| world(ctx).shown_names.borrow().contains(&*name)).then_some(name)
}

/// Lo que es `document.nombre`. De un marco se ve su ventana.
fn shown(ctx: &mut Context, name: &str) -> Value {
    let world = world(ctx);
    let found = world.read(|d| d.elements_shown_as(name));
    if let [one] = *found
        && let Some(frame) = world.place.frame.children.borrow().iter().find(|child| child.owner.get() == Some(one))
    {
        return window_of(ctx, &frame.clone());
    }
    elements(ctx, &found, 'd', name, Source::Document)
}

/// Prepara el objeto del documento para llevar los nombres.
pub(super) fn prepare_document(document: &Object) {
    document.set_methods(&DOCUMENT);
}

/// Pone al día los que se ven como `document.nombre`.
pub(super) fn update_document(ctx: &mut Context, world: &Rc<World>) {
    let changes = world.core.borrow_mut().document.take_shown_changes();
    if changes.is_empty() {
        return;
    }
    let document = world.object(ctx, world.root());
    for name in changes {
        let key = faro_js::ToKey::to_key(&*name, ctx);
        let own = (ORDINARY.get_own_property)(ctx, &document, &key).ok().flatten();
        let is_ours = matches!(&own, Some(Property::Accessor { .. })) && world.shown_names.borrow().contains(&name);
        let is_shown = world.read(|d| d.is_shown(&name));
        if is_shown == is_ours {
            continue;
        }
        if !is_shown {
            world.shown_names.borrow_mut().remove(&name);
            let _ = (ORDINARY.delete)(ctx, &document, &key);
            continue;
        }
        let text = name.to_string();
        let get = ctx.new_closure(&format!("get {name}"), 0, move |ctx, _, _| Ok(shown(ctx, &text)));
        // Escribir en ellas no hace nada, y tampoco es un error.
        let set = ctx.new_closure(&format!("set {name}"), 1, |_, _, _| Ok(Value::Undefined));
        let attrs = Attrs::ENUMERABLE.with(Attrs::CONFIGURABLE);
        let property = Property::Accessor { get: Some(get), set: Some(set), attrs };
        // Una de la página con ese nombre se pierde, como en Chromium. `location` no se puede tapar.
        if let Ok(true) = (ORDINARY.define_own_property)(ctx, &document, &key, property.into()) {
            world.shown_names.borrow_mut().insert(name);
        }
    }
}

// ---------------------------------------------------------------------- los formularios

/// Lo que lleva de más un formulario.
pub(super) struct FormNames {
    world: Weak<World>,
    /// Sus campos, sus imágenes y la versión del documento para la que valen.
    known: RefCell<Option<(u64, Rc<Fields>)>>,
    /// Los nombres por los que ya se ha llegado a un campo: le siguen sirviendo aunque se llame de otra manera («past names map»).
    past: RefCell<HashMap<String, NodeId>>,
    /// Está entre los que hay que avisar si cambian sus campos: alguien ha recordado algo de él desde la última vez.
    is_waiting: Cell<bool>,
    /// Las listas de los que comparten nombre.
    lists: RefCell<HashMap<String, WeakObject>>,
}

struct Fields {
    controls: Vec<NodeId>,
    images: Vec<NodeId>,
}

/// Lo que es para un formulario algo suyo.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Control,
    /// Se llega a ella por su nombre si no hay ningún campo que se llame igual.
    Image,
}

fn part(document: &Document, node: NodeId) -> Option<Part> {
    let known = [
        &names::BUTTON,
        &names::FIELDSET,
        &names::INPUT,
        &names::OBJECT,
        &names::OUTPUT,
        &names::SELECT,
        &names::TEXTAREA,
    ];
    let name = document.html_name(node)?;
    if *name == names::IMG {
        return Some(Part::Image);
    }
    // Los botones con una imagen no cuentan.
    let is_control = known.contains(&name) && !(*name == names::INPUT && fields::input_type(document, node) == "image");
    is_control.then_some(Part::Control)
}

/// Los campos de un formulario, en orden: los que lleva dentro y los que lo nombran con `form`. Aparte, sus imágenes. Recorre todo su árbol.
fn find_fields(document: &Document, form: NodeId) -> Fields {
    let mut fields = Fields { controls: Vec::new(), images: Vec::new() };
    for node in document.descendants(document.tree_root(form)) {
        let Some(part) = part(document, node).filter(|_| document.form_owner(node) == Some(form)) else { continue };
        match part {
            Part::Control => fields.controls.push(node),
            Part::Image => fields.images.push(node),
        }
    }
    fields
}

/// Solo los campos.
pub(super) fn form_controls(document: &Document, form: NodeId) -> Vec<NodeId> {
    find_fields(document, form).controls
}

fn is_called(document: &Document, node: NodeId, name: &str) -> bool {
    !name.is_empty() && [names::ID, names::NAME].iter().any(|attribute| document.attr(node, attribute) == Some(name))
}

/// Los que se llaman así: sus campos o, si no hay ninguno, sus imágenes. Se pregunta cada vez que la página usa algo de un formulario y la página ha
/// cambiado, así que solo se recorre su árbol, con `fields`, si no es el del documento: esos suelen ser pequeños.
fn fields_called_with(
    document: &Document,
    form: NodeId,
    name: &str,
    fields: impl FnOnce() -> Rc<Fields>,
) -> Vec<NodeId> {
    let pick = |all: &[NodeId]| all.iter().copied().filter(|n| is_called(document, *n, name)).collect::<Vec<_>>();
    let (controls, images) = match document.form_parts_named(form, name) {
        Some(all) => {
            let of = |wanted| all.iter().copied().filter(|node| part(document, *node) == Some(wanted)).collect();
            (of(Part::Control), of(Part::Image))
        }
        None => {
            let fields = fields();
            (pick(&fields.controls), pick(&fields.images))
        }
    };
    if controls.is_empty() { images } else { controls }
}

/// Los de una lista de campos del mismo nombre, para las que siguen al documento. La de arriba es el formulario.
pub(super) fn fields_called(document: &Document, form: NodeId, name: &str) -> Vec<NodeId> {
    fields_called_with(document, form, name, || Rc::new(find_fields(document, form)))
}

impl FormNames {
    pub fn new(world: &Rc<World>) -> FormNames {
        FormNames {
            world: Rc::downgrade(world),
            known: RefCell::default(),
            past: RefCell::default(),
            is_waiting: Cell::new(false),
            lists: RefCell::default(),
        }
    }

    fn fields(&self, document: &Document, form: NodeId) -> Rc<Fields> {
        let version = document.version();
        if let Some((_, fields)) = self.known.borrow().as_ref().filter(|(of, _)| *of == version) {
            return fields.clone();
        }
        let fields = Rc::new(find_fields(document, form));
        *self.known.borrow_mut() = Some((version, fields.clone()));
        fields
    }

    /// Los que se llaman así ahora.
    fn called(&self, document: &Document, form: NodeId, name: &str) -> Vec<NodeId> {
        fields_called_with(document, form, name, || self.fields(document, form))
    }

    /// Que le avisen la próxima vez que puedan cambiar sus campos.
    fn wait(&self, world: &World, object: &Object) {
        if !self.is_waiting.replace(true) {
            world.forms.borrow_mut().push(object.downgrade());
        }
    }

    /// El que se llamaba así, si sigue siendo suyo.
    fn formerly(&self, document: &Document, form: NodeId, name: &str) -> Option<NodeId> {
        let node = *self.past.borrow().get(name)?;
        (document.form_owner(node) == Some(form)).then_some(node)
    }
}

/// Hace algo con los nombres de un formulario, en el documento en el que esté.
fn with_form<T>(object: &Object, action: impl FnOnce(&World, &FormNames, NodeId) -> T) -> Option<T> {
    let target = object.data::<Target>()?;
    let node = target.node()?;
    target.with_form(|form| Some(action(&*form.world.upgrade()?, form, node)))
}

/// Cuántos campos tiene. Nada si no es un formulario.
pub(super) fn control_count(object: &Object) -> Option<u32> {
    with_form(object, |world, form, node| world.read(|d| form.fields(d, node).controls.len() as u32))
}

/// Un campo por su puesto.
fn control_at(ctx: &mut Context, object: &Object, index: u32) -> Option<Object> {
    let found = with_form(object, |world, form, node| {
        world.read(|d| form.fields(d, node).controls.get(index as usize).copied())
    });
    let node = found??;
    Some(world(ctx).object(ctx, node))
}

/// Lo que es `formulario.nombre`, sin contar lo que se llamó así.
fn called(ctx: &mut Context, object: &Object, name: &str) -> JsResult<Option<Value>> {
    let found = with_form(object, |world, form, node| world.read(|d| form.called(d, node, name))).unwrap_or_default();
    match *found {
        [] => Ok(None),
        [one] => Ok(Some(world(ctx).object(ctx, one).into())),
        _ => {
            let known = with_form(object, |_, form, _| form.lists.borrow().get(name).and_then(WeakObject::upgrade));
            if let Some(list) = known.flatten() {
                return Ok(Some(list.into()));
            }
            let Some(form) = object.data::<Target>().and_then(|target| target.node()) else { return Ok(None) };
            let list = node_list(ctx, form, Source::Fields(name.to_owned()));
            let list = world(ctx).hook(ctx, "radioList", &[list])?;
            if let Some(list) = list.as_object() {
                with_form(object, |_, form, _| form.lists.borrow_mut().insert(name.to_owned(), list.downgrade()));
            }
            Ok(Some(list))
        }
    }
}

/// `formulario.elements.namedItem(nombre)`
pub(super) fn control_called(ctx: &mut Context, object: &Object, name: &str) -> JsResult {
    // Las imágenes no son campos.
    let is_control = with_form(object, |world, form, node| {
        world.read(|d| form.called(d, node, name).first().is_some_and(|first| part(d, *first) == Some(Part::Control)))
    });
    let found = if is_control == Some(true) { called(ctx, object, name)? } else { None };
    Ok(found.unwrap_or(Value::Null))
}

pub(super) static FORM_FIELDS: IndexedAccess = IndexedAccess {
    length: |_, form| Ok(control_count(form).unwrap_or(0)),
    get: |ctx, form, index| Ok(control_at(ctx, form, index).map_or(Value::Undefined, Value::from)),
    set: None,
};

const KNOWS: KnowsName = |object, name| {
    let name = name.to_std_string();
    let knows = with_form(object, |world, form, node| {
        // Lo que se conteste se va a recordar.
        form.wait(world, object);
        world.read(|d| !form.called(d, node, &name).is_empty() || form.formerly(d, node, &name).is_some())
    });
    knows == Some(true)
};

pub(super) static FORM_NAMES: NamedAccess = NamedAccess {
    // No salen al preguntar qué propiedades tiene.
    names: |_, _| Ok(Vec::new()),
    get: |ctx, object, name: &JsString| {
        let name = name.to_std_string();
        let Some(found) = called(ctx, object, &name)? else {
            let former = with_form(object, |world, form, node| world.read(|d| form.formerly(d, node, &name)));
            return Ok(former.flatten().map(|node| world(ctx).object(ctx, node).into()));
        };
        if let Some(node) = super::as_node(ctx, &found) {
            with_form(object, |world, form, _| {
                form.wait(world, object);
                form.past.borrow_mut().insert(name, node);
            });
        }
        Ok(Some(found))
    },
    set: None,
    handles: |_| true,
    // Ni hace nada ni es un error.
    delete: Some(|_, _, _| Ok(())),
    overrides: true,
    knows: Some(KNOWS),
    enumerable: false,
};

/// Puede haber cambiado qué campos tiene alguno de los formularios de los que se recuerda algo.
pub(super) fn note_forms(world: &World, mutations: &[Mutation]) {
    if world.forms.borrow().is_empty() {
        return;
    }
    let matters = |mutation: &Mutation| match mutation {
        Mutation::Children { added, removed, .. } => {
            world.read(|d| added.iter().chain(removed).any(|node| d.element(*node).is_some()))
        }
        Mutation::Attribute { name, .. } => [names::ID, names::NAME, names::FORM, names::TYPE].contains(name),
        Mutation::Text { .. } | Mutation::Shadow { .. } => false,
    };
    if mutations.iter().any(matters) {
        forms_changed(world);
    }
}

/// Lo mismo, sin mirar nada. Casi siempre hay muchos más formularios que formularios que alguien esté mirando: solo se avisa a estos, y una vez.
pub(super) fn forms_changed(world: &World) {
    world.forms.borrow_mut().retain(|form| {
        let Some(form) = form.upgrade() else { return false };
        form.names_changed();
        // El campo que se va pierde los nombres que tuvo, aunque luego vuelva.
        let has_past = with_form(&form, |world, own, node| {
            let mut past = own.past.borrow_mut();
            past.retain(|_, field| world.read(|d| d.form_owner(*field) == Some(node)));
            own.is_waiting.set(!past.is_empty());
            !past.is_empty()
        });
        has_past == Some(true)
    });
}
