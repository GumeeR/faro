//! Lo que una página quita y ya no puede usar nadie se suelta de la memoria, lo sujete lo que lo sujete.
//!
//! Lo contrario, que nada a lo que aún se pueda llegar se pierda, lo miran los programas de `programas/sueltos`, y todos los demás cuando se pasan limpiando.

mod comun;

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use comun::{Web, click, js, open, run, spacious};
use faro_base::Point;
use faro_web::{Modifiers, Mouse, Page, Popup};

/// Las veces que se hace cada cosa entre una limpieza y otra.
const TIMES: usize = 30;

/// Las limpiezas. De lo que se ha ido puede quedar un rato su referencia débil, pero no más cuanto más se haga.
const ROUNDS: usize = 4;

const PAGE: &str = "<div id=sitio></div><script>
    const sitio = document.getElementById('sitio');
    const nuevo = (etiqueta = 'div') => { const e = document.createElement(etiqueta); e.innerHTML = '<p><b>uno</b> dos</p>'; return e; };
    const pausa = (ms) => new Promise((ok) => setTimeout(ok, ms));
    const marco = async (html) => { const f = document.createElement('iframe'); f.srcdoc = html; await new Promise((ok) => { f.onload = ok; sitio.append(f); }); return f; };
    const senal = new AbortController().signal;
    class Propio extends HTMLElement { connectedCallback() { this.veces = [this]; } }
    customElements.define('x-propio', Propio);
</script>";

fn repeat(page: &mut Page, times: usize, work: &str) {
    page.evaluate(&format!("(async () => {{ for (let i = 0; i < {times}; i++) {{ {work} }} }})().then(() => window.hecho = true, (e) => window.hecho = String(e)); 0"))
        .expect("está bien escrito");
    for _ in 0..400 {
        run(page, 50);
        if js(page, "String(window.hecho)") != "undefined" {
            break;
        }
    }
    assert_eq!(js(page, "((como) => { delete window.hecho; return como; })(String(window.hecho))"), "true", "{work}");
    // Un fotograma más, para quien se entera en él.
    run(page, 100);
}

/// Cuántos nodos y cuántos objetos quedan de más por cada vez que se hace algo.
fn growth(page: &mut Page, work: &str, clean: fn(&mut Page)) -> (f64, f64) {
    let mut round = || {
        repeat(page, TIMES, work);
        clean(page);
        page.counts()
    };
    let before = round();
    let after = (0..ROUNDS).map(|_| round()).last().unwrap_or(before);
    let each = |before: usize, after: usize| (after as f64 - before as f64) / (TIMES * ROUNDS) as f64;
    (each(before.0, after.0), each(before.1, after.1))
}

fn left(work: &str) -> (f64, f64) {
    growth(&mut open(&Rc::new(Web::default()), PAGE), work, Page::clean)
}

/// Lo mismo, mirando solo lo que se ha creado desde que cargó la página.
fn left_recent(work: &str) -> (f64, f64) {
    let mut page = open(&Rc::new(Web::default()), PAGE);
    run(&mut page, 4000);
    growth(&mut page, work, Page::clean_recent)
}

fn check(cases: &'static [(&str, &str)]) {
    spacious(move || {
        let mut kept = String::new();
        for (name, work) in cases {
            for (how, (nodes, objects)) in [("todo", left(work)), ("lo reciente", left_recent(work))] {
                if nodes > 0.1 || objects > 0.5 {
                    kept += &format!("\n{name}, mirando {how}: {nodes} nodos y {objects} objetos cada vez");
                }
            }
        }
        assert!(kept.is_empty(), "{kept}");
    });
}

#[test]
fn lo_que_solo_recuerda_la_pagina() {
    check(&[
        ("sin tocar", "nuevo();"),
        ("con propiedades", "const e = nuevo(); e.marca = { cosas: [1, 2] }; e.firstChild.marca = 'dos';"),
        (
            "puesto y quitado",
            "const e = nuevo(); sitio.append(e); e.querySelectorAll('*').forEach((n) => { n.marca = {}; }); e.remove();",
        ),
        (
            "con textos",
            "const e = nuevo(); e.append('tres', document.createComment('cuatro')); [...e.childNodes].forEach((n) => { n.marca = {}; });",
        ),
    ]);
}

#[test]
fn lo_que_se_sujeta_en_circulo() {
    check(&[
        ("una propiedad", "const e = nuevo(); e.dueño = { e }; e.querySelector('b').dueño = e.dueño;"),
        (
            "una función de un suceso",
            "const e = nuevo(); e.addEventListener('click', () => e.id); e.firstChild.onclick = () => e.id;",
        ),
        (
            "dos árboles",
            "const a = nuevo(), b = nuevo(); a.otro = b.querySelector('b'); b.otro = a.querySelector('b');",
        ),
        (
            "un árbol de sombra",
            "const e = nuevo(), s = e.attachShadow({ mode: 'closed' }); s.innerHTML = '<slot></slot><i></i>'; s.querySelector('i').dueño = e; sitio.append(e); await pausa(1); e.remove();",
        ),
        (
            "una plantilla",
            "const e = document.createElement('template'); e.innerHTML = '<p>uno</p>'; e.content.firstChild.dueño = e;",
        ),
        ("un elemento de la página", "const e = document.createElement('x-propio'); sitio.append(e); e.remove();"),
        (
            "lo que da el elemento",
            "const e = nuevo(); e.todo = [e.style, e.classList, e.dataset, e.attributes, e.getAttributeNode('id'), getComputedStyle(e)]; e.setAttribute('a', 1); e.attributes[0].dueño = e;",
        ),
        (
            "sus listas",
            "const e = nuevo(); e.todo = [e.childNodes, e.children, e.getElementsByTagName('b'), e.querySelectorAll('b')]; e.todo[3].dueño = e; e.todo.map((l) => l[0]);",
        ),
        (
            "un rango y un recorrido",
            "const e = nuevo(), r = document.createRange(); r.selectNodeContents(e); e.todo = [r, document.createTreeWalker(e), document.createNodeIterator(e)]; e.todo[1].nextNode(); e.todo[2].nextNode();",
        ),
        (
            "un lienzo",
            "const e = document.createElement('canvas'); e.lapiz = e.getContext('2d'); e.lapiz.fillRect(0, 0, 9, 9); e.lapiz.dueño = e;",
        ),
        (
            "un suceso",
            "const e = nuevo(); e.addEventListener('ping', (s) => { e.ultimo = s; }); e.firstChild.dispatchEvent(new Event('ping', { bubbles: true }));",
        ),
        (
            "un formulario",
            "const e = document.createElement('form'); e.innerHTML = '<input name=a value=1><select><option>x</select>'; e.todo = [e.elements, e.a, new FormData(e)]; e.a.value = '2';",
        ),
    ]);
}

/// La hoja, y todo lo que se recuerda de los que se parecen, es de todos los que la usan, y ninguno sujeta a los demás.
#[test]
fn lo_que_comparten_los_componentes() {
    const FIVE: &str = "const cinco = Array.from({ length: 5 }, () => { const e = nuevo(); e.attachShadow({ mode: 'open' }).innerHTML = '<style>.x { color: red }</style><p class=x>a</p><slot></slot>'; return e; });";
    const SHEET: &str = "const hoja = window.hoja ??= new CSSStyleSheet(); hoja.cssRules.length || hoja.insertRule('p { color: blue }');";
    let share = |more: &str| {
        let text = format!(
            "{FIVE} {SHEET} cinco.forEach((e) => {{ e.shadowRoot.adoptedStyleSheets = [hoja]; sitio.append(e); }}); void sitio.offsetHeight; {more} cinco.forEach((e) => e.remove()); void sitio.offsetHeight;"
        );
        &*text.leak()
    };
    let cases = vec![
        ("la misma hoja", share("")),
        ("la misma hoja, que cambia", share("hoja.replaceSync('p { color: green }'); void sitio.offsetHeight;")),
        ("una la deja", share("cinco[0].shadowRoot.adoptedStyleSheets = []; void sitio.offsetHeight;")),
        (
            "una hoja de ellos",
            share(
                "const otra = new CSSStyleSheet(); otra.replaceSync('b { color: red }'); cinco.forEach((e) => { e.shadowRoot.adoptedStyleSheets.push(otra); }); void sitio.offsetHeight;",
            ),
        ),
        (
            "se toca la escrita en una",
            share("cinco[1].shadowRoot.styleSheets[0].insertRule('p { margin: 1px }'); void sitio.offsetHeight;"),
        ),
    ];
    check(cases.leak());
}

#[test]
fn lo_que_se_miraba() {
    check(&[
        (
            "sus cambios",
            "const e = nuevo(), o = new MutationObserver(() => e.id); o.observe(e, { childList: true, subtree: true }); e.append('x'); await pausa(1);",
        ),
        (
            "su tamaño",
            "const e = nuevo(), o = new ResizeObserver(() => e.id); sitio.append(e); o.observe(e); await pausa(40); e.remove();",
        ),
        (
            "si se ve",
            "const e = nuevo(), o = new IntersectionObserver(() => e.id); sitio.append(e); o.observe(e); await pausa(40); e.remove();",
        ),
        ("con una señal que dura", "const e = nuevo(); e.addEventListener('click', () => e.id, { signal: senal });"),
        ("unas medidas", "const e = nuevo(), m = matchMedia('(min-width: 1px)'); e.medidas = m; m.dueño = e;"),
        ("por una promesa", "const e = nuevo(); e.promesa = new Promise((ok) => { e.ok = ok; }).then(() => e);"),
        (
            "por un `WeakMap` y un `WeakRef`",
            "const e = nuevo(); (window.debil ??= new WeakMap()).set(e, { e }); e.debil = new WeakRef(e);",
        ),
    ]);
}

#[test]
fn lo_que_estaba_en_marcha() {
    check(&[
        (
            "una animación sin final",
            "const e = nuevo(); sitio.append(e); const a = e.animate({ opacity: [0, 1] }, { duration: 50, iterations: Infinity }); a.onfinish = () => e.id; await pausa(30); e.remove();",
        ),
        (
            "una que se queda al final",
            "const e = nuevo(); sitio.append(e); const a = e.animate({ opacity: [0, 1] }, { duration: 20, fill: 'forwards' }); a.dueño = e; await a.finished; e.remove();",
        ),
        (
            "una en pausa",
            "const e = nuevo(); sitio.append(e); const a = e.animate({ opacity: [0, 1] }, 1000); a.pause(); a.dueño = e; await pausa(30); e.remove();",
        ),
        (
            "una de sus estilos",
            "const e = nuevo(); e.innerHTML = '<style>@keyframes va { to { opacity: 0 } }</style>'; e.style.animation = 'va 50ms infinite'; sitio.append(e); await pausa(30); e.todo = e.getAnimations(); e.remove();",
        ),
        (
            "una imagen",
            "const e = document.createElement('img'); e.dueño = e; await new Promise((ok) => { e.onerror = ok; e.src = 'no-hay.png'; });",
        ),
        (
            "un vídeo",
            "const e = document.createElement('video'); e.dueño = e; await new Promise((ok) => { e.onerror = ok; e.src = 'no-hay.mp4'; });",
        ),
        (
            "un guion",
            "const e = document.createElement('script'); e.dueño = e; await new Promise((ok) => { e.onerror = ok; e.src = 'no-hay.js'; sitio.append(e); }); e.remove();",
        ),
        (
            "un diálogo",
            "const e = document.createElement('dialog'); e.append(nuevo('button')); e.dueño = e; sitio.append(e); e.showModal(); await pausa(1); e.remove();",
        ),
        (
            "un aviso",
            "const e = nuevo(); e.popover = 'manual'; e.dueño = e; sitio.append(e); e.showPopover(); await pausa(1); e.remove();",
        ),
        (
            "unos estilos",
            "const e = document.createElement('style'); e.textContent = 'p { color: red }'; sitio.append(e); e.sheet.dueño = e; e.sheet.cssRules[0].style.dueño = e; await pausa(1); e.remove();",
        ),
        (
            "una hoja adoptada",
            "const e = nuevo(), s = e.attachShadow({ mode: 'open' }), h = new CSSStyleSheet(); h.replaceSync('p { color: red }'); h.dueño = e; s.adoptedStyleSheets = [h]; sitio.append(e); await pausa(1); e.remove();",
        ),
    ]);
}

#[test]
fn lo_de_otros_documentos() {
    check(&[
        (
            "uno sin ventana",
            "const d = document.implementation.createHTMLDocument('x'); d.body.append(nuevo()); d.body.dueño = d;",
        ),
        (
            "uno leído",
            "const d = new DOMParser().parseFromString('<p>uno', 'text/html'); d.body.firstChild.dueño = d.documentElement;",
        ),
        (
            "un marco",
            "const f = await marco('<p>uno</p>'); f.contentDocument.body.dueño = f; f.dueño = f.contentWindow; f.remove();",
        ),
        (
            "lo que trae de un marco",
            "const f = await marco('<p>uno</p>'); const e = document.adoptNode(f.contentDocument.body.firstChild); e.dueño = e; f.remove();",
        ),
        (
            "lo que se lleva a un marco",
            "const f = await marco('<p>uno</p>'), e = nuevo(); e.dueño = e; f.contentDocument.body.append(e); f.remove();",
        ),
    ]);
}

/// Y lo que sí tiene alguien se queda: si no, lo de arriba no probaría nada.
#[test]
fn lo_que_tiene_alguien_se_queda() {
    spacious(|| assert!(left("(window.todo ??= []).push(nuevo().querySelector('b'));").0 >= 5.0));
}

/// Lo que se quita dentro de un marco que sigue abierto, y de un marco a otro.
#[test]
fn lo_que_quita_un_marco() {
    spacious(|| {
        let mut page = open(&Rc::new(Web::default()), PAGE);
        js(&mut page, "marco('<p>uno</p>').then((f) => { window.dentro = f.contentDocument; }); 0");
        run(&mut page, 300);
        let work = "const e = dentro.createElement('div'); e.innerHTML = '<p>uno</p>'; e.dueño = e; dentro.body.append(e); e.remove();
            const v = nuevo(); v.dueño = e; e.otro = v; dentro.body.append(v); v.remove();";
        let (nodes, objects) = growth(&mut page, work, Page::clean);
        assert!(nodes < 0.1 && objects < 0.5, "{nodes} nodos y {objects} objetos cada vez");
    });
}

/// Lo que no se sujeta en círculo no espera a que nadie limpie a fondo.
#[test]
fn lo_suelto_se_va_solo() {
    spacious(|| {
        let mut page = open(&Rc::new(Web::default()), PAGE);
        run(&mut page, 2000);
        let before = page.counts().0;
        js(
            &mut page,
            "for (let i = 0; i < 500; i++) { const e = nuevo(); e.marca = {}; sitio.append(e); e.remove(); } 0",
        );
        run(&mut page, 3000);
        assert!(page.counts().0 <= before + 10, "{before} → {}", page.counts().0);
    });
}

/// Un campo de archivos suele hacerse, pulsarse y olvidarse: se queda hasta que la persona elige, y después se va.
#[test]
fn el_campo_de_archivos_espera_a_la_persona() {
    spacious(|| {
        let html =
            "<button style='position: absolute; left: 0; top: 0; width: 100px; height: 100px'>abrir</button><script>
            document.querySelector('button').onclick = () => {
                const e = document.createElement('input');
                e.type = 'file'; e.dueño = e;
                e.onchange = () => { window.elegido = e.dueño.files[0].name; };
                e.click();
            };
        </script>";
        let mut page = open(&Rc::new(Web::default()), html);
        page.clean();
        let before = page.counts().0;
        click(&mut page, 50.0, 50.0);
        let Some(Popup::Files { node, .. }) = page.take_popup() else { panic!("pide un archivo") };
        page.clean();
        run(&mut page, 2000);
        page.give_files(node, &[("a.txt".to_owned(), b"hola".to_vec(), "text/plain".to_owned(), 0.0)]);
        run(&mut page, 100);
        assert_eq!(js(&mut page, "window.elegido"), "a.txt");
        page.clean();
        assert_eq!(page.counts().0, before);
        // Si ya no existe, elegir no hace nada.
        page.give_files(node, &[]);
    });
}

/// Un nodo que se ha ido avisa a quien lo había pedido, y sus propiedades se van con él.
#[test]
fn se_entera_quien_lo_registra() {
    spacious(|| {
        let mut page = open(&Rc::new(Web::default()), PAGE);
        js(
            &mut page,
            "window.idos = []; window.registro = new FinalizationRegistry((n) => idos.push(n));
             { const e = nuevo(); e.dueño = e; registro.register(e, 'árbol'); registro.register(e.firstChild, 'hijo'); window.guardado = nuevo(); registro.register(guardado, 'guardado'); } 0",
        );
        run(&mut page, 100);
        page.clean();
        run(&mut page, 100);
        assert_eq!(js(&mut page, "idos.sort().join()"), "hijo,árbol");
    });
}

/// Cosas que se sujetan en círculo: nodos con propiedades y objetos que no tienen nada que ver con la página.
const MESS: &str = "for (let i = 0; i < 300; i++) { const e = nuevo(); e.dueño = { e }; sitio.append(e); e.remove(); }
    for (let i = 0; i < 40000; i++) { const o = { i }; o.yo = o; (window.todo ??= []).push(o); } todo = null; 0";

/// Basura reciente, pero tan poca que solo merece la pena si nadie mira.
const SMALL_MESS: &str = "window.todo = []; for (let i = 0; i < 50000; i++) { const o = { i }; o.yo = o; if (i < 9000) todo.push(o); } todo = null; 0";

fn tidy_page(extra: &str) -> Page {
    let mut page = open(&Rc::new(Web::default()), &format!("{PAGE}<script>{extra}</script>"));
    run(&mut page, 4000);
    page
}

#[test]
fn se_limpia_sola_en_un_rato_tranquilo() {
    spacious(|| {
        let mut page = tidy_page("");
        let before = page.counts();
        for _ in 0..3 {
            js(&mut page, MESS);
            assert!(page.counts().1 > before.1 + 20_000);
            // Cada vez hace lo que le da tiempo, y eso se mide con el reloj de verdad: con el equipo ocupado hacen falta más.
            let is_clean = |(nodes, objects): (usize, usize)| nodes <= before.0 + 10 && objects < before.1 + 2000;
            for _ in 0..20 {
                run(&mut page, 1500);
                if is_clean(page.counts()) {
                    break;
                }
            }
            assert!(is_clean(page.counts()), "{before:?} → {:?}", page.counts());
        }
    });
}

#[test]
fn si_la_pagina_no_para_nunca_se_limpia_igual() {
    spacious(|| {
        let mut page = tidy_page("(function f() { requestAnimationFrame(f); })();");
        let before = page.counts().1;
        // Con tantos no da tiempo entre un fotograma y el siguiente.
        js(&mut page, &MESS.replace("40000", "200000"));
        run(&mut page, 3000);
        assert!(page.counts().1 > before + 20_000, "no ha habido ningún buen momento");
        run(&mut page, 3000);
        assert!(page.counts().1 < before + 2000, "{before} → {}", page.counts().1);
    });
}

#[test]
fn lo_que_cabe_entre_dos_cosas_no_espera() {
    spacious(|| {
        // Lo que sobra de cada vez se hace viejo en la misma: el guion aún lo tiene cuando se mira lo nuevo.
        let make = "window.ensucia = (n) => { const all = []; for (let i = 0; i < n; i++) { const o = { i }; o.yo = o; all.push(o); } };";
        let mut page = tidy_page(&format!("{make} setInterval(() => ensucia(10000), 40);"));
        let mut most = 0;
        for _ in 0..20 {
            run(&mut page, 400);
            most = most.max(page.counts().1);
        }
        // Lo que se creó al cargar también sobraba, y se dio por bueno.
        let after = page.counts().1;
        assert!(after < 130_000, "quedan {after}, y ha llegado a haber {most}");
    });
}

#[test]
fn no_se_limpia_mientras_la_persona_hace_algo() {
    spacious(|| {
        let mut page = tidy_page("");
        let (before, mut now) = (page.counts().1, Duration::from_millis(5000));
        js(&mut page, MESS);
        let mut step = |page: &mut Page, moves: bool| {
            now += Duration::from_millis(100);
            page.advance(now);
            if moves {
                page.mouse(Point::new(now.as_millis() as f32 % 300.0, 50.0), Mouse::Move, Modifiers::default());
            }
            page.keep_up(now, || false);
            page.next_upkeep().map(|next| next - now)
        };
        // Es la mitad de lo que hay, así que toca mirarlo todo, y eso espera más que lo demás.
        for _ in 0..80 {
            assert_eq!(step(&mut page, true), Some(Duration::from_millis(500)));
        }
        assert!(page.counts().1 > before + 20_000);
        for _ in 0..4 {
            step(&mut page, false);
        }
        assert!(page.counts().1 > before + 20_000);
        assert_eq!(step(&mut page, false), None);
        assert!(page.counts().1 < before + 2000);
    });
}

#[test]
fn al_esconderse_se_limpia_aunque_sea_poco() {
    spacious(|| {
        let mut page = tidy_page("");
        let before = page.counts().1;
        // Los que no se guardan hacen que se mire lo nuevo, y entonces los que sí pasan a ser recientes.
        js(&mut page, SMALL_MESS);
        run(&mut page, 2000);
        let after = page.counts().1;
        assert!(after > before + 9000, "no merecía la pena: {before} → {after}");
        page.set_hidden(true);
        run(&mut page, 1000);
        assert!(page.counts().1 < before + 1000, "{before} → {}", page.counts().1);
    });
}

/// Un lienzo son cuatro objetos y casi un megaocteto: tiene que contar lo que pesa.
#[test]
fn los_lienzos_no_se_acumulan() {
    spacious(|| {
        let mut page = tidy_page("window.hechos = 0; window.pinta = () => { const e = document.createElement('canvas'); [e.width, e.height] = [640, 360];
            e.lapiz = e.getContext('2d'); e.lapiz.fillRect(0, 0, 9, 9); sitio.append(e); hechos++; while (sitio.childNodes.length > 3) sitio.firstChild.remove(); };");
        let before = page.counts().0;
        js(&mut page, "setInterval(pinta, 50); 0");
        let mut most = 0;
        for _ in 0..40 {
            run(&mut page, 500);
            most = most.max(page.counts().0 - before);
        }
        assert!(js(&mut page, "String(hechos)").parse::<usize>().expect("es un número") > 350);
        // Con treinta y dos megaoctetos de más ya toca, y como mucho se tarda cinco segundos en hacerlo.
        assert!(most < 190, "ha llegado a haber {most}");
        // Hechos de un tirón, no se puede soltar ninguno hasta acabar: los que no caben se quedan en blanco, pero el guion sigue.
        js(&mut page, "for (let i = 0; i < 1500; i++) pinta(); window.sigue = 'sí'; 0");
        assert_eq!(js(&mut page, "sigue"), "sí");
        run(&mut page, 1000);
        assert!(page.counts().0 - before < 100, "quedan {}", page.counts().0 - before);
        let program = "pinta(); String(sitio.lastChild.lapiz.getImageData(1, 1, 1, 1).data[3])";
        assert_eq!(js(&mut page, program), "255", "vuelve a haber sitio");
    });
}

/// Lo viejo no se recorre, y aun así lo que lleva apuntado no se puede perder.
#[test]
fn lo_que_apunta_algo_viejo_no_se_pierde() {
    spacious(|| {
        let mut page = tidy_page(
            "sitio.innerHTML = '<p><b>uno</b></p>'; window.lista = sitio.querySelectorAll('b'); sitio.innerHTML = ''; window.padre = nuevo(); window.mirados = []; window.ojo = new MutationObserver((r) => mirados.push(...r));
             { const d = document.implementation.createHTMLDocument('x'); d.marca = { n: d }; d.body.innerHTML = '<div><p>'; window.fuera = d.querySelectorAll('p'); d.body.innerHTML = ''; }",
        );
        page.clean();
        js(
            &mut page,
            "lista[0].marca = { n: lista[0] }; lista[0].parentNode.marca = { n: lista[0] };
             { const e = nuevo(); e.marca = { n: e }; ojo.observe(e, { attributes: true }); e.id = 'x'; }
             padre.firstChild.marca = { n: padre }; padre.append(nuevo()); padre.lastChild.marca = { n: padre }; 0",
        );
        for _ in 0..3 {
            page.clean_recent();
            run(&mut page, 100);
        }
        let marks = "[lista[0].marca?.n === lista[0], lista[0].parentNode.marca?.n === lista[0], mirados.length, mirados[0].target.marca?.n === mirados[0].target,
            padre.firstChild.marca?.n === padre, padre.lastChild.marca?.n === padre, fuera[0].ownerDocument.marca?.n === fuera[0].ownerDocument].join()";
        assert_eq!(js(&mut page, marks), "true,true,1,true,true,true,true");
    });
}

/// La selección, y un rango que se guarda, se mudan a lo que queda: no sujetan lo que señalaban. Aquí cada vez pesa, y de lo que se sujetara quedaría
/// solo una, así que se mira cuántos nodos quedan y no cuánto crecen.
#[test]
fn lo_senalado_se_suelta() {
    spacious(|| {
        let many = "const e = nuevo(); e.innerHTML = '<p><b>uno</b> dos</p>'.repeat(200); sitio.append(e);";
        for (name, point) in [
            ("la selección", "getSelection().selectAllChildren(e.querySelector('b')); e.remove();"),
            (
                "el cursor en un texto",
                "getSelection().collapse(e.querySelector('b').firstChild, 1); sitio.replaceChildren();",
            ),
            (
                "un rango guardado",
                "window.rango = document.createRange(); rango.selectNodeContents(e.lastChild); sitio.innerHTML = '';",
            ),
        ] {
            let mut page = open(&Rc::new(Web::default()), PAGE);
            page.clean();
            let before = page.counts().0;
            repeat(&mut page, 1, &format!("{many} {point}"));
            page.clean();
            let after = page.counts().0;
            assert!(after < before + 20, "{name}: de {before} nodos a {after}");
        }
    });
}

#[test]
fn si_la_persona_vuelve_se_deja_y_se_reintenta() {
    spacious(|| {
        for make in [MESS, SMALL_MESS] {
            let is_small = make == SMALL_MESS;
            let mut page = tidy_page("");
            let before = page.counts();
            js(&mut page, make);
            // La pequeña solo se hace al esconderse.
            if is_small {
                run(&mut page, 2000);
                page.set_hidden(true);
            }
            let dirty = page.counts().1;
            assert!(dirty > before.1 + 8000);
            let (mut now, asked) = (Duration::from_secs(8), Cell::new(0));
            let try_it = |page: &mut Page, now: Duration, last: u32| {
                asked.set(0);
                page.advance(now);
                page.keep_up(now, || asked.replace(asked.get() + 1) >= last);
                (page.counts().1, asked.get())
            };
            for last in [0, 1, 5, 40, 90] {
                let (left, count) = try_it(&mut page, now, last);
                assert!(left > before.1 + 8000, "se ha acabado a las {count} preguntas");
                assert_eq!(count, last + 1, "ha seguido después de decirle que no");
                // Hay que volver a mirar enseguida, y si la persona hace algo, cuando pare.
                assert_eq!(page.next_upkeep(), Some(now));
                now += Duration::from_millis(10);
                if !is_small {
                    page.mouse(Point::new(50.0, 50.0), Mouse::Move, Modifiers::default());
                    assert_eq!(try_it(&mut page, now, 0).1, 0, "ni lo intenta");
                    assert_eq!(page.next_upkeep(), Some(now + Duration::from_millis(500)));
                    now += Duration::from_millis(500);
                }
            }
            let (left, count) = try_it(&mut page, now, u32::MAX);
            assert!(left < before.1 + 2000 && count > 90, "{before:?} → {left}");
            assert_eq!(page.next_upkeep(), None);
        }
    });
}

#[test]
fn lo_que_ya_no_puede_esperar_no_se_deja() {
    spacious(|| {
        let keep_up = |page: &mut Page, now: Duration| {
            page.advance(now);
            page.keep_up(now, || true);
        };
        // Se ha esperado todo lo que se espera. La página no para, así que empieza a los cinco segundos, pero aún se puede dejar.
        let mut page = tidy_page("");
        let before = page.counts().1;
        js(&mut page, MESS);
        for tenth in 0..300 {
            keep_up(&mut page, Duration::from_millis(5000 + tenth * 100));
        }
        assert!(page.counts().1 > before + 20_000);
        keep_up(&mut page, Duration::from_secs(35));
        assert!(page.counts().1 < before + 2000);
        // O la memoria crece demasiado.
        js(&mut page, &MESS.replace("40000", "9000"));
        keep_up(&mut page, Duration::from_secs(36));
        assert!(page.counts().1 > before + 8000, "de tan poco no hay prisa");
        js(&mut page, &heavy_mess(9000, 150));
        keep_up(&mut page, Duration::from_secs(37));
        assert!(page.counts().1 > before + 8000, "con esto aún se puede dejar");
        js(&mut page, &heavy_mess(0, 300));
        keep_up(&mut page, Duration::from_secs(38));
        assert!(page.counts().1 < before + 2000, "{before} → {}", page.counts().1);
    });
}

/// Tantos objetos y tantos megas que dejan de usarse a la vez, al acabar. Hasta entonces sobreviven a lo que se recolecta en mitad del guion.
fn heavy_mess(objects: usize, megabytes: usize) -> String {
    format!(
        "(() => {{
            const all = [], keep = (o) => {{ o.me = o; all.push(o); }};
            for (let i = 0; i < {objects}; i++) keep({{ i }});
            for (let i = 0; i < {megabytes}; i++) keep({{ b: new ArrayBuffer(1 << 20) }});
        }})()"
    )
}

#[test]
fn si_crece_mucho_solo_se_espera_a_que_pare_la_persona() {
    spacious(|| {
        // La página no para nunca, y eso ya no importa.
        let mut page = tidy_page("(function f() { requestAnimationFrame(f); })();");
        let (before, mut now) = (page.counts().1, Duration::from_secs(6));
        js(&mut page, &heavy_mess(9000, 150));
        for _ in 0..5 {
            now += Duration::from_millis(100);
            page.mouse(Point::new(50.0, 50.0), Mouse::Move, Modifiers::default());
            page.advance(now);
            page.keep_up(now, || false);
        }
        assert!(page.counts().1 > before + 8000, "la persona está haciendo algo");
        now += Duration::from_millis(500);
        page.advance(now);
        page.keep_up(now, || false);
        assert!(page.counts().1 < before + 2000, "{before} → {}", page.counts().1);
    });
}
