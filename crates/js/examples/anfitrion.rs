//! Un anfitrión completo en miniatura: todo lo que un navegador le pide al motor, en un archivo.
//!
//! ```sh
//! cargo run -p faro-js --example anfitrion
//! ```
//!
//! Hay un documento con nodos que viven en Rust, y JavaScript los ve como objetos `Node` y `Element`, con herencia,
//! sucesos, una lista viva (`childNodes`), un almacén de nombres (`dataset`) y atributos como `onclick`. Hay
//! temporizadores, una «red» que responde más tarde y sirve módulos, y un bucle de sucesos que lo mueve todo. Se ve qué
//! pasa cuando algo va mal: un error que nadie captura, una promesa rechazada sin atender y un programa que no acaba. Y al
//! final, cómo desaparece de la memoria un trozo de documento que ya no usa nadie.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::rc::Rc;

use faro_js::{
    Args, Attrs, ConsoleLevel, Context, HandlerSource, Host, IndexedAccess, JsResult, JsString, ModuleRequest,
    NamedAccess, NativeData, Object, PromiseResolver, Property, Script, Trace, Tracer, Value, WeakObject,
    WellKnownSymbol,
};

// ---------------------------------------------------------------------- el anfitrión

/// Los archivos que existen en la «red».
const SITE: &[(&str, &str)] = &[
    (
        "https://faro.test/principal.mjs",
        "import { total } from './suma.mjs';
         import config from './config.json' with { type: 'json' };
         console.log('módulo', total(1, 2, 3), config.titulo, import.meta.url);
         const { default: tarde } = await import('./tarde.mjs');
         console.log(tarde);",
    ),
    ("https://faro.test/suma.mjs", "export const total = (...n) => n.reduce((a, b) => a + b, 0);"),
    ("https://faro.test/config.json", r#"{ "titulo": "Faro" }"#),
    ("https://faro.test/tarde.mjs", "export default `cargado con import()`;"),
    ("https://faro.test/datos.txt", "tres tristes tigres"),
];

/// Lo que se le pide a la red y aún no ha contestado.
enum Pending {
    Module(ModuleRequest),
    Text(String, PromiseResolver),
}

/// Un temporizador: cuándo toca, en milisegundos, y qué hay que llamar.
struct Timer {
    id: u32,
    callback: Object,
    args: Vec<Value>,
}

/// Los servicios que da al motor quien lo aloja. Todo lo que cambia está en celdas: el motor lo tiene por un `Rc`.
#[derive(Default)]
struct Browser {
    /// Lo que se ha escrito en la consola.
    output: RefCell<Vec<String>>,
    network: RefCell<VecDeque<Pending>>,
    /// Por orden de hora y, a la misma hora, de llegada.
    timers: RefCell<BTreeMap<(u64, u32), Timer>>,
    now: Cell<u64>,
    last_id: Cell<u32>,
    /// Consultas de [`Host::should_stop`] que quedan antes de cortar el programa en marcha.
    patience: Cell<u32>,
}

impl Browser {
    fn write(&self, line: String) {
        self.output.borrow_mut().push(line);
    }
}

impl Host for Browser {
    fn console(&self, ctx: &mut Context, level: ConsoleLevel, args: &[Value]) -> JsResult<()> {
        let mark = if level == ConsoleLevel::Error { "[error] " } else { "" };
        let text = ctx.format_log(args)?;
        self.write(format!("{mark}{text}"));
        Ok(())
    }

    fn uncaught_error(&self, ctx: &mut Context, error: &Value) {
        // Lo mismo que recibe `window.onerror`.
        let place = ctx.error_location(error).map(|at| format!("{}:{}:{}", at.name, at.line, at.column));
        let text = error.to_std_string(ctx).unwrap_or_default();
        self.write(format!("[sin capturar] {text} en {}", place.unwrap_or_default()));
    }

    fn unhandled_rejection(&self, ctx: &mut Context, _: &Object, reason: &Value) {
        let text = reason.to_std_string(ctx).unwrap_or_default();
        self.write(format!("[promesa sin atender] {text}"));
    }

    fn should_stop(&self, _: &mut Context) -> bool {
        // Un navegador de verdad miraría el reloj, o si alguien ha pulsado «detener la página».
        self.patience.set(self.patience.get().saturating_sub(1));
        self.patience.get() == 0
    }

    fn resolve_module(&self, ctx: &mut Context, specifier: &str, _: Option<&str>) -> JsResult<String> {
        match specifier.strip_prefix("./") {
            Some(name) => Ok(format!("https://faro.test/{name}")),
            None if specifier.starts_with("https:") => Ok(specifier.to_owned()),
            None => Err(ctx.type_error(format!("Failed to resolve module specifier '{specifier}'"))),
        }
    }

    fn load_module(&self, _: &mut Context, request: ModuleRequest) {
        // No se contesta ahora: el bucle de sucesos lo hará cuando «llegue» de la red.
        self.network.borrow_mut().push_back(Pending::Module(request));
    }
}

// ---------------------------------------------------------------------- el documento

type NodeId = usize;

/// Un nodo tal como lo guarda el documento. No sabe nada de JavaScript.
#[derive(Default)]
struct NodeRecord {
    tag: Option<String>,
    text: String,
    parent: Option<NodeId>,
    children: Vec<NodeId>,
    data: BTreeMap<String, String>,
}

/// El documento. Está en el contexto como estado del anfitrión, y desde cualquier función nativa se llega a él.
///
/// Para no alargar el ejemplo, un nodo que ya no usa nadie sigue ocupando su sitio en `nodes`.
#[derive(Default)]
struct Document {
    nodes: RefCell<Vec<NodeRecord>>,
    /// El objeto de JavaScript de cada nodo que ya tiene uno: pedir dos veces el mismo nodo da el mismo objeto. La
    /// referencia es débil, porque esta tabla no debe ser lo que mantenga vivo a un nodo olvidado.
    objects: RefCell<HashMap<NodeId, WeakObject>>,
}

impl Document {
    fn create(&self, tag: Option<&str>, text: &str) -> NodeId {
        let mut nodes = self.nodes.borrow_mut();
        nodes.push(NodeRecord { tag: tag.map(str::to_owned), text: text.to_owned(), ..NodeRecord::default() });
        nodes.len() - 1
    }

    fn text_of(&self, id: NodeId) -> String {
        let nodes = self.nodes.borrow();
        let children = nodes[id].children.clone();
        let own = nodes[id].text.clone();
        drop(nodes);
        children.into_iter().fold(own, |text, child| text + &self.text_of(child))
    }

    fn append(&self, parent: NodeId, child: NodeId) {
        let mut nodes = self.nodes.borrow_mut();
        nodes[child].parent = Some(parent);
        nodes[parent].children.push(child);
    }
}

fn document(ctx: &Context) -> Rc<Document> {
    ctx.state::<Document>().expect("se crea antes de ejecutar nada")
}

/// Lo que lleva dentro el objeto de un nodo.
struct NodeHandle {
    id: NodeId,
    /// Las funciones que esperan sus sucesos.
    listeners: RefCell<Vec<(String, Object)>>,
    /// Los objetos de su padre y de sus hijos. Gracias a ellos, mientras alguien use un nodo cualquiera vive el árbol entero,
    /// con las propiedades y las funciones que le hayan puesto.
    relatives: RefCell<HashMap<NodeId, Object>>,
}

impl NodeHandle {
    fn new(id: NodeId) -> NodeHandle {
        NodeHandle { id, listeners: RefCell::default(), relatives: RefCell::default() }
    }
}

impl Trace for NodeHandle {
    // Padres e hijos se apuntan entre sí, y una función que espera un suceso suele capturar al propio nodo. Son ciclos, y el
    // recolector solo puede deshacerlos si sabe que existen.
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.listeners.borrow().iter().for_each(|(_, listener)| listener.trace(tracer));
        self.relatives.trace(tracer);
    }
}

impl NativeData for NodeHandle {
    fn class_name(&self) -> &'static str {
        "Node"
    }
}

fn handle(object: &Object) -> Rc<NodeHandle> {
    object.data::<NodeHandle>().expect("solo se llama con objetos de nodos")
}

/// El objeto de un nodo: el que ya tuviera, o uno nuevo con el prototipo de su clase.
fn node_object(ctx: &mut Context, id: NodeId) -> Object {
    let document = document(ctx);
    if let Some(object) = document.objects.borrow().get(&id).and_then(WeakObject::upgrade) {
        return object;
    }
    let (is_element, parent) = {
        let node = &document.nodes.borrow()[id];
        (node.tag.is_some(), node.parent)
    };
    let prototypes = ctx.state::<Prototypes>().expect("se guardan al definir las clases");
    let proto = if is_element { &prototypes.element } else { &prototypes.text };
    let object = ctx.new_object_with(proto, NodeHandle::new(id));
    document.objects.borrow_mut().insert(id, object.downgrade());
    if let Some(parent) = parent {
        let parent = node_object(ctx, parent);
        relate(&parent, &object);
    }
    object
}

fn relate(parent: &Object, child: &Object) {
    let (above, below) = (handle(parent), handle(child));
    above.relatives.borrow_mut().insert(below.id, child.clone());
    below.relatives.borrow_mut().insert(above.id, parent.clone());
}

/// Quita un nodo de donde esté.
fn detach(ctx: &mut Context, child: &Object) {
    let id = handle(child).id;
    let document = document(ctx);
    let Some(parent) = document.nodes.borrow_mut()[id].parent.take() else { return };
    document.nodes.borrow_mut()[parent].children.retain(|&other| other != id);
    let parent = node_object(ctx, parent);
    // Lo que se saca de las tablas se suelta después de devolver los préstamos.
    let removed = (handle(&parent).relatives.borrow_mut().remove(&id), handle(child).relatives.borrow_mut().clear());
    drop(removed);
}

/// Los prototipos de las clases que comparten [`NodeHandle`].
struct Prototypes {
    text: Object,
    element: Object,
}

/// `childNodes`: una lista viva, que se lee por índice.
struct ChildList(NodeId);
faro_js::no_trace!(ChildList);

impl NativeData for ChildList {
    fn class_name(&self) -> &'static str {
        "NodeList"
    }

    fn indexed(&self) -> Option<&'static IndexedAccess> {
        static ACCESS: IndexedAccess = IndexedAccess {
            length: |ctx, list| Ok(children_of(ctx, list).len() as u32),
            get: |ctx, list, index| {
                let id = children_of(ctx, list)[index as usize];
                Ok(node_object(ctx, id).into())
            },
            set: None,
        };
        Some(&ACCESS)
    }
}

fn children_of(ctx: &Context, list: &Object) -> Vec<NodeId> {
    list.data::<ChildList>().map_or_else(Vec::new, |list| document(ctx).nodes.borrow()[list.0].children.clone())
}

/// `dataset`: se lee, se escribe y se borra por nombre.
struct Dataset(NodeId);
faro_js::no_trace!(Dataset);

impl NativeData for Dataset {
    fn class_name(&self) -> &'static str {
        "DOMStringMap"
    }

    fn named(&self) -> Option<&'static NamedAccess> {
        static ACCESS: NamedAccess = NamedAccess {
            names: |ctx, set| with_data(ctx, set, |data| data.keys().map(|name| JsString::new(name)).collect()),
            get: |ctx, set, name| {
                with_data(ctx, set, |data| data.get(&name.to_std_string()).map(|text| Value::from(text.as_str())))
            },
            set: Some(|ctx, set, name, value| {
                let text = value.to_std_string(ctx)?;
                with_data(ctx, set, |data| drop(data.insert(name.to_std_string(), text)))
            }),
            delete: Some(|ctx, set, name| with_data(ctx, set, |data| drop(data.remove(&name.to_std_string())))),
            handles: |_| true,
            overrides: true,
            knows: None,
            enumerable: true,
        };
        Some(&ACCESS)
    }
}

fn with_data<T>(
    ctx: &mut Context,
    set: &Object,
    action: impl FnOnce(&mut BTreeMap<String, String>) -> T,
) -> JsResult<T> {
    let Some(set) = set.data::<Dataset>() else { return Err(ctx.type_error("Illegal invocation")) };
    Ok(action(&mut document(ctx).nodes.borrow_mut()[set.0].data))
}

// ---------------------------------------------------------------------- las clases

fn define_classes(ctx: &mut Context) {
    ctx.set_state(Document::default());
    let node = ctx
        .abstract_class::<NodeHandle>("Node")
        .constant("ELEMENT_NODE", 1)
        .constant("TEXT_NODE", 3)
        .getter("nodeType", |ctx, this, _| {
            let id = ctx.receiver::<NodeHandle>(this)?.id;
            Ok(Value::from(if document(ctx).nodes.borrow()[id].tag.is_some() { 1 } else { 3 }))
        })
        .getter("parentNode", |ctx, this, _| {
            let id = ctx.receiver::<NodeHandle>(this)?.id;
            let parent = document(ctx).nodes.borrow()[id].parent;
            Ok(parent.map_or(Value::Null, |parent| node_object(ctx, parent).into()))
        })
        .getter("childNodes", |ctx, this, _| {
            let id = ctx.receiver::<NodeHandle>(this)?.id;
            Ok(ctx.new_instance(ChildList(id)).into())
        })
        .accessor("textContent", get_text, set_text)
        .method("appendChild", 1, |ctx, this, args| {
            let parent = ctx.receiver::<NodeHandle>(this)?.id;
            // Lo que sería una conversión de Web IDL: el argumento tiene que ser un nodo.
            let Some(child) = args.arg(0).as_object().filter(|child| child.is::<NodeHandle>()) else {
                let message = "Failed to execute 'appendChild' on 'Node': parameter 1 is not of type 'Node'.";
                return Err(ctx.type_error(message));
            };
            detach(ctx, child);
            document(ctx).append(parent, handle(child).id);
            relate(&node_object(ctx, parent), child);
            Ok(args.arg(0).clone())
        })
        .method("addEventListener", 2, |ctx, this, args| {
            let node = ctx.receiver::<NodeHandle>(this)?;
            let kind = args.arg(0).to_std_string(ctx)?;
            if let Some(listener) = args.arg(1).as_callable() {
                node.listeners.borrow_mut().push((kind, listener.clone()));
            }
            Ok(Value::Undefined)
        })
        .method("dispatch", 1, |ctx, this, args| {
            let kind = args.arg(0).to_std_string(ctx)?;
            dispatch(ctx, this, &kind)
        })
        .finish();

    // Las clases de abajo llevan los mismos datos que `Node`: se distinguen por el prototipo.
    let text = ctx.class::<NodeHandle>("Text", 1, |ctx, _, args| {
        let text = args.arg(0).to_std_string(ctx)?;
        let id = document(ctx).create(None, &text);
        adopt(ctx, id)
    });
    let text_prototype = text.prototype().clone();
    let text = text.extends(&node).finish();
    let element = ctx
        .class::<NodeHandle>("Element", 1, |ctx, _, args| {
            let tag = args.arg(0).to_std_string(ctx)?;
            let id = document(ctx).create(Some(&tag.to_ascii_uppercase()), "");
            adopt(ctx, id)
        })
        .extends(&node)
        .getter("tagName", |ctx, this, _| {
            let id = ctx.receiver::<NodeHandle>(this)?.id;
            Ok(document(ctx).nodes.borrow()[id].tag.as_deref().map_or(Value::Null, Value::from))
        })
        .getter("dataset", |ctx, this, _| {
            let id = ctx.receiver::<NodeHandle>(this)?.id;
            Ok(ctx.new_instance(Dataset(id)).into())
        })
        .method("setAttribute", 2, set_attribute);
    let element_prototype = element.prototype().clone();
    let element = element.finish();
    ctx.set_state(Prototypes { text: text_prototype, element: element_prototype });

    // Recorrer un `NodeList` es cosa de las mismas funciones que recorren un array: lo dice Web IDL.
    let for_each = ctx.eval("Array.prototype.forEach").expect("existe");
    let values = ctx.eval("Array.prototype.values").expect("existe");
    let list = ctx
        .abstract_class::<ChildList>("NodeList")
        .getter("length", |ctx, this, _| match this.as_object() {
            Some(list) => Ok(Value::from(children_of(ctx, list).len() as f64)),
            None => Err(ctx.type_error("Illegal invocation")),
        })
        .property("forEach", Property::data(for_each, Attrs::ALL))
        .property(WellKnownSymbol::Iterator, Property::data(values, Attrs::HIDDEN))
        .finish();
    let dataset = ctx.abstract_class::<Dataset>("DOMStringMap").finish();

    let global = ctx.global();
    let define = ctx.define(&global).value("Node", node).value("Text", text).value("Element", element);
    drop(define.value("NodeList", list).value("DOMStringMap", dataset));
}

/// Termina un constructor: el objeto lleva el prototipo que toque, también si es de una subclase escrita en JavaScript.
fn adopt(ctx: &mut Context, id: NodeId) -> JsResult {
    let object = ctx.construct_instance(NodeHandle::new(id))?;
    document(ctx).objects.borrow_mut().insert(id, object.downgrade());
    Ok(object.into())
}

fn get_text(ctx: &mut Context, this: &Value, _: &[Value]) -> JsResult {
    let id = ctx.receiver::<NodeHandle>(this)?.id;
    Ok(document(ctx).text_of(id).into())
}

fn set_text(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let id = ctx.receiver::<NodeHandle>(this)?.id;
    // Antes de tocar el documento se convierten los argumentos: `toString` puede ejecutar cualquier cosa.
    let text = args.arg(0).to_std_string(ctx)?;
    let document = document(ctx);
    if document.nodes.borrow()[id].tag.is_none() {
        document.nodes.borrow_mut()[id].text = text;
        return Ok(Value::Undefined);
    }
    let children = document.nodes.borrow()[id].children.clone();
    for child in children {
        let child = node_object(ctx, child);
        detach(ctx, &child);
    }
    let child = document.create(None, &text);
    document.append(id, child);
    Ok(Value::Undefined)
}

/// `setAttribute`: los atributos `on…` se convierten en funciones que ven las propiedades del elemento como variables.
fn set_attribute(ctx: &mut Context, this: &Value, args: &[Value]) -> JsResult {
    let node = ctx.receiver::<NodeHandle>(this)?;
    let (name, body) = (args.arg(0).to_std_string(ctx)?, args.arg(1).to_std_string(ctx)?);
    let Some(kind) = name.strip_prefix("on") else { return Ok(Value::Undefined) };
    let source = HandlerSource { name: &name, params: "event", body: &body, file: "https://faro.test/", line: 1 };
    let element = this.as_object().expect("`receiver` ya lo ha comprobado").clone();
    match ctx.compile_handler(&source, &[element]) {
        Ok(handler) => node.listeners.borrow_mut().push((kind.to_owned(), handler)),
        // En HTML, un atributo mal escrito no rompe nada: se avisa y el suceso no hace nada.
        Err(error) => ctx.host().uncaught_error(ctx, &error),
    }
    Ok(Value::Undefined)
}

/// Llama a quien espere un suceso en un nodo y en los que lo contienen.
fn dispatch(ctx: &mut Context, target: &Value, kind: &str) -> JsResult {
    let mut current = Some(ctx.receiver::<NodeHandle>(target)?.id);
    let event = ctx.new_object();
    event.set(ctx, "type", kind)?;
    event.set(ctx, "target", target.clone())?;
    while let Some(id) = current {
        let object = node_object(ctx, id);
        let node = handle(&object);
        // Se copian antes de llamar: una de ellas puede añadir otra.
        let listeners: Vec<Object> =
            node.listeners.borrow().iter().filter(|(of, _)| of == kind).map(|(_, listener)| listener.clone()).collect();
        for listener in listeners {
            if let Err(error) = listener.call(ctx, &object.clone().into(), &[event.clone().into()]) {
                // Que falle una función no impide que se llame a las demás.
                ctx.host().uncaught_error(ctx, &error);
            }
        }
        current = document(ctx).nodes.borrow()[id].parent;
    }
    Ok(Value::Undefined)
}

// ---------------------------------------------------------------------- funciones globales y bucle de sucesos

fn define_globals(ctx: &mut Context, browser: &Rc<Browser>) {
    // Una función con datos propios: el `Rc` del anfitrión va dentro del cierre.
    let host = browser.clone();
    let set_timeout = ctx.new_closure("setTimeout", 1, move |ctx, _, args| {
        let callback = ctx.callable(args.arg(0))?;
        let delay = args.arg(1).to_integer(ctx)?.max(0.0) as u64;
        host.last_id.set(host.last_id.get() + 1);
        let id = host.last_id.get();
        let timer = Timer { id, callback, args: args.iter().skip(2).cloned().collect() };
        host.timers.borrow_mut().insert((host.now.get() + delay, id), timer);
        Ok(Value::from(id))
    });
    let host = browser.clone();
    let clear_timeout = ctx.new_closure("clearTimeout", 1, move |ctx, _, args| {
        let id = args.arg(0).to_uint32(ctx)?;
        host.timers.borrow_mut().retain(|_, timer| timer.id != id);
        Ok(Value::Undefined)
    });
    let host = browser.clone();
    let fetch_text = ctx.new_closure("fetchText", 1, move |ctx, _, args| {
        let url = args.arg(0).to_std_string(ctx)?;
        // La promesa va a JavaScript, y lo que la resuelve espera a que llegue la respuesta.
        let (promise, resolver) = ctx.new_promise();
        host.network.borrow_mut().push_back(Pending::Text(url, resolver));
        Ok(promise.into())
    });
    let global = ctx.global();
    let define = ctx.define(&global).value("setTimeout", set_timeout).value("clearTimeout", clear_timeout);
    drop(define.value("fetchText", fetch_text));
}

/// Contesta a una petición como si hubiera llegado de la red.
fn answer(ctx: &mut Context, pending: Pending) {
    let find = |url: &str| SITE.iter().find(|(name, _)| *name == url).map(|(_, text)| (*text).to_owned());
    match pending {
        Pending::Module(request) => {
            let text = find(request.url());
            let text = text.ok_or_else(|| ctx.type_error(format!("Failed to fetch module: {}", request.url())));
            request.finish(ctx, text);
        }
        Pending::Text(url, resolver) => match find(&url) {
            Some(text) => resolver.resolve(ctx, text.as_str()),
            None => {
                let error = ctx.type_error(format!("Failed to fetch {url}"));
                resolver.reject(ctx, error);
            }
        },
    }
}

/// Ejecuta una tarea y vacía la cola de microtareas: el orden que manda HTML.
fn run_task(ctx: &mut Context, browser: &Browser, task: impl FnOnce(&mut Context) -> JsResult<()>) {
    browser.patience.set(500);
    if let Err(error) = task(ctx) {
        match ctx.was_stopped() {
            true => browser.write("[detenido] el programa tardaba demasiado".to_owned()),
            false => browser.uncaught_error(ctx, &error),
        }
    }
    ctx.run_jobs();
}

/// El bucle de sucesos: primero la red, después el temporizador que antes toque, hasta que no quede nada.
fn run_event_loop(ctx: &mut Context, browser: &Rc<Browser>) {
    loop {
        // El préstamo de la cola acaba antes de contestar, porque la respuesta puede traer más peticiones.
        let next = browser.network.borrow_mut().pop_front();
        if let Some(pending) = next {
            run_task(ctx, browser, |ctx| {
                answer(ctx, pending);
                Ok(())
            });
            continue;
        }
        let next = browser.timers.borrow_mut().pop_first();
        let Some(((when, _), timer)) = next else { break };
        browser.now.set(when);
        run_task(ctx, browser, |ctx| timer.callback.call(ctx, &Value::Undefined, &timer.args).map(drop));
    }
}

// ---------------------------------------------------------------------- la página

/// Los `<script>` de la página, con la línea del documento en la que empieza cada uno.
const PAGE: &[(u32, &str)] = &[
    (
        10,
        "const list = new Element('ul');
        for (const word of ['uno', 'dos']) list.appendChild(new Element('li')).textContent = word;
        console.log(list.tagName, list.childNodes.length, list.textContent, list.childNodes[1].textContent);
        console.log(list.childNodes[0] === list.childNodes[0], list.childNodes[9], [...list.childNodes].map(n => n.nodeType));
        list.dataset.color = 'azul'; list.dataset.size = 3; delete list.dataset.color;
        console.log({ ...list.dataset }, 'size' in list.dataset, Object.keys(list.dataset));",
    ),
    (
        20,
        "class Counter extends Element {
            #count = 0;
            constructor() { super('button'); this.addEventListener('click', event => this.add(event.type)); }
            add(why) { this.textContent = `${++this.#count} ${why}`; }
        }
        list.addEventListener('click', event => console.log('sube hasta', event.target.parentNode === list && 'ul'));
        {
            const button = list.appendChild(new Counter());
            button.setAttribute('onclick', 'console.log(tagName, this === event.target, event.type)');
            button.dispatch('click'); button.dispatch('click');
            console.log(button.textContent, button instanceof Node, Object.prototype.toString.call(button));
        }",
    ),
    (
        40,
        "try { new Node() } catch (error) { console.log(String(error)) }
        try { list.appendChild({}) } catch (error) { console.log(error.message) }
        try { Node.prototype.dispatch.call({}, 'x') } catch (error) { console.log(error.message) }",
    ),
    (
        50,
        "setTimeout(() => console.log('después'), 20); const no = setTimeout(() => console.log('nunca'), 5);
        setTimeout((a, b) => { console.log('antes', a + b); Promise.resolve().then(() => console.log('microtarea')) }, 10, 1, 2);
        clearTimeout(no);
        fetchText('https://faro.test/datos.txt').then(text => console.log('red:', text));
        fetchText('https://faro.test/no-existe');
        console.log('primero lo que no espera');",
    ),
    (60, "let ok = 1;\nnoExiste();"),
    (70, "for (let i = 0; ; i++) { try { i.toFixed() } catch { } finally { } }"),
    (80, "console.log('la página sigue viva', ok);"),
];

/// Hace todo lo que enseña el ejemplo y devuelve lo que se ha escrito en la consola.
pub fn run_page() -> Vec<String> {
    let browser = Rc::new(Browser::default());
    let mut ctx = Context::with_host(browser.clone());
    define_classes(&mut ctx);
    define_globals(&mut ctx, &browser);

    for &(first_line, source) in PAGE {
        let script = Script { source, name: "https://faro.test/", first_line };
        run_task(&mut ctx, &browser, |ctx| ctx.run_script(&script).map(drop));
    }
    ctx.import_module("https://faro.test/principal.mjs");
    run_event_loop(&mut ctx, &browser);

    // Otro mundo, como el de un `<iframe>`: sus predefinidos son otros, aunque los objetos se pueden pasar.
    let frame = ctx.new_realm();
    let array = ctx.in_realm(&frame, |ctx| ctx.eval("[1, 2, 3]")).expect("es un literal");
    ctx.global().set(&mut ctx, "foreign", array).expect("el objeto global es corriente");
    run_task(&mut ctx, &browser, |ctx| {
        ctx.eval("console.log(foreign instanceof Array, Array.isArray(foreign), foreign.map(n => n * 2))").map(drop)
    });

    // El botón se ha quitado de la lista y nadie lo usa, pero él y la función que espera su `click` se apuntan entre sí. De
    // eso se encarga el recolector, que sale solo cuando hay bastante que recoger.
    let count_nodes = |ctx: &Context| document(ctx).objects.borrow().values().filter_map(WeakObject::upgrade).count();
    let before = count_nodes(&ctx);
    ctx.eval("list.textContent = ''").expect("es correcto");
    ctx.collect_garbage();
    browser.write(format!("nodos con objeto: {before} antes, {} después", count_nodes(&ctx)));
    browser.output.take()
}

fn main() {
    run_page().iter().for_each(|line| println!("{line}"));
}
