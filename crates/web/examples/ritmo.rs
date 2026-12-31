//! Mide lo que cuesta usar una página: `ritmo página [ancho alto [escala [milisegundos]]]`. Tras cargarla se desplaza a pasos, como con el ratón, y luego
//! cambia un elemento cada vez. Para cada cosa da la mediana y el peor caso de poner al día, escribir la lista de dibujo y rellenar los píxeles.

use std::rc::Rc;
use std::time::{Duration, Instant};

use faro_base::{Point, Size};
use faro_gfx::Surface;
use faro_http::Client;
use faro_paint::Rasterizer;
use faro_url::Url;
use faro_web::{Offline, Online, Options, Page, STACK_SIZE, read_local};

/// Cuántos se miden de cada cosa. Con `FOTOGRAMAS=600` da tiempo a mirar con `sample` en qué se van.
fn frames() -> u32 {
    std::env::var("FOTOGRAMAS").ok().and_then(|v| v.parse().ok()).unwrap_or(60)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let place = args.first().expect("uso: ritmo página [ancho alto [escala [ms]]]").clone();
    let number = |i: usize, default: f32| args.get(i).and_then(|v| v.parse().ok()).unwrap_or(default);
    let (size, scale, millis) = (Size::new(number(1, 1240.0), number(2, 740.0)), number(3, 2.0), number(4, 1500.0));
    let work = move || measure(&place, size, scale, Duration::from_millis(millis as u64));
    std::thread::Builder::new()
        .stack_size(STACK_SIZE)
        .spawn(work)
        .expect("hay memoria")
        .join()
        .expect("la página ha fallado");
}

fn measure(place: &str, size: Size, scale: f32, settle: Duration) {
    let options = Options { scale, is_live: true, ..Options::new(size) };
    let start = Instant::now();
    let mut page = if place.contains("://") {
        let client = Client::new();
        let url = Url::parse(place).expect("no es una dirección");
        let answer = Online::open(&client, url, None, None).expect("no se puede abrir");
        Page::open(&answer, Rc::new(Online::new(client)), options)
    } else {
        let path = std::path::Path::new(place).canonicalize().expect("no existe la página");
        let url = Url::from_file_path(&path.to_string_lossy()).expect("no es una ruta");
        Page::open(&read_local(&url).expect("no se puede leer"), Rc::new(Offline), options)
    };
    while start.elapsed() < Duration::from_secs(20) && (page.is_loading() || start.elapsed() < settle) {
        page.advance(start.elapsed());
        page.paint();
        std::thread::sleep(Duration::from_millis(4));
    }
    let mut surface = Surface::new((size.width * scale) as u32, (size.height * scale) as u32);
    let rasterizer = Rasterizer::new();
    let mut run = |name: &str, page: &mut Page, change: &mut dyn FnMut(&mut Page, u32)| {
        let mut times = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
        for frame in 0..frames() {
            let begin = Instant::now();
            change(page, frame);
            page.advance(start.elapsed());
            let ready = begin.elapsed();
            let list = page.paint();
            let listed = begin.elapsed();
            rasterizer.draw(&list, &mut surface, scale);
            let all = begin.elapsed();
            for (times, time) in times.iter_mut().zip([ready, listed - ready, all - listed, all]) {
                times.push(time.as_secs_f64() * 1000.0);
            }
        }
        let show = |times: &mut Vec<f64>| {
            times.sort_by(f64::total_cmp);
            format!("{:6.1} (peor {:6.1})", times[times.len() / 2], times[times.len() - 1])
        };
        let [ready, list, raster, all] = &mut times;
        println!(
            "{name:>12}: al día {} · lista {} · píxeles {} · total {} ms",
            show(ready),
            show(list),
            show(raster),
            show(all)
        );
    };
    println!("{place}: {} elementos, {:?}", page.boxes().len(), page.size());
    run("quieta", &mut page, &mut |_, _| {});
    run("desplazar", &mut page, &mut |page, frame| {
        page.scroll_to(Point::new(0.0, frame as f32 * 40.0));
    });
    run("un color", &mut page, &mut |page, frame| {
        let _ = page.evaluate(&format!("document.body.lastElementChild.style.color = 'rgb({frame},0,0)'; 0"));
    });
    run("un tamaño", &mut page, &mut |page, frame| {
        let _ = page.evaluate(&format!("document.body.lastElementChild.style.paddingTop = '{frame}px'; 0"));
    });
}
