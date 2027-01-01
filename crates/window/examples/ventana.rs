//! Abre una ventana con un degradado y cuenta lo que pasa en ella.
//!
//! `cargo run -p faro-window --example ventana -- --prueba` la abre un instante, se manda sucesos a sí misma, comprueba que
//! llegan y se cierra.

use faro_window::{
    App, Cursor, Event, Level, Menu, MenuItem, Modifiers, MouseButton, Pane, Scene, Window, WindowOptions, run,
};
use std::time::{Duration, Instant};

struct Demo {
    pane: Pane,
    test: bool,
    dirty: bool,
    seen: Vec<Event>,
    frames: u32,
    start: Instant,
}

impl App for Demo {
    fn event(&mut self, window: &Window, event: Event) {
        if !self.test {
            println!("{event:?}");
        }
        match &event {
            Event::CloseRequested => window.close(),
            Event::Resized => self.dirty = true,
            Event::MouseMoved { x, .. } => {
                window.set_cursor(if *x < 200.0 { Cursor::Pointer } else { Cursor::Text });
            }
            Event::MouseDown { button: MouseButton::Left, y, .. } if *y < 40.0 => window.start_drag(),
            _ => {}
        }
        self.seen.push(event);
    }

    fn idle(&mut self, window: &Window) -> Option<Instant> {
        if std::mem::take(&mut self.dirty) {
            let (w, h) = window.pixel_size();
            let mut draft = self.pane.draft((w, h), |_| true)?;
            for part in draft.parts(64).1 {
                for (y, row) in part.rows.zip(part.pixels.chunks_mut(part.stride)) {
                    let pixel = |x: usize| [(x * 255 / w) as u8, (y * 255 / h) as u8, 160, 255];
                    row.iter_mut().enumerate().for_each(|(x, p)| *p = pixel(x));
                }
            }
            let shown = draft.finish(false);
            let level = Level { shown: Some(&shown), ..Level::default() };
            window.show(&Scene { levels: [level, Level::default()], ..Scene::default() });
            self.frames += 1;
        }
        if !self.test {
            return None;
        }
        if self.frames == 1 {
            let waker = window.waker();
            std::thread::spawn(move || waker.wake());
            self.frames += 1;
        }
        if self.seen.contains(&Event::Woken) || self.start.elapsed() > Duration::from_secs(5) {
            let (w, h) = window.size();
            println!("tamaño {w}×{h}, escala {}, {} sucesos", window.scale(), self.seen.len());
            assert!(self.seen.contains(&Event::Resized), "no llegó el tamaño inicial");
            assert!(self.seen.contains(&Event::Woken), "el otro hilo no despertó al bucle");
            window.close();
            println!("bien");
        }
        Some(Instant::now() + Duration::from_millis(50))
    }
}

fn main() -> Result<(), faro_window::Error> {
    let test = std::env::args().any(|a| a == "--prueba");
    let item =
        |title: &str, id, key| Some(MenuItem { title: title.into(), id, shortcut: Some((key, Modifiers::default())) });
    let options = WindowOptions {
        title: "Faro: prueba de ventana".into(),
        width: 640.0,
        height: 400.0,
        content_under_titlebar: true,
        menus: vec![Menu {
            title: "Archivo".into(),
            items: vec![item("Pestaña nueva", 1, 't'), None, item("Recargar", 2, 'r')],
        }],
        ..WindowOptions::default()
    };
    run(options, Demo { pane: Pane::default(), test, dirty: true, seen: Vec::new(), frames: 0, start: Instant::now() })
}
