//! El rollo que escribe la página para que la ventana la desplace: cuándo hay que escribir otro, por dónde va cada caja y qué no la despierta.

mod comun;

use std::rc::Rc;

use comun::ventana::Window;
use comun::{NONE, Web, gif, js, open, quiet, run, spacious};
use faro_base::{Lu, Point};
use faro_paint::Draw;
use faro_web::{Glide, Page, Wheel, Wheeled};

/// Una página larga detrás de lo que se le ponga.
fn tall(html: &str) -> String {
    format!("<style>body{{margin:0}}</style>{html}<div style='height:9000px'></div>")
}

/// Mueve la ventana sin esperar a la página.
fn glide(page: &mut Page, by: f32) {
    let node = page.read(|d| d.root());
    let (at, delta) = (Point::new(700.0, 500.0), Point::new(0.0, by));
    page.glide(&Glide { wheel: Some(Wheel::fine(at, delta, NONE)), node, by: Point::new(Lu::ZERO, Lu::from_f32(by)) });
}

/// Cuántas veces quiere despertarse la página en un rato, y en cuántas hace falta escribir otro rollo, que se escribe.
fn wakes(page: &mut Page, milliseconds: u64) -> (usize, usize) {
    let now: f64 = js(page, "performance.now()").parse().expect("un número");
    let (mut now, mut count, mut rolls) = (std::time::Duration::from_secs_f64(now / 1000.0), 0, 0);
    let end = now + std::time::Duration::from_millis(milliseconds);
    while let Some(next) = page.next_wakeup().filter(|next| *next <= end) {
        now = next.max(now);
        page.advance(now);
        count += 1;
        assert!(count < 2000, "no se duerme");
        if page.needs_roll() {
            page.roll(1000.0);
            rolls += 1;
        }
    }
    page.advance(end);
    (count, rolls)
}

#[test]
fn moverse_poco_no_pide_otro_y_moverse_mucho_si() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let mut page = open(&web, &tall(""));
        assert!(page.needs_roll() && page.needs_paint(), "aún no hay ninguno");
        page.roll(1000.0);
        assert!(!page.needs_roll() && !page.needs_paint());
        // Con tres cuartos de lo que se escribió de más todavía sobra.
        glide(&mut page, 250.0);
        assert!(page.needs_paint() && !page.needs_roll());
        glide(&mut page, 1.0);
        assert!(page.needs_roll());
        page.roll(1000.0);
        assert!(!page.needs_paint() && !page.needs_roll());
        // Hacia el principio queda menos de lo que hay escrito, y no falta nada.
        glide(&mut page, -251.0);
        assert!(!page.needs_roll());
        glide(&mut page, 251.0 + 251.0);
        assert!(page.needs_roll());
        // Tampoco al llegar al final.
        js(&mut page, "scrollTo(0, 7700)");
        page.roll(1000.0);
        glide(&mut page, 700.0);
        assert_eq!((page.scroll_position().y, page.needs_roll()), (8400.0, false));
        glide(&mut page, -1201.0);
        assert!(page.needs_roll());
        // Sin nada de más, cualquier paso pide otro.
        page.roll(0.0);
        assert!(!page.needs_roll());
        glide(&mut page, 1.0);
        assert!(page.needs_roll());
        quiet(&page);
    });
}

#[test]
fn da_igual_quien_mueva_y_que_se_mueva() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let html = "<div id=a tabindex=0 style='height:200px;overflow:auto'><div style='width:3000px;height:3000px'>hola</div></div>
            <textarea id=t style='display:block;height:60px'>1\n2\n3\n4\n5\n6\n7\n8\n9</textarea>";
        let mut page = open(&web, &tall(html));
        let ways = [
            "scrollBy(0, 30)",
            "document.documentElement.scrollTop += 30",
            "a.scrollTop += 30",
            "a.scrollLeft += 30",
            "t.scrollTop += 9",
            "a.scrollIntoView(false), scrollBy(0, 40)",
        ];
        for way in ways {
            page.roll(1000.0);
            let before = page.offsets();
            js(&mut page, &format!("{way}; 0"));
            assert!(page.needs_paint() && !page.needs_roll() && page.offsets() != before, "{way}");
        }
        page.roll(1000.0);
        assert!(matches!(
            page.wheel(&Wheel::fine(Point::new(50.0, 550.0), Point::new(0.0, 30.0), NONE)),
            Wheeled::Moved(_)
        ));
        assert!(!page.needs_roll());
        js(&mut page, "a.focus({ preventScroll: true }); 0");
        page.roll(1000.0);
        assert!(page.key(true, "ArrowDown", "ArrowDown", NONE, false) && page.needs_paint());
        // A lo ancho se escribe media ventana: 400 píxeles.
        for (by, is_due) in [(100, false), (1, true)] {
            js(&mut page, &format!("a.scrollLeft += {by}"));
            assert_eq!(page.needs_roll(), is_due);
        }
        // Lo demás sí son cambios.
        for change in
            ["a.style.color = 'red'", "t.value = 'adiós'", "a.append('más')", "getSelection().selectAllChildren(a)"]
        {
            page.roll(1000.0);
            assert!(!page.needs_roll());
            js(&mut page, &format!("{change}; 0"));
            assert!(page.needs_roll(), "{change}");
        }
        // Y siguen faltando en el rollo aunque se hayan dibujado por otro lado.
        page.roll(1000.0);
        js(&mut page, "a.style.color = 'blue'; 0");
        page.paint();
        assert!(!page.needs_paint() && page.needs_roll());
        page.roll(1000.0);
        page.paint();
        assert!(!page.needs_roll());
    });
}

#[test]
fn se_sabe_siempre_por_donde_va_cada_caja_del_ultimo() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let html = "<div id=a style='height:200px;overflow:auto'><div style='height:3000px'>hola</div></div>";
        let mut page = open(&web, &tall(html));
        assert!(page.offsets().is_empty());
        let nodes: Vec<_> = page.roll(1000.0).scrollers().iter().map(|s| s.node).collect();
        assert_eq!((nodes.len(), page.offsets()), (2, vec![Point::default(); 2]));
        // Lo que avanza menos de un píxel no se pierde.
        for _ in 0..10 {
            glide(&mut page, 0.25);
            page.wheel(&Wheel::fine(Point::new(50.0, 50.0), Point::new(0.0, 0.75), NONE));
        }
        let at = |y: f32| Point::new(Lu::ZERO, Lu::from_f32(y));
        assert_eq!((page.offsets(), page.needs_roll()), (vec![at(2.5), at(7.5)], false));
        // Hasta que no se escriba otro, son las de ese: aunque alguna ya no se pueda mover, no esté o haya otras.
        js(
            &mut page,
            "a.firstElementChild.style.height = '205px'; const b = a.cloneNode(true); b.id = 'b'; a.before(b); 0",
        );
        run(&mut page, 20);
        assert_eq!((page.offsets(), page.needs_roll()), (vec![at(2.5), at(5.0)], true));
        js(&mut page, "a.remove(); 0");
        run(&mut page, 20);
        assert_eq!(page.offsets().len(), 2);
        assert_eq!(page.roll(1000.0).scrollers().len(), 2);
        assert_eq!(page.offsets(), [at(2.5), at(0.0)]);
    });
}

#[test]
fn lo_que_no_se_puede_mover_sin_la_pagina_pide_otro_al_moverse() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let deep = "<div id=a style='height:200px;overflow:auto;perspective:300px'><p style='margin:0;height:900px;transform:rotateY(20deg)'>hola</p></div>";
        let mut page = open(&web, &tall(deep));
        let roll = page.roll(1000.0);
        assert_eq!(roll.scrollers().iter().map(|s| s.is_free).collect::<Vec<_>>(), [true, false]);
        js(&mut page, "a.scrollTop = 5");
        assert!(page.needs_roll());
        // Si no se ve, no hay prisa.
        let far = deep.replace("height:200px", "height:200px;margin-top:900px");
        let mut page = open(&web, &tall(&far));
        page.roll(1000.0);
        js(&mut page, "a.scrollTop = 5");
        assert!(page.needs_paint() && !page.needs_roll());
        glide(&mut page, 400.0);
        assert!(page.needs_roll());
    });
}

#[test]
fn un_gif_que_no_se_ve_no_despierta() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let gif = gif();
        let place = "position:absolute;top:900px;width:50px;height:50px";
        let ways = [
            format!("<img src='{gif}' style='{place}'>"),
            format!("<div style='{place};background:url({gif})'></div>"),
            format!("<div style='{place};background:linear-gradient(red,blue),url({gif})'></div>"),
            format!("<div style='{place}'><style>i::before{{content:url({gif})}}</style><i></i></div>"),
            format!("<iframe style='{place};border:0' srcdoc=\"<img src='{gif}'>\"></iframe>"),
            format!(
                "<div style='position:fixed;top:0;height:100px;overflow:auto'><img src='{gif}' style='display:block;margin:900px 0'></div>"
            ),
        ];
        for (i, html) in ways.iter().enumerate() {
            let mut page = open(&web, &tall(html));
            // Las de fondo se piden al dibujar.
            page.roll(1000.0);
            run(&mut page, 200);
            page.roll(1000.0);
            assert_eq!(wakes(&mut page, 1000), (0, 0), "caso {i}: no se ve");
            // Al acercarse sin escribir otro rollo tampoco, hasta que asoma.
            glide(&mut page, 250.0);
            run(&mut page, 40);
            assert!(!page.needs_roll(), "caso {i}: aún no se ve");
            assert_eq!(wakes(&mut page, 1000), (0, 0), "caso {i}: aún no se ve");
            js(&mut page, "document.querySelector('div').scrollTop = 850; 0");
            glide(&mut page, 200.0);
            run(&mut page, 40);
            assert!(page.needs_roll(), "caso {i}: se ve, y va atrasado");
            page.roll(1000.0);
            let (count, rolls) = wakes(&mut page, 1000);
            assert!(
                (9..=11).contains(&rolls) && count <= 12,
                "caso {i}: se ve, y cambia {rolls} veces y despierta {count}"
            );
            // Y al dejar de verse, vuelve a dormirse.
            js(&mut page, "document.querySelector('div').scrollTop = 0; 0");
            glide(&mut page, -450.0);
            run(&mut page, 40);
            page.roll(1000.0);
            assert_eq!(wakes(&mut page, 1000), (0, 0), "caso {i}: ya no se ve");
        }
        // El fondo de la página se ve siempre, aunque `<body>` se haya quedado arriba.
        for style in ["", "height:100px"] {
            let mut page = open(&web, &tall(&format!("<style>body{{background:url({gif});{style}}}</style>")));
            page.roll(1000.0);
            run(&mut page, 200);
            page.roll(1000.0);
            glide(&mut page, 400.0);
            assert!(wakes(&mut page, 1000).1 >= 9);
        }
    });
}

#[test]
fn un_lienzo_que_no_se_ve_no_pide_otro() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let html = "<canvas id=c width=50 height=50 style='position:absolute;top:900px'></canvas><script>const x = c.getContext('2d'); const pinta = (color) => { x.fillStyle = color; x.fillRect(0, 0, 50, 50) }; pinta('red')</script>";
        let mut page = open(&web, &tall(html));
        let mut window = Window::new(1000.0);
        window.renew(&mut page);
        js(&mut page, "pinta('blue')");
        assert!(page.needs_paint() && !page.needs_roll());
        glide(&mut page, 200.0);
        assert!(!page.needs_roll());
        glide(&mut page, 200.0);
        assert!(window.renew(&mut page), "ya se ve, y va atrasado");
        js(&mut page, "pinta('green')");
        assert!(window.renew(&mut page));
        // Quitado de la página ya no cuenta para nada.
        js(&mut page, "c.style.display = 'none'; 0");
        window.renew(&mut page);
        js(&mut page, "pinta('red')");
        assert!(!page.needs_roll());
        js(&mut page, "c.remove(); 0");
        window.renew(&mut page);
        js(&mut page, "pinta('blue')");
        assert!(!page.needs_paint());
    });
}

/// Los marcos dibujados de un rollo, por su tamaño.
fn frames(page: &mut Page, margin: f32) -> Vec<(u32, u32)> {
    // Se mira todo lo escrito, también lo que ahora no se ve: basta con pasearse.
    let roll = page.roll(margin);
    let mut out: Vec<(u32, u32)> = Vec::new();
    for i in 0..=40 {
        let to = page.offsets()[0].y + Lu::from_f32(margin * (i as f32 / 20.0 - 1.0));
        for item in roll.through(&[Point::new(Lu::ZERO, to)]).items() {
            if let Draw::Image { image, .. } = &item.draw {
                out.push((image.width(), image.height()));
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

#[test]
fn los_marcos_de_cerca_van_en_el_rollo_y_los_de_lejos_no() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let frame = |top: u32, width: u32| {
            format!(
                "<iframe style='position:absolute;top:{top}px;width:{width}px;height:100px;border:0' srcdoc='<body onclick=1 style=\"margin:0;height:900px;background:red\">'></iframe>"
            )
        };
        // A la vista, a menos de una ventana de la vista y más allá. La ventana mide 600.
        let html = [frame(100, 101), frame(700, 102), frame(1150, 103), frame(1300, 104), frame(2500, 105)].concat();
        let mut page = open(&web, &tall(&html));
        assert_eq!(frames(&mut page, 4000.0), [(101, 100), (102, 100), (103, 100)]);
        assert!(!page.needs_roll());
        assert_eq!(frames(&mut page, 0.0), [(101, 100)]);
        assert_eq!(frames(&mut page, 200.0), [(101, 100), (102, 100)]);
        page.roll(4000.0);
        // El cuarto hace falta cuando está a media ventana, aunque del rollo quede mucho.
        glide(&mut page, 390.0);
        assert!(!page.needs_roll());
        glide(&mut page, 20.0);
        assert!(page.needs_roll());
        assert_eq!(frames(&mut page, 4000.0), [(101, 100), (102, 100), (103, 100), (104, 100)]);
        assert!(!page.needs_roll());
        // Lo que pasa en uno que no se ve no importa. En los que se ven, también moverse es cambiar.
        let move_in = |page: &mut Page, i: usize| drop(js(page, &format!("frames[{i}].scrollBy(0, 5)")));
        move_in(&mut page, 3);
        assert!(!page.needs_roll());
        move_in(&mut page, 1);
        assert!(page.needs_roll());
        page.roll(4000.0);
        glide(&mut page, 600.0);
        assert!(page.needs_roll(), "ha llegado a verse uno que ha cambiado");
        page.roll(4000.0);
        assert!(!page.needs_roll());
        // Uno que cambia de documento se vuelve a dibujar.
        js(&mut page, "document.querySelectorAll('iframe')[3].srcdoc = '<body style=\"background:blue\">'; 0");
        run(&mut page, 100);
        assert!(page.needs_roll());
        quiet(&page);
    });
}

#[test]
fn los_marcos_que_no_se_ven_no_quitan_sitio_a_los_que_se_ven() {
    spacious(|| {
        let web = Rc::new(Web::default());
        // Ocho llenan la mitad de lo que puede ocupar una pestaña, que es lo que se deja a los que no se ven.
        let frame = |i: u32| {
            format!(
                "<iframe style='position:absolute;top:{}px;left:0;width:2000px;height:{}px;border:0' srcdoc=hola></iframe>",
                700 + i,
                1500 + i
            )
        };
        let html: String = (0..12).map(frame).collect();
        let mut page = open(&web, &tall(&html));
        assert_eq!(frames(&mut page, 4000.0).len(), 8);
        assert!(!page.needs_roll());
        // Al llegar a verse se dibujan todos.
        js(&mut page, "scrollTo(0, 400)");
        assert!(page.needs_roll());
        assert_eq!(frames(&mut page, 4000.0).len(), 12);
        assert!(!page.needs_roll());
    });
}

#[test]
fn una_pagina_quieta_no_se_despierta_por_tener_un_rollo() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let html = "<div style='height:200px;overflow:auto'><div style='height:3000px'>hola</div></div><iframe srcdoc=hola></iframe><canvas></canvas>";
        let mut page = open(&web, &tall(html));
        run(&mut page, 2000);
        page.roll(4000.0);
        assert_eq!((page.next_wakeup(), page.needs_roll()), (None, false));
        // Después de moverla se avisa a quien escuche, y ya está.
        glide(&mut page, 300.0);
        wakes(&mut page, 1000);
        assert_eq!((page.next_wakeup(), page.needs_roll()), (None, false));
    });
}
