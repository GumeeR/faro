//! Una página, vista desde quien la enseña.

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use faro_base::{Lu, Point, Rect, Size};
use faro_css::Device;
use faro_dom::{Document, NodeId, names};
use faro_font::FontContext;
use faro_html::encoding::{Encoding, decode_page};
use faro_html::parse_xml;
use faro_js::{Context, JsResult, Value};
use faro_paint::{DisplayList, Roll};
use faro_url::Url;

use crate::database::Vault;
use crate::embedder::Embedder;
use crate::frames::{Frame, Fresh, How, Living, Sandbox, Tree, Visit};
use crate::input::{Caret, Edit, Glide, Modifiers, Mouse, Popup, Slope, Wheel, Wheeled};
use crate::js::{self, ConsoleLine, Hand, Navigation, World};
use crate::network::{Answer, Network};
use crate::rest::Rest;

/// Dónde y cómo se enseña una página.
#[derive(Clone)]
pub struct Options {
    /// Tamaño de la ventana, en píxeles de CSS.
    pub viewport: Size,
    /// Píxeles de la pantalla por píxel de CSS.
    pub scale: f32,
    /// La persona prefiere los colores oscuros.
    pub dark: bool,
    /// La persona prefiere que las cosas se muevan lo menos posible.
    pub reduced_motion: bool,
    /// Lo que se desplaza con el teclado llega poco a poco.
    pub smooth_scroll: bool,
    /// Se ejecutan los guiones de la página.
    pub scripting: bool,
    /// Los vídeos y los sonidos se oyen.
    pub has_sound: bool,
    /// La hora que se le da a [`Page::advance`] es la de verdad, y sigue corriendo mientras se ejecuta un guion. Si no, dentro de cada uno está parada: así
    /// las pruebas dan siempre lo mismo.
    pub is_live: bool,
    /// Quien la enseña mueve por su cuenta lo que pueda, según la hora: ver [`Roll::at`]. Si no, hay que pedirle a ella cada postura.
    pub moves_alone: bool,
    /// Las fuentes. Las que traiga la página se añaden aquí, así que cada una necesita las suyas.
    pub fonts: Rc<FontContext>,
    /// Donde la página no pinta nada se ve lo que haya detrás, en vez del blanco.
    pub is_transparent: bool,
    /// Quien contesta a sus avisos y guarda sus cosas.
    pub embedder: Option<Rc<dyn Embedder>>,
    /// Es una página que se soltó, y hay que dejarla como estaba.
    pub rest: Option<Rest>,
    /// Dónde guardan sus bases de datos `indexedDB` y `caches`. Sin él, la página tiene uno propio que se pierde al cerrarla.
    pub vault: Option<Arc<Vault>>,
    /// Se llama, desde cualquier hilo, cuando ha llegado algo y conviene volver a llamar a [`Page::advance`].
    pub wake: Arc<dyn Fn() + Send + Sync>,
}

impl Options {
    /// Una ventana de ese tamaño con las fuentes del sistema.
    pub fn new(viewport: Size) -> Options {
        Options {
            viewport,
            scale: 1.0,
            dark: false,
            reduced_motion: false,
            smooth_scroll: false,
            scripting: true,
            has_sound: false,
            is_live: false,
            moves_alone: false,
            fonts: Rc::new(FontContext::system()),
            is_transparent: false,
            embedder: None,
            rest: None,
            vault: None,
            wake: Arc::new(|| {}),
        }
    }

    pub(crate) fn device(&self) -> Device {
        let mut device = Device::new(self.viewport);
        (device.device_pixel_ratio, device.scripting) = (self.scale, self.scripting);
        (device.dark, device.reduced_motion) = (self.dark, self.reduced_motion);
        device
    }
}

/// Una página abierta.
///
/// No sabe si está en una ventana o generando un PNG: quien la usa le dice qué hora es con [`advance`](Self::advance), le cuenta lo que hace la persona
/// y le pide qué dibujar con [`paint`](Self::paint).
///
/// Recorre árboles de forma recursiva y ejecuta los guiones de la página, así que necesita una pila grande: [`STACK_SIZE`].
pub struct Page {
    /// El documento, con los de sus `<iframe>`.
    pub(crate) tree: Rc<Tree>,
}

impl Drop for Page {
    fn drop(&mut self) {
        self.tree.close();
    }
}

/// La pila que necesita el hilo de una página.
pub const STACK_SIZE: usize = 256 << 20;

impl Page {
    /// Abre un documento que ya ha llegado. Lo que pida él irá por `network`.
    pub fn open(answer: &Answer, network: Rc<dyn Network>, options: Options) -> Page {
        let tree = Tree::new(network, options);
        let fresh = Fresh {
            answer: answer.clone(),
            origin: answer.url.origin(),
            sandbox: Sandbox::default(),
            base: None,
            is_srcdoc: false,
            how: How::Replace,
            visit: Visit::Blank,
        };
        tree.start(fresh);
        Page { tree }
    }

    pub(crate) fn top(&self) -> Rc<Living> {
        self.tree.top().living.borrow().clone().expect("la pestaña siempre tiene documento")
    }

    fn world(&self) -> Rc<World> {
        self.top().world.clone()
    }

    /// La dirección, que puede cambiar sin cambiar de página.
    pub fn url(&self) -> Url {
        self.world().core.borrow().url.clone()
    }

    /// Consulta el documento.
    pub fn read<T>(&self, read: impl FnOnce(&Document) -> T) -> T {
        self.world().read(read)
    }

    /// El título, sin espacios de más.
    pub fn title(&self) -> String {
        self.read(|document| {
            let title = document.descendants(document.root()).find(|n| document.is_html(*n, &names::TITLE));
            let text = title.and_then(|node| document.text_content(node)).unwrap_or_default();
            text.split_ascii_whitespace().collect::<Vec<_>>().join(" ")
        })
    }

    /// Atiende lo que haya llegado y lo que toque a esta hora. `now` es el tiempo desde que se abrió la página.
    pub fn advance(&mut self, now: Duration) {
        self.tree.advance(now);
    }

    /// Cada cuánto refresca la pantalla y cuándo lo hizo la última vez, en el reloj de la página. Desde entonces los fotogramas caen en esa rejilla. Con
    /// algo que no sea de 30 a 240 por segundo se toman 60.
    pub fn set_refresh(&mut self, every: Duration, last: Duration) {
        let sane = Duration::from_nanos(4_166_666)..=Duration::from_nanos(33_333_334);
        let every = if sane.contains(&every) { every } else { js::FRAME };
        self.tree.refresh.set(Some((every, last)));
    }

    /// Adelanta el reloj hasta esa hora sin esperar de verdad, atendiendo lo que toque por el camino. Es para generar imágenes y para las pruebas, donde
    /// todo contesta en el momento.
    pub fn run_until(&mut self, end: Duration) {
        let mut now = self.tree.now.get();
        // Un temporizador de cero milisegundos que se repone no debe parar el tiempo.
        for turn in 0u32.. {
            self.advance(now);
            // Aquí no se dibuja nada: las imágenes que se mueven no cuentan.
            let next = self.tree.next_task().filter(|_| !(self.is_loading() && turn < 50));
            match next {
                None if self.is_loading() && turn < 50 => {}
                Some(next) if next <= end => now = next.max(now + Duration::from_micros(50)),
                _ => break,
            }
        }
        self.advance(end.max(now));
    }

    /// Todavía falta algo por llegar, o no se ha terminado de leer el documento.
    pub fn is_loading(&self) -> bool {
        self.tree.all().iter().any(|frame| self.tree.is_loading(frame))
    }

    /// Falta una hoja de estilos o una fuente: conviene esperar un poco antes de enseñar nada.
    pub fn is_unready(&self) -> bool {
        self.world().core.borrow().is_unready()
    }

    /// Lo dibujado la última vez ya no vale.
    pub fn needs_paint(&self) -> bool {
        self.tree.needs_paint(&self.tree.top())
    }

    /// Cuándo hay que volver a llamar a [`advance`](Self::advance) aunque no llegue nada.
    pub fn next_wakeup(&self) -> Option<Duration> {
        self.tree.next_wakeup()
    }

    /// Lo mismo, sin contar lo que solo hace falta para volver a dibujar.
    pub fn next_task(&self) -> Option<Duration> {
        self.tree.next_task()
    }

    /// Los mensajes de la consola desde la última vez.
    pub fn take_console(&self) -> Vec<ConsoleLine> {
        self.tree.console.take()
    }

    /// A dónde quiere ir la página: ha seguido un enlace, ha mandado un formulario o lo pide un guion. Puede haber más de uno: otra pestaña, algo que
    /// guardar…
    pub fn take_navigation(&self) -> Option<Navigation> {
        self.tree.navigation.borrow_mut().pop_front()
    }

    /// Avanza o retrocede por los sitios de esta misma página. Devuelve `false` si no llegan: hay que ir a otra.
    pub fn go(&mut self, steps: i32) -> bool {
        let can = steps != 0 && self.tree.can_stride(steps);
        if can {
            self.tree.strides.set(self.tree.strides.get().saturating_add(steps));
        }
        can
    }

    /// Cuántos sitios de esta misma página hay detrás y delante del actual.
    pub fn depth(&mut self) -> (usize, usize) {
        self.tree.depth()
    }

    /// Cuántas páginas quiere avanzar un guion, o retroceder si es negativo, desde la última vez.
    pub fn take_travel(&self) -> i32 {
        self.tree.travel.take()
    }

    /// Ejecuta un trozo de JavaScript, como la consola, y devuelve lo que resulta tal como lo enseñaría ella.
    ///
    /// # Errors
    ///
    /// El texto de la excepción, si la hay.
    pub fn evaluate(&mut self, source: &str) -> Result<String, String> {
        let mut failure = None;
        let result = self.tree.enter(&self.top(), |ctx, world| {
            world.run(ctx, |ctx| {
                let result = ctx.eval(source).and_then(|value| match &value {
                    Value::String(text) => Ok(text.to_std_string()),
                    _ => ctx.inspect(&value),
                });
                result.or_else(|error| {
                    failure = Some(ctx.format_error(&error));
                    Ok(String::new())
                })
            })
        });
        match failure {
            Some(failure) => Err(failure),
            None => Ok(result.flatten().unwrap_or_default()),
        }
    }

    /// Qué hay que dibujar, en píxeles de CSS.
    pub fn paint(&mut self) -> DisplayList {
        self.tree.paint(&self.tree.top())
    }

    /// Lo mismo con `margin` píxeles de más por cada lado, para poder desplazarlo sin volver a preguntar.
    pub fn roll(&mut self, margin: f32) -> Roll {
        self.tree.roll(margin)
    }

    /// Cuándo empezó a contar el reloj con el que va lo que se mueve solo en un [`roll`](Self::roll), en el de la página.
    pub fn hour_zero(&self) -> Duration {
        self.world().place.opened
    }

    /// El último [`roll`](Self::roll) ya no vale: ha cambiado algo más que por dónde va cada caja con barra, o le queda poco de más.
    pub fn needs_roll(&self) -> bool {
        self.tree.needs_roll()
    }

    /// Por dónde va cada caja con barra del último [`roll`](Self::roll), en el orden de sus [`scrollers`](Roll::scrollers).
    pub fn offsets(&self) -> Vec<Point<Lu>> {
        self.world().core.borrow().offsets()
    }

    /// Dónde queda cada elemento del `<body>` en la ventana, con su camino desde la raíz como `html:1>body:2`. Es para pruebas.
    pub fn boxes(&mut self) -> Vec<(String, Rect)> {
        let world = self.world();
        let mut core = world.core.borrow_mut();
        core.update_layout();
        let core = &*core;
        let (document, Some(view)) = (&core.document, &core.view) else { return Vec::new() };
        let Some(body) = document.body(document.root()) else { return Vec::new() };
        let step = |node: NodeId| {
            let place = document
                .parent(node)
                .map_or(1, |p| 1 + document.element_children(p).position(|c| c == node).unwrap_or(0));
            format!("{}:{place}", document.element(node).map_or("", |e| e.local_name().as_str()))
        };
        let path = |node: NodeId| {
            let mut steps: Vec<String> =
                document.inclusive_ancestors(node).filter(|n| document.element(*n).is_some()).map(step).collect();
            steps.reverse();
            steps.join(">")
        };
        let nodes = document.inclusive_descendants(body).filter(|n| document.element(*n).is_some());
        nodes.map(|n| (path(n), view.tree.bounding_rect(n, &core.scroll))).collect()
    }

    /// Cambia el tamaño de la ventana o la escala de la pantalla.
    pub fn resize(&mut self, viewport: Size, scale: f32) {
        let has_changed = {
            let mut options = self.tree.options.borrow_mut();
            let old = (options.viewport, options.scale);
            (options.viewport, options.scale) = (viewport, scale);
            old != (viewport, scale)
        };
        if has_changed {
            self.tree.update_device();
        }
    }

    /// La persona prefiere ahora los colores oscuros, o ya no.
    pub fn set_dark(&mut self, is_dark: bool) {
        let old = std::mem::replace(&mut self.tree.options.borrow_mut().dark, is_dark);
        if old != is_dark {
            self.tree.update_device();
        }
    }

    /// La persona prefiere ahora que las cosas se muevan lo menos posible, o ya no. No para nada por su cuenta: es la página la que lo pregunta.
    pub fn set_reduced_motion(&mut self, is_reduced: bool) {
        let old = std::mem::replace(&mut self.tree.options.borrow_mut().reduced_motion, is_reduced);
        if old != is_reduced {
            self.tree.update_device();
        }
    }

    /// Lo que se desplaza con el teclado llega poco a poco, o de una vez.
    pub fn set_smooth_scroll(&mut self, is_smooth: bool) {
        self.tree.options.borrow_mut().smooth_scroll = is_smooth;
    }

    /// La página ha dejado de verse o ha vuelto a verse. Mientras no se ve no hay fotogramas: ni animaciones, ni `requestAnimationFrame`. Los
    /// temporizadores y la red siguen.
    pub fn set_hidden(&mut self, is_hidden: bool) {
        self.tree.set_hidden(is_hidden);
    }

    // ------------------------------------------------------------------ lo que hace la persona

    /// Lo que ha hecho el ratón, en un punto de la ventana. Devuelve si la página no quiere que se haga nada más.
    pub fn mouse(&mut self, at: Point, what: Mouse, modifiers: Modifiers) -> bool {
        self.tree.mouse(at, what, modifiers)
    }

    /// La rueda o el panel táctil: la página puede quedársela y, si no, se mueve lo que haya en ese punto.
    pub fn wheel(&mut self, wheel: &Wheel) -> Wheeled {
        self.tree.wheel(wheel)
    }

    /// Lo que movería la rueda en un punto de la ventana.
    pub fn slope(&mut self, at: Point) -> Slope {
        self.tree.slope(at)
    }

    /// En algún sitio de la página hay que preguntarle antes de mover nada: ver [`Slope::asks`]. En cuáles, lo dice el [`roll`](Self::roll).
    pub fn asks_somewhere(&self) -> bool {
        self.tree.asks_somewhere()
    }

    /// Hay que preguntarle antes de mover nada, sea donde sea: lo pide la ventana, el documento, `<html>` o `<body>`. Si no, las zonas las lleva el
    /// [`roll`](Self::roll): ver [`Roll::asks`].
    pub fn asks_everywhere(&self) -> bool {
        self.tree.asks_everywhere()
    }

    /// La rueda mueve algo sin esperar a la página. Se entera igual, pero ya no lo puede parar. Devuelve `false` si la caja la está llevando ella a otro
    /// sitio: lo que quede por llegar de una muesca ya no cuenta.
    pub fn glide(&mut self, glide: &Glide) -> bool {
        self.tree.glide(glide)
    }

    /// La persona ha dejado de mover cosas con la rueda, salvo que antes de eso llegue otro paso: después de levantar los dedos puede venir la inercia.
    pub fn lift(&mut self, after: Duration) {
        self.tree.lift(Hand::Wheel, after);
    }

    /// Una tecla, con los nombres de `KeyboardEvent`. Devuelve si ha servido para algo.
    pub fn key(&mut self, is_down: bool, key: &str, code: &str, modifiers: Modifiers, is_repeat: bool) -> bool {
        self.tree.key(is_down, key, code, modifiers, is_repeat)
    }

    /// Texto escrito, que llega después de su tecla. Devuelve si alguien lo ha aprovechado.
    pub fn text(&mut self, text: &str) -> bool {
        self.tree.tell(&self.tree.focused_frame(), "text", &[text.into()]).to_boolean()
    }

    /// Lo que se está componiendo con el teclado: un acento que espera su letra, o una palabra en un idioma que se escribe con varias teclas.
    /// Sustituye a lo anterior, y termina con [`text`](Page::text) o con un texto vacío. Devuelve si hay dónde escribirlo.
    pub fn compose(&mut self, text: &str) -> bool {
        self.tree.tell(&self.tree.focused_frame(), "compose", &[text.into()]).to_boolean()
    }

    /// Deja como está lo que se estuviera componiendo.
    pub fn settle(&mut self) {
        self.tree.tell(&self.tree.focused_frame(), "settle", &[]);
    }

    /// Una orden de edición. `text` es lo que hay en el portapapeles, para pegar. Devuelve lo que haya que poner en él.
    pub fn edit(&mut self, command: Edit, text: Option<&str>) -> Option<String> {
        let args = [command.name().into(), text.unwrap_or("").into()];
        match self.tree.tell(&self.tree.focused_frame(), "edit", &args) {
            Value::String(text) => Some(text.to_std_string()),
            _ => None,
        }
    }

    /// Busca un texto, sin distinguir mayúsculas ni acentos, desde lo que haya encontrado antes, y lo selecciona. Devuelve cuál es de todas las veces
    /// que está, contando desde uno, y cuántas son. Con un texto vacío, deja de buscar.
    pub fn find(&mut self, text: &str, is_backwards: bool) -> (usize, usize) {
        // Se busca en el primer documento en el que esté: el de la página y, si no, los de sus marcos.
        let mut out = (0, 0);
        for frame in self.tree.all() {
            let is_done = out != (0, 0);
            let found = self.tree.tell(&frame, "find", &[if is_done { "" } else { text }.into(), is_backwards.into()]);
            if let Some(found) = found.as_number().filter(|_| !is_done) {
                out = ((found / 1e6) as usize, (found % 1e6) as usize);
            }
        }
        out
    }

    fn ask(&mut self, name: &str) -> Option<String> {
        match self.tree.tell(&self.tree.hovered_frame(), name, &[]) {
            Value::String(text) => Some(text.to_std_string()),
            _ => None,
        }
    }

    /// La forma que debe tener el puntero, con los nombres de la propiedad `cursor`.
    pub fn cursor(&mut self) -> String {
        self.ask("cursor").unwrap_or_else(|| "default".to_owned())
    }

    /// La dirección del enlace que hay bajo el ratón.
    pub fn hovered_link(&mut self) -> Option<String> {
        self.ask("link")
    }

    /// La dirección de la imagen que hay bajo el ratón.
    pub fn hovered_image(&mut self) -> Option<String> {
        self.ask("picture")
    }

    /// Dónde se escribe.
    pub fn caret(&mut self) -> Option<Caret> {
        self.tree.caret()
    }

    /// Lo que la página pide abrir por encima de ella.
    pub fn take_popup(&self) -> Option<Popup> {
        let (id, popup) = self.tree.popup.take()?;
        self.tree.asker.set(id);
        let frame = self.tree.frame(id)?;
        Some(match popup {
            Popup::Options { node, rect, options, selected } => {
                Popup::Options { node, rect: self.tree.global(&frame, rect), options, selected }
            }
            Popup::Date { node, rect, calendar, suggestions } => {
                Popup::Date { node, rect: self.tree.global(&frame, rect), calendar, suggestions }
            }
            Popup::Color { node, rect, value, suggestions } => {
                Popup::Color { node, rect: self.tree.global(&frame, rect), value, suggestions }
            }
            Popup::Suggestions { node, rect, suggestions, selected } => {
                Popup::Suggestions { node, rect: self.tree.global(&frame, rect), suggestions, selected }
            }
            files => files,
        })
    }

    /// Han elegido una opción de una lista.
    pub fn choose(&mut self, node: NodeId, index: usize) {
        self.answer_popup(|ctx, world| {
            let select = world.object(ctx, node).into();
            world.hook(ctx, "choose", &[select, (index as f64).into()]).map(drop)
        });
    }

    /// Han elegido un valor en el calendario, en el selector de color o en las sugerencias: un texto, o un número en el calendario, y vacío para
    /// borrarlo. Mientras siguen buscando, `is_done` es falso.
    pub fn pick(&mut self, node: NodeId, value: &str, is_done: bool) {
        self.answer_popup(|ctx, world| {
            let field = world.object(ctx, node).into();
            world.hook(ctx, "pick", &[field, value.into(), is_done.into()]).map(drop)
        });
    }

    /// Entrega lo elegido al documento que lo pidió.
    fn answer_popup(&self, work: impl FnOnce(&mut Context, &Rc<World>) -> JsResult<()>) {
        let Some(living) =
            self.tree.frame(self.tree.asker.get()).and_then(|frame: Rc<Frame>| frame.living.borrow().clone())
        else {
            return;
        };
        self.tree.enter(&living, |ctx, world| {
            world.run(ctx, |ctx| work(ctx, world));
            js::pump(ctx);
        });
    }

    /// Han elegido archivos: su nombre, su contenido, su tipo y cuándo se cambiaron, en milisegundos desde 1970.
    pub fn give_files(&mut self, node: NodeId, files: &[(String, Vec<u8>, String, f64)]) {
        self.answer_popup(|ctx, world| {
            let field = world.object(ctx, node).into();
            let list = files.iter().map(|(name, body, kind, changed)| {
                let body = faro_js::JsString::from_latin1(body).into();
                ctx.new_array(vec![name.as_str().into(), body, kind.as_str().into(), (*changed).into()]).into()
            });
            let list = list.collect();
            let list = ctx.new_array(list).into();
            world.hook(ctx, "files", &[field, list]).map(drop)
        });
    }

    /// Lo que mide la página entera.
    pub fn size(&mut self) -> Size {
        self.world().core.borrow_mut().page_size()
    }

    /// Dónde está la ventana dentro de la página.
    pub fn scroll_position(&self) -> Point {
        self.world().core.borrow().scroll_position()
    }

    /// Mueve la ventana. Devuelve si se ha movido.
    pub fn scroll_to(&mut self, to: Point) -> bool {
        let world = self.world();
        let has_moved = {
            let mut core = world.core.borrow_mut();
            let root = core.document.root();
            core.stop_glide(root);
            core.scroll_to(to)
        };
        if has_moved {
            world.scrolled(world.root());
        }
        has_moved
    }
}

/// Lo que ha llegado, listo para leerse.
pub(crate) enum Source {
    /// HTML.
    Text(String),
    /// XML o un dibujo.
    Document(Box<Document>),
}

/// De bytes a documento, según lo que diga ser.
pub(crate) fn source(answer: &Answer) -> Source {
    let encoding = answer.charset.as_deref().and_then(Encoding::for_label);
    let mime = answer.mime.as_deref().unwrap_or("text/html");
    let is_xml = mime.ends_with("+xml") || matches!(mime, "text/xml" | "application/xml");
    if is_xml {
        let text = encoding.unwrap_or(Encoding::Utf8).decode(&answer.body);
        match parse_xml(&text) {
            Ok(document) => return Source::Document(Box::new(document)),
            Err(error) => return Source::Text(message("El documento está mal escrito", &error.to_string())),
        }
    }
    // En un archivo del disco nadie dice la codificación: si es UTF-8 correcto, es UTF-8.
    let is_local = answer.url.scheme() == "file" && std::str::from_utf8(&answer.body).is_ok();
    let (text, _) = decode_page(&answer.body, encoding.or(is_local.then_some(Encoding::Utf8)));
    match mime {
        "text/html" => Source::Text(text),
        mime if mime.starts_with("image/") => {
            let html = format!(
                "<!DOCTYPE html><title>{0}</title><body style='margin:0;background:#0e0e0e;height:100vh;display:grid;place-items:center'><img src='{0}' style='max-width:100%;max-height:100vh'>",
                escape(&answer.url.href())
            );
            Source::Text(html)
        }
        mime if is_media(mime) => {
            let html = format!(
                "<!DOCTYPE html><title>{0}</title><body style='margin:0;background:#0e0e0e;height:100vh;display:grid;place-items:center'><video src='{0}' controls autoplay style='max-width:100%;max-height:100vh'></video>",
                escape(&answer.url.href())
            );
            Source::Text(html)
        }
        _ => {
            let html = format!(
                "<!DOCTYPE html><body><pre style='white-space:pre-wrap;word-wrap:break-word'>{}</pre>",
                escape(&text)
            );
            Source::Text(html)
        }
    }
}

/// Un vídeo o un sonido que se puede reproducir.
pub(crate) fn is_media(mime: &str) -> bool {
    matches!(mime, "video/mp4" | "video/webm" | "video/x-m4v" | "audio/mp4" | "audio/webm" | "audio/x-m4a")
}

/// Una página que explica por qué no se ha podido abrir otra.
pub(crate) fn message(title: &str, detail: &str) -> String {
    format!(
        "<!DOCTYPE html><meta charset=utf-8><title>{0}</title><style>body{{font:16px/1.5 system-ui;max-width:36em;margin:15vh auto;padding:0 1em;color:#333}}h1{{font-size:1.4em}}p{{color:#666;overflow-wrap:anywhere}}</style><h1>{0}</h1><p>{1}</p>",
        escape(title),
        escape(detail)
    )
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('\'', "&#39;").replace('"', "&quot;")
}
